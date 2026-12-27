//! AAC-Dateien im Musikplayer: ADTS (.aac) und die Tonspur aus MP4 (.m4a,
//! .m4b). Den Ton rechnet [`crate::aac`].
//!
//! Von MP4 wird nur gelesen, was zum Finden der Rahmen nötig ist (Beschreibung
//! der Spur, Grösse je Rahmen, Lage der Blöcke), und zwar stückweise: Die
//! Tabellen eines Hörbuchs sind mehrere MB gross. Zeigen kaputte Tabellen ins
//! Leere, ist das Lied zu Ende.

use crate::aac::{self, Dekoder};
use kern::sprache::t;
use std::io::{Read, Seek, SeekFrom};

/// Ausschnitt der Datei im Speicher.
struct Fenster {
    ab: u64,
    puf: Vec<u8>,
    groesse: usize,
    /// dahinter kommt nichts mehr
    ende: bool,
}

impl Fenster {
    fn neu(groesse: usize) -> Fenster {
        Fenster { ab: 0, puf: Vec::new(), groesse, ende: false }
    }

    /// `n` Bytes ab `von`, am Ende der Datei weniger.
    fn holen<R: Read + Seek>(&mut self, d: &mut R, von: u64, n: usize) -> &[u8] {
        let da = self.puf.len();
        let i = von.checked_sub(self.ab).map_or(usize::MAX, |i| i.min(usize::MAX as u64) as usize);
        if i <= da && (n <= da - i || self.ende) {
            return &self.puf[i..da.min(i.saturating_add(n))];
        }
        (self.ab, self.ende) = (von, false);
        self.puf.resize(self.groesse.max(n), 0);
        let mut k = 0;
        if d.seek(SeekFrom::Start(von)).is_ok() {
            while k < self.puf.len() {
                match d.read(&mut self.puf[k..]) {
                    Ok(m @ 1..) => k += m,
                    _ => {
                        self.ende = true;
                        break;
                    }
                }
            }
        }
        self.puf.truncate(k);
        &self.puf[..n.min(k)]
    }

    fn zahl<R: Read + Seek>(&mut self, d: &mut R, von: u64) -> Option<u32> {
        Some(u32::from_be_bytes(self.holen(d, von, 4).try_into().ok()?))
    }
}

/// Inhalt eines Kastens: von, bis.
type Lage = (u64, u64);

/// Den ersten Kasten `typ` in `wo` suchen.
fn finde<R: Read + Seek>(d: &mut R, f: &mut Fenster, wo: Lage, typ: &[u8; 4]) -> Option<Lage> {
    let mut pos = wo.0;
    // (mehr Kästen nebeneinander hat keine echte Datei)
    for _ in 0..4096 {
        let mut k = [0u8; 16];
        let b = f.holen(d, pos, 16);
        k[..b.len()].copy_from_slice(b);
        let (mut kopf, mut laenge) = (8, u64::from(u32::from_be_bytes([k[0], k[1], k[2], k[3]])));
        if laenge == 1 {
            laenge = k[8..].iter().fold(0, |n, &b| n << 8 | u64::from(b));
            kopf = 16;
        }
        if laenge < kopf || pos >= wo.1 {
            return None;
        }
        let bis = pos.saturating_add(laenge).min(wo.1);
        if &k[4..8] == typ {
            return Some((pos + kopf, bis));
        }
        pos = bis;
    }
    None
}

/// Tabelle in einem Kasten: Anfang der Einträge und ihre Zahl.
#[derive(Clone, Copy)]
struct Tabelle {
    ab: u64,
    n: u32,
}

/// Die Tonspur einer MP4-Datei.
struct Mp4 {
    rate: usize,
    /// Grösse je Rahmen; `gleich` > 0: für alle dieselbe
    groessen: Tabelle,
    gleich: u32,
    /// ab welchem Block wie viele Rahmen darin liegen
    aufteilung: Tabelle,
    bloecke: Tabelle,
    breit: bool,
    /// als Nächstes: Rahmen, seine Stelle, wie viele der Block noch hat
    rahmen: u32,
    pos: u64,
    noch: u32,
    /// nächster Block und Eintrag in `aufteilung` für ihn
    block: u32,
    eintrag: u32,
}

impl Mp4 {
    fn neu<R: Read + Seek>(d: &mut R, f: &mut Fenster) -> Option<Mp4> {
        let mut moov = finde(d, f, (0, u64::MAX), b"moov")?;
        // die erste Spur mit AAC (daneben gibt es Bilder und Kapitel)
        while let Some(spur) = finde(d, f, moov, b"trak") {
            if let Some(m) = Mp4::spur(d, f, spur) {
                return Some(m);
            }
            moov.0 = spur.1;
        }
        None
    }

    fn spur<R: Read + Seek>(d: &mut R, f: &mut Fenster, spur: Lage) -> Option<Mp4> {
        let mut wo = spur;
        for typ in [b"mdia", b"minf", b"stbl"] {
            wo = finde(d, f, wo, typ)?;
        }
        let (ab, bis) = finde(d, f, wo, b"stsd")?;
        let b = f.holen(d, ab, bis.saturating_sub(ab).min(1024) as usize);
        (b.get(12..16)? == b"mp4a").then_some(())?;
        let esds = b.windows(4).position(|w| w == b"esds")?;
        let rate = aac::aus_esds(b.get(esds + 8..)?)?;
        // (nie mehr Einträge, als im Kasten Platz haben)
        let mut tabelle = |typ: &[u8; 4], vorn: u64, breite: u64| {
            let (ab, bis) = finde(d, f, wo, typ)?;
            let ab = ab + vorn;
            Some(Tabelle { ab, n: f.zahl(d, ab - 4)?.min((bis.checked_sub(ab)? / breite) as u32) })
        };
        let aufteilung = tabelle(b"stsc", 8, 12)?;
        let (bloecke, breit) = match tabelle(b"stco", 8, 4) {
            Some(t) => (t, false),
            None => (tabelle(b"co64", 8, 8)?, true),
        };
        let mut groessen = tabelle(b"stsz", 12, 4)?;
        let gleich = f.zahl(d, groessen.ab - 8)?;
        if gleich > 0 {
            groessen.n = f.zahl(d, groessen.ab - 4)?;
        }
        // (bei zerlegten Dateien ist hier nichts: Ihr Ton steht in lauter
        // eigenen Stücken)
        (groessen.n.min(bloecke.n).min(aufteilung.n) > 0).then_some(())?;
        Some(Mp4 { rate, groessen, gleich, aufteilung, bloecke, breit, rahmen: 0, pos: 0, noch: 0, block: 0, eintrag: 0 })
    }

    fn groesse<R: Read + Seek>(&self, d: &mut R, f: &mut Fenster, rahmen: u32) -> Option<u32> {
        if self.gleich > 0 { Some(self.gleich) } else { f.zahl(d, self.groessen.ab + 4 * u64::from(rahmen)) }
    }

    /// Den Block `self.block` aufschlagen.
    fn blaettern<R: Read + Seek>(&mut self, d: &mut R, f: &mut Fenster) -> Option<()> {
        (self.block < self.bloecke.n).then_some(())?;
        let stelle = |i: u32| self.aufteilung.ab + 12 * u64::from(i);
        // (Blöcke zählen ab 1)
        while self.eintrag + 1 < self.aufteilung.n && f.zahl(d, stelle(self.eintrag + 1))? <= self.block + 1 {
            self.eintrag += 1;
        }
        self.noch = f.zahl(d, stelle(self.eintrag) + 4)?;
        self.pos = if self.breit {
            let ab = self.bloecke.ab + 8 * u64::from(self.block);
            u64::from(f.zahl(d, ab)?) << 32 | u64::from(f.zahl(d, ab + 4)?)
        } else {
            u64::from(f.zahl(d, self.bloecke.ab + 4 * u64::from(self.block))?)
        };
        self.block += 1;
        (self.noch > 0).then_some(())
    }

    /// Stelle und Grösse des nächsten Rahmens.
    fn naechster<R: Read + Seek>(&mut self, d: &mut R, f: &mut Fenster) -> Option<(u64, u32)> {
        (self.rahmen < self.groessen.n).then_some(())?;
        if self.noch == 0 {
            self.blaettern(d, f)?;
        }
        let r = (self.pos, self.groesse(d, f, self.rahmen)?);
        self.pos = r.0.saturating_add(u64::from(r.1));
        self.rahmen += 1;
        self.noch -= 1;
        Some(r)
    }

    /// Beim Rahmen `ziel` weiter.
    fn springen<R: Read + Seek>(&mut self, d: &mut R, f: &mut Fenster, ziel: u32) -> Option<()> {
        let mut davor = 0u32;
        for i in 0..self.aufteilung.n {
            let ab = self.aufteilung.ab + 12 * u64::from(i);
            let (erster, je) = (f.zahl(d, ab)?.checked_sub(1)?, f.zahl(d, ab + 4)?);
            let bis = if i + 1 < self.aufteilung.n { f.zahl(d, ab + 12)?.checked_sub(1)? } else { self.bloecke.n };
            let hier = bis.checked_sub(erster)?.checked_mul(je)?;
            if ziel - davor < hier {
                let weiter = (ziel - davor) / je;
                (self.eintrag, self.block, self.rahmen, self.noch) = (i, erster + weiter, davor + weiter * je, 0);
                while self.rahmen < ziel {
                    self.naechster(d, f)?;
                }
                return Some(());
            }
            davor = davor.checked_add(hier)?;
        }
        None
    }
}

enum Art {
    /// Tondaten: Anfang, nächste Stelle, Ende
    Adts(u64, u64, u64),
    Mp4(Mp4),
}

/// Eine AAC-Datei als Werte in Stereo.
pub struct AacLeser<R: Read + Seek> {
    d: R,
    dekoder: Box<Dekoder>,
    daten: Fenster,
    tabellen: Fenster,
    art: Art,
    pub rate: u32,
    pub sekunden: u32,
}

impl<R: Read + Seek> AacLeser<R> {
    pub fn neu(mut d: R, groesse: u64) -> Result<AacLeser<R>, String> {
        let (mut daten, mut tabellen) = (Fenster::neu(64 * 1024), Fenster::neu(4 * 1024));
        let kopf = daten.holen(&mut d, 0, 16);
        let (art, rate, sekunden) = if kopf.get(4..8) == Some(b"ftyp") {
            let m = Mp4::neu(&mut d, &mut tabellen).ok_or_else(|| t("No AAC sound in mono or stereo in this file", "In dieser Datei ist kein AAC-Ton in Mono oder Stereo").to_string())?;
            let rate = aac::RATEN[m.rate];
            let sekunden = u64::from(m.groessen.n) * aac::WERTE_JE_RAHMEN as u64 / u64::from(rate);
            (Art::Mp4(m), rate, sekunden)
        } else {
            let ab = crate::musikinfo::id3_laenge(kopf).min(groesse);
            let (rate, rahmen, bytes) = aac::erkennen(daten.holen(&mut d, ab, 64 * 1024)).ok_or_else(|| t("Not an AAC file in mono or stereo", "Das ist keine AAC-Datei in Mono oder Stereo").to_string())?;
            // Länge geschätzt wie bei MP3: Bytes je Rahmen am Anfang
            let sekunden = (groesse - ab) * (rahmen * aac::WERTE_JE_RAHMEN) as u64 / bytes.max(1) as u64 / u64::from(rate);
            (Art::Adts(ab, ab, groesse), rate, sekunden)
        };
        Ok(AacLeser { d, dekoder: Dekoder::neu(), daten, tabellen, art, rate, sekunden: sekunden as u32 })
    }

    /// Ein Rahmen (L, R verschachtelt) nach `pcm`; 0 = Ende.
    pub fn lesen(&mut self, pcm: &mut [i16]) -> usize {
        // (nach 1 MB ohne einen Rahmen kommt keiner mehr)
        for _ in 0..64 {
            let r = match &mut self.art {
                Art::Adts(_, pos, bis) => {
                    let n = (*bis - *pos).min(2 * aac::RAHMEN_MAX as u64 + 14) as usize;
                    let (weg, r) = self.dekoder.dekodieren(self.daten.holen(&mut self.d, *pos, n), pcm);
                    *pos += weg as u64;
                    match r {
                        Some(r) => r,
                        None if weg == 0 => return 0,
                        None => continue,
                    }
                }
                Art::Mp4(m) => {
                    let Some((ab, n)) = m.naechster(&mut self.d, &mut self.tabellen) else { return 0 };
                    let b = self.daten.holen(&mut self.d, ab, (n as usize).min(aac::RAHMEN_MAX));
                    if b.is_empty() && n > 0 {
                        return 0;
                    }
                    self.dekoder.rohrahmen(b, m.rate, pcm)
                }
            };
            if r.kanaele == 1 {
                for i in (0..aac::WERTE_JE_RAHMEN).rev() {
                    let v = pcm[i];
                    pcm[2 * i..2 * i + 2].fill(v);
                }
            }
            return 2 * aac::WERTE_JE_RAHMEN;
        }
        0
    }

    /// Bei Sekunde `sek` weiter.
    pub fn springen(&mut self, sek: u32) -> Option<()> {
        self.dekoder.neu_ansetzen();
        match &mut self.art {
            Art::Adts(ab, pos, bis) => *pos = *ab + (*bis - *ab) * u64::from(sek.min(self.sekunden)) / u64::from(self.sekunden.max(1)),
            Art::Mp4(m) => m.springen(&mut self.d, &mut self.tabellen, (u64::from(sek) * u64::from(self.rate) / aac::WERTE_JE_RAHMEN as u64) as u32)?,
        }
        Some(())
    }
}
