//! Z46: Netzwerk-Werkzeuge für das eigene Netz. Fünf Reiter:
//!
//! - „Info“: eigene Adresse, Maske, Gateway, DNS, MAC, Netz, Signal, Kanal;
//!   „Prüfen“ testet, ob das Internet erreichbar ist (TCP 1.1.1.1:443).
//! - „Ping“: zehn Versuche zum Ziel (Name oder IP, Standard: Gateway). Ein
//!   echter ICMP-Ping geht über `std::net` nicht; gemessen wird die Zeit
//!   für den TCP-Verbindungsaufbau auf Port 80 – eine Ablehnung zählt als
//!   Antwort (das Gerät ist da). So steht es auch in der App.
//! - „Geräte“: sucht im eigenen /24-Netz Geräte (TCP 80, kurze Wartezeit,
//!   Antwort oder Ablehnung = Gerät da). Antippen prüft seine Ports.
//! - „Ports“: übliche Ports eines Ziels (offen/zu).
//! - „Tempo“ (Z126): Laden, Senden und Reaktionszeit der
//!   Internet-Verbindung ([`crate::tempo`]).
//!
//! Geräte- und Portsuche nur für private Adressen (eigenes Netz) – keine
//! fremden Rechner. Lange Abläufe zeichnen zwischendurch; „Stopp“ hält sie
//! an, und jeder andere Knopf auch: Er gilt danach gleich.

use crate::ui::{self, Art, Bildlauf, Lage, Schrift, Zeichen};
use kern::sprache::t;
use kern::sys;
use std::cell::Cell;
use std::net::{Ipv4Addr, SocketAddrV4, TcpStream};
use std::sync::atomic::{AtomicU16, AtomicU32, Ordering};
use std::time::{Duration, Instant};

// Fenster (Bildschirmkoordinaten) – Arbeitsbereich 590 × 253
pub const FY: i32 = 4;
pub const FH: i32 = 306;

/// Reiter (Arbeitsbereich)
const REITER: Lage = (10, 6, 332, 44);
/// Feld mit dem Ziel (Ping, Ports) bzw. Stand der Suche (Geräte)
const ZIEL: Lage = (350, 6, 150, 44);
const START: Lage = (508, 6, 72, 44);
fn inhalt_ganz() -> Lage {
    crate::kopf_breit((10, 58, 570, 186 + crate::kopf_hoeher(16)))
}
/// Höhe einer Gerätezeile; die Liste rollt mit dem Finger
const ZEILE_H: i32 = 48;

/// Reiter: Info, Ping, Geräte, Ports, Tempo
pub const K_REITER: u32 = 10;
pub const K_ZIEL: u32 = 20;
pub const K_START: u32 = 21;
/// „WLAN einrichten“ (Info ohne WLAN)
pub const K_WLAN: u32 = 22;
/// Gerätezeilen (K_GERAET + Index)
pub const K_GERAET: u32 = 100;

/// Übliche Ports (Nummer, Dienst).
pub const PORTS: [(u16, &str); 16] = [
    (21, "FTP"),
    (22, "SSH"),
    (23, "Telnet"),
    (53, "DNS"),
    (80, "HTTP"),
    (139, "NetBIOS"),
    (443, "HTTPS"),
    (445, "SMB"),
    (554, "RTSP"),
    (631, "IPP"),
    (1883, "MQTT"),
    (3389, "RDP"),
    (5000, "UPnP"),
    (8080, "HTTP-alt"),
    (8443, "HTTPS-alt"),
    (9100, "Print"),
];

/// Port für Ping und Gerätesuche (Testhaken: am PC antwortet ein
/// geschlossener Port erst nach Sekunden, der Test lauscht selbst).
pub static PRUEF_PORT: AtomicU16 = AtomicU16::new(80);
/// Testhaken: zusätzlicher Port in der Portliste (0 = keiner).
pub static ZUSATZ_PORT: AtomicU16 = AtomicU16::new(0);
/// Testhaken: Suchbereich statt des eigenen /24 (erste IP und Anzahl;
/// Anzahl 0 = eigenes Netz). Tests suchen nur in 127.0.0.x, nie im echten
/// Netz. Zwei 32-Bit-Werte: RISC-V-32 hat keine 64-Bit-Atomics.
static TEST_START: AtomicU32 = AtomicU32::new(0);
static TEST_ANZAHL: AtomicU32 = AtomicU32::new(0);

pub fn test_bereich_setzen(start: [u8; 4], anzahl: u8) {
    TEST_START.store(u32::from_be_bytes(start), Ordering::Relaxed);
    TEST_ANZAHL.store(anzahl as u32, Ordering::Relaxed);
}

static ZULETZT: crate::Textmerker = crate::Textmerker::neu();

/// Zustand für die Tests: „Offen …, Reiter R, Ping …, Ziel Z, Geräte …“.
pub fn zuletzt() -> String {
    ZULETZT.holen()
}

/// Private Adresse (eigenes Netz): 10/8, 172.16/12, 192.168/16, 127/8,
/// 169.254/16.
pub fn privat(ip: [u8; 4]) -> bool {
    let a = Ipv4Addr::from(ip);
    a.is_private() || a.is_loopback() || a.is_link_local()
}

/// Mittel, kleinste und grösste Zeit (ms) und Verlust in Prozent.
pub fn auswerten(zeiten: &[Option<u32>]) -> Option<(u32, u32, u32, u32)> {
    if zeiten.is_empty() {
        return None;
    }
    let ok: Vec<u32> = zeiten.iter().flatten().copied().collect();
    let verlust = ((zeiten.len() - ok.len()) * 100 / zeiten.len()) as u32;
    if ok.is_empty() {
        return Some((0, 0, 0, verlust));
    }
    let mittel = ok.iter().sum::<u32>() / ok.len() as u32;
    Some((mittel, *ok.iter().min().unwrap_or(&0), *ok.iter().max().unwrap_or(&0), verlust))
}

/// Ergebnis eines Verbindungsversuchs.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Antwort {
    /// Verbunden (Port offen) nach ms
    Offen(u32),
    /// Abgelehnt (Gerät da, Port zu) nach ms
    Zu(u32),
    /// Keine Antwort
    Still,
}

fn versuch(ip: [u8; 4], port: u16, warten: Duration) -> Antwort {
    let start = Instant::now();
    let r = kern::geschuetzt(|| TcpStream::connect_timeout(&SocketAddrV4::new(Ipv4Addr::from(ip), port).into(), warten).map(drop));
    let ms = start.elapsed().as_millis().min(u32::MAX as u128) as u32;
    match r {
        Ok(_) => Antwort::Offen(ms),
        Err(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => Antwort::Zu(ms),
        Err(_) => Antwort::Still,
    }
}

fn ip_text(ip: [u8; 4]) -> String {
    Ipv4Addr::from(ip).to_string()
}

#[derive(Default)]
struct Werkzeug {
    reiter: u8,
    ziel: String,
    /// Ping: Zeiten der Versuche (None = keine Antwort)
    ping: Vec<Option<u32>>,
    ping_ip: Option<[u8; 4]>,
    /// Geräte: (IP, ms)
    geraete: Vec<([u8; 4], u32)>,
    fortschritt: Option<(u32, u32)>,
    /// schon einmal gesucht
    gesucht: bool,
    lauf: Cell<Bildlauf>,
    /// Ports: (Port, Dienst, Antwort) – None = noch nicht geprüft
    ports: Vec<(u16, &'static str, Option<Antwort>)>,
    ports_ip: Option<[u8; 4]>,
    internet: Option<Option<u32>>,
    /// Internet wird gerade geprüft
    prueft: bool,
    /// was nicht ging
    meldung: Option<String>,
    tempo: crate::tempo::Tempo,
    /// ein langer Ablauf läuft (Start wird zu „Stopp“)
    laeuft: bool,
}

pub(crate) use ui::leerzustand;

/// Der eine Knopf unter einem [`leerzustand`].
pub(crate) fn leerknopf(id: u32, (x, _, w, _): Lage, y: i32, was: Option<Zeichen>, text: &str) {
    // lange Texte behalten Luft an den Seiten
    let b = (kern::glatt::breite(Schrift::TextFett, text) + if was.is_some() { 64 } else { 40 }).max(180);
    ui::knopf_mit(id, (x + (w - b) / 2, y, b, 44), Art::Haupt, was, text);
}

/// Platz für den Inhalt unter den Reitern (über einer Meldung).
fn inhalt(w: &Werkzeug) -> Lage {
    let (x, y, b, h) = inhalt_ganz();
    (x, y, b, if w.meldung.is_some() { h - 44 } else { h })
}

fn info_zeichnen(w: &Werkzeug, knoepfe: bool) {
    let f = ui::farben();
    let z = kern::wlan::zustand();
    let (internet, farbe) = match w.internet {
        _ if w.prueft => (t("checking...", "wird geprüft...").to_string(), f.text2),
        None => (t("not checked yet", "noch nicht geprüft").to_string(), f.text2),
        Some(Some(ms)) => (format!("{} ({ms} ms)", t("reachable", "erreichbar")), f.gruen),
        Some(None) => (t("not reachable", "nicht erreichbar").to_string(), f.orange),
    };
    let (x, y, b, h) = inhalt_ganz();
    if !z.verbunden {
        let satz = t("Connect to see address, signal and devices.", "Verbinden, um Adresse, Signal und Geräte zu sehen.");
        let stand = w.prueft || w.internet.is_some();
        let ky = leerzustand((x, y - 4, b, if stand { h - 16 } else { h }), Zeichen::WlanAus, t("No Wi-Fi", "Kein WLAN"), satz, true);
        if knoepfe {
            leerknopf(K_WLAN, inhalt_ganz(), ky, None, t("Set up Wi-Fi", "WLAN einrichten"));
        }
        if stand {
            ui::mitte(x, y + h - 8, b, Schrift::Klein, &format!("Internet: {internet}"), farbe);
        }
        return;
    }
    let mac = z.mac.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":");
    let signal = format!("{} dBm, {} {}{}", crate::minus(&z.rssi.to_string()), t("channel", "Kanal"), z.kanal, if z.he { ", Wi-Fi 6" } else { "" });
    let felder = [
        (t("Network", "Netz"), kern::wlan::verbunden_mit().unwrap_or_default(), f.text),
        ("Signal", signal, f.text),
        (t("Address", "Adresse"), ip_text(z.ip), f.text),
        (t("Netmask", "Netzmaske"), ip_text(z.maske), f.text),
        ("Gateway", ip_text(z.gateway), f.text),
        ("DNS", ip_text(z.dns), f.text),
        ("MAC", mac, f.text),
        ("Internet", internet, farbe),
    ];
    sys::malen(|m| {
        ui::z_karte(m, f, inhalt_ganz());
        for (i, (name, wert, farbe)) in felder.iter().enumerate() {
            let (sp, ze) = (i as i32 % 2, i as i32 / 2);
            let (fx, fy) = (x + 16 + sp * b / 2, y + 1 + ze * (h - 2) / 4 + crate::hoeher(4) / 2);
            ui::z_text(m, fx, fy + 14, b / 2 - 28, Schrift::Klein, name, f.text2);
            ui::z_text(m, fx, fy + 32, b / 2 - 28, Schrift::Text, wert, *farbe);
            if sp == 0 && ze > 0 {
                ui::z_linie(m, f, x + 16, y + 1 + ze * (h - 2) / 4, b - 32);
            }
        }
    });
}

/// „Ziel: Name (IP)“ über Ping und Ports, rechts ein kurzer Stand.
fn ziel_zeile(ziel: &str, ip: Option<[u8; 4]>, stand: &str) {
    let f = ui::farben();
    let s = match ip {
        Some(ip) if ip_text(ip) != ziel => format!("{} {ziel} ({})", t("Target:", "Ziel:"), ip_text(ip)),
        _ => format!("{} {ziel}", t("Target:", "Ziel:")),
    };
    let (x, y, b, _) = inhalt_ganz();
    let platz = kern::glatt::breite(Schrift::Klein, stand) + 4;
    sys::malen(|z| {
        ui::z_text(z, x + 4, y + 11, b - platz - 14, Schrift::TextFett, &s, f.text);
        ui::z_rechts(z, x + b - 4, y + 11, platz, Schrift::Klein, stand, f.text2);
    });
}

/// Zeit (ms), bei der ein Balken die volle Höhe hat: die nächste runde
/// Stufe über dem langsamsten Versuch.
fn ping_stufe(max: u32) -> u32 {
    [20, 50, 100, 200, 500].into_iter().find(|&s| max <= s).unwrap_or(1000)
}

fn ping_zeichnen(w: &Werkzeug) {
    let f = ui::farben();
    let (x, y, b, h) = inhalt(w);
    let port = PRUEF_PORT.load(Ordering::Relaxed);
    let Some((mittel, min, max, verlust)) = auswerten(&w.ping) else {
        let satz = format!("{} {port}).", t("Start times ten TCP connections (port", "Start misst zehnmal den TCP-Verbindungsaufbau (Port"));
        leerzustand((x, y, b, h), Zeichen::Puls, t("No measurement yet", "Noch keine Messung"), &satz, false);
        return;
    };
    ziel_zeile(&w.ziel, w.ping_ip, "");
    ui::text(x + 4, y + 30, b - 8, Schrift::Klein, &format!("{} {port})", t("Time to open a TCP connection (port", "Zeit für den TCP-Verbindungsaufbau (Port")), f.text2);
    let (y, h) = (y + 44, h - 44);
    let stufe = ping_stufe(max) as i32;
    // links ein Balken je Versuch, rechts die Auswertung
    let (bb, bx) = (398, x + 408);
    let zahlen: Vec<String> = w.ping.iter().map(|p| p.map_or_else(|| crate::minus("-"), |ms| ms.to_string())).collect();
    // (ohne Antwort gibt es keine Zeit: „0 ms“ läse sich wie eine gute)
    let ms = |v: u32| if verlust == 100 { crate::minus("-") } else { format!("{v} ms") };
    let werte = [
        (t("Average", "Mittel"), ms(mittel), f.text),
        ("Minimum", ms(min), f.text),
        ("Maximum", ms(max), f.text),
        (t("Loss", "Verlust"), format!("{verlust} %"), if verlust == 0 { f.gruen } else { f.orange }),
    ];
    sys::malen(|z| {
        ui::z_karte(z, f, (x, y, bb, h));
        let (unten, voll) = (y + h - 26, h - 26 - 12);
        ui::z_linie(z, f, x + 12, unten, bb - 24);
        for (i, (p, s)) in w.ping.iter().zip(&zahlen).enumerate() {
            let px = x + 10 + i as i32 * 38;
            let (hoch, farbe) = match p {
                Some(ms) => ((*ms as i32).min(stufe) * voll / stufe, (kern::thema::akzent(), 256)),
                None => (voll, (f.orange, 60)),
            };
            let hoch = hoch.max(4);
            ui::z_schleier(z, (px + 7, unten - hoch, 24, hoch), 4, farbe);
            ui::z_mitte(z, px, unten + 13, 38, Schrift::Klein, s, f.text2);
        }
        ui::z_karte(z, f, (bx, y, x + b - bx, h));
        for (i, (name, wert, farbe)) in werte.iter().enumerate() {
            let cy = y + 5 + (h - 10) * (2 * i as i32 + 1) / 8;
            ui::z_text(z, bx + 14, cy, 78, Schrift::Klein, name, f.text2);
            ui::z_rechts(z, x + b - 14, cy, 70, Schrift::TextFett, wert, *farbe);
            if i > 0 {
                ui::z_linie(z, f, bx + 14, y + 5 + (h - 10) * i as i32 / 4, x + b - bx - 28);
            }
        }
    });
}

/// Rechts neben den Reitern: Zahl der Geräte oder Fortschritt der Suche.
fn geraete_kopf(w: &Werkzeug) {
    let f = ui::farben();
    let (x, y, b, h) = crate::kopf_rechts(ZIEL);
    let s = match w.fortschritt {
        Some((i, n)) => format!("{} {i}/{n}", t("Searching", "Suche")),
        None if !w.gesucht => return,
        None => format!("{}: {}", t("Found", "Gefunden"), w.geraete.len()),
    };
    sys::malen(|z| match w.fortschritt {
        Some((i, n)) => {
            ui::z_text(z, x + 4, y + 14, b - 8, Schrift::Klein, &s, f.text2);
            ui::z_balken(z, f, (x + 4, y + 28, b - 8, 6), (i * 1000 / n.max(1)) as i32);
        }
        None => {
            ui::z_mitte(z, x, y + h / 2, b, Schrift::Klein, &s, f.text2);
        }
    });
}

fn geraete_zeichnen(w: &Werkzeug) {
    let l = inhalt(w);
    if w.geraete.is_empty() {
        let (titel, satz) = if w.fortschritt.is_some() {
            (t("Searching your network", "Suche im eigenen Netz"), t("Devices appear here as they answer.", "Geräte erscheinen hier, sobald sie antworten."))
        } else if w.gesucht {
            (t("No devices found", "Keine Geräte gefunden"), t("Some devices do not answer this kind of request.", "Manche Geräte antworten auf solche Anfragen nicht."))
        } else {
            (t("Not searched yet", "Noch nicht gesucht"), t("Search finds the devices in your own network.", "Suchen findet die Geräte im eigenen Netz."))
        };
        leerzustand(l, Zeichen::Suche, titel, satz, false);
        return;
    }
    sys::malen(|m| ui::z_karte(m, ui::farben(), l));
    mit_geraeten(w, |r, lauf, malen| r.zeichnen(lauf, malen));
}

/// Die Geräteliste als Rollfläche.
fn mit_geraeten<R>(w: &Werkzeug, f: impl FnOnce(&ui::Rollbild<'_>, &mut Bildlauf, &mut dyn FnMut(&ui::Teil)) -> R) -> R {
    let l = inhalt(w);
    let grund = ui::karte_grund(l);
    let r = ui::Rollbild::neu(l, w.geraete.len() as i32 * ZEILE_H).zeilen(0, ZEILE_H).leiste((l.0 + l.2 - 6, l.1 + 10, 3, l.3 - 20), 0).grund(&grund);
    let z = kern::wlan::zustand();
    let mut lauf = w.lauf.get();
    let e = f(&r, &mut lauf, &mut |teil| geraete_malen(w, &z, teil));
    w.lauf.set(lauf);
    e
}

fn geraete_malen(w: &Werkzeug, z: &kern::wlan::Zustand, teil: &ui::Teil) {
    let f = ui::farben();
    let (x, _, b, _) = teil.sicht;
    for (i, y) in teil.zeilen(w.geraete.len(), ZEILE_H) {
        let (ip, ms) = w.geraete[i];
        let rolle = if ip == z.ip && z.verbunden {
            t("this device", "dieses Gerät")
        } else if ip == z.gateway && z.verbunden {
            "Router"
        } else {
            ""
        };
        let (ip, ms, cy) = (ip_text(ip), format!("{ms} ms"), y + ZEILE_H / 2);
        sys::malen(|m| {
            if i > 0 {
                ui::z_linie(m, f, x + 16, y, b - 32);
            }
            ui::z_text(m, x + 16, cy, 150, Schrift::Text, &ip, f.text);
            ui::z_text(m, x + 180, cy, 120, Schrift::Klein, rolle, kern::thema::akzent_text());
            ui::z_rechts(m, x + 430, cy, 90, Schrift::Klein, &ms, f.text2);
            ui::z_rechts(m, x + b - 38, cy, 80, Schrift::Klein, "Ports", f.text2);
            ui::z_zeichen(m, x + b - 24, cy, 16, Zeichen::Vor, f.text3);
        });
        teil.ziel(K_GERAET + i as u32, (x, y, b, ZEILE_H));
    }
}

/// Beim Wischen (Ereignis 6): Nur die Geräteliste rollt.
fn wischen(w: &Werkzeug) {
    if w.reiter == 2 && !w.geraete.is_empty() {
        mit_geraeten(w, |r, lauf, malen| r.rollen(lauf, malen));
    } else {
        sys::rollen();
    }
}

fn ports_zeichnen(w: &Werkzeug) {
    let f = ui::farben();
    let (x, y, b, h) = inhalt(w);
    let zahl = |was: fn(Antwort) -> bool| w.ports.iter().filter(|p| p.2.is_some_and(was)).count();
    let mut stand = format!("{} {}, {} {}", zahl(|a| matches!(a, Antwort::Offen(_))), t("open", "offen"), zahl(|a| matches!(a, Antwort::Zu(_))), t("closed", "zu"));
    let still = zahl(|a| a == Antwort::Still);
    if still > 0 {
        stand += &format!(", {still} {}", t("without answer", "ohne Antwort"));
    }
    if w.ports.is_empty() {
        leerzustand((x, y, b, h), Zeichen::Schloss, t("Not checked yet", "Noch nicht geprüft"), t("Start checks 16 common ports of the target.", "Start prüft 16 übliche Ports des Ziels."), false);
        return;
    }
    let geprueft = w.ports_ip.map(ip_text);
    ziel_zeile(geprueft.as_deref().unwrap_or(&w.ziel), None, &stand);
    let (y, h) = (y + 26, h - 26);
    let spalten = if w.ports.len() > 16 { 5 } else { 4 };
    let zeilen = (w.ports.len() as i32 + spalten - 1) / spalten;
    let (fw, fh) = ((b + 6) / spalten, (h + 6) / zeilen);
    let nummern: Vec<String> = w.ports.iter().map(|p| p.0.to_string()).collect();
    sys::malen(|z| {
        for (i, ((_, name, antwort), nr)) in w.ports.iter().zip(&nummern).enumerate() {
            let (px, py) = (x + i as i32 % spalten * fw, y + i as i32 / spalten * fh);
            let offen = matches!(antwort, Some(Antwort::Offen(_)));
            let (s, farbe) = match antwort {
                Some(Antwort::Offen(_)) => (t("open", "offen"), f.gruen),
                Some(Antwort::Zu(_)) => (t("closed", "zu"), f.text2),
                Some(Antwort::Still) => (t("silent", "still"), f.text3),
                None => ("…", f.text2),
            };
            let grund = if offen { (f.gruen, if f.dunkel { 72 } else { 48 }) } else { (f.fuellung.0, f.fuellung.1 / 2) };
            ui::z_schleier(z, (px, py, fw - 6, fh - 6), 9, grund);
            let (oben, unten) = (py + (fh - 6) / 2 - 7, py + (fh - 6) / 2 + 9);
            ui::z_text(z, px + 10, oben, 50, Schrift::TextFett, nr, f.text);
            ui::z_rechts(z, px + fw - 16, oben, 52, if offen { Schrift::KleinFett } else { Schrift::Klein }, s, farbe);
            ui::z_text(z, px + 10, unten, fw - 26, Schrift::Klein, name, f.text2);
        }
    });
}

/// Zustand für die Tests.
fn melden(w: &Werkzeug) {
    let offen: Vec<String> = w.ports.iter().filter(|p| matches!(p.2, Some(Antwort::Offen(_)))).map(|p| p.0.to_string()).collect();
    // kurz halten (der Merker fasst nur wenige Zeichen): offene Ports zuerst
    ZULETZT.setzen(&format!(
        "Offen {}, Reiter {}, Ping {}/{}, Ziel {}, Geräte {}",
        offen.join(" "),
        w.reiter,
        w.ping.iter().flatten().count(),
        w.ping.len(),
        w.ziel,
        w.geraete.iter().map(|(ip, _)| ip_text(*ip)).collect::<Vec<_>>().join(" ")
    ));
}

/// Was unter den Reitern steht; `knoepfe`: auch die Knöpfe darin anlegen.
#[cfg_attr(target_os = "espidf", optimize(size))]
fn inhalt_zeichnen(w: &Werkzeug, knoepfe: bool) {
    match w.reiter {
        0 => info_zeichnen(w, knoepfe),
        1 => ping_zeichnen(w),
        2 => {
            geraete_kopf(w);
            geraete_zeichnen(w);
        }
        4 => crate::tempo::zeichnen(&w.tempo, inhalt(w)),
        _ => ports_zeichnen(w),
    }
    if let Some(m) = &w.meldung {
        let (x, y, b, h) = inhalt_ganz();
        ui::meldung((x, y + h - 36, b, 36), m, false);
    }
    melden(w);
}

fn reiternamen() -> [&'static str; 5] {
    ["Info", "Ping", t("Devices", "Geräte"), "Ports", t("Speed", "Tempo")]
}

fn zeichnen(w: &Werkzeug) {
    sys::neuzeichnen(1);
    let (fx, fw) = crate::breites_fenster();
    sys::fenster_fuellend((fx, FY, fw, FH + crate::hoeher(24)), 0xF0F0F0, t("Network tools", "Netzwerk-Tools"));
    ui::seite();
    let f = ui::farben();
    ui::reiter(K_REITER, crate::kopf_breit(REITER), &reiternamen(), w.reiter as usize);
    if matches!(w.reiter, 1 | 3) {
        // Feld mit dem Ziel; Antippen ändert es
        let (x, y, b, h) = crate::kopf_rechts(ZIEL);
        sys::malen(|z| {
            ui::z_schleier(z, (x, y, b, h), ui::KNOPF_R, f.fuellung);
            // (eine lange Adresse kleiner statt abgeschnitten)
            let stil = if kern::glatt::breite(Schrift::Text, &w.ziel) <= b - 40 { Schrift::Text } else { Schrift::Klein };
            ui::z_text(z, x + 12, y + h / 2, b - 40, stil, &w.ziel, f.text);
            ui::z_zeichen(z, x + b - 18, y + h / 2, 16, Zeichen::Stift, f.text2);
        });
        ui::ziel(K_ZIEL, crate::kopf_rechts(ZIEL));
    }
    let start = match w.reiter {
        _ if w.laeuft => t("Stop", "Stopp"),
        0 => t("Check", "Prüfen"),
        2 => t("Search", "Suchen"),
        _ => "Start",
    };
    // ohne WLAN führt „WLAN einrichten“ weiter
    let haupt = (w.reiter != 0 || kern::wlan::zustand().verbunden) && !w.laeuft;
    ui::knopf(K_START, crate::kopf_rechts(START), if haupt { Art::Haupt } else { Art::Normal }, start);
    inhalt_zeichnen(w, true);
    sys::neuzeichnen(2);
}

/// Zwischenstand eines langen Ablaufs: nur der Inhalt, die Knöpfe bleiben.
fn zwischenstand(w: &Werkzeug) {
    sys::neuzeichnen(3);
    ui::grund(inhalt_ganz());
    if w.reiter == 2 {
        ui::grund(crate::kopf_rechts(ZIEL));
        // (die Liste legt ihre Knöpfe neu an)
        sys::knoepfe_weg(inhalt_ganz());
    }
    inhalt_zeichnen(w, false);
    sys::neuzeichnen(2);
}

/// Zwischendurch neu zeichnen und rollen. Jeder Knopf hält den Ablauf an und
/// kommt zurück.
fn zwischendurch(w: &Werkzeug) -> Option<u32> {
    loop {
        match sys::pruefe_ereignis() {
            1 => zeichnen(w),
            2 => while sys::taste() & 0xFF != 1 {},
            3 => return Some(sys::knopf_id() >> 8),
            6 => wischen(w),
            _ => return None,
        }
    }
}

/// Einen langen Ablauf laufen lassen. Liefert den Knopf, der ihn anhielt
/// (ausser „Stopp“ selbst): Er ist noch zu behandeln.
fn laufen(w: &mut Werkzeug, ablauf: fn(&mut Werkzeug) -> Option<u32>) -> Option<u32> {
    (w.laeuft, w.meldung) = (true, None);
    let r = ablauf(w);
    (w.laeuft, w.fortschritt) = (false, None);
    r.filter(|&k| k != K_START)
}

/// Ziel als IPv4 (Name über DNS).
fn aufloesen(ziel: &str) -> Result<[u8; 4], String> {
    if let Ok(a) = ziel.trim().parse::<Ipv4Addr>() {
        return Ok(a.octets());
    }
    match kern::netz::aufloesen(ziel.trim(), 80) {
        Ok(v) if !v.is_empty() => Ok(v[0].ip().octets()),
        _ => Err(format!("{} {}", t("Name not found:", "Name nicht gefunden:"), ziel.trim())),
    }
}

pub(crate) fn ohne_wlan() -> String {
    t("Not connected to Wi-Fi", "Nicht mit einem WLAN verbunden").into()
}

/// Niemand hat geantwortet.
fn keine_antwort() -> String {
    t("No answer. Is the device on and in the same network?", "Keine Antwort. Ist das Gerät an und im selben Netz?").into()
}

/// Adresse des Ziels; geht es nicht, sagt die Meldung, warum.
fn ziel_adresse(w: &mut Werkzeug) -> Option<[u8; 4]> {
    // (ohne WLAN antwortet nur das eigene Gerät)
    let da = kern::wlan::zustand().verbunden || w.ziel.trim().starts_with("127.");
    let r = if da { aufloesen(&w.ziel) } else { Err(ohne_wlan()) };
    r.map_err(|e| w.meldung = Some(e)).ok()
}

fn ping(w: &mut Werkzeug) -> Option<u32> {
    w.ping.clear();
    zeichnen(w);
    let ip = ziel_adresse(w)?;
    w.ping_ip = Some(ip);
    for _ in 0..10 {
        let a = versuch(ip, PRUEF_PORT.load(Ordering::Relaxed), Duration::from_millis(1000));
        w.ping.push(match a {
            Antwort::Offen(ms) | Antwort::Zu(ms) => Some(ms),
            Antwort::Still => None,
        });
        zwischenstand(w);
        let halt = zwischendurch(w);
        if halt.is_some() {
            return halt;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    if privat(ip) && w.ping.iter().all(Option::is_none) {
        w.meldung = Some(keine_antwort());
    }
    sys::debug_text(&format!("Netzwerk: Ping {} {:?}", ip_text(ip), auswerten(&w.ping)));
    None
}

fn geraete_suchen(w: &mut Werkzeug) -> Option<u32> {
    w.geraete.clear();
    w.lauf = Default::default();
    let (start, anzahl) = match TEST_ANZAHL.load(Ordering::Relaxed) {
        0 => {
            let z = kern::wlan::zustand();
            if !z.verbunden {
                w.meldung = Some(ohne_wlan());
                return None;
            }
            ([z.ip[0], z.ip[1], z.ip[2], 1], 254u32)
        }
        n => (TEST_START.load(Ordering::Relaxed).to_be_bytes(), n),
    };
    if !privat(start) {
        w.meldung = Some(t("Only for your own network", "Nur für das eigene Netz").into());
        return None;
    }
    let basis = u32::from_be_bytes(start);
    w.gesucht = true;
    w.fortschritt = Some((0, anzahl));
    zeichnen(w);
    let mut gezeigt = 0;
    for i in 0..anzahl {
        let ip = (basis + i).to_be_bytes();
        if let Antwort::Offen(ms) | Antwort::Zu(ms) = versuch(ip, PRUEF_PORT.load(Ordering::Relaxed), Duration::from_millis(150)) {
            w.geraete.push((ip, ms));
        }
        let neu = w.geraete.len() != gezeigt;
        if neu || i % 8 == 7 || i + 1 == anzahl {
            w.fortschritt = Some((i + 1, anzahl));
            // neue Zeilen brauchen ihre Knöpfe
            if neu { zeichnen(w) } else { zwischenstand(w) }
            gezeigt = w.geraete.len();
        }
        let halt = zwischendurch(w);
        if halt.is_some() {
            return halt;
        }
    }
    sys::debug_text(&format!("Netzwerk: {} Geräte", w.geraete.len()));
    None
}

fn ports_pruefen(w: &mut Werkzeug) -> Option<u32> {
    w.ports.clear();
    zeichnen(w);
    let ip = ziel_adresse(w)?;
    if !privat(ip) {
        w.meldung = Some(t("Port check only in your own network", "Portprüfung nur im eigenen Netz").into());
        return None;
    }
    w.ports_ip = Some(ip);
    w.ports = PORTS.iter().map(|&(p, n)| (p, n, None)).collect();
    let zusatz = ZUSATZ_PORT.load(Ordering::Relaxed);
    if zusatz != 0 {
        w.ports.push((zusatz, "Test", None));
    }
    zeichnen(w);
    for i in 0..w.ports.len() {
        w.ports[i].2 = Some(versuch(ip, w.ports[i].0, Duration::from_millis(400)));
        zwischenstand(w);
        let halt = zwischendurch(w);
        if halt.is_some() {
            return halt;
        }
    }
    if w.ports.iter().all(|p| p.2 == Some(Antwort::Still)) {
        w.meldung = Some(keine_antwort());
    }
    None
}

/// Z126: Tempotest; „Stopp“ bricht ihn ab, was schon gemessen ist, bleibt.
fn tempo_messen(w: &mut Werkzeug) -> Option<u32> {
    use crate::tempo::Weiter;
    zeichnen(w);
    let mut halt = None;
    let mut m = std::mem::take(&mut w.tempo);
    let r = crate::tempo::messen(&mut m, &mut |stand| {
        w.tempo.clone_from(stand);
        zwischenstand(w);
        halt = halt.or_else(|| zwischendurch(w));
        match halt {
            Some(1) => Weiter::Ende,
            Some(_) => Weiter::Stopp,
            None => Weiter::Ja,
        }
    });
    w.tempo = m;
    sys::debug_text(&format!("Netzwerk: Tempo {:?} {:?} kbit/s, {:?} ms\n", w.tempo.laden, w.tempo.senden, w.tempo.reaktion));
    if let Err(e) = r {
        w.meldung = Some(e);
    }
    halt
}

/// Einen Knopf behandeln. Liefert den nächsten, wenn er einen langen Ablauf
/// anhielt.
fn knopf(w: &mut Werkzeug, id: u32) -> Option<u32> {
    match id {
        K_START => match w.reiter {
            0 => {
                w.prueft = true;
                zwischenstand(w);
                w.prueft = false;
                w.internet = Some(match versuch([1, 1, 1, 1], 443, Duration::from_millis(3000)) {
                    Antwort::Offen(ms) => Some(ms),
                    _ => None,
                });
            }
            1 => return laufen(w, ping),
            2 => return laufen(w, geraete_suchen),
            4 => return laufen(w, tempo_messen),
            _ => return laufen(w, ports_pruefen),
        },
        K_ZIEL => {
            if let Some(n) = crate::dateimanager::name_dialog(t("Target (name or IP)", "Ziel (Name oder IP)"), &w.ziel) {
                w.ziel = n;
            }
        }
        K_WLAN => {
            crate::einstellungen::oeffnen("wifi");
        }
        K_GERAET.. => {
            let (ip, _) = *w.geraete.get((id - K_GERAET) as usize)?;
            w.ziel = ip_text(ip);
            w.reiter = 3;
            return laufen(w, ports_pruefen);
        }
        _ if (K_REITER..K_REITER + 5).contains(&id) => {
            let neu = (id - K_REITER) as u8;
            ui::reiter_gleiten(K_REITER, crate::kopf_breit(REITER), &reiternamen(), w.reiter as usize, neu as usize);
            w.reiter = neu;
            w.meldung = None;
        }
        _ => {}
    }
    None
}

/// Ziel, solange der Router noch nicht bekannt ist (ohne WLAN geöffnet).
const GERATEN: &str = "192.168.1.1";

/// Programm „netzwerk“ (Argument: Ziel, z. B. eine IP).
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn programm() {
    let z = kern::wlan::zustand();
    let arg = kern::argumente();
    let ziel = if !arg.trim().is_empty() {
        arg.trim().to_string()
    } else if z.verbunden {
        ip_text(z.gateway)
    } else {
        GERATEN.into()
    };
    let mut w = Werkzeug { ziel, ..Default::default() };
    // Neuzeichnen, Tasten, Knöpfe, Maus (Wischen in der Geräteliste)
    sys::maske(0x27);
    zeichnen(&w);
    let mut wlan = kern::wlan::zustand();
    let mut sprache = kern::sprache::aktuell();
    loop {
        match sys::warte_ereignis_max(50) {
            // WLAN kam oder ging (z. B. nach „WLAN einrichten“)
            0 => {
                let neu = kern::wlan::zustand();
                if neu.verbunden != wlan.verbunden {
                    if neu.verbunden {
                        // („Nicht mit einem WLAN verbunden“ stimmt nicht mehr)
                        w.meldung = None;
                        if w.ziel == GERATEN {
                            w.ziel = ip_text(neu.gateway);
                        }
                    }
                    zeichnen(&w);
                } else if w.reiter == 0 && neu != wlan {
                    // das Signal ändert sich ständig: dann nur der Inhalt
                    zwischenstand(&w);
                }
                wlan = neu;
            }
            1 => {
                if crate::sprache_neu(&mut sprache) {
                    w.meldung = None;
                }
                zeichnen(&w);
            }
            2 => while sys::taste() & 0xFF != 1 {},
            3 => {
                let mut naechster = Some(sys::knopf_id() >> 8);
                while let Some(id) = naechster {
                    if id == 1 {
                        return;
                    }
                    naechster = knopf(&mut w, id);
                    zeichnen(&w);
                }
            }
            _ => {}
        }
        // Wischen rollt die Geräteliste
        wischen(&w);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auswertung_und_privat() {
        assert_eq!(auswerten(&[]), None);
        assert_eq!(auswerten(&[Some(10), None, Some(30), Some(20)]), Some((20, 10, 30, 25)));
        assert_eq!(auswerten(&[None, None]), Some((0, 0, 0, 100)));
        assert!(privat([192, 168, 1, 7]) && privat([10, 0, 0, 1]) && privat([172, 20, 1, 1]) && privat([127, 0, 0, 1]) && privat([169, 254, 3, 4]));
        assert!(!privat([1, 1, 1, 1]) && !privat([172, 32, 0, 1]) && !privat([8, 8, 8, 8]));
    }
}
