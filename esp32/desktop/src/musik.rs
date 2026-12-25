//! A5: Musikplayer (Auftrag Abschnitt 5) – MP3 von der SD-Karte über den
//! Lautsprecher (Ringpuffer [`kern::ton`] → Audio-Faden der Firmware →
//! I²S → ES8311).
//!
//! Links die MP3-Dateien des Ordners, rechts Titel, Zeit, Fortschritt, runde
//! Tasten (voriger, Pause/Weiter, nächster) und die Lautstärke. Nach dem Ende
//! eines Titels kommt der nächste. Aussen zwei Umschalter: Zufall (gemischte
//! Reihenfolge, jeder Titel einmal) und Wiederholen (aus / alle / Titel).
//! Dekodiert wird mit `nanomp3` (Port von minimp3) aus der Datei in Stücken
//! (nie ganz im Speicher), umgerechnet auf die Abtastrate des Tons
//! ([`kern::ton::RATE`]), Lautstärke aus den Einstellungen.
//!
//! Titel, Interpret und Cover stehen in den Dateien ([`crate::musikinfo`]).
//!
//! Ordner: Argument (Ordner oder MP3-Datei – der Dateimanager öffnet .mp3
//! damit), sonst `/sd0/1/ESP32-OS/Musik`, ohne SD-Karte `/rd/1/Musik`
//! (interne Partition).

use crate::dateimanager;
use crate::musikinfo::{self, Angaben, Coverlader, Listenleser, SEITE};
use crate::spulen;
use crate::ui::{self, Art, Bildlauf, Lage, Schrift, Zeichen, Zug, Zugbild};
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use kern::grafik::Clip;
use kern::sprache::t;
use kern::{datei, sys};
use std::io::{Read, Seek, SeekFrom};

// Fenster (auch für das Internetradio)
pub const FX: i32 = 10;
pub const FY: i32 = 4;
pub const FW: i32 = 620;
pub const FH: i32 = 306;
/// Arbeitsbereich: Breite.
const IW: i32 = FW - 10;
/// Liste links (Arbeitsbereich-Koordinaten).
const LISTE: Lage = (8, 4, 224, 241);
/// Zeilen ≥ 7 mm (1 px = 0,173 mm)
pub(crate) const ZEILE_H: i32 = 42;
/// Rechte Seite: x, Breite
pub(crate) const RX: i32 = 248;
pub(crate) const RW: i32 = 354;
/// Streifen für Fortschritt, Zeiten und Meldung: jede Sekunde neu.
pub(crate) const STREIFEN: Lage = (RX, 78, RW, 32);
/// Mitte der runden Tasten: y; x und Halbmesser von voriger, Start, nächster
const TASTEN_Y: i32 = 154;
/// Reihe der Tasten; dahinter das Klangbild (Z96).
pub(crate) const MITTE: Lage = (RX, TASTEN_Y - 38, RW, 76);
const START: (i32, i32) = (RX + RW / 2, 32);
const NEBEN: (i32, i32) = (78, 26);
/// Lautstärkeregler: Fläche für den Finger.
const REGLER: Lage = (RX + 32, 201, RW - 32 - WERT - 4, 44);
/// Breite für „100 %“ daneben.
const WERT: i32 = 54;

pub const K_ZURUECK: u32 = 2;
pub const K_SPIELEN: u32 = 3;
pub const K_NAECHSTER: u32 = 4;
pub const K_ZUFALL: u32 = 5;
pub const K_WIEDERHOLEN: u32 = 6;
pub const K_TITEL: u32 = 100;

/// Zustand für Tests und das Board-Log: Titel, spielt, Sekunde.
static TITEL: crate::Textmerker = crate::Textmerker::neu();
/// Z137: Name und Interpret, wie sie angezeigt werden.
static NAME: crate::Textmerker = crate::Textmerker::neu();
static INTERPRET: crate::Textmerker = crate::Textmerker::neu();
const KLEIN: usize = (musikinfo::SEITE_KLEIN * musikinfo::SEITE_KLEIN) as usize;
/// Kleines Cover für Insel und Sperrbildschirm und seine Nummer (0 = keines).
/// Nur in `kern_abschnitt`: Dort endet kein Programm mitten im Kopieren.
static COVER: std::sync::Mutex<(u32, [u16; KLEIN])> = std::sync::Mutex::new((0, [0; KLEIN]));
static SPIELT: AtomicBool = AtomicBool::new(false);
static SEKUNDE: AtomicU32 = AtomicU32::new(0);
/// Länge des Titels in Sekunden, 0 = unbekannt.
static GESAMT: AtomicU32 = AtomicU32::new(0);

/// Zeilen der Titelliste, deren Datei schon gelesen ist (Tests).
pub static GELESEN: AtomicU32 = AtomicU32::new(0);

/// Zufall an und Wiederholen (0 aus, 1 alle, 2 Titel) – für Tests.
static MODI: AtomicU32 = AtomicU32::new(0);

/// (Zufall, Wiederholen) zuletzt gezeichnet.
pub fn modi() -> (bool, u8) {
    let m = MODI.load(Relaxed);
    (m & 0x100 != 0, (m & 0xFF) as u8)
}

/// Nachbar von Titel `i` in der Reihenfolge `reihe` (`d` = +1 nächster,
/// −1 voriger); am Ende nur mit `umlauf` wieder von vorn.
pub fn nachbar(reihe: &[usize], i: usize, d: isize, umlauf: bool) -> Option<usize> {
    let n = reihe.len() as isize;
    let p = reihe.iter().position(|&x| x == i)? as isize + d;
    if (0..n).contains(&p) {
        Some(reihe[p as usize])
    } else if umlauf && n > 0 {
        Some(reihe[p.rem_euclid(n) as usize])
    } else {
        None
    }
}

/// Gemischte Reihenfolge von `n` Titeln, `erster` vorn (läuft gerade).
pub fn mischen(n: usize, erster: Option<usize>, mut saat: u32) -> Vec<usize> {
    let mut v: Vec<usize> = (0..n).filter(|&i| Some(i) != erster).collect();
    saat = saat.max(1);
    for k in (1..v.len()).rev() {
        saat ^= saat << 13;
        saat ^= saat >> 17;
        saat ^= saat << 5;
        v.swap(k, saat as usize % (k + 1));
    }
    if let Some(e) = erster.filter(|&e| e < n) {
        v.insert(0, e);
    }
    v
}

/// Was nach dem Ende von Titel `i` kommt.
#[derive(Debug, PartialEq, Eq)]
pub enum Weiter {
    Titel(usize),
    /// „Wdh. alle“ mit Zufall am Ende der Reihe: neu mischen
    NeuMischen,
    Ende,
}

/// Z37: nach dem Ende von `i` in `reihe`. `kurz`: der Titel lief unter
/// einer Sekunde (defekt/leer) – dann nie wiederholen, nur weiter bis zum
/// Ende der Reihe (sonst endlos dieselbe kaputte Datei).
pub fn nach_ende(reihe: &[usize], i: usize, wdh: u8, zufall: bool, kurz: bool) -> Weiter {
    let f = nachbar(reihe, i, 1, false);
    if kurz {
        return f.map_or(Weiter::Ende, Weiter::Titel);
    }
    match (wdh, f) {
        (2, _) => Weiter::Titel(i),
        (_, Some(f)) => Weiter::Titel(f),
        (1, None) if zufall => Weiter::NeuMischen,
        (1, None) => reihe.first().map_or(Weiter::Ende, |&e| Weiter::Titel(e)),
        _ => Weiter::Ende,
    }
}

/// Neu gemischt nach dem letzten Titel `letzter`: der kommt nicht gleich
/// wieder (bei mindestens zwei Titeln).
pub fn neu_mischen(n: usize, letzter: usize, saat: u32) -> Vec<usize> {
    let mut v = mischen(n, None, saat);
    if n >= 2 && v[0] == letzter {
        v.swap(0, n - 1);
    }
    v
}

/// (Titel, spielt, Position in Sekunden) zuletzt angezeigt.
pub fn zustand() -> (String, bool, u32) {
    (TITEL.holen(), SPIELT.load(Relaxed), SEKUNDE.load(Relaxed))
}

/// Z137: Titel und Interpret des laufenden Titels.
pub fn angezeigt() -> (String, String) {
    (NAME.holen(), INTERPRET.holen())
}

/// Cover in der Grösse des Players (68 × 68) für das Widget (Z144), im
/// System-Heap.
static COVER_GROSS: std::sync::Mutex<Option<Vec<u16>>> = std::sync::Mutex::new(None);

pub(crate) fn cover_gross() -> Option<Vec<u16>> {
    crate::widgets::holen(&COVER_GROSS).filter(|p| p.len() == (SEITE * SEITE) as usize)
}

fn cover_merken(bild: Option<&musikinfo::Bild>) {
    crate::widgets::setzen(&COVER_GROSS, bild.map(|b| b.gross.clone()));
    let px = bild.map(|b| b.klein.as_slice());
    static NR: AtomicU32 = AtomicU32::new(0);
    let nr = if px.is_some() { NR.fetch_add(1, Relaxed) + 1 } else { 0 };
    kern::kern_abschnitt(|| {
        let mut c = COVER.lock().unwrap_or_else(|e| e.into_inner());
        c.0 = nr;
        if let Some(px) = px.filter(|p| p.len() == KLEIN) {
            c.1.copy_from_slice(px);
        }
    });
}

/// Nummer des kleinen Covers, 0 = keines.
pub fn cover_nr() -> u32 {
    kern::kern_abschnitt(|| COVER.lock().unwrap_or_else(|e| e.into_inner()).0)
}

/// Das kleine Cover ([`musikinfo::SEITE_KLEIN`] im Quadrat).
pub(crate) fn cover_klein() -> Vec<u16> {
    let mut v = vec![0; KLEIN];
    kern::kern_abschnitt(|| v.copy_from_slice(&COVER.lock().unwrap_or_else(|e| e.into_inner()).1));
    v
}

/// Länge des laufenden Titels in Sekunden, 0 = unbekannt.
pub fn gesamt() -> u32 {
    GESAMT.load(Relaxed)
}

// ------------------------------------------------------------- Datei-Leser

/// Datei des Kerns als `Read + Seek` (liest in Stücken über Funktion 70).
struct KDatei {
    pfad: String,
    pos: u64,
    groesse: u64,
}

impl KDatei {
    fn oeffnen(pfad: &str) -> Option<KDatei> {
        let mut b = [0u8; 40];
        if datei::info(pfad, &mut b) != datei::OK || b[0] & 0x10 != 0 {
            return None;
        }
        let mut g = [0u8; 8];
        g.copy_from_slice(&b[32..40]);
        Some(KDatei { pfad: pfad.to_string(), pos: 0, groesse: u64::from_le_bytes(g) })
    }
}

impl Read for KDatei {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.pos >= self.groesse || buf.is_empty() {
            return Ok(0);
        }
        let (c, n) = datei::lesen(&self.pfad, self.pos, buf);
        if c != datei::OK && c != datei::EOF {
            return Err(std::io::Error::other(format!("Lesefehler {c}")));
        }
        self.pos += u64::from(n);
        Ok(n as usize)
    }
}

impl Seek for KDatei {
    fn seek(&mut self, wohin: SeekFrom) -> std::io::Result<u64> {
        let neu = match wohin {
            SeekFrom::Start(p) => p as i64,
            SeekFrom::End(d) => self.groesse as i64 + d,
            SeekFrom::Current(d) => self.pos as i64 + d,
        };
        if neu < 0 {
            return Err(std::io::Error::other("vor dem Anfang"));
        }
        self.pos = neu as u64;
        Ok(self.pos)
    }
}

/// Länge in Sekunden aus Dateigrösse und Bitrate des ersten Frames
/// (konstante Bitrate; Dateien mit VBR-Kopf liefern die Länge selbst).
pub fn laenge_geschaetzt(kopf: &[u8], groesse: u64) -> Option<u32> {
    let id3 = nanomp3::id3v2_len(kopf);
    let b = kopf.get(id3..)?;
    let i = b.windows(4).position(|h| h[0] == 0xFF && h[1] & 0xE0 == 0xE0 && h[1] & 0x06 == 0x02 && h[2] >> 4 != 0 && h[2] >> 4 != 15 && (h[2] >> 2) & 3 != 3)?;
    let h = &b[i..i + 4];
    let mpeg1 = h[1] & 0x18 == 0x18;
    const MPEG1: [u32; 15] = [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320];
    const MPEG2: [u32; 15] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];
    let kbit = if mpeg1 { MPEG1 } else { MPEG2 }[usize::from(h[2] >> 4)];
    let daten = groesse.checked_sub((id3 + i) as u64)?;
    Some((daten * 8 / (u64::from(kbit) * 1000)) as u32)
}

// -------------------------------------------------------------- Wiedergabe

type Leser = nanomp3::Reader<KDatei, i16>;

/// D2: WAV (RIFF, PCM 8 oder 16 Bit, mono/stereo, beliebige Rate).
pub struct WavLeser<R: Read> {
    d: R,
    pub rate: u32,
    pub kanaele: usize,
    bits: u16,
    /// noch zu lesende Bytes des data-Blocks
    rest: u64,
    /// Bytes des ganzen data-Blocks
    laenge: u64,
    /// Anfang der Daten in der Datei (siehe [`WavLeser::begrenzen`])
    anfang: u64,
    roh: Vec<u8>,
}

impl<R: Read> WavLeser<R> {
    /// Kopf lesen bis zum Anfang der Daten (Blöcke „fmt “ und „data“).
    pub fn neu(mut d: R) -> Result<WavLeser<R>, String> {
        let mut k = [0u8; 12];
        d.read_exact(&mut k).map_err(|_| t("too short", "zu kurz").to_string())?;
        if &k[0..4] != b"RIFF" || &k[8..12] != b"WAVE" {
            return Err(t("not a WAV file", "keine WAV-Datei").into());
        }
        let (mut rate, mut kanaele, mut bits, mut format) = (0u32, 0usize, 0u16, 0u16);
        loop {
            let mut b = [0u8; 8];
            d.read_exact(&mut b).map_err(|_| t("no data block", "kein data-Block").to_string())?;
            let laenge = u32::from_le_bytes([b[4], b[5], b[6], b[7]]) as u64;
            match &b[0..4] {
                b"fmt " => {
                    // nur die ersten 40 Byte lesen (alle bekannten Felder), den
                    // Rest überspringen: die Länge kommt aus der Datei
                    if laenge < 16 {
                        return Err(t("fmt block too short", "fmt zu kurz").into());
                    }
                    let mut f = vec![0u8; laenge.min(40) as usize];
                    d.read_exact(&mut f).map_err(|_| t("fmt block too short", "fmt zu kurz").to_string())?;
                    std::io::copy(&mut (&mut d).take(laenge - f.len() as u64), &mut std::io::sink()).map_err(|_| t("fmt block too short", "fmt zu kurz").to_string())?;
                    format = u16::from_le_bytes([f[0], f[1]]);
                    kanaele = usize::from(u16::from_le_bytes([f[2], f[3]]));
                    rate = u32::from_le_bytes([f[4], f[5], f[6], f[7]]);
                    bits = u16::from_le_bytes([f[14], f[15]]);
                    if laenge % 2 == 1 {
                        let _ = d.read_exact(&mut [0u8; 1]);
                    }
                }
                b"data" => {
                    // 1 = PCM, 0xFFFE = WAVE_FORMAT_EXTENSIBLE (PCM-Untertyp)
                    if !matches!(format, 1 | 0xFFFE) || !matches!(bits, 8 | 16) || !(1..=2).contains(&kanaele) || rate == 0 {
                        return Err(format!("{} ({format}, {bits} bit, {kanaele} {})", t("not supported", "nicht unterstützt"), t("channels", "Kanäle")));
                    }
                    return Ok(WavLeser { d, rate, kanaele, bits, rest: laenge, laenge, anfang: 0, roh: Vec::new() });
                }
                _ => {
                    // anderer Block (LIST, fact …) überspringen
                    let n = laenge + laenge % 2;
                    std::io::copy(&mut (&mut d).take(n), &mut std::io::sink()).map_err(|_| t("block too short", "Block zu kurz").to_string())?;
                }
            }
        }
    }

    /// Abtastwerte (verschachtelt, i16) nach `pcm`; 0 = Ende.
    pub fn lesen(&mut self, pcm: &mut [i16]) -> usize {
        let breite = usize::from(self.bits / 8);
        let n = (pcm.len() / self.kanaele * self.kanaele * breite).min(self.rest as usize);
        let n = n - n % (breite * self.kanaele);
        if n == 0 {
            return 0;
        }
        self.roh.resize(n, 0);
        let mut gelesen = 0;
        while gelesen < n {
            match self.d.read(&mut self.roh[gelesen..n]) {
                Ok(0) | Err(_) => break,
                Ok(k) => gelesen += k,
            }
        }
        let gelesen = gelesen - gelesen % (breite * self.kanaele);
        self.rest -= gelesen as u64;
        if gelesen == 0 {
            self.rest = 0;
            return 0;
        }
        if breite == 2 {
            for (z, b) in pcm.iter_mut().zip(self.roh[..gelesen].chunks_exact(2)) {
                *z = i16::from_le_bytes([b[0], b[1]]);
            }
        } else {
            for (z, &b) in pcm.iter_mut().zip(&self.roh[..gelesen]) {
                *z = (i16::from(b) - 128) << 8;
            }
        }
        gelesen / breite
    }

    /// Länge in Sekunden (aus der Grösse des data-Blocks beim Öffnen).
    fn sekunden(&self) -> u32 {
        (self.laenge / (u64::from(self.bits / 8) * self.kanaele as u64) / u64::from(self.rate)) as u32
    }
}

impl<R: Read + Seek> WavLeser<R> {
    /// Gleich nach dem Kopf: Mehr als in der Datei steht, ist nicht da
    /// (abgeschnitten, oder beim Schreiben war die Länge noch nicht bekannt).
    pub fn begrenzen(mut self) -> std::io::Result<Self> {
        self.anfang = self.d.stream_position()?;
        let da = self.d.seek(SeekFrom::End(0))?.saturating_sub(self.anfang);
        self.d.seek(SeekFrom::Start(self.anfang))?;
        let rahmen = u64::from(self.bits / 8) * self.kanaele as u64;
        self.laenge = self.laenge.min(da) / rahmen * rahmen;
        self.rest = self.laenge;
        Ok(self)
    }

    /// Z138: bei Sekunde `sek` weiterlesen (nach [`Self::begrenzen`]).
    pub fn springen(&mut self, sek: u32) -> bool {
        let ziel = (u64::from(sek) * u64::from(self.rate) * u64::from(self.bits / 8) * self.kanaele as u64).min(self.laenge);
        let gut = self.d.seek(SeekFrom::Start(self.anfang + ziel)).is_ok();
        if gut {
            self.rest = self.laenge - ziel;
        }
        gut
    }
}

/// Quelle einer Wiedergabe: MP3, WAV, MIDI oder Ogg (zum Spulen mit Pfad und
/// Grösse der Datei, und wo ihre Zählung beginnt).
enum Quelle {
    Mp3(Leser, spulen::Mp3Karte),
    Wav(WavLeser<KDatei>),
    Midi(crate::midi::MidiLeser),
    Ogg(crate::ogg::OggLeser<KDatei>, String, u64, u64),
}

impl Quelle {
    fn lesen(&mut self, pcm: &mut [i16]) -> usize {
        match self {
            Quelle::Mp3(l, _) => l.read(pcm).unwrap_or(0),
            Quelle::Wav(w) => w.lesen(pcm),
            Quelle::Midi(m) => m.lesen(pcm),
            Quelle::Ogg(o, ..) => o.lesen(pcm),
        }
    }

    /// Z138: bei `sek` von `gesamt` Sekunden weiter; liefert, wo es wirklich
    /// weitergeht.
    fn springen(&mut self, sek: u32, gesamt: u32) -> Option<f64> {
        match self {
            Quelle::Mp3(l, k) => l.seek_to_byte(k.stelle(f64::from(sek) / f64::from(gesamt.max(1)))).ok()?,
            Quelle::Wav(w) => return w.springen(sek).then_some(f64::from(sek)),
            Quelle::Midi(m) => m.springen(sek),
            Quelle::Ogg(o, pfad, groesse, null) => {
                let ziel = *null + u64::from(sek) * u64::from(o.rate);
                let ab = spulen::ogg_stelle(&mut |ab, puf| musikinfo::aus_datei(pfad, ab, puf), *groesse, ziel);
                return o.springen(ab, ziel).map(|n| n.saturating_sub(*null) as f64 / f64::from(o.rate));
            }
        }
        Some(f64::from(sek))
    }
}

/// Spielbare Endungen (D2).
pub fn spielbar(name: &str) -> bool {
    let n = name.to_lowercase();
    n.ends_with(".mp3") || n.ends_with(".wav") || n.ends_with(".mid") || n.ends_with(".midi") || n.ends_with(".ogg") || n.ends_with(".oga")
}

/// Titel ohne Endung.
fn ohne_endung(name: &str) -> &str {
    match name.rfind('.') {
        Some(i) if spielbar(name) => &name[..i],
        _ => name,
    }
}

/// Umrechnung dekodierter Töne auf [`kern::ton::RATE`] (auch für das
/// Internetradio, Z72).
pub struct Wandler {
    /// Quell-Frames je Ausgabe-Frame
    schritt: f64,
    /// dekodierte, noch nicht verbrauchte Quell-Frames (L, R)
    vorrat: Vec<[i32; 2]>,
    /// Lage des nächsten Ausgabe-Frames in `vorrat` (Bruchteil)
    t: f64,
}

impl Wandler {
    pub fn neu(rate: u32) -> Wandler {
        Wandler { schritt: f64::from(rate) / f64::from(kern::ton::RATE), vorrat: Vec::new(), t: 0.0 }
    }

    /// Zu wenig Vorrat für den nächsten Ausgabe-Frame (Mittelung über 2
    /// Frames): erst [`einspeisen`](Self::einspeisen).
    pub fn leer(&self) -> bool {
        self.t as usize + 2 >= self.vorrat.len()
    }

    /// Dekodierte Werte anhängen (verschachtelt, `kanaele` je Frame).
    pub fn einspeisen(&mut self, pcm: &[i16], kanaele: usize) {
        let k = kanaele.max(1);
        for f in pcm.chunks_exact(k) {
            let l = i32::from(f[0]);
            let r = if k > 1 { i32::from(f[1]) } else { l };
            self.vorrat.push([l, r]);
        }
    }

    /// Nächster Ausgabe-Frame; `laut` 0..=1. Nur wenn nicht
    /// [`leer`](Self::leer).
    pub fn naechster(&mut self, laut: f32) -> u32 {
        // lineare Interpolation; beim Verkleinern vorher über zwei
        // Quell-Frames mitteln (einfacher Tiefpass gegen Aliasing)
        let i = self.t as usize;
        let a = self.t - i as f64;
        let probe = |j: usize, c: usize| {
            let v = &self.vorrat;
            if self.schritt >= 1.5 { (v[j][c] + v[(j + 1).min(v.len() - 1)][c]) as f64 / 2.0 } else { v[j][c] as f64 }
        };
        let mut s = [0i16; 2];
        for (c, s) in s.iter_mut().enumerate() {
            let x = probe(i, c) * (1.0 - a) + probe(i + 1, c) * a;
            *s = (x * f64::from(laut)).clamp(-32768.0, 32767.0) as i16;
        }
        self.t += self.schritt;
        // verbrauchte Quell-Frames weg
        // (bei 96 kHz springt `t` auch einmal über das Ende des Vorrats)
        let weg = (self.t as usize).min(self.vorrat.len());
        if weg > 1024 {
            self.vorrat.drain(..weg);
            self.t -= weg as f64;
        }
        kern::ton::frame(s[0], s[1])
    }
}

/// Eine laufende Datei: Decoder und Umrechnung auf [`kern::ton::RATE`].
struct Wiedergabe {
    quelle: Quelle,
    rate: u32,
    kanaele: usize,
    wandler: Wandler,
    /// in den Ring geschriebene Ausgabe-Frames seit Anfang (Position)
    geschrieben: u64,
    /// fertige Ausgabe-Frames, die zuerst in den Ring kommen (nach Pause)
    rest: Vec<u32>,
    /// Ende der Datei erreicht
    ende: bool,
    /// Der Ring war seit Anfang, Pause oder Spulen schon voll: Ab jetzt zeigt
    /// sein Vorrat, wie knapp es ist (Board-Log).
    gefuellt: bool,
    /// Länge in Sekunden (VBR-Kopf oder geschätzt), falls bekannt
    gesamt_s: Option<u32>,
    pcm: Vec<i16>,
}

impl Wiedergabe {
    /// Öffnen, gleich im Heap: der Leser ist ~23 KB gross; mehrfach auf dem
    /// Stapel verschoben sprengte das den Stapel am Board.
    #[inline(never)]
    fn oeffnen(pfad: &str) -> Result<Box<Wiedergabe>, String> {
        let mut d = KDatei::oeffnen(pfad).ok_or_else(|| t("not found", "nicht gefunden").to_string())?;
        let klein = pfad.to_lowercase();
        if klein.ends_with(".mid") || klein.ends_with(".midi") {
            // ganze Datei (MIDI ist klein), höchstens 512 KB: mit den
            // Ereignissen beim Einlesen (bis ~0,8 MB, `midi::MAX_EREIGNISSE`)
            // bleibt der Heap des Players (2 MB) sicher (Review 27.11.)
            if d.groesse > 512 * 1024 {
                return Err(kern::sprache::t("MIDI file too large", "MIDI-Datei zu gross").into());
            }
            let mut daten = vec![0u8; d.groesse as usize];
            let mut gelesen = 0;
            while gelesen < daten.len() {
                match d.read(&mut daten[gelesen..]) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => gelesen += n,
                }
            }
            daten.truncate(gelesen);
            let m = crate::midi::MidiLeser::neu(&daten)?;
            let gesamt_s = Some(m.sekunden());
            return Ok(Box::new(Wiedergabe {
                quelle: Quelle::Midi(m),
                rate: crate::midi::RATE,
                kanaele: 1,
                wandler: Wandler::neu(crate::midi::RATE),
                geschrieben: 0,
                rest: Vec::new(),
                ende: false,
                gefuellt: false,
                gesamt_s,
                pcm: vec![0; nanomp3::MAX_SAMPLES_PER_FRAME],
            }));
        }
        if klein.ends_with(".ogg") || klein.ends_with(".oga") {
            // D2: stückweise (stb_vorbis, Push-Schnittstelle); die Länge
            // steht auf der letzten Seite (Z138)
            let groesse = d.groesse;
            let o = crate::ogg::OggLeser::neu(d)?;
            let (rate, kanaele) = (o.rate, o.kanaele);
            let mut lesen = |ab: u64, puf: &mut [u8]| musikinfo::aus_datei(pfad, ab, puf);
            let null = spulen::ogg_null(&mut lesen, groesse);
            let gesamt_s = spulen::ogg_ende(&mut lesen, groesse).map(|n| (n.saturating_sub(null) / u64::from(rate.max(1))) as u32);
            return Ok(Box::new(Wiedergabe {
                quelle: Quelle::Ogg(o, pfad.into(), groesse, null),
                rate,
                kanaele,
                wandler: Wandler::neu(rate),
                geschrieben: 0,
                rest: Vec::new(),
                ende: false,
                gefuellt: false,
                gesamt_s,
                pcm: vec![0; nanomp3::MAX_SAMPLES_PER_FRAME],
            }));
        }
        if klein.ends_with(".wav") {
            let w = WavLeser::neu(d)?.begrenzen().map_err(|e| e.to_string())?;
            let (rate, kanaele, gesamt_s) = (w.rate, w.kanaele, Some(w.sekunden()));
            return Ok(Box::new(Wiedergabe {
                quelle: Quelle::Wav(w),
                rate,
                kanaele,
                wandler: Wandler::neu(rate),
                geschrieben: 0,
                rest: Vec::new(),
                ende: false,
                gefuellt: false,
                gesamt_s,
                pcm: vec![0; nanomp3::MAX_SAMPLES_PER_FRAME],
            }));
        }
        // Kopf für die Längenschätzung, hinter den Angaben (mit Cover sind
        // die oft einige hundert KB lang)
        let mut kopf = vec![0u8; 16 * 1024];
        let _ = d.read(&mut kopf[..10]);
        let ton_ab = musikinfo::id3_laenge(&kopf).min(d.groesse);
        d.pos = ton_ab;
        let n = d.read(&mut kopf).unwrap_or(0);
        kopf.truncate(n);
        let groesse = d.groesse - ton_ab;
        d.pos = 0;
        // ohne Vorab-Durchlauf der ganzen Datei (SD-Karte: dauert sonst);
        // der Leser puffert selbst (256 KB)
        let leser = nanomp3::Reader::with_options(d, nanomp3::Options::default().skip_scan(true)).map_err(|e| format!("{e:?}"))?;
        let rate = leser.sample_rate();
        let kanaele = leser.channels().map_or(2, |c| c.num() as usize);
        if rate == 0 {
            return Err("keine MP3-Daten".into());
        }
        let gesamt_s = leser.total_samples().map(|n| (n / u64::from(rate)) as u32).or_else(|| laenge_geschaetzt(&kopf, groesse));
        Ok(Box::new(Wiedergabe {
            quelle: Quelle::Mp3(leser, spulen::Mp3Karte::neu(&kopf, ton_ab, groesse)),
            rate,
            kanaele,
            wandler: Wandler::neu(rate),
            geschrieben: 0,
            rest: Vec::new(),
            ende: false,
            gefuellt: false,
            gesamt_s,
            pcm: vec![0; nanomp3::MAX_SAMPLES_PER_FRAME],
        }))
    }

    /// Ausgabe-Frames erzeugen, bis `max` erreicht oder die Datei zu Ende
    /// ist; `laut` 0..=1.
    fn erzeugen(&mut self, max: usize, laut: f32, aus: &mut Vec<u32>) {
        while aus.len() < max {
            if self.wandler.leer() {
                if self.ende {
                    break;
                }
                match self.quelle.lesen(&mut self.pcm) {
                    0 => self.ende = true,
                    n => self.wandler.einspeisen(&self.pcm[..n], self.kanaele),
                }
                continue;
            }
            aus.push(self.wandler.naechster(laut));
        }
    }

    /// Ring nachfüllen: erst der Rest (nach einer Pause), dann neu Dekodiertes.
    fn fuellen(&mut self, laut: f32, frames: &mut Vec<u32>) {
        let frei = kern::ton::frei();
        if frei < 1024 {
            return;
        }
        frames.clear();
        let n = self.rest.len().min(frei);
        frames.extend(self.rest.drain(..n));
        self.erzeugen(frei, laut, frames);
        let k = kern::ton::schreiben(frames);
        self.geschrieben += k as u64;
        self.gefuellt = !self.ende;
        if k < frames.len() {
            self.rest.splice(0..0, frames[k..].iter().copied());
        }
    }

    /// Wiedergabe-Position (Sekunden): geschrieben minus dem, was noch im
    /// Ring auf die Ausgabe wartet.
    fn sekunde(&self) -> u32 {
        (self.geschrieben.saturating_sub(kern::ton::belegt() as u64) / u64::from(kern::ton::RATE)) as u32
    }

    /// Z138: bei `sek` weiter; was schon im Ring liegt, entfällt.
    fn springen(&mut self, sek: u32) -> bool {
        let gesamt = self.gesamt_s.unwrap_or(0);
        // (ganz am Ende bliebe nichts zu spielen)
        let sek = sek.min(gesamt.saturating_sub(1));
        kern::ton::leeren();
        self.rest.clear();
        self.gefuellt = false;
        self.wandler = Wandler::neu(self.rate);
        let da = self.quelle.springen(sek, gesamt);
        self.ende = da.is_none();
        self.geschrieben = (da.unwrap_or(f64::from(gesamt)) * f64::from(kern::ton::RATE)) as u64;
        da.is_some()
    }

    /// Fertig: Datei zu Ende und alles ausgegeben.
    fn fertig(&self) -> bool {
        self.ende && self.wandler.leer() && self.rest.is_empty() && kern::ton::belegt() == 0
    }

    /// Pause: was im Ring noch nicht gespielt ist, zurücknehmen und beim
    /// Weiterspielen zuerst ausgeben (genau an der Stelle, ohne Sprung in
    /// der Datei).
    fn anhalten(&mut self) {
        let mut v = Vec::new();
        self.gefuellt = false;
        kern::ton::zuruecknehmen(&mut v);
        self.geschrieben = self.geschrieben.saturating_sub(v.len() as u64);
        v.append(&mut self.rest);
        self.rest = v;
    }
}

// --------------------------------------------------------------- Programm

struct Zustand {
    ordner: String,
    titel: Vec<String>,
    aktuell: Option<usize>,
    wiedergabe: Option<Box<Wiedergabe>>,
    spielt: bool,
    meldung: Option<String>,
    /// Ton-Strom gehört uns (sonst spielt ein anderes Programm)
    ton_ok: bool,
    /// zuletzt gezeigte Sekunde (nur bei Änderung neu zeichnen)
    gezeigt: Option<(u32, Option<u32>)>,
    lauf: Bildlauf,
    laut: Lautregler,
    /// Z138: Finger auf dem Balken für die Stelle im Titel
    spulen: Zug,
    /// dorthin zeigt er (Sekunde)
    spulziel: Option<u32>,
    /// Zufall: gemischte Reihenfolge (None = der Reihe nach)
    zufall: Option<Vec<usize>>,
    /// Wiederholen: 0 aus, 1 alle, 2 Titel
    wdh: u8,
    /// Zeitzähler beim Start des Titels (kurz gelaufen → nicht wiederholen)
    gestartet: u32,
    klang: crate::klangbild::Klangbild,
    /// Z137: was in der Datei des laufenden Titels steht
    angaben: Angaben,
    cover: Option<Vec<u16>>,
    lader: Coverlader,
    leser: Listenleser,
}

impl Zustand {
    fn reihe(&self) -> Vec<usize> {
        self.zufall.clone().unwrap_or_else(|| (0..self.titel.len()).collect())
    }
}

fn zeit(s: u32) -> String {
    format!("{}:{:02}", s / 60, s % 60)
}

fn standard_ordner() -> String {
    if dateimanager::art("/sd0/1/ESP32-OS") == Some(true) { "/sd0/1/ESP32-OS/Musik".into() } else { "/rd/1/Musik".into() }
}

fn pfad(ordner: &str, name: &str) -> String {
    if ordner.ends_with('/') { format!("{ordner}{name}") } else { format!("{ordner}/{name}") }
}

/// MP3-Dateien des Ordners (nach Namen).
fn titel_lesen(ordner: &str) -> Vec<String> {
    dateimanager::lesen(ordner)
        .map(|v| v.into_iter().filter(|e| !e.ordner && spielbar(&e.name)).map(|e| e.name).collect())
        .unwrap_or_default()
}

fn lautstaerke() -> f32 {
    let v = f32::from(crate::konfig::LAUTSTAERKE.load(Relaxed).min(10)) / 10.0;
    v * v
}

// ------------------------------------------- Aussehen (auch für das Radio)

/// Höhe, in der die Zeilen der Liste `l` zu sehen sind.
pub(crate) fn liste_sicht(l: Lage) -> i32 {
    l.3 - 10
}

/// Liste auf Glas: `n` Zeilen (Name, darunter klein die zweite Zeile, wenn
/// nicht leer), die gewählte getönt, rechts darin ihr Zeichen. Zeichnet auch
/// den Grund darunter (Bildlauf: nur die Liste neu).
pub(crate) fn liste_zeichnen(l: Lage, lauf: &Bildlauf, n: usize, zeile: &dyn Fn(usize) -> musikinfo::Zeile, gewaehlt: Option<(usize, Zeichen)>) {
    let f = ui::farben();
    let k = kern::glas::desktop();
    let (x, y, w, h) = l;
    let sicht = liste_sicht(l);
    ui::grund(l);
    let mut kanten = ui::Kanten::neu((x + 2, y + 5, w - 4, sicht), lauf.oben, n as i32 * ZEILE_H);
    sys::malen(|m| {
        let schirm = (m.schirm.0 + m.ox, m.schirm.1 + m.oy);
        if k.is_none() || kern::thema::klarheit(&f.seite).is_none() {
            ui::z_karte(m, f, l);
        } else {
            ui::z_glas(m, l, 16, &f.seite, k.as_deref(), schirm, false);
        }
        let alt = m.clip;
        m.clip = alt.schnitt(Clip { x0: x + m.ox, y0: y + 5 + m.oy, x1: x + w + m.ox, y1: y + 5 + sicht + m.oy });
        kanten.z_merken(m);
        for (i, zy) in lauf.zeilen(n, ZEILE_H, sicht) {
            let zy = y + 5 + zy;
            let cy = zy + ZEILE_H / 2;
            let (name, klein) = zeile(i);
            let text = |m: &mut kern::grafik::Zeichner<'_>, max: i32, stil: Schrift| {
                let hoch = if klein.is_empty() { 0 } else { 8 };
                crate::rss::z_zeile(m, x + 16, cy - hoch, max, stil, &name, f.text);
                if hoch != 0 {
                    crate::rss::z_zeile(m, x + 16, cy + 10, max, Schrift::Klein, &klein, f.text2);
                }
            };
            match gewaehlt.filter(|g| g.0 == i) {
                Some((_, was)) => {
                    ui::z_auswahl(m, (x + 5, zy, w - 10, ZEILE_H));
                    text(m, w - 54, Schrift::TextFett);
                    ui::z_zeichen(m, x + w - 22, cy, 16, was, if was == Zeichen::Warnung { f.orange } else { kern::thema::akzent_text() });
                }
                None => text(m, w - 32, Schrift::Text),
            }
        }
        kanten.z_malen(m);
        m.clip = alt;
        ui::z_bildlauf(m, f, (x + w - 5, y + 12, 3, h - 24), n as i32 * ZEILE_H, sicht, lauf.oben);
    });
}

/// Zeilen der Liste antippbar machen (Kennungen ab `id`).
pub(crate) fn liste_ziele(l: Lage, lauf: &Bildlauf, n: usize, id: u32) {
    let sicht = liste_sicht(l);
    for (i, zy) in lauf.zeilen(n, ZEILE_H, sicht) {
        ui::ziel_in(id + i as u32, (l.0 + 5, l.1 + 5 + zy, l.2 - 10, ZEILE_H), (l.0, l.1 + 5, l.2, sicht));
    }
}

/// Grosse Überschrift rechts oben: eine Zeile, wenn sie passt, sonst zwei
/// kleinere. Liefert die Mitte der nächsten Zeile darunter.
pub(crate) fn ueberschrift(s: &str, farbe: u32) -> i32 {
    let eine = [Schrift::Gross, Schrift::Titel].into_iter().find(|&stil| crate::rss::textbreite(stil, s) <= RW);
    if let Some(stil) = eine {
        sys::malen(|m| crate::rss::z_zeile(m, RX, 22, RW, stil, s, farbe));
        return 52;
    }
    let zeilen = crate::rss::umbruch(Schrift::Titel, s, RW);
    let rest = zeilen[1..].join(" ");
    sys::malen(|m| {
        crate::rss::z_zeile(m, RX, 14, RW, Schrift::Titel, &zeilen[0], farbe);
        crate::rss::z_zeile(m, RX, 36, RW, Schrift::Titel, &rest, farbe);
    });
    60
}

/// Runde Taste, mittig um (`cx`, `cy`).
pub(crate) fn taste(id: u32, (cx, cy, r): (i32, i32, i32), art: Art, was: Zeichen) {
    let f = ui::farben();
    let l = (cx - r, cy - r, 2 * r, 2 * r);
    sys::malen(|m| {
        let farbe = match art {
            // eckig mit Kante wie die Knöpfe damals
            _ if kern::thema::oldschool() => ui::z_flaeche(m, f, l, art),
            Art::Haupt => {
                ui::z_schleier(m, l, r, (kern::thema::akzent(), 256));
                0xFFFFFF
            }
            Art::Gewaehlt => {
                ui::z_schleier(m, l, r, (kern::thema::akzent(), if f.dunkel { 88 } else { 40 }));
                kern::thema::akzent_text()
            }
            Art::Aus => {
                ui::z_schleier(m, l, r, (f.fuellung.0, f.fuellung.1 / 2));
                f.text3
            }
            Art::Flach => f.text2,
            _ => {
                ui::z_perle(m, l, r, f.perle);
                f.text
            }
        };
        let g = match r {
            28.. => 30,
            24.. => 24,
            _ => 20,
        };
        ui::z_zeichen(m, cx, cy, g, was, farbe);
    });
    if art != Art::Aus {
        ui::ziel(id, l);
    }
}

/// Voriger, Start (Zeichen `start`), nächster; `an` false = blass.
pub(crate) fn tasten(ids: [u32; 3], start: Zeichen, an: bool) {
    let art = |a: Art| if an { a } else { Art::Aus };
    taste(ids[0], (START.0 - NEBEN.0, TASTEN_Y, NEBEN.1), art(Art::Hell), Zeichen::Voriger);
    taste(ids[1], (START.0, TASTEN_Y, START.1), art(Art::Haupt), start);
    taste(ids[2], (START.0 + NEBEN.0, TASTEN_Y, NEBEN.1), art(Art::Hell), Zeichen::Naechster);
}

/// Klangbild weiterführen und mit den Tasten davor neu zeichnen.
pub(crate) fn klang_schritt(k: &mut crate::klangbild::Klangbild, spielt: bool, davor: impl FnOnce()) {
    if k.schritt(spielt) {
        sys::neuzeichnen(3);
        ui::grund(MITTE);
        sys::malen(|m| k.malen(m, MITTE));
        davor();
        sys::neuzeichnen(2);
    }
}

/// Lautstärkeregler unter den Tasten: der Finger zieht, gespeichert wird beim
/// Loslassen (ohne Probeton: man hört es sofort).
pub(crate) struct Lautregler {
    zug: Zug,
    gezeigt: u8,
}

impl Default for Lautregler {
    fn default() -> Lautregler {
        Lautregler { zug: Zug::neu((0, 0, 0, 0)), gezeigt: 0 }
    }
}

impl Lautregler {
    /// Finger auf dem Regler?
    pub(crate) fn aktiv(&self) -> bool {
        self.zug.aktiv()
    }

    /// Beim ganzen Aufbau; `da` false = in diesem Bild kein Regler.
    pub(crate) fn zeigen(&mut self, da: bool) {
        self.zug.flaeche = if da { REGLER } else { (0, 0, 0, 0) };
        sys::zeichenflaeche_setzen(da.then_some(REGLER));
        if da {
            self.zeichnen();
        }
    }

    fn zeichnen(&mut self) {
        let f = ui::farben();
        let v = crate::konfig::LAUTSTAERKE.load(Relaxed).min(10);
        self.gezeigt = v;
        let (x, y, w, h) = REGLER;
        let cy = y + h / 2;
        let wert = format!("{} %", u32::from(v) * 10);
        ui::grund((RX, y, RW, h));
        sys::malen(|m| {
            ui::z_zeichen(m, RX + 9, cy, 20, if v == 0 { Zeichen::LautsprecherAus } else { Zeichen::Lautsprecher }, f.text2);
            ui::z_regler(m, f, x, cy, w, i32::from(v) * 100);
            ui::z_rechts(m, RX + RW, cy, WERT, Schrift::Text, &wert, f.text2);
        });
    }

    /// In jedem Durchlauf: Finger verfolgen, Änderungen von anderswo zeigen.
    pub(crate) fn schritt(&mut self) {
        self.schritt_mit(sys::maus(3));
    }

    /// Wie [`schritt`](Self::schritt), Tasten schon abgeholt (`sys::maus(3)`).
    fn schritt_mit(&mut self, tasten: u32) {
        let bild = self.zug.schritt(tasten);
        if let Zugbild::Zieht(fx, _) = bild {
            let v = (ui::regler_stelle(REGLER.0, REGLER.2, fx) + 50) / 100;
            crate::konfig::LAUTSTAERKE.store(v as u8, Relaxed);
        }
        if self.zug.flaeche != (0, 0, 0, 0) && crate::konfig::LAUTSTAERKE.load(Relaxed).min(10) != self.gezeigt {
            sys::neuzeichnen(3);
            self.zeichnen();
            sys::neuzeichnen(2);
        }
        if bild == Zugbild::Los {
            crate::konfig::lautstaerke_still_setzen(crate::konfig::LAUTSTAERKE.load(Relaxed));
        }
    }
}

/// Bildschirm-Punkt des Reglers für die Lautstärke `v` (Tests, Autopilot).
pub fn regler_punkt(v: u8) -> (i32, i32) {
    let (x, y, w, h) = REGLER;
    (FX + 5 + x + 19 + (w - 38) * i32::from(v) / 10, FY + 48 + y + h / 2)
}

// ---------------------------------------------------------------- Zeichnen

fn zeichnen(z: &mut Zustand) {
    zeichnen_teil(z, true);
}

/// `alles` false: nur die Liste malen (Bildlauf); die eigenen Knöpfe entstehen
/// neu, die der Titelleiste bleiben.
fn zeichnen_teil(z: &mut Zustand, alles: bool) {
    sys::neuzeichnen(1);
    if alles {
        sys::fenster_fuellend((FX, FY, FW, FH), 0xF4F4F4, t("Music", "Musik"));
        ui::seite();
    } else {
        sys::malbereich(Some(LISTE));
    }
    MODI.store(u32::from(z.zufall.is_some()) << 8 | u32::from(z.wdh), Relaxed);
    let da = !z.titel.is_empty();
    if da {
        let titel = &z.titel;
        let was = match (z.spielt, &z.meldung, &z.wiedergabe) {
            (true, ..) => Zeichen::Lautsprecher,
            (_, Some(_), _) => Zeichen::Warnung,
            (_, _, Some(_)) => Zeichen::Pause,
            _ => Zeichen::Note,
        };
        let alt = kern::thema::oldschool();
        let (leser, ordner) = (&mut z.leser, &z.ordner);
        if !alt {
            leser.wuenschen(&z.lauf.zeilen(titel.len(), ZEILE_H, liste_sicht(LISTE)).map(|(i, _)| i).collect::<Vec<_>>(), |i| (pfad(ordner, &titel[i]), ohne_endung(&titel[i]).into()));
        }
        let zeile = |i: usize| {
            let name = ohne_endung(&titel[i]);
            if alt { (name.to_string(), String::new()) } else { leser.zeile(i, name) }
        };
        liste_zeichnen(LISTE, &z.lauf, titel.len(), &zeile, z.aktuell.map(|i| (i, was)));
        liste_ziele(LISTE, &z.lauf, titel.len(), K_TITEL);
        titel_zeichnen(z);
        sys::malen(|m| z.klang.malen(m, MITTE));
        tasten_zeichnen(z);
    } else {
        leer_zeichnen(z);
    }
    if alles {
        z.laut.zeigen(da);
        z.gezeigt = None;
        anzeige_zeichnen(z, false);
    }
    sys::malbereich(None);
    sys::neuzeichnen(2);
}

/// Z137: Cover oder, ohne Bild, eine Kachel mit Note.
const KACHEL: Lage = (RX, 2, SEITE, SEITE);
/// Platz für Text neben der Kachel: x und Breite.
pub(crate) const NEBEN_KACHEL: (i32, i32) = (RX + SEITE + 14, RW - SEITE - 14);

/// Kachel mit einem Zeichen: kein Cover (hier) oder ein Sender (Radio).
pub(crate) fn kachel(m: &mut kern::grafik::Zeichner<'_>, was: Zeichen) {
    let (x, y, w, h) = KACHEL;
    ui::z_schleier(m, KACHEL, 14, (kern::thema::akzent(), if ui::farben().dunkel { 90 } else { 40 }));
    ui::z_zeichen(m, x + w / 2, y + h / 2, 30, was, kern::thema::akzent_text());
}

fn kachel_zeichnen(z: &Zustand) {
    sys::malen(|m| match &z.cover {
        Some(px) => m.bild_rund(KACHEL.0, KACHEL.1, SEITE, px, 14),
        None => kachel(m, Zeichen::Note),
    });
}

/// Laufender Titel und darunter seine Nummer und die Betriebsart in Worten.
fn titel_zeichnen(z: &Zustand) {
    let f = ui::farben();
    let n = z.titel.len();
    let (name, mut unten) = match z.aktuell {
        Some(i) => (ohne_endung(&z.titel[i]), format!("{} {} {} {n}", t("Track", "Titel"), i + 1, t("of", "von"))),
        None => (t("Choose a track", "Titel wählen"), format!("{n} {}", if n == 1 { t("track", "Titel") } else { t("tracks", "Titel") })),
    };
    if z.zufall.is_some() {
        unten += t(" · Shuffle", " · Zufall");
    }
    unten += match z.wdh {
        1 => t(" · Repeat all", " · Alle wiederholen"),
        2 => t(" · Repeat one", " · Titel wiederholen"),
        _ => "",
    };
    let farbe = if z.aktuell.is_some() { f.text } else { f.text2 };
    if kern::thema::oldschool() {
        let cy = ueberschrift(name, farbe);
        ui::text(RX, cy, RW, Schrift::Text, &unten, f.text2);
        return;
    }
    kachel_zeichnen(z);
    let (x, w) = NEBEN_KACHEL;
    let a = &z.angaben;
    let (name, zweite) = match z.aktuell {
        Some(_) => {
            // Album dazu, wenn beides Platz hat
            let beide = [a.kuenstler.as_str(), a.album.as_str()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
            let eins = if a.kuenstler.is_empty() { &a.album } else { &a.kuenstler };
            (a.titel.as_str(), if crate::rss::textbreite(Schrift::Text, &beide) <= w { beide } else { eins.clone() })
        }
        None => (name, String::new()),
    };
    let zeilen = if zweite.is_empty() { crate::rss::umbruch(Schrift::Titel, name, w) } else { vec![name.to_string()] };
    sys::malen(|m| {
        use crate::rss::z_zeile;
        let cy = match (zweite.is_empty(), zeilen.len()) {
            (true, 0 | 1) => {
                z_zeile(m, x, 24, w, Schrift::Titel, name, farbe);
                48
            }
            (true, _) => {
                z_zeile(m, x, 14, w, Schrift::Titel, &zeilen[0], farbe);
                z_zeile(m, x, 35, w, Schrift::Titel, &zeilen[1..].join(" "), farbe);
                58
            }
            _ => {
                z_zeile(m, x, 14, w, Schrift::Titel, name, farbe);
                z_zeile(m, x, 37, w, Schrift::Text, &zweite, f.text);
                58
            }
        };
        ui::z_text(m, x, cy, w, Schrift::Klein, &unten, f.text2);
    });
}

fn tasten_zeichnen(z: &Zustand) {
    // Ton besetzt: nichts zu bedienen (steht als Meldung da)
    tasten([K_ZURUECK, K_SPIELEN, K_NAECHSTER], if z.spielt { Zeichen::Pause } else { Zeichen::Start }, z.ton_ok);
    let art = |an: bool| if an { Art::Gewaehlt } else { Art::Flach };
    taste(K_ZUFALL, (RX + 22, TASTEN_Y, 22), art(z.zufall.is_some()), Zeichen::Zufall);
    let cx = RX + RW - 22;
    taste(K_WIEDERHOLEN, (cx, TASTEN_Y, 22), art(z.wdh != 0), Zeichen::Wiederholen);
    if z.wdh == 2 {
        // nur diesen Titel: kleine 1 am Zeichen
        sys::malen(|m| {
            ui::z_schleier(m, (cx + 3, TASTEN_Y - 17, 16, 16), 8, (kern::thema::akzent(), 256));
            ui::z_mitte(m, cx + 3, TASTEN_Y - 9, 16, Schrift::KleinFett, "1", 0xFFFFFF);
        });
    }
}

/// Ordner, wie man ihn kennt: „ESP32-OS/Musik auf der SD-Karte“.
fn ordner_lesbar(o: &str) -> String {
    let o = o.trim_end_matches('/');
    for (kopf, en, de) in [("/sd0/1/", "on the SD card", "auf der SD-Karte"), ("/rd/1/", "in internal storage", "im internen Speicher")] {
        if let Some(rest) = o.strip_prefix(kopf) {
            return format!("{rest} {}", t(en, de));
        }
    }
    o.to_string()
}

/// Kein Titel im Ordner: sagen, was wohin gehört.
fn leer_zeichnen(z: &Zustand) {
    let f = ui::farben();
    let ordner = ordner_lesbar(&z.ordner);
    // mittig; mit einer Meldung darunter etwas höher
    let y = if z.meldung.is_some() { 20 } else { 42 };
    sys::malen(|m| {
        ui::z_schleier(m, (IW / 2 - 32, y, 64, 64), 32, (kern::thema::akzent(), if f.dunkel { 90 } else { 40 }));
        ui::z_zeichen(m, IW / 2, y + 32, 30, Zeichen::Note, kern::thema::akzent_text());
        ui::z_mitte(m, 20, y + 92, IW - 40, Schrift::Gross, t("No music yet", "Noch keine Musik"), f.text);
        ui::z_mitte(m, 20, y + 124, IW - 40, Schrift::Text, t("Put MP3, WAV, MIDI or Ogg files into this folder:", "Lege MP3-, WAV-, MIDI- oder Ogg-Dateien in diesen Ordner:"), f.text2);
        ui::z_mitte(m, 20, y + 148, IW - 40, Schrift::TextFett, &ordner, f.text);
    });
}

/// Zeit, Fortschritt und Meldung; `allein`: ausserhalb des ganzen Aufbaus
/// (jede Sekunde).
fn anzeige_zeichnen(z: &mut Zustand, allein: bool) {
    let sek = z.wiedergabe.as_ref().map_or(0, |w| w.sekunde());
    if z.gezeigt == Some((sek, z.spulziel)) {
        return;
    }
    z.gezeigt = Some((sek, z.spulziel));
    SEKUNDE.store(sek, Relaxed);
    TITEL.setzen(z.aktuell.map_or("", |i| z.titel[i].as_str()));
    NAME.setzen(&z.angaben.titel);
    INTERPRET.setzen(&z.angaben.kuenstler);
    SPIELT.store(z.spielt, Relaxed);
    GESAMT.store(z.wiedergabe.as_ref().and_then(|w| w.gesamt_s).unwrap_or(0), Relaxed);
    let gesamt = z.wiedergabe.as_ref().and_then(|w| w.gesamt_s);
    let da = gesamt.is_some_and(|g| g > 1);
    z.spulen.flaeche = if da { SPULEN } else { (0, 0, 0, 0) };
    sys::zeichenflaeche_zweite(da.then_some(SPULEN));
    let f = ui::farben();
    if let Some(s) = &z.meldung {
        // ohne Titel unter dem Hinweis auf den Ordner
        let l = if z.titel.is_empty() { (IW / 2 - RW / 2, 204, RW, 32) } else { (RX, STREIFEN.1, RW, 30) };
        ui::grund(l);
        ui::meldung(l, s, false);
        return;
    }
    if z.titel.is_empty() {
        return;
    }
    // Fortschritt: ohne bekannte Länge ein laufender Balken über 60 s
    let sek = z.spulziel.unwrap_or(sek);
    let anteil = match gesamt {
        Some(g) if g > 0 => (sek.min(g) * 1000 / g) as i32,
        _ => ((sek % 60) * 1000 / 60) as i32,
    };
    let (bisher, ganz) = (zeit(sek), gesamt.map(zeit).unwrap_or_default());
    if allein {
        sys::neuzeichnen(3);
    }
    // (der Knopf ragt unter dem Finger über den Balken hinaus)
    ui::grund((RX - 4, STREIFEN.1 - 4, RW + 8, STREIFEN.3 + 4));
    sys::malen(|m| {
        let (x, y, w, _) = STREIFEN;
        ui::z_balken(m, f, (x, y + 4, w, 6), anteil);
        if da && !kern::thema::oldschool() {
            // Knopf zum Ziehen, unter dem Finger grösser
            let d = if z.spulziel.is_some() { 20 } else { 12 };
            m.scheibe(x + KNOPF + (w - 2 * KNOPF) * anteil / 1000, y + 7, d, kern::thema::akzent());
        }
        let (stil, farbe) = if z.spulziel.is_some() { (Schrift::KleinFett, kern::thema::akzent_text()) } else { (Schrift::Klein, f.text2) };
        ui::z_text(m, x, y + 22, w / 2, stil, &bisher, farbe);
        ui::z_rechts(m, x + w, y + 22, w / 2, Schrift::Klein, &ganz, f.text2);
    });
    if allein {
        sys::neuzeichnen(2);
    }
}

/// Fläche für den Finger: der Balken mit Luft.
const SPULEN: Lage = (RX - 8, STREIFEN.1 - 10, RW + 16, 40);
/// Halbe Breite des Knopfs auf dem Balken: so weit bleibt er vom Rand.
const KNOPF: i32 = 6;

/// Bildschirm-Punkt des Balkens für Promille `t` (Tests, Autopilot).
pub fn balken_punkt(t: i32) -> (i32, i32) {
    (FX + 5 + RX + KNOPF + (RW - 2 * KNOPF) * t / 1000, FY + 48 + STREIFEN.1 + 7)
}

/// Z138: Finger auf dem Balken: Zeit zeigen, beim Loslassen dorthin.
fn spulen_schritt(z: &mut Zustand, tasten: u32) {
    let gesamt = z.wiedergabe.as_ref().and_then(|w| w.gesamt_s).unwrap_or(0);
    match z.spulen.schritt(tasten) {
        Zugbild::Zieht(x, _) if gesamt > 1 => {
            let t = (x - RX - KNOPF).clamp(0, RW - 2 * KNOPF);
            z.spulziel = Some((gesamt * t as u32 + (RW / 2) as u32) / (RW - 2 * KNOPF) as u32);
        }
        Zugbild::Los => {
            if let (Some(ziel), Some(w)) = (z.spulziel.take(), z.wiedergabe.as_mut()) {
                let gut = w.springen(ziel);
                sys::debug_text(&format!("Musik: gespult nach {}{}", zeit(w.sekunde()), if gut { "" } else { " (nichts mehr da)" }));
            }
        }
        _ => return,
    }
    anzeige_zeichnen(z, true);
}

/// Titel `i` von vorn spielen.
#[inline(never)]
fn starten(z: &mut Zustand, i: usize) {
    kern::ton::leeren();
    // alten Leser zuerst freigeben (Puffer 256 KB)
    z.wiedergabe = None;
    // ein Finger auf dem Balken meinte den vorigen Titel
    z.spulziel = None;
    z.spulen.loslassen();
    // ein grosses Cover des vorigen nicht fertig laden: Speicher
    z.lader.verwerfen();
    z.aktuell = Some(i);
    z.meldung = None;
    z.gestartet = sys::zeitzaehler();
    let p = pfad(&z.ordner, &z.titel[i]);
    z.angaben = musikinfo::lesen(&p, ohne_endung(&z.titel[i]), true);
    // bis das neue Cover da ist, bleibt das alte (meist dasselbe Album)
    match z.angaben.cover.take().filter(|_| !kern::thema::oldschool()) {
        Some(c) => z.lader.laden(&p, c),
        None => {
            z.cover = None;
            cover_merken(None);
        }
    }
    match Wiedergabe::oeffnen(&p) {
        Ok(w) => {
            sys::debug_text(&format!("Musik: spielt {} ({} Hz, {} Kanal/Kanäle)", z.titel[i], w.rate, w.kanaele));
            z.wiedergabe = Some(w);
            z.spielt = true;
        }
        Err(e) => {
            sys::debug_text(&format!("Musik: {} nicht spielbar: {e}", z.titel[i]));
            z.meldung = Some(format!("{}: {e}", kern::sprache::t("Cannot play", "Nicht spielbar")));
            z.wiedergabe = None;
            z.spielt = false;
        }
    }
    // gewählten Titel sichtbar halten
    z.lauf.zeigen_frei(i as i32, ZEILE_H, z.titel.len() as i32 * ZEILE_H, liste_sicht(LISTE));
}

/// Programm „musik“.
pub fn programm() {
    let arg = kern::argumente();
    let (ordner, datei_name) = if arg.is_empty() {
        (standard_ordner(), None)
    } else if dateimanager::art(&arg) == Some(false) {
        match arg.rsplit_once('/') {
            Some((o, n)) => (o.to_string(), Some(n.to_string())),
            None => (standard_ordner(), None),
        }
    } else {
        (arg.clone(), None)
    };
    let titel = titel_lesen(&ordner);
    let mut z = Zustand { ordner, titel, aktuell: None, wiedergabe: None, spielt: false, meldung: None, ton_ok: kern::ton::belegen(), gezeigt: None, lauf: Bildlauf::default(), laut: Lautregler::default(), spulen: Zug::neu((0, 0, 0, 0)), spulziel: None, zufall: None, wdh: 0, gestartet: 0, klang: Default::default(), angaben: Angaben::default(), cover: None, lader: Coverlader::default(), leser: Listenleser::default() };
    cover_merken(None);
    if !z.ton_ok {
        z.meldung = Some(kern::sprache::t("Sound is in use by another program", "Ton ist von anderem Programm belegt").into());
    }
    sys::debug_text(&format!("Musik: {} Titel in {}", z.titel.len(), z.ordner));
    if let Some(i) = datei_name.and_then(|n| z.titel.iter().position(|t| *t == n))
        && z.ton_ok
    {
        starten(&mut z, i);
    }
    // Rad/Wischen (Ereignis 6) blättert die Titelliste (Review Z72: ohne die
    // Maske kam es nie an)
    // Finger nur, solange das Fenster vorn ist: Balken und Regler haben keinen
    // Knopf und verstellten sich sonst unter dem Fenster davor
    sys::maske(0x8000_0027);
    let mut frames = Vec::with_capacity(4096);
    let mut log_s = 0u32;
    let mut liste_seit = sys::zeitzaehler();
    // kleinster Vorrat im Ring seit der letzten Zeile im Log
    let mut vorrat = usize::MAX;
    loop {
        // Finger auf dem Regler: auch ohne Ereignis nachsehen (Loslassen)
        // (das Klangbild klingt nach dem Anhalten noch aus)
        let e = match (z.spielt || z.klang.sichtbar(), z.laut.aktiv() || z.spulen.aktiv() || z.leser.laeuft() || z.lader.laeuft()) {
            (true, _) => sys::warte_ereignis_max(2),
            (_, true) => sys::warte_ereignis_max(5),
            _ => sys::warte_ereignis(),
        };
        match e {
            1 => zeichnen(&mut z),
            3 => {
                let id = sys::knopf_id() >> 8;
                let n = z.titel.len();
                match id {
                    1 => {
                        kern::ton::freigeben();
                        // (die Fäden brauchen noch einen Augenblick)
                        SPIELT.store(false, Relaxed);
                        return;
                    }
                    K_SPIELEN if n > 0 && z.ton_ok => {
                        if z.wiedergabe.is_none() {
                            // noch nichts gespielt: erster der Reihenfolge
                            // (gemischt: der zuerst gemischte)
                            let i = z.aktuell.unwrap_or_else(|| z.reihe().first().copied().unwrap_or(0));
                            starten(&mut z, i);
                        } else if z.spielt {
                            if let Some(w) = z.wiedergabe.as_mut() {
                                w.anhalten();
                            }
                            z.spielt = false;
                            sys::debug_text(&format!("Musik: Pause bei {}", zeit(z.wiedergabe.as_ref().map_or(0, |w| w.sekunde()))));
                        } else {
                            z.spielt = true;
                            sys::debug_text(&format!("Musik: weiter bei {}", zeit(z.wiedergabe.as_ref().map_or(0, |w| w.sekunde()))));
                        }
                        zeichnen(&mut z);
                    }
                    K_ZUFALL if n > 0 => {
                        z.zufall = if z.zufall.is_some() { None } else { Some(mischen(n, z.aktuell, sys::zeitzaehler())) };
                        sys::debug_text(&format!("Musik: Zufall {}", if z.zufall.is_some() { "an" } else { "aus" }));
                        zeichnen(&mut z);
                    }
                    K_WIEDERHOLEN if n > 0 => {
                        z.wdh = (z.wdh + 1) % 3;
                        sys::debug_text(&format!("Musik: Wiederholen {}", z.wdh));
                        zeichnen(&mut z);
                    }
                    K_NAECHSTER | K_ZURUECK if n > 0 && z.ton_ok => {
                        let reihe = z.reihe();
                        let i = z.aktuell.unwrap_or(reihe[0]);
                        // zurück: nach 3 s an den Anfang des Titels, sonst voriger
                        // (in der Reihenfolge, auch gemischt; Knöpfe laufen um);
                        // noch nichts gespielt: der erste der Reihenfolge
                        let neu = if z.aktuell.is_none() {
                            reihe[0]
                        } else if id == K_NAECHSTER {
                            nachbar(&reihe, i, 1, true).unwrap_or(i)
                        } else if z.wiedergabe.as_ref().is_some_and(|w| w.sekunde() >= 3) {
                            i
                        } else {
                            nachbar(&reihe, i, -1, true).unwrap_or(i)
                        };
                        sys::debug_text(&format!("Musik: {} → {}", if id == K_NAECHSTER { "nächster" } else { "zurück" }, z.titel[neu]));
                        starten(&mut z, neu);
                        zeichnen(&mut z);
                    }
                    k if k >= K_TITEL && ((k - K_TITEL) as usize) < n && z.ton_ok => {
                        let i = (k - K_TITEL) as usize;
                        // gemischt: ab dem gewählten Titel neu mischen, damit
                        // danach jeder andere genau einmal kommt
                        if z.zufall.is_some() {
                            z.zufall = Some(mischen(n, Some(i), sys::zeitzaehler()));
                        }
                        starten(&mut z, i);
                        zeichnen(&mut z);
                    }
                    _ => {}
                }
            }
            6 => {
                // Wischen über der Liste schiebt sie: nur sie neu zeichnen
                let s = sys::rollen().1;
                if s != 0 && z.lauf.schieben(s, z.titel.len() as i32 * ZEILE_H, liste_sicht(LISTE)) {
                    zeichnen_teil(&mut z, false);
                }
            }
            _ => {}
        }
        // Titelliste: gelesene Zeilen zeigen, höchstens alle 0,15 s
        if z.leser.laeuft() && sys::zeitzaehler().wrapping_sub(liste_seit) >= 15 {
            liste_seit = sys::zeitzaehler();
            let titel = &z.titel;
            if z.leser.abholen(|i| ohne_endung(&titel[i]).into()) {
                zeichnen_teil(&mut z, false);
            }
            GELESEN.store(z.leser.gelesen(), Relaxed);
        }
        let tasten = sys::maus(3);
        z.laut.schritt_mit(tasten);
        spulen_schritt(&mut z, tasten);
        if let Some(b) = z.lader.abholen() {
            sys::debug_text(&format!("Musik: Cover {}", if b.is_some() { "da" } else { "nicht lesbar" }));
            cover_merken(b.as_ref());
            z.cover = b.map(|b| b.gross);
            if !kern::thema::oldschool() {
                sys::neuzeichnen(3);
                ui::grund(KACHEL);
                kachel_zeichnen(&z);
                sys::neuzeichnen(2);
            }
        }
        if !z.titel.is_empty() {
            let mut klang = core::mem::take(&mut z.klang);
            klang_schritt(&mut klang, z.spielt, || tasten_zeichnen(&z));
            z.klang = klang;
        }
        // Ton nachfüllen
        if z.spielt
            && let Some(w) = z.wiedergabe.as_mut()
        {
            if w.gefuellt {
                vorrat = vorrat.min(kern::ton::belegt());
            }
            w.fuellen(lautstaerke(), &mut frames);
            if w.fertig() {
                let n = z.titel.len();
                let i = z.aktuell.unwrap_or(0);
                sys::debug_text(&format!("Musik: Ende von {}", z.titel[i]));
                // Wiederholen: Titel → derselbe; alle → nach dem letzten
                // wieder der erste (gemischt: neu gemischt); unter 1 s
                // gelaufen (defekt) → nie wiederholen
                let kurz = sys::zeitzaehler().wrapping_sub(z.gestartet) < 100;
                let folgt = match nach_ende(&z.reihe(), i, z.wdh, z.zufall.is_some(), kurz) {
                    Weiter::Titel(f) => Some(f),
                    Weiter::NeuMischen => {
                        let neu = neu_mischen(n, i, sys::zeitzaehler());
                        let erster = neu[0];
                        z.zufall = Some(neu);
                        Some(erster)
                    }
                    Weiter::Ende => None,
                };
                if kurz {
                    sys::debug_text(&format!("Musik: {} unter 1 s – nicht wiederholt", z.titel[i]));
                }
                if let Some(f) = folgt {
                    starten(&mut z, f);
                } else {
                    z.spielt = false;
                    z.wiedergabe = None;
                }
                zeichnen(&mut z);
            }
        }
        if z.spielt {
            anzeige_zeichnen(&mut z, true);
            // alle 2 s: Position und tatsächlich ausgegebene Frames (Nachweis)
            let s = SEKUNDE.load(Relaxed);
            if s >= log_s + 2 || s < log_s {
                log_s = s;
                sys::debug_text(&format!("Musik: {} bei {}, ausgegeben {} Frames, Vorrat mindestens {} ms", TITEL.holen(), zeit(s), kern::ton::gespielt(), vorrat.min(1 << 20) * 1000 / kern::ton::RATE as usize));
                vorrat = usize::MAX;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    /// „100 %“ neben dem Regler wird nicht gekürzt.
    #[test]
    fn volle_lautstaerke_passt() {
        assert!(kern::glatt::breite(super::Schrift::Text, "100 %") <= super::WERT);
    }

    /// Umrechner: jede Rate, auch 96 und 192 kHz (stürzte vorher ab, wenn
    /// die Lage über das Ende des Vorrats sprang); Länge und Ton bleiben.
    #[test]
    fn wandler_alle_raten() {
        for rate in [8_000u32, 22_050, 32_000, 44_100, 48_000, 88_200, 96_000, 192_000] {
            let mut w = super::Wandler::neu(rate);
            let mut aus = Vec::new();
            // 3 s Sinus mit 440 Hz, in Blöcken wie vom Decoder
            let quelle: Vec<i16> = (0..rate * 3).map(|i| ((f64::from(i) * 440.0 * std::f64::consts::TAU / f64::from(rate)).sin() * 10_000.0) as i16).collect();
            for b in quelle.chunks(1152) {
                w.einspeisen(b, 1);
                while !w.leer() {
                    aus.push(w.naechster(1.0) as u16 as i16);
                }
            }
            let soll = (kern::ton::RATE * 3) as usize;
            assert!(aus.len().abs_diff(soll) < 8, "{rate} Hz: {} statt {soll} Frames", aus.len());
            let null = aus.windows(2).filter(|p| (p[0] < 0) != (p[1] < 0)).count();
            assert!(null.abs_diff(440 * 2 * 3) < 6, "{rate} Hz: {null} Nulldurchgänge");
        }
    }

    /// Zufall und Wiederholen: Reihenfolge und Nachbarn.
    #[test]
    fn reihenfolge() {
        let r = [2, 0, 3, 1];
        assert_eq!(super::nachbar(&r, 0, 1, false), Some(3));
        assert_eq!(super::nachbar(&r, 1, 1, false), None, "Ende ohne Umlauf");
        assert_eq!(super::nachbar(&r, 1, 1, true), Some(2));
        assert_eq!(super::nachbar(&r, 2, -1, true), Some(1));
        assert_eq!(super::nachbar(&r, 9, 1, true), None, "unbekannter Titel");
        for saat in [1, 7, 12345, u32::MAX] {
            let m = super::mischen(6, Some(4), saat);
            assert_eq!(m[0], 4, "laufender Titel vorn");
            let mut s = m.clone();
            s.sort_unstable();
            assert_eq!(s, vec![0, 1, 2, 3, 4, 5], "jeder Titel genau einmal");
        }
        assert_ne!(super::mischen(8, None, 1), (0..8).collect::<Vec<_>>(), "gemischt");
        assert_eq!(super::mischen(0, None, 3), Vec::<usize>::new());
    }

    /// Z37: Ende eines Titels – Wiederholen, Neu-Mischen, defekte Titel.
    #[test]
    fn nach_dem_ende() {
        use super::{Weiter, nach_ende, neu_mischen};
        let r = [2, 0, 1];
        assert_eq!(nach_ende(&r, 2, 0, false, false), Weiter::Titel(0));
        assert_eq!(nach_ende(&r, 1, 0, false, false), Weiter::Ende, "ohne Wdh. Schluss");
        assert_eq!(nach_ende(&r, 1, 1, false, false), Weiter::Titel(2), "Wdh. alle: wieder vorn");
        assert_eq!(nach_ende(&r, 1, 1, true, false), Weiter::NeuMischen);
        assert_eq!(nach_ende(&r, 0, 2, false, false), Weiter::Titel(0), "Wdh. Titel");
        // unter 1 s gelaufen: nicht wiederholen, am Ende Schluss
        assert_eq!(nach_ende(&r, 0, 2, false, true), Weiter::Titel(1));
        assert_eq!(nach_ende(&r, 1, 1, true, true), Weiter::Ende);
        assert_eq!(nach_ende(&r, 1, 2, false, true), Weiter::Ende);
        // neu gemischt: der eben gelaufene Titel kommt nicht gleich wieder
        for saat in 1..200 {
            for n in 2..6 {
                let v = neu_mischen(n, saat as usize % n, saat);
                assert_ne!(v[0], saat as usize % n, "Saat {saat}, n {n}");
                let mut s = v.clone();
                s.sort_unstable();
                assert_eq!(s, (0..n).collect::<Vec<_>>());
            }
        }
        assert_eq!(neu_mischen(1, 0, 5), vec![0]);
    }

    /// Länge aus Bitrate und Grösse: 32 kbit/s, 31 824 Byte → 7 s (7,96);
    /// 48 kbit/s, 36 000 Byte → 6 s.
    #[test]
    fn laenge_schaetzen() {
        for (n, s) in [("Testton 1.mp3", 7), ("Testton 2.mp3", 6)] {
            let d = std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/daten").join(n)).unwrap();
            assert_eq!(super::laenge_geschaetzt(&d, d.len() as u64), Some(s), "{n}");
        }
        // mit ID3v2-Kopf (100 Byte Nutzdaten) davor; darin ein falscher
        // Frame-Kopf (128 kbit/s), der übersprungen werden muss
        let mut d = b"ID3\x03\x00\x00\x00\x00\x00\x64".to_vec();
        d.extend([0xFF, 0xFB, 0x90, 0x00].iter().cycle().take(100));
        d.extend(std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/daten/Testton 2.mp3")).unwrap());
        assert_eq!(super::laenge_geschaetzt(&d, d.len() as u64), Some(6));
        assert_eq!(super::laenge_geschaetzt(b"keine mp3", 9), None);
    }

    /// Die eigenen Testtöne (`werkzeuge/test_mp3.py`) lassen sich ganz
    /// dekodieren: Abtastrate, mono, Länge (306 bzw. 250 Frames × 1152).
    #[test]
    fn testtoene_dekodieren() {
        for (n, rate, werte) in [("Testton 1.mp3", 44_100, 306 * 1152), ("Testton 2.mp3", 48_000, 250 * 1152)] {
            let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/daten").join(n);
            let f = std::io::BufReader::new(std::fs::File::open(&p).unwrap());
            let mut r = nanomp3::Reader::<_, i16>::with_options(f, nanomp3::Options::default().skip_scan(true)).unwrap();
            let mut pcm = vec![0i16; nanomp3::MAX_SAMPLES_PER_FRAME];
            let mut n_ges = 0;
            let t = std::time::Instant::now();
            loop {
                let k = r.read(&mut pcm).unwrap();
                if k == 0 {
                    break;
                }
                n_ges += k;
                assert!(t.elapsed().as_secs() < 5, "{n}: hängt bei {n_ges}");
            }
            assert_eq!(r.sample_rate(), rate, "{n}");
            assert_eq!(r.channels(), Some(nanomp3::Channels::Mono), "{n}");
            assert_eq!(n_ges, werte, "{n}");
        }
    }

    /// D2: WAV – erzeugte Dateien (16 Bit stereo 22 050 Hz, 8 Bit mono
    /// 8 000 Hz, mit LIST-Block vor „data“) vollständig und wertgleich lesen;
    /// keine WAV bzw. 24 Bit wird abgelehnt.
    #[test]
    fn wav_lesen() {
        fn wav(rate: u32, kanaele: u16, bits: u16, daten: &[u8], mit_list: bool) -> Vec<u8> {
            let mut fmt = Vec::new();
            fmt.extend(1u16.to_le_bytes());
            fmt.extend(kanaele.to_le_bytes());
            fmt.extend(rate.to_le_bytes());
            fmt.extend((rate * u32::from(kanaele) * u32::from(bits / 8)).to_le_bytes());
            fmt.extend((kanaele * bits / 8).to_le_bytes());
            fmt.extend(bits.to_le_bytes());
            let mut d = b"WAVE".to_vec();
            d.extend(b"fmt ");
            d.extend(16u32.to_le_bytes());
            d.extend(fmt);
            if mit_list {
                d.extend(b"LIST");
                d.extend(5u32.to_le_bytes());
                d.extend(b"INFO\0\0"); // 5 Byte + Füllbyte
            }
            d.extend(b"data");
            d.extend((daten.len() as u32).to_le_bytes());
            d.extend(daten);
            let mut v = b"RIFF".to_vec();
            v.extend((d.len() as u32).to_le_bytes());
            v.extend(d);
            v
        }
        // 16 Bit stereo: 2205 Frames (0,1 s) Sägezahn
        let werte: Vec<i16> = (0..2205 * 2).map(|i| (i as i16).wrapping_mul(7)).collect();
        let roh: Vec<u8> = werte.iter().flat_map(|w| w.to_le_bytes()).collect();
        let mut w = super::WavLeser::neu(std::io::Cursor::new(wav(22_050, 2, 16, &roh, true))).unwrap();
        assert_eq!((w.rate, w.kanaele), (22_050, 2));
        let mut pcm = vec![0i16; 1152];
        let mut alle = Vec::new();
        loop {
            let n = w.lesen(&mut pcm);
            if n == 0 {
                break;
            }
            alle.extend_from_slice(&pcm[..n]);
        }
        assert_eq!(alle, werte);
        // 8 Bit mono
        let roh8: Vec<u8> = (0..800).map(|i| (i % 256) as u8).collect();
        let mut w = super::WavLeser::neu(std::io::Cursor::new(wav(8_000, 1, 8, &roh8, false))).unwrap();
        let n = w.lesen(&mut pcm);
        assert_eq!(n, 800);
        assert_eq!(pcm[0], -128 << 8);
        assert_eq!(pcm[128], 0);
        assert_eq!(w.lesen(&mut pcm), 0);
        // abgelehnt
        // Länge beim Schreiben nicht bekannt gewesen, Datei zu kurz: nur was da ist
        let roh = vec![1u8; 8_000 * 4 + 1];
        let mut d = wav(8_000, 1, 16, &roh, false);
        let i = d.windows(4).position(|w| w == b"data").unwrap() + 4;
        d[i..i + 4].fill(0xFF);
        let mut w = super::WavLeser::neu(std::io::Cursor::new(d)).unwrap().begrenzen().unwrap();
        assert_eq!(w.sekunden(), 2);
        let mut pcm = vec![0i16; 100_000];
        assert!(w.springen(1) && w.lesen(&mut pcm) == 8_000 && w.lesen(&mut pcm) == 0);
        // auch vom Ende zurück
        assert!(w.springen(0) && w.lesen(&mut pcm) == 16_000);
        assert!(super::WavLeser::neu(std::io::Cursor::new(b"RIFF\0\0\0\0WAVX".to_vec())).is_err());
        assert!(super::WavLeser::neu(std::io::Cursor::new(wav(44_100, 2, 24, &[0; 12], false))).is_err());
        assert!(super::spielbar("Lied.WAV") && super::spielbar("a.mp3") && super::spielbar("a.ogg") && super::spielbar("b.OGA") && !super::spielbar("a.flac"));
    }
}
