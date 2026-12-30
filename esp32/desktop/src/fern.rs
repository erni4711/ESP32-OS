//! Z75: Fernbedienung. Solange das Programm läuft (auch minimiert), zeigt
//! ein Browser im selben WLAN den Bildschirm des Geräts und bedient ihn mit
//! Maus, Finger und Tastatur.
//!
//! Schutz wie bei „Dateien über WLAN“: Die Adresse enthält einen zufälligen
//! Schlüssel, der nur auf dem Bildschirm steht und bei jedem Start neu ist;
//! andere Pfade bekommen 403. Der Sperrbildschirm mit PIN gilt auch hier.
//! Die Verbindung ist nicht verschlüsselt (HTTP) – nur im eigenen WLAN
//! benutzen; das Fenster sagt es.
//!
//! Ablauf: `GET /schluessel/` liefert die Seite (`fern.html`), die einen
//! WebSocket (`…/ws`) öffnet. Das Gerät schickt geänderte Streifen des
//! Bildschirms (RGB565 mit einer einfachen Lauflängen-Kodierung) in
//! begrenzten WebSocket-Fragmenten, das nächste Bild erst, wenn der Browser das letzte
//! bestätigt hat. Zurück kommen Tipps, Rad und Tasten. Ein zweiter
//! Browser löst den ersten ab.
//!
//! Tipps gehen denselben Weg wie die des Bildschirms: [`finger`] liefert
//! sie der Gestenerkennung in `Desktop::update`.

use crate::dateiserver::{FH, FY, K_STOPP, K_WLAN, STILL_FRIST, Verbindung, antwort, eigene_adresse, neuer_schluessel, stand_lage, stopp_lage};
use crate::ui::{self, Art, Schrift};
use core::sync::atomic::{
    AtomicBool, AtomicU32,
    Ordering::{Acquire, Relaxed, Release},
};
use kern::netz::{self, fehler::EWOULDBLOCK};
use kern::sprache::t;
use kern::sys;
use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const PORT: u16 = 8081;
/// Mindestabstand zweier Bilder
const TAKT: Duration = Duration::from_millis(40);
/// Höhe eines Aufnahme- und Kodierstreifens.
const STREIFEN: usize = sys::FERN_STREIFEN_H;
/// Breite eines Felds beim Vergleichen (Gerätepunkte)
const FELD: usize = 16;
/// Wird das kodierte Bild grösser, geht es in Teilen hinaus. So viel braucht
/// im Massstab 1 das schlimmste Bild (Rauschen über den ganzen Bildschirm).
const TEIL: usize = 500 * 1024;
/// So viel geht auf einmal hinaus (der Sendepuffer am Board); dazwischen wird
/// gelesen, was der Browser schickt.
const PORTION: usize = 14400;
/// Bestätigt der Browser ein Bild so lange nicht, ist er weg.
const BILD_FRIST: Duration = Duration::from_secs(10);
/// So lange darf eine Anfrage unvollständig sein (Browser öffnen gern
/// Verbindungen auf Vorrat); höchstens [`MAX_ANFRAGEN`] zugleich.
const ANFRAGE_FRIST: Duration = Duration::from_secs(5);
const MAX_ANFRAGEN: usize = 4;
/// So viele Tasten bleiben in der Schlange eines Programms frei (langer
/// eingefügter Text: der Rest wartet hier).
const TASTEN_RESERVE: usize = 40;

/// Für Tests: anderer Port (0 = [`PORT`]).
pub static TEST_PORT: AtomicU32 = AtomicU32::new(0);
static SCHLUESSEL: crate::Textmerker = crate::Textmerker::neu();
static STAND: crate::Textmerker = crate::Textmerker::neu();

/// Für Tests: der Schlüssel der laufenden Sitzung (leer = aus).
pub fn schluessel() -> String {
    SCHLUESSEL.holen()
}

/// Für Tests: „wartet“ oder „verbunden mit IP, N Bilder, M KB“.
pub fn stand() -> String {
    STAND.holen()
}

// --------------------------------------------------------------- Eingabe

/// Finger aus der Ferne: Schreiber und Leser werden durch `SITZUNG` serialisiert.
/// Eintrag: [`UNTEN`] | [`BEWEGT`] | x << 15 | y; die Liegezeit steht separat.
static RING: [AtomicU32; 64] = [const { AtomicU32::new(0) }; 64];
static RING_ZEIT: [AtomicU32; 64] = [const { AtomicU32::new(0) }; 64];
static SCHREIB: AtomicU32 = AtomicU32::new(0);
static LESE: AtomicU32 = AtomicU32::new(0);
static AKTUELL: AtomicU32 = AtomicU32::new(0);
static AKTUELL_ZEIT: AtomicU32 = AtomicU32::new(0);
static SEIT: AtomicU32 = AtomicU32::new(0);
/// Taste oder Rad aus der Ferne seit dem letzten [`aktiv`]
static TASTE: AtomicBool = AtomicBool::new(false);
const UNTEN: u32 = 1 << 31;
const BEWEGT: u32 = 1 << 30;
const ABGERISSEN: u32 = 1;
/// Liegezeit eines Fingers, dessen Browser weg ist (siehe [`finger`])
pub const WEG: u32 = u32::MAX;
/// So lange liegt ein Finger mindestens auf bzw. ist er mindestens weg (ms)
/// – ein Mausklick ist sonst kürzer als ein Bild und ginge verloren.
const MINDESTENS: u32 = 60;
/// Zeitzähler der letzten Nachricht des Browsers. Hält er einen Finger,
/// schickt die Seite alle 0,1 s ein Lebenszeichen; bleibt es
/// [`STILL`] Hundertstel aus (WLAN weg, Programm beendet), gilt der Finger
/// als losgelassen – sonst läge er für immer auf und das Gerät wäre nicht
/// mehr zu bedienen.
static PULS: AtomicU32 = AtomicU32::new(0);
/// So lange braucht ein Streifen des Bilds mindestens (Tests).
#[cfg(not(target_os = "espidf"))]
pub static TEST_STREIFEN_MS: AtomicU32 = AtomicU32::new(0);
/// So lange braucht das WLAN mindestens für [`PORTION`] (Tests).
#[cfg(not(target_os = "espidf"))]
pub static TEST_SENDEN_MS: AtomicU32 = AtomicU32::new(0);
const STILL: u32 = 250;

struct Sitzungsstand {
    naechste: u64,
    aktuelle: Option<u64>,
    los_melden: bool,
}

static SITZUNG: Mutex<Sitzungsstand> = Mutex::new(Sitzungsstand {
    naechste: 0,
    aktuelle: None,
    los_melden: false,
});

fn einreihen(e: u32, bewegung: bool, zeit: u32) -> bool {
    let s = SCHREIB.load(Relaxed);
    // Bewegungen dürfen ausfallen, Aufsetzen und Loslassen nicht (dafür
    // bleiben 16 Plätze frei)
    if s.wrapping_sub(LESE.load(Acquire)) >= if bewegung { 48 } else { 64 } {
        return false;
    }
    RING[(s % 64) as usize].store(e, Relaxed);
    RING_ZEIT[(s % 64) as usize].store(zeit, Relaxed);
    SCHREIB.store(s.wrapping_add(1), Release);
    true
}

fn loslassen_intern() {
    LESE.store(SCHREIB.load(Acquire), Release);
    AKTUELL.store(0, Relaxed);
}

/// Ferne Berührung beenden und alles Wartende verwerfen: jemand tippt am Gerät.
pub fn loslassen() {
    let _sitzung = SITZUNG.lock().expect("Fernbedienung: Sitzungslock");
    loslassen_intern();
}

/// Lage des fernen Fingers für dieses Bild (`ms` = Zeit der Gesten) und wie
/// lange er nach der Uhr des Browsers schon liegt (auch noch in dem Bild, in
/// dem er loslässt), [`WEG`] = die Verbindung riss ab; vom Desktop einmal je
/// Bild gerufen.
///
/// Die Zeit kommt vom Browser, weil das WLAN stocken kann: Kam nach dem
/// Aufsetzen 0,6 s nichts, wurde aus einem Wisch langes Drücken und startete
/// ein Spiel (29.12., Stresstest).
pub fn finger(ms: u64) -> (Option<(i32, i32)>, Option<u32>) {
    let ms = ms as u32;
    let mut sitzung = SITZUNG.lock().expect("Fernbedienung: Sitzungslock");
    if sitzung.los_melden {
        sitzung.los_melden = false;
        SEIT.store(ms, Relaxed);
        return (None, Some(WEG));
    }
    let mut zeit = None;
    if AKTUELL.load(Relaxed) & UNTEN != 0 && LESE.load(Relaxed) == SCHREIB.load(Acquire) && sys::zeitzaehler().wrapping_sub(PULS.load(Relaxed)) > STILL {
        loslassen_intern();
        SEIT.store(ms, Relaxed);
        zeit = Some(WEG);
    }
    let mut l = LESE.load(Relaxed);
    let mut a = AKTUELL.load(Relaxed);
    let s = SCHREIB.load(Acquire);
    if l != s {
        let lesen = |l: u32| RING[(l % 64) as usize].load(Relaxed);
        // Der Finger galt schon als weg: Was von ihm noch kommt, setzt nicht
        // neu auf
        while a & UNTEN == 0 && l != s && lesen(l) & BEWEGT != 0 {
            l = l.wrapping_add(1);
        }
        LESE.store(l, Release);
    }
    if l != s {
        let lesen = |l: u32| RING[(l % 64) as usize].load(Relaxed);
        // mehrere Bewegungen hintereinander: nur die letzte zählt
        while a & UNTEN != 0 && lesen(l) & UNTEN != 0 && l.wrapping_add(1) != s && lesen(l.wrapping_add(1)) & UNTEN != 0 {
            l = l.wrapping_add(1);
        }
        let e = lesen(l);
        let dauer = RING_ZEIT[(l % 64) as usize].load(Relaxed);
        let wechsel = (e ^ a) & UNTEN != 0;
        if !wechsel || ms.wrapping_sub(SEIT.load(Relaxed)) >= MINDESTENS {
            if wechsel {
                SEIT.store(ms, Relaxed);
                zeit = Some(if e == ABGERISSEN { WEG } else { dauer });
            }
            a = e;
            AKTUELL.store(a, Relaxed);
            AKTUELL_ZEIT.store(dauer, Relaxed);
            LESE.store(l.wrapping_add(1), Release);
        }
    }
    if a & UNTEN == 0 {
        return (None, zeit);
    }
    (Some(((a >> 15 & 0x7FFF) as i32, (a & 0x7FFF) as i32)), Some(AKTUELL_ZEIT.load(Relaxed)))
}

/// Ferne Eingabe seit dem letzten Aufruf? (Zählt als Berührung: weckt den
/// Bildschirm und hält ihn beim Tippen wach.)
pub fn aktiv() -> bool {
    let taste = TASTE.swap(false, Relaxed);
    taste || AKTUELL.load(Relaxed) & UNTEN != 0 || LESE.load(Relaxed) != SCHREIB.load(Relaxed)
}

/// Eine ferne Taste, die noch auf Platz im Programm wartet.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Taste {
    Zeichen(char),
    Code(u32),
}

/// Ownership of remote input, shared by all transports.
///
/// The transport must authenticate its client before calling `beginnen`, and
/// must drop the session on disconnect or timeout. A new session invalidates
/// the old one; callers must stop sending screen data when `ist_aktiv` is false.
pub struct FernSitzung {
    id: u64,
    unten: bool,
    tasten: VecDeque<Taste>,
}

impl FernSitzung {
    pub fn beginnen() -> Self {
        let mut stand = SITZUNG.lock().expect("Fernbedienung: Sitzungslock");
        stand.los_melden |= AKTUELL.load(Relaxed) & UNTEN != 0;
        loslassen_intern();
        stand.naechste = stand.naechste.checked_add(1).expect("Fernbedienung: Sitzungsnummern erschoepft");
        stand.aktuelle = Some(stand.naechste);
        Self { id: stand.naechste, unten: false, tasten: VecDeque::new() }
    }

    pub fn ist_aktiv(&self) -> bool {
        SITZUNG.lock().expect("Fernbedienung: Sitzungslock").aktuelle == Some(self.id)
    }

    /// Returns `None` after takeover, otherwise whether a frame was acknowledged.
    pub fn nachricht(&mut self, m: &str) -> Option<bool> {
        let mut stand = SITZUNG.lock().expect("Fernbedienung: Sitzungslock");
        if stand.aktuelle != Some(self.id) { return None; }
        let unten = self.unten;
        let schreib = SCHREIB.load(Relaxed);
        let bestaetigt = nachricht(m, &mut self.unten, &mut self.tasten);
        if unten && !self.unten && schreib == SCHREIB.load(Relaxed) {
            stand.los_melden |= AKTUELL.load(Relaxed) & UNTEN != 0;
            loslassen_intern();
        }
        self.tasten.truncate(4096);
        Some(bestaetigt)
    }

    /// Deliver queued keys, returning false if another session took over.
    pub fn tippen(&mut self) -> bool {
        let stand = SITZUNG.lock().expect("Fernbedienung: Sitzungslock");
        if stand.aktuelle != Some(self.id) { return false; }
        let mut frei = if self.tasten.is_empty() { 0 } else { sys::eingabe::tasten_frei().saturating_sub(TASTEN_RESERVE) };
        while frei > 0
            && let Some(t) = self.tasten.pop_front()
        {
            match t {
                Taste::Zeichen(c) => crate::tastatur::senden(c),
                Taste::Code(c) => sys::eingabe::taste(c),
            }
            frei -= 1;
        }
        true
    }
}

impl Drop for FernSitzung {
    fn drop(&mut self) {
        let mut stand = SITZUNG.lock().expect("Fernbedienung: Sitzungslock");
        if stand.aktuelle != Some(self.id) { return; }
        if self.unten && !einreihen(ABGERISSEN, false, 0) {
            stand.los_melden |= AKTUELL.load(Relaxed) & UNTEN != 0;
            loslassen_intern();
        }
        stand.aktuelle = None;
    }
}

/// Tastencode (Funktion 2) zu einem Tastennamen des Browsers.
fn taste(name: &str) -> Option<u32> {
    Some(match name {
        "Enter" => 13,
        "Backspace" => 8,
        "Tab" => 9,
        "Escape" => 27,
        "ArrowLeft" => 176,
        "ArrowDown" => 177,
        "ArrowUp" => 178,
        "ArrowRight" => 179,
        "Home" => 180,
        "End" => 181,
        "Delete" => 182,
        "PageDown" => 183,
        "PageUp" => 184,
        _ => return None,
    })
}

/// Liegezeit wie im Browser-Protokoll in 20-ms-Schritten begrenzen.
fn liegezeit(ms: i32) -> u32 {
    (ms / 20).clamp(0, 0x3FF) as u32 * 20
}

/// Bildpunkt im Browser (Gerätepunkt) → logischer Punkt des Bildschirms.
fn logisch(x: i32, y: i32) -> (i32, i32) {
    let m = kern::mass::display();
    let k = |v: i32| m.logisch(v.clamp(0, 0x7FFF)).clamp(0, 0x7FFF);
    (k(x), k(y))
}

/// Eine Nachricht des Browsers; Tasten kommen nach `tasten` (siehe
/// [`FernSitzung::tippen`]). Liefert true bei „z“ (Bild gezeichnet). „p“ ist nur
/// ein Lebenszeichen.
fn nachricht(m: &str, unten: &mut bool, tasten: &mut VecDeque<Taste>) -> bool {
    let mut z = m.chars();
    let art = z.next().unwrap_or(' ');
    let rest = z.as_str();
    // „x,y“, „x,y,richtung“ oder „x,y,ms“ (so lange liegt der Finger schon)
    let zahlen = || {
        let mut i = rest.split(',').map(|s| s.parse::<i32>().ok());
        Some((i.next()??, i.next()??, i.next().flatten().unwrap_or(0)))
    };
    PULS.store(sys::zeitzaehler(), Relaxed);
    if matches!(art, 't' | 'k' | 'w') {
        TASTE.store(true, Relaxed);
    }
    match art {
        'z' => return true,
        'd' | 'm' => {
            if let Some((x, y, t)) = zahlen()
                && (art == 'd' || *unten)
            {
                *unten = true;
                let (x, y) = logisch(x, y);
                let art = if art == 'm' { BEWEGT } else { 0 };
                let _ = einreihen(UNTEN | art | (x as u32) << 15 | y as u32, art != 0, liegezeit(t));
            }
        }
        'u' if *unten => {
            *unten = false;
            let _ = einreihen(0, false, liegezeit(rest.parse().unwrap_or(0)));
        }
        'w' => {
            // nicht, während irgendwo ein Finger aufliegt (das Rad liesse
            // die Maustaste los)
            if let Some((x, y, r)) = zahlen()
                && !*unten
                && sys::eingabe::beruehrung().is_none()
            {
                let (x, y) = logisch(x, y);
                sys::eingabe::maus(x, y, 0);
                sys::eingabe::scroll(0, r.signum());
            }
        }
        't' => {
            if let Some(c) = rest.chars().next().filter(|c| !c.is_control()) {
                tasten.push_back(Taste::Zeichen(c));
            }
        }
        'k' => {
            if let Some(c) = taste(rest) {
                tasten.push_back(Taste::Code(c << 8));
            }
        }
        _ => {}
    }
    false
}

// ------------------------------------------------------------------ Bild

/// Ein Rechteck kodieren: Kopf (x, y, Breite, Höhe als u16), dann bis zum
/// letzten Pixel Schritte: `00nnnnnn` n+1-mal der letzte Pixel, `01nnnnnn`
/// n+1 Pixel wie die Zeile darüber, `10nnnnnn` n+1 Pixel wörtlich (RGB565),
/// `110nnnnn n8` und `111nnnnn n8` wie die ersten beiden mit 13 Bit Länge.
/// `px` = Pixel des Rechtecks am Stück.
pub fn kodieren(x: usize, y: usize, breite: usize, px: &[u16], aus: &mut Vec<u8>) {
    let n = px.len();
    for v in [x, y, breite, n / breite.max(1)] {
        aus.extend_from_slice(&(v as u16).to_le_bytes());
    }
    let gleich = |i: usize| {
        let vorher = if i == 0 { 0 } else { px[i - 1] };
        px[i..].iter().take(8192).take_while(|&&p| p == vorher).count()
    };
    let oben = |i: usize| if i < breite { 0 } else { px[i..].iter().zip(&px[i - breite..]).take(8192).take_while(|(a, b)| a == b).count() };
    let mut i = 0;
    while i < n {
        let (g, o) = (gleich(i), oben(i));
        let k = g.max(o);
        if k > 0 {
            let art = u8::from(o > g);
            if k <= 64 {
                aus.push(art << 6 | (k - 1) as u8);
            } else {
                aus.push(0xC0 | art << 5 | ((k - 1) >> 8) as u8);
                aus.push((k - 1) as u8);
            }
            i += k;
            continue;
        }
        // wörtlich, bis sich ein Lauf ab zwei Pixeln lohnt
        let mut l = 1;
        while l < 64 && i + l < n && gleich(i + l).max(oben(i + l)) < 2 {
            l += 1;
        }
        aus.push(0x80 | (l - 1) as u8);
        for p in &px[i..i + l] {
            aus.extend_from_slice(&p.to_le_bytes());
        }
        i += l;
    }
}

/// Prüfwert der Punkte eines Felds: `h` = der bisherige. Eine einzelne
/// geänderte Stelle ändert ihn immer.
fn pruefwert(h: u64, px: &[u16]) -> u64 {
    px.chunks(4).fold(h, |h, c| {
        let v = c.iter().fold(0u64, |v, &p| v << 16 | u64::from(p));
        (h.rotate_left(23) ^ v).wrapping_mul(0x9E37_79B9_7F4A_7C15)
    })
}

/// Prüfwerte eines Bilds, `breite` × `hoehe` Punkte (Streifen zu `sh`
/// Zeilen), das der Browser noch schwarz zeigt.
pub fn schwarz(breite: usize, hoehe: usize, sh: usize) -> Vec<u64> {
    let mut alt = vec![0; breite.div_ceil(FELD) * hoehe.div_ceil(sh)];
    let leer = [0u16; FELD];
    for (i, h) in alt.iter_mut().enumerate() {
        let (sp, st) = (i % breite.div_ceil(FELD), i / breite.div_ceil(FELD));
        let zeile = &leer[..FELD.min(breite - sp * FELD)];
        *h = (0..sh.min(hoehe - st * sh)).fold(0, |h, _| pruefwert(h, zeile));
    }
    alt
}

/// Was sich im Streifen `neu` (`breite` Punkte je Zeile, oben bei Zeile `y`
/// des Bilds) geändert hat, an `aus` hängen; `alt` sind die Prüfwerte seiner
/// Felder. Ein ganzes altes Bild zum Vergleichen wäre so gross wie der
/// Bildschirm. Liefert, ob sich etwas geändert hat.
pub fn streifen(alt: &mut [u64], neu: &[u16], breite: usize, y: usize, feld: &mut Vec<u16>, aus: &mut Vec<u8>) -> bool {
    let (mut x0, mut x1) = (breite, 0);
    for (i, a) in alt.iter_mut().enumerate() {
        let (von, bis) = (i * FELD, ((i + 1) * FELD).min(breite));
        let h = neu.chunks_exact(breite).fold(0, |h, z| pruefwert(h, &z[von..bis]));
        if *a != h {
            *a = h;
            (x0, x1) = (x0.min(von), bis);
        }
    }
    if x1 == 0 {
        return false;
    }
    feld.clear();
    neu.chunks_exact(breite).for_each(|z| feld.extend_from_slice(&z[x0..x1]));
    kodieren(x0, y, x1 - x0, feld, aus);
    true
}

// ------------------------------------------------------------- WebSocket

/// SHA-1 (nur für den WebSocket-Handschlag, RFC 6455 schreibt es vor).
fn sha1(d: &[u8]) -> [u8; 20] {
    let mut h = [0x6745_2301u32, 0xEFCD_AB89, 0x98BA_DCFE, 0x1032_5476, 0xC3D2_E1F0];
    let mut m = d.to_vec();
    m.push(0x80);
    while m.len() % 64 != 56 {
        m.push(0);
    }
    m.extend_from_slice(&(d.len() as u64 * 8).to_be_bytes());
    for block in m.chunks_exact(64) {
        let mut w = [0u32; 80];
        for (w, c) in w.iter_mut().zip(block.chunks_exact(4)) {
            *w = u32::from_be_bytes([c[0], c[1], c[2], c[3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, w) in w.iter().enumerate() {
            let (f, k) = match i {
                0..20 => (b & c | !b & d, 0x5A82_7999u32),
                20..40 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..60 => (b & c | b & d | c & d, 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let x = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(*w);
            (a, b, c, d, e) = (x, a, b.rotate_left(30), c, d);
        }
        for (h, v) in h.iter_mut().zip([a, b, c, d, e]) {
            *h = h.wrapping_add(v);
        }
    }
    let mut aus = [0; 20];
    for (z, v) in aus.chunks_exact_mut(4).zip(h) {
        z.copy_from_slice(&v.to_be_bytes());
    }
    aus
}

fn base64(d: &[u8]) -> String {
    const Z: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for c in d.chunks(3) {
        let v = u32::from(c[0]) << 16 | u32::from(*c.get(1).unwrap_or(&0)) << 8 | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            s.push(if i <= c.len() { char::from(Z[(v >> (18 - 6 * i) & 63) as usize]) } else { '=' });
        }
    }
    s
}

/// Antwort auf `Sec-WebSocket-Key`.
fn handschlag(schluessel: &str) -> String {
    base64(&sha1(format!("{schluessel}258EAFA5-E914-47DA-95CA-C5AB0DC85B11").as_bytes()))
}

/// Kopf eines Rahmens vom Server (nie maskiert).
fn rahmen(art: u8, laenge: usize) -> Vec<u8> {
    rahmen_teil(art, laenge, true)
}

/// Wie [`rahmen`] für ein Stück einer Nachricht: `art` 0 = es geht weiter,
/// `ende` = das letzte.
fn rahmen_teil(art: u8, laenge: usize, ende: bool) -> Vec<u8> {
    let mut k = Vec::with_capacity(RAHMEN_MAX);
    k.push(u8::from(ende) << 7 | art);
    match laenge {
        0..126 => k.push(laenge as u8),
        126..65_536 => {
            k.push(126);
            k.extend_from_slice(&(laenge as u16).to_be_bytes());
        }
        _ => {
            k.push(127);
            k.extend_from_slice(&(laenge as u64).to_be_bytes());
        }
    }
    k
}

/// Längster Kopf eines Rahmens.
const RAHMEN_MAX: usize = 10;

/// Der Browser hält sich nicht an das, was die Seite schickt.
#[derive(Debug, PartialEq)]
struct Protokollfehler;

/// Nächster Rahmen des Browsers am Anfang von `b`: (Art, Inhalt, Länge).
/// `Ok(None)` = noch unvollständig. Die Seite schickt nur kurze, ungeteilte
/// Nachrichten (vom Browser maskiert).
fn rahmen_lesen(b: &[u8]) -> Result<Option<(u8, Vec<u8>, usize)>, Protokollfehler> {
    if b.len() < 2 {
        return Ok(None);
    }
    let (fin, art, maske) = (b[0] & 0x80 != 0, b[0] & 0x0F, b[1] & 0x80 != 0);
    if !fin || !maske || b[0] & 0x70 != 0 {
        return Err(Protokollfehler);
    }
    let (n, kopf) = match b[1] & 0x7F {
        126 if b.len() < 4 => return Ok(None),
        126 => (usize::from(u16::from_be_bytes([b[2], b[3]])), 4),
        127 => return Err(Protokollfehler),
        n => (usize::from(n), 2),
    };
    if n > 1024 {
        return Err(Protokollfehler);
    }
    if b.len() < kopf + 4 + n {
        return Ok(None);
    }
    let m = &b[kopf..kopf + 4];
    let inhalt = b[kopf + 4..kopf + 4 + n].iter().enumerate().map(|(i, x)| x ^ m[i % 4]).collect();
    Ok(Some((art, inhalt, kopf + 4 + n)))
}

// --------------------------------------------------------------- Programm

/// Der verbundene Browser.
struct Gast {
    v: Verbindung,
    von: String,
    ein: Vec<u8>,
    /// letztes Bild ist gezeichnet
    bereit: bool,
    sitzung: FernSitzung,
    /// Letzte übertragene Revision jedes Streifens.
    streifen_gesehen: Vec<Option<u32>>,
    /// Nächste Zeile und ob ein fragmentiertes Bild begonnen wurde.
    lauf: Option<(usize, bool)>,
    /// Prüfwerte des Bilds, das der Browser zeigt
    alt: Vec<u64>,
    /// Änderungszähler des letzten Bildes
    gesehen: Option<u32>,
    /// Streifen, mit dem das nächste Bild beginnt
    ab: usize,
    /// Mitten in einem Rahmen darf kein anderer hinaus
    mitten: bool,
    /// Antwort auf ein Ping, die noch hinaus muss
    pong: Vec<u8>,
    zuletzt: Instant,
    bilder: u32,
    bytes: u64,
    /// Summen in µs für das Log: Bildschirm lesen, vergleichen und
    /// kodieren, senden
    zeiten: [u32; 3],
}

impl Gast {
    /// `alt`: Prüfwerte der leeren, schwarzen Zeichenfläche im Browser
    fn neu(v: Verbindung, von: String, ein: Vec<u8>, alt: Vec<u64>, hoehe: usize) -> Gast {
        Gast { v, von, ein, bereit: true, sitzung: FernSitzung::beginnen(), alt, gesehen: None, ab: 0, streifen_gesehen: vec![None; hoehe.div_ceil(STREIFEN)], lauf: None, mitten: false, pong: Vec::new(), zuletzt: Instant::now(), bilder: 0, bytes: 0, zeiten: [0; 3] }
    }

    /// Nachrichten lesen; false = Verbindung zu Ende.
    fn lesen(&mut self) -> bool {
        let mut b = [0u8; 1024];
        // höchstens 32 KB je Runde, damit auch Bilder drankommen
        for _ in 0..32 {
            match netz::empfangen(self.v.nr, &mut b, netz::MSG_DONTWAIT) {
                Ok(0) => return false,
                Ok(n) => self.ein.extend_from_slice(&b[..n]),
                Err(EWOULDBLOCK) => break,
                Err(_) => return false,
            }
        }
        let mut ab = 0;
        loop {
            let (art, inhalt, n) = match rahmen_lesen(&self.ein[ab..]) {
                Ok(None) => break,
                Err(Protokollfehler) => return false,
                Ok(Some(r)) => r,
            };
            ab += n;
            match art {
                1 => {
                    if let Ok(m) = core::str::from_utf8(&inhalt) {
                        match self.sitzung.nachricht(m) {
                            Some(true) => self.bereit = true,
                            Some(false) => {}
                            None => return false,
                        }
                    }
                }
                8 => return false,
                9 => {
                    self.pong = rahmen(10, inhalt.len());
                    self.pong.extend(inhalt);
                }
                _ => {}
            }
        }
        self.ein.drain(..ab);
        if !self.mitten && !self.pong.is_empty() && !self.v.schreiben(&core::mem::take(&mut self.pong)) {
            return false;
        }
        self.sitzung.tippen()
    }

    /// Einen Streifen senden; Netz-I/O findet nie während der Aufnahme statt.
    fn bild_nativ(&mut self, p: &mut kern::grafik::Puffer, hoehe: usize, aus: &mut Vec<u8>) -> bool {
        if kern::start_laeuft() {
            return true;
        }
        if self.lauf.is_none() {
            if !self.bereit {
                return self.zuletzt.elapsed() < BILD_FRIST;
            }
            if self.zuletzt.elapsed() < TAKT {
                return true;
            }
        }
        let (y, mut begonnen) = self.lauf.unwrap_or((0, false));
        #[cfg(not(target_os = "espidf"))]
        std::thread::sleep(Duration::from_millis(TEST_STREIFEN_MS.load(Relaxed).into()));
        let zeilen = STREIFEN.min(hoehe - y);
        p.h = zeilen;
        let t = Instant::now();
        let stand = match sys::fern_streifen(p, y, hoehe, self.streifen_gesehen[y / STREIFEN]) {
            Ok(stand) => stand,
            Err(error) => {
                sys::debug_text(&format!("Fernbedienung: Bildschirmaufnahme fehlgeschlagen: {error}"));
                return false;
            }
        };
        self.zeiten[0] += t.elapsed().as_micros() as u32;
        let ende = y + zeilen == hoehe;
        if ende && (begonnen || stand.is_some()) {
            self.bereit = false;
        }
        if let Some(stand) = stand {
            aus.clear();
            aus.resize(RAHMEN_MAX, 0);
            if !begonnen { aus.push(1); }
            let t = Instant::now();
            kodieren(0, y, p.w, &p.px[..p.w * zeilen], aus);
            self.zeiten[1] += t.elapsed().as_micros() as u32;
            if !self.teil_senden(aus, begonnen, ende) { return false; }
            self.streifen_gesehen[y / STREIFEN] = Some(stand);
            begonnen = true;
        }
        if ende {
            if begonnen {
                if stand.is_none() {
                    aus.clear();
                    aus.resize(RAHMEN_MAX, 0);
                    if !self.teil_senden(aus, true, true) { return false; }
                }
                self.bilder += 1;
            }
            self.lauf = None;
            self.zuletzt = Instant::now();
        } else {
            self.lauf = Some((y + zeilen, begonnen));
        }
        true
    }

    /// Geänderte Streifen schicken; false = Verbindung zu Ende. `p` = Platz
    /// für einen Streifen, `feld` und `aus` zum Kodieren.
    fn bild_skaliert(&mut self, p: &mut kern::grafik::Puffer, feld: &mut Vec<u16>, aus: &mut Vec<u8>) -> bool {
        if !self.bereit {
            return self.zuletzt.elapsed() < BILD_FRIST;
        }
        if self.zuletzt.elapsed() < TAKT {
            return true;
        }
        // vorn Platz für den Rahmen: alles in einem Stück senden
        aus.clear();
        aus.resize(RAHMEN_MAX, 0);
        aus.push(1);
        let (breite, sh) = (p.gw(), p.gh());
        let felder = breite.div_ceil(FELD);
        let hoehe = kern::fenster::hoehe() as usize;
        // ein Teil dieses Bilds ist schon unterwegs
        let mut begonnen = false;
        let mut geaendert = false;
        let n = self.alt.len() / felder;
        for i in 0..n {
            let s = (self.ab + i) % n;
            #[cfg(not(target_os = "espidf"))]
            std::thread::sleep(Duration::from_millis(TEST_STREIFEN_MS.load(Relaxed).into()));
            // Das ganze Bild dauert am Waveshare 0,45 s: Kommt so lange nicht
            // an, dass der Finger weg ist, wird aus dem Tipp langes Drücken
            if !self.lesen() {
                return false;
            }
            // der letzte Streifen reicht vielleicht über den Rand: dann höher
            // ansetzen
            let y = (s * STREIFEN).min(hoehe - STREIFEN);
            let t = Instant::now();
            // Ein Programm, das startet, schafft Platz und braucht dafür immer
            // wieder kurz die Fenster. Wer hier Streifen um Streifen liest,
            // hält sie am Waveshare fast ohne Pause (28.12.: Der Browser
            // startete erst nach 4,4 s oder gar nicht)
            let start = kern::start_laeuft();
            // die Änderungen gelten ab dem Stand des ersten Streifens
            let Some(stand) = (if start { None } else { sys::mitlesen_streifen(p, y as i32, self.gesehen.filter(|_| i == 0)) }) else {
                if i == 0 {
                    return true;
                }
                // ein Fenster zeichnet gerade: hier geht es beim nächsten Mal
                // weiter. Wieder von oben kam das Bild nie bis nach unten,
                // solange der Browser rollte (29.12.)
                (self.gesehen, self.ab) = (None, s);
                break;
            };
            if i == 0 {
                self.zuletzt = Instant::now();
                self.gesehen = Some(stand);
            }
            let t1 = Instant::now();
            self.zeiten[0] += (t1 - t).as_micros() as u32;
            let oben = p.mass.kante(y as i32) as usize;
            geaendert |= streifen(&mut self.alt[s * felder..][..felder], &p.px, breite, oben, feld, aus);
            self.zeiten[1] += t1.elapsed().as_micros() as u32;
            // passt der nächste nicht mehr sicher, erst diesen Teil senden
            if aus.len() + 3 * breite * sh > TEIL {
                if !self.teil_senden(aus, begonnen, false) {
                    return false;
                }
                begonnen = true;
            }
        }
        if !geaendert {
            return true;
        }
        self.bereit = false;
        self.bilder += 1;
        self.teil_senden(aus, begonnen, true)
    }

    /// Alles schreiben und dabei weiter lesen: Ein Bild braucht am Waveshare im
    /// Mittel 0,4 s, stockt das WLAN, länger. Kam das Loslassen erst danach an,
    /// wurde aus dem Tipp langes Drücken (29.12.: 1 von 795).
    fn hinaus(&mut self, daten: &[u8]) -> bool {
        let (mut n, mut fort) = (0, Instant::now());
        while n < daten.len() {
            match netz::senden(self.v.nr, &daten[n..daten.len().min(n + PORTION)], netz::MSG_DONTWAIT) {
                Ok(k) if k > 0 => {
                    #[cfg(not(target_os = "espidf"))]
                    std::thread::sleep(Duration::from_millis(TEST_SENDEN_MS.load(Relaxed).into()));
                    (n, fort) = (n + k, Instant::now());
                }
                Ok(_) | Err(EWOULDBLOCK) => {
                    if fort.elapsed() > STILL_FRIST || self.v.warten() {
                        return false;
                    }
                }
                Err(_) => return false,
            }
            if !self.lesen() {
                return false;
            }
        }
        true
    }

    /// Schicken, was in `aus` steht (hinter dem Platz für den Rahmen), und
    /// `aus` für den nächsten Teil leeren.
    fn teil_senden(&mut self, aus: &mut Vec<u8>, begonnen: bool, ende: bool) -> bool {
        let kopf = rahmen_teil(if begonnen { 0 } else { 2 }, aus.len() - RAHMEN_MAX, ende);
        let ab = RAHMEN_MAX - kopf.len();
        aus[ab..RAHMEN_MAX].copy_from_slice(&kopf);
        self.bytes += (aus.len() - ab) as u64;
        let t = Instant::now();
        self.mitten = true;
        let ok = self.hinaus(&aus[ab..]);
        self.mitten = false;
        self.zeiten[2] += t.elapsed().as_micros() as u32;
        aus.truncate(RAHMEN_MAX);
        ok
    }
}

fn seite() -> String {
    include_str!("fern.html").replace("@TASTATUR@", t("Keyboard", "Tastatur")).replace("@NEU@", t("Reconnect", "Neu verbinden")).replace("@GETRENNT@", t("Disconnected", "Getrennt")).replace("@ANDERER@", t("Another device took over", "Ein anderes Gerät hat übernommen")).replace("@BILDER@", t("frames", "Bilder")).replace("@LANG@", t("Only the first 500 characters were pasted.", "Nur die ersten 500 Zeichen wurden eingefügt."))
}

/// Eine angenommene Verbindung, deren Kopf noch nicht ganz da ist. Gelesen
/// wird nebenher: Eine offene, stumme Verbindung hält das Bild nicht auf.
struct Anfrage {
    v: Verbindung,
    von: String,
    kopf: Vec<u8>,
    seit: Instant,
}

impl Anfrage {
    /// Weiterlesen: `Some(Some(n))` = Kopf vollständig (n Byte), `Some(None)`
    /// = noch nicht, None = aufgeben.
    fn lesen(&mut self) -> Option<Option<usize>> {
        let mut b = [0u8; 1024];
        loop {
            match netz::empfangen(self.v.nr, &mut b, netz::MSG_DONTWAIT) {
                Ok(0) => return None,
                Ok(n) => self.kopf.extend_from_slice(&b[..n]),
                Err(EWOULDBLOCK) => break,
                Err(_) => return None,
            }
            if self.kopf.len() > 8192 {
                break;
            }
        }
        match self.kopf.windows(4).position(|w| w == b"\r\n\r\n") {
            Some(i) => Some(Some(i + 4)),
            None => (self.kopf.len() <= 8192 && self.seit.elapsed() < ANFRAGE_FRIST).then_some(None),
        }
    }
}

/// Eine vollständige Anfrage beantworten: Seite ausliefern oder zum
/// WebSocket machen (true: `v` gehört jetzt dem neuen Gast).
fn beantworten(v: &mut Verbindung, kopf: &str, schluessel: &str, w: usize, h: usize) -> bool {
    let feld = |name: &str| kopf.lines().skip(1).filter_map(|l| l.split_once(':')).find(|(k, _)| k.trim().eq_ignore_ascii_case(name)).map(|(_, w)| w.trim().to_string());
    let basis = format!("/{schluessel}");
    let Some(p) = kopf.split(' ').nth(1).unwrap_or("").strip_prefix(&basis) else {
        antwort(v, "403 Forbidden", "text/plain; charset=utf-8", t("Wrong address - see the screen of the device", "Falsche Adresse - siehe Bildschirm des Geräts").as_bytes());
        return false;
    };
    match p {
        "" => {
            let _ = v.schreiben(format!("HTTP/1.1 301 Moved Permanently\r\nLocation: {basis}/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes());
            false
        }
        "/" => {
            antwort(v, "200 OK", "text/html; charset=utf-8", seite().as_bytes());
            false
        }
        "/ws" => {
            let websocket = feld("upgrade").is_some_and(|u| u.eq_ignore_ascii_case("websocket"));
            let Some(k) = feld("sec-websocket-key").filter(|k| websocket && k.len() <= 64) else {
                antwort(v, "400 Bad Request", "text/plain", b"websocket");
                return false;
            };
            let mut a = format!("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n\r\n", handschlag(&k)).into_bytes();
            // Begrüssung: Bildschirmgrösse
            let mut g = vec![2u8];
            g.extend_from_slice(&(w as u16).to_le_bytes());
            g.extend_from_slice(&(h as u16).to_le_bytes());
            a.extend(rahmen(2, g.len()));
            a.extend(g);
            v.schreiben(&a)
        }
        _ => {
            antwort(v, "404 Not Found", "text/plain", b"");
            false
        }
    }
}

fn zeichnen(adresse: Option<&str>, port: u16, schluessel: &str, gast: Option<&Gast>, fehler: Option<&str>) {
    sys::neuzeichnen(1);
    let name = t("Remote control", "Fernbedienung");
    let verbunden = gast.map(|_| crate::titel_mit(name, t("connected", "verbunden")));
    let titel = verbunden.as_deref().unwrap_or(name);
    let (fx, fw) = crate::breites_fenster();
    sys::fenster_fuellend((fx, FY, fw, FH + crate::hoeher(24)), 0xF0F0F0, titel);
    // der Titel aus `fenster` gilt nur beim Öffnen
    sys::titel(titel);
    ui::seite();
    if !crate::dateiserver::hindernis_zeichnen(adresse.is_some(), fehler) {
        crate::dateiserver::adresse_zeichnen(&format!("http://{}:{port}/{schluessel}/", adresse.unwrap_or_default()), false);
        let f = ui::farben();
        let (x, y, w, _) = stand_lage(false);
        let wer = gast.map_or_else(|| t("Nobody connected", "Niemand verbunden").to_string(), |g| format!("{} {}", t("Connected:", "Verbunden:"), g.von));
        let hinweise = [
            t("Minimise to see the desktop.", "Minimieren zeigt den Desktop."),
            t("Closing ends the access.", "Schliessen beendet den Zugriff."),
            t("Not encrypted: own Wi-Fi only.", "Unverschlüsselt: nur im eigenen WLAN."),
        ];
        sys::malen(|z| {
            crate::dateiserver::z_punkt(z, x, y + 9, w, &wer, gast.is_some());
            for (i, s) in hinweise.iter().enumerate() {
                ui::z_text(z, x, y + 31 + i as i32 * 18, w, Schrift::Klein, s, f.text2);
            }
        });
        ui::knopf(K_STOPP, stopp_lage(), Art::Normal, t("Stop", "Beenden"));
    }
    sys::neuzeichnen(2);
}

/// Programm „fern“.
pub fn programm() {
    let port = match TEST_PORT.load(Relaxed) {
        0 => PORT,
        p => p as u16,
    };
    let schluessel = if crate::dateiserver::FESTER_SCHLUESSEL.load(Relaxed) { crate::dateiserver::TEST_SCHLUESSEL.to_string() } else { neuer_schluessel() };
    let lauscher = crate::dateiserver::lauschen(port);
    let fehler = lauscher.as_ref().err().cloned();
    if lauscher.is_ok() {
        SCHLUESSEL.setzen(&schluessel);
    }
    STAND.setzen("wartet");
    sys::debug_text(&format!("Fernbedienung: Port {port}, {fehler:?}"));
    // Der Browser bekommt die Gerätepunkte des Displays
    let (w, h) = crate::shell::bildschirm();
    let mut puffer = kern::grafik::Puffer::fuer_display(w as usize, STREIFEN, 0);
    let (w, h) = (puffer.gw(), puffer.mass.kante(h) as usize);
    // gleich so gross, wie sie werden: Verdoppeln beim Wachsen liesse im Heap
    // Lücken zurück
    let mut feld = Vec::with_capacity(puffer.px.len());
    let mut aus = Vec::with_capacity(if kern::mass::display().eins() { RAHMEN_MAX + 1 + 8 + w * STREIFEN * 3 } else { TEIL });
    let mut gast: Option<Gast> = None;
    let mut anfragen: Vec<Anfrage> = Vec::new();
    let mut ip = eigene_adresse();
    let mut log = Instant::now();
    loop {
        // verbunden alle 10 ms, sonst seltener nachsehen
        let e = if gast.as_ref().is_some_and(|g| g.lauf.is_some()) {
            sys::pruefe_ereignis()
        } else {
            sys::warte_ereignis_max(if gast.is_some() { 1 } else { 5 })
        };
        let mut neu = e == 1;
        let mut ende = false;
        match e {
            2 => while sys::taste() & 0xFF != 1 {},
            3 => match sys::knopf_id() >> 8 {
                1 | K_STOPP => ende = true,
                K_WLAN => {
                    crate::einstellungen::oeffnen("wifi");
                }
                _ => {}
            },
            _ => {}
        }
        let jetzt = eigene_adresse();
        if jetzt != ip {
            // WLAN weg oder neue Adresse: die alten Verbindungen sind tot
            ip = jetzt;
            gast = None;
            anfragen.clear();
            STAND.setzen("wartet");
            neu = true;
        }
        if !ende
            && let Ok(l) = lauscher
            && let Ok((nr, von)) = netz::annehmen(l)
        {
            if anfragen.len() >= MAX_ANFRAGEN {
                anfragen.remove(0);
            }
            anfragen.push(Anfrage { v: Verbindung::neu(nr), von: von.ip().to_string(), kopf: Vec::new(), seit: Instant::now() });
        }
        let mut i = 0;
        while i < anfragen.len() {
            let n = match anfragen[i].lesen() {
                Some(None) => {
                    i += 1;
                    continue;
                }
                None => {
                    anfragen.remove(i);
                    continue;
                }
                Some(Some(n)) => n,
            };
            let Anfrage { mut v, von, mut kopf, .. } = anfragen.remove(i);
            let rest = kopf.split_off(n);
            let neuer_gast = beantworten(&mut v, &String::from_utf8_lossy(&kopf), &schluessel, w, h);
            // „Beenden“ oder Neuzeichnen, während die Antwort hinausging
            ende |= v.stopp;
            neu |= v.neu;
            if neuer_gast {
                sys::debug_text(&format!("Fernbedienung: verbunden mit {von}"));
                // löst einen anderen Browser ab und sagt es ihm (Grund 4000).
                // (Wartet noch Ungelesenes, bricht das Schliessen die
                // Verbindung ab, und der Grund kommt nicht an)
                if let Some(mut g) = gast.take() {
                    g.lesen();
                    let _ = netz::senden(g.v.nr, &[0x88, 2, 0x0F, 0xA0], netz::MSG_DONTWAIT);
                }
                gast = Some(Gast::neu(v, von, rest, schwarz(w, h, puffer.gh()), h));
                neu = true;
            }
        }
        if let Some(g) = &mut gast {
            let weiter = g.sitzung.ist_aktiv() && g.lesen() && if kern::mass::display().eins() {
                g.bild_nativ(&mut puffer, h, &mut aus)
            } else {
                g.bild_skaliert(&mut puffer, &mut feld, &mut aus)
            };
            ende |= g.v.stopp;
            neu |= core::mem::take(&mut g.v.neu);
            STAND.setzen(&format!("verbunden mit {}, {} Bilder, {} KB", g.von, g.bilder, g.bytes / 1024));
            if log.elapsed() >= Duration::from_secs(5) {
                log = Instant::now();
                let [l, v, s] = g.zeiten.map(|z| z / 1000 / g.bilder.max(1));
                sys::debug_text(&format!("Fernbedienung: {} (je Bild lesen {l}, kodieren {v}, senden {s} ms)", STAND.holen()));
            }
            if !weiter {
                if !g.sitzung.ist_aktiv() {
                    let _ = netz::senden(g.v.nr, &[0x88, 2, 0x0F, 0xA0], netz::MSG_DONTWAIT);
                }
                sys::debug_text(&format!("Fernbedienung: getrennt nach {} Bildern, {} KB", g.bilder, g.bytes / 1024));
                gast = None;
                STAND.setzen("wartet");
                neu = true;
            }
        }
        if ende {
            drop(gast);
            if let Ok(l) = lauscher {
                let _ = netz::schliessen(l);
            }
            SCHLUESSEL.setzen("");
            STAND.setzen("");
            return;
        }
        if neu {
            zeichnen(ip.as_deref(), port, &schluessel, gast.as_ref(), fehler.as_deref());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Gegenstück zu [`kodieren`] (wie in fern.html).
    fn dekodieren(d: &[u8], breite: usize, bild: &mut [u16]) {
        let zahl = |i: usize| usize::from(u16::from_le_bytes([d[i], d[i + 1]]));
        let mut i = 0;
        while i < d.len() {
            let (x, y, b, h) = (zahl(i), zahl(i + 2), zahl(i + 4), zahl(i + 6));
            i += 8;
            let mut p: Vec<u16> = Vec::new();
            while p.len() < b * h {
                let o = d[i];
                i += 1;
                let (art, l) = if o >> 6 == 3 {
                    i += 1;
                    (o >> 5 & 1, (usize::from(o & 31) << 8 | usize::from(d[i - 1])) + 1)
                } else {
                    (o >> 6, usize::from(o & 63) + 1)
                };
                for _ in 0..l {
                    let v = match art {
                        0 => p.last().copied().unwrap_or(0),
                        1 => p[p.len() - b],
                        _ => {
                            i += 2;
                            zahl(i - 2) as u16
                        }
                    };
                    p.push(v);
                }
            }
            assert_eq!(p.len(), b * h, "Schritte enden genau am letzten Pixel");
            for (z, zeile) in p.chunks(b).enumerate() {
                bild[(y + z) * breite + x..][..b].copy_from_slice(zeile);
            }
        }
    }

    /// Folge zufälliger Änderungen: Der Empfänger hat danach immer dasselbe
    /// Bild; ohne Änderung kommt nichts.
    #[test]
    fn streifen_hin_und_zurueck() {
        let (b, h) = (97usize, 53usize);
        let mut r = 88_172_645u32;
        let mut zufall = |n: usize| {
            r ^= r << 13;
            r ^= r >> 17;
            r ^= r << 5;
            r as usize % n
        };
        const SH: usize = 16;
        let mut neu = vec![0u16; b * h];
        let (mut alt, mut fern) = (schwarz(b, h, SH), neu.clone());
        for runde in 0..400 {
            let (x, y) = (zufall(b), zufall(h));
            let (w, z) = (1 + zufall(b - x), 1 + zufall(h - y));
            let (art, farbe) = (zufall(4), zufall(65_536) as u16);
            for yy in y..y + z {
                for xx in x..x + w {
                    neu[yy * b + xx] = match art {
                        0 => farbe,
                        1 => (xx * 31) as u16,
                        2 => (yy * 7) as u16,
                        _ => zufall(65_536) as u16,
                    };
                }
            }
            let (mut d, mut feld) = (Vec::new(), Vec::new());
            let mut alle = |d: &mut Vec<u8>| {
                let mut n = 0;
                for (s, (a, z)) in alt.chunks_mut(b.div_ceil(FELD)).zip(neu.chunks(b * SH)).enumerate() {
                    n += usize::from(streifen(a, z, b, s * SH, &mut feld, d));
                }
                n
            };
            alle(&mut d);
            dekodieren(&d, b, &mut fern);
            assert!(fern == neu, "Runde {runde}");
            d.clear();
            assert_eq!(alle(&mut d), 0);
            assert!(d.is_empty());
        }
        // einfarbig, 640 × 16: wenige Byte
        let mut d = Vec::new();
        kodieren(0, 0, 640, &[0x1234; 640 * 16], &mut d);
        assert!(d.len() < 16, "{} Byte", d.len());
    }

    #[test]
    fn handschlag_wie_in_rfc_6455() {
        assert_eq!(handschlag("dGhlIHNhbXBsZSBub25jZQ=="), "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
        assert_eq!(sha1(b"abc")[..4], [0xA9, 0x99, 0x3E, 0x36]);
        assert_eq!((base64(b"M"), base64(b"Ma"), base64(b"Man")), ("TQ==".into(), "TWE=".into(), "TWFu".into()));
    }

    #[test]
    fn rahmen_des_browsers() {
        // „Hello“ maskiert (RFC 6455, 5.7)
        let b = [0x81, 0x85, 0x37, 0xFA, 0x21, 0x3D, 0x7F, 0x9F, 0x4D, 0x51, 0x58];
        assert_eq!(rahmen_lesen(&b), Ok(Some((1, b"Hello".to_vec(), 11))));
        for n in 0..b.len() {
            assert_eq!(rahmen_lesen(&b[..n]), Ok(None), "{n} Byte");
        }
        assert_eq!(rahmen_lesen(&[0x81, 0x05, 1, 2, 3, 4, 5]), Err(Protokollfehler), "ohne Maske");
        assert_eq!(rahmen_lesen(&[0x01, 0x81, 0, 0, 0, 0, 65]), Err(Protokollfehler), "geteilt");
        assert_eq!(rahmen_lesen(&[0x82, 0xFE, 0xFF, 0xFF]), Err(Protokollfehler), "zu lang");
        assert_eq!(rahmen_lesen(&[0x82, 0xFF]), Err(Protokollfehler), "64-Bit-Länge");
        assert_eq!((rahmen(2, 5), rahmen(2, 300), rahmen(2, 70_000)[..2].to_vec()), (vec![0x82, 5], vec![0x82, 126, 1, 44], vec![0x82, 127]));
    }

    /// Klick kürzer als ein Bild: Aufsetzen und Loslassen je mindestens
    /// 60 ms; Bewegungen fallen bei vollem Ring aus, das Loslassen nie.
    #[test]
    fn finger_aus_der_ferne() {
        let mut unten = false;
        let mut tasten = VecDeque::new();
        let mut nachricht = |m: &str, unten: &mut bool| super::nachricht(m, unten, &mut tasten);
        for m in ["d10,20", "u", "d30,40"] {
            nachricht(m, &mut unten);
        }
        assert!(aktiv());
        nachricht("w", &mut unten);
        assert!(TASTE.load(Relaxed), "Rad zählt als Eingabe");
        let lage: Vec<_> = (0..20).map(|i| finger(1000 + i * 16).0).collect();
        let auf = lage.iter().take_while(|l| **l == Some((10, 20))).count();
        assert!(auf >= 4, "{lage:?}");
        let weg = lage[auf..].iter().take_while(|l| l.is_none()).count();
        assert!(weg >= 4, "{lage:?}");
        assert_eq!(lage.last(), Some(&Some((30, 40))));
        // mehrere Bewegungen: das nächste Bild zeigt schon die letzte
        for i in 0..5 {
            nachricht(&format!("m{i},5"), &mut unten);
        }
        assert_eq!(finger(2000), (Some((4, 5)), Some(0)));
        // die Zeit, wie lange er liegt, kommt vom Browser
        nachricht("m4,5,700", &mut unten);
        assert_eq!(finger(2016), (Some((4, 5)), Some(700)));
        for i in 0..500 {
            nachricht(&format!("m{i},5,{}", 700 + i), &mut unten);
        }
        nachricht("u1240", &mut unten);
        assert!(!unten);
        let _ = aktiv();
        let ende: Vec<_> = (0..200).map(|i| finger(5000 + i * 16)).collect();
        assert_eq!(ende[199], (None, None), "losgelassen");
        assert_eq!(ende.iter().find(|e| e.0.is_none()), Some(&(None, Some(1240))), "lag so lange");
        assert!(!aktiv());
        // ohne Aufsetzen keine Bewegung, Unsinn stört nicht
        for m in ["m1,2", "u", "", "dx,y", "d", "w", "k", "kF99", "t\u{7}", "p", "kBackspace", "tä"] {
            nachricht(m, &mut unten);
        }
        let _ = aktiv();
        assert!(!unten && !aktiv());
        // wer am Gerät tippt, beendet die ferne Berührung samt Wartendem
        nachricht("d5,5", &mut unten);
        assert_eq!(finger(9000).0, Some((5, 5)));
        nachricht("m6,6", &mut unten);
        loslassen();
        assert_eq!(finger(9016), (None, None));
        // … und was von ihr noch unterwegs war, setzt nicht neu auf
        nachricht("m7,7,300", &mut unten);
        nachricht("u320", &mut unten);
        assert!((0..20).all(|i| finger(9100 + i * 16).0.is_none()));
        assert!(!aktiv());
        // Verbindung weg, während der Finger liegt: kein gewöhnliches Loslassen
        nachricht("d5,5", &mut unten);
        assert_eq!(finger(9500).0, Some((5, 5)));
        einreihen(ABGERISSEN, false, 0);
        assert_eq!(finger(9600), (None, Some(WEG)));
        assert_eq!(finger(9616), (None, None));
        // Native displays can exceed the old 10-bit coordinate range.
        assert!(einreihen(UNTEN | 1200 << 15 | 700, false, 0));
        assert_eq!(finger(9700), (Some((1200, 700)), Some(0)));
        assert!(einreihen(UNTEN | BEWEGT | 1250 << 15 | 710, true, 700));
        assert_eq!(finger(9716), (Some((1250, 710)), Some(700)));
        assert!(einreihen(0, false, 1240));
        assert_eq!(finger(9800), (None, Some(1240)));
        // Tasten warten geordnet
        assert_eq!(tasten, [Taste::Code(8 << 8), Taste::Zeichen('ä')]);
    }
}
