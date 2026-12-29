//! Z72: Internetradio – MP3- und AAC-Sender (Icecast/Shoutcast) über HTTP, Titel aus
//! dem Strom (ICY-Metadaten), Ausgabe über [`kern::ton`] wie der
//! Musikplayer.
//!
//! Links die Sender (Schlüssel `radio` der Konfiguration, `Name=URL;…`;
//! ohne Eintrag vier Vorgaben), rechts Sender, Titel, Zustand, Tasten und
//! Lautstärke im selben Aufbau wie der Musikplayer ([`crate::musik`]).
//! Das Programm läuft minimiert und bei dunklem Bildschirm weiter.
//!
//! Ablauf: verbinden (Umleitungen und .m3u/.pls-Listen werden verfolgt) →
//! Kopf lesen → etwa 2 s puffern → spielen. Reisst die Verbindung ab, spielt
//! der Puffer aus, danach wird neu verbunden (höchstens [`MAX_VERSUCHE`]
//! Mal nacheinander; ohne WLAN wartet das Radio, bis es wieder da ist).
//!
//! `https://` geht zuerst verschlüsselt; klappt das nicht (kein Speicher,
//! ungültiges Zertifikat), unverschlüsselt.
//!
//! Grenzen: MP3 und AAC (HE-AAC ohne die hohen Töne aus SBR, [`crate::aac`]),
//! kein Ogg; HLS (`.m3u8`) über [`crate::hls`]. Solange ein Dialog offen ist (Sender hinzufügen, entfernen),
//! füllt niemand den Ring – der Ton setzt nach 0,7 s aus und läuft danach
//! weiter. Ein Verbindungsaufbau blockiert höchstens 10 s je Adresse, so
//! lange wirkt „Stopp“ verzögert.

use crate::aac::{self, Dekoder};
use crate::hls::Hls;
use crate::musik::{self, FH, FW, FX, FY, RW, RX, STREIFEN, Wandler, ZEILE_H};
use crate::ui::{self, Art, Bildlauf, Lage, Schrift, Zeichen};
use core::sync::atomic::Ordering::Relaxed;
use kern::abruf::Nebenher;
use kern::netz;
use kern::sprache::t;
use kern::sys;
use std::net::SocketAddrV4;

/// Senderliste, darunter „+ Sender“ und der Papierkorb.
const LISTE: Lage = (8, 4, 224, 189);
fn liste() -> Lage {
    musik::oben_buendig((LISTE.0, LISTE.1, LISTE.2, LISTE.3 + musik::mehr()))
}
/// Knöpfe unter der Liste: hinzufügen, entfernen.
fn knoepfe() -> [Lage; 2] {
    let y = 201 + musik::mehr();
    [(8, y, 172, 44), (188, y, 44, 44)]
}

pub const K_VORIGER: u32 = 2;
pub const K_SPIELEN: u32 = 3;
pub const K_NAECHSTER: u32 = 4;
pub const K_NEU: u32 = 7;
pub const K_ENTFERNEN: u32 = 8;
/// Sender (+ Nummer in der Liste)
pub const K_SENDER: u32 = 100;

pub const MAX_SENDER: usize = 12;

/// Vorgaben ohne gespeicherte Sender (alle MP3 128 kbit/s über HTTP).
pub const VORGABEN: [(&str, &str); 4] = [
    ("SRF 3", "http://stream.srg-ssr.ch/srgssr/srf3/mp3/128"),
    ("Radio Swiss Pop", "http://stream.srg-ssr.ch/srgssr/rsp/mp3/128"),
    ("Deutschlandfunk", "http://st01.sslstream.dlf.de/dlf/01/128/mp3/stream.mp3"),
    ("Radio Paradise", "http://stream.radioparadise.com/mp3-128"),
];

/// Höchstens so viele Bytes Ton im Voraus (128 kbit/s: 12 s).
const PUFFER_MAX: usize = 192 * 1024;
/// So viel braucht der Decoder, um Frames sicher zu erkennen (nanomp3).
const DECODER_MIN: usize = 16 * 1024;
/// Im Gleichlauf genügen zwei ganze Frames (je höchstens 1441 Byte).
const GLEICHLAUF_MIN: usize = 4 * 1024;
/// So viele Bytes ohne einen einzigen Frame: weder MP3 noch AAC (z. B. MP2,
/// das auch als `audio/mpeg` kommt).
const MUELL_MAX: usize = 64 * 1024;
/// Längste Adresse (auch aus Umleitungen).
const URL_MAX: usize = 2048;
/// So lange muss es spielen, damit ein Abriss wieder als erster zählt
/// (Hundertstel) – sonst verbände sich das Radio mit einem Server, der nur
/// eine kurze Ansage schickt, ohne Ende neu.
const STABIL: u32 = 1000;
/// Antwortkopf bzw. Senderliste höchstens.
const KOPF_MAX: usize = 16 * 1024;
/// Umleitungen und Senderlisten je Verbindung.
pub(crate) const MAX_WEGE: u32 = 5;
/// Verbindungsversuche nacheinander, bevor das Radio aufgibt.
pub const MAX_VERSUCHE: u32 = 5;
/// Keine Daten so lange: Verbindung gilt als abgerissen (Hundertstel).
pub(crate) const STILL_FRIST: u32 = 1000;
/// Pause vor dem zweiten Versuch (Hundertstel), danach jedes Mal doppelt.
const PAUSE: u32 = 200;

/// Vor dem Start gepuffert: 3 s über dem, was der Decoder zurückhält (am
/// Board mit schwachem WLAN stockte es mit 1 s Reserve). Der für AAC hält
/// nichts zurück: Diese Sender haben oft nur 32 bis 64 kbit/s, die Menge für
/// MP3 dauerte dort 7 s.
fn vorlauf(kbit: usize, aac: bool) -> usize {
    let (rest, mindestens) = if aac { (0, 8) } else { (DECODER_MIN, 24) };
    (kbit * 125 * 3 + rest).clamp(mindestens * 1024, PUFFER_MAX * 3 / 4)
}

/// Nächster Versuch nach einem Fehlschlag: (Nummer, Wartezeit), `None` =
/// aufgeben. Neu verbunden wird nur, wenn der Sender schon lief: sofort,
/// dann nach 2, 4, 8 und 16 s.
fn naechster_versuch(versuche: u32, lief: bool) -> Option<(u32, u32)> {
    if (versuche == 0 && !lief) || versuche >= MAX_VERSUCHE {
        return None;
    }
    let nr = versuche + 1;
    Some((nr, if nr == 1 { 0 } else { PAUSE << (nr - 2) }))
}

/// Es gibt WLAN, aber gerade keine Verbindung.
fn wlan_fehlt() -> bool {
    kern::wlan::vorhanden() && !kern::wlan::zustand().verbunden
}

// ------------------------------------------------------------ Adressen

#[derive(Clone, Debug, PartialEq)]
pub struct Ziel {
    pub host: String,
    pub port: u16,
    pub pfad: String,
    /// `https://`
    pub sicher: bool,
}

/// URL zerlegen.
pub fn ziel(url: &str) -> Result<Ziel, String> {
    let falsch = || t("Invalid address", "Ungültige Adresse").to_string();
    let url = url.trim();
    if url.len() > URL_MAX {
        return Err(falsch());
    }
    let (schema, rest) = url.split_once("://").ok_or_else(falsch)?;
    let sicher = schema.eq_ignore_ascii_case("https");
    if !sicher && !schema.eq_ignore_ascii_case("http") {
        return Err(falsch());
    }
    // Leer- und Steuerzeichen gingen sonst in die Anfrage ein
    if rest.chars().any(|c| c.is_control() || c == ' ') {
        return Err(falsch());
    }
    let rest = rest.split('#').next().unwrap_or("");
    let ende = rest.find(['/', '?']).unwrap_or(rest.len());
    let (host, pfad) = rest.split_at(ende);
    let (host, port) = match host.split_once(':') {
        Some((h, p)) => (h, p.parse::<u16>().ok().filter(|&p| p != 0).ok_or_else(falsch)?),
        None => (host, if sicher { 443 } else { 80 }),
    };
    if host.is_empty() || !host.chars().all(|c| c.is_alphanumeric() || c == '.' || c == '-' || c == '_') {
        return Err(falsch());
    }
    let pfad = if pfad.starts_with('/') { pfad.to_string() } else { format!("/{pfad}") };
    Ok(Ziel { host: host.to_string(), port, pfad, sicher })
}

/// Umleitung: `Location` kann vollständig, `//host/…` oder nur ein Pfad sein.
pub fn umleitung(alt: &Ziel, ort: &str) -> Result<Ziel, String> {
    // nur am Anfang: `/play?u=http://…` ist ein Pfad
    let klein = ort.get(..8).unwrap_or(ort).to_ascii_lowercase();
    let schema = if alt.sicher { "https" } else { "http" };
    if klein.starts_with("http://") || klein.starts_with("https://") {
        ziel(ort)
    } else if let Some(rest) = ort.strip_prefix("//") {
        ziel(&format!("{schema}://{rest}"))
    } else {
        let basis = if ort.starts_with('/') { "" } else { &alt.pfad[..alt.pfad.split('?').next().unwrap_or("").rfind('/').map_or(0, |i| i + 1)] };
        ziel(&format!("{schema}://{}:{}{basis}{ort}", alt.host, alt.port))
    }
}

/// Erste Adresse einer Senderliste (.m3u: Zeile, .pls: `File1=`).
pub fn aus_liste(text: &str) -> Option<String> {
    text.lines()
        .map(str::trim)
        .filter(|z| !z.starts_with('#'))
        .map(|z| match z.split_once('=') {
            Some((k, u)) if k.to_ascii_lowercase().starts_with("file") => u.trim(),
            _ => z,
        })
        .find(|z| z.starts_with("http://") || z.starts_with("https://"))
        .map(str::to_string)
}

/// Sender aus der Konfiguration, sonst die Vorgaben.
pub fn sender_lesen(s: Option<&str>) -> Vec<(String, String)> {
    match s {
        None => VORGABEN.iter().map(|(n, u)| (n.to_string(), u.to_string())).collect(),
        Some(s) => s
            .split(';')
            .filter_map(|e| e.split_once('='))
            .map(|(n, u)| (n.trim().to_string(), u.trim().to_string()))
            .filter(|(n, u)| !n.is_empty() && ziel(u).is_ok())
            .take(MAX_SENDER)
            .collect(),
    }
}

// --------------------------------------------------------------- Antwort

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Kopf {
    pub status: u32,
    pub ort: Option<String>,
    pub typ: String,
    /// Bytes zwischen zwei Metadaten-Blöcken (0 = keine)
    pub metaint: usize,
    pub name: String,
    /// Bitrate laut Sender (kbit/s, 0 = unbekannt)
    pub kbit: usize,
    pub stuecke: bool,
}

/// Antwortkopf lesen: (Kopf, Länge samt Leerzeile), `None` = noch nicht
/// vollständig.
pub fn kopf_lesen(roh: &[u8]) -> Option<(Kopf, usize)> {
    let ende = roh.windows(4).position(|w| w == b"\r\n\r\n").map(|i| i + 4);
    let ende = match (ende, roh.windows(2).position(|w| w == b"\n\n").map(|i| i + 2)) {
        (Some(a), Some(b)) => a.min(b),
        (a, b) => a.or(b)?,
    };
    let text = latin_oder_utf8(&roh[..ende]);
    let mut zeilen = text.lines();
    // „HTTP/1.1 200 OK“ oder „ICY 200 OK“ (Shoutcast)
    let status = zeilen.next().and_then(|z| z.split_whitespace().nth(1)).and_then(|s| s.parse().ok()).unwrap_or(0);
    let mut k = Kopf { status, ..Default::default() };
    for z in zeilen {
        let Some((n, w)) = z.split_once(':') else { continue };
        let w = w.trim();
        match n.trim().to_ascii_lowercase().as_str() {
            "location" => k.ort = Some(w.to_string()),
            "content-type" => k.typ = w.to_ascii_lowercase(),
            "icy-metaint" => k.metaint = w.parse().unwrap_or(0),
            "icy-name" => k.name = w.to_string(),
            // manche Sender schicken „128, 128“
            "icy-br" => k.kbit = w.split(',').next().and_then(|b| b.trim().parse().ok()).filter(|b| *b <= 1000).unwrap_or(0),
            "transfer-encoding" => k.stuecke = w.to_ascii_lowercase().contains("chunked"),
            _ => {}
        }
    }
    Some((k, ende))
}

/// UTF-8, sonst Latin-1 (ältere Sender).
fn latin_oder_utf8(b: &[u8]) -> String {
    match std::str::from_utf8(b) {
        Ok(s) => s.to_string(),
        Err(_) => b.iter().map(|&c| char::from(c)).collect(),
    }
}

/// `StreamTitle='…';` aus einem Metadaten-Block. Apostrophe im Titel sind
/// erlaubt, das Ende ist `';`.
pub fn titel_lesen(meta: &[u8]) -> Option<String> {
    let ende = meta.iter().position(|&b| b == 0).unwrap_or(meta.len());
    let s = latin_oder_utf8(&meta[..ende]);
    let rest = &s[s.find("StreamTitle='")? + 13..];
    let rest = rest.find("';").map_or_else(|| rest.trim_end_matches('\''), |i| &rest[..i]);
    Some(rest.trim().to_string())
}

/// Stand des Abbaus von `Transfer-Encoding: chunked`.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Stueck {
    /// Länge (hex) wird gelesen; `true` = in der Erweiterung nach `;`
    Laenge(usize, bool),
    Daten(usize),
    /// Zeilenende nach den Daten
    Ende,
    /// letztes Stück (Länge 0) gelesen
    Schluss,
}

/// Nimmt Stücke (chunked) und Metadaten aus dem Strom, übrig bleibt der Ton.
pub struct Filter {
    stuecke: Option<Stueck>,
    metaint: usize,
    /// Audio-Bytes bis zum nächsten Metadaten-Block
    bis_meta: usize,
    /// Rest des laufenden Metadaten-Blocks
    meta_rest: usize,
    meta: Vec<u8>,
}

impl Filter {
    pub fn neu(k: &Kopf) -> Filter {
        Filter { stuecke: k.stuecke.then_some(Stueck::Laenge(0, false)), metaint: k.metaint, bis_meta: k.metaint, meta_rest: 0, meta: Vec::new() }
    }

    /// Der Server hat das Ende des Stroms gemeldet (nur chunked).
    pub fn zu_ende(&self) -> bool {
        self.stuecke == Some(Stueck::Schluss)
    }

    /// `ein` verarbeiten, die Bytes des Tons an `aus` hängen; liefert den letzten
    /// neuen Titel.
    pub fn durch(&mut self, mut ein: &[u8], aus: &mut Vec<u8>) -> Option<String> {
        let mut titel = None;
        while !ein.is_empty() {
            match self.stuecke {
                None => {
                    self.audio(ein, aus, &mut titel);
                    break;
                }
                Some(Stueck::Schluss) => break,
                Some(Stueck::Daten(n)) => {
                    let k = n.min(ein.len());
                    self.audio(&ein[..k], aus, &mut titel);
                    ein = &ein[k..];
                    self.stuecke = Some(if k == n { Stueck::Ende } else { Stueck::Daten(n - k) });
                }
                Some(Stueck::Ende) => {
                    if ein[0] == b'\n' {
                        self.stuecke = Some(Stueck::Laenge(0, false));
                    }
                    ein = &ein[1..];
                }
                Some(Stueck::Laenge(n, erweitert)) => {
                    let b = ein[0];
                    ein = &ein[1..];
                    self.stuecke = Some(match (b, char::from(b).to_digit(16)) {
                        (b'\n', _) if n == 0 => Stueck::Schluss,
                        (b'\n', _) => Stueck::Daten(n),
                        (_, Some(z)) if !erweitert => Stueck::Laenge(n.saturating_mul(16).saturating_add(z as usize), false),
                        (b'\r', _) => Stueck::Laenge(n, erweitert),
                        _ => Stueck::Laenge(n, true),
                    });
                }
            }
        }
        titel
    }

    fn audio(&mut self, mut ein: &[u8], aus: &mut Vec<u8>, titel: &mut Option<String>) {
        if self.metaint == 0 {
            aus.extend_from_slice(ein);
            return;
        }
        while !ein.is_empty() {
            if self.meta_rest > 0 {
                let k = self.meta_rest.min(ein.len());
                self.meta.extend_from_slice(&ein[..k]);
                self.meta_rest -= k;
                ein = &ein[k..];
                if self.meta_rest == 0 {
                    if let Some(s) = titel_lesen(&self.meta) {
                        *titel = Some(s);
                    }
                    self.meta.clear();
                    self.bis_meta = self.metaint;
                }
            } else if self.bis_meta == 0 {
                // Längenbyte: Blöcke zu 16 Byte, 0 = nichts Neues
                self.meta_rest = usize::from(ein[0]) * 16;
                ein = &ein[1..];
                if self.meta_rest == 0 {
                    self.bis_meta = self.metaint;
                }
            } else {
                let k = self.bis_meta.min(ein.len());
                aus.extend_from_slice(&ein[..k]);
                self.bis_meta -= k;
                ein = &ein[k..];
            }
        }
    }
}

// ----------------------------------------------------------------- Strom

/// Offener Socket; schliesst sich beim Verwerfen (beim Programmende tut es
/// der Kern).
pub(crate) struct Leitung(u32);

impl Leitung {
    pub(crate) fn nummer(&self) -> u32 {
        self.0
    }
}

impl Drop for Leitung {
    fn drop(&mut self) {
        let _ = netz::schliessen(self.0);
    }
}

fn kein_wlan() -> String {
    t("No Wi-Fi (Settings > Wi-Fi)", "Kein WLAN (Einstellungen > WLAN)").into()
}

pub(crate) fn verbinden(z: &Ziel) -> Result<Leitung, String> {
    // gleich melden: Nach einem Abriss wartete die Auflösung des Namens 14 s
    if wlan_fehlt() {
        return Err(kein_wlan());
    }
    // eigene Zeile je Kopfzeile; HTTP/1.0, damit der Server den Strom am
    // Stück schickt
    let anfrage = |port: u16, ueblich: u16| {
        let p = if port == ueblich { String::new() } else { format!(":{port}") };
        format!("GET {} HTTP/1.0\r\nHost: {}{p}\r\nUser-Agent: ESP32-OS\r\nAccept: audio/mpeg, audio/aac, */*\r\nIcy-MetaData: 1\r\nConnection: close\r\n\r\n", z.pfad, z.host)
    };
    if z.sicher {
        let r = netz::sicher_verbinden(&z.host, z.port).map(Leitung).and_then(|l| netz::senden(l.0, anfrage(z.port, 443).as_bytes(), 0).map(|_| l));
        if let Ok(l) = r {
            return Ok(l);
        }
        sys::debug_text(&format!("Radio: {} geht nicht verschlüsselt", z.host));
    }
    let port = if z.sicher && z.port == 443 { 80 } else { z.port };
    let adressen = netz::aufloesen(&z.host, port).map_err(|_| format!("{} {}", t("Server not found:", "Server nicht gefunden:"), z.host))?;
    let mut fehler = 0;
    for a in adressen.into_iter().take(2) {
        match oeffnen(a) {
            Ok(l) => {
                match netz::senden(l.0, anfrage(port, 80).as_bytes(), 0) {
                    Ok(_) => return Ok(l),
                    Err(e) => fehler = e,
                }
            }
            Err(e) => fehler = e,
        }
    }
    Err(if fehler == netz::fehler::ENOMEM {
        t("Not enough memory for a connection", "Zu wenig Speicher für eine Verbindung").into()
    } else {
        format!("{} {}", t("No connection to", "Keine Verbindung zu"), z.host)
    })
}

fn oeffnen(a: SocketAddrV4) -> Result<Leitung, u32> {
    let l = Leitung(netz::oeffnen(netz::AF_INET4, netz::SOCK_STREAM, netz::IPPROTO_TCP)?);
    netz::verbinden(l.0, a)?;
    Ok(l)
}

/// Was eine Runde des Stroms ergab.
enum Runde {
    Weiter,
    /// Strom zu Ende oder abgerissen, Puffer ausgespielt
    Ende,
    Fehler(String),
}

/// Der Decoder zu dem, was wirklich kommt (manche Sender nennen auch AAC
/// `audio/mpeg`).
enum Decoder {
    Mp3(Box<nanomp3::Decoder>),
    Aac(Box<Dekoder>),
}

struct Strom {
    leitung: Option<Leitung>,
    /// statt der Leitung: Liste mit Stücken
    hls: Option<Box<Hls>>,
    ziel: Ziel,
    wege: u32,
    /// Antwortkopf bzw. Senderliste, solange `filter` fehlt
    roh: Vec<u8>,
    liste: bool,
    filter: Option<Filter>,
    /// Bytes des Tons, davon verbraucht bis `ab`
    ton: Vec<u8>,
    ab: usize,
    /// steht fest, sobald genug gepuffert ist
    decoder: Option<Decoder>,
    pcm: Vec<i16>,
    wandler: Option<Wandler>,
    rate: u32,
    kbit: u32,
    /// Bitrate laut Sender: Bei AAC schwankt die gemessene
    kbit_sender: u32,
    /// fertige Frames, für die im Ring kein Platz war
    rest: Vec<u32>,
    /// so viel puffern, bevor es losgeht (siehe [`vorlauf`])
    vorlauf: usize,
    /// der Decoder hat die Frames gefunden
    gleichlauf: bool,
    /// gepuffert genug, wird gespielt
    laeuft: bool,
    /// seit wann Ton aus diesem Strom kommt (nur dann lohnt neu verbinden)
    seit: Option<u32>,
    /// ohne einen einzigen Frame verworfene Bytes (kein MP3 oder AAC?)
    muell: usize,
    letzte: u32,
    titel: Option<String>,
    name: String,
}

impl Strom {
    /// Verbindet, schickt die Anfrage und folgt Umleitungen und Senderlisten,
    /// bis Ton kommt (blockiert höchstens etwa 10 s je Adresse,
    /// `netz::verbinden`; deshalb in einem eigenen Faden).
    fn gefunden(url: &str) -> Result<Box<Strom>, String> {
        let mut s = Strom::neu(url)?;
        while s.filter.is_none() && s.leitung.is_some() {
            s.holen()?;
            sys::warten(2);
        }
        Ok(s)
    }

    #[inline(never)]
    fn neu(url: &str) -> Result<Box<Strom>, String> {
        let z = ziel(url)?;
        let leitung = verbinden(&z)?;
        Ok(Box::new(Strom {
            leitung: Some(leitung),
            hls: None,
            ziel: z,
            wege: 0,
            roh: Vec::new(),
            liste: false,
            filter: None,
            ton: Vec::with_capacity(PUFFER_MAX / 2),
            ab: 0,
            decoder: None,
            pcm: vec![0; nanomp3::MAX_SAMPLES_PER_FRAME],
            wandler: None,
            rate: 0,
            kbit: 0,
            kbit_sender: 0,
            rest: Vec::new(),
            vorlauf: vorlauf(128, false),
            gleichlauf: false,
            laeuft: false,
            seit: None,
            muell: 0,
            letzte: sys::zeitzaehler(),
            titel: None,
            name: String::new(),
        }))
    }

    fn vorrat(&self) -> usize {
        self.ton.len() - self.ab
    }

    /// Es kann noch Ton kommen.
    fn offen(&self) -> bool {
        self.leitung.is_some() || self.hls.is_some()
    }

    /// Weiter zu einer anderen Adresse (Umleitung, Senderliste).
    fn weiter(&mut self, z: Ziel) -> Result<(), String> {
        self.wege += 1;
        if self.wege > MAX_WEGE {
            return Err(t("This address only leads in circles", "Diese Adresse führt nur im Kreis").into());
        }
        // alte Verbindung zuerst schliessen (interner RAM)
        self.leitung = None;
        self.leitung = Some(verbinden(&z)?);
        self.ziel = z;
        self.roh.clear();
        self.liste = false;
        self.letzte = sys::zeitzaehler();
        Ok(())
    }

    /// Daten aus dem Netz holen, solange im Puffer Platz ist.
    fn holen(&mut self) -> Result<(), String> {
        let platz = self.vorrat() < PUFFER_MAX / 2;
        if let Some(h) = self.hls.as_mut() {
            if !h.schritt(platz, &mut self.ton)? {
                self.hls = None;
            }
            return Ok(());
        }
        let mut puffer = [0u8; 4096];
        for _ in 0..8 {
            let Some(l) = &self.leitung else { return Ok(()) };
            if self.vorrat() >= PUFFER_MAX {
                self.letzte = sys::zeitzaehler();
                return Ok(());
            }
            match netz::empfangen(l.0, &mut puffer, netz::MSG_DONTWAIT) {
                Ok(0) => {
                    self.leitung = None;
                    if self.liste {
                        return self.liste_fertig();
                    }
                }
                Ok(n) => {
                    self.letzte = sys::zeitzaehler();
                    self.annehmen(&puffer[..n])?;
                }
                Err(netz::fehler::EWOULDBLOCK) => {
                    if sys::zeitzaehler().wrapping_sub(self.letzte) > STILL_FRIST {
                        self.leitung = None;
                        if self.liste {
                            // Liste da, Server hält die Verbindung offen
                            return self.liste_fertig();
                        }
                    }
                    return Ok(());
                }
                Err(_) => {
                    self.leitung = None;
                    if self.liste {
                        return self.liste_fertig();
                    }
                }
            }
        }
        Ok(())
    }

    fn annehmen(&mut self, b: &[u8]) -> Result<(), String> {
        if let Some(f) = self.filter.as_mut() {
            if let Some(s) = f.durch(b, &mut self.ton) {
                self.titel = Some(s);
            }
            if f.zu_ende() {
                self.leitung = None;
            }
            return Ok(());
        }
        self.roh.extend_from_slice(b);
        if self.liste {
            return if self.roh.len() > KOPF_MAX { self.liste_fertig() } else { Ok(()) };
        }
        let Some((k, laenge)) = kopf_lesen(&self.roh) else {
            return if self.roh.len() > KOPF_MAX { Err(t("There is no radio station at this address", "Unter dieser Adresse ist kein Radiosender").into()) } else { Ok(()) };
        };
        match k.status {
            301 | 302 | 303 | 307 | 308 => {
                let ort = k.ort.unwrap_or_default();
                let z = umleitung(&self.ziel, &ort)?;
                self.weiter(z)
            }
            200 => {
                let rest = self.roh.split_off(laenge);
                let pfad = self.ziel.pfad.split('?').next().unwrap_or("").to_ascii_lowercase();
                if k.typ.contains("mpegurl") || k.typ.contains("scpls") || pfad.ends_with(".m3u") || pfad.ends_with(".m3u8") || pfad.ends_with(".pls") {
                    self.roh = rest;
                    self.liste = true;
                    return Ok(());
                }
                // („audio/aac“, „audio/aacp“, „audio/x-aac“; ein Strom aus MP4
                // heisst anders)
                let aac = k.typ.contains("aac");
                if !(aac || k.typ.is_empty() || k.typ.contains("mpeg") || k.typ.contains("mp3") || k.typ.contains("octet-stream")) {
                    let typ = k.typ.split(';').next().unwrap_or("").trim();
                    if typ.starts_with("text/") {
                        return Err(t("There is no radio station at this address", "Unter dieser Adresse ist kein Radiosender").into());
                    }
                    let typ = typ.rsplit('/').next().unwrap_or(typ);
                    return Err(format!("{} {typ}", t("Only MP3 and AAC, this station sends", "Nur MP3 und AAC, dieser Sender sendet")));
                }
                self.name = k.name.clone();
                self.kbit_sender = k.kbit as u32;
                if k.kbit > 0 || aac {
                    self.vorlauf = vorlauf(if k.kbit > 0 { k.kbit } else { 64 }, aac);
                }
                self.roh = Vec::new();
                self.filter = Some(Filter::neu(&k));
                self.annehmen(&rest)
            }
            s => {
                // (die Zahl hilft nur im Log)
                sys::debug_text(&format!("Radio: HTTP {s}"));
                Err(match s {
                    404 | 410 => t("The station is no longer at this address.", "Den Sender gibt es unter dieser Adresse nicht mehr."),
                    _ => t("The station doesn't answer. Try again later.", "Der Sender antwortet nicht. Versuche es später nochmals."),
                }
                .into())
            }
        }
    }

    fn liste_fertig(&mut self) -> Result<(), String> {
        let text = latin_oder_utf8(&self.roh);
        // HLS: eine Liste von Ausgaben oder schon die mit den Stücken
        if let Some((kbit, u)) = crate::hls::ausgabe(&text) {
            self.kbit_sender = kbit;
            return self.weiter(umleitung(&self.ziel, &u)?);
        }
        if text.contains("#EXT-X-") {
            self.leitung = None;
            self.hls = Some(Box::new(Hls::neu(self.ziel.clone(), &text)?));
            self.vorlauf = vorlauf(self.kbit_sender.max(64) as usize, true);
            self.filter = Some(Filter::neu(&Kopf::default()));
            self.roh = Vec::new();
            return Ok(());
        }
        let url = aus_liste(&text);
        match url {
            Some(u) => self.weiter(ziel(&u)?),
            None => Err(t("No station to play in this playlist", "Kein spielbarer Sender in dieser Liste").into()),
        }
    }

    /// Einen Frame dekodieren; false = zu wenig Daten.
    fn dekodieren(&mut self) -> bool {
        let vorrat = self.vorrat();
        let offen = self.offen();
        if vorrat == 0 {
            return false;
        }
        let ein = &self.ton[self.ab..self.ab + vorrat.min(DECODER_MIN)];
        let decoder = self.decoder.get_or_insert_with(|| match aac::erkennen(ein) {
            Some(_) => Decoder::Aac(Dekoder::neu()),
            None => Decoder::Mp3(Box::new(nanomp3::Decoder::new())),
        });
        // (verbrauchte Bytes, gut; Rate, Werte je Kanal, Kanäle, Bitrate)
        let (n, gut, r) = match decoder {
            Decoder::Mp3(_) if offen && vorrat < if self.gleichlauf { GLEICHLAUF_MIN } else { DECODER_MIN } => return false,
            Decoder::Mp3(d) => {
                let (n, r) = d.decode(ein, &mut self.pcm);
                self.gleichlauf = r.is_ok();
                // ohne Fortschritt (sollte nicht vorkommen) ein Byte weiter
                (n.max(1), r.is_ok(), r.ok().map(|i| (i.sample_rate, i.samples_produced, usize::from(i.channels.num()), i.bitrate)))
            }
            Decoder::Aac(d) => match d.dekodieren(ein, &mut self.pcm) {
                // der Rahmen ist noch nicht ganz da
                (0, None) if offen && vorrat < DECODER_MIN => return false,
                (0, None) => (ein.len(), false, None),
                // (auch kaputt spielt er, als Stille: Das hält das Tempo)
                (n, r) => (n, r.is_some_and(|r| r.gut), r.map(|r| (r.rate, aac::WERTE_JE_RAHMEN, r.kanaele, if self.kbit_sender > 0 { self.kbit_sender } else { r.kbit }))),
            },
        };
        self.ab += n;
        // auch Frames, die der Decoder nicht kann (MP2) oder die kaputt sind:
        // kommt lange nichts Hörbares, ist es kein Sender für uns
        self.muell = if gut { 0 } else { self.muell + n };
        if let Some((rate, werte, k, kbit)) = r {
            if self.wandler.is_none() || self.rate != rate {
                self.wandler = Some(Wandler::neu(rate));
                self.rate = rate;
            }
            self.kbit = kbit;
            if let Some(w) = self.wandler.as_mut() {
                w.einspeisen(&self.pcm[..werte * k], k);
            }
        }
        // Verbrauchtes gesammelt wegräumen
        if self.ab > 32 * 1024 {
            self.ton.drain(..self.ab);
            self.ab = 0;
        }
        true
    }

    /// Netz lesen, dekodieren, Ring füllen.
    fn runde(&mut self, laut: f32, frames: &mut Vec<u32>) -> Runde {
        if let Err(e) = self.holen() {
            return Runde::Fehler(e);
        }
        if self.filter.is_none() {
            return if self.offen() { Runde::Weiter } else { Runde::Ende };
        }
        if !self.laeuft {
            if self.vorrat() < self.vorlauf && self.offen() {
                return Runde::Weiter;
            }
            self.laeuft = true;
        }
        let frei = kern::ton::frei();
        if frei >= 1024 {
            frames.clear();
            let n = self.rest.len().min(frei);
            frames.extend(self.rest.drain(..n));
            while frames.len() < frei {
                match self.wandler.as_mut().filter(|w| !w.leer()) {
                    Some(w) => frames.push(w.naechster(laut)),
                    None => {
                        if !self.dekodieren() {
                            break;
                        }
                        if self.muell > MUELL_MAX {
                            return Runde::Fehler(t("Nothing from this station plays here", "Von diesem Sender spielt hier nichts").into());
                        }
                    }
                }
            }
            let k = kern::ton::schreiben(frames);
            // (kaputte Rahmen klingen als Stille: Davon läuft noch kein Sender)
            if k > 0 && self.muell == 0 && self.seit.is_none() {
                self.seit = Some(sys::zeitzaehler());
            }
            if k < frames.len() {
                self.rest.splice(0..0, frames[k..].iter().copied());
            }
        }
        if kern::ton::belegt() == 0 && self.rest.is_empty() {
            if !self.offen() && self.vorrat() == 0 {
                return Runde::Ende;
            }
            if self.offen() {
                // Netz zu langsam: neu puffern statt stottern
                self.laeuft = false;
            }
        }
        Runde::Weiter
    }

    /// Gepufferte Sekunden (Strom und fertige Frames).
    fn sekunden(&self) -> u32 {
        let strom = if self.kbit > 0 { self.vorrat() as u32 / (self.kbit * 125) } else { 0 };
        strom + kern::ton::belegt() as u32 / kern::ton::RATE
    }
}

// --------------------------------------------------------------- Programm

type Suche = Nebenher<Result<Box<Strom>, String>>;
/// So viele aufgegebene Verbindungen dürfen noch auslaufen.
const VERWORFEN_MAX: usize = 2;

#[derive(Default)]
struct Zustand {
    sender: Vec<(String, String)>,
    /// gewählter Sender
    aktuell: Option<usize>,
    strom: Option<Box<Strom>>,
    /// Die Verbindung, die gerade entsteht, und frühere, die niemand mehr will
    kommt: Option<Suche>,
    verworfen: Vec<Suche>,
    /// spielen gewünscht (auch während neu verbunden wird)
    an: bool,
    /// nächster Versuch ab diesem Zeitzähler
    warten: Option<u32>,
    versuche: u32,
    fehler: Option<String>,
    titel: String,
    lauf: Bildlauf,
    laut: musik::Lautregler,
    klang: crate::klangbild::Klangbild,
    /// zuletzt gezeichnet: Sender und Titel, Zustand
    gezeigt: (String, String),
    /// Die offene Frage nach einem neuen Sender (`true`) oder ob dieser weg
    /// soll. Sie läuft nebenher, sonst verstummte solange das Radio
    frage: Option<Nebenher<Option<(bool, (String, String))>>>,
}

static STAND: crate::Textmerker = crate::Textmerker::neu();
static TITEL: crate::Textmerker = crate::Textmerker::neu();

/// Für Tests und das Board-Log: „aus“, „verbindet“, „puffert“, „spielt“ oder
/// „Fehler: …“, davor der Sender und ein `|`.
pub fn stand() -> String {
    STAND.holen()
}

/// Für Tests: der Titel aus dem Strom.
pub fn titel() -> String {
    TITEL.holen()
}

impl Zustand {
    /// Zustand in einem Wort (Text, für Tests) und beim Puffern der Stand in
    /// Prozent.
    fn lage(&self) -> (String, &'static str, Option<usize>) {
        if let Some(f) = &self.fehler {
            return (f.clone(), "Fehler", None);
        }
        match &self.strom {
            Some(s) if s.laeuft => {
                let khz = format!("{}{}{}", s.rate / 1000, t(".", ","), s.rate % 1000 / 100);
                (format!("{} kbit/s · {khz} kHz · {} {} s", s.kbit, t("Buffer", "Puffer"), s.sekunden()), "spielt", None)
            }
            Some(s) if s.filter.is_some() => {
                let p = (s.vorrat() * 100 / s.vorlauf).min(100);
                (format!("{} {p} %", t("Buffering", "Puffert")), "puffert", Some(p))
            }
            None if !self.an => (t("Stopped", "Gestoppt").into(), "aus", None),
            None if self.warten.is_some() && wlan_fehlt() => (t("Waiting for Wi-Fi...", "Warte auf WLAN...").into(), "wartet", None),
            _ if self.versuche > 0 => (format!("{} ({}/{MAX_VERSUCHE})", t("Reconnecting...", "Verbinde neu..."), self.versuche), "verbindet", None),
            _ => (t("Connecting...", "Verbinde...").into(), "verbindet", None),
        }
    }

    fn name(&self) -> String {
        self.aktuell.and_then(|i| self.sender.get(i)).map(|s| s.0.clone()).unwrap_or_default()
    }
}

/// Oben rechts: Sender und Titel, im Streifen darunter der Zustand (ohne Titel
/// steht er gleich beim Sender) – nur, was sich geändert hat; `allein`:
/// ausserhalb des ganzen Aufbaus.
fn anzeige_zeichnen(z: &mut Zustand, allein: bool) {
    let (lage, wort, puffert) = z.lage();
    let name = z.name();
    let beim_sender = !name.is_empty() && z.titel.is_empty() && z.fehler.is_none() && puffert.is_none();
    let unten = match (name.is_empty(), z.sender.len()) {
        _ if beim_sender => lage.clone(),
        (true, 0) => t("Add a station on the left.", "Links einen Sender hinzufügen.").to_string(),
        (true, n) => crate::anzahl(n, ("station", "Sender"), ("stations", "Sender")),
        _ => crate::rss::darstellbar(&z.titel),
    };
    let oben = format!("{}|{unten}|{}", z.aktuell.map_or(-1, |i| i as i32), puffert.is_some());
    let (oben_neu, lage_neu) = (z.gezeigt.0 != oben, z.gezeigt.1 != lage);
    if !oben_neu && !lage_neu {
        return;
    }
    z.gezeigt = (oben, lage.clone());
    TITEL.setzen(&z.titel);
    // der Merker fasst 64 Byte: lange Namen kürzen, der Zustand muss hinein
    let mut n = name.len().min(44);
    while !name.is_char_boundary(n) {
        n -= 1;
    }
    let kurz = &name[..n];
    STAND.setzen(&match &z.fehler {
        Some(f) => format!("{kurz}|Fehler: {f}"),
        None => format!("{kurz}|{wort}"),
    });
    let f = ui::farben();
    if allein {
        sys::neuzeichnen(3);
    }
    if oben_neu && !kern::thema::oldschool() {
        // Z137: Kachel wie bei der Musik, daneben Sender und Titel
        ui::grund((RX, 0, RW, STREIFEN.1));
        let (x, w) = musik::NEBEN_KACHEL;
        let (kopf, farbe) = match (name.is_empty(), z.sender.is_empty()) {
            (false, _) => (crate::rss::darstellbar(&name), f.text),
            (_, true) => (t("No station", "Kein Sender").into(), f.text2),
            _ => (t("Choose a station", "Sender wählen").into(), f.text2),
        };
        let zeilen = crate::rss::umbruch(Schrift::Text, &unten, w);
        let zweite = zeilen.get(1..).map(|r| r.join(" ")).unwrap_or_default();
        let ys = if unten.is_empty() { [36, 0, 0] } else if zweite.is_empty() { [24, 49, 0] } else { [14, 37, 57] };
        sys::malen(|m| {
            musik::kachel(m, Zeichen::Funk);
            crate::rss::z_zeile(m, x, ys[0], w, Schrift::Titel, &kopf, farbe);
            for (s, y) in [zeilen.first().map_or("", |s| s), zweite.as_str()].into_iter().zip(&ys[1..]) {
                crate::rss::z_zeile(m, x, *y, w, Schrift::Text, s, f.text2);
            }
        });
    } else if oben_neu {
        ui::grund((RX, 0, RW, STREIFEN.1));
        let cy = if name.is_empty() {
            musik::ueberschrift(if z.sender.is_empty() { t("No station", "Kein Sender") } else { t("Choose a station", "Sender wählen") }, f.text2)
        } else {
            musik::ueberschrift(&crate::rss::darstellbar(&name), f.text)
        };
        let zeilen = crate::rss::umbruch(Schrift::Text, &unten, RW);
        let zweite = zeilen.get(1..).map(|r| r.join(" ")).unwrap_or_default();
        // zwei Zeilen etwas höher, sonst berühren sie den Streifen; unter
        // einem zweizeiligen Namen und über dem Balken passt nur eine
        let (cy, platz) = if cy > 52 || zweite.is_empty() || puffert.is_some() { (cy, 1) } else { (cy - 4, 2) };
        let eine = if platz == 1 { unten.as_str() } else { zeilen.first().map_or("", |s| s) };
        sys::malen(|m| {
            for (i, s) in [eine, zweite.as_str()].into_iter().take(platz).enumerate() {
                crate::rss::z_zeile(m, RX, cy + i as i32 * 19, RW, Schrift::Text, s, f.text2);
            }
        });
    }
    ui::grund(STREIFEN);
    let (x, y, w, _) = STREIFEN;
    if z.fehler.is_some() {
        ui::meldung((x, y, w, 30), &lage, false);
    } else if !name.is_empty() && !beim_sender {
        sys::malen(|m| {
            if let Some(p) = puffert {
                ui::z_balken(m, f, (x, y + 4, w, 6), p as i32 * 10);
            }
            ui::z_text(m, x, y + 22, w, Schrift::Klein, &lage, f.text2);
        });
    }
    if allein {
        sys::neuzeichnen(2);
    }
}

/// Die Sender; `f` bekommt sie mit einer Kopie des Bildlaufs.
fn mit_sendern<R>(z: &mut Zustand, f: impl FnOnce(&musik::Glasliste<'_>, &mut Bildlauf) -> R) -> R {
    let was = match (z.an, &z.fehler) {
        (true, _) => Zeichen::Lautsprecher,
        (_, Some(_)) => Zeichen::Warnung,
        _ => Zeichen::Stopp,
    };
    let zeile = |i: usize| (crate::rss::darstellbar(&z.sender[i].0), String::new());
    let mut lauf = z.lauf;
    let e = f(&musik::Glasliste { l: liste(), n: z.sender.len(), zeile: &zeile, gewaehlt: z.aktuell.map(|i| (i, was)), id: K_SENDER }, &mut lauf);
    z.lauf = lauf;
    e
}

fn zeichnen(z: &mut Zustand) {
    z.klang.neu();
    sys::neuzeichnen(1);
    sys::fenster_fuellend((FX, FY, FW, FH + crate::hoeher(24)), 0xF4F4F4, "Radio");
    ui::seite();
    mit_sendern(z, |l, lauf| l.zeichnen(lauf));
    if z.sender.is_empty() {
        let (x, y, w, h) = liste();
        sys::malen(|m| ui::z_zeichen(m, x + w / 2, y + h / 2, 30, Zeichen::Funk, ui::farben().text3));
    }
    // ohne Sender ist Hinzufügen das Einzige, was man hier will (ist die Liste
    // voll, sagt es der Knopf)
    let neu = if z.sender.is_empty() { Art::Haupt } else { Art::Normal };
    let [l_neu, l_entfernen] = knoepfe();
    // (die alten Knöpfe zeigen kein Plus)
    let name = if kern::thema::oldschool() { t("Add station", "Sender hinzufügen") } else { t("Station", "Sender") };
    ui::knopf_mit(K_NEU, l_neu, neu, Some(Zeichen::Plus), name);
    ui::knopf_mit(K_ENTFERNEN, l_entfernen, if z.aktuell.is_some() { Art::Normal } else { Art::Aus }, Some(Zeichen::Papierkorb), "");
    sys::malen(|m| z.klang.malen(m, musik::mitte()));
    for (id, wo, art, was) in tasten(z) {
        musik::taste(id, wo, art, was);
    }
    z.laut.zeigen(true);
    z.gezeigt = Default::default();
    anzeige_zeichnen(z, false);
    sys::neuzeichnen(2);
}

fn tasten(z: &Zustand) -> [musik::Taste; 3] {
    musik::tasten([K_VORIGER, K_SPIELEN, K_NAECHSTER], if z.an { Zeichen::Stopp } else { Zeichen::Start }, !z.sender.is_empty() || z.an)
}

fn stoppen(z: &mut Zustand) {
    z.strom = None;
    z.verworfen.extend(z.kommt.take());
    z.an = false;
    z.warten = None;
    z.versuche = 0;
    z.titel.clear();
    kern::ton::freigeben();
}

/// Fehlschlag: neu versuchen (nur wenn der Sender schon lief) oder aufgeben.
fn gescheitert(z: &mut Zustand, grund: Option<String>) {
    let lief = z.strom.take().is_some_and(|s| s.seit.is_some());
    sys::debug_text(&format!("Radio: {} – {:?}, Versuch {}", z.name(), grund, z.versuche));
    if (lief || z.versuche > 0) && wlan_fehlt() {
        // WLAN weg (z. B. Router-Neustart): warten, ohne Versuche zu
        // verbrauchen
        z.versuche = z.versuche.max(1);
        z.warten = Some(sys::zeitzaehler().wrapping_add(PAUSE));
    } else if let Some((nr, pause)) = naechster_versuch(z.versuche, lief) {
        z.versuche = nr;
        z.warten = Some(sys::zeitzaehler().wrapping_add(pause));
    } else {
        stoppen(z);
        z.fehler = Some(match grund {
            _ if wlan_fehlt() => kein_wlan(),
            Some(g) => g,
            None => t("Connection lost", "Verbindung verloren").into(),
        });
    }
}

/// Verbindung zum gewählten Sender aufbauen, während die Bedienung weitergeht.
fn verbinden_mit(z: &mut Zustand) {
    let Some((_, url)) = z.aktuell.and_then(|i| z.sender.get(i)).cloned() else { return };
    // (wer schnell durch die Sender springt, öffnet nicht alle zugleich)
    z.verworfen.retain(|v| v.fertig().is_none());
    if z.verworfen.len() >= VERWORFEN_MAX {
        z.warten = Some(sys::zeitzaehler().wrapping_add(20));
        return;
    }
    z.warten = None;
    z.kommt = Some(Nebenher::neu(kern::abruf::STAPEL_TLS, move || Strom::gefunden(&url)));
}

/// Steht die Verbindung (oder scheiterte sie)?
fn verbunden(z: &mut Zustand) {
    let Some(ergebnis) = z.kommt.as_ref().and_then(Nebenher::fertig) else { return };
    z.kommt = None;
    match ergebnis {
        Ok(s) => z.strom = Some(s),
        Err(e) => gescheitert(z, Some(e)),
    }
    zeichnen(z);
}

fn starten(z: &mut Zustand, i: usize) {
    stoppen(z);
    z.fehler = None;
    z.aktuell = Some(i);
    z.lauf.zeigen_frei(i as i32, ZEILE_H, z.sender.len() as i32 * ZEILE_H, musik::liste_sicht(liste()));
    kern::ton::uebernehmen();
    z.an = true;
    verbinden_mit(z);
}

/// Diese Sender zeigen; der gewählte bleibt gewählt, auch an anderer Stelle.
fn uebernehmen(z: &mut Zustand, sender: Vec<(String, String)>) {
    let gewaehlt = z.aktuell.and_then(|i| z.sender.get(i)).cloned();
    z.sender = sender;
    z.aktuell = gewaehlt.and_then(|g| z.sender.iter().position(|s| *s == g));
    // in einem zweiten Fenster entfernt
    if z.aktuell.is_none() && z.an {
        stoppen(z);
    }
}

/// Frisch lesen, ändern, speichern: Ein zweites Fenster kann inzwischen
/// selbst etwas gespeichert haben.
fn aendern(z: &mut Zustand, f: impl FnOnce(&mut Vec<(String, String)>)) {
    let mut v = sender_lesen(crate::konfig::radio().as_deref());
    f(&mut v);
    let text = crate::rss::feeds_text(&v);
    crate::konfig::radio_setzen(&text);
    uebernehmen(z, sender_lesen(Some(&text)));
}

/// (als Meldung: Was gerade spielt, spielt weiter)
fn voll() {
    crate::notify::warnung(t("List is full", "Liste ist voll"), t("Remove a station first.", "Entferne zuerst einen Sender."));
}

fn neu(z: &mut Zustand) {
    uebernehmen(z, sender_lesen(crate::konfig::radio().as_deref()));
    if z.sender.len() >= MAX_SENDER {
        voll();
        return;
    }
    z.frage = Some(Nebenher::neu(32, || Some((true, sender_fragen()?))));
}

/// Adresse und Name eines neuen Senders.
fn sender_fragen() -> Option<(String, String)> {
    // vertippt: nochmals fragen, das Getippte bleibt stehen
    let (mut frage, mut getippt) = (t("Station address (stream or .m3u)", "Adresse des Senders (Stream oder .m3u)").to_string(), String::from("http://"));
    let url = loop {
        let s = crate::dateimanager::name_dialog(&frage, &getippt)?;
        let url = if s.contains("://") { s.clone() } else { format!("http://{s}") };
        match ziel(&url) {
            Ok(_) => break url,
            Err(_) => (frage, getippt) = (t("Not an address, e.g. http://radio.com/live", "Keine Adresse, z. B. http://radio.ch/live").to_string(), s),
        }
    };
    let vorgabe = crate::rss::name_aus_url(&url);
    let name = crate::dateimanager::titel_dialog(t("Name of the station", "Name des Senders"), &vorgabe)?;
    let name = name.replace([';', '='], " ").trim().to_string();
    (!name.is_empty()).then_some((name, url))
}

fn dazu(z: &mut Zustand, sender: (String, String)) {
    let mut platz = true;
    aendern(z, |v| {
        platz = v.len() < MAX_SENDER;
        if platz {
            v.push(sender);
        }
    });
    if !platz {
        voll();
        return;
    }
    let i = z.sender.len() - 1;
    starten(z, i);
}

fn entfernen(z: &mut Zustand) {
    let Some(sender) = z.aktuell.and_then(|i| z.sender.get(i)).cloned() else { return };
    let (x, y) = kern::kern_abschnitt(|| ui::knopf_mitte("radio", K_ENTFERNEN)).unwrap_or((FX + 5 + knoepfe()[1].0, FY + knoepfe()[1].1));
    z.frage = Some(Nebenher::neu(32, move || {
        // (über dem Knopf: Ein Doppeltipp darauf trifft „Entfernen“ nicht)
        (kolibri::dialog::kontextmenue(x, y - 77, &[t("Remove station", "Sender entfernen"), t("Cancel", "Abbrechen")]) == Some(0)).then_some((false, sender))
    }));
}

fn weg(z: &mut Zustand, sender: (String, String)) {
    // (ist er noch der gewählte, hält ihn `uebernehmen` an)
    aendern(z, |v| {
        if let Some(i) = v.iter().position(|s| *s == sender) {
            v.remove(i);
        }
    });
    if z.aktuell.is_none() {
        z.fehler = None;
    }
    z.lauf.setzen(z.lauf.oben, z.sender.len() as i32 * ZEILE_H, musik::liste_sicht(liste()));
}

fn lautstaerke() -> f32 {
    let v = f32::from(crate::konfig::LAUTSTAERKE.load(Relaxed).min(10)) / 10.0;
    v * v
}

/// Programm „radio“. Mit einer Adresse als Argument spielt es gleich diesen
/// Sender; in die gespeicherte Liste kommt er dabei nicht.
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn programm() {
    let mut z = Zustand { sender: sender_lesen(crate::konfig::radio().as_deref()), ..Default::default() };
    let adresse = kern::argumente();
    if adresse.contains("://") {
        let i = z.sender.iter().position(|s| s.1 == adresse).unwrap_or_else(|| {
            z.sender.insert(0, (crate::rss::name_aus_url(&adresse), adresse));
            0
        });
        starten(&mut z, i);
    }
    sys::debug_text(&format!("Radio: {} Sender", z.sender.len()));
    // Rad/Wischen (Ereignis 6) blättert die Senderliste
    // Finger nur, solange das Fenster vorn ist (Lautstärke, siehe musik.rs)
    sys::maske(0x8000_0027);
    let mut frames = Vec::with_capacity(kern::ton::FRAMES);
    let mut log = 0u32;
    let mut zu = false;
    loop {
        // Finger auf dem Regler: auch ohne Ereignis nachsehen (Loslassen)
        let e = match (z.an || z.klang.sichtbar(), z.laut.aktiv()) {
            (true, _) if crate::klangbild::Klangbild::an() => sys::warte_bild(),
            (_, true) => sys::warte_bild(),
            (true, _) => sys::warte_ereignis_max(2),
            _ if z.frage.is_some() => sys::warte_ereignis_max(5),
            _ => sys::warte_ereignis(),
        };
        if let Some(antwort) = z.frage.as_ref().and_then(Nebenher::fertig) {
            z.frage = None;
            match antwort {
                Some((true, s)) => dazu(&mut z, s),
                Some((_, s)) => weg(&mut z, s),
                None => {}
            }
            if zu {
                stoppen(&mut z);
                return;
            }
            zeichnen(&mut z);
        }
        match e {
            1 => zeichnen(&mut z),
            2 => while sys::taste() & 0xFF != 1 {},
            3 => {
                let id = sys::knopf_id() >> 8;
                let n = z.sender.len();
                match id {
                    // (erst die Antwort: Der neue Sender ginge verloren)
                    1 => {
                        stoppen(&mut z);
                        zu = true;
                        if z.frage.is_none() {
                            return;
                        }
                    }
                    K_SPIELEN if z.an => stoppen(&mut z),
                    K_SPIELEN if n > 0 => {
                        let i = z.aktuell.unwrap_or(0);
                        starten(&mut z, i);
                    }
                    K_VORIGER | K_NAECHSTER if n > 0 => {
                        let i = match z.aktuell {
                            None => 0,
                            Some(i) if id == K_NAECHSTER => (i + 1) % n,
                            Some(i) => (i + n - 1) % n,
                        };
                        starten(&mut z, i);
                    }
                    K_NEU | K_ENTFERNEN if z.frage.is_some() => {}
                    K_NEU => neu(&mut z),
                    K_ENTFERNEN => entfernen(&mut z),
                    k if k >= K_SENDER && ((k - K_SENDER) as usize) < n => starten(&mut z, (k - K_SENDER) as usize),
                    _ => {}
                }
                zeichnen(&mut z);
            }
            6 => {
                mit_sendern(&mut z, |l, lauf| l.mit(lauf, |r, lauf, malen| r.rollen(lauf, malen)));
            }
            _ => {}
        }
        // die Musik spielt jetzt
        if z.an && !kern::ton::meiner() {
            stoppen(&mut z);
            zeichnen(&mut z);
        }
        // (was sich bewegt, in einem Bild)
        let mut bild = ui::Bild::default();
        z.laut.schritt(&mut bild);
        let spielt = z.an && z.strom.as_ref().is_some_and(|s| s.seit.is_some());
        let tasten = tasten(&z);
        musik::klang_schritt(&mut bild, &mut z.klang, spielt, &tasten);
        drop(bild);
        if !z.an {
            continue;
        }
        if let Some(ab) = z.warten {
            // Überlauf des Zeitzählers: Abstand mit Vorzeichen
            if sys::zeitzaehler().wrapping_sub(ab) as i32 >= 0 {
                if wlan_fehlt() {
                    z.warten = Some(sys::zeitzaehler().wrapping_add(PAUSE));
                } else {
                    verbinden_mit(&mut z);
                    zeichnen(&mut z);
                }
            }
            anzeige_zeichnen(&mut z, true);
            continue;
        }
        verbunden(&mut z);
        let Some(s) = z.strom.as_mut() else {
            anzeige_zeichnen(&mut z, true);
            continue;
        };
        let lief = s.seit.is_some();
        let r = s.runde(lautstaerke(), &mut frames);
        if let Some(titel) = s.titel.take() {
            sys::debug_text(&format!("Radio: Titel {titel}"));
            z.titel = titel;
        } else if z.titel.is_empty() && !s.name.is_empty() {
            z.titel = core::mem::take(&mut s.name);
        }
        if let Some(seit) = s.seit {
            if !lief {
                sys::debug_text(&format!("Radio: spielt, {} B gepuffert", s.vorrat()));
            }
            if z.versuche > 0 && sys::zeitzaehler().wrapping_sub(seit) >= STABIL {
                // läuft wieder zuverlässig: der nächste Abriss zählt neu
                z.versuche = 0;
            }
        }
        match r {
            Runde::Weiter => {}
            Runde::Fehler(e) => {
                gescheitert(&mut z, Some(e));
                zeichnen(&mut z);
            }
            Runde::Ende => {
                gescheitert(&mut z, None);
                zeichnen(&mut z);
            }
        }
        anzeige_zeichnen(&mut z, true);
        // alle 5 s ein Nachweis im Log
        if sys::zeitzaehler().wrapping_sub(log) >= 500
            && let Some(s) = &z.strom
        {
            log = sys::zeitzaehler();
            sys::debug_text(&format!("Radio: {}, Vorrat {} B, ausgegeben {} Frames", STAND.holen(), s.vorrat(), kern::ton::gespielt()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adressen() {
        let z = |h: &str, p: u16, pf: &str| Ziel { host: h.into(), port: p, pfad: pf.into(), sicher: false };
        let sicher = |z: Ziel| Ziel { sicher: true, ..z };
        assert_eq!(ziel("http://a.b/x?y=1#z"), Ok(z("a.b", 80, "/x?y=1")));
        assert_eq!(ziel(" https://A.b:8000 "), Ok(sicher(z("A.b", 8000, "/"))));
        assert_eq!(ziel("http://a.b?x"), Ok(z("a.b", 80, "/?x")));
        for f in ["a.b/x", "ftp://a/b", "http://", "http://a b/", "http://a/\r\nX: y", "http://a:0/", "http://a:99999/", "http://u:p@a/"] {
            assert!(ziel(f).is_err(), "{f:?}");
        }
        let alt = z("a.b", 8000, "/radio/live?x=/1");
        assert_eq!(umleitung(&alt, "https://c.d/y"), Ok(sicher(z("c.d", 443, "/y"))));
        assert_eq!(umleitung(&sicher(alt.clone()), "//c.d/y"), Ok(sicher(z("c.d", 443, "/y"))));
        assert_eq!(umleitung(&sicher(alt.clone()), "/y"), Ok(sicher(z("a.b", 8000, "/y"))));
        assert_eq!(umleitung(&alt, "//c.d/y"), Ok(z("c.d", 80, "/y")));
        assert_eq!(umleitung(&alt, "/y"), Ok(z("a.b", 8000, "/y")));
        assert_eq!(umleitung(&alt, "y.mp3"), Ok(z("a.b", 8000, "/radio/y.mp3")));
        // Adresse in der Abfrage (Review Z72)
        assert_eq!(umleitung(&alt, "/play?u=http://x/y"), Ok(z("a.b", 8000, "/play?u=http://x/y")));
        assert_eq!(umleitung(&alt, "HTTP://c.d/y"), Ok(z("c.d", 80, "/y")));
        assert!(ziel(&format!("http://a/{}", "x".repeat(3000))).is_err());
    }

    /// Neu verbinden: nur wenn der Sender schon lief, erst sofort, dann mit
    /// wachsenden Pausen, nach fünf Versuchen Schluss (Review Z72).
    #[test]
    fn versuche() {
        assert_eq!(naechster_versuch(0, false), None, "nie gelaufen: gleich der Fehler");
        let mut n = 0;
        let mut pausen = Vec::new();
        // spielt jedes Mal nur kurz (z. B. eine Ansage von 3 s)
        while let Some((nr, p)) = naechster_versuch(n, true) {
            n = nr;
            pausen.push(p);
        }
        assert_eq!(pausen, [0, 200, 400, 800, 1600]);
        assert_eq!(naechster_versuch(2, false), Some((3, 400)), "nach einem Abriss auch ohne Ton weiter");
        assert_eq!([128, 32, 320].map(|k| vorlauf(k, false)), [64_384, 28_384, 136_384]);
        assert_eq!([128, 32, 16].map(|k| vorlauf(k, true)), [48_000, 12_000, 8192]);
        assert!(vorlauf(1000, false) < PUFFER_MAX && vorlauf(1000, true) < PUFFER_MAX);
    }

    #[test]
    fn senderlisten() {
        assert_eq!(aus_liste("#EXTM3U\r\n#EXTINF:-1,Radio\r\nhttp://a.b/x\r\nhttp://c/"), Some("http://a.b/x".into()));
        assert_eq!(aus_liste("[playlist]\nNumberOfEntries=1\nFile1=https://a.b/x?y=1\nTitle1=R"), Some("https://a.b/x?y=1".into()));
        assert_eq!(aus_liste("#EXTM3U\nmusik.mp3\n"), None);
        // Konfiguration: hin und zurück, Vorgaben nur ohne Eintrag
        assert_eq!(sender_lesen(None).len(), VORGABEN.len());
        assert!(VORGABEN.iter().all(|(_, u)| ziel(u).is_ok()));
        assert_eq!(sender_lesen(Some("")), vec![]);
        let s = vec![("A B".to_string(), "http://a.b/x?c=1".to_string())];
        assert_eq!(sender_lesen(Some(&crate::rss::feeds_text(&s))), s);
    }

    #[test]
    fn antwortkopf() {
        assert_eq!(kopf_lesen(b"HTTP/1.0 200 OK\r\nicy-metaint: 16"), None);
        let roh = b"ICY 200 OK\r\nicy-name: Radio \xC4\r\nIcy-MetaInt:16000\r\nContent-Type: Audio/MPEG\r\n\r\nABC";
        let (k, n) = kopf_lesen(roh).unwrap();
        assert_eq!(&roh[n..], b"ABC");
        assert_eq!(k, Kopf { status: 200, ort: None, typ: "audio/mpeg".into(), metaint: 16000, name: "Radio Ä".into(), kbit: 0, stuecke: false });
        assert_eq!(kopf_lesen(b"ICY 200 OK\r\nicy-br:192, 192\r\n\r\n").unwrap().0.kbit, 192);
        assert_eq!(kopf_lesen(b"ICY 200 OK\r\nicy-br: 99999999999999999999\r\n\r\n").unwrap().0.kbit, 0);
        let (k, _) = kopf_lesen(b"HTTP/1.1 302 Found\nLocation: http://x/y\nTransfer-Encoding: chunked\n\n").unwrap();
        assert_eq!((k.status, k.ort.as_deref(), k.stuecke), (302, Some("http://x/y"), true));
    }

    #[test]
    fn titel_aus_metadaten() {
        assert_eq!(titel_lesen(b"StreamTitle='Queen - Don't Stop Me Now';StreamUrl='';\0\0"), Some("Queen - Don't Stop Me Now".into()));
        assert_eq!(titel_lesen(b"StreamTitle='M\xFCller';\0"), Some("Müller".into()));
        assert_eq!(titel_lesen("StreamTitle='Zürich';".as_bytes()), Some("Zürich".into()));
        assert_eq!(titel_lesen(b"StreamTitle='';"), Some(String::new()));
        assert_eq!(titel_lesen(b"StreamUrl='x';"), None);
    }

    /// Strom mit Metadaten alle 10 Byte, in Häppchen jeder Grösse und auch
    /// in HTTP-Stücke zerlegt: übrig bleibt genau das Audio.
    #[test]
    fn filter_metadaten_und_stuecke() {
        let audio: Vec<u8> = (0..95u8).collect();
        let mut strom = Vec::new();
        for (i, b) in audio.chunks(10).enumerate() {
            strom.extend_from_slice(b);
            if b.len() == 10 {
                if i == 2 || i == 5 {
                    let mut m = format!("StreamTitle='Lied {i}';").into_bytes();
                    m.resize(m.len().next_multiple_of(16), 0);
                    strom.push((m.len() / 16) as u8);
                    strom.extend(m);
                } else {
                    strom.push(0);
                }
            }
        }
        let mut stuecke = Vec::new();
        for (i, b) in strom.chunks(37).enumerate() {
            // Länge gross und klein geschrieben, einmal mit Erweiterung
            let kopf = if i % 2 == 0 { format!("{:x}\r\n", b.len()) } else { format!("{:X};a=b\r\n", b.len()) };
            stuecke.extend(kopf.into_bytes());
            stuecke.extend_from_slice(b);
            stuecke.extend_from_slice(b"\r\n");
        }
        stuecke.extend_from_slice(b"0\r\n\r\n");
        for (roh, chunked) in [(&strom, false), (&stuecke, true)] {
            for happen in 1..60 {
                let mut f = Filter::neu(&Kopf { metaint: 10, stuecke: chunked, ..Default::default() });
                let (mut aus, mut titel) = (Vec::new(), Vec::new());
                for b in roh.chunks(happen) {
                    titel.extend(f.durch(b, &mut aus));
                }
                assert_eq!(aus, audio, "Häppchen {happen}, Stücke {chunked}");
                assert_eq!(titel.last().map(String::as_str), Some("Lied 5"));
                assert_eq!(f.zu_ende(), chunked);
            }
        }
    }
}
