//! Z78: Einstellungen, Termine, Lesezeichen, eigene Dateien und Spielstände auf die SD-Karte
//! sichern und von dort zurückholen (Einstellungen → Speicher, dazu in der
//! Ersteinrichtung).
//!
//! Eine einzige Datei, `ESP32-OS/Sicherung/einstellungen.esb`; die vorige
//! Fassung bleibt als `.alt` liegen:
//!
//! ```text
//! ESP32OS-SICHERUNG 1 <Zeit UTC> <Dateien> <Byte>\n
//! DATEI <Länge> <Name>\n<Inhalt>\n<CRC-32>\n      (je Datei)
//! ENDE <CRC über alle DATEI-Zeilen und Inhalte> <CRC über Kopf und die davor>\n
//! ```
//!
//! Nicht gesichert: WLAN-Passwörter (liegen gar nicht in `/sys`), die PIN,
//! Cookies und der Verlauf des Browsers – die Karte lässt sich an jedem PC
//! lesen. Beim Zurückholen wird zuerst die ganze Datei geprüft und erst
//! danach etwas geschrieben; nur bekannte Namen werden angenommen, die PIN
//! des Geräts bleibt.

use crate::konfig;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use kern::datei;
use kern::sprache::t;
use kern::sys;
use kolibri::libini;

pub const ORDNER: &str = "/sd0/1/ESP32-OS/Sicherung";
pub const DATEI: &str = "/sd0/1/ESP32-OS/Sicherung/einstellungen.esb";
const KOPF: &str = "ESP32OS-SICHERUNG 1 ";
const INI: &str = "settings/esp32os.ini";
/// Einzelne Dateien (relativ zu `/sys`, Kleinschreibung).
const EINZELN: [&str; 5] = ["settings/termine.txt", "settings/wlankarte.txt", "settings/wallpaper.rgb", "netsurf/lesezeichen", "welt.bin"];
/// Ordner mit Spielständen, Notizen und eigenen Dateien und die erlaubten
/// Endungen (leer = alle). Was der Browser geladen hat, bleibt draussen.
const ORDNER_MIT: [(&str, &[&str]); 9] = [
    ("doom/saves", &[]),
    ("quake/id1", &["sav", "cfg"]),
    (NOTIZEN, &["txt"]),
    ("settings", &[crate::spielstand::ENDUNG]),
    (EIGENE[0], &[]),
    (EIGENE[1], &[]),
    (EIGENE[2], &[]),
    (EIGENE[3], &[]),
    (EIGENE[4], &[]),
];
/// Eigene Dateien im internen Speicher.
const EIGENE: [&str; 5] = ["Zeichnungen", "Screenshots", "Fotos", "Dokumente", "Musik"];
/// Notizen im internen Speicher (die auf der Karte sind schon dort).
const NOTIZEN: &str = "Notizen";
/// Spielstand von Pudding-Panik (gibt die Firmware): Er liegt nicht als Datei
/// da. Zurückgeholt wird er als [`PUDDING_DATEI`], das Spiel übernimmt sie
/// beim nächsten Start.
pub static PUDDING: std::sync::OnceLock<fn() -> Option<Vec<u8>>> = std::sync::OnceLock::new();
pub const PUDDING_DATEI: &str = "settings/pudding.partie";
/// Schlüssel, die am Gerät bleiben (nicht gesichert, nicht überschrieben).
const LOKAL: [&str; 6] = ["pin", "clock", "setup", "running", "update", "ota_password"];
const MAX_DATEI: u64 = 4 << 20;
const MAX_ZAHL: usize = 500;
/// Grösste Einstellungsdatei (libini nimmt höchstens 256 KB).
const MAX_INI: u64 = 256 * 1024;
const BLOCK: usize = 32 * 1024;

/// Automatisch sichern (Einstellungen → Speicher).
pub static AUTOMATISCH: AtomicBool = AtomicBool::new(false);
/// Das letzte automatische Sichern ging nicht (Meldung nur einmal).
static GESCHEITERT: AtomicBool = AtomicBool::new(false);
/// Nächster Versuch (Sekunden seit dem Start; 0 = noch nicht festgelegt).
static NAECHSTER: AtomicU32 = AtomicU32::new(0);
/// Erster Versuch nach dem Start, danach Abstand (Sekunden).
const ERSTER: u32 = 5 * 60;
const ABSTAND: u32 = 6 * 3600;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fehler {
    KeineKarte,
    KeineSicherung,
    Beschaedigt,
    Lesen,
    Schreiben,
    KeinPlatz,
    Laeuft,
}

impl Fehler {
    pub fn text(self) -> &'static str {
        match self {
            Fehler::KeineKarte => t("No SD card", "Keine SD-Karte"),
            Fehler::KeineSicherung => t("No backup on the SD card", "Keine Sicherung auf der SD-Karte"),
            Fehler::Beschaedigt => t("The backup is damaged", "Die Sicherung ist beschädigt"),
            Fehler::Lesen => t("Could not read a file", "Eine Datei ist nicht lesbar"),
            Fehler::Schreiben => t("Could not write (storage full?)", "Schreiben fehlgeschlagen (Speicher voll?)"),
            Fehler::KeinPlatz => t("Not enough free internal storage", "Zu wenig freier interner Speicher"),
            Fehler::Laeuft => t("A backup is already running", "Es läuft schon eine Sicherung"),
        }
    }
}

/// Angaben zu einer Sicherung.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Info {
    /// Zeitpunkt (UTC, Sekunden; 0 = Uhr war nicht gestellt)
    pub zeit: i64,
    pub dateien: usize,
    pub bytes: u64,
    /// Prüfsumme des Inhalts (ohne Zeitpunkt)
    pub stand: u32,
}

/// Nur eine Sicherung bzw. ein Zurückholen zur gleichen Zeit („Automatisch“
/// und „Jetzt sichern“). Enthält das Programm, das arbeitet; endet es ohne
/// aufzuräumen (zwangsweise, Speicher voll), übernimmt das nächste.
static BESETZT: AtomicU32 = AtomicU32::new(0);

struct Allein;

impl Allein {
    fn neu() -> Result<Allein, Fehler> {
        let ich = kern::eigene_pid().unwrap_or(u32::MAX);
        let wer = match BESETZT.compare_exchange(0, ich, Relaxed, Relaxed) {
            Ok(_) => return Ok(Allein),
            Err(w) => w,
        };
        let lebt = wer == u32::MAX || kern::liste().iter().any(|p| p.pid == wer && !p.endet);
        if !lebt && BESETZT.compare_exchange(wer, ich, Relaxed, Relaxed).is_ok() {
            return Ok(Allein);
        }
        Err(Fehler::Laeuft)
    }
}

impl Drop for Allein {
    fn drop(&mut self) {
        BESETZT.store(0, Relaxed);
    }
}

/// CRC-32 (IEEE), fortlaufend; Anfang und Ende mit `!`.
#[derive(Clone, Copy)]
pub(crate) struct Crc(u32);

impl Crc {
    pub(crate) fn neu() -> Crc {
        Crc(!0)
    }
    pub(crate) fn dazu(&mut self, d: &[u8]) {
        for &b in d {
            self.0 ^= u32::from(b);
            for _ in 0..8 {
                self.0 = if self.0 & 1 != 0 { 0xEDB8_8320 ^ (self.0 >> 1) } else { self.0 >> 1 };
            }
        }
    }
    pub(crate) fn wert(self) -> u32 {
        !self.0
    }
}

enum Inhalt {
    Text(Vec<u8>),
    Datei(u64),
}

struct Quelle {
    name: String,
    inhalt: Inhalt,
}

impl Quelle {
    fn laenge(&self) -> u64 {
        match &self.inhalt {
            Inhalt::Text(d) => d.len() as u64,
            Inhalt::Datei(n) => *n,
        }
    }
}

fn groesse(pfad: &str) -> Option<u64> {
    let mut b = [0u8; 40];
    (datei::info(pfad, &mut b) == datei::OK && b[0] & 0x10 == 0).then(|| u64::from_le_bytes([b[32], b[33], b[34], b[35], b[36], b[37], b[38], b[39]]))
}

/// Genau `buf.len()` Bytes ab `offset`.
fn genau_lesen(pfad: &str, offset: u64, buf: &mut [u8]) -> bool {
    let (c, n) = datei::lesen(pfad, offset, buf);
    (c == datei::OK || c == datei::EOF) && n as usize == buf.len()
}

fn schluessel(zeile: &str) -> &str {
    zeile.split('=').next().unwrap_or("").trim()
}

fn ist_lokal(zeile: &str) -> bool {
    LOKAL.iter().any(|l| schluessel(zeile).eq_ignore_ascii_case(l))
}

/// So lang (Byte) darf der Name einer Datei sein: In [`Leser::zeile`] passen
/// 200, mit dem Ordner und der Länge davor.
const MAX_NAME: usize = 160;

/// Darf eine Sicherung diese Datei zurückschreiben?
fn erlaubt(name: &str) -> bool {
    let n = name.to_lowercase();
    n == INI
        || EINZELN.contains(&n.as_str())
        || ORDNER_MIT.iter().any(|(o, endungen)| {
            n.strip_prefix(o.to_lowercase().as_str()).and_then(|r| r.strip_prefix('/')).is_some_and(|r| {
                !r.is_empty()
                    && r.len() <= MAX_NAME
                    && !r.starts_with('.')
                    // Zwischenfassungen eines abgebrochenen Speicherns
                    && ![".neu", ".alt", ".bak"].iter().any(|e| r.ends_with(e))
                    && !r.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
                    && !r.chars().any(char::is_control)
                    && (endungen.is_empty() || r.rsplit_once('.').is_some_and(|(_, e)| endungen.contains(&e)))
            })
        })
}

/// Alles, was in die Sicherung gehört, und wie viele Dateien zu gross oder
/// zu viele sind. Fehler, wenn etwas da ist, sich aber nicht lesen lässt: Eine
/// unvollständige Sicherung verdrängte sonst eine gute.
fn quellen() -> Result<(Vec<Quelle>, usize), Fehler> {
    let _ = konfig::sichern();
    let text = libini::inhalt(konfig::DATEI).ok_or(Fehler::Lesen)?;
    let mut s = String::new();
    for z in text.lines().filter(|z| !ist_lokal(z)) {
        s.push_str(z);
        s.push_str("\r\n");
    }
    let mut v = vec![Quelle { name: INI.into(), inhalt: Inhalt::Text(s.into_bytes()) }];
    // (liegt die Datei noch da, ist sie neuer: eben zurückgeholt. Immer an
    // derselben Stelle, sonst gälte die Sicherung als geändert)
    let pudding = groesse(&format!("/sys/{PUDDING_DATEI}")).map(Inhalt::Datei).or_else(|| Some(Inhalt::Text(PUDDING.get()?()?)));
    if let Some(inhalt) = pudding {
        v.push(Quelle { name: PUDDING_DATEI.into(), inhalt });
    }
    let mut ausgelassen = 0;
    let mut dazu = |name: String, n: u64| {
        // (jede nur einmal; die Einstellungen sind schon da, ohne PIN)
        if !erlaubt(&name) || v.iter().any(|q| q.name.eq_ignore_ascii_case(&name)) {
            ausgelassen += usize::from(name.len() > MAX_NAME);
            return;
        }
        if n <= MAX_DATEI && v.len() < MAX_ZAHL {
            v.push(Quelle { name, inhalt: Inhalt::Datei(n) });
        } else {
            ausgelassen += 1;
        }
    };
    for name in EINZELN {
        if let Some(n) = groesse(&format!("/sys/{name}")) {
            dazu(name.into(), n);
        }
    }
    for (o, _) in ORDNER_MIT {
        let da = match crate::dateimanager::lesen(&format!("/sys/{o}")) {
            Ok(d) => d,
            Err(datei::NICHT_GEFUNDEN) => Vec::new(),
            Err(_) => return Err(Fehler::Lesen),
        };
        for e in da {
            if !e.ordner {
                dazu(format!("{o}/{}", e.name), e.groesse);
            }
        }
    }
    Ok((v, ausgelassen))
}

/// Datei blockweise schreiben (`datei::schreiben` öffnet sie jedes Mal neu).
struct Schreiber<'a> {
    pfad: &'a str,
    pos: u64,
    puffer: Vec<u8>,
}

impl Schreiber<'_> {
    fn neu(pfad: &str) -> Result<Schreiber<'_>, Fehler> {
        let _ = datei::loeschen(pfad);
        if datei::erstellen(pfad, &[]).0 != datei::OK {
            return Err(Fehler::Schreiben);
        }
        Ok(Schreiber { pfad, pos: 0, puffer: Vec::with_capacity(BLOCK) })
    }
    fn dazu(&mut self, mut d: &[u8]) -> Result<(), Fehler> {
        while !d.is_empty() {
            let n = d.len().min(BLOCK - self.puffer.len());
            self.puffer.extend_from_slice(&d[..n]);
            d = &d[n..];
            if self.puffer.len() == BLOCK {
                self.leeren()?;
            }
        }
        Ok(())
    }
    fn leeren(&mut self) -> Result<(), Fehler> {
        if !self.puffer.is_empty() {
            let (c, n) = datei::schreiben(self.pfad, self.pos, &self.puffer);
            if c != datei::OK || n as usize != self.puffer.len() {
                return Err(Fehler::Schreiben);
            }
            self.pos += self.puffer.len() as u64;
            self.puffer.clear();
        }
        Ok(())
    }
}

/// Alle Quellen durchgehen: Prüfsumme des Inhalts, mit `ziel` auch schreiben.
fn durchgehen(q: &[Quelle], mut ziel: Option<&mut Schreiber>) -> Result<u32, Fehler> {
    let mut stand = Crc::neu();
    let mut b = vec![0u8; BLOCK];
    for q in q {
        let kopf = format!("DATEI {} {}\n", q.laenge(), q.name);
        let mut eigen = Crc::neu();
        stand.dazu(kopf.as_bytes());
        if let Some(z) = &mut ziel {
            z.dazu(kopf.as_bytes())?;
        }
        let mut block = |d: &[u8]| {
            stand.dazu(d);
            eigen.dazu(d);
            ziel.as_mut().map_or(Ok(()), |z| z.dazu(d))
        };
        match &q.inhalt {
            Inhalt::Text(d) => block(d)?,
            Inhalt::Datei(n) => {
                let pfad = format!("/sys/{}", q.name);
                let mut pos = 0;
                while pos < *n {
                    let k = (*n - pos).min(BLOCK as u64) as usize;
                    if !genau_lesen(&pfad, pos, &mut b[..k]) {
                        return Err(Fehler::Lesen);
                    }
                    block(&b[..k])?;
                    pos += k as u64;
                }
            }
        }
        if let Some(z) = &mut ziel {
            z.dazu(format!("\n{:08x}\n", eigen.wert()).as_bytes())?;
        }
    }
    Ok(stand.wert())
}

pub(crate) fn karte_da() -> bool {
    datei::einhaengungen().iter().any(|(p, _)| p == "sd0/1")
}

/// Jetzt sichern. Schreibt nach `.neu`, prüft die Datei durch Zurücklesen und
/// tauscht sie dann aus; die vorige bleibt als `.alt`. Dazu die Zahl der
/// ausgelassenen Dateien (zu gross, zu viele).
pub fn sichern() -> Result<(Info, usize), Fehler> {
    if !karte_da() {
        return Err(Fehler::KeineKarte);
    }
    let _allein = Allein::neu()?;
    crate::dateimanager::ordner_pfad_anlegen(ORDNER).map_err(|_| Fehler::Schreiben)?;
    let (q, ausgelassen) = quellen()?;
    let zeit = kern::zeit::unix();
    let zeit = if zeit >= konfig::UHR_GUELTIG_AB { zeit } else { 0 };
    let bytes = q.iter().map(Quelle::laenge).sum();
    let neu = format!("{DATEI}.neu");
    let kopf = format!("{KOPF}{zeit} {} {bytes}\n", q.len());
    let mut z = Schreiber::neu(&neu)?;
    let geschrieben = z.dazu(kopf.as_bytes()).and_then(|()| {
        let stand = durchgehen(&q, Some(&mut z))?;
        z.dazu(ende_zeile(&kopf, stand).as_bytes())?;
        z.leeren()?;
        Ok(Info { zeit, dateien: q.len(), bytes, stand })
    });
    let info = match geschrieben {
        Ok(i) if pruefen(&neu, |_, _, _| Ok(())) == Ok(i) => i,
        r => {
            let _ = datei::loeschen(&neu);
            return Err(r.err().unwrap_or(Fehler::Schreiben));
        }
    };
    let alt = format!("{DATEI}.alt");
    let name = |p: &str| p.rsplit('/').next().unwrap_or(p).to_string();
    if groesse(DATEI).is_some() {
        // Die bisherige rückt nur nach, wenn sie heil ist und nicht ärmer als
        // die `.alt` (z. B. nach dem Verlust der Spielstände; nach 30 Tagen
        // zählt das nicht mehr)
        let bisher = pruefen(DATEI, |_, _, _| Ok(())).ok();
        let vorige = pruefen(&alt, |_, _, _| Ok(())).ok();
        let nachruecken = match (bisher, vorige) {
            (None, _) => false,
            (Some(b), Some(v)) => b.dateien >= v.dateien || (b.zeit - v.zeit).abs() > 30 * 86_400,
            (Some(_), None) => true,
        };
        if nachruecken {
            let _ = datei::loeschen(&alt);
        }
        let weg = if nachruecken { datei::umbenennen(DATEI, &name(&alt)) } else { datei::loeschen(DATEI) };
        if weg != datei::OK {
            return Err(Fehler::Schreiben);
        }
    }
    if datei::umbenennen(&neu, &name(DATEI)) != datei::OK {
        return Err(Fehler::Schreiben);
    }
    Ok((info, ausgelassen))
}

fn ende_zeile(kopf: &str, stand: u32) -> String {
    let mut c = Crc::neu();
    c.dazu(kopf.as_bytes());
    c.dazu(&stand.to_le_bytes());
    format!("ENDE {stand:08x} {:08x}\n", c.wert())
}

/// Liest die Sicherung vorwärts.
struct Leser<'a> {
    pfad: &'a str,
    pos: u64,
    ende: u64,
}

impl Leser<'_> {
    /// Zeile bis `\n` (höchstens 200 Zeichen), ohne den Umbruch.
    fn zeile(&mut self) -> Result<String, Fehler> {
        let mut b = [0u8; 200];
        let n = (self.ende - self.pos).min(200) as usize;
        if n == 0 || !genau_lesen(self.pfad, self.pos, &mut b[..n]) {
            return Err(Fehler::Beschaedigt);
        }
        let l = b[..n].iter().position(|&c| c == b'\n').ok_or(Fehler::Beschaedigt)?;
        self.pos += l as u64 + 1;
        String::from_utf8(b[..l].to_vec()).map_err(|_| Fehler::Beschaedigt)
    }
}

fn kopf_lesen(l: &mut Leser) -> Result<(String, i64, usize, u64), Fehler> {
    let kopf = l.zeile()?;
    let mut f = kopf.strip_prefix(KOPF).ok_or(Fehler::Beschaedigt)?.split(' ');
    let mut wort = || f.next().ok_or(Fehler::Beschaedigt);
    let falsch = |_| Fehler::Beschaedigt;
    let zeit = wort()?.parse().map_err(falsch)?;
    let zahl: usize = wort()?.parse().map_err(falsch)?;
    let bytes = wort()?.parse().map_err(falsch)?;
    if zahl > MAX_ZAHL {
        return Err(Fehler::Beschaedigt);
    }
    Ok((format!("{kopf}\n"), zeit, zahl, bytes))
}

/// Sicherung ganz lesen und prüfen; `je(name, offset, länge)` für jede Datei,
/// deren Prüfsumme stimmt.
fn pruefen(pfad: &str, mut je: impl FnMut(&str, u64, u64) -> Result<(), Fehler>) -> Result<Info, Fehler> {
    let ende = groesse(pfad).ok_or(Fehler::KeineSicherung)?;
    let mut l = Leser { pfad, pos: 0, ende };
    let (kopf, zeit, dateien, bytes) = kopf_lesen(&mut l)?;
    let mut stand = Crc::neu();
    let mut b = vec![0u8; BLOCK];
    let mut summe = 0u64;
    for _ in 0..dateien {
        let z = l.zeile()?;
        let (laenge, name) = z.strip_prefix("DATEI ").and_then(|r| r.split_once(' ')).ok_or(Fehler::Beschaedigt)?;
        let laenge: u64 = laenge.parse().map_err(|_| Fehler::Beschaedigt)?;
        let hoechstens = if name.eq_ignore_ascii_case(INI) { MAX_INI } else { MAX_DATEI };
        if laenge > hoechstens || !erlaubt(name) || l.pos + laenge > ende {
            return Err(Fehler::Beschaedigt);
        }
        stand.dazu(z.as_bytes());
        stand.dazu(b"\n");
        let mut eigen = Crc::neu();
        let ab = l.pos;
        while l.pos < ab + laenge {
            let k = (ab + laenge - l.pos).min(BLOCK as u64) as usize;
            if !genau_lesen(pfad, l.pos, &mut b[..k]) {
                return Err(Fehler::Lesen);
            }
            stand.dazu(&b[..k]);
            eigen.dazu(&b[..k]);
            l.pos += k as u64;
        }
        if !l.zeile()?.is_empty() || l.zeile()? != format!("{:08x}", eigen.wert()) {
            return Err(Fehler::Beschaedigt);
        }
        summe += laenge;
        je(name, ab, laenge)?;
    }
    let stand = stand.wert();
    let schluss = l.zeile()?;
    if summe != bytes || format!("{schluss}\n") != ende_zeile(&kopf, stand) || l.pos != ende {
        return Err(Fehler::Beschaedigt);
    }
    Ok(Info { zeit, dateien, bytes, stand })
}

/// Gibt es eine Sicherung? Nur der Kopf (schnell); `stand` ist hier 0.
pub fn info() -> Option<Info> {
    [DATEI.to_string(), format!("{DATEI}.alt")].iter().find_map(|p| {
        let mut l = Leser { pfad: p, pos: 0, ende: groesse(p)? };
        let (_, zeit, dateien, bytes) = kopf_lesen(&mut l).ok()?;
        Some(Info { zeit, dateien, bytes, stand: 0 })
    })
}

/// Einstellungen aus der Sicherung, aber mit den Schlüsseln, die am Gerät
/// bleiben (PIN, Uhr), aus `jetzt`; die Ersteinrichtung gilt als erledigt.
/// Mit einer PIN bleibt auch der Sperrbildschirm, wie er am Gerät ist.
fn zusammenfuehren(sicherung: &str, jetzt: &str) -> Option<String> {
    let mut aus = String::new();
    let mut drin = false;
    let mit_pin = jetzt.lines().any(|z| schluessel(z).eq_ignore_ascii_case("pin") && z.split_once('=').is_some_and(|(_, w)| !w.trim().trim_start_matches('0').is_empty()));
    let ist_lokal = |z: &str| ist_lokal(z) || mit_pin && schluessel(z).eq_ignore_ascii_case("lock");
    for z in sicherung.lines().filter(|z| !ist_lokal(z)) {
        aus.push_str(z);
        aus.push_str("\r\n");
        if !drin && z.trim().eq_ignore_ascii_case("[system]") {
            drin = true;
            for l in jetzt.lines().filter(|l| ist_lokal(l) && !schluessel(l).eq_ignore_ascii_case("setup")) {
                aus.push_str(l.trim());
                aus.push_str("\r\n");
            }
            aus.push_str("setup=1\r\n");
        }
    }
    drin.then_some(aus)
}

fn stueck(pfad: &str, ab: u64, laenge: u64) -> Result<String, Fehler> {
    let mut d = vec![0u8; laenge as usize];
    if !genau_lesen(pfad, ab, &mut d) {
        return Err(Fehler::Lesen);
    }
    String::from_utf8(d).map_err(|_| Fehler::Beschaedigt)
}

/// Wohin die Datei `name` zurückkommt: Notizen dorthin, wo die App neue
/// anlegt (auf die Karte, wenn es dort einen Ordner dafür gibt).
fn ziel_von(name: &str) -> String {
    let karte = "/sd0/1/ESP32-OS/";
    if in_ordner(name, NOTIZEN) && crate::dateimanager::art(&format!("{karte}Notizen")) == Some(true) { format!("{karte}{name}") } else { format!("/sys/{name}") }
}

/// Liegt die Datei im Ordner `o`?
fn in_ordner(name: &str, o: &str) -> bool {
    name.strip_prefix(o).is_some_and(|r| r.starts_with('/'))
}

fn ist_eigen(name: &str) -> bool {
    EIGENE.iter().any(|o| in_ordner(name, o))
}

/// Eine Datei zurückschreiben: nach `.neu`, gegenlesen, austauschen.
fn datei_zurueck(pfad: &str, name: &str, ab: u64, laenge: u64) -> Result<(), Fehler> {
    let ziel = ziel_von(name);
    let ordner = ziel.rsplit_once('/').map_or("/sys", |(o, _)| o);
    crate::dateimanager::ordner_pfad_anlegen(ordner).map_err(|_| Fehler::Schreiben)?;
    let neu = format!("{ziel}.neu");
    let mut z = Schreiber::neu(&neu)?;
    let mut b = vec![0u8; BLOCK];
    let mut c = vec![0u8; BLOCK];
    let mut kopieren = || {
        let mut pos = 0;
        while pos < laenge {
            let k = (laenge - pos).min(BLOCK as u64) as usize;
            if !genau_lesen(pfad, ab + pos, &mut b[..k]) {
                return Err(Fehler::Lesen);
            }
            z.dazu(&b[..k])?;
            z.leeren()?;
            if !genau_lesen(&neu, pos, &mut c[..k]) || b[..k] != c[..k] {
                return Err(Fehler::Schreiben);
            }
            pos += k as u64;
        }
        Ok(())
    };
    if let Err(f) = kopieren() {
        let _ = datei::loeschen(&neu);
        return Err(f);
    }
    // das alte Ziel erst löschen, wenn das neue an seiner Stelle ist
    let alt = format!("{ziel}.alt");
    let kurz = |p: &str| p.rsplit('/').next().unwrap_or(p).to_string();
    let da = groesse(&ziel).is_some();
    if da {
        let _ = datei::loeschen(&alt);
        if datei::umbenennen(&ziel, &kurz(&alt)) != datei::OK {
            let _ = datei::loeschen(&neu);
            return Err(Fehler::Schreiben);
        }
    }
    if datei::umbenennen(&neu, &kurz(&ziel)) != datei::OK {
        if da {
            let _ = datei::umbenennen(&alt, &kurz(&ziel));
        }
        return Err(Fehler::Schreiben);
    }
    if da {
        let _ = datei::loeschen(&alt);
    }
    Ok(())
}

/// Reicht der interne Speicher? Jede Datei entsteht neben der alten; gerechnet
/// in ganzen Clustern (4 KB), dazu etwas Luft für Ordner.
fn platz_reicht(liste: &[(String, u64, u64)]) -> bool {
    let Some((_, frei)) = datei::speicherplatz("/sys") else { return true };
    let rund = |n: u64| (n.div_ceil(4096) * 4096) as i64;
    let (mut mehr, mut hoechstens) = (0i64, 0i64);
    for (name, _, laenge) in liste {
        hoechstens = hoechstens.max(mehr + rund(*laenge));
        mehr += rund(*laenge) - groesse(&format!("/sys/{name}")).map_or(0, rund);
    }
    hoechstens.max(mehr) + 32 * 1024 <= frei as i64
}

/// Sicherung zurückholen (die neueste heile). Danach neu starten, damit alle
/// Programme die Einstellungen neu lesen. Liefert (zurückgeholte Dateien,
/// gescheiterte Dateien); die Einstellungen selbst sind bei Ok immer da.
pub fn zurueckholen() -> Result<(usize, usize), Fehler> {
    if !karte_da() {
        return Err(Fehler::KeineKarte);
    }
    let _allein = Allein::neu()?;
    let mut fehler = Fehler::KeineSicherung;
    for pfad in [DATEI.to_string(), format!("{DATEI}.alt")] {
        let mut liste = Vec::new();
        match pruefen(&pfad, |n, ab, l| {
            liste.push((n.to_string(), ab, l));
            Ok(())
        }) {
            Ok(_) => {}
            Err(Fehler::KeineSicherung) => continue,
            Err(f) => {
                fehler = f;
                continue;
            }
        }
        // alles prüfen, bevor sich etwas ändert
        let Some(i) = liste.iter().position(|(n, _, _)| n.eq_ignore_ascii_case(INI)) else {
            fehler = Fehler::Beschaedigt;
            continue;
        };
        let (_, ab, laenge) = liste.swap_remove(i);
        let text = match stueck(&pfad, ab, laenge) {
            Ok(t) if zusammenfuehren(&t, "").is_some() => t,
            r => {
                fehler = r.err().unwrap_or(Fehler::Beschaedigt);
                continue;
            }
        };
        // Eine Notiz oder eigene Datei, die es noch gibt, bleibt: Seit der
        // Sicherung hat sie vielleicht jemand geändert
        liste.retain(|(n, _, _)| !(in_ordner(n, NOTIZEN) || ist_eigen(n)) || [ziel_von(n), format!("/sys/{n}")].iter().all(|p| groesse(p).is_none()));
        // Wird der Platz knapp (die Sicherung eines Geräts mit mehr
        // Speicher), bleiben eigene Dateien weg, die grössten zuerst
        let mut zu_gross = 0;
        while !platz_reicht(&liste) {
            let Some((i, _)) = liste.iter().enumerate().filter(|(_, (n, _, _))| ist_eigen(n)).max_by_key(|(_, (_, _, l))| *l) else { return Err(Fehler::KeinPlatz) };
            liste.remove(i);
            zu_gross += 1;
        }
        // Eine gescheiterte Datei hält die übrigen nicht auf; die
        // Einstellungen zuletzt: erst mit ihnen gilt die Einrichtung als
        // erledigt
        let mut gescheitert = 0;
        for (name, ab, laenge) in &liste {
            if let Err(f) = datei_zurueck(&pfad, name, *ab, *laenge) {
                sys::debug_text(&format!("Sicherung: {name}: {f:?}\n"));
                gescheitert += 1;
            }
        }
        let _ = crate::dateimanager::ordner_pfad_anlegen("/sys/settings");
        // was noch wartet, zuerst: es überschriebe sonst das Zurückgeholte
        let _ = konfig::sichern();
        if !libini::ersetzen(konfig::DATEI, |jetzt| zusammenfuehren(&text, jetzt)) {
            return Err(Fehler::Schreiben);
        }
        return Ok((liste.len() + 1 - gescheitert, gescheitert + zu_gross));
    }
    Err(fehler)
}

/// Aus der Taskleiste, mehrmals je Sekunde: zur rechten Zeit das Programm
/// `@sicherung` starten (die Karte wird nur dort gelesen).
pub fn automatisch() {
    if !AUTOMATISCH.load(Relaxed) {
        return;
    }
    let jetzt = sekunden();
    match NAECHSTER.load(Relaxed) {
        0 => NAECHSTER.store(jetzt + ERSTER, Relaxed),
        n if jetzt >= n => {
            NAECHSTER.store(jetzt + ABSTAND, Relaxed);
            let _ = datei::starten("/sys/@sicherung", "");
        }
        _ => {}
    }
}

/// Sekunden seit dem Start (mindestens 1).
fn sekunden() -> u32 {
    (sys::zeit_ns() / 1_000_000_000) as u32 + 1
}

/// Nächsten automatischen Versuch auf `s` Sekunden ab jetzt legen (nach dem
/// Einschalten, Test).
pub fn automatisch_in(s: u32) {
    NAECHSTER.store(sekunden() + s, Relaxed);
}

/// Programm „@sicherung“ (unsichtbar): sichert, wenn sich seit der letzten
/// Sicherung etwas geändert hat.
pub fn programm() {
    if karte_da() {
        let alt = pruefen(DATEI, |_, _, _| Ok(())).ok();
        let gleich = alt.is_some_and(|a| quellen().and_then(|(q, _)| durchgehen(&q, None)) == Ok(a.stand));
        if !gleich {
            match sichern() {
                Ok((i, aus)) => {
                    GESCHEITERT.store(false, Relaxed);
                    sys::debug_text(&format!("Sicherung: {} Dateien, {} Byte, {aus} ausgelassen\n", i.dateien, i.bytes));
                }
                Err(f) => {
                    sys::debug_text(&format!("Sicherung: {f:?}\n"));
                    if f != Fehler::Laeuft && !GESCHEITERT.swap(true, Relaxed) {
                        let titel = kern::sprache::t("Automatic backup failed", "Automatische Sicherung gescheitert");
                        let _ = datei::starten("/sys/@notify", &format!("\"{titel}\\n{}\" -tW >einstellungen storage", f.text()));
                    }
                }
            }
        }
    }
    sys::ende();
}

/// „22.12.2026 04:10“ (Ortszeit) bzw. leer ohne gültige Uhr.
pub fn zeit_text(i: &Info) -> String {
    if i.zeit < konfig::UHR_GUELTIG_AB {
        return String::new();
    }
    let z = crate::einstellungen::felder_von_utc(i.zeit);
    format!("{:02}.{:02}.{} {:02}:{:02}", z[0], z[1], z[2], z[3], z[4])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nur_eine_zur_zeit() {
        let a = Allein::neu().unwrap();
        assert!(matches!(Allein::neu(), Err(Fehler::Laeuft)));
        drop(a);
        drop(Allein::neu().unwrap());
        // das Programm ist inzwischen weg (zwangsweise beendet)
        kern::init(&kern::PC, &[]);
        BESETZT.store(4711, Relaxed);
        drop(Allein::neu().unwrap());
        assert_eq!(BESETZT.load(Relaxed), 0);
    }

    #[test]
    fn nur_bekannte_namen() {
        for n in ["settings/esp32os.ini", "SETTINGS/Termine.txt", "netsurf/Lesezeichen", "doom/saves/doomsav0.dsg", "quake/id1/S0.SAV", "welt.bin", "settings/sudoku.partie"] {
            assert!(erlaubt(n), "{n}");
        }
        for n in [
            "", "settings/", "../x", "doom/saves/../../x", "doom/saves/", "doom/saves/a/b", "doom/saves/a\\b", "doom/saves/.", "doom/saves/..", "quake/id1/pak0.pak", "quake/id1/sav",
            "netsurf/cookies", "netsurf/adressen", "/sys/welt.bin", "doom/saves/a\u{7}", "doom/saves/c:x", "doom/saves/doomsav0.dsg.neu", "settings/sudoku.partie~",
        ] {
            assert!(!erlaubt(n), "{n}");
        }
    }

    #[test]
    fn einstellungen_zusammenfuehren() {
        let s = "[system]\r\nvolume=3\r\npin=11111111\r\nwol=A=00:11:22:33:44:55\r\n";
        let j = "[system]\nvolume=9\npin=22222222\nclock=1800000000\nsetup=0\n";
        assert_eq!(zusammenfuehren(s, j).as_deref(), Some("[system]\r\npin=22222222\r\nclock=1800000000\r\nsetup=1\r\nvolume=3\r\nwol=A=00:11:22:33:44:55\r\n"));
        assert_eq!(zusammenfuehren(s, "").as_deref(), Some("[system]\r\nsetup=1\r\nvolume=3\r\nwol=A=00:11:22:33:44:55\r\n"));
        assert!(zusammenfuehren("volume=3\n", j).is_none());
        // mit PIN am Gerät schaltet eine Sicherung die Sperre nicht ab
        let s = "[system]\r\nlock=0\r\n";
        assert_eq!(zusammenfuehren(s, "[system]\npin=00000000\nlock=1\n").as_deref(), Some("[system]\r\npin=00000000\r\nsetup=1\r\nlock=0\r\n"));
        assert_eq!(zusammenfuehren(s, "[system]\npin=000000a1\nlock=1\n").as_deref(), Some("[system]\r\npin=000000a1\r\nlock=1\r\nsetup=1\r\n"));
    }

    #[test]
    fn ota_passwort_bleibt_lokal() {
        let sicherung = "[system]\nOTA_PASSWORD=alt\nvolume=3\n";
        assert_eq!(
            zusammenfuehren(sicherung, "[system]\nota_password=neu\n").as_deref(),
            Some("[system]\r\nota_password=neu\r\nsetup=1\r\nvolume=3\r\n")
        );
        assert_eq!(
            zusammenfuehren(sicherung, "[system]\n").as_deref(),
            Some("[system]\r\nsetup=1\r\nvolume=3\r\n")
        );
    }
}
