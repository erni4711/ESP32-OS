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

use crate::dateiserver::{FH, FW, FX, FY, K_STOPP, K_WLAN, Verbindung, antwort, eigene_adresse, neuer_schluessel, stand_lage, stopp_lage};
use crate::ui::{self, Art, Schrift};
use core::sync::atomic::{
    AtomicBool, AtomicU32,
    Ordering::{Acquire, Relaxed, Release},
};
use kern::netz::{self, fehler::EWOULDBLOCK};
use kern::sprache::t;
use kern::sys;
use std::collections::VecDeque;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::time::{Duration, Instant};

pub const PORT: u16 = 8081;
/// Mindestabstand zweier Bilder
const TAKT: Duration = Duration::from_millis(40);
/// Höhe eines Aufnahme- und Kodierstreifens.
const STREIFEN: usize = sys::FERN_STREIFEN_H;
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

/// Finger aus der Ferne: Ring mit einem Schreiber (dieses Programm) und
/// einem Leser (`Desktop::update`). Eintrag: [`UNTEN`] | x << 16 | y, 0 = los.
static RING: [AtomicU32; 64] = [const { AtomicU32::new(0) }; 64];
static SCHREIB: AtomicU32 = AtomicU32::new(0);
static LESE: AtomicU32 = AtomicU32::new(0);
static AKTUELL: AtomicU32 = AtomicU32::new(0);
static SEIT: AtomicU32 = AtomicU32::new(0);
/// Taste oder Rad aus der Ferne seit dem letzten [`aktiv`]
static TASTE: AtomicBool = AtomicBool::new(false);
const UNTEN: u32 = 1 << 31;
/// So lange liegt ein Finger mindestens auf bzw. ist er mindestens weg (ms)
/// – ein Mausklick ist sonst kürzer als ein Bild und ginge verloren.
const MINDESTENS: u32 = 60;
/// Zeitzähler der letzten Nachricht des Browsers. Hält er einen Finger,
/// schickt die Seite alle 0,5 s ein Lebenszeichen; bleibt es
/// [`STILL`] Hundertstel aus (WLAN weg, Programm beendet), gilt der Finger
/// als losgelassen – sonst läge er für immer auf und das Gerät wäre nicht
/// mehr zu bedienen.
static PULS: AtomicU32 = AtomicU32::new(0);
const STILL: u32 = 250;

fn einreihen(e: u32, bewegung: bool) {
    let s = SCHREIB.load(Relaxed);
    // Bewegungen dürfen ausfallen, Aufsetzen und Loslassen nicht (dafür
    // bleiben 16 Plätze frei)
    if s.wrapping_sub(LESE.load(Acquire)) >= if bewegung { 48 } else { 64 } {
        return;
    }
    RING[(s % 64) as usize].store(e, Relaxed);
    SCHREIB.store(s.wrapping_add(1), Release);
}

/// Ferne Berührung beenden und alles Wartende verwerfen (nur der Leser,
/// `Desktop::update`): jemand tippt am Gerät.
pub fn loslassen() {
    LESE.store(SCHREIB.load(Acquire), Release);
    AKTUELL.store(0, Relaxed);
}

/// Lage des fernen Fingers für dieses Bild (`ms` = Zeit der Gesten); vom
/// Desktop einmal je Bild gerufen.
pub fn finger(ms: u64) -> Option<(i32, i32)> {
    let ms = ms as u32;
    if AKTUELL.load(Relaxed) & UNTEN != 0 && LESE.load(Relaxed) == SCHREIB.load(Acquire) && sys::zeitzaehler().wrapping_sub(PULS.load(Relaxed)) > STILL {
        loslassen();
        SEIT.store(ms, Relaxed);
    }
    let mut l = LESE.load(Relaxed);
    let mut a = AKTUELL.load(Relaxed);
    let s = SCHREIB.load(Acquire);
    if l != s {
        let lesen = |l: u32| RING[(l % 64) as usize].load(Relaxed);
        // mehrere Bewegungen hintereinander: nur die letzte zählt
        while a & UNTEN != 0 && lesen(l) & UNTEN != 0 && l.wrapping_add(1) != s && lesen(l.wrapping_add(1)) & UNTEN != 0 {
            l = l.wrapping_add(1);
        }
        let e = lesen(l);
        let wechsel = (e ^ a) & UNTEN != 0;
        if !wechsel || ms.wrapping_sub(SEIT.load(Relaxed)) >= MINDESTENS {
            if wechsel {
                SEIT.store(ms, Relaxed);
            }
            a = e;
            AKTUELL.store(a, Relaxed);
            LESE.store(l.wrapping_add(1), Release);
        }
    }
    (a & UNTEN != 0).then_some(((a >> 16 & 0x7FFF) as i32, (a & 0xFFFF) as i32))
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

/// Eine Nachricht des Browsers; Tasten kommen nach `tasten` (siehe
/// [`Gast::tippen`]). Liefert true bei „z“ (Bild gezeichnet). „p“ ist nur
/// ein Lebenszeichen.
fn nachricht(m: &str, unten: &mut bool, tasten: &mut VecDeque<Taste>) -> bool {
    let mut z = m.chars();
    let art = z.next().unwrap_or(' ');
    let rest = z.as_str();
    // „x,y“ oder „x,y,richtung“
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
            if let Some((x, y, _)) = zahlen()
                && (art == 'd' || *unten)
            {
                *unten = true;
                einreihen(UNTEN | (x.clamp(0, 0x7FFF) as u32) << 16 | y.clamp(0, 0xFFFF) as u32, art == 'm');
            }
        }
        'u' if *unten => {
            *unten = false;
            einreihen(0, false);
        }
        'w' => {
            // nicht, während irgendwo ein Finger aufliegt (das Rad liesse
            // die Maustaste los)
            if let Some((x, y, r)) = zahlen()
                && !*unten
                && sys::eingabe::beruehrung().is_none()
            {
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

/// Geänderte Streifen zwischen `alt` und `neu` (gleich grosse Bilder,
/// `breite` Pixel je Zeile) an `aus` hängen und in `alt` nachführen.
/// Liefert die Zahl der Rechtecke.
pub fn streifen(alt: &mut [u16], neu: &[u16], breite: usize, aus: &mut Vec<u8>) -> usize {
    let mut anzahl = 0;
    let mut feld = Vec::with_capacity(breite * STREIFEN);
    for (s, (a, n)) in alt.chunks_mut(breite * STREIFEN).zip(neu.chunks(breite * STREIFEN)).enumerate() {
        // Hülle der Änderungen in diesem Streifen
        let (mut x0, mut x1, mut y0, mut y1) = (breite, 0, usize::MAX, 0);
        for (y, (za, zn)) in a.chunks(breite).zip(n.chunks(breite)).enumerate() {
            if za == zn {
                continue;
            }
            x0 = x0.min(za.iter().zip(zn).position(|(p, q)| p != q).unwrap_or(0));
            x1 = x1.max(za.iter().zip(zn).rposition(|(p, q)| p != q).unwrap_or(0) + 1);
            y0 = y0.min(y);
            y1 = y + 1;
        }
        if x1 == 0 {
            continue;
        }
        feld.clear();
        for y in y0..y1 {
            let z = y * breite + x0..y * breite + x1;
            feld.extend_from_slice(&n[z.clone()]);
            a[z.clone()].copy_from_slice(&n[z]);
        }
        kodieren(x0, s * STREIFEN + y0, x1 - x0, &feld, aus);
        anzahl += 1;
    }
    anzahl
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
    rahmen_teil(art, true, laenge)
}

fn rahmen_teil(art: u8, ende: bool, laenge: usize) -> Vec<u8> {
    let mut k = Vec::with_capacity(RAHMEN_MAX);
    k.push(if ende { 0x80 | art } else { art });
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
    unten: bool,
    /// Tasten, die noch auf Platz im Programm warten
    tasten: VecDeque<Taste>,
    /// Letzte übertragene Revision jedes Streifens.
    gesehen: Vec<Option<u32>>,
    /// Nächste Zeile und ob ein fragmentiertes Bild begonnen wurde.
    lauf: Option<(usize, bool)>,
    zuletzt: Instant,
    bilder: u32,
    bytes: u64,
    /// Summen in µs für das Log: Bildschirm lesen, vergleichen und
    /// kodieren, senden
    zeiten: [u32; 3],
}

impl Drop for Gast {
    fn drop(&mut self) {
        // ein gehaltener Finger bliebe sonst für immer liegen
        if self.unten {
            einreihen(0, false);
        }
    }
}

impl Gast {
    fn neu(v: Verbindung, von: String, ein: Vec<u8>, hoehe: usize) -> Gast {
        Gast { v, von, ein, bereit: true, unten: false, tasten: VecDeque::new(), gesehen: vec![None; hoehe.div_ceil(STREIFEN)], lauf: None, zuletzt: Instant::now(), bilder: 0, bytes: 0, zeiten: [0; 3] }
    }

    /// Wartende Tasten weitergeben, solange das Programm Platz hat.
    fn tippen(&mut self) {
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
                    if let Ok(m) = core::str::from_utf8(&inhalt)
                        && nachricht(m, &mut self.unten, &mut self.tasten)
                    {
                        self.bereit = true;
                    }
                }
                8 => return false,
                9 => {
                    let mut k = rahmen(10, inhalt.len());
                    k.extend(inhalt);
                    if !self.v.schreiben(&k) {
                        return false;
                    }
                }
                _ => {}
            }
        }
        self.ein.drain(..ab);
        // eine Seite schickt höchstens 500 eingefügte Zeichen am Stück
        self.tasten.truncate(4096);
        self.tippen();
        true
    }

    /// Einen Streifen senden; Netz-I/O findet nie während der Aufnahme statt.
    fn bild(&mut self, p: &mut kern::grafik::Puffer, hoehe: usize, aus: &mut Vec<u8>) -> bool {
        if self.lauf.is_none() {
            if !self.bereit {
                return self.zuletzt.elapsed() < BILD_FRIST;
            }
            if self.zuletzt.elapsed() < TAKT {
                return true;
            }
        }
        let (y, mut begonnen) = self.lauf.unwrap_or((0, false));
        let zeilen = STREIFEN.min(hoehe - y);
        p.h = zeilen;
        let t = Instant::now();
        let stand = match sys::fern_streifen(p, y, hoehe, self.gesehen[y / STREIFEN]) {
            Ok(stand) => stand,
            Err(error) => {
                sys::debug_text(&format!("Fernbedienung: Bildschirmaufnahme fehlgeschlagen: {error}"));
                return false;
            }
        };
        self.zeiten[0] += t.elapsed().as_micros() as u32;
        let ende = y + zeilen == hoehe;
        if let Some(stand) = stand {
            aus.clear();
            aus.resize(RAHMEN_MAX, 0);
            if !begonnen { aus.push(1); }
            let t = Instant::now();
            kodieren(0, y, p.w, &p.px[..p.w * zeilen], aus);
            self.zeiten[1] += t.elapsed().as_micros() as u32;
            let kopf = rahmen_teil(if begonnen { 0 } else { 2 }, ende, aus.len() - RAHMEN_MAX);
            let ab = RAHMEN_MAX - kopf.len();
            aus[ab..RAHMEN_MAX].copy_from_slice(&kopf);
            self.bytes += (aus.len() - ab) as u64;
            let t = Instant::now();
            let ok = self.v.schreiben(&aus[ab..]);
            self.zeiten[2] += t.elapsed().as_micros() as u32;
            if !ok { return false; }
            self.gesehen[y / STREIFEN] = Some(stand);
            begonnen = true;
        }
        if ende {
            if begonnen {
                if stand.is_none() && !self.v.schreiben(&rahmen_teil(0, true, 0)) { return false; }
                self.bereit = false;
                self.bilder += 1;
            }
            self.lauf = None;
            self.zuletzt = Instant::now();
        } else {
            self.lauf = Some((y + zeilen, begonnen));
        }
        true
    }
}

fn seite() -> String {
    include_str!("fern.html").replace("@TASTATUR@", t("Keyboard", "Tastatur")).replace("@NEU@", t("Reconnect", "Neu verbinden")).replace("@GETRENNT@", t("Disconnected", "Getrennt"))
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
    let titel = if gast.is_some() { t("Remote control - connected", "Fernbedienung - verbunden") } else { t("Remote control", "Fernbedienung") };
    sys::fenster_fuellend((FX, FY, FW, FH), 0xF0F0F0, titel);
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
    let lauscher = netz::oeffnen(netz::AF_INET4, netz::SOCK_STREAM | netz::SO_NONBLOCK, netz::IPPROTO_TCP).and_then(|nr| {
        let r = netz::binden(nr, SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, port)).and_then(|_| netz::lauschen(nr, 4));
        if r.is_err() {
            let _ = netz::schliessen(nr);
        }
        r.map(|_| nr)
    });
    let fehler = lauscher.as_ref().err().map(|&e| {
        let grund = if e == netz::fehler::EADDRINUSE { format!("{} {port}", t("port in use:", "Port belegt:")) } else { format!("{} {e}", t("error", "Fehler")) };
        format!("{} {grund}", t("Server could not start:", "Server startet nicht:"))
    });
    if lauscher.is_ok() {
        SCHLUESSEL.setzen(&schluessel);
    }
    STAND.setzen("wartet");
    sys::debug_text(&format!("Fernbedienung: Port {port}, {fehler:?}"));
    let (w, h) = crate::shell::bildschirm();
    let (w, h) = (w as usize, h as usize);
    let rows = h.min(STREIFEN);
    let mut puffer = kern::grafik::Puffer::neu(w, rows, 0);
    let mut aus = Vec::with_capacity(RAHMEN_MAX + 1 + 8 + w * rows * 3);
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
                drop(gast.take());
                gast = Some(Gast::neu(v, von, rest, h));
                neu = true;
            }
        }
        if let Some(g) = &mut gast {
            let weiter = g.lesen() && g.bild(&mut puffer, h, &mut aus);
            ende |= g.v.stopp;
            neu |= core::mem::take(&mut g.v.neu);
            STAND.setzen(&format!("verbunden mit {}, {} Bilder, {} KB", g.von, g.bilder, g.bytes / 1024));
            if log.elapsed() >= Duration::from_secs(5) {
                log = Instant::now();
                let [l, v, s] = g.zeiten.map(|z| z / 1000 / g.bilder.max(1));
                sys::debug_text(&format!("Fernbedienung: {} (je Bild lesen {l}, kodieren {v}, senden {s} ms)", STAND.holen()));
            }
            if !weiter {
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
        let mut neu = vec![0u16; b * h];
        let (mut alt, mut fern) = (neu.clone(), neu.clone());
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
            let mut d = Vec::new();
            streifen(&mut alt, &neu, b, &mut d);
            dekodieren(&d, b, &mut fern);
            assert!(alt == neu && fern == neu, "Runde {runde}");
            d.clear();
            assert_eq!(streifen(&mut alt, &neu, b, &mut d), 0);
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
        let lage: Vec<_> = (0..20).map(|i| finger(1000 + i * 16)).collect();
        let auf = lage.iter().take_while(|l| **l == Some((10, 20))).count();
        assert!(auf >= 4, "{lage:?}");
        let weg = lage[auf..].iter().take_while(|l| l.is_none()).count();
        assert!(weg >= 4, "{lage:?}");
        assert_eq!(lage.last(), Some(&Some((30, 40))));
        // mehrere Bewegungen: das nächste Bild zeigt schon die letzte
        for i in 0..5 {
            nachricht(&format!("m{i},5"), &mut unten);
        }
        assert_eq!(finger(2000), Some((4, 5)));
        for i in 0..500 {
            nachricht(&format!("m{i},5"), &mut unten);
        }
        nachricht("u", &mut unten);
        assert!(!unten);
        let _ = aktiv();
        let ende = (0..200).map(|i| finger(5000 + i * 16)).last().flatten();
        assert_eq!(ende, None, "losgelassen");
        assert!(!aktiv());
        // ohne Aufsetzen keine Bewegung, Unsinn stört nicht
        for m in ["m1,2", "u", "", "dx,y", "d", "w", "k", "kF99", "t\u{7}", "p", "kBackspace", "tä"] {
            nachricht(m, &mut unten);
        }
        let _ = aktiv();
        assert!(!unten && !aktiv());
        // wer am Gerät tippt, beendet die ferne Berührung samt Wartendem
        nachricht("d5,5", &mut unten);
        assert_eq!(finger(9000), Some((5, 5)));
        nachricht("m6,6", &mut unten);
        loslassen();
        assert_eq!(finger(9016), None);
        // Tasten warten geordnet
        assert_eq!(tasten, [Taste::Code(8 << 8), Taste::Zeichen('ä')]);
    }
}
