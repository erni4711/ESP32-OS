//! Z72: Internetradio – MP3-Sender (Icecast/Shoutcast) über HTTP, Titel aus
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
//! Grenzen: nur MP3 (kein AAC, kein Ogg, kein HLS) und nur
//! unverschlüsselt: `https://` wird als `http://` versucht, was die meisten
//! Sender anbieten. Solange ein Dialog offen ist (Sender hinzufügen, entfernen),
//! füllt niemand den Ring – der Ton setzt nach 0,7 s aus und läuft danach
//! weiter. Ein Verbindungsaufbau blockiert höchstens 10 s je Adresse, so
//! lange wirkt „Stopp“ verzögert.

use crate::musik::{self, FH, FW, FX, FY, RW, RX, STREIFEN, Wandler, ZEILE_H};
use crate::ui::{self, Art, Bildlauf, Lage, Schrift, Zeichen};
use core::sync::atomic::Ordering::Relaxed;
use kern::netz;
use kern::sprache::t;
use kern::sys;
use std::net::SocketAddrV4;

/// Senderliste, darunter „+ Sender“ und der Papierkorb.
const LISTE: Lage = (8, 4, 224, 189);
const NEU: Lage = (8, 201, 172, 44);
const ENTFERNEN: Lage = (188, 201, 44, 44);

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

/// Höchstens so viele MP3-Bytes im Voraus (128 kbit/s: 12 s).
const PUFFER_MAX: usize = 192 * 1024;
/// So viel braucht der Decoder, um Frames sicher zu erkennen (nanomp3).
const DECODER_MIN: usize = 16 * 1024;
/// Im Gleichlauf genügen zwei ganze Frames (je höchstens 1441 Byte).
const GLEICHLAUF_MIN: usize = 4 * 1024;
/// So viele Bytes ohne einen einzigen MP3-Frame: kein MP3 (z. B. MP2, das
/// auch als `audio/mpeg` kommt).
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
const MAX_WEGE: u32 = 5;
/// Verbindungsversuche nacheinander, bevor das Radio aufgibt.
pub const MAX_VERSUCHE: u32 = 5;
/// Keine Daten so lange: Verbindung gilt als abgerissen (Hundertstel).
const STILL_FRIST: u32 = 1000;
/// Pause vor dem zweiten Versuch (Hundertstel), danach jedes Mal doppelt.
const PAUSE: u32 = 200;

/// Vor dem Start gepuffert: 3 s über dem, was der Decoder zurückhält (am
/// Board mit schwachem WLAN stockte es mit 1 s Reserve).
fn vorlauf(kbit: usize) -> usize {
    (kbit * 125 * 3 + DECODER_MIN).clamp(24 * 1024, PUFFER_MAX * 3 / 4)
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
}

/// URL zerlegen; `https://` gilt als `http://` (siehe Modulkopf).
pub fn ziel(url: &str) -> Result<Ziel, String> {
    let falsch = || t("Invalid address", "Ungültige Adresse").to_string();
    let url = url.trim();
    if url.len() > URL_MAX {
        return Err(falsch());
    }
    let (schema, rest) = url.split_once("://").ok_or_else(falsch)?;
    if !schema.eq_ignore_ascii_case("http") && !schema.eq_ignore_ascii_case("https") {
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
        None => (host, 80),
    };
    if host.is_empty() || !host.chars().all(|c| c.is_alphanumeric() || c == '.' || c == '-' || c == '_') {
        return Err(falsch());
    }
    let pfad = if pfad.starts_with('/') { pfad.to_string() } else { format!("/{pfad}") };
    Ok(Ziel { host: host.to_string(), port, pfad })
}

/// Umleitung: `Location` kann vollständig, `//host/…` oder nur ein Pfad sein.
pub fn umleitung(alt: &Ziel, ort: &str) -> Result<Ziel, String> {
    // nur am Anfang: `/play?u=http://…` ist ein Pfad
    let klein = ort.get(..8).unwrap_or(ort).to_ascii_lowercase();
    if klein.starts_with("http://") || klein.starts_with("https://") {
        ziel(ort)
    } else if let Some(rest) = ort.strip_prefix("//") {
        ziel(&format!("http://{rest}"))
    } else {
        let basis = if ort.starts_with('/') { "" } else { &alt.pfad[..alt.pfad.split('?').next().unwrap_or("").rfind('/').map_or(0, |i| i + 1)] };
        ziel(&format!("http://{}:{}{basis}{ort}", alt.host, alt.port))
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

/// Nimmt Stücke (chunked) und Metadaten aus dem Strom, übrig bleibt MP3.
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

    /// `ein` verarbeiten, MP3-Bytes an `aus` hängen; liefert den letzten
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
struct Leitung(u32);

impl Drop for Leitung {
    fn drop(&mut self) {
        let _ = netz::schliessen(self.0);
    }
}

fn verbinden(z: &Ziel) -> Result<Leitung, String> {
    let adressen = netz::aufloesen(&z.host, z.port).map_err(|_| format!("{} {}", t("Server not found:", "Server nicht gefunden:"), z.host))?;
    let mut fehler = 0;
    for a in adressen.into_iter().take(2) {
        match oeffnen(a) {
            Ok(l) => {
                // eigene Zeile je Kopfzeile; HTTP/1.0, damit der Server den
                // Strom am Stück schickt
                let port = if z.port == 80 { String::new() } else { format!(":{}", z.port) };
                let anfrage = format!("GET {} HTTP/1.0\r\nHost: {}{port}\r\nUser-Agent: ESP32-OS\r\nAccept: audio/mpeg, */*\r\nIcy-MetaData: 1\r\nConnection: close\r\n\r\n", z.pfad, z.host);
                match netz::senden(l.0, anfrage.as_bytes(), 0) {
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

struct Strom {
    leitung: Option<Leitung>,
    ziel: Ziel,
    wege: u32,
    /// Antwortkopf bzw. Senderliste, solange `filter` fehlt
    roh: Vec<u8>,
    liste: bool,
    filter: Option<Filter>,
    /// MP3-Bytes, davon verbraucht bis `ab`
    mp3: Vec<u8>,
    ab: usize,
    decoder: Box<nanomp3::Decoder>,
    pcm: Vec<i16>,
    wandler: Option<Wandler>,
    rate: u32,
    kbit: u32,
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
    /// ohne einen einzigen Frame verworfene Bytes (kein MP3?)
    muell: usize,
    letzte: u32,
    titel: Option<String>,
    name: String,
}

impl Strom {
    /// Verbindet und schickt die Anfrage (blockiert höchstens etwa 10 s je
    /// Adresse, `netz::verbinden`).
    #[inline(never)]
    fn neu(url: &str) -> Result<Box<Strom>, String> {
        let z = ziel(url)?;
        let leitung = verbinden(&z)?;
        Ok(Box::new(Strom {
            leitung: Some(leitung),
            ziel: z,
            wege: 0,
            roh: Vec::new(),
            liste: false,
            filter: None,
            mp3: Vec::with_capacity(PUFFER_MAX / 2),
            ab: 0,
            decoder: Box::new(nanomp3::Decoder::new()),
            pcm: vec![0; nanomp3::MAX_SAMPLES_PER_FRAME],
            wandler: None,
            rate: 0,
            kbit: 0,
            rest: Vec::new(),
            vorlauf: vorlauf(128),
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
        self.mp3.len() - self.ab
    }

    /// Weiter zu einer anderen Adresse (Umleitung, Senderliste).
    fn weiter(&mut self, z: Ziel) -> Result<(), String> {
        self.wege += 1;
        if self.wege > MAX_WEGE {
            // z. B. http → https → http …: nur verschlüsselt erreichbar
            return Err(t("Too many redirects (HTTPS only?)", "Zu viele Umleitungen (nur HTTPS?)").into());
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
            if let Some(s) = f.durch(b, &mut self.mp3) {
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
            return if self.roh.len() > KOPF_MAX { Err(t("Unknown answer from the server", "Unverständliche Antwort des Servers").into()) } else { Ok(()) };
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
                if k.typ.contains("mpegurl") || k.typ.contains("scpls") || pfad.ends_with(".m3u") || pfad.ends_with(".pls") {
                    self.roh = rest;
                    self.liste = true;
                    return Ok(());
                }
                let mp3 = k.typ.is_empty() || k.typ.contains("mpeg") || k.typ.contains("mp3") || k.typ.contains("octet-stream");
                if !mp3 {
                    let typ = k.typ.split(';').next().unwrap_or("").trim().to_string();
                    return Err(format!("{} ({typ})", t("Only MP3 stations", "Nur MP3-Sender")));
                }
                self.name = k.name.clone();
                if k.kbit > 0 {
                    self.vorlauf = vorlauf(k.kbit);
                }
                self.roh = Vec::new();
                self.filter = Some(Filter::neu(&k));
                self.annehmen(&rest)
            }
            s => Err(format!("{} (HTTP {s})", t("Station not available", "Sender nicht erreichbar"))),
        }
    }

    fn liste_fertig(&mut self) -> Result<(), String> {
        let text = latin_oder_utf8(&self.roh);
        // HLS (Stücke zu wenigen Sekunden) ist kein Strom
        let url = if text.contains("#EXT-X-") { None } else { aus_liste(&text) };
        match url {
            Some(u) => self.weiter(ziel(&u)?),
            None => Err(t("No MP3 station in this playlist", "Kein MP3-Sender in dieser Liste").into()),
        }
    }

    /// Einen Frame dekodieren; false = zu wenig Daten.
    fn dekodieren(&mut self) -> bool {
        let vorrat = self.vorrat();
        let offen = self.leitung.is_some();
        if vorrat == 0 || (offen && vorrat < if self.gleichlauf { GLEICHLAUF_MIN } else { DECODER_MIN }) {
            return false;
        }
        let bis = self.ab + vorrat.min(DECODER_MIN);
        let (n, r) = self.decoder.decode(&self.mp3[self.ab..bis], &mut self.pcm);
        // ohne Fortschritt (sollte nicht vorkommen) ein Byte weiter
        self.ab += n.max(1);
        self.gleichlauf = r.is_ok();
        match r {
            Ok(i) => {
                let k = usize::from(i.channels.num());
                if self.wandler.is_none() || self.rate != i.sample_rate {
                    self.wandler = Some(Wandler::neu(i.sample_rate));
                    self.rate = i.sample_rate;
                }
                self.kbit = i.bitrate;
                self.muell = 0;
                if let Some(w) = self.wandler.as_mut() {
                    w.einspeisen(&self.pcm[..i.samples_produced * k], k);
                }
            }
            // auch Frames, die der Decoder nicht kann (MP2) oder die kaputt
            // sind: kommt lange nichts Hörbares, ist es kein MP3-Sender
            Err(_) => self.muell += n.max(1),
        }
        // Verbrauchtes gesammelt wegräumen
        if self.ab > 32 * 1024 {
            self.mp3.drain(..self.ab);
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
            return if self.leitung.is_some() { Runde::Weiter } else { Runde::Ende };
        }
        if !self.laeuft {
            if self.vorrat() < self.vorlauf && self.leitung.is_some() {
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
                            return Runde::Fehler(t("No MP3 data from this station", "Keine MP3-Daten von diesem Sender").into());
                        }
                    }
                }
            }
            let k = kern::ton::schreiben(frames);
            if k > 0 && self.seit.is_none() {
                self.seit = Some(sys::zeitzaehler());
            }
            if k < frames.len() {
                self.rest.splice(0..0, frames[k..].iter().copied());
            }
        }
        if kern::ton::belegt() == 0 && self.rest.is_empty() {
            if self.leitung.is_none() && self.vorrat() == 0 {
                return Runde::Ende;
            }
            if self.leitung.is_some() {
                // Netz zu langsam: neu puffern statt stottern
                self.laeuft = false;
            }
        }
        Runde::Weiter
    }

    /// Gepufferte Sekunden (MP3 und fertige Frames).
    fn sekunden(&self) -> u32 {
        let mp3 = if self.kbit > 0 { self.vorrat() as u32 / (self.kbit * 125) } else { 0 };
        mp3 + kern::ton::belegt() as u32 / kern::ton::RATE
    }
}

// --------------------------------------------------------------- Programm

#[derive(Default)]
struct Zustand {
    sender: Vec<(String, String)>,
    /// gewählter Sender
    aktuell: Option<usize>,
    strom: Option<Box<Strom>>,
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
            None if self.warten.is_some() && wlan_fehlt() => (t("Waiting for Wi-Fi ...", "Warte auf WLAN ...").into(), "wartet", None),
            _ if self.versuche > 0 => (format!("{} ({}/{MAX_VERSUCHE})", t("Reconnecting ...", "Verbinde neu ..."), self.versuche), "verbindet", None),
            _ => (t("Connecting ...", "Verbinde ...").into(), "verbindet", None),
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
        (true, 1) => t("1 station", "1 Sender").to_string(),
        (true, n) => format!("{n} {}", t("stations", "Sender")),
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

fn zeichnen(z: &mut Zustand) {
    zeichnen_teil(z, true);
}

/// `alles` false: nur die Liste malen (Bildlauf); die Knöpfe entstehen neu.
fn zeichnen_teil(z: &mut Zustand, alles: bool) {
    sys::neuzeichnen(1);
    if alles {
        sys::fenster_fuellend((FX, FY, FW, FH), 0xF4F4F4, "Radio");
        ui::seite();
    } else {
        sys::malbereich(Some(LISTE));
    }
    let namen: Vec<String> = z.sender.iter().map(|s| crate::rss::darstellbar(&s.0)).collect();
    let was = match (z.an, &z.fehler) {
        (true, _) => Zeichen::Lautsprecher,
        (_, Some(_)) => Zeichen::Warnung,
        _ => Zeichen::Stopp,
    };
    musik::liste_zeichnen(LISTE, &z.lauf, namen.len(), &|i| (namen[i].clone(), String::new()), z.aktuell.map(|i| (i, was)));
    musik::liste_ziele(LISTE, &z.lauf, namen.len(), K_SENDER);
    if namen.is_empty() {
        let (x, y, w, h) = LISTE;
        sys::malen(|m| ui::z_zeichen(m, x + w / 2, y + h / 2, 30, Zeichen::Funk, ui::farben().text3));
    }
    // ohne Sender ist Hinzufügen das Einzige, was man hier will
    let neu = match namen.len() {
        0 => Art::Haupt,
        MAX_SENDER.. => Art::Aus,
        _ => Art::Normal,
    };
    ui::knopf_mit(K_NEU, NEU, neu, Some(Zeichen::Plus), t("Station", "Sender"));
    ui::knopf_mit(K_ENTFERNEN, ENTFERNEN, if z.aktuell.is_some() { Art::Normal } else { Art::Aus }, Some(Zeichen::Papierkorb), "");
    sys::malen(|m| z.klang.malen(m, musik::MITTE));
    tasten_zeichnen(z);
    if alles {
        z.laut.zeigen(true);
        z.gezeigt = Default::default();
        anzeige_zeichnen(z, false);
    }
    sys::malbereich(None);
    sys::neuzeichnen(2);
}

fn tasten_zeichnen(z: &Zustand) {
    musik::tasten([K_VORIGER, K_SPIELEN, K_NAECHSTER], if z.an { Zeichen::Stopp } else { Zeichen::Start }, !z.sender.is_empty() || z.an);
}

fn stoppen(z: &mut Zustand) {
    z.strom = None;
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
            _ if wlan_fehlt() => t("No Wi-Fi (Settings > Wi-Fi)", "Kein WLAN (Einstellungen > WLAN)").into(),
            Some(g) => g,
            None => t("Connection lost", "Verbindung verloren").into(),
        });
    }
}

/// Verbindung zum gewählten Sender aufbauen.
fn verbinden_mit(z: &mut Zustand) {
    let Some((_, url)) = z.aktuell.and_then(|i| z.sender.get(i)).cloned() else { return };
    z.warten = None;
    // „Verbinde ...“ zeigen, bevor der Aufruf blockiert
    zeichnen(z);
    match Strom::neu(&url) {
        Ok(s) => z.strom = Some(s),
        Err(e) => gescheitert(z, Some(e)),
    }
}

fn starten(z: &mut Zustand, i: usize) {
    stoppen(z);
    z.fehler = None;
    z.aktuell = Some(i);
    z.lauf.zeigen_frei(i as i32, ZEILE_H, z.sender.len() as i32 * ZEILE_H, musik::liste_sicht(LISTE));
    if !kern::ton::belegen() {
        z.fehler = Some(t("Sound is in use by another program", "Ton ist von anderem Programm belegt").into());
        return;
    }
    z.an = true;
    verbinden_mit(z);
}

fn speichern(z: &Zustand) {
    crate::konfig::radio_setzen(&crate::rss::feeds_text(&z.sender));
}

fn neu(z: &mut Zustand) {
    let Some(url) = crate::dateimanager::name_dialog(t("Station address (MP3 stream or .m3u)", "Sender-Adresse (MP3-Strom oder .m3u)"), "http://") else { return };
    let url = url.trim();
    let url = if url.contains("://") { url.to_string() } else { format!("http://{url}") };
    if let Err(e) = ziel(&url) {
        z.fehler = Some(e);
        return;
    }
    let vorgabe = crate::rss::name_aus_url(&url);
    let Some(name) = crate::dateimanager::name_dialog(t("Name of the station", "Name des Senders"), &vorgabe) else { return };
    let name = name.replace([';', '='], " ").trim().to_string();
    if name.is_empty() {
        return;
    }
    z.sender.push((name, url));
    speichern(z);
    let i = z.sender.len() - 1;
    starten(z, i);
}

fn entfernen(z: &mut Zustand) {
    let Some(i) = z.aktuell.filter(|&i| i < z.sender.len()) else { return };
    let (x, y) = kern::kern_abschnitt(|| ui::knopf_mitte("radio", K_ENTFERNEN)).unwrap_or((FX + 5 + ENTFERNEN.0, FY + ENTFERNEN.1));
    if kolibri::dialog::kontextmenue(x, y, &[t("Remove station", "Sender entfernen"), t("Cancel", "Abbrechen")]) != Some(0) {
        return;
    }
    stoppen(z);
    z.sender.remove(i);
    z.aktuell = None;
    z.fehler = None;
    z.lauf.setzen(z.lauf.oben, z.sender.len() as i32 * ZEILE_H, musik::liste_sicht(LISTE));
    speichern(z);
}

fn lautstaerke() -> f32 {
    let v = f32::from(crate::konfig::LAUTSTAERKE.load(Relaxed).min(10)) / 10.0;
    v * v
}

/// Programm „radio“.
pub fn programm() {
    let mut z = Zustand { sender: sender_lesen(crate::konfig::radio().as_deref()), ..Default::default() };
    sys::debug_text(&format!("Radio: {} Sender", z.sender.len()));
    // Rad/Wischen (Ereignis 6) blättert die Senderliste
    // Finger nur, solange das Fenster vorn ist (Lautstärke, siehe musik.rs)
    sys::maske(0x8000_0027);
    let mut frames = Vec::with_capacity(kern::ton::FRAMES);
    let mut log = 0u32;
    loop {
        // Finger auf dem Regler: auch ohne Ereignis nachsehen (Loslassen)
        let e = match (z.an || z.klang.sichtbar(), z.laut.aktiv()) {
            (true, _) => sys::warte_ereignis_max(2),
            (_, true) => sys::warte_ereignis_max(5),
            _ => sys::warte_ereignis(),
        };
        match e {
            1 => zeichnen(&mut z),
            2 => while sys::taste() & 0xFF != 1 {},
            3 => {
                let id = sys::knopf_id() >> 8;
                let n = z.sender.len();
                match id {
                    1 => {
                        stoppen(&mut z);
                        return;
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
                    K_NEU if n < MAX_SENDER => neu(&mut z),
                    K_ENTFERNEN => entfernen(&mut z),
                    k if k >= K_SENDER && ((k - K_SENDER) as usize) < n => starten(&mut z, (k - K_SENDER) as usize),
                    _ => {}
                }
                zeichnen(&mut z);
            }
            6 => {
                let s = sys::rollen().1;
                if s != 0 && z.lauf.schieben(s, z.sender.len() as i32 * ZEILE_H, musik::liste_sicht(LISTE)) {
                    zeichnen_teil(&mut z, false);
                }
            }
            _ => {}
        }
        z.laut.schritt();
        let spielt = z.an && z.strom.as_ref().is_some_and(|s| s.seit.is_some());
        let mut klang = core::mem::take(&mut z.klang);
        musik::klang_schritt(&mut klang, spielt, || tasten_zeichnen(&z));
        z.klang = klang;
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
        let Some(s) = z.strom.as_mut() else { continue };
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
        let z = |h: &str, p: u16, pf: &str| Ziel { host: h.into(), port: p, pfad: pf.into() };
        assert_eq!(ziel("http://a.b/x?y=1#z"), Ok(z("a.b", 80, "/x?y=1")));
        assert_eq!(ziel(" https://A.b:8000 "), Ok(z("A.b", 8000, "/")));
        assert_eq!(ziel("http://a.b?x"), Ok(z("a.b", 80, "/?x")));
        for f in ["a.b/x", "ftp://a/b", "http://", "http://a b/", "http://a/\r\nX: y", "http://a:0/", "http://a:99999/", "http://u:p@a/"] {
            assert!(ziel(f).is_err(), "{f:?}");
        }
        let alt = z("a.b", 8000, "/radio/live?x=/1");
        assert_eq!(umleitung(&alt, "https://c.d/y"), Ok(z("c.d", 80, "/y")));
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
        assert_eq!((vorlauf(128), vorlauf(32), vorlauf(320)), (64_384, 28_384, 136_384));
        assert!(vorlauf(1000) < PUFFER_MAX);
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
