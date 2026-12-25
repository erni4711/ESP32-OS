//! Z47 (a): Meshtastic-Protokoll (öffentlicher Kanal „LongFast“).
//!
//! Über Funk: 16 Byte Kopf (Little Endian), danach die mit AES-128-CTR
//! verschlüsselte `Data`-Protobuf. Nonce = Paket-ID (u64 LE), Absender
//! (u32 LE), 4 Nullbytes. Standardschlüssel „AQ==“, Kanal-Hash = XOR der
//! Namensbytes ^ XOR der Schlüsselbytes (LongFast: 0x08).
//!
//! [`Mesh`] ist ein Knoten ohne Funk: Pakete hinein ([`Mesh::empfangen`]),
//! fällige Pakete heraus ([`Mesh::faellig`]). Er merkt sich gesehene Pakete,
//! leitet fremde mit Wartezeit nach SNR weiter (und lässt es, wenn ein
//! anderer schneller war), hält die Sendezeit unter 10 % pro Stunde
//! (EU 868) und führt Knotenliste und Nachrichten. Die Zeit kommt von
//! aussen (Millisekunden), damit Tests sie vorgeben können.

use crate::aes;
use crate::sx1262::{self, Einstellung};
use std::collections::VecDeque;

pub const RUNDRUF: u32 = 0xFFFF_FFFF;
/// Standardschlüssel („AQ==“, PSK-Index 1).
pub const STANDARD_SCHLUESSEL: [u8; 16] = [0xd4, 0xf1, 0xbb, 0x3a, 0x20, 0x29, 0x07, 0x59, 0xf0, 0xbc, 0xff, 0xab, 0xcf, 0x4e, 0x69, 0x01];
pub const KANAL: &str = "LongFast";
pub const PORT_TEXT: u32 = 1;
pub const PORT_POSITION: u32 = 3;
pub const PORT_KNOTENINFO: u32 = 4;
pub const PORT_ROUTING: u32 = 5;
pub const PORT_TELEMETRIE: u32 = 67;
/// HardwareModel PRIVATE_HW (selbst gebaut).
pub const HW_PRIVAT: u32 = 255;
pub const MAX_HOPS: u8 = 3;
/// Längster Text (Bytes); das Paket bleibt unter 255 Bytes.
pub const MAX_TEXT: usize = 200;
/// Erlaubte Sendezeit (EU 868, 869,4–869,65 MHz): 10 % pro Stunde.
pub const SENDEZEIT_ANTEIL: f32 = 0.10;
/// Knoteninfo erneut senden (3 Stunden).
pub const KNOTENINFO_MS: u64 = 3 * 3600 * 1000;
const MAX_KNOTEN: usize = 80;
const MAX_NACHRICHTEN: usize = 100;
const GESEHEN: usize = 200;
/// Höchstens so viele Pakete warten aufs Senden (Review Z47: fremde
/// Anfragen dürfen die Liste nicht endlos füllen).
const MAX_PLAN: usize = 32;
/// Knoteninfo-Antwort an denselben Knoten höchstens so oft.
const ANTWORT_ABSTAND_MS: u64 = 5 * 60 * 1000;
/// Längen in `User` (nanopb `max_size` ohne Endnull, in Bytes).
pub const MAX_LANG: usize = 39;
pub const MAX_KURZ: usize = 4;

/// Text auf höchstens `max` Bytes kürzen (an einer Zeichengrenze).
pub fn kuerzen(s: &str, max: usize) -> String {
    let mut n = s.len().min(max);
    while !s.is_char_boundary(n) {
        n -= 1;
    }
    s[..n].to_string()
}

/// LongFast in EU 868 mit dem Waveshare Pico-LoRa-SX1262 (TCXO 1,8 V an
/// DIO3, RF-Schalter an DIO2).
pub const LONGFAST_EU868: Einstellung = Einstellung {
    frequenz_hz: 869_525_000,
    sf: 11,
    bandbreite_hz: 250_000,
    coderate: 5,
    praeambel: 16,
    sync: 0x2B,
    leistung_dbm: 22,
    tcxo_mv: 1800,
    dio2_rf_schalter: true,
};

pub fn xor_hash(b: &[u8]) -> u8 {
    b.iter().fold(0, |h, x| h ^ x)
}

pub fn kanal_hash(name: &str, schluessel: &[u8]) -> u8 {
    xor_hash(name.as_bytes()) ^ xor_hash(schluessel)
}

/// Knotennummer aus der MAC (letzte vier Bytes).
pub fn knoten_aus_mac(mac: &[u8; 6]) -> u32 {
    u32::from_be_bytes([mac[2], mac[3], mac[4], mac[5]])
}

/// Letztes Byte der Knotennummer für `relay_node` (0 → 0xFF, wie
/// `getLastByteOfNodeNum` der Firmware).
pub fn letztes_byte(n: u32) -> u8 {
    if n & 0xFF != 0 { n as u8 } else { 0xFF }
}

pub fn knoten_id(n: u32) -> String {
    format!("!{n:08x}")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kopf {
    pub an: u32,
    pub von: u32,
    pub id: u32,
    pub hop_limit: u8,
    pub want_ack: bool,
    pub via_mqtt: bool,
    pub hop_start: u8,
    pub kanal: u8,
    pub next_hop: u8,
    pub relay: u8,
}

impl Kopf {
    pub fn lesen(b: &[u8]) -> Option<Kopf> {
        if b.len() < 16 {
            return None;
        }
        let u = |i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
        let f = b[12];
        Some(Kopf {
            an: u(0),
            von: u(4),
            id: u(8),
            hop_limit: f & 0x07,
            want_ack: f & 0x08 != 0,
            via_mqtt: f & 0x10 != 0,
            hop_start: (f & 0xE0) >> 5,
            kanal: b[13],
            next_hop: b[14],
            relay: b[15],
        })
    }

    pub fn bytes(&self) -> [u8; 16] {
        let mut b = [0u8; 16];
        b[0..4].copy_from_slice(&self.an.to_le_bytes());
        b[4..8].copy_from_slice(&self.von.to_le_bytes());
        b[8..12].copy_from_slice(&self.id.to_le_bytes());
        b[12] = (self.hop_limit & 7) | u8::from(self.want_ack) << 3 | u8::from(self.via_mqtt) << 4 | (self.hop_start & 7) << 5;
        b[13] = self.kanal;
        b[14] = self.next_hop;
        b[15] = self.relay;
        b
    }
}

pub fn nonce(id: u32, von: u32) -> [u8; 16] {
    let mut n = [0u8; 16];
    n[0..8].copy_from_slice(&u64::from(id).to_le_bytes());
    n[8..12].copy_from_slice(&von.to_le_bytes());
    n
}

/// Nutzdaten ver- bzw. entschlüsseln (CTR: beides gleich).
pub fn verschluesseln(schluessel: &[u8; 16], id: u32, von: u32, daten: &mut [u8]) {
    aes::ctr(schluessel, &nonce(id, von), daten);
}

// --- Protobuf (nur was gebraucht wird) ---

fn varint(aus: &mut Vec<u8>, mut v: u64) {
    loop {
        let b = (v & 0x7F) as u8;
        v >>= 7;
        if v == 0 {
            aus.push(b);
            return;
        }
        aus.push(b | 0x80);
    }
}

fn feld_varint(aus: &mut Vec<u8>, nr: u32, v: u64) {
    varint(aus, u64::from(nr << 3));
    varint(aus, v);
}

fn feld_bytes(aus: &mut Vec<u8>, nr: u32, b: &[u8]) {
    varint(aus, u64::from(nr << 3 | 2));
    varint(aus, b.len() as u64);
    aus.extend_from_slice(b);
}

fn feld_fixed32(aus: &mut Vec<u8>, nr: u32, v: u32) {
    varint(aus, u64::from(nr << 3 | 5));
    aus.extend_from_slice(&v.to_le_bytes());
}

/// Ein gelesenes Feld.
#[derive(Debug, PartialEq)]
enum Wert<'a> {
    Zahl(u64),
    Bytes(&'a [u8]),
    Fest32(u32),
    Fest64(u64),
}

/// Felder einer Protobuf-Nachricht; None bei kaputten Daten.
fn felder(mut b: &[u8]) -> Option<Vec<(u32, Wert<'_>)>> {
    fn lies_varint(b: &mut &[u8]) -> Option<u64> {
        let mut v = 0u64;
        for i in 0..10 {
            let (&x, rest) = b.split_first()?;
            *b = rest;
            v |= u64::from(x & 0x7F) << (7 * i);
            if x & 0x80 == 0 {
                return Some(v);
            }
        }
        None
    }
    let mut v = Vec::new();
    while !b.is_empty() {
        let schluessel = lies_varint(&mut b)?;
        let nr = (schluessel >> 3) as u32;
        if nr == 0 {
            return None;
        }
        let w = match schluessel & 7 {
            0 => Wert::Zahl(lies_varint(&mut b)?),
            1 => {
                let (k, r) = b.split_at_checked(8)?;
                b = r;
                Wert::Fest64(u64::from_le_bytes(k.try_into().ok()?))
            }
            2 => {
                let n = usize::try_from(lies_varint(&mut b)?).ok()?;
                let (k, r) = b.split_at_checked(n)?;
                b = r;
                Wert::Bytes(k)
            }
            5 => {
                let (k, r) = b.split_at_checked(4)?;
                b = r;
                Wert::Fest32(u32::from_le_bytes(k.try_into().ok()?))
            }
            _ => return None,
        };
        v.push((nr, w));
    }
    Some(v)
}

/// `Data` (mesh.proto).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Data {
    pub portnum: u32,
    pub payload: Vec<u8>,
    pub want_response: bool,
    pub dest: u32,
    pub source: u32,
    pub request_id: u32,
    pub reply_id: u32,
    pub emoji: u32,
    pub bitfield: Option<u32>,
}

impl Data {
    pub fn kodieren(&self) -> Vec<u8> {
        let mut a = Vec::with_capacity(self.payload.len() + 16);
        feld_varint(&mut a, 1, u64::from(self.portnum));
        feld_bytes(&mut a, 2, &self.payload);
        if self.want_response {
            feld_varint(&mut a, 3, 1);
        }
        for (nr, v) in [(4, self.dest), (5, self.source), (6, self.request_id), (7, self.reply_id), (8, self.emoji)] {
            if v != 0 {
                feld_fixed32(&mut a, nr, v);
            }
        }
        if let Some(b) = self.bitfield {
            feld_varint(&mut a, 9, u64::from(b));
        }
        a
    }

    pub fn lesen(b: &[u8]) -> Option<Data> {
        let mut d = Data::default();
        for (nr, w) in felder(b)? {
            match (nr, w) {
                (1, Wert::Zahl(v)) => d.portnum = v as u32,
                (2, Wert::Bytes(p)) => d.payload = p.to_vec(),
                (3, Wert::Zahl(v)) => d.want_response = v != 0,
                (4, Wert::Fest32(v)) => d.dest = v,
                (5, Wert::Fest32(v)) => d.source = v,
                (6, Wert::Fest32(v)) => d.request_id = v,
                (7, Wert::Fest32(v)) => d.reply_id = v,
                (8, Wert::Fest32(v)) => d.emoji = v,
                (9, Wert::Zahl(v)) => d.bitfield = Some(v as u32),
                // falscher Typ für ein bekanntes Feld: kein Data
                (1..=9, _) => return None,
                _ => {}
            }
        }
        (d.portnum != 0).then_some(d)
    }
}

/// `User` (Knoteninfo).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Benutzer {
    pub id: String,
    pub lang: String,
    pub kurz: String,
    pub hw_model: u32,
    pub rolle: u32,
}

impl Benutzer {
    pub fn kodieren(&self) -> Vec<u8> {
        let mut a = Vec::new();
        feld_bytes(&mut a, 1, self.id.as_bytes());
        feld_bytes(&mut a, 2, self.lang.as_bytes());
        feld_bytes(&mut a, 3, self.kurz.as_bytes());
        if self.hw_model != 0 {
            feld_varint(&mut a, 5, u64::from(self.hw_model));
        }
        if self.rolle != 0 {
            feld_varint(&mut a, 7, u64::from(self.rolle));
        }
        a
    }

    pub fn lesen(b: &[u8]) -> Option<Benutzer> {
        let mut u = Benutzer::default();
        let s = |p: &[u8]| String::from_utf8_lossy(p).into_owned();
        for (nr, w) in felder(b)? {
            match (nr, w) {
                (1, Wert::Bytes(p)) => u.id = s(p),
                (2, Wert::Bytes(p)) => u.lang = s(p),
                (3, Wert::Bytes(p)) => u.kurz = s(p),
                (5, Wert::Zahl(v)) => u.hw_model = v as u32,
                (7, Wert::Zahl(v)) => u.rolle = v as u32,
                _ => {}
            }
        }
        Some(u)
    }
}

/// Breite und Länge (Grad) aus `Position` (latitude_i/longitude_i · 1e-7).
pub fn position_lesen(b: &[u8]) -> Option<(f64, f64)> {
    let (mut lat, mut lon) = (None, None);
    for (nr, w) in felder(b)? {
        match (nr, w) {
            (1, Wert::Fest32(v)) => lat = Some(f64::from(v as i32) * 1e-7),
            (2, Wert::Fest32(v)) => lon = Some(f64::from(v as i32) * 1e-7),
            _ => {}
        }
    }
    Some((lat?, lon?))
}

/// Ganzes Funkpaket bauen: Kopf + verschlüsselte Data.
pub fn paket_bauen(schluessel: &[u8; 16], kopf: &Kopf, data: &Data) -> Vec<u8> {
    let mut nutz = data.kodieren();
    verschluesseln(schluessel, kopf.id, kopf.von, &mut nutz);
    let mut p = kopf.bytes().to_vec();
    p.extend_from_slice(&nutz);
    p
}

/// Funkpaket lesen. Data nur, wenn Kanal-Hash passt und die entschlüsselte
/// Protobuf gültig ist.
pub fn paket_lesen(schluessel: &[u8; 16], hash: u8, p: &[u8]) -> Option<(Kopf, Option<Data>)> {
    let kopf = Kopf::lesen(p)?;
    if kopf.kanal != hash {
        return Some((kopf, None));
    }
    let mut nutz = p[16..].to_vec();
    verschluesseln(schluessel, kopf.id, kopf.von, &mut nutz);
    Some((kopf, Data::lesen(&nutz)))
}

// --- Zeitplanung (RadioInterface der Meshtastic-Firmware) ---

/// Zeitschlitz: 2,5 Symbole + 0,2 ms + 0,4 ms + 7 ms.
pub fn schlitz_ms(e: &Einstellung) -> u32 {
    (sx1262::symbol_us(e) * 5 / 2 + 7_600) / 1000
}

/// Wartefenster nach SNR: −20 dB → 3, +10 dB → 8 (schlechter Empfang =
/// weit weg = kürzer warten, damit entfernte Knoten zuerst weiterleiten).
pub fn fenster(snr: f32) -> u32 {
    let s = snr.clamp(-20.0, 10.0);
    (3.0 + (s + 20.0) * 5.0 / 30.0) as u32
}

/// Wartezeit vor dem Weiterleiten (Rolle CLIENT).
pub fn wartezeit_weiterleiten(e: &Einstellung, snr: f32, zufall: u32) -> u32 {
    let s = schlitz_ms(e);
    2 * 8 * s + (zufall % (1 << fenster(snr))) * s
}

/// Wartezeit vor eigenen Paketen (kleines Fenster).
pub fn wartezeit_eigen(e: &Einstellung, zufall: u32) -> u32 {
    (zufall % (1 << 3)) * schlitz_ms(e)
}

// --- Knoten ---

#[derive(Clone, Debug, PartialEq)]
pub struct Knoten {
    pub nummer: u32,
    pub lang: String,
    pub kurz: String,
    pub zuletzt_ms: u64,
    pub snr: f32,
    pub rssi: i16,
    /// Sprünge bis hierher (hop_start − hop_limit), None = unbekannt.
    pub hops: Option<u8>,
    pub position: Option<(f64, f64)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Nachricht {
    pub von: u32,
    pub id: u32,
    pub text: String,
    /// Unix-Sekunden (0 = Uhr nicht gestellt).
    pub zeit: i64,
    pub eigene: bool,
    /// Direkt an uns (nicht an alle).
    pub direkt: bool,
    /// Eigene Nachricht: ein anderer Knoten hat sie weitergeleitet.
    pub weitergeleitet: bool,
}

#[derive(Clone, Debug)]
struct Geplant {
    um_ms: u64,
    von: u32,
    id: u32,
    daten: Vec<u8>,
    weiterleitung: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Zaehler {
    pub empfangen: u32,
    /// Anderer Kanal oder nicht lesbar (z. B. Direktnachrichten mit
    /// öffentlichem Schlüssel).
    pub fremd: u32,
    pub doppelt: u32,
    pub weitergeleitet: u32,
    /// Weiterleiten abgebrochen (ein anderer war schneller).
    pub verzichtet: u32,
    pub gesendet: u32,
    /// Wegen der Sendezeitgrenze zurückgehalten.
    pub gebremst: u32,
}

/// Was nach einem Empfang anzuzeigen ist.
#[derive(Debug, PartialEq)]
pub enum Neu {
    Nichts,
    Nachricht,
    Knoten,
    /// Eine eigene Nachricht wurde von einem anderen Knoten weitergeleitet.
    Weitergeleitet,
}

pub struct Mesh {
    pub ich: u32,
    pub lang: String,
    pub kurz: String,
    pub e: Einstellung,
    schluessel: [u8; 16],
    hash: u8,
    gesehen: VecDeque<(u32, u32)>,
    pub knoten: Vec<Knoten>,
    pub nachrichten: Vec<Nachricht>,
    plan: Vec<Geplant>,
    /// (Ende in ms, Sendezeit in µs) der letzten Stunde.
    sendungen: VecDeque<(u64, u32)>,
    zufall: u32,
    naechste_id: u32,
    pub zaehler: Zaehler,
    knoteninfo_ms: Option<u64>,
    /// (Knoten, Zeit) der letzten Knoteninfo-Antworten.
    geantwortet: VecDeque<(u32, u64)>,
}

impl Mesh {
    pub fn neu(ich: u32, lang: &str, kurz: &str, zufall: u32) -> Mesh {
        let mut m = Mesh {
            ich,
            lang: kuerzen(lang, MAX_LANG),
            kurz: kuerzen(kurz, MAX_KURZ),
            e: LONGFAST_EU868,
            schluessel: STANDARD_SCHLUESSEL,
            hash: kanal_hash(KANAL, &STANDARD_SCHLUESSEL),
            gesehen: VecDeque::new(),
            knoten: Vec::new(),
            nachrichten: Vec::new(),
            plan: Vec::new(),
            sendungen: VecDeque::new(),
            zufall: zufall | 1,
            naechste_id: 0,
            zaehler: Zaehler::default(),
            knoteninfo_ms: None,
            geantwortet: VecDeque::new(),
        };
        m.naechste_id = m.zufall();
        m
    }

    fn zufall(&mut self) -> u32 {
        // xorshift32
        let mut x = self.zufall;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.zufall = x;
        x
    }

    fn neue_id(&mut self) -> u32 {
        self.naechste_id = self.naechste_id.wrapping_add(1);
        if self.naechste_id == 0 {
            self.naechste_id = 1;
        }
        self.naechste_id
    }

    fn merken(&mut self, von: u32, id: u32) -> bool {
        if self.gesehen.contains(&(von, id)) {
            return false;
        }
        if self.gesehen.len() >= GESEHEN {
            self.gesehen.pop_front();
        }
        self.gesehen.push_back((von, id));
        true
    }

    fn kopf(&mut self, an: u32) -> Kopf {
        Kopf {
            an,
            von: self.ich,
            id: self.neue_id(),
            hop_limit: MAX_HOPS,
            want_ack: false,
            via_mqtt: false,
            hop_start: MAX_HOPS,
            kanal: self.hash,
            next_hop: 0,
            relay: letztes_byte(self.ich),
        }
    }

    fn eigenes(&mut self, jetzt_ms: u64, kopf: Kopf, data: &Data) {
        let p = paket_bauen(&self.schluessel, &kopf, data);
        self.merken(kopf.von, kopf.id);
        let z = self.zufall();
        let warten = wartezeit_eigen(&self.e, z);
        self.planen(Geplant { um_ms: jetzt_ms + u64::from(warten), von: kopf.von, id: kopf.id, daten: p, weiterleitung: false });
    }

    /// In die Sendeliste; ist sie voll, fällt die älteste Weiterleitung weg,
    /// sonst das älteste eigene Paket (eine neue Weiterleitung verfällt).
    fn planen(&mut self, g: Geplant) {
        if self.plan.len() >= MAX_PLAN {
            if let Some(i) = self.plan.iter().position(|g| g.weiterleitung) {
                self.plan.remove(i);
            } else if g.weiterleitung {
                return;
            } else {
                self.plan.remove(0);
            }
            self.zaehler.gebremst += 1;
        }
        self.plan.push(g);
    }

    /// Anteil der Sendezeit an der letzten Stunde (0 … 1).
    pub fn sendezeit(&self, jetzt_ms: u64) -> f32 {
        let ab = jetzt_ms.saturating_sub(3_600_000);
        let us: u64 = self.sendungen.iter().filter(|(t, _)| *t > ab).map(|&(_, us)| u64::from(us)).sum();
        us as f32 / 3.6e9
    }

    fn darf_senden(&self, jetzt_ms: u64, laenge: usize) -> bool {
        let dazu = sx1262::sendezeit_us(&self.e, laenge) as f32 / 3.6e9;
        self.sendezeit(jetzt_ms) + dazu <= SENDEZEIT_ANTEIL
    }

    /// Text an alle senden (öffentlicher Kanal).
    pub fn text_senden(&mut self, jetzt_ms: u64, unix: i64, text: &str) -> Result<(), &'static str> {
        let text = text.trim();
        if text.is_empty() {
            return Err("leer");
        }
        if text.len() > MAX_TEXT {
            return Err("zu lang");
        }
        if !self.darf_senden(jetzt_ms, 16 + text.len() + 8) {
            self.zaehler.gebremst += 1;
            return Err("Sendezeit");
        }
        let kopf = self.kopf(RUNDRUF);
        let data = Data { portnum: PORT_TEXT, payload: text.as_bytes().to_vec(), ..Default::default() };
        self.eigenes(jetzt_ms, kopf, &data);
        self.nachricht(Nachricht { von: self.ich, id: kopf.id, text: text.into(), zeit: unix, eigene: true, direkt: false, weitergeleitet: false });
        Ok(())
    }

    fn benutzer(&self) -> Benutzer {
        Benutzer { id: knoten_id(self.ich), lang: kuerzen(&self.lang, MAX_LANG), kurz: kuerzen(&self.kurz, MAX_KURZ), hw_model: HW_PRIVAT, rolle: 0 }
    }

    /// Eigene Knoteninfo senden (an alle oder als Antwort an einen).
    pub fn knoteninfo_senden(&mut self, jetzt_ms: u64, an: u32, antwort_auf: u32) {
        let kopf = self.kopf(an);
        let data = Data { portnum: PORT_KNOTENINFO, payload: self.benutzer().kodieren(), request_id: antwort_auf, ..Default::default() };
        self.eigenes(jetzt_ms, kopf, &data);
        if an == RUNDRUF {
            self.knoteninfo_ms = Some(jetzt_ms);
        }
    }

    /// Darf `an` jetzt eine Antwort bekommen? (merkt sich die Antwort)
    fn antworten_erlaubt(&mut self, jetzt_ms: u64, an: u32) -> bool {
        self.geantwortet.retain(|&(_, t)| t + ANTWORT_ABSTAND_MS > jetzt_ms);
        if self.geantwortet.iter().any(|&(k, _)| k == an) || !self.darf_senden(jetzt_ms, 80) {
            return false;
        }
        if self.geantwortet.len() >= MAX_PLAN {
            self.geantwortet.pop_front();
        }
        self.geantwortet.push_back((an, jetzt_ms));
        true
    }

    /// Routing-ACK (`Routing.error_reason = NONE`, `request_id` = Paket-ID)
    /// wie `RoutingModule::sendAckNak` der Firmware.
    fn ack_senden(&mut self, jetzt_ms: u64, empfangen: &Kopf) {
        if !self.darf_senden(jetzt_ms, 16 + 8) {
            self.zaehler.gebremst += 1;
            return;
        }
        let kopf = self.kopf(empfangen.von);
        // Feld 3 (error_reason), Varint 0: im oneof auch als 0 kodiert
        let data = Data { portnum: PORT_ROUTING, payload: vec![0x18, 0x00], request_id: empfangen.id, ..Default::default() };
        self.eigenes(jetzt_ms, kopf, &data);
    }

    fn nachricht(&mut self, n: Nachricht) {
        if self.nachrichten.len() >= MAX_NACHRICHTEN {
            self.nachrichten.remove(0);
        }
        self.nachrichten.push(n);
    }

    fn knoten_mut(&mut self, nummer: u32, jetzt_ms: u64) -> &mut Knoten {
        let i = match self.knoten.iter().position(|k| k.nummer == nummer) {
            Some(i) => i,
            None => {
                if self.knoten.len() >= MAX_KNOTEN {
                    // am längsten nicht gehört: weg
                    if let Some(alt) = (0..self.knoten.len()).min_by_key(|&i| self.knoten[i].zuletzt_ms) {
                        self.knoten.remove(alt);
                    }
                }
                let kurz = format!("{:04x}", nummer & 0xFFFF);
                self.knoten.push(Knoten {
                    nummer,
                    lang: format!("Meshtastic {kurz}"),
                    kurz,
                    zuletzt_ms: jetzt_ms,
                    snr: 0.0,
                    rssi: 0,
                    hops: None,
                    position: None,
                });
                self.knoten.len() - 1
            }
        };
        &mut self.knoten[i]
    }

    /// Ein Funkpaket ist angekommen.
    pub fn empfangen(&mut self, jetzt_ms: u64, unix: i64, p: &[u8], rssi: i16, snr: f32) -> Neu {
        let Some(kopf) = Kopf::lesen(p) else {
            self.zaehler.fremd += 1;
            return Neu::Nichts;
        };
        self.zaehler.empfangen += 1;
        // Absender 0 gibt es nicht (die Firmware verwirft solche Pakete)
        if kopf.von == 0 {
            self.zaehler.fremd += 1;
            return Neu::Nichts;
        }
        if !self.merken(kopf.von, kopf.id) {
            self.zaehler.doppelt += 1;
            // eigenes Paket von einem anderen weitergeleitet: angekommen
            let mut bestaetigt = false;
            if kopf.von == self.ich {
                if let Some(n) = self.nachrichten.iter_mut().find(|n| n.eigene && n.id == kopf.id && !n.weitergeleitet) {
                    n.weitergeleitet = true;
                    bestaetigt = true;
                }
            }
            // ein anderer hat schon weitergeleitet: selbst verzichten
            let vorher = self.plan.len();
            self.plan.retain(|g| !(g.weiterleitung && g.von == kopf.von && g.id == kopf.id));
            if self.plan.len() < vorher {
                self.zaehler.verzichtet += 1;
            }
            return if bestaetigt { Neu::Weitergeleitet } else { Neu::Nichts };
        }
        if kopf.von == self.ich {
            return Neu::Nichts;
        }
        // weiterleiten (alles, was nicht an uns geht, auch fremde Kanäle);
        // ist ein anderer als nächster Sprung gewählt, leitet nur der weiter
        // (NextHopRouter ab 2.6), beim Weitergeben ohne Vorgabe
        let next_hop_frei = kopf.next_hop == 0 || kopf.next_hop == letztes_byte(self.ich);
        if kopf.an != self.ich && kopf.hop_limit > 0 && next_hop_frei {
            let mut neu = kopf;
            neu.hop_limit -= 1;
            neu.relay = letztes_byte(self.ich);
            neu.next_hop = 0;
            let mut d = neu.bytes().to_vec();
            d.extend_from_slice(&p[16..]);
            let z = self.zufall();
            let warten = wartezeit_weiterleiten(&self.e, snr, z);
            self.planen(Geplant { um_ms: jetzt_ms + u64::from(warten), von: kopf.von, id: kopf.id, daten: d, weiterleitung: true });
        }
        let data = match paket_lesen(&self.schluessel, self.hash, p) {
            Some((_, Some(d))) => d,
            _ => {
                self.zaehler.fremd += 1;
                return Neu::Nichts;
            }
        };
        let hops = (kopf.hop_start >= kopf.hop_limit && kopf.hop_start > 0).then(|| kopf.hop_start - kopf.hop_limit);
        let k = self.knoten_mut(kopf.von, jetzt_ms);
        k.zuletzt_ms = jetzt_ms;
        k.snr = snr;
        k.rssi = rssi;
        if hops.is_some() {
            k.hops = hops;
        }
        let an_uns = kopf.an == self.ich;
        if kopf.an != RUNDRUF && !an_uns {
            return Neu::Knoten;
        }
        // direkt an uns mit Bitte um Bestätigung: Routing-ACK (sonst sendet
        // der Absender nochmals und meldet „nicht zugestellt“)
        if an_uns && kopf.want_ack && data.portnum != PORT_ROUTING {
            self.ack_senden(jetzt_ms, &kopf);
        }
        match data.portnum {
            PORT_TEXT => {
                let text = String::from_utf8_lossy(&data.payload).into_owned();
                self.nachricht(Nachricht { von: kopf.von, id: kopf.id, text, zeit: unix, eigene: false, direkt: an_uns, weitergeleitet: false });
                Neu::Nachricht
            }
            PORT_KNOTENINFO => {
                if let Some(u) = Benutzer::lesen(&data.payload) {
                    let k = self.knoten_mut(kopf.von, jetzt_ms);
                    if !u.lang.trim().is_empty() {
                        k.lang = u.lang;
                    }
                    if !u.kurz.trim().is_empty() {
                        k.kurz = u.kurz;
                    }
                }
                // jemand fragt uns direkt nach unserer Knoteninfo: je Knoten
                // höchstens alle 5 Minuten und nur mit freier Sendezeit
                if an_uns && data.want_response && self.antworten_erlaubt(jetzt_ms, kopf.von) {
                    self.knoteninfo_senden(jetzt_ms, kopf.von, kopf.id);
                }
                Neu::Knoten
            }
            PORT_POSITION => {
                if let Some(pos) = position_lesen(&data.payload) {
                    self.knoten_mut(kopf.von, jetzt_ms).position = Some(pos);
                }
                Neu::Knoten
            }
            _ => Neu::Knoten,
        }
    }

    /// Nächstes fälliges Paket zum Senden (nicht, wenn der Kanal belegt
    /// ist); danach [`Self::gesendet`] aufrufen.
    pub fn faellig(&mut self, jetzt_ms: u64, belegt: bool) -> Option<Vec<u8>> {
        // Knoteninfo beim Start und alle 3 Stunden
        if self.knoteninfo_ms.is_none_or(|t| jetzt_ms >= t + KNOTENINFO_MS) {
            self.knoteninfo_senden(jetzt_ms, RUNDRUF, 0);
        }
        if belegt {
            return None;
        }
        let i = (0..self.plan.len()).filter(|&i| self.plan[i].um_ms <= jetzt_ms).min_by_key(|&i| self.plan[i].um_ms)?;
        let laenge = self.plan[i].daten.len();
        if !self.darf_senden(jetzt_ms, laenge) {
            // Weiterleitungen verfallen, eigene warten
            if self.plan[i].weiterleitung {
                self.plan.remove(i);
            } else {
                self.plan[i].um_ms = jetzt_ms + 60_000;
            }
            self.zaehler.gebremst += 1;
            return None;
        }
        let g = self.plan.remove(i);
        if g.weiterleitung {
            self.zaehler.weitergeleitet += 1;
        } else {
            self.zaehler.gesendet += 1;
        }
        Some(g.daten)
    }

    /// Ein Paket der Länge `laenge` wurde gesendet (Sendezeit buchen).
    pub fn gesendet(&mut self, jetzt_ms: u64, laenge: usize) {
        while self.sendungen.front().is_some_and(|(t, _)| *t + 3_600_000 < jetzt_ms) {
            self.sendungen.pop_front();
        }
        self.sendungen.push_back((jetzt_ms, sx1262::sendezeit_us(&self.e, laenge)));
    }

    /// Wartende Pakete (eigene, Weiterleitungen).
    pub fn wartend(&self) -> usize {
        self.plan.len()
    }

    pub fn name_von(&self, nummer: u32) -> String {
        if nummer == self.ich {
            return self.kurz.clone();
        }
        self.knoten.iter().find(|k| k.nummer == nummer).map_or_else(|| knoten_id(nummer), |k| k.kurz.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kanal_und_kopf() {
        assert_eq!(kanal_hash(KANAL, &STANDARD_SCHLUESSEL), 0x08);
        assert_eq!(knoten_aus_mac(&[0x30, 0xED, 0xA0, 0x12, 0x34, 0x56]), 0xA012_3456);
        assert_eq!(knoten_id(0xA012_3456), "!a0123456");
        let k = Kopf { an: RUNDRUF, von: 0x1122_3344, id: 0xAABB_CCDD, hop_limit: 3, want_ack: true, via_mqtt: false, hop_start: 3, kanal: 8, next_hop: 0, relay: 0x44 };
        let b = k.bytes();
        assert_eq!(b, [0xFF, 0xFF, 0xFF, 0xFF, 0x44, 0x33, 0x22, 0x11, 0xDD, 0xCC, 0xBB, 0xAA, 0x6B, 0x08, 0x00, 0x44]);
        assert_eq!(Kopf::lesen(&b), Some(k));
        assert_eq!(nonce(0xAABB_CCDD, 0x1122_3344), [0xDD, 0xCC, 0xBB, 0xAA, 0, 0, 0, 0, 0x44, 0x33, 0x22, 0x11, 0, 0, 0, 0]);
    }

    #[test]
    fn protobuf() {
        let d = Data { portnum: 1, payload: b"Hi".to_vec(), ..Default::default() };
        assert_eq!(d.kodieren(), [0x08, 0x01, 0x12, 0x02, b'H', b'i']);
        assert_eq!(Data::lesen(&d.kodieren()), Some(d));
        let d = Data { portnum: 4, payload: vec![1; 3], want_response: true, request_id: 0x0102_0304, bitfield: Some(1), ..Default::default() };
        assert_eq!(Data::lesen(&d.kodieren()), Some(d));
        // unbekannte Felder überspringen, Unsinn ablehnen
        assert_eq!(Data::lesen(&[0x08, 0x01, 0x12, 0x00, 0x50, 0x07]).map(|d| d.portnum), Some(1));
        assert_eq!(Data::lesen(&[0x08, 0x01, 0x12, 0x05, 0x41]), None);
        assert_eq!(Data::lesen(&[0xFF; 7]), None);
        assert_eq!(Data::lesen(&[]), None);
        let u = Benutzer { id: "!a0123456".into(), lang: "ESP32-OS Zürich".into(), kurz: "E32".into(), hw_model: HW_PRIVAT, rolle: 0 };
        assert_eq!(Benutzer::lesen(&u.kodieren()), Some(u));
        // Position: 47,3769 N, 8,5417 O
        let mut p = Vec::new();
        feld_fixed32(&mut p, 1, 473_769_000);
        feld_fixed32(&mut p, 2, 85_417_000);
        feld_varint(&mut p, 3, 408);
        let (la, lo) = position_lesen(&p).unwrap();
        assert!((la - 47.3769).abs() < 1e-6 && (lo - 8.5417).abs() < 1e-6);
    }

    #[test]
    fn verschluesseln_hin_und_zurueck() {
        let kopf = Kopf { an: RUNDRUF, von: 0x1234_5678, id: 0x0BAD_F00D, hop_limit: 3, want_ack: false, via_mqtt: false, hop_start: 3, kanal: 8, next_hop: 0, relay: 0x78 };
        let d = Data { portnum: 1, payload: "Grüezi mitenand – über LoRa".as_bytes().to_vec(), ..Default::default() };
        let p = paket_bauen(&STANDARD_SCHLUESSEL, &kopf, &d);
        assert_ne!(&p[16..], &d.kodieren()[..], "verschlüsselt");
        assert_eq!(paket_lesen(&STANDARD_SCHLUESSEL, 8, &p), Some((kopf, Some(d))));
        // anderer Kanal: nur der Kopf
        assert_eq!(paket_lesen(&STANDARD_SCHLUESSEL, 9, &p).map(|(_, d)| d), Some(None));
    }

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }

    /// Echtes LongFast-Paket (EU 869,525 MHz, Standardschlüssel) aus
    /// github.com/uarix/meshtastic_sdr (auch in ivanik7/AirSDR als „real
    /// capture“): Text „TestingCLU1234“ von !da6354b4.
    #[test]
    fn echtes_paket() {
        let p = hex("ffffffffb45463dab971aa8c6308000078aacf76587a5a4cf4a20e2c1d0349ab3f72");
        let (k, d) = paket_lesen(&STANDARD_SCHLUESSEL, kanal_hash(KANAL, &STANDARD_SCHLUESSEL), &p).unwrap();
        assert_eq!((k.an, k.von, k.id, k.hop_limit, k.hop_start, k.kanal), (RUNDRUF, 0xda63_54b4, 0x8caa_71b9, 3, 3, 8));
        let d = d.expect("entschlüsselt");
        assert_eq!(d.kodieren(), hex("0801120e54657374696e67434c5531323334"));
        assert_eq!((d.portnum, d.payload.as_slice()), (PORT_TEXT, &b"TestingCLU1234"[..]));
        // und als Knoten empfangen
        let mut m = Mesh::neu(0xA012_3456, "E", "E", 1);
        assert_eq!(m.empfangen(0, 0, &p, -100, -3.0), Neu::Nachricht);
        assert_eq!(m.nachrichten[0].text, "TestingCLU1234");
        assert_eq!(m.name_von(0xda63_54b4), "54b4");
        // Absender 0: verworfen
        let mut null = p.clone();
        null[4..8].fill(0);
        assert_eq!(m.empfangen(1, 0, &null, -100, 0.0), Neu::Nichts);
    }

    /// AES-CTR mit Meshtastic-Nonce (Vektoren aus jstockdale/meshy, mit
    /// openssl nachgerechnet).
    #[test]
    fn ctr_vektoren() {
        let mut d = b"hello".to_vec();
        verschluesseln(&STANDARD_SCHLUESSEL, 0xdead_beef, 0x1234_5678, &mut d);
        assert_eq!(d, hex("c3252a3a3f"));
        let mut d: Vec<u8> = (0..=0x20).collect();
        verschluesseln(&STANDARD_SCHLUESSEL, 0xf00d_ba11, 0xcafe_babe, &mut d);
        assert_eq!(d, hex("d6dc7fbef84d72e72c6007647dab497b5f927003bcb85968f6092888d348c3cf5c"));
        assert_eq!(letztes_byte(0x1234_5600), 0xFF);
        assert_eq!(letztes_byte(0x1234_5678), 0x78);
    }

    #[test]
    fn zeiten() {
        let e = LONGFAST_EU868;
        // 2,5 · 8,192 ms + 7,6 ms
        assert_eq!(schlitz_ms(&e), 28);
        assert_eq!(fenster(-20.0), 3);
        assert_eq!(fenster(10.0), 8);
        assert_eq!(fenster(-5.0), 5);
        assert_eq!(wartezeit_weiterleiten(&e, -20.0, 0), 16 * 28);
        assert!(wartezeit_weiterleiten(&e, 10.0, 255) > wartezeit_weiterleiten(&e, -20.0, 255));
    }

    fn fremd(von: u32, id: u32, an: u32, hop_limit: u8, data: &Data) -> Vec<u8> {
        let kopf = Kopf { an, von, id, hop_limit, want_ack: false, via_mqtt: false, hop_start: 3, kanal: 8, next_hop: 0, relay: von as u8 };
        paket_bauen(&STANDARD_SCHLUESSEL, &kopf, data)
    }

    #[test]
    fn knoten_ablauf() {
        let mut m = Mesh::neu(0xA012_3456, "ESP32-OS", "E32", 7);
        // Start: Knoteninfo an alle
        let p = m.faellig(0, false).or_else(|| m.faellig(1000, false)).expect("Knoteninfo");
        m.gesendet(1000, p.len());
        let (k, d) = paket_lesen(&STANDARD_SCHLUESSEL, 8, &p).unwrap();
        assert_eq!((k.an, k.von, k.hop_limit, k.hop_start), (RUNDRUF, 0xA012_3456, 3, 3));
        let d = d.unwrap();
        assert_eq!(d.portnum, PORT_KNOTENINFO);
        assert_eq!(Benutzer::lesen(&d.payload).unwrap().lang, "ESP32-OS");

        // Text von einem anderen Knoten: anzeigen und weiterleiten
        let text = Data { portnum: PORT_TEXT, payload: b"Hallo Mesh".to_vec(), ..Default::default() };
        let p = fremd(0x0000_BEEF, 77, RUNDRUF, 3, &text);
        assert_eq!(m.empfangen(2000, 1_800_000_000, &p, -90, 5.0), Neu::Nachricht);
        assert_eq!(m.nachrichten.last().unwrap().text, "Hallo Mesh");
        assert_eq!(m.knoten[0].hops, Some(0));
        // noch nicht fällig (Wartezeit), dann weitergeleitet mit hop_limit 2
        assert!(m.faellig(2001, false).is_none());
        let w = m.faellig(2000 + 5000, false).expect("Weiterleitung");
        let k = Kopf::lesen(&w).unwrap();
        assert_eq!((k.von, k.id, k.hop_limit, k.hop_start, k.relay), (0xBEEF, 77, 2, 3, 0x56));
        assert_eq!(&w[16..], &p[16..], "Nutzdaten unverändert");
        // dasselbe noch einmal: doppelt, nicht wieder anzeigen
        assert_eq!(m.empfangen(8000, 0, &p, -90, 5.0), Neu::Nichts);
        assert_eq!(m.nachrichten.len(), 1);

        // ein anderer leitet zuerst weiter: verzichten
        let p2 = fremd(0x0000_CAFE, 5, RUNDRUF, 3, &text);
        m.empfangen(9000, 0, &p2, -80, 9.0);
        let mut weiter = p2.clone();
        weiter[12] = (weiter[12] & !7) | 2;
        m.empfangen(9100, 0, &weiter, -70, 9.0);
        assert!(m.faellig(20_000, false).is_none());
        assert_eq!(m.zaehler.verzichtet, 1);

        // hop_limit 0: nicht weiterleiten
        let p3 = fremd(0x0000_D00D, 9, RUNDRUF, 0, &text);
        m.empfangen(30_000, 0, &p3, -80, 0.0);
        assert!(m.faellig(40_000, false).is_none());

        // eigene Nachricht, von einem anderen weitergeleitet: angekommen
        m.text_senden(50_000, 0, "Test 1").unwrap();
        let eigen = m.faellig(50_000 + 1000, false).expect("eigene");
        m.gesendet(51_000, eigen.len());
        assert!(!m.nachrichten.last().unwrap().weitergeleitet);
        let mut echo = eigen.clone();
        echo[12] = (echo[12] & !7) | 2;
        echo[15] = 0xEF;
        assert_eq!(m.empfangen(52_000, 0, &echo, -80, 3.0), Neu::Weitergeleitet);
        assert!(m.nachrichten.last().unwrap().weitergeleitet);
        assert_eq!(m.empfangen(52_100, 0, &echo, -80, 3.0), Neu::Nichts);
        assert!(m.faellig(60_000, false).is_none(), "eigenes Echo nicht weiterleiten");

        // Kanal belegt: warten
        m.text_senden(61_000, 0, "Test 2").unwrap();
        assert!(m.faellig(70_000, true).is_none());
        assert!(m.faellig(70_000, false).is_some());

        // Knoteninfo-Anfrage direkt an uns: Antwort an den Fragenden
        let frage = Data { portnum: PORT_KNOTENINFO, payload: Benutzer { id: "!0000beef".into(), lang: "Basis".into(), kurz: "BS".into(), ..Default::default() }.kodieren(), want_response: true, ..Default::default() };
        m.empfangen(80_000, 0, &fremd(0xBEEF, 100, 0xA012_3456, 3, &frage), -60, 6.0);
        assert_eq!(m.knoten.iter().find(|k| k.nummer == 0xBEEF).unwrap().lang, "Basis");
        let antwort = m.faellig(81_000, false).expect("Antwort");
        let (k, d) = paket_lesen(&STANDARD_SCHLUESSEL, 8, &antwort).unwrap();
        let d = d.unwrap();
        assert_eq!((k.an, d.portnum, d.request_id), (0xBEEF, PORT_KNOTENINFO, 100));
        // nicht weitergeleitet (war an uns)
        assert!(m.faellig(90_000, false).is_none());

        // fremder Kanal: nicht lesbar, aber weitergeleitet
        let mut anders = fremd(0x0000_F00D, 3, RUNDRUF, 3, &text);
        anders[13] = 0x1F;
        assert_eq!(m.empfangen(100_000, 0, &anders, -80, 0.0), Neu::Nichts);
        assert!(m.faellig(110_000, false).is_some());
    }

    /// Review Z47: ACK, nächster Sprung, Antwortbremse, Listengrenze, Namen.
    #[test]
    fn regeln_aus_dem_review() {
        let ich = 0xA012_3456;
        let mut m = Mesh::neu(ich, "ESP32-OS", "E32", 9);
        m.knoteninfo_ms = Some(0);
        let text = Data { portnum: PORT_TEXT, payload: b"DM".to_vec(), ..Default::default() };

        // Direktnachricht mit want_ack: Routing-ACK mit request_id zurück
        let kopf = Kopf { an: ich, von: 0xBEEF, id: 500, hop_limit: 2, want_ack: true, via_mqtt: false, hop_start: 3, kanal: 8, next_hop: 0, relay: 0xEF };
        assert_eq!(m.empfangen(1000, 0, &paket_bauen(&STANDARD_SCHLUESSEL, &kopf, &text), -70, 5.0), Neu::Nachricht);
        let ack = m.faellig(5000, false).expect("ACK");
        let (k, d) = paket_lesen(&STANDARD_SCHLUESSEL, 8, &ack).unwrap();
        let d = d.unwrap();
        assert_eq!((k.an, k.want_ack, d.portnum, d.request_id, d.payload.as_slice()), (0xBEEF, false, PORT_ROUTING, 500, &[0x18u8, 0x00][..]));
        // ohne want_ack: keine Bestätigung
        let ohne = Kopf { id: 501, want_ack: false, ..kopf };
        m.empfangen(6000, 0, &paket_bauen(&STANDARD_SCHLUESSEL, &ohne, &text), -70, 5.0);
        assert!(m.faellig(10_000, false).is_none());

        // nächster Sprung ist ein anderer Knoten: nicht weiterleiten
        let fremd_hop = Kopf { an: 0xCAFE, von: 0xBEEF, id: 600, want_ack: false, next_hop: 0x11, ..kopf };
        m.empfangen(11_000, 0, &paket_bauen(&STANDARD_SCHLUESSEL, &fremd_hop, &text), -70, 5.0);
        assert!(m.faellig(20_000, false).is_none());
        // wir sind der nächste Sprung: weiterleiten, ohne Vorgabe
        let unser_hop = Kopf { id: 601, next_hop: 0x56, ..fremd_hop };
        m.empfangen(21_000, 0, &paket_bauen(&STANDARD_SCHLUESSEL, &unser_hop, &text), -70, 5.0);
        let w = Kopf::lesen(&m.faellig(30_000, false).expect("Weiterleitung")).unwrap();
        assert_eq!((w.id, w.next_hop, w.relay, w.hop_limit), (601, 0, 0x56, 1));

        // Knoteninfo-Anfragen: je Knoten höchstens alle 5 Minuten
        let frage = Data { portnum: PORT_KNOTENINFO, payload: Benutzer { id: "!0000beef".into(), lang: "B".into(), kurz: "B".into(), ..Default::default() }.kodieren(), want_response: true, ..Default::default() };
        for i in 0..20u32 {
            let k = Kopf { an: ich, von: 0xBEEF, id: 700 + i, want_ack: false, ..kopf };
            m.empfangen(40_000 + u64::from(i), 0, &paket_bauen(&STANDARD_SCHLUESSEL, &k, &frage), -70, 5.0);
        }
        assert_eq!(m.wartend(), 1, "nur eine Antwort");
        let k = Kopf { an: ich, von: 0xBEEF, id: 800, want_ack: false, ..kopf };
        m.empfangen(40_000 + ANTWORT_ABSTAND_MS + 1, 0, &paket_bauen(&STANDARD_SCHLUESSEL, &k, &frage), -70, 5.0);
        assert_eq!(m.wartend(), 2, "nach 5 Minuten wieder");

        // Flut von Paketen zum Weiterleiten: Liste bleibt begrenzt
        for i in 0..200u32 {
            let k = Kopf { an: RUNDRUF, von: 0x1000 + i, id: i + 1, want_ack: false, ..kopf };
            m.empfangen(400_000, 0, &paket_bauen(&STANDARD_SCHLUESSEL, &k, &text), -70, 5.0);
        }
        assert_eq!(m.wartend(), MAX_PLAN);

        // Namen: Grenzen in Bytes, an Zeichengrenzen gekürzt
        assert_eq!(kuerzen("Zürich", 2), "Z");
        assert_eq!(kuerzen("Zürich", 3), "Zü");
        assert_eq!(kuerzen("äöüß", MAX_KURZ), "äö");
        let m = Mesh::neu(1, &"ä".repeat(30), "🙂x", 1);
        assert_eq!((m.lang.len(), m.kurz.as_str()), (38, "🙂"));
    }

    #[test]
    fn sendezeit_grenze() {
        let mut m = Mesh::neu(1, "A", "A", 3);
        m.knoteninfo_ms = Some(0);
        // 200-Byte-Texte: je etwa 1,9 s Sendezeit, 10 % = 360 s pro Stunde
        let text = "x".repeat(MAX_TEXT);
        let mut n = 0;
        for i in 0..400u64 {
            let t = i * 1000;
            if m.text_senden(t, 0, &text).is_err() {
                break;
            }
            let p = m.faellig(t + 500, false).expect("fällig");
            m.gesendet(t + 500, p.len());
            n += 1;
        }
        assert!(m.sendezeit(400_000) <= SENDEZEIT_ANTEIL + 1e-6);
        // 221 Bytes ≈ 1,91 s → 360 s / 1,91 s ≈ 188
        assert!((180..=195).contains(&n), "{n} Texte bis zur Grenze");
        assert_eq!(m.text_senden(400_000, 0, &text), Err("Sendezeit"));
        // eine Stunde später wieder frei
        assert!(m.text_senden(400_000 + 3_600_000, 0, &text).is_ok());
        assert_eq!(m.text_senden(0, 0, &"y".repeat(MAX_TEXT + 1)), Err("zu lang"));
    }
}
