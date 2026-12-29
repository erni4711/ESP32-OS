//! Z61: Dateien über WLAN. Solange das Fenster offen ist, läuft ein kleiner
//! Webserver (Port 8080): ein Browser im selben WLAN (PC, Telefon) sieht die
//! Ordner der SD-Karte, lädt Dateien herunter und lädt neue hoch. Ohne Karte
//! sind es die Ordner für eigene Dateien im internen Speicher ([`ORDNER`]).
//!
//! Schutz: nur die SD-Karte bzw. diese Ordner (nie `/sys` mit den
//! Einstellungen und WLAN-Passwörtern; intern liegt beides auf derselben
//! Partition, darum gilt dort die Liste), kein „..“ im Pfad, und jede Adresse
//! enthält einen
//! zufälligen Schlüssel, der nur auf dem Bildschirm steht
//! (`http://IP:8080/schluessel/`) – andere Pfade bekommen 403. Überschreiben
//! gibt es nicht: eine hochgeladene Datei mit vorhandenem Namen bekommt
//! „ (1)“ usw. Ein Abbruch beim Hochladen löscht den Rest. Intern bleibt
//! immer Platz für Einstellungen und Spielstände ([`reserve`]).
//!
//! Z164: Ordner anlegen geht immer, Umbenennen und Löschen erst nach dem
//! Schalter im Fenster (nach jedem Öffnen wieder aus). Gelöschtes kommt in
//! den Papierkorb der Karte; ihn selbst ändert von aussen niemand.

use crate::ui::{self, Art, Lage, Schrift, Zeichen};
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use kern::sprache::t;
use kern::sys;
use kern::netz::{self, fehler::EWOULDBLOCK};
use kern::ordnen::Ordnen;
use kolibri::orte;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::time::Instant;
use std::time::Duration;

pub const PORT: u16 = 8080;
pub const WURZEL: &str = "/sd0/1";
/// Der interne Speicher; geteilt werden daraus nur die [`ORDNER`].
pub const INTERN: &str = "/rd/1";
/// Ordner für eigene Dateien, wie Musik, Galerie, Malen, Bildschirmfotos und
/// Notizen sie benutzen: Name im Speicher, was hineingehört. Was hier nicht
/// steht, wird nie geteilt: auch nichts, was es heute noch nicht gibt.
pub const ORDNER: [(&str, (&str, &str)); 7] = [
    ("Musik", ("MP3, AAC, WAV, MIDI, Ogg", "MP3, AAC, WAV, MIDI, Ogg")),
    ("Fotos", ("JPEG, PNG", "JPEG, PNG")),
    ("Dokumente", ("PDF, text", "PDF, Text")),
    ("Notizen", ("Text", "Text")),
    ("Zeichnungen", ("From Paint", "Aus „Malen“")),
    ("Screenshots", ("Taken on this device", "Auf diesem Gerät gemacht")),
    ("Downloads", ("From the browser", "Aus dem Browser")),
];

/// Was geteilt wird.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Quelle {
    #[default]
    Karte,
    Intern,
}

impl Quelle {
    pub fn wurzel(self) -> &'static str {
        match self {
            Quelle::Karte => WURZEL,
            Quelle::Intern => INTERN,
        }
    }

    /// Relativer Pfad → voller Pfad; `None` bei allem, was [`pfad_sicher`]
    /// ablehnt, und intern ausserhalb der [`ORDNER`]. Verglichen wird der ganze
    /// Name: Das Dateisystem fände einen Ordner auch als „SETTIN~1“.
    pub fn pfad(self, rel: &str) -> Option<String> {
        let p = pfad_sicher(rel)?;
        let rest = &p[WURZEL.len()..];
        if self == Quelle::Karte || rest.is_empty() {
            return Some(format!("{}{rest}", self.wurzel()));
        }
        let rest = &rest[1..];
        let (erster, tiefer) = rest.find('/').map_or((rest, ""), |i| rest.split_at(i));
        let name = ORDNER.iter().find(|o| o.0.eq_ignore_ascii_case(erster))?.0;
        Some(format!("{INTERN}/{name}{tiefer}"))
    }

    /// Ist `pfad` die oberste Ebene des internen Speichers? Dort liegen auch
    /// Einstellungen: Die Seite zeigt nur die Ordner, ändern lässt sich nichts.
    fn oberste(self, pfad: &str) -> bool {
        self == Quelle::Intern && pfad == INTERN
    }

    /// Einer der [`ORDNER`] selbst: Er bleibt, wie er heisst.
    fn fest(self, pfad: &str) -> bool {
        self == Quelle::Intern && pfad.strip_prefix(INTERN).is_some_and(|r| !r.trim_start_matches('/').contains('/'))
    }

    /// Gibt es einen der [`ORDNER`] noch nicht, entsteht er mit der ersten
    /// Datei.
    fn anlegen(self, pfad: &str) {
        if self == Quelle::Intern
            && let Some(name) = pfad.strip_prefix(INTERN).and_then(|r| r.split('/').nth(1))
        {
            let o = format!("{INTERN}/{name}");
            if crate::dateimanager::art(&o).is_none() {
                let _ = kern::datei::ordner_erstellen(&o);
            }
        }
    }

    /// Einträge eines Ordners; intern oben die [`ORDNER`], auch wenn es sie
    /// noch nicht gibt.
    fn lesen(self, pfad: &str) -> Result<Vec<crate::dateimanager::Eintrag>, u32> {
        if self.oberste(pfad) {
            let ordner = |o: &(&str, (&str, &str))| crate::dateimanager::Eintrag { name: o.0.into(), korb: 0, ordner: true, groesse: 0, datum: (0, 0, 0), zeit: (0, 0, 0) };
            return Ok(ORDNER.iter().map(ordner).collect());
        }
        match crate::dateimanager::lesen(pfad) {
            Err(_) if self.fest(pfad) => Ok(Vec::new()),
            // Ordner wie in „Dateien“: nach dem Namen, der dasteht, zuletzt die
            // des Systems (die Dateien dahinter sind schon geordnet)
            Ok(mut v) => {
                let ordner = v.iter().take_while(|e| e.ordner).count();
                v[..ordner].ordnen_je(|e| {
                    let p = crate::dateimanager::verbinden(pfad, &e.name);
                    (orte::des_systems(&p), kern::ordnen::namen(&orte::name(&p)))
                });
                Ok(v)
            }
            r => r,
        }
    }

    /// Platz für neue Dateien in Bytes; `None` = ohne Grenze (Karte).
    fn platz(self) -> Option<u64> {
        // (ohne Auskunft lieber nichts annehmen als den Speicher füllen)
        (self == Quelle::Intern).then(|| kern::datei::speicherplatz(INTERN).map_or(0, |(gesamt, frei)| frei.saturating_sub(reserve(gesamt))))
    }
}

/// So viel bleibt im internen Speicher frei: Einstellungen, Notizen und
/// Spielstände entstehen beim Speichern neben der alten Fassung und wachsen.
pub fn reserve(gesamt: u64) -> u64 {
    (gesamt / 8).clamp(128 * 1024, 1024 * 1024)
}

/// So viel belegt eine Datei: ganze Cluster (4 KB), dazu einer für ihren
/// Ordner.
fn belegt(laenge: u64) -> u64 {
    laenge.div_ceil(4096).saturating_add(1).saturating_mul(4096)
}

/// Was in den Speicher noch passt: „480 KB“.
fn platz_text(platz: u64) -> String {
    match platz.saturating_sub(4096) {
        b @ 0..1_048_576 => format!("{} KB", b >> 10),
        b => groesse_text(b),
    }
}

fn kein_ordner(quelle: Quelle) -> &'static str {
    match quelle {
        Quelle::Karte => t("Folder not found (SD card inserted?)", "Ordner nicht gefunden (SD-Karte drin?)"),
        Quelle::Intern => t("Folder not found", "Ordner nicht gefunden"),
    }
}

/// Meldung, wenn eine Datei nicht mehr passt.
fn kein_platz(quelle: Quelle) -> String {
    let platz = platz_text(quelle.platz().unwrap_or(0));
    let mut s = format!("{} {platz}.", t("Not enough space in internal storage. Free for files:", "Zu wenig Platz im internen Speicher. Frei für Dateien:"));
    // Gelöschtes belegt ihn weiter
    let voll = |k: String| !kern::datei::namen(&k, 1).is_empty();
    if crate::dateimanager::papierkorb_von(&format!("{}/x", quelle.wurzel())).is_some_and(voll) {
        s += t(" Emptying the recycle bin on the device makes room.", " Den Papierkorb am Gerät zu leeren schafft Platz.");
    }
    s
}
// Fenster (auch der Fernbedienung) – Arbeitsbereich 590 × 253
pub(crate) const FY: i32 = 4;
pub(crate) const FH: i32 = 306;
const BLOCK: usize = 16 * 1024;

/// Board-Testbuild (`ESP32OS_DATEISERVER_TEST`): fester Schlüssel
/// [`TEST_SCHLUESSEL`], damit ein Skript am PC die Adresse kennt.
pub static FESTER_SCHLUESSEL: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
pub const TEST_SCHLUESSEL: &str = "esp32test";

/// Für Tests: anderer Port (0 = [`PORT`]).
pub static TEST_PORT: AtomicU32 = AtomicU32::new(0);
/// Für Tests: so tun, als wäre das WLAN mit dieser IPv4-Adresse verbunden
/// (0 = echtes WLAN).
pub static TEST_IP: AtomicU32 = AtomicU32::new(0);

/// „Beenden“
pub const K_STOPP: u32 = 2;
/// Z70: Knopf „Gross zeigen“ (Adresse über die ganze Breite, zum Abtippen am
/// PC) / „QR-Code“.
pub const QR_KNOPF: u32 = 3;
/// Z164: Schalter „Umbenennen und Löschen erlauben“
pub const K_AENDERN: u32 = 5;
/// „WLAN einrichten“ (nur ohne WLAN)
pub const K_WLAN: u32 = 4;

/// Weisse Karte mit dem QR-Code (samt Ruhezone)
fn karte() -> Lage {
    let a = 232 + mehr();
    (10, 8, a, a)
}
/// So viel tiefer steht auf dem höheren Schirm, was unten steht.
fn mehr() -> i32 {
    crate::hoeher(20)
}

/// Spalte rechts daneben: x, Breite
fn spalte() -> (i32, i32) {
    let (_, _, a, _) = karte();
    (a + 26, crate::breites_fenster().1 - 46 - a)
}

/// Lage des Stop-Knopfs im Fenster (Innenbereich; für Tests).
pub fn stopp_lage() -> Lage {
    let b = spalte().1 / 2 - 4;
    (spalte().0 + spalte().1 - b, 196 + mehr(), b, 44)
}

/// Lage des QR-Knopfs im Fenster (Innenbereich).
pub fn qr_knopf_lage() -> Lage {
    (spalte().0, 196 + mehr(), spalte().1 / 2 - 4, 44)
}

/// Z70: Lage des QR-Codes im Fenster (x, y der linken oberen Ecke des
/// ersten Moduls, Modulgrösse) für `n` Module; 4 Module Ruhezone ringsum.
pub fn qr_lage(n: usize) -> (i32, i32, i32) {
    let (n, k) = (n as i32, karte());
    // 5 Punkte Luft: die runden Ecken der Karte lassen die Ruhezone ganz
    let s = ((k.2 - 10) / (n + 8)).max(2);
    (k.0 + (k.2 - n * s) / 2, k.1 + (k.3 - n * s) / 2, s)
}

/// Platz für Zähler, letztes Ergebnis und Fortschritt.
pub(crate) fn stand_lage(gross: bool) -> Lage {
    let (x, w) = if gross { (14, crate::breites_fenster().1 - 38) } else { spalte() };
    (x, 110 + mehr() / 2, w, 80)
}
static SCHLUESSEL: crate::Textmerker = crate::Textmerker::neu();
static STAND: crate::Textmerker = crate::Textmerker::neu();
/// Z66: laufende Übertragung („hoch 45 %“), leer ohne (für Tests).
static FORTSCHRITT: crate::Textmerker = crate::Textmerker::neu();

/// Z66: Stand der laufenden Übertragung („hoch 45 %“, „herunter 10 %“).
pub fn fortschritt() -> String {
    FORTSCHRITT.holen()
}

/// Z85: Name der Datei und Tempo der laufenden Übertragung (KB/s).
static DATEI: crate::Textmerker = crate::Textmerker::neu();
static TEMPO: AtomicU32 = AtomicU32::new(0);

/// Laufende Übertragung (für die Glas-Insel).
pub struct Uebertragung {
    pub name: String,
    /// zum Gerät
    pub hoch: bool,
    pub prozent: u32,
    pub tempo: String,
}

pub fn uebertragung() -> Option<Uebertragung> {
    let s = FORTSCHRITT.holen();
    let mut w = s.split(' ');
    let hoch = w.next()? == "hoch";
    let prozent = w.next()?.parse().ok()?;
    Some(Uebertragung { name: DATEI.holen(), hoch, prozent, tempo: format!("{} KB/s", TEMPO.load(core::sync::atomic::Ordering::Relaxed)) })
}

/// Für Tests: der Schlüssel der laufenden Sitzung („“ = kein Server).
pub fn schluessel() -> String {
    SCHLUESSEL.holen()
}

/// Für Tests: „Server an, Laden N, Hochladen M, zuletzt …“.
pub fn stand() -> String {
    STAND.holen()
}

/// Zufälliger Schlüssel (8 Zeichen a–z, 2–9; ohne 0/1/l/o zum Abtippen).
pub(crate) fn neuer_schluessel() -> String {
    const ZEICHEN: &[u8] = b"abcdefghijkmnpqrstuvwxyz23456789";
    (0..8).map(|_| ZEICHEN[kern::zufall::unter(ZEICHEN.len() as u32) as usize] as char).collect()
}

/// `%XX` und `+` auflösen.
pub fn url_dekodieren(s: &str) -> String {
    let b = s.as_bytes();
    let mut v = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => v.push(b' '),
            b'%' if i + 2 < b.len() => match u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("x"), 16) {
                Ok(x) => {
                    v.push(x);
                    i += 2;
                }
                Err(_) => v.push(b'%'),
            },
            c => v.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&v).into_owned()
}

pub fn url_kodieren(s: &str) -> String {
    let mut a = String::with_capacity(s.len());
    for &b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~/".contains(&b) {
            a.push(b as char);
        } else {
            a.push_str(&format!("%{b:02X}"));
        }
    }
    a
}

fn html(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;")
}

/// Relativer Pfad (unter der SD-Karte) → voller Pfad; `None` bei „..“,
/// „\“, „:“ oder Steuerzeichen.
pub fn pfad_sicher(rel: &str) -> Option<String> {
    let mut p = String::from(WURZEL);
    for teil in rel.split('/') {
        if teil.is_empty() || teil == "." {
            continue;
        }
        // („.. “ und „...“ kürzt das Dateisystem)
        if teil.trim_end_matches(['.', ' ']).is_empty() || teil.contains(['\\', ':']) || teil.chars().any(char::is_control) {
            return None;
        }
        p.push('/');
        p.push_str(teil);
    }
    Some(p)
}

/// Dateiname beim Hochladen: ohne Pfad und Steuerzeichen, „_“ für Zeichen,
/// die die Karte nicht kennt („Warum?.mp3“ vom Mac), höchstens 120 Zeichen
/// samt Endung (ohne sie öffnet ihn kein Programm), ohne Punkt am Ende (den
/// lässt das Dateisystem weg); leer → None.
pub fn name_sicher(n: &str) -> Option<String> {
    let n = n.rsplit(['/', '\\']).next().unwrap_or("").trim();
    let n: String = n.chars().filter(|c| !c.is_control()).map(|c| if "?*:|<>\"".contains(c) { '_' } else { c }).collect();
    let n = n.trim_end_matches(['.', ' ']);
    let endung = n.rfind('.').filter(|i| (2..=10).contains(&(n.len() - i))).map_or("", |i| &n[i..]);
    let stamm: String = n[..n.len() - endung.len()].chars().take(120 - endung.chars().count()).collect();
    (!n.is_empty()).then(|| stamm + endung)
}

/// Freier Name im Ordner: „a.txt“, „a (1).txt“, „a (2).txt“ …
fn frei(ordner: &str, name: &str) -> String {
    let da = |n: &str| kern::datei::info(&format!("{ordner}/{n}"), &mut [0u8; 40]) == kern::datei::OK;
    if !da(name) {
        return name.to_string();
    }
    let (stamm, endung) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    (1..1000).map(|i| format!("{stamm} ({i}){endung}")).find(|n| !da(n)).unwrap_or_else(|| format!("{stamm} (neu){endung}"))
}

fn groesse_text(b: u64) -> String {
    match b {
        0..1024 => format!("{b} B"),
        1024..1_048_576 => format!("{} KB", kern::sprache::zahl(b as f64 / 1024.0, 1)),
        _ => format!("{} MB", kern::sprache::zahl(b as f64 / 1_048_576.0, 1)),
    }
}

/// Aussehen der Ordnerseite: wie das Gerät (Glas, hell und dunkel nach dem
/// Browser), nichts von aussen nachgeladen.
const SEITE_CSS: &str = "\
:root{color-scheme:light dark;--g:#e6ecf6;--k:#ffffffb0;--t:#101624;--u:#4c5464;--l:#0a11201f;--a:#1364e0;--b:#1364e0}\
@media(prefers-color-scheme:dark){:root{--g:#0e1524;--k:#ffffff12;--t:#f4f6fa;--u:#b4bccb;--l:#ffffff20;--a:#2b71e6;--b:#8fb6f5}}\
*{box-sizing:border-box}body{margin:0 auto;max-width:720px;padding:24px 16px 16px;background:var(--g);color:var(--t);font:16px/1.4 system-ui,sans-serif}\
h1{font-size:22px;margin:0 4px}p{margin:2px 4px;color:var(--u);font-size:14px;overflow-wrap:anywhere}\
ul{margin:16px 0;padding:0;list-style:none}ul,.b{background:var(--k);border:1px solid var(--l);border-radius:18px}\
li{position:relative;display:flex;align-items:center;gap:12px;min-height:48px;padding:6px 0;margin:0 16px}li+li{border-top:1px solid var(--l)}\
a{flex:1;min-width:0;color:inherit;text-decoration:none;overflow-wrap:anywhere}a:after{content:'';position:absolute;inset:0 -16px}li:active{opacity:.6}\
.g{color:var(--u);font-size:14px;white-space:nowrap}svg{width:22px;flex:none;fill:none;stroke:var(--b);stroke-width:1.7;stroke-linejoin:round;stroke-linecap:round}\
.b{position:sticky;z-index:2;bottom:12px;padding:16px;-webkit-backdrop-filter:blur(20px) saturate(1.6);backdrop-filter:blur(20px) saturate(1.6)}\
li button{position:relative;z-index:1;flex:none;width:44px;padding:0;background:none}li button svg{vertical-align:middle;stroke:var(--u)}\
b{display:block;margin-bottom:10px}.r{display:flex;flex-wrap:wrap;gap:10px}input{flex:99 1 280px;min-width:0;font:14px system-ui,sans-serif;color:var(--u)}\
button,::file-selector-button{min-height:44px;padding:0 18px;border:0;border-radius:13px;font:600 15px system-ui,sans-serif;background:var(--l);color:var(--t)}\
button{flex:1 0 auto;background:var(--a);color:#fff}::file-selector-button{margin-right:12px}button:disabled{opacity:.5}.n{background:var(--l);color:var(--t)}\
progress{display:none;width:100%;height:8px;margin:14px 0 8px;border:0;border-radius:4px;overflow:hidden;appearance:none;background:var(--l)}\
::-webkit-progress-bar{background:var(--l)}::-webkit-progress-value{background:var(--a)}::-moz-progress-bar{background:var(--a)}#s{margin:0}";

/// Liste eines Ordners als Seite. `werkzeuge/board/dateiserver_pruefen.py`
/// liest die Zeilen der Dateien (`<a href="f?p=…">…</a><span class=g>…`).
/// Z164: `aendern` = mit Knöpfen zum Umbenennen und Löschen.
/// Z172: `aus` bekommt die Seite in Stücken; die Liste eines Kameraordners
/// passt nicht am Stück in den Speicher des Programms.
fn seite(quelle: Quelle, rel: &str, eintraege: &[crate::dateimanager::Eintrag], aendern: bool, aus: &mut dyn FnMut(&str) -> bool) -> bool {
    use crate::dateimanager::{beruehrt, papierkorb_von};
    let rel = rel.trim_matches('/');
    let (intern, wurzel) = (quelle == Quelle::Intern, quelle.wurzel());
    let platz = quelle.platz();
    // jeder Ordner darin mit dem Namen, der auch in „Dateien“ steht
    let mut bis = wurzel.to_string();
    let weg = rel.split('/').filter(|teil| !teil.is_empty()).map(|teil| {
        bis = format!("{bis}/{teil}");
        orte::name(&bis).to_string()
    });
    let weg = weg.collect::<Vec<_>>().join("/");
    let mut s = format!(
        "<!doctype html><html lang={}><head><meta charset=utf-8><meta name=viewport content=\"width=device-width,initial-scale=1\"><title>ESP32-OS</title><style>{SEITE_CSS}</style></head><body>\
<svg style=display:none><path id=o d=\"M3 8V6.5A1.5 1.5 0 0 1 4.5 5H9l2 2.5h8.5A1.5 1.5 0 0 1 21 9v8.5a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 17.5z\"/>\
<path id=d d=\"M6 3h8l5 5v12a1 1 0 0 1-1 1H6a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1zM14 3v5h5\"/><path id=z d=\"M12 19V6M6 11l6-6 6 6\"/>\
<path id=u d=\"M4 20l1-4L16.5 4.5l3 3L8 19zM14.5 6.5l3 3\"/><path id=l d=\"M5 7h14M10 7V4.5h4V7M7 7l1 13h8l1-13M10.5 11v5M13.5 11v5\"/></svg>\
<h1>{}</h1><p>ESP32-OS /{}</p>{}<ul>",
        t("en", "de"),
        orte::name(wurzel),
        html(&weg),
        platz.map_or_else(String::new, |p| format!("<p>{} {}</p>", t("Free for files:", "Frei für Dateien:"), platz_text(p)))
    );
    let zeichen = |id: &str| format!("<svg viewBox=\"0 0 24 24\"><use href=#{id} /></svg>");
    if !rel.is_empty() {
        let oben = rel.rsplit_once('/').map_or("", |(a, _)| a);
        s.push_str(&format!("<li>{}<a href=\"?d={}\">{}</a></li>", zeichen("z"), url_kodieren(oben), t("Up one folder", "Eine Ebene höher")));
    }
    // einmal, nicht je Zeile: Es sieht auf der Karte nach
    let korb = papierkorb_von(&format!("{wurzel}/x"));
    for e in eintraege {
        let voll = if rel.is_empty() { e.name.clone() } else { format!("{rel}/{}", e.name) };
        s.push_str(&format!("<li data-n=\"{}\">", html(&e.name)));
        if let Some(o) = ORDNER.iter().find(|o| intern && rel.is_empty() && o.0 == e.name) {
            s.push_str(&format!("{}<a href=\"?d={}\">{}</a><span class=g>{}</span></li>", zeichen("o"), o.0, orte::name(&format!("{INTERN}/{}", o.0)), t(o.1.0, o.1.1)));
            continue;
        }
        if e.ordner {
            s.push_str(&format!("{}<a href=\"?d={}\">{}</a>", zeichen("o"), url_kodieren(&voll), html(orte::name(&format!("{wurzel}/{voll}")))));
        } else {
            s.push_str(&format!("{}<a href=\"f?p={}\">{}</a><span class=g>{}</span>", zeichen("d"), url_kodieren(&voll), html(&e.name), groesse_text(e.groesse)));
        }
        if aendern && !korb.as_ref().is_some_and(|k| beruehrt(&format!("{wurzel}/{voll}"), k)) {
            for (was, id, name) in [("um", "u", t("Rename", "Umbenennen")), ("weg", "l", t("Delete", "Löschen"))] {
                s.push_str(&format!("<button onclick={was}(this) title=\"{name}\" aria-label=\"{name}\">{}</button>", zeichen(id)));
            }
        }
        s.push_str("</li>");
        if s.len() > 8 * 1024 {
            if !aus(&s) {
                return false;
            }
            s.clear();
        }
    }
    if eintraege.is_empty() {
        s.push_str(&format!("<li>{}</li>", t("(empty folder)", "(leerer Ordner)")));
    }
    if intern && rel.is_empty() {
        // hier wird nur gewählt
        s.push_str(&format!("</ul><p>{}</p></body></html>", t("Open a folder to upload files.", "Zum Hochladen einen Ordner öffnen.")));
        return aus(&s);
    }
    let getrennt = t("connection lost", "Verbindung verloren");
    s.push_str(&format!(
        "</ul><div class=b><b>{}</b><div class=r><input type=file id=f multiple onchange='R=null'><button id=b onclick=hoch()>{}</button><button class=n onclick=neu()>{}</button></div>\
<progress id=p max=100 value=0></progress><p id=s></p></div>\
<script>const D={},F={};let R=null,V=0;function put(x,i,n,p,s){{return new Promise(ok=>{{const q=new XMLHttpRequest(),t0=Date.now();\
q.open('PUT','u?d='+encodeURIComponent(D)+'&n='+encodeURIComponent(x.name));\
q.upload.onprogress=e=>{{if(!e.lengthComputable||!e.total)return;const v=Math.floor(e.loaded*100/e.total),k=e.loaded/1024/Math.max(.001,(Date.now()-t0)/1000);\
p.value=v;s.textContent='{} '+i+'/'+n+': '+x.name+' - '+v+' % ('+Math.round(k)+' KB/s)'}};\
q.onload=()=>{{V=q.status==507?9:0;ok(q.status<300?'':q.responseText||q.status)}};q.onerror=()=>{{V++;ok({})}};q.send(x)}})}}\
function sperren(a){{for(const k of document.querySelectorAll('button'))k.disabled=a;onbeforeunload=a?()=>1:null}}\
async function hoch(){{const f=R||[...document.getElementById('f').files],w=[];let l='';const s=document.getElementById('s'),p=document.getElementById('p');if(!f.length)return document.getElementById('f').click();\
let g=0;for(const x of f)g+=Math.ceil(x.size/4096)*4096+4096;if(F!==null&&g>F){{s.textContent={};return}}p.style.display='block';sperren(1);V=0;\
for(let i=0;i<f.length;i++){{const x=f[i];if(V>1){{w.push(x);continue}}p.value=0;s.textContent='{} '+(i+1)+'/'+f.length+': '+x.name;const e=await put(x,i+1,f.length,p,s);\
if(e){{w.push(x);l=e}}}}sperren(0);if(!w.length)return location.reload();\
R=w;p.style.display='none';\
s.textContent=(f.length-w.length)+'/'+f.length+' {} '+w.map(x=>x.name).join(', ')+' ('+l+'). {}';\
const h=await(await fetch('')).text();document.querySelector('ul').replaceWith(new DOMParser().parseFromString(h,'text/html').querySelector('ul'))}}</script>",
        t("Upload to this folder", "In diesen Ordner hochladen"),
        t("Upload", "Hochladen"),
        t("New folder", "Neuer Ordner"),
        json_text(rel),
        platz.map_or("null".into(), |p| p.to_string()),
        t("File", "Datei"),
        json_text(getrennt),
        json_text(&platz.map_or_else(String::new, |_| kein_platz(quelle))),
        t("File", "Datei"),
        t("sent. Missing:", "geschickt. Es fehlen:"),
        t("“Upload” tries these again.", "„Hochladen“ versucht diese nochmals."),
    ));
    s.push_str(&format!(
        "<script>async function tu(w,q){{const r=await fetch(w+q,{{method:'POST'}}).catch(()=>0);if(r.ok)location.reload();else alert({}+' '+(r?await r.text():{}))}}\
function neu(){{const n=prompt({});if(n)tu('o','?d='+encodeURIComponent(D)+'&n='+encodeURIComponent(n))}}",
        json_text(t("Error:", "Fehler:")),
        json_text(getrennt),
        json_text(t("Name of the new folder", "Name des neuen Ordners")),
    ));
    if aendern {
        let frage = if korb.is_some() { t("Move to the recycle bin?", "In den Papierkorb legen?") } else { t("Delete permanently?", "Endgültig löschen?") };
        s.push_str(&format!(
            "const v=k=>k.closest('li').dataset.n,p=n=>'?p='+encodeURIComponent((D?D+'/':'')+n);\
function um(k){{const a=v(k),n=prompt({},a);if(n&&n!=a)tu('n',p(a)+'&n='+encodeURIComponent(n))}}\
function weg(k){{const a=v(k);if(confirm(a+'\\n\\n'+{}))tu('l',p(a))}}",
            json_text(t("New name", "Neuer Name")),
            json_text(frage),
        ));
    }
    s.push_str("</script></body></html>");
    aus(&s)
}

fn json_text(s: &str) -> String {
    let mut a = String::from("\"");
    for c in s.chars() {
        match c {
            '"' | '\\' => {
                a.push('\\');
                a.push(c);
            }
            '<' => a.push_str("\\u003c"),
            c if (c as u32) < 0x20 => a.push_str(&format!("\\u{:04x}", c as u32)),
            c => a.push(c),
        }
    }
    a.push('"');
    a
}

/// Wert `name` aus der Abfrage (`a=1&b=2`).
fn abfrage(q: &str, name: &str) -> Option<String> {
    q.split('&').find_map(|p| {
        let (k, v) = p.split_once('=').unwrap_or((p, ""));
        (k == name).then(|| url_dekodieren(v))
    })
}

#[derive(Default)]
struct Zustand {
    quelle: Quelle,
    /// wo der Schalter „Umbenennen und Löschen erlauben“ steht
    schalter: std::cell::Cell<(i32, i32, i32, i32)>,
    /// Z70: Adresse gross über die ganze Breite statt neben dem QR-Code
    gross: bool,
    laden: u32,
    hoch: u32,
    zuletzt: String,
    fehler: Option<String>,
    /// Z164: Umbenennen und Löschen im Browser erlaubt
    aendern: bool,
    /// Z90: empfangen, aber noch nicht gemeldet
    ungemeldet: u32,
    /// letzte empfangene Datei und wann (Hundertstel)
    letzte: (String, u32),
    /// ihr Pfad
    letzter_pfad: String,
}

/// Frist für den ganzen Anfragekopf (langsame Gegenstellen halten sonst
/// das Fenster fest; Review Z61).
const KOPF_FRIST: Duration = Duration::from_secs(10);
/// Frist für das erste Byte: Browser öffnen Verbindungen auf Vorrat, eine
/// leere hielte die nächste Anfrage sonst bis [`KOPF_FRIST`] auf.
const ERSTE_FRIST: Duration = Duration::from_millis(1500);
/// Frist ohne Fortschritt beim Senden und Empfangen.
pub(crate) const STILL_FRIST: Duration = Duration::from_secs(15);

/// Eine angenommene Verbindung über die Socket-Schicht des Kerns (das
/// Programmende schliesst sie auch beim Zwangsbeenden). Gewartet wird in
/// kurzen Schritten; dazwischen wirken „Beenden“ und das Schliessen des
/// Fensters sofort, auch mitten in einer Übertragung.
pub(crate) struct Verbindung {
    pub(crate) nr: u32,
    /// „Beenden“ oder Fenster zu während der Übertragung.
    pub(crate) stopp: bool,
    /// „Gross zeigen“/„QR-Code“ während der Übertragung: wirkt danach.
    umschalten: bool,
    /// Z164: Schalter „Umbenennen und Löschen“ angetippt
    aendern: bool,
    /// Das Fenster wollte während der Übertragung neu gezeichnet werden.
    pub(crate) neu: bool,
    /// Letzter Blick auf die Fensterereignisse.
    geschaut: Instant,
}

impl Verbindung {
    pub(crate) fn neu(nr: u32) -> Self {
        Verbindung { nr, stopp: false, umschalten: false, aendern: false, neu: false, geschaut: Instant::now() }
    }

    /// Kurz warten (1 ms, damit volle Sendepuffer die Rate nicht drücken)
    /// und alle 50 ms die Fensterereignisse ansehen; true = abbrechen.
    pub(crate) fn warten(&mut self) -> bool {
        std::thread::sleep(Duration::from_millis(1));
        if self.geschaut.elapsed() >= Duration::from_millis(50) {
            self.geschaut = Instant::now();
            let mut e = sys::pruefe_ereignis();
            if e == 1 {
                // Neuzeichnen steht an und verdeckte „Beenden“, bis es
                // erledigt ist – das geschieht nach der Übertragung, die
                // Knöpfe zählen aber sofort
                self.neu = true;
                let m = sys::maske(0x06);
                e = sys::pruefe_ereignis();
                sys::maske(m);
            }
            match e {
                2 => while sys::taste() & 0xFF != 1 {},
                3 => match sys::knopf_id() >> 8 {
                    1 | K_STOPP => self.stopp = true,
                    QR_KNOPF => self.umschalten = !self.umschalten,
                    // sofort, auch wenn ein Browser eine Verbindung offen
                    // hält; unter dem Fortschritt ist er nicht zu sehen
                    K_AENDERN if FORTSCHRITT.holen().is_empty() => {
                        self.aendern = true;
                        self.stopp = true;
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        self.stopp
    }

    /// Lesen bis zur Frist; None = Fehler, Abbruch oder Zeit um, Some(0) =
    /// Gegenstelle hat geschlossen.
    fn lesen(&mut self, puffer: &mut [u8], frist: Instant) -> Option<usize> {
        loop {
            match netz::empfangen(self.nr, puffer, netz::MSG_DONTWAIT) {
                Ok(n) => return Some(n),
                Err(EWOULDBLOCK) => {
                    if Instant::now() > frist || self.warten() {
                        return None;
                    }
                }
                Err(_) => return None,
            }
        }
    }

    /// Alles schreiben; false = Fehler, Abbruch oder 15 s ohne Fortschritt.
    pub(crate) fn schreiben(&mut self, daten: &[u8]) -> bool {
        let mut n = 0;
        let mut frist = Instant::now() + STILL_FRIST;
        while n < daten.len() {
            match netz::senden(self.nr, &daten[n..], netz::MSG_DONTWAIT) {
                Ok(k) if k > 0 => {
                    n += k;
                    frist = Instant::now() + STILL_FRIST;
                }
                Ok(_) | Err(EWOULDBLOCK) => {
                    if Instant::now() > frist || self.warten() {
                        return false;
                    }
                }
                Err(_) => return false,
            }
        }
        true
    }
}

/// Z66: Fortschritt einer Übertragung im Fenster (alle 200 ms neu).
struct Fortschritt {
    name: String,
    gesamt: u64,
    hoch: bool,
    /// Platz im Fenster (None: gerade keine Adresse zu sehen)
    lage: Option<Lage>,
    start: Instant,
    gezeigt: Option<Instant>,
}

impl Fortschritt {
    fn neu(name: &str, gesamt: u64, hoch: bool, gross: bool) -> Self {
        let lage = eigene_adresse().map(|_| stand_lage(gross));
        DATEI.setzen(name);
        let mut f = Fortschritt { name: name.to_string(), gesamt, hoch, lage, start: Instant::now(), gezeigt: None };
        f.zeigen(0);
        f
    }

    fn zeigen(&mut self, pos: u64) {
        let fertig = pos >= self.gesamt;
        if !fertig && self.gezeigt.is_some_and(|g| g.elapsed() < Duration::from_millis(200)) {
            return;
        }
        self.gezeigt = Some(Instant::now());
        // (wächst eine Datei beim Senden, bleibt es bei 100 %)
        let prozent = if self.gesamt == 0 { 100 } else { (pos.min(self.gesamt) * 100 / self.gesamt) as u32 };
        let richtung = if self.hoch { "hoch" } else { "herunter" };
        FORTSCHRITT.setzen(&format!("{richtung} {prozent} %"));
        let s = self.start.elapsed().as_secs_f64().max(0.001);
        let tempo = (pos as f64 / 1024.0 / s) as u64;
        TEMPO.store(tempo as u32, core::sync::atomic::Ordering::Relaxed);
        // Feld unter der Adresse, lässt den QR-Code und die Knöpfe frei; wird
        // nach der Übertragung neu gezeichnet
        let Some((x, y, w, h)) = self.lage else { return };
        let f = ui::farben();
        let was = format!("{} {}", if self.hoch { t("Receiving:", "Empfange:") } else { t("Sending:", "Sende:") }, self.name);
        let menge = format!("{prozent} %  ·  {} / {}", groesse_text(pos), groesse_text(self.gesamt));
        let tempo = format!("{tempo} KB/s");
        sys::neuzeichnen(3);
        // (die oberste Zeile darunter ragt über `y` hinaus)
        ui::grund((x, y - 7, w, h + 7));
        sys::malen(|z| {
            ui::z_text(z, x, y + 11, w, Schrift::Text, &was, f.text);
            ui::z_balken(z, f, (x, y + 28, w, 8), (prozent * 10) as i32);
            ui::z_text(z, x, y + 52, w - 90, Schrift::Klein, &menge, f.text2);
            ui::z_rechts(z, x + w, y + 52, 86, Schrift::Klein, &tempo, f.text2);
        });
        sys::neuzeichnen(2);
    }
}

impl Drop for Fortschritt {
    fn drop(&mut self) {
        FORTSCHRITT.setzen("");
    }
}

impl Drop for Verbindung {
    fn drop(&mut self) {
        let _ = netz::schliessen(self.nr);
    }
}

/// Kopf einer Anfrage lesen (bis 8 KB, bis zur Frist): (Kopf, was danach
/// schon im Puffer lag). None = Verbindung zu, zu langsam oder zu lang.
pub(crate) fn kopf_holen(s: &mut Verbindung, frist: Instant) -> Option<(String, Vec<u8>)> {
    let mut kopf = Vec::with_capacity(1024);
    let mut b = [0u8; 1024];
    let erste = frist.min(Instant::now() + ERSTE_FRIST);
    let ende = loop {
        match s.lesen(&mut b, if kopf.is_empty() { erste } else { frist }) {
            None | Some(0) => return None,
            Some(n) => kopf.extend_from_slice(&b[..n]),
        }
        if let Some(i) = kopf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        if kopf.len() > 8192 {
            antwort(s, "431 Request Header Fields Too Large", "text/plain", b"");
            return None;
        }
    };
    let rest = kopf.split_off(ende);
    Some((String::from_utf8_lossy(&kopf).into_owned(), rest))
}

/// Eigene IPv4-Adresse, wenn das WLAN verbunden ist.
pub(crate) fn eigene_adresse() -> Option<String> {
    if let ip @ 1.. = TEST_IP.load(Relaxed) {
        return Some(Ipv4Addr::from(ip).to_string());
    }
    let w = kern::wlan::zustand();
    w.verbunden.then(|| Ipv4Addr::from(w.ip).to_string())
}

pub(crate) fn antwort(s: &mut Verbindung, status: &str, typ: &str, inhalt: &[u8]) {
    let kopf = format!("HTTP/1.1 {status}\r\nContent-Type: {typ}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n\r\n", inhalt.len());
    let _ = s.schreiben(kopf.as_bytes()) && s.schreiben(inhalt);
}

/// Hochladen ablehnen. Der Browser schickt noch (`rest` Bytes): Schlösse die
/// Verbindung sofort, sähe er statt der Antwort nur einen Abbruch.
fn ablehnen(s: &mut Verbindung, mut rest: u64, status: &str, text: &str) {
    antwort(s, status, "text/plain; charset=utf-8", text.as_bytes());
    let frist = Instant::now() + Duration::from_secs(2);
    let mut b = [0u8; 1024];
    while rest > 0 && Instant::now() < frist {
        match s.lesen(&mut b, frist) {
            None | Some(0) => return,
            Some(n) => rest = rest.saturating_sub(n as u64),
        }
    }
}

/// Eine Anfrage bearbeiten (Verbindung danach zu).
fn bearbeiten(s: &mut Verbindung, schluessel: &str, z: &mut Zustand) {
    // was nach dem Kopf schon da ist, gehört zum Inhalt
    let Some((kopf, rest)) = kopf_holen(s, Instant::now() + KOPF_FRIST) else { return };
    let mut zeilen = kopf.lines();
    let erste = zeilen.next().unwrap_or("");
    let mut teile = erste.split(' ');
    let (methode, ziel) = (teile.next().unwrap_or(""), teile.next().unwrap_or(""));
    let laenge: Option<u64> = zeilen.find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.trim().eq_ignore_ascii_case("content-length").then(|| v.trim().parse().ok()).flatten()
    });
    let (pfad, q) = ziel.split_once('?').unwrap_or((ziel, ""));
    let basis = format!("/{schluessel}");
    // Schlüssel prüfen: alles andere ist verboten
    let Some(rest_pfad) = pfad.strip_prefix(&basis) else {
        antwort(s, "403 Forbidden", "text/plain; charset=utf-8", t("Wrong address - see the screen of the device", "Falsche Adresse - siehe Bildschirm des Geräts").as_bytes());
        return;
    };
    match (methode, rest_pfad) {
        ("GET", "") => {
            let kopf = format!("HTTP/1.1 301 Moved Permanently\r\nLocation: {basis}/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            let _ = s.schreiben(kopf.as_bytes());
        }
        ("GET", "/") => {
            let rel = abfrage(q, "d").unwrap_or_default();
            let Some(voll) = z.quelle.pfad(&rel) else {
                antwort(s, "400 Bad Request", "text/plain", b"path");
                return;
            };
            match z.quelle.lesen(&voll) {
                Ok(e) => {
                    // ohne Länge: Die Seite endet mit der Verbindung
                    let kopf = "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nConnection: close\r\nCache-Control: no-store\r\n\r\n";
                    let _ = s.schreiben(kopf.as_bytes()) && seite(z.quelle, &rel, &e, z.aendern, &mut |stueck| s.schreiben(stueck.as_bytes()));
                }
                Err(_) => antwort(s, "404 Not Found", "text/plain; charset=utf-8", kein_ordner(z.quelle).as_bytes()),
            }
        }
        ("GET", "/f") => {
            let rel = abfrage(q, "p").unwrap_or_default();
            let Some(voll) = z.quelle.pfad(&rel).filter(|_| !rel.trim_matches('/').is_empty()) else {
                antwort(s, "400 Bad Request", "text/plain", b"path");
                return;
            };
            senden(s, &voll, z);
        }
        ("PUT", "/u") => {
            let (Some(ordner), Some(name)) = (abfrage(q, "d").and_then(|d| z.quelle.pfad(&d)), abfrage(q, "n").and_then(|n| name_sicher(&n))) else {
                antwort(s, "400 Bad Request", "text/plain", b"name");
                return;
            };
            let Some(laenge) = laenge else {
                antwort(s, "411 Length Required", "text/plain", b"");
                return;
            };
            empfangen(s, &ordner, &name, laenge, rest, z);
        }
        ("POST", "/o" | "/n" | "/l") => {
            let (status, text) = aendern(&rest_pfad[1..], q, z);
            antwort(s, status, "text/plain; charset=utf-8", text.as_bytes());
        }
        _ => antwort(s, "404 Not Found", "text/plain", b""),
    }
}

/// Eintrag, der genau so heisst: Ordner? Das Dateisystem findet einen auch
/// unter „Name.“ oder dem Kurznamen „PAPIER~1“; daran erkennt aber niemand den
/// Papierkorb, und er käme in sich selbst.
fn genau(quelle: Quelle, pfad: &str) -> Option<bool> {
    let (mut ordner, mut art) = (quelle.wurzel().to_string(), true);
    for teil in pfad.strip_prefix(quelle.wurzel())?.split('/').filter(|t| !t.is_empty()) {
        let e = crate::dateimanager::lesen(&ordner).ok()?.into_iter().find(|e| e.name.to_lowercase() == teil.to_lowercase())?;
        ordner = format!("{ordner}/{}", e.name);
        art = e.ordner;
    }
    Some(art)
}

/// Antwort, wenn der Platz nicht reicht.
const VOLL: &str = "507 Insufficient Storage";

/// Z164: Ordner anlegen (`o?d=Ordner&n=Name`), umbenennen (`n?p=Pfad&n=Name`),
/// löschen (`l?p=Pfad`): Status und Text der Antwort.
fn aendern(was: &str, q: &str, z: &mut Zustand) -> (&'static str, String) {
    use crate::dateimanager::{art, beim_korb, eltern, fehlertext, in_papierkorb, loeschen, name_von, papierkorb_von, verbinden};
    const FALSCH: &str = "400 Bad Request";
    const VERBOTEN: &str = "403 Forbidden";
    let pfad = abfrage(q, if was == "o" { "d" } else { "p" }).and_then(|p| z.quelle.pfad(&p));
    let Some(pfad) = pfad.filter(|p| was == "o" || p != z.quelle.wurzel()) else { return (FALSCH, "path".into()) };
    if was != "o" && !z.aendern {
        return (VERBOTEN, t("Allow renaming and deleting on the device first", "Zuerst am Gerät Umbenennen und Löschen erlauben").into());
    }
    let am_geraet = || (VERBOTEN, t("Only on the device", "Nur am Gerät").to_string());
    if was != "o" && (beim_korb(&pfad) || z.quelle.fest(&pfad)) || was == "o" && z.quelle.oberste(&pfad) {
        return am_geraet();
    }
    if was == "o" {
        if z.quelle.platz().is_some_and(|p| p < belegt(0)) {
            return (VOLL, kein_platz(z.quelle));
        }
        z.quelle.anlegen(&pfad);
    }
    match genau(z.quelle, &pfad) {
        Some(ordner) if ordner || was != "o" => {}
        _ => return ("404 Not Found", t("Not found", "Nicht gefunden").into()),
    }
    let mut name = name_von(&pfad).to_string();
    let c = if was == "l" {
        match papierkorb_von(&pfad) {
            Some(korb) => in_papierkorb(&pfad, &korb).map(drop),
            None => loeschen(&pfad),
        }
    } else {
        let gewollt = abfrage(q, "n").unwrap_or_default();
        let Some(neu) = name_sicher(&gewollt).filter(|n| n == gewollt.trim()) else {
            return (FALSCH, t("This name is not possible", "Dieser Name geht nicht").into());
        };
        let ziel = verbinden(&if was == "o" { pfad.clone() } else { eltern(&pfad) }, &neu);
        if beim_korb(&ziel) {
            return am_geraet();
        }
        // (nur anders gross geschrieben ist es dieselbe Datei)
        if art(&ziel).is_some() && (was == "o" || neu.to_lowercase() != name.to_lowercase()) {
            return ("409 Conflict", format!("{neu} {}", t("already exists", "gibt es schon")));
        }
        name = neu;
        match if was == "o" { kern::datei::ordner_erstellen(&ziel) } else { kern::datei::umbenennen(&pfad, &name) } {
            kern::datei::OK => Ok(()),
            c => Err(c),
        }
    };
    let titel = match was {
        "o" => t("New folder:", "Neuer Ordner:"),
        "n" => t("Renamed:", "Umbenannt:"),
        _ => t("Deleted:", "Gelöscht:"),
    };
    sys::debug_text(&format!("Dateiserver: {was} {pfad} ({name}): {c:?}"));
    match c {
        Ok(()) => {
            z.zuletzt = format!("{titel} {name}");
            z.fehler = None;
            ("200 OK", "ok".into())
        }
        Err(c) => ("500 Internal Server Error", fehlertext(c).into()),
    }
}

/// Datei zum Herunterladen schicken.
fn senden(s: &mut Verbindung, voll: &str, z: &mut Zustand) {
    let mut bdfe = [0u8; 40];
    if kern::datei::info(voll, &mut bdfe) != kern::datei::OK || bdfe[0] & 0x10 != 0 {
        // (gelöscht, während die Liste im Browser noch offen stand)
        antwort(s, "404 Not Found", "text/plain; charset=utf-8", t("Not found", "Nicht gefunden").as_bytes());
        return;
    }
    let groesse = u64::from_le_bytes(bdfe[32..40].try_into().unwrap_or([0; 8]));
    let name = voll.rsplit('/').next().unwrap_or("datei");
    let kopf = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {groesse}\r\nContent-Disposition: attachment; filename*=UTF-8''{}\r\nConnection: close\r\n\r\n",
        url_kodieren(name).replace('/', "%2F")
    );
    if !s.schreiben(kopf.as_bytes()) {
        return;
    }
    let mut puffer = vec![0u8; BLOCK];
    let mut pos = 0u64;
    let mut fs = Fortschritt::neu(name, groesse, false, z.gross);
    while pos < groesse {
        let (c, n) = kern::datei::lesen(voll, pos, &mut puffer);
        if (c != kern::datei::OK && c != kern::datei::EOF) || n == 0 || !s.schreiben(&puffer[..n as usize]) {
            break;
        }
        pos += u64::from(n);
        fs.zeigen(pos);
    }
    // Lesefehler oder Abbruch: nicht als gesendet zählen (Review Z61)
    if pos < groesse {
        z.fehler = Some(format!("{} {name}", t("Download aborted:", "Herunterladen abgebrochen:")));
        sys::debug_text(&format!("Dateiserver: Herunterladen abgebrochen {voll} ({pos}/{groesse} B)"));
        return;
    }
    z.laden += 1;
    z.zuletzt = format!("{} {name}", t("Sent:", "Gesendet:"));
    z.fehler = None;
    sys::debug_text(&format!("Dateiserver: gesendet {voll} ({groesse} B)"));
}

/// Hochgeladene Datei schreiben (`laenge` Bytes; `anfang` schon gelesen).
fn empfangen(s: &mut Verbindung, ordner: &str, name: &str, laenge: u64, anfang: Vec<u8>, z: &mut Zustand) {
    let fehlt = laenge.saturating_sub(anfang.len() as u64);
    // in den Papierkorb und an seine Stelle legt nur das Gerät etwas
    if z.quelle.oberste(ordner) || crate::dateimanager::beim_korb(&format!("{ordner}/{name}")) {
        ablehnen(s, fehlt, "403 Forbidden", t("Only on the device", "Nur am Gerät"));
        return;
    }
    if z.quelle.platz().is_some_and(|p| belegt(laenge) > p) {
        z.fehler = Some(format!("{} {name}", t("No space left for:", "Kein Platz mehr für:")));
        sys::debug_text(&format!("Dateiserver: kein Platz für {ordner}/{name} ({laenge} B)"));
        ablehnen(s, fehlt, VOLL, &kein_platz(z.quelle));
        return;
    }
    z.quelle.anlegen(ordner);
    if genau(z.quelle, ordner) != Some(true) {
        ablehnen(s, fehlt, "404 Not Found", kein_ordner(z.quelle));
        return;
    }
    let name = frei(ordner, name);
    let ziel = format!("{ordner}/{name}");
    let (c, _) = kern::datei::erstellen(&ziel, &[]);
    if c != kern::datei::OK {
        ablehnen(s, fehlt, "500 Internal Server Error", crate::dateimanager::fehlertext(c));
        return;
    }
    let mut pos = 0u64;
    let mut puffer = anfang;
    puffer.truncate(laenge.min(BLOCK as u64) as usize);
    puffer.reserve_exact(BLOCK - puffer.len());
    let mut fs = Fortschritt::neu(&name, laenge, true, z.gross);
    // Ok(()) oder: was schiefging, `None` = die Gegenstelle ist weg
    let fertig = loop {
        // ganze Blöcke schreiben: Der Flash löschte sonst für jedes Paket
        // denselben Sektor noch einmal
        let fehlt = laenge - pos - puffer.len() as u64;
        if !puffer.is_empty() && (puffer.len() == BLOCK || fehlt == 0) {
            let (c, n) = kern::datei::schreiben(&ziel, pos, &puffer);
            if c != kern::datei::OK || n as usize != puffer.len() {
                break Err(Some(if c == kern::datei::OK { kern::datei::VOLL } else { c }));
            }
            pos += u64::from(n);
            puffer.clear();
        }
        fs.zeigen(pos + puffer.len() as u64);
        if pos >= laenge {
            break Ok(());
        }
        let ab = puffer.len();
        puffer.resize(ab + fehlt.min((BLOCK - ab) as u64) as usize, 0);
        match s.lesen(&mut puffer[ab..], Instant::now() + STILL_FRIST) {
            None | Some(0) => break Err(None),
            Some(n) => puffer.truncate(ab + n),
        }
    };
    let Err(warum) = fertig else {
        antwort(s, "200 OK", "text/plain", b"ok");
        z.hoch += 1;
        EMPFANGEN.fetch_add(1, Relaxed);
        z.zuletzt = format!("{} {name}", t("Received:", "Empfangen:"));
        z.fehler = None;
        sys::debug_text(&format!("Dateiserver: empfangen {ziel} ({laenge} B)"));
        // vor dem eigenen Fenster steht es schon da
        z.ungemeldet += u32::from(!fenster_vorn());
        z.letzte = (name.clone(), sys::zeitzaehler());
        z.letzter_pfad = ziel;
        return;
    };
    // halbe Datei nicht liegen lassen
    let _ = kern::datei::loeschen(&ziel);
    z.fehler = Some(format!("{} {name}", t("Upload aborted:", "Hochladen abgebrochen:")));
    sys::debug_text(&format!("Dateiserver: Hochladen abgebrochen {ziel} ({pos}/{laenge} B, {warum:?})"));
    if let Some(c) = warum {
        ablehnen(s, laenge - pos - puffer.len() as u64, "500 Internal Server Error", crate::dateimanager::fehlertext(c));
    }
}

/// So viele Dateien kamen seit dem Einschalten an: Wer einen der Ordner zeigt,
/// sieht daran, dass er neu lesen muss.
pub static EMPFANGEN: AtomicU32 = AtomicU32::new(0);

/// Knopf „WLAN-Dateien“ anderer Programme: das Fenster nach vorn oder starten.
pub(crate) fn oeffnen() {
    let pids: Vec<u32> = kern::liste().iter().filter(|p| p.name == "dateiserver" && !p.endet).map(|p| p.pid).collect();
    if let Some(f) = sys::fenster_liste().into_iter().find(|f| pids.contains(&f.pid)) {
        sys::minimieren(2, f.slot as u32);
        return;
    }
    let _ = kern::datei::starten("/sys/dateiserver", "");
}

/// Name im Startmenü und im Titel.
pub(crate) fn name() -> &'static str {
    t("Wi-Fi files", "WLAN-Dateien")
}

/// So lange (Hundertstel) darf bis zur nächsten Datei vergehen.
const GEMEINSAM: u32 = 250;

pub(crate) fn fenster_vorn() -> bool {
    let eigen = kern::eigene_pid().unwrap_or(0);
    sys::fenster_liste().iter().any(|f| f.pid == eigen && f.aktiv && !f.minimiert)
}

/// Z90: Mitteilung über empfangene Dateien, wenn das eigene Fenster gerade
/// nicht vorn ist (dort steht es schon). Kommen mehrere Dateien nacheinander, eine für alle – die
/// Webseite schickt eine ganze Auswahl, und zwanzig Meldungen verdrängten
/// alles andere aus der Liste.
fn empfangen_melden(z: &mut Zustand, sofort: bool) {
    let n = z.ungemeldet;
    if n == 0 || !sofort && sys::zeitzaehler().wrapping_sub(z.letzte.1) < GEMEINSAM {
        return;
    }
    z.ungemeldet = 0;
    if fenster_vorn() {
        return;
    }
    // Anführungszeichen und \\ sind im Aufruf von @notify Sonderzeichen
    // (und er fasst 256 Zeichen: Der Pfad dahinter muss ganz bleiben)
    let mut name = crate::rss::darstellbar(&z.letzte.0).replace(['"', '\\'], "'");
    if name.chars().count() > 40 {
        name = name.chars().take(24).chain("…".chars()).chain(name.chars().skip(name.chars().count() - 15)).collect();
    }
    let text = match n {
        1 => format!("{}\\n{name}", t("File received", "Datei empfangen")),
        _ => format!("{n} {}\\n{} {name}", t("files received", "Dateien empfangen"), t("Last:", "Zuletzt:")),
    };
    // ein Tipp öffnet die Datei, bei mehreren (oder sehr langem Namen) ihren Ordner
    let ziel = if n == 1 && text.len() + z.letzter_pfad.len() < 240 { z.letzter_pfad.as_str() } else { z.letzter_pfad.rsplit_once('/').map_or("", |p| &z.letzter_pfad[..p.0.len() + 1]) };
    let _ = kern::datei::starten("/sys/@notify", &format!("\"{text}\" -tD >{ziel}"));
}

/// Adresse in zwei Teilen zum Abtippen: Rechner und Schlüssel.
fn adresse_teilen(url: &str) -> (&str, &str) {
    let ab = url.find("://").map_or(0, |i| i + 3);
    url[ab..].find('/').map_or((url, ""), |i| url.split_at(ab + i + 1))
}

/// Lauscher der beiden Webserver (auch der Fernbedienung); sonst, was im
/// Fenster steht („was: warum“). Über die Socket-Schicht des Kerns: Das
/// Programmende schliesst ihn auch beim Zwangsbeenden (Review Z61).
pub(crate) fn lauschen(port: u16) -> Result<u32, String> {
    let r = netz::oeffnen(netz::AF_INET4, netz::SOCK_STREAM | netz::SO_NONBLOCK, netz::IPPROTO_TCP).and_then(|nr| {
        let r = netz::binden(nr, SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, port)).and_then(|_| netz::lauschen(nr, 4));
        if r.is_err() {
            let _ = netz::schliessen(nr);
        }
        r.map(|_| nr)
    });
    r.map_err(|e| {
        let grund = if e == netz::fehler::EADDRINUSE {
            t("Port # is already in use. Close other windows and open this one again.", "Port # wird schon benutzt. Andere Fenster schliessen und dieses neu öffnen.").replace('#', &port.to_string())
        } else {
            format!("{} {e}", t("Error", "Fehler"))
        };
        format!("{} {grund}", t("Access is not possible:", "Zugriff geht nicht:"))
    })
}

/// Statt der Adresse: Der Server läuft nicht (`fehler`: „was: warum“) oder
/// das WLAN fehlt. false = nichts davon, nichts gezeichnet.
pub(crate) fn hindernis_zeichnen(verbunden: bool, fehler: Option<&str>) -> bool {
    let l = crate::breit((10, 0, 570, 246 + mehr()));
    let y = if let Some(f) = fehler {
        let (was, warum) = f.split_once(": ").unwrap_or((f, ""));
        crate::netzwerk::leerzustand(l, Zeichen::Warnung, was, warum, true)
    } else if !verbunden {
        let satz = t("PC or phone and this device must be in the same Wi-Fi.", "PC oder Handy und dieses Gerät müssen im selben WLAN sein.");
        crate::netzwerk::leerzustand(l, Zeichen::WlanAus, t("No Wi-Fi", "Kein WLAN"), satz, true)
    } else {
        return false;
    };
    let (ende, m) = (t("Stop", "Beenden"), l.0 + l.2 / 2);
    if fehler.is_some() {
        ui::knopf(K_STOPP, (m - 78, y, 156, 44), Art::Normal, ende);
    } else if !kern::thema::oldschool() {
        // (zu geht es mit dem Kreuz wie überall)
        crate::netzwerk::leerknopf(K_WLAN, l, y, None, t("Set up Wi-Fi", "WLAN einrichten"));
    } else {
        ui::knopf(K_STOPP, (m - 168, y, 156, 44), Art::Normal, ende);
        ui::knopf(K_WLAN, (m - 4, y, 172, 44), Art::Haupt, t("Set up Wi-Fi", "WLAN einrichten"));
    }
    true
}

/// Der QR-Code `q` auf weisser Karte bei `lage`.
pub(crate) fn qr_zeichnen(z: &mut kern::grafik::Zeichner<'_>, q: &crate::qr::Qr, lage: Lage) {
    // immer dunkel auf weiss: viele Handys lesen umgekehrte Codes nicht
    // (Review Z70)
    ui::z_schleier(z, lage, 14, (0xFFFFFF, 256));
    // in Displaypunkten: jedes Modul ist gleich gross
    z.geraet(|z, l| {
        let n = q.groesse as i32;
        let (kx, ky, kw, kh) = lage;
        let s = l.l(((kw - 10) / (n + 8)).max(2)).max(l.l(kw - 10) / (n + 8));
        let (x0, y0) = (l.x(kx) + (l.l(kw) - n * s) / 2, l.y(ky) + (l.l(kh) - n * s) / 2);
        for y in 0..q.groesse {
            // dunkle Module einer Zeile am Stück
            let mut x = 0;
            while x < q.groesse {
                let n = (x..q.groesse).take_while(|&x| q.dunkel(x, y)).count();
                z.fuellen565(x0 + x as i32 * s, y0 + y as i32 * s, n as i32 * s, s, 0);
                x += n + 1;
            }
        }
    });
}

/// Oberer Teil der Seite „im Browser öffnen“ (auch der Fernbedienung): links
/// der QR-Code auf weisser Karte, rechts die Adresse; mit `gross` nur die
/// Adresse über die ganze Breite. Darunter bleibt [`stand_lage`] frei.
pub(crate) fn adresse_zeichnen(url: &str, gross: bool) {
    let f = ui::farben();
    let qr = if gross { None } else { crate::qr::kodieren(url) };
    let (rechner, pfad) = adresse_teilen(url);
    let akzent = kern::thema::akzent_text();
    sys::malen(|z| {
        let wie = t("Open in a browser (same Wi-Fi)", "Im Browser öffnen (selbes WLAN)");
        if gross {
            let (x, _, w, _) = stand_lage(true);
            ui::z_text(z, x, 18, w, Schrift::Klein, wie, f.text2);
            ui::z_text(z, x, 46, w, Schrift::Riesig, rechner, f.text);
            ui::z_text(z, x, 83, w, Schrift::Riesig, pfad, akzent);
            return;
        }
        if let Some(q) = &qr {
            qr_zeichnen(z, q, karte());
        }
        let (x, w) = spalte();
        ui::z_text(z, x, 18, w, Schrift::Klein, wie, f.text2);
        ui::z_schleier(z, (x, 32, w, 66), 14, (f.fuellung.0, f.fuellung.1 * 2 / 3));
        ui::z_text(z, x + 14, 53, w - 28, Schrift::Titel, rechner, f.text);
        ui::z_text(z, x + 14, 78, w - 28, Schrift::Titel, pfad, akzent);
    });
}

/// Zeile mit Punkt davor: grün = läuft bzw. verbunden, sonst blass.
pub(crate) fn z_punkt(z: &mut kern::grafik::Zeichner<'_>, x: i32, cy: i32, w: i32, text: &str, an: bool) {
    let f = ui::farben();
    ui::z_schleier(z, (x, cy - 4, 8, 8), 4, (if an { kern::thema::GRUEN_FLAECHE } else { f.text3 }, 256));
    ui::z_text(z, x + 16, cy, w - 16, Schrift::Text, text, f.text);
}

/// Zugriff, Zähler und das letzte Ergebnis.
fn stand_zeichnen(z: &Zustand, geteilt: bool) {
    let f = ui::farben();
    let (x, y, w, _) = stand_lage(z.gross);
    // Mitten der Zeilen, oben und Höhe des Schalters
    let (oben, (sy, sh), zaehler, zuletzt) = if kern::thema::oldschool() { (7, (15, 32), 53, 70) } else { (5, (12, 40), 56, 72) };
    let zahlen = format!("{} {}   {} {}", t("Downloads:", "Heruntergeladen:"), z.laden, t("Uploads:", "Hochgeladen:"), z.hoch);
    sys::malen(|m| {
        if geteilt {
            let was = match (z.quelle, kern::datei::speicherplatz(INTERN)) {
                (Quelle::Karte, _) => t("SD card only, until this window closes", "Nur SD-Karte, endet mit dem Fenster").to_string(),
                (_, None) => orte::name(INTERN).to_string(),
                _ => format!("{}, {} {}", orte::name(INTERN), platz_text(z.quelle.platz().unwrap_or(0)), t("free", "frei")),
            };
            z_punkt(m, x, y + oben, w, &was, true);
        } else {
            ui::z_zeichen(m, x + 8, y + oben, 16, Zeichen::Warnung, f.orange);
            ui::z_text(m, x + 22, y + oben, w - 22, Schrift::Text, t("No storage, nothing to share", "Kein Speicher, nichts freigegeben"), f.text);
        }
        ui::z_text(m, x, y + zaehler, w, Schrift::Klein, &zahlen, f.text2);
        if let Some(s) = &z.fehler {
            ui::z_zeichen(m, x + 8, y + zuletzt, 16, Zeichen::Warnung, f.orange);
            ui::z_text(m, x + 22, y + zuletzt, w - 22, Schrift::Klein, s, f.text);
        } else if !z.zuletzt.is_empty() {
            ui::z_zeichen(m, x + 8, y + zuletzt, 16, Zeichen::Haken, f.gruen);
            ui::z_text(m, x + 22, y + zuletzt, w - 22, Schrift::Klein, &z.zuletzt, f.text);
        } else if geteilt && z.quelle == Quelle::Intern {
            ui::z_text(m, x, y + zuletzt, w, Schrift::Klein, t("Sharing ends when this window closes.", "Die Freigabe endet mit dem Fenster."), f.text2);
        }
    });
    if geteilt {
        z.schalter.set((x, y + sy, w.min(spalte().1), sh));
        ui::schalter_zeile(K_AENDERN, z.schalter.get(), t("Allow rename and delete", "Umbenennen und Löschen erlauben"), z.aendern, false);
    }
}

fn zeichnen(adresse: Option<&str>, port: u16, schluessel: &str, z: &Zustand, geteilt: bool, fehler_start: Option<&str>) {
    sys::neuzeichnen(1);
    let (fx, fw) = crate::breites_fenster();
    sys::fenster_fuellend((fx, FY, fw, FH + crate::hoeher(24)), 0xF0F0F0, name());
    ui::seite();
    if !hindernis_zeichnen(adresse.is_some(), fehler_start) {
        adresse_zeichnen(&format!("http://{}:{port}/{schluessel}/", adresse.unwrap_or_default()), z.gross);
        stand_zeichnen(z, geteilt);
        let (was, name) = if z.gross { (Zeichen::Qr, t("QR code", "QR-Code")) } else { (Zeichen::Vollbild, t("Show large", "Gross zeigen")) };
        ui::knopf_mit(QR_KNOPF, qr_knopf_lage(), Art::Normal, Some(was), name);
        ui::knopf(K_STOPP, stopp_lage(), Art::Normal, t("Stop", "Beenden"));
    }
    sys::neuzeichnen(2);
}

/// Programm „dateiserver“.
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn programm() {
    // blieb stehen, wenn das Programm mitten in einer Übertragung endete
    FORTSCHRITT.setzen("");
    let port = match TEST_PORT.load(Relaxed) {
        0 => PORT,
        p => p as u16,
    };
    let schluessel = if FESTER_SCHLUESSEL.load(Relaxed) { TEST_SCHLUESSEL.to_string() } else { neuer_schluessel() };
    let lauscher = lauschen(port);
    let sd = crate::dateimanager::lesen(WURZEL).is_ok();
    let geteilt = sd || crate::dateimanager::lesen(INTERN).is_ok();
    let mut z = Zustand { quelle: if geteilt && !sd { Quelle::Intern } else { Quelle::Karte }, ..Zustand::default() };
    let adresse = eigene_adresse;
    let fehler_start = lauscher.as_ref().err().cloned();
    if lauscher.is_ok() {
        SCHLUESSEL.setzen(&schluessel);
    }
    let melden = |z: &Zustand| STAND.setzen(&format!("Server {}, Laden {}, Hochladen {}, {}", if SCHLUESSEL.holen().is_empty() { "aus" } else { "an" }, z.laden, z.hoch, z.zuletzt));
    melden(&z);
    sys::debug_text(&format!("Dateiserver: Port {port}, SD {sd}, {:?}, {:?}", z.quelle, fehler_start));
    let mut ip_vorher = adresse();
    loop {
        match sys::warte_ereignis_max(20) {
            1 => zeichnen(adresse().as_deref(), port, &schluessel, &z, geteilt, fehler_start.as_deref()),
            2 => while sys::taste() & 0xFF != 1 {},
            3 => {
                let id = sys::knopf_id() >> 8;
                if matches!(id, QR_KNOPF | K_AENDERN) {
                    if id == K_AENDERN {
                        ui::schalter_gleiten(z.schalter.get(), !z.aendern);
                    }
                    *(if id == QR_KNOPF { &mut z.gross } else { &mut z.aendern }) ^= true;
                    zeichnen(adresse().as_deref(), port, &schluessel, &z, geteilt, fehler_start.as_deref());
                } else if id == K_WLAN {
                    crate::einstellungen::oeffnen("wifi");
                } else if matches!(id, 1 | K_STOPP) {
                    empfangen_melden(&mut z, true);
                    if let Ok(l) = lauscher {
                        let _ = netz::schliessen(l);
                    }
                    SCHLUESSEL.setzen("");
                    return;
                }
            }
            _ => {}
        }
        empfangen_melden(&mut z, false);
        // WLAN kam oder ging: Adresse neu zeigen
        let ip = adresse();
        if ip != ip_vorher {
            ip_vorher = ip;
            zeichnen(ip_vorher.as_deref(), port, &schluessel, &z, geteilt, fehler_start.as_deref());
        }
        let Ok(l) = lauscher else { continue };
        if let Ok((nr, _)) = netz::annehmen(l) {
            let mut v = Verbindung::neu(nr);
            bearbeiten(&mut v, &schluessel, &mut z);
            let stopp = v.stopp && !v.aendern;
            z.gross ^= v.umschalten;
            z.aendern ^= v.aendern;
            drop(v);
            if stopp {
                // „Beenden“ während einer Übertragung
                empfangen_melden(&mut z, true);
                let _ = netz::schliessen(l);
                SCHLUESSEL.setzen("");
                return;
            }
            melden(&z);
            zeichnen(ip_vorher.as_deref(), port, &schluessel, &z, geteilt, fehler_start.as_deref());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Port besetzt: Ein Satz sagt, was zu tun ist (auch in der Fernbedienung).
    #[test]
    fn port_schon_benutzt() {
        let wer = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
        let port = wer.local_addr().unwrap().port();
        assert_eq!(lauschen(port), Err(format!("Access is not possible: Port {port} is already in use. Close other windows and open this one again.")));
    }

    /// Z85: Was die Glas-Insel von einer Übertragung zeigt.
    #[test]
    fn uebertragung_fuer_die_insel() {
        FORTSCHRITT.setzen("");
        assert!(uebertragung().is_none());
        DATEI.setzen("Ferien 2026.jpg");
        TEMPO.store(850, core::sync::atomic::Ordering::Relaxed);
        for (s, hoch, prozent) in [("hoch 45 %", true, 45), ("herunter 100 %", false, 100)] {
            FORTSCHRITT.setzen(s);
            let u = uebertragung().unwrap();
            assert_eq!((u.name.as_str(), u.hoch, u.prozent, u.tempo.as_str()), ("Ferien 2026.jpg", hoch, prozent, "850 KB/s"));
        }
        FORTSCHRITT.setzen("");
        assert!(uebertragung().is_none());
    }

    /// Intern sind nur die Ordner für eigene Dateien zu erreichen.
    #[test]
    fn intern_nur_eigene_ordner() {
        let p = |rel| Quelle::Intern.pfad(rel);
        assert_eq!(p(""), Some("/rd/1".into()));
        assert_eq!(p("musik/a b.mp3"), Some("/rd/1/Musik/a b.mp3".into()));
        assert_eq!(p("/Notizen/"), Some("/rd/1/Notizen".into()));
        for rel in ["settings", "settings/wlan.ini", "SETTIN~1", "MUSIK~1", "Musik.", "Musik ", "welt.bin", "doom/a.sav", "netsurf", "ESP32-OS/Papierkorb", "Musik/../settings", "Musik/.. /settings", "./settings", "//settings"] {
            assert_eq!(p(rel), None, "{rel}");
        }
        assert!(Quelle::Intern.oberste("/rd/1") && !Quelle::Karte.oberste("/sd0/1"));
        assert!(ORDNER.iter().all(|o| !orte::des_systems(&format!("{INTERN}/{}", o.0))));
        assert!(Quelle::Intern.fest("/rd/1/Musik") && !Quelle::Intern.fest("/rd/1/Musik/a") && !Quelle::Karte.fest("/sd0/1/Musik"));
        // Guition (768 KB) und Waveshare (16 MB)
        assert_eq!((reserve(768 << 10), reserve(16 << 20)), (128 << 10, 1 << 20));
        assert_eq!((belegt(0), belegt(1), belegt(4096), belegt(4097)), (4096, 8192, 8192, 12288));
        assert_eq!(belegt(u64::MAX), u64::MAX);
    }

    #[test]
    fn pfade_namen_kodierung() {
        assert_eq!(pfad_sicher(""), Some("/sd0/1".into()));
        assert_eq!(pfad_sicher("/Musik//a b/"), Some("/sd0/1/Musik/a b".into()));
        assert_eq!(pfad_sicher("a/../../sys"), None);
        assert_eq!(pfad_sicher("a/.. /.../sys"), None);
        assert_eq!(pfad_sicher("a\\b"), None);
        assert_eq!(pfad_sicher("c:"), None);
        assert_eq!(name_sicher("C:\\Users\\x\\Bild 1.png"), Some("Bild 1.png".into()));
        assert_eq!(name_sicher("../.."), None);
        assert_eq!(name_sicher("  "), None);
        assert_eq!(name_sicher("Warum? 3:0 \"live\".mp3"), Some("Warum_ 3_0 _live_.mp3".into()));
        let lang = name_sicher(&format!("{}.mp3", "ü".repeat(200))).unwrap();
        assert!(lang.chars().count() == 120 && lang.ends_with("ü.mp3"), "{lang}");
        assert_eq!(name_sicher(&"x".repeat(200)).unwrap().len(), 120);
        assert_eq!(name_sicher(".gitignore"), Some(".gitignore".into()));
        assert_eq!(url_dekodieren("a%20b+c%C3%BC%2"), "a b cü%2");
        assert_eq!(url_dekodieren("%zz"), "%zz");
        assert_eq!(url_kodieren("Mein Ordner/ä&b"), "Mein%20Ordner/%C3%A4%26b");
        assert_eq!(url_dekodieren(&url_kodieren("x y/ü?&=#")), "x y/ü?&=#");
        assert_eq!(abfrage("d=a%2Fb&n=x", "d"), Some("a/b".into()));
        assert_eq!(abfrage("d=a", "n"), None);
        assert_eq!(json_text("a\"</script>"), "\"a\\\"\\u003c/script>\"");
        assert_eq!(html("<a href='x'>&"), "&lt;a href=&#39;x&#39;&gt;&amp;");
        let k = neuer_schluessel();
        assert_eq!(k.len(), 8);
        assert!(k.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()));
        assert_eq!(groesse_text(1536), "1.5 KB");
    }
}
