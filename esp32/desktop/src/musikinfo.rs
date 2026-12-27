//! Z137: Was in einer Musikdatei über sie steht – Titel, Interpret, Album und
//! Cover. Gelesen werden ID3v2 (2.2 bis 2.4), sonst ID3v1, und bei Ogg Vorbis
//! die Kommentare (dort ohne Bild). Fehlt alles, sagt der Dateiname etwas:
//! „01 - Interpret - Titel.mp3“.
//!
//! Das Cover lädt ein eigener Faden ([`Coverlader`]): Der Ring mit dem Ton
//! reicht nur 0,37 s, ein grosses JPEG dauert länger.

use kern::{datei, sys};
use kolibri::dekoder::{self, Format, Rgba};
use kern::schloss::{Mutex, MutexGuard};
use std::sync::Arc;

/// Wo das Bild liegt.
#[derive(Clone, Debug, PartialEq)]
pub enum Cover {
    /// Ausschnitt der Datei: Anfang und Länge
    Datei(u64, u64),
    /// „Unsynchronisiert“ gespeichert zwischen `roh.0` und `roh.1`: Das Bild
    /// beginnt im zurückgerechneten Block bei `ab`, höchstens `n` Bytes lang.
    /// [`Cover::holen`] liest es, erst im Faden, der es auch dekodiert.
    Verschoben { roh: (u64, u64), ab: u64, n: u64 },
    /// Zurückgerechnet im Speicher.
    Speicher(Vec<u8>),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Angaben {
    pub titel: String,
    pub kuenstler: String,
    pub album: String,
    pub cover: Option<Cover>,
}

/// Liest ab einer Stelle; liefert, wie viele Bytes da waren.
pub type Lesen<'a> = dyn FnMut(u64, &mut [u8]) -> usize + 'a;

/// So gross darf ein Bild sein, das zurückgerechnet in den Speicher muss.
const SPEICHER_MAX: u64 = 700 * 1024;
/// Beim Holen bleibt dem Programm so viel (Dekoder, eigene Daten).
const RESERVE: u64 = 384 * 1024;

fn stueck(lesen: &mut Lesen, ab: u64, n: u64) -> Vec<u8> {
    let mut v = vec![0; n as usize];
    let da = lesen(ab, &mut v);
    v.truncate(da);
    v
}

/// Grösse aus 7-Bit-Stücken (ID3).
fn sieben(b: &[u8]) -> u64 {
    b.iter().fold(0, |s, &x| s << 7 | u64::from(x & 0x7F))
}

fn gross(b: &[u8]) -> u64 {
    b.iter().fold(0, |s, &x| s << 8 | u64::from(x))
}

/// Länge des ID3v2-Blocks am Anfang der Datei (0 = keiner); `kopf` sind die
/// ersten zehn Bytes.
pub fn id3_laenge(kopf: &[u8]) -> u64 {
    match kopf.get(..10) {
        Some(k) if k.starts_with(b"ID3") => 10 + sieben(&k[6..]) + if k[5] & 0x10 != 0 { 10 } else { 0 },
        _ => 0,
    }
}

/// Alle Angaben einer Datei von `groesse` Bytes; ohne `bild` wird nach dem
/// Cover nicht gesucht (für Listen).
pub fn angaben(lesen: &mut Lesen, groesse: u64, bild: bool) -> Angaben {
    let kopf = stueck(lesen, 0, 10);
    if kopf.starts_with(b"OggS") {
        return ogg(lesen).unwrap_or_default();
    }
    let mut a = if id3_laenge(&kopf) > 0 { id3v2(lesen, &kopf, groesse, bild) } else { Angaben::default() };
    if a.titel.is_empty() && groesse > 128 {
        let e = stueck(lesen, groesse - 128, 128);
        if e.len() == 128 && e.starts_with(b"TAG") {
            for (ziel, b) in [(&mut a.titel, &e[3..33]), (&mut a.kuenstler, &e[33..63]), (&mut a.album, &e[63..93])] {
                if ziel.is_empty() {
                    *ziel = lateinisch(b);
                }
            }
        }
    }
    a
}

fn id3v2(lesen: &mut Lesen, kopf: &[u8], groesse: u64, bild: bool) -> Angaben {
    let (version, merker) = (kopf[3], kopf[5]);
    let ende = (10 + sieben(&kopf[6..10])).min(groesse);
    // (2.2 mit diesem Merker: gepackt, dafür gab es nie ein Verfahren)
    if !(2..=4).contains(&version) || version == 2 && merker & 0x40 != 0 {
        return Angaben::default();
    }
    if version < 4 && merker & 0x80 != 0 {
        // Die Längen gelten für den zurückgerechneten Block
        let roh = (10, ende.max(10));
        let mut z = Zurueck::neu(lesen, roh);
        let mut a = rahmen(&mut |ab, puf| z.lesen(ab, puf), version, merker, (0, roh.1 - 10), bild);
        if let Some(Cover::Datei(ab, n)) = a.cover {
            a.cover = Some(Cover::Verschoben { roh, ab, n });
        }
        return a;
    }
    rahmen(lesen, version, merker, (10, ende), bild)
}

/// Wie weit gelesen ist: Stelle in der Datei, im zurückgerechneten Block, und
/// ob zuletzt ein FF kam.
#[derive(Clone, Copy)]
struct Stand {
    roh: u64,
    aus: u64,
    ff: bool,
}

/// Macht die „Unsynchronisation“ rückgängig (nach FF ist ein 00 eingeschoben)
/// – Stück für Stück, ohne den Block im Speicher zu halten.
struct Zurueck<'a, 'b> {
    lesen: &'a mut Lesen<'b>,
    roh: (u64, u64),
    stand: Stand,
    /// Stand am Anfang des letzten Abrufs: Ein Rahmen wird bis zu zweimal
    /// gelesen (Kopf, dann alles)
    zuvor: Stand,
    puf: Vec<u8>,
    puf_ab: u64,
}

impl<'a, 'b> Zurueck<'a, 'b> {
    fn neu(lesen: &'a mut Lesen<'b>, roh: (u64, u64)) -> Self {
        let stand = Stand { roh: roh.0, aus: 0, ff: false };
        Zurueck { lesen, roh, stand, zuvor: stand, puf: Vec::new(), puf_ab: 0 }
    }

    /// Nächstes Byte der Datei.
    fn byte(&mut self) -> Option<u8> {
        let an = self.stand.roh;
        if an < self.puf_ab || an >= self.puf_ab + self.puf.len() as u64 {
            self.puf = stueck(self.lesen, an, self.roh.1.saturating_sub(an).min(16 * 1024));
            self.puf_ab = an;
        }
        self.puf.get((an - self.puf_ab) as usize).copied()
    }

    /// Ab Stelle `ab` des zurückgerechneten Blocks.
    fn lesen(&mut self, ab: u64, ziel: &mut [u8]) -> usize {
        if ab < self.stand.aus {
            self.stand = if ab >= self.zuvor.aus { self.zuvor } else { Stand { roh: self.roh.0, aus: 0, ff: false } };
        }
        let mut n = 0;
        while n < ziel.len() {
            if n == 0 && self.stand.aus == ab {
                self.zuvor = self.stand;
            }
            let Some(b) = self.byte() else { break };
            let weg = self.stand.ff && b == 0;
            self.stand.ff = b == 0xFF;
            self.stand.roh += 1;
            if weg {
                continue;
            }
            if self.stand.aus >= ab {
                ziel[n] = b;
                n += 1;
            }
            self.stand.aus += 1;
        }
        n
    }
}

/// Beginnt bei `pos` ein Rahmen (vier Zeichen), Auffüllung oder das Ende?
fn rahmen_bei(lesen: &mut Lesen, pos: u64, ende: u64) -> bool {
    let k = stueck(lesen, pos, 4);
    pos == ende || pos < ende && (k.first() == Some(&0) || k.len() == 4 && k.iter().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()))
}

/// Die Rahmen von ID3v2 zwischen `pos` und `ende`.
fn rahmen(lesen: &mut Lesen, version: u8, merker: u8, (mut pos, ende): (u64, u64), bild: bool) -> Angaben {
    let mut a = Angaben::default();
    let mut vorne = false;
    let (nk, kopf_n) = if version == 2 { (3, 6) } else { (4, 10) };
    if version > 2 && merker & 0x40 != 0 {
        // erweiterter Kopf
        let b = stueck(lesen, pos, 4);
        pos += if version == 4 { sieben(&b) } else { 4 + gross(&b) };
    }
    for _ in 0..200 {
        let k = stueck(lesen, pos, kopf_n);
        if k.len() < kopf_n as usize || !k[..nk].iter().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()) {
            break; // Auffüllung oder kaputt
        }
        let (n, art) = match version {
            2 => (gross(&k[3..6]), 0),
            3 => (gross(&k[4..8]), k[9]),
            // manche Programme schreiben auch hier gewöhnliche Zahlen: Es gilt
            // die, hinter der es weitergeht
            _ => {
                let (s, g) = (sieben(&k[4..8]), gross(&k[4..8]));
                let ab = pos + kopf_n;
                let gewoehnlich = s != g && (k[4..8].iter().any(|b| b & 0x80 != 0) || !rahmen_bei(lesen, ab + s, ende) && rahmen_bei(lesen, ab + g, ende));
                (if gewoehnlich { g } else { s }, k[9])
            }
        };
        pos += kopf_n;
        let (mut ab, mut rest) = (pos, n);
        pos += n;
        if pos > ende {
            break;
        }
        // gepackt oder verschlüsselt: weiter; Zusätze vor dem Inhalt weg
        let (zu, vor) = match version {
            3 => (art & 0xC0 != 0, u64::from(art >> 5 & 1)),
            4 => (art & 0x0C != 0, u64::from(art >> 6 & 1) + 4 * u64::from(art & 1)),
            _ => (false, 0),
        };
        if zu || rest <= vor {
            continue;
        }
        ab += vor;
        rest -= vor;
        let zurueck = version == 4 && (art & 2 != 0 || merker & 0x80 != 0);
        let holen = |lesen: &mut Lesen, max: u64| {
            if !zurueck {
                return stueck(lesen, ab, rest.min(max));
            }
            let mut z = Zurueck::neu(lesen, (ab, ab + rest));
            stueck(&mut |ab, puf| z.lesen(ab, puf), 0, rest.min(max))
        };
        match &k[..nk] {
            b"TIT2" | b"TT2" => a.titel = text(&holen(lesen, 1024)),
            b"TPE1" | b"TP1" => a.kuenstler = text(&holen(lesen, 1024)),
            b"TALB" | b"TAL" => a.album = text(&holen(lesen, 1024)),
            b"APIC" | b"PIC" if bild => {
                let Some((bild, art)) = bildkopf(&holen(lesen, 1024), version == 2) else { continue };
                // das Bild der Vorderseite vor allen anderen
                if a.cover.is_some() && (vorne || art != 3) || bild as u64 >= rest {
                    continue;
                }
                let (bild, n) = (bild as u64, rest - bild as u64);
                a.cover = Some(if zurueck { Cover::Verschoben { roh: (ab, ab + rest), ab: bild, n } } else { Cover::Datei(ab + bild, n) });
                vorne = art == 3;
            }
            _ => {}
        }
    }
    a
}

/// Anfang des Bilds und seine Art (3 = Vorderseite) in einem Bildrahmen.
fn bildkopf(d: &[u8], kurz: bool) -> Option<(usize, u8)> {
    // Zeichensatz, Bildformat (2.2: drei Buchstaben, sonst Text bis 0), Art,
    // Beschreibung – die endet nicht überall richtig: nach dem Bild suchen
    let art = if kurz { 4 } else { 2 + d.get(1..)?.iter().position(|&b| b == 0)? };
    let ab = art + 1;
    let i = d.get(ab..)?.windows(4).position(|w| w.starts_with(&[0xFF, 0xD8, 0xFF]) || w == b"\x89PNG")?;
    Some((ab + i, d[art]))
}

/// Textrahmen: Zeichensatz, dann ein oder mehrere Texte.
fn text(d: &[u8]) -> String {
    let Some((&art, d)) = d.split_first() else { return String::new() };
    let s = match art {
        1 | 2 => utf16(d),
        3 => String::from_utf8_lossy(d).into_owned(),
        _ => return lateinisch(d),
    };
    texte(&s)
}

/// UTF-16, die Marke am Anfang sagt, in welcher Reihenfolge.
fn utf16(d: &[u8]) -> String {
    let klein = d.starts_with(&[0xFF, 0xFE]);
    let d = if klein || d.starts_with(&[0xFE, 0xFF]) { &d[2..] } else { d };
    let u: Vec<u16> = d.chunks_exact(2).map(|p| if klein { u16::from_le_bytes([p[0], p[1]]) } else { u16::from_be_bytes([p[0], p[1]]) }).collect();
    String::from_utf16_lossy(&u)
}

/// Text einer Datei oder Antwort aus dem Netz, die kein UTF-8 ist: So
/// speichern ältere Programme unter Windows (Editor, Tabellen als CSV), und
/// statt der Umlaute stünden Kästchen da. Kommen vor der ersten falschen Stelle schon Umlaute in UTF-8 vor, ist
/// sie nur beschädigt oder abgeschnitten.
pub fn fremder_text(d: &[u8]) -> String {
    match core::str::from_utf8(d) {
        _ if d.starts_with(&[0xFF, 0xFE]) || d.starts_with(&[0xFE, 0xFF]) => utf16(d),
        Err(e) if e.error_len().is_some() && d[..e.valid_up_to()].is_ascii() => windows(d),
        _ => String::from_utf8_lossy(d).into_owned(),
    }
}

/// Mehrere Werte trennt ein Nullzeichen.
fn texte(s: &str) -> String {
    s.split('\0').map(|t| t.trim_matches(|c: char| c.is_whitespace() || c == '\u{FEFF}')).filter(|t| !t.is_empty()).collect::<Vec<_>>().join(", ")
}

fn lateinisch(d: &[u8]) -> String {
    texte(&windows(d))
}

/// Latin-1, mit den Zeichen, die Windows an dessen freie Stellen setzt.
fn windows(d: &[u8]) -> String {
    let zeichen = |b: &u8| match b {
        0x80 => '€',
        0x84 => '„',
        0x85 => '…',
        0x91 => '‘',
        0x92 => '’',
        0x93 => '“',
        0x94 => '”',
        0x96 => '–',
        0x97 => '—',
        _ => char::from(*b),
    };
    d.iter().map(zeichen).collect()
}

/// Der Inhalt eines Ogg-Stroms ab einer Seite: Zwischen den Stücken stehen
/// die Köpfe der Seiten (ein grosses Bild in den Kommentaren geht über viele).
struct Seiten<'a, 'b> {
    lesen: &'a mut Lesen<'b>,
    pos: u64,
    /// so viel Inhalt hat die Seite noch
    rest: u64,
    strom: Option<Vec<u8>>,
}

impl Seiten<'_, '_> {
    /// Zur nächsten Seite dieses Stroms.
    fn weiter(&mut self) -> Option<()> {
        for _ in 0..64 {
            self.pos += self.rest;
            let k = stueck(self.lesen, self.pos, 27);
            if k.len() < 27 || !k.starts_with(b"OggS") {
                return None;
            }
            let laengen = stueck(self.lesen, self.pos + 27, u64::from(k[26]));
            self.pos += 27 + u64::from(k[26]);
            self.rest = laengen.iter().map(|&l| u64::from(l)).sum();
            if self.strom.get_or_insert_with(|| k[14..18].to_vec())[..] == k[14..18] && self.rest > 0 {
                return Some(());
            }
        }
        None
    }

    /// `n` Bytes überspringen; mit `ziel` hineinlesen.
    fn nehmen(&mut self, mut n: u64, mut ziel: Option<&mut Vec<u8>>) -> Option<()> {
        while n > 0 {
            if self.rest == 0 {
                self.weiter()?;
            }
            let k = n.min(self.rest);
            if let Some(z) = &mut ziel {
                let s = stueck(self.lesen, self.pos, k);
                if s.len() as u64 != k {
                    return None;
                }
                z.extend(s);
            }
            self.pos += k;
            self.rest -= k;
            n -= k;
        }
        Some(())
    }

    fn holen(&mut self, n: u64) -> Option<Vec<u8>> {
        let mut v = Vec::new();
        self.nehmen(n, Some(&mut v)).map(|()| v)
    }

    fn zahl(&mut self) -> Option<u64> {
        self.holen(4).map(|b| u64::from(u32::from_le_bytes([b[0], b[1], b[2], b[3]])))
    }
}

/// Kommentare von Ogg Vorbis.
fn ogg(lesen: &mut Lesen) -> Option<Angaben> {
    // Die Seite, auf der sie beginnen, steht am Anfang der Datei
    let d = stueck(lesen, 0, 16 * 1024);
    let p = d.windows(7).position(|w| w == b"\x03vorbis")?;
    let pos = d[..p].windows(4).rposition(|w| w == b"OggS")? as u64;
    drop(d);
    let mut s = Seiten { lesen, pos, rest: 0, strom: None };
    s.weiter()?;
    s.nehmen((p as u64).checked_sub(s.pos)? + 7, None)?;
    let hersteller = s.zahl()?;
    s.nehmen(hersteller, None)?;
    let n = s.zahl()?;
    let mut a = Angaben::default();
    for _ in 0..n.min(100) {
        let Some(k) = s.zahl() else { break };
        if k > 1024 {
            // ein Bild oder ein Liedtext
            if s.nehmen(k, None).is_none() {
                break;
            }
            continue;
        }
        let Some(b) = s.holen(k) else { break };
        let s = String::from_utf8_lossy(&b);
        let Some((name, wert)) = s.split_once('=') else { continue };
        let ziel = match name.to_ascii_uppercase().as_str() {
            "TITLE" => &mut a.titel,
            "ARTIST" => &mut a.kuenstler,
            "ALBUM" => &mut a.album,
            _ => continue,
        };
        if ziel.is_empty() {
            *ziel = texte(wert);
        }
    }
    Some(a)
}

/// Titel und Interpret aus dem Dateinamen (ohne Endung):
/// „01 - Interpret - Titel“, „Interpret - Titel“, sonst nur der Titel.
pub fn aus_dateiname(name: &str) -> (String, String) {
    let mut teile: Vec<&str> = name.split(" - ").map(str::trim).filter(|t| !t.is_empty()).collect();
    if teile.len() > 1 && teile[0].len() <= 3 && teile[0].bytes().all(|b| b.is_ascii_digit()) {
        teile.remove(0);
    }
    match teile[..] {
        [] => (name.into(), String::new()),
        [titel] => (titel.into(), String::new()),
        [kuenstler, ref titel @ ..] => (titel.join(" - "), kuenstler.into()),
    }
}

/// Zum Anzeigen. Leer, wenn die Schrift die meisten Zeichen nicht kennt
/// (Japanisch, Arabisch …): Es blieben nur Lücken.
fn lesbar(s: &str) -> String {
    let zeichen = |s: &str| s.chars().filter(|c| !c.is_whitespace()).count();
    let aus = crate::rss::darstellbar(s);
    if zeichen(&aus) * 2 < zeichen(s) { String::new() } else { aus.split_whitespace().collect::<Vec<_>>().join(" ") }
}

/// Z172: Titel und Interpret aus dem Dateinamen, zum Anzeigen – ein Titel
/// steht immer da.
fn aus_dateiname_lesbar(name: &str) -> Zeile {
    let (titel, kuenstler) = aus_dateiname(name);
    let titel = [lesbar(&titel), crate::rss::darstellbar(name).trim().to_string()].into_iter().find(|t| !t.is_empty());
    (titel.unwrap_or_else(|| kern::sprache::t("Unknown title", "Unbekannter Titel").into()), lesbar(&kuenstler))
}

/// Was in der Datei steht, zum Anzeigen; was fehlt, kommt aus dem Namen.
fn ergaenzt(mut a: Angaben, name: &str) -> Angaben {
    for s in [&mut a.titel, &mut a.kuenstler, &mut a.album] {
        *s = lesbar(s);
    }
    if a.titel.is_empty() {
        let (titel, kuenstler) = aus_dateiname_lesbar(name);
        a.titel = titel;
        if a.kuenstler.is_empty() {
            a.kuenstler = kuenstler;
        }
    }
    a
}

/// Angaben der Datei `pfad`, zum Anzeigen; was fehlt, kommt aus dem Namen.
pub fn lesen(pfad: &str, name: &str, bild: bool) -> Angaben {
    let mut info = [0u8; 40];
    let mut a = Angaben::default();
    if datei::info(pfad, &mut info) == datei::OK {
        let groesse = u64::from_le_bytes(info[32..40].try_into().unwrap_or([0; 8]));
        // Kurzes aus einem Puffer: Jeder Zugriff öffnet die Datei neu
        let (mut vorrat, mut vorrat_ab) = (Vec::new(), 0);
        let gepuffert = |ab: u64, puf: &mut [u8]| {
            if puf.len() > 1024 {
                return aus_datei(pfad, ab, puf);
            }
            let da = |v: &Vec<u8>, v_ab: u64| ab >= v_ab && ab + puf.len() as u64 <= v_ab + v.len() as u64;
            if !da(&vorrat, vorrat_ab) {
                vorrat = stueck(&mut |ab, puf| aus_datei(pfad, ab, puf), ab, 4 * 1024);
                vorrat_ab = ab;
            }
            let rest = vorrat.get((ab - vorrat_ab) as usize..).unwrap_or_default();
            let n = rest.len().min(puf.len());
            puf[..n].copy_from_slice(&rest[..n]);
            n
        };
        a = angaben(&mut { gepuffert }, groesse, bild);
    }
    ergaenzt(a, name)
}

pub(crate) fn aus_datei(pfad: &str, ab: u64, puf: &mut [u8]) -> usize {
    let (c, n) = datei::lesen(pfad, ab, puf);
    if c == datei::OK || c == datei::EOF { n as usize } else { 0 }
}

// ------------------------------------------------------------------ Liste

/// Titel und Interpret.
pub type Zeile = (String, String);

#[derive(Default)]
struct Auftraege {
    /// (Nummer, Pfad, Name ohne Endung); der letzte kommt zuerst dran
    wunsch: Vec<(usize, String, String)>,
    fertig: Vec<(usize, Zeile)>,
    faden: bool,
}

/// Z139: Liest für die Titelliste nebenher, was in den Dateien steht – nur
/// die Zeilen, die zu sehen sind.
#[derive(Default)]
pub struct Listenleser {
    gemeinsam: Arc<Mutex<Auftraege>>,
    zeilen: Vec<(Option<Zeile>, bool)>,
}

impl Listenleser {
    /// Bekannt, oder bis dahin aus dem Dateinamen.
    pub fn zeile(&self, i: usize, name: &str) -> Zeile {
        self.zeilen.get(i).and_then(|z| z.0.clone()).unwrap_or_else(|| aus_dateiname_lesbar(name))
    }

    /// Diese Zeilen sind zu sehen: lesen, was noch fehlt; was inzwischen
    /// weggerollt ist, nicht mehr.
    pub fn wuenschen(&mut self, sichtbar: &[usize], datei: impl Fn(usize) -> (String, String)) {
        let mut g = halten(&self.gemeinsam);
        let weg = g.wunsch.extract_if(.., |w| !sichtbar.contains(&w.0));
        weg.for_each(|w| self.zeilen[w.0].1 = false);
        for &i in sichtbar.iter().rev() {
            if self.zeilen.len() <= i {
                self.zeilen.resize(i + 1, (None, false));
            }
            if !core::mem::replace(&mut self.zeilen[i].1, true) {
                let (pfad, name) = datei(i);
                g.wunsch.push((i, pfad, name));
            }
        }
        if g.wunsch.is_empty() || core::mem::replace(&mut g.faden, true) {
            return;
        }
        drop(g);
        let gemeinsam = self.gemeinsam.clone();
        let faden = move || {
            loop {
                let Some((i, pfad, name)) = ({
                    let mut g = halten(&gemeinsam);
                    let w = g.wunsch.pop();
                    g.faden = w.is_some();
                    w
                }) else {
                    return;
                };
                let a = lesen(&pfad, &name, false);
                halten(&gemeinsam).fertig.push((i, (a.titel, a.kuenstler)));
            }
        };
        if sys::faden(64, Box::new(faden)) < 0 {
            // (dann bleibt es bei den Dateinamen)
            let mut g = halten(&self.gemeinsam);
            g.faden = false;
            g.wunsch.clear();
        }
    }

    pub fn gelesen(&self) -> u32 {
        self.zeilen.iter().filter(|z| z.0.is_some()).count() as u32
    }

    /// Wird noch gelesen, oder liegt etwas bereit?
    pub fn laeuft(&self) -> bool {
        let g = halten(&self.gemeinsam);
        g.faden || !g.fertig.is_empty()
    }

    /// Gelesenes übernehmen: die Zeilen, die dadurch anders aussehen.
    pub fn abholen(&mut self, name: impl Fn(usize) -> String) -> Vec<usize> {
        let fertig = core::mem::take(&mut halten(&self.gemeinsam).fertig);
        let mut anders = Vec::new();
        for (i, z) in fertig {
            if self.zeile(i, &name(i)) != z {
                anders.push(i);
            }
            self.zeilen[i].0 = Some(z);
        }
        anders
    }
}

/// Mit dem Programm hört auch das Lesen auf.
impl Drop for Listenleser {
    fn drop(&mut self) {
        halten(&self.gemeinsam).wunsch.clear();
    }
}

// ------------------------------------------------------------------ Cover

/// Seite des Covers im Player und auf Insel und Sperrbildschirm.
pub const SEITE: i32 = 68;
pub const SEITE_KLEIN: i32 = 40;

/// Fertiges Cover in beiden Grössen (Gerätepunkte).
pub struct Bild {
    pub gross: Vec<u16>,
    pub klein: Vec<u16>,
}

impl Cover {
    /// Grösse der Bilddatei.
    pub fn laenge(&self) -> u64 {
        match self {
            Cover::Datei(_, n) | Cover::Verschoben { n, .. } => *n,
            Cover::Speicher(d) => d.len() as u64,
        }
    }

    /// Lesbar machen: Ein verschobenes Bild kommt in den Speicher, wenn es
    /// hineinpasst.
    pub fn holen(self, pfad: &str) -> Option<Cover> {
        let Cover::Verschoben { roh, ab, n } = self else { return Some(self) };
        if n > SPEICHER_MAX.min(crate::kleinbild::frei(RESERVE)) {
            return None;
        }
        let mut lesen = |ab: u64, puf: &mut [u8]| aus_datei(pfad, ab, puf);
        let mut z = Zurueck::neu(&mut lesen, roh);
        Some(Cover::Speicher(stueck(&mut |ab, puf| z.lesen(ab, puf), ab, n)))
    }

    /// Aus der Bilddatei ab `ab` lesen; `pfad` ist die Musikdatei.
    pub fn lesen(&self, pfad: &str, ab: u64, puf: &mut [u8]) -> usize {
        match self {
            Cover::Datei(von, n) => {
                let rest = n.saturating_sub(ab).min(puf.len() as u64) as usize;
                aus_datei(pfad, von + ab, &mut puf[..rest])
            }
            Cover::Verschoben { .. } => 0,
            Cover::Speicher(d) => {
                let rest = d.get(ab as usize..).unwrap_or_default();
                let n = rest.len().min(puf.len());
                puf[..n].copy_from_slice(&rest[..n]);
                n
            }
        }
    }
}

/// `halt`: Es soll aufhören (das Ergebnis gilt dann nicht).
fn dekodieren(pfad: &str, c: Cover, halt: &dyn Fn() -> bool) -> Option<Bild> {
    let c = c.holen(pfad)?;
    let lesen = |ab: u64, puf: &mut [u8]| if halt() { 0 } else { c.lesen(pfad, ab, puf) };
    let mut kopf = vec![0u8; 32 * 1024];
    let n = lesen(0, &mut kopf);
    kopf.truncate(n);
    if !matches!(dekoder::format(&kopf)?, Format::Jpeg | Format::Png) {
        return None;
    }
    // möglichst stark verkleinern, es muss nur die Fläche füllen
    let (w, h) = dekoder::masse(&kopf).map_or((0, 0), |(w, h)| (u64::from(w), u64::from(h)));
    drop(kopf);
    let seite = kern::mass::punkte(SEITE) as u64;
    let max_px = (w.div_ceil(8) * h.div_ceil(8)).clamp(4 * seite * seite, crate::bildbetrachter::MAX_PIXEL);
    // dem Spieler bleiben 256 KB
    let frei = sys::programm_speicher_frei().map_or(16 << 20, |f| f as u64).saturating_sub(256 * 1024);
    let b: Rgba = dekoder::verkleinert(lesen, max_px, frei).ok()?.bild;
    (b.w > 0 && b.h > 0).then(|| Bild { gross: crate::shell::fuellend_quadrat(&b, SEITE), klein: crate::shell::fuellend_quadrat(&b, SEITE_KLEIN) })
}

#[derive(Default)]
struct Auftrag {
    wunsch: Option<(String, Cover)>,
    /// `Some(None)`: das Bild war nicht lesbar
    fertig: Option<Option<Bild>>,
    nr: u32,
    faden: bool,
}

/// Lädt nebenher das Cover des laufenden Titels.
#[derive(Default)]
pub struct Coverlader(Arc<Mutex<Auftrag>>);

fn halten<T>(g: &Mutex<T>) -> MutexGuard<'_, T> {
    g.lock().unwrap_or_else(|e| e.into_inner())
}

impl Coverlader {
    /// Dieses Cover laden; was noch unterwegs ist, gilt nicht mehr.
    pub fn laden(&self, pfad: &str, c: Cover) {
        let mut g = halten(&self.0);
        g.nr += 1;
        g.fertig = None;
        g.wunsch = Some((pfad.into(), c));
        if core::mem::replace(&mut g.faden, true) {
            return;
        }
        drop(g);
        let gemeinsam = self.0.clone();
        if sys::faden(96, Box::new(move || lader(&gemeinsam))) < 0 {
            let mut g = halten(&self.0);
            (g.faden, g.wunsch) = (false, None);
            g.fertig = Some(None);
        }
    }

    pub fn verwerfen(&self) {
        let mut g = halten(&self.0);
        g.nr += 1;
        (g.wunsch, g.fertig) = (None, None);
    }

    /// Es kommt noch etwas: bald [`Self::abholen`].
    pub fn laeuft(&self) -> bool {
        let g = halten(&self.0);
        g.faden || g.fertig.is_some()
    }

    /// Fertig geworden? (`Some(None)`: kein lesbares Bild)
    pub fn abholen(&self) -> Option<Option<Bild>> {
        halten(&self.0).fertig.take()
    }
}

impl Drop for Coverlader {
    fn drop(&mut self) {
        self.verwerfen();
    }
}

fn lader(g: &Mutex<Auftrag>) {
    loop {
        let (nr, pfad, c) = {
            let mut g = halten(g);
            match g.wunsch.take() {
                Some((p, c)) => (g.nr, p, c),
                None => {
                    g.faden = false;
                    return;
                }
            }
        };
        let b = dekodieren(&pfad, c, &|| halten(g).nr != nr);
        let mut g = halten(g);
        if g.nr == nr {
            g.fertig = Some(b);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn aus(d: &[u8]) -> Angaben {
        angaben(
            &mut |ab, puf| {
                let r = d.get(ab as usize..).unwrap_or_default();
                let n = r.len().min(puf.len());
                puf[..n].copy_from_slice(&r[..n]);
                n
            },
            d.len() as u64,
            true,
        )
    }

    fn sieben_aus(n: usize) -> [u8; 4] {
        [21, 14, 7, 0].map(|s| (n >> s & 0x7F) as u8)
    }

    fn rahmen_neu(version: u8, name: &str, inhalt: &[u8]) -> Vec<u8> {
        let mut v = name.as_bytes().to_vec();
        let n = inhalt.len();
        match version {
            2 => v.extend(&(n as u32).to_be_bytes()[1..]),
            3 => v.extend((n as u32).to_be_bytes()),
            _ => v.extend(sieben_aus(n)),
        }
        if version > 2 {
            v.extend([0, 0]);
        }
        v.extend(inhalt);
        v
    }

    fn id3(version: u8, merker: u8, rahmen: &[Vec<u8>]) -> Vec<u8> {
        let mut r = rahmen.concat();
        r.extend([0; 40]);
        let mut v = vec![b'I', b'D', b'3', version, 0, merker];
        v.extend(sieben_aus(r.len()));
        v.extend(r);
        v
    }

    const JPEG: [u8; 8] = [0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3, 4];

    fn apic(art: u8, bild: &[u8]) -> Vec<u8> {
        [b"\0image/jpeg\0".as_slice(), &[art], b"Cover\0", bild].concat()
    }

    #[test]
    fn id3_alle_fassungen() {
        let utf16 = |s: &str| -> Vec<u8> { [vec![1, 0xFF, 0xFE], s.encode_utf16().flat_map(u16::to_le_bytes).collect()].concat() };
        for v in [3, 4] {
            let d = id3(v, 0, &[rahmen_neu(v, "TIT2", &utf16("Grüße")), rahmen_neu(v, "TXXX", b"\0x\0y"), rahmen_neu(v, "TPE1", b"\0Caf\xE9 \x96 Trio\0"), rahmen_neu(v, "TALB", "\u{3}Älbum".as_bytes()), rahmen_neu(v, "APIC", &apic(4, b"\x89PNG....")), rahmen_neu(v, "APIC", &apic(3, &JPEG))]);
            let a = aus(&d);
            assert_eq!((a.titel.as_str(), a.kuenstler.as_str(), a.album.as_str()), ("Grüße", "Café – Trio", "Älbum"), "2.{v}");
            // die Vorderseite, nicht das erste Bild
            let Some(Cover::Datei(ab, n)) = a.cover else { panic!("{:?}", a.cover) };
            assert_eq!(&d[ab as usize..(ab + n) as usize], JPEG);
        }
        let d = id3(2, 0, &[rahmen_neu(2, "TT2", b"\0Lied"), rahmen_neu(2, "TP1", b"\0Band"), rahmen_neu(2, "PIC", &[b"\0JPG\x03\0".as_slice(), &JPEG].concat())]);
        let a = aus(&d);
        assert_eq!((a.titel.as_str(), a.kuenstler.as_str()), ("Lied", "Band"));
        assert!(matches!(a.cover, Some(Cover::Datei(_, 8))));
        assert_eq!(id3_laenge(&d), d.len() as u64);
    }

    #[test]
    fn unsynchronisiert() {
        // im Bild steht FF 00: gespeichert als FF 00 00
        let bild = [0xFF, 0xD8, 0xFF, 0xE0, 0xFF, 0, 7, 8];
        let sync = |d: &[u8]| -> Vec<u8> {
            let mut v = Vec::new();
            for (i, &b) in d.iter().enumerate() {
                v.push(b);
                if b == 0xFF && d.get(i + 1).is_none_or(|&n| n == 0 || n >= 0xE0) {
                    v.push(0);
                }
            }
            v
        };
        // 2.3: der ganze Block, Längen gelten für das Original
        let innen = [rahmen_neu(3, "TIT2", b"\0Eins"), rahmen_neu(3, "APIC", &apic(3, &bild)), rahmen_neu(3, "TPE1", b"\0Zwei")].concat();
        let a = aus(&id3(3, 0x80, &[sync(&innen)]));
        let holen = |d: &[u8], c: Option<Cover>| {
            let Some(Cover::Verschoben { roh, ab, n }) = c else { panic!("{c:?}") };
            let mut lesen = |ab: u64, puf: &mut [u8]| {
                let r = d.get(ab as usize..).unwrap_or_default();
                let n = r.len().min(puf.len());
                puf[..n].copy_from_slice(&r[..n]);
                n
            };
            let mut z = Zurueck::neu(&mut lesen, roh);
            stueck(&mut |ab, puf| z.lesen(ab, puf), ab, n)
        };
        assert_eq!((a.titel.as_str(), a.kuenstler.as_str()), ("Eins", "Zwei"));
        assert_eq!(holen(&id3(3, 0x80, &[sync(&innen)]), a.cover), bild);
        // 2.4: je Rahmen, Längen gelten für das Gespeicherte
        let d = id3(4, 0x80, &[rahmen_neu(4, "APIC", &sync(&apic(3, &bild))), rahmen_neu(4, "TIT2", b"\0Eins")]);
        let a = aus(&d);
        assert_eq!(a.titel, "Eins");
        assert_eq!(holen(&d, a.cover), bild);
        // grosses Bild davor: Was dahinter steht, fehlt auch der Liste nicht
        let viel: Vec<u8> = (0..300_000u32).map(|i| if i % 3 == 0 { 0xFF } else { (i % 7) as u8 }).collect();
        let gross = [&bild[..], &viel].concat();
        let innen = [rahmen_neu(3, "APIC", &apic(3, &gross)), rahmen_neu(3, "TIT2", b"\0Danach")].concat();
        let d = id3(3, 0x80, &[sync(&innen)]);
        let a = aus(&d);
        assert_eq!(a.titel, "Danach");
        assert!(holen(&d, a.cover) == gross);
    }

    /// 2.4 mit gewöhnlichen statt 7-Bit-Zahlen, auch wenn kein Byte über 7F
    /// liegt.
    #[test]
    fn gewoehnliche_laengen() {
        let bild = [&JPEG[..], &vec![7; 76_869 - 26]].concat();
        let inhalt = apic(3, &bild);
        for laenge in [(inhalt.len() as u32).to_be_bytes(), sieben_aus(inhalt.len())] {
            let r = [b"APIC".as_slice(), &laenge, &[0, 0], &inhalt].concat();
            let a = aus(&id3(4, 0, &[r, rahmen_neu(4, "TIT2", b"\0Danach")]));
            assert_eq!(a.titel, "Danach");
            assert!(matches!(a.cover, Some(Cover::Datei(_, n)) if n == bild.len() as u64), "{:?}", a.cover);
        }
    }

    fn ogg_seite(strom: u8, inhalt: &[u8]) -> Vec<u8> {
        let mut laengen = vec![255u8; inhalt.len() / 255];
        if laengen.len() < 255 {
            laengen.push((inhalt.len() % 255) as u8);
        }
        [b"OggS\0\0".as_slice(), &[0; 8], &[strom, 0, 0, 0], &[0; 8], &[laengen.len() as u8], &laengen, inhalt].concat()
    }

    /// Ogg: Ein Bild in den Kommentaren geht über mehrere Seiten; der Titel
    /// steht dahinter.
    #[test]
    fn ogg_mit_bild() {
        let komm = |s: &[u8]| [&(s.len() as u32).to_le_bytes(), s].concat();
        let bild = [b"METADATA_BLOCK_PICTURE=".as_slice(), &vec![b'A'; 150_000]].concat();
        let paket = [b"\x03vorbis".as_slice(), &komm(b"Test"), &4u32.to_le_bytes(), &komm(b"ALBUM=Platte"), &komm(b"artist=Band"), &komm(&bild), &komm(b"TITLE=Lied")].concat();
        let mut d = Vec::new();
        for (strom, inhalt) in std::iter::once((7u8, &b"\x01vorbis und so weiter"[..])).chain(paket.chunks(255 * 255).map(|c| (7, c))) {
            // dazwischen Seiten eines anderen Stroms
            d.extend(ogg_seite(9, b"fremd"));
            d.extend(ogg_seite(strom, inhalt));
        }
        let a = aus(&d);
        assert_eq!((a.titel.as_str(), a.kuenstler.as_str(), a.album.as_str()), ("Lied", "Band", "Platte"));
        // abgeschnitten: was davor steht, gilt
        let a = aus(&d[..90_000]);
        assert_eq!((a.titel.as_str(), a.kuenstler.as_str()), ("", "Band"));
    }

    #[test]
    fn v1_ogg_und_dateiname() {
        let mut d = vec![0u8; 300];
        d.extend(b"TAG");
        for s in ["Altes Lied", "Alte Band", "Altes Album"] {
            let mut f = [b' '; 30];
            f[..s.len()].copy_from_slice(s.as_bytes());
            d.extend(f);
        }
        d.extend([0; 35]);
        let a = aus(&d);
        assert_eq!((a.titel.as_str(), a.kuenstler.as_str(), a.album.as_str()), ("Altes Lied", "Alte Band", "Altes Album"));

        let mut d = b"\x03vorbis".to_vec();
        for (i, s) in ["Encoder", "", "artist=Bänd", "TITLE=Lied = gut"].iter().enumerate() {
            if i == 1 {
                d.extend(2u32.to_le_bytes());
                continue;
            }
            d.extend((s.len() as u32).to_le_bytes());
            d.extend(s.as_bytes());
        }
        let a = aus(&[ogg_seite(1, b"\x01vorbis...."), ogg_seite(1, &d)].concat());
        assert_eq!((a.titel.as_str(), a.kuenstler.as_str()), ("Lied = gut", "Bänd"));

        let n = |s: &str| {
            let (t, k) = aus_dateiname(s);
            format!("{t}|{k}")
        };
        assert_eq!([n("Band - Lied"), n("07 - Band - Lied - live"), n("07 - Lied"), n("Testton 1"), n(" - ")], ["Lied|Band", "Lied - live|Band", "Lied|", "Testton 1|", " - |"]);
    }

    /// Z172: Kennt die Schrift die Zeichen nicht, steht der Dateiname da.
    #[test]
    fn fremde_schrift() {
        let f = |titel: &str, kuenstler: &str, name: &str| {
            let a = ergaenzt(Angaben { titel: titel.into(), kuenstler: kuenstler.into(), ..Default::default() }, name);
            format!("{}|{}", a.titel, a.kuenstler)
        };
        assert_eq!(f("夜に駆ける", "YOASOBI", "01 - Yoru ni Kakeru"), "Yoru ni Kakeru|YOASOBI");
        assert_eq!(f("夜に駆ける 2", "", "Band - Lied"), "Lied|Band");
        assert_eq!(f("夜に駆ける", "", "03 夜に駆ける"), "03|");
        assert_eq!(f("夜に駆ける", "", "夜に駆ける"), "Unknown title|");
        // einzelne unbekannte Zeichen stören nicht
        assert_eq!(f("Lied ♥ Zwei", "Bänd", "x"), "Lied Zwei|Bänd");
    }

    /// Kaputte Dateien: kein Absturz, keine Endlosschleife.
    #[test]
    fn kaputt() {
        let gut = id3(3, 0, &[rahmen_neu(3, "TIT2", b"\0Lied"), rahmen_neu(3, "APIC", &apic(3, &JPEG))]);
        let mut zufall = 7u32;
        for i in 0..4000 {
            let mut d = gut.clone();
            for _ in 0..1 + i % 4 {
                zufall = zufall.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let p = zufall as usize >> 8;
                let n = d.len();
                d[p % n] = zufall as u8;
            }
            d.truncate(d.len() - i % 50);
            if let Some(Cover::Datei(ab, n)) = aus(&d).cover {
                assert!(ab + n <= d.len() as u64 + 50);
            }
            d[..4].copy_from_slice(b"OggS");
            aus(&d);
        }
    }
}
