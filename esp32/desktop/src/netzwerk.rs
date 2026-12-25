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
//! fremden Rechner. Lange Abläufe zeichnen zwischendurch und lassen sich
//! über das Kreuz beenden.

use crate::ui::{self, Art, Bildlauf, Lage, Schrift, Zeichen};
use kern::sprache::t;
use kern::sys;
use std::net::{Ipv4Addr, SocketAddrV4, TcpStream};
use std::sync::atomic::{AtomicU16, AtomicU32, Ordering};
use std::time::{Duration, Instant};

// Fenster (Bildschirmkoordinaten) – Arbeitsbereich 590 × 253
pub const FX: i32 = 20;
pub const FY: i32 = 4;
pub const FW: i32 = 600;
pub const FH: i32 = 306;

/// Reiter (Arbeitsbereich)
const REITER: Lage = (10, 6, 332, 44);
/// Feld mit dem Ziel (Ping, Ports) bzw. Stand der Suche (Geräte)
const ZIEL: Lage = (350, 6, 150, 44);
const START: Lage = (508, 6, 72, 44);
const INHALT: Lage = (10, 58, 570, 186);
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
    let r = kern::geschuetzt(|| TcpStream::connect_timeout(&SocketAddrV4::new(Ipv4Addr::from(ip), port).into(), warten));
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
    lauf: Bildlauf,
    /// Ports: (Port, Dienst, offen?) – None = noch nicht geprüft
    ports: Vec<(u16, &'static str, Option<bool>)>,
    ports_ip: Option<[u8; 4]>,
    internet: Option<Option<u32>>,
    /// Internet wird gerade geprüft
    prueft: bool,
    /// was nicht ging
    meldung: Option<String>,
    tempo: crate::tempo::Tempo,
    /// die Messung läuft (Start wird zu „Stopp“)
    misst: bool,
}

/// Leere Seite: Zeichen im Kreis, Überschrift und ein Satz, mittig in `l`;
/// mit `knopf` bleibt darunter Platz für einen Knopf (44 hoch), dessen
/// Oberkante es liefert. Auch für die anderen Netzwerk-Programme.
pub(crate) fn leerzustand((x, y, w, h): Lage, was: Zeichen, titel: &str, satz: &str, knopf: bool) -> i32 {
    let f = ui::farben();
    let hoch = 98 + if knopf { 58 } else { 0 };
    let o = y + (h - hoch) / 2;
    sys::malen(|z| {
        let cx = x + w / 2;
        ui::z_schleier(z, (cx - 24, o, 48, 48), 24, f.fuellung);
        ui::z_zeichen(z, cx, o + 24, 24, was, f.text2);
        ui::z_mitte(z, x, o + 66, w, Schrift::Titel, titel, f.text);
        ui::z_mitte(z, x, o + 88, w, Schrift::Klein, satz, f.text2);
    });
    o + 112
}

/// Platz für den Inhalt unter den Reitern (über einer Meldung).
fn inhalt(w: &Werkzeug) -> Lage {
    let (x, y, b, h) = INHALT;
    (x, y, b, if w.meldung.is_some() { h - 44 } else { h })
}

fn info_zeichnen(w: &Werkzeug, knoepfe: bool) {
    let f = ui::farben();
    let z = kern::wlan::zustand();
    let (internet, farbe) = match w.internet {
        _ if w.prueft => (t("checking ...", "wird geprüft ...").to_string(), f.text2),
        None => (t("not checked yet", "noch nicht geprüft").to_string(), f.text2),
        Some(Some(ms)) => (format!("{} ({ms} ms)", t("reachable", "erreichbar")), f.gruen),
        Some(None) => (t("not reachable", "nicht erreichbar").to_string(), f.orange),
    };
    let (x, y, b, h) = INHALT;
    if !z.verbunden {
        let satz = t("Connect to see address, signal and devices.", "Verbinden, um Adresse, Signal und Geräte zu sehen.");
        let stand = w.prueft || w.internet.is_some();
        let ky = leerzustand((x, y - 4, b, if stand { h - 16 } else { h }), Zeichen::WlanAus, t("No Wi-Fi", "Kein WLAN"), satz, true);
        if knoepfe {
            ui::knopf(K_WLAN, (x + b / 2 - 90, ky, 180, 44), Art::Haupt, t("Set up Wi-Fi", "WLAN einrichten"));
        }
        if stand {
            ui::mitte(x, y + h - 8, b, Schrift::Klein, &format!("Internet: {internet}"), farbe);
        }
        return;
    }
    let mac = z.mac.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":");
    let signal = format!("{} dBm, {} {}{}", z.rssi, t("channel", "Kanal"), z.kanal, if z.he { ", Wi-Fi 6" } else { "" });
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
        ui::z_karte(m, f, INHALT);
        for (i, (name, wert, farbe)) in felder.iter().enumerate() {
            let (sp, ze) = (i as i32 % 2, i as i32 / 2);
            let (fx, fy) = (x + 16 + sp * b / 2, y + 1 + ze * 46);
            ui::z_text(m, fx, fy + 14, b / 2 - 28, Schrift::Klein, name, f.text2);
            ui::z_text(m, fx, fy + 32, b / 2 - 28, Schrift::Text, wert, *farbe);
            if sp == 0 && ze > 0 {
                ui::z_linie(m, f, x + 16, fy, b - 32);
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
    let (x, y, b, _) = INHALT;
    sys::malen(|z| {
        ui::z_text(z, x + 4, y + 11, b - 140, Schrift::TextFett, &s, f.text);
        ui::z_rechts(z, x + b - 4, y + 11, 130, Schrift::Klein, stand, f.text2);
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
    let zahlen: Vec<String> = w.ping.iter().map(|p| p.map_or_else(|| "-".into(), |ms| ms.to_string())).collect();
    let werte = [
        (t("Average", "Mittel"), format!("{mittel} ms"), f.text),
        ("Minimum", format!("{min} ms"), f.text),
        ("Maximum", format!("{max} ms"), f.text),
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
    let (x, y, b, h) = ZIEL;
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

fn geraete_zeichnen(w: &Werkzeug, knoepfe: bool) {
    let f = ui::farben();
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
    let (x, y, b, h) = l;
    let n = w.geraete.len();
    let z = kern::wlan::zustand();
    let zeilen: Vec<(i32, String, &str, String)> = w
        .lauf
        .zeilen(n, ZEILE_H, h)
        .map(|(i, zy)| {
            let (ip, ms) = w.geraete[i];
            let rolle = if ip == z.ip && z.verbunden {
                t("this device", "dieses Gerät")
            } else if ip == z.gateway && z.verbunden {
                "Router"
            } else {
                ""
            };
            (y + zy, ip_text(ip), rolle, format!("{ms} ms"))
        })
        .collect();
    sys::malen(|m| {
        ui::z_karte(m, f, l);
        let alt = m.clip;
        m.clip = alt.schnitt(kern::grafik::Clip { x0: x + m.ox, y0: y + m.oy, x1: x + b + m.ox, y1: y + h + m.oy });
        for (i, (zy, ip, rolle, ms)) in zeilen.iter().enumerate() {
            let cy = zy + ZEILE_H / 2;
            if i > 0 || w.lauf.oben > 0 {
                ui::z_linie(m, f, x + 16, *zy, b - 32);
            }
            ui::z_text(m, x + 16, cy, 150, Schrift::Text, ip, f.text);
            ui::z_text(m, x + 180, cy, 120, Schrift::Klein, rolle, kern::thema::akzent_text());
            ui::z_rechts(m, x + 430, cy, 90, Schrift::Klein, ms, f.text2);
            ui::z_rechts(m, x + b - 38, cy, 80, Schrift::Klein, "Ports", f.text2);
            ui::z_zeichen(m, x + b - 24, cy, 16, Zeichen::Vor, f.text3);
        }
        m.clip = alt;
        ui::z_bildlauf(m, f, (x + b - 6, y + 10, 3, h - 20), n as i32 * ZEILE_H, h, w.lauf.oben);
    });
    if knoepfe {
        for (i, zy) in w.lauf.zeilen(n, ZEILE_H, h) {
            ui::ziel_in(K_GERAET + i as u32, (x, y + zy, b, ZEILE_H), l);
        }
    }
}

fn ports_zeichnen(w: &Werkzeug) {
    let f = ui::farben();
    let (x, y, b, h) = inhalt(w);
    let offen = w.ports.iter().filter(|p| p.2 == Some(true)).count();
    let zu = w.ports.iter().filter(|p| p.2 == Some(false)).count();
    let stand = format!("{offen} {}, {zu} {}", t("open", "offen"), t("closed", "zu"));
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
        for (i, ((_, name, offen), nr)) in w.ports.iter().zip(&nummern).enumerate() {
            let (px, py) = (x + i as i32 % spalten * fw, y + i as i32 / spalten * fh);
            let (grund, s, farbe) = match offen {
                Some(true) => ((f.gruen, if f.dunkel { 72 } else { 48 }), t("open", "offen"), f.gruen),
                Some(false) => ((f.fuellung.0, f.fuellung.1 / 2), t("closed", "zu"), f.text2),
                None => ((f.fuellung.0, f.fuellung.1 / 2), "…", f.text2),
            };
            ui::z_schleier(z, (px, py, fw - 6, fh - 6), 9, grund);
            let (oben, unten) = (py + (fh - 6) / 2 - 7, py + (fh - 6) / 2 + 9);
            ui::z_text(z, px + 10, oben, 50, Schrift::TextFett, nr, f.text);
            ui::z_rechts(z, px + fw - 16, oben, 52, if *offen == Some(true) { Schrift::KleinFett } else { Schrift::Klein }, s, farbe);
            ui::z_text(z, px + 10, unten, fw - 26, Schrift::Klein, name, f.text2);
        }
    });
}

/// Zustand für die Tests.
fn melden(w: &Werkzeug) {
    let offen: Vec<String> = w.ports.iter().filter(|p| p.2 == Some(true)).map(|p| p.0.to_string()).collect();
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
fn inhalt_zeichnen(w: &Werkzeug, knoepfe: bool) {
    match w.reiter {
        0 => info_zeichnen(w, knoepfe),
        1 => ping_zeichnen(w),
        2 => {
            geraete_kopf(w);
            geraete_zeichnen(w, knoepfe);
        }
        4 => crate::tempo::zeichnen(&w.tempo, inhalt(w)),
        _ => ports_zeichnen(w),
    }
    if let Some(m) = &w.meldung {
        ui::meldung((INHALT.0, INHALT.1 + INHALT.3 - 36, INHALT.2, 36), m, false);
    }
    melden(w);
}

fn zeichnen(w: &Werkzeug) {
    sys::neuzeichnen(1);
    sys::fenster_fuellend((FX, FY, FW, FH), 0xF0F0F0, t("Network tools", "Netzwerk-Tools"));
    ui::seite();
    let f = ui::farben();
    ui::reiter(K_REITER, REITER, &["Info", "Ping", t("Devices", "Geräte"), "Ports", t("Speed", "Tempo")], w.reiter as usize);
    if matches!(w.reiter, 1 | 3) {
        // Feld mit dem Ziel; Antippen ändert es
        let (x, y, b, h) = ZIEL;
        sys::malen(|z| {
            ui::z_schleier(z, ZIEL, 13, f.fuellung);
            ui::z_text(z, x + 12, y + h / 2, b - 44, Schrift::Text, &w.ziel, f.text);
            ui::z_zeichen(z, x + b - 18, y + h / 2, 16, Zeichen::Stift, f.text2);
        });
        ui::ziel(K_ZIEL, ZIEL);
    }
    let start = match w.reiter {
        0 => t("Check", "Prüfen"),
        2 => t("Search", "Suchen"),
        4 if w.misst => t("Stop", "Stopp"),
        _ => "Start",
    };
    // ohne WLAN führt „WLAN einrichten“ weiter
    let haupt = (w.reiter != 0 || kern::wlan::zustand().verbunden) && !w.misst;
    ui::knopf(K_START, START, if haupt { Art::Haupt } else { Art::Normal }, start);
    inhalt_zeichnen(w, true);
    sys::neuzeichnen(2);
}

/// Zwischenstand eines langen Ablaufs: nur der Inhalt, die Knöpfe bleiben.
fn zwischenstand(w: &Werkzeug) {
    sys::neuzeichnen(3);
    ui::grund((INHALT.0, INHALT.1, INHALT.2, INHALT.3));
    if w.reiter == 2 {
        ui::grund(ZIEL);
    }
    inhalt_zeichnen(w, false);
    sys::neuzeichnen(2);
}

/// Zwischendurch: Neuzeichnen und Kreuz (true = Programm beenden).
fn zwischendurch(w: &Werkzeug) -> bool {
    loop {
        match sys::pruefe_ereignis() {
            0 => return false,
            1 => zeichnen(w),
            2 => while sys::taste() & 0xFF != 1 {},
            3 => {
                if sys::knopf_id() >> 8 == 1 {
                    return true;
                }
            }
            _ => return false,
        }
    }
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

fn ping(w: &mut Werkzeug) -> bool {
    w.ping.clear();
    w.meldung = None;
    let ip = match aufloesen(&w.ziel) {
        Ok(ip) => ip,
        Err(e) => {
            w.meldung = Some(e);
            return false;
        }
    };
    w.ping_ip = Some(ip);
    for _ in 0..10 {
        let a = versuch(ip, PRUEF_PORT.load(Ordering::Relaxed), Duration::from_millis(1000));
        w.ping.push(match a {
            Antwort::Offen(ms) | Antwort::Zu(ms) => Some(ms),
            Antwort::Still => None,
        });
        zwischenstand(w);
        if zwischendurch(w) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    sys::debug_text(&format!("Netzwerk: Ping {} {:?}", ip_text(ip), auswerten(&w.ping)));
    false
}

fn geraete_suchen(w: &mut Werkzeug) -> bool {
    w.geraete.clear();
    w.lauf = Bildlauf::default();
    w.meldung = None;
    let (start, anzahl) = match TEST_ANZAHL.load(Ordering::Relaxed) {
        0 => {
            let z = kern::wlan::zustand();
            if !z.verbunden {
                w.meldung = Some(t("Not connected to Wi-Fi", "Nicht mit einem WLAN verbunden").into());
                return false;
            }
            ([z.ip[0], z.ip[1], z.ip[2], 1], 254u32)
        }
        n => (TEST_START.load(Ordering::Relaxed).to_be_bytes(), n),
    };
    if !privat(start) {
        w.meldung = Some(t("Only for your own network", "Nur für das eigene Netz").into());
        return false;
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
        if i % 8 == 7 || i + 1 == anzahl {
            w.fortschritt = Some((i + 1, anzahl));
            // neue Zeilen brauchen ihre Knöpfe
            if w.geraete.len() == gezeigt { zwischenstand(w) } else { zeichnen(w) }
            gezeigt = w.geraete.len();
            if zwischendurch(w) {
                return true;
            }
        }
    }
    w.fortschritt = None;
    sys::debug_text(&format!("Netzwerk: {} Geräte", w.geraete.len()));
    false
}

fn ports_pruefen(w: &mut Werkzeug) -> bool {
    w.meldung = None;
    let ip = match aufloesen(&w.ziel) {
        Ok(ip) => ip,
        Err(e) => {
            w.meldung = Some(e);
            return false;
        }
    };
    if !privat(ip) {
        w.meldung = Some(t("Port check only in your own network", "Portprüfung nur im eigenen Netz").into());
        return false;
    }
    w.ports_ip = Some(ip);
    w.ports = PORTS.iter().map(|&(p, n)| (p, n, None)).collect();
    let zusatz = ZUSATZ_PORT.load(Ordering::Relaxed);
    if zusatz != 0 {
        w.ports.push((zusatz, "Test", None));
    }
    zeichnen(w);
    for i in 0..w.ports.len() {
        w.ports[i].2 = Some(matches!(versuch(ip, w.ports[i].0, Duration::from_millis(400)), Antwort::Offen(_)));
        zwischenstand(w);
        if zwischendurch(w) {
            return true;
        }
    }
    false
}

/// Z126: Tempotest; „Stopp“ bricht ihn ab, was schon gemessen ist, bleibt.
fn tempo_messen(w: &mut Werkzeug) -> bool {
    use crate::tempo::Weiter;
    w.meldung = None;
    w.misst = true;
    zeichnen(w);
    let mut m = std::mem::take(&mut w.tempo);
    let r = crate::tempo::messen(&mut m, &mut |stand| {
        w.tempo.clone_from(stand);
        zwischenstand(w);
        loop {
            match sys::pruefe_ereignis() {
                1 => zeichnen(w),
                2 => while sys::taste() & 0xFF != 1 {},
                3 => match sys::knopf_id() >> 8 {
                    1 => return Weiter::Ende,
                    K_START => return Weiter::Stopp,
                    _ => {}
                },
                _ => return Weiter::Ja,
            }
        }
    });
    w.tempo = m;
    w.misst = false;
    sys::debug_text(&format!("Netzwerk: Tempo {:?} {:?} kbit/s, {:?} ms\n", w.tempo.laden, w.tempo.senden, w.tempo.reaktion));
    match r {
        Ok(ende) => ende,
        Err(e) => {
            w.meldung = Some(e);
            false
        }
    }
}

/// Programm „netzwerk“ (Argument: Ziel, z. B. eine IP).
pub fn programm() {
    let z = kern::wlan::zustand();
    let arg = kern::argumente();
    let ziel = if !arg.trim().is_empty() {
        arg.trim().to_string()
    } else if z.verbunden {
        ip_text(z.gateway)
    } else {
        "192.168.1.1".into()
    };
    let mut w = Werkzeug { ziel, ..Default::default() };
    // Neuzeichnen, Tasten, Knöpfe, Maus (Wischen in der Geräteliste)
    sys::maske(0x27);
    zeichnen(&w);
    let mut wlan = kern::wlan::zustand();
    loop {
        match sys::warte_ereignis_max(50) {
            // WLAN kam oder ging (z. B. nach „WLAN einrichten“)
            0 if w.reiter == 0 => {
                let neu = kern::wlan::zustand();
                if neu != wlan {
                    // das Signal ändert sich ständig: dann nur der Inhalt
                    if neu.verbunden == wlan.verbunden { zwischenstand(&w) } else { zeichnen(&w) }
                    wlan = neu;
                }
            }
            1 => zeichnen(&w),
            2 => while sys::taste() & 0xFF != 1 {},
            3 => {
                let ende = match sys::knopf_id() >> 8 {
                    1 => true,
                    K_START => match w.reiter {
                        0 => {
                            w.prueft = true;
                            zwischenstand(&w);
                            w.prueft = false;
                            w.internet = Some(match versuch([1, 1, 1, 1], 443, Duration::from_millis(3000)) {
                                Antwort::Offen(ms) => Some(ms),
                                _ => None,
                            });
                            false
                        }
                        1 => ping(&mut w),
                        2 => geraete_suchen(&mut w),
                        4 => tempo_messen(&mut w),
                        _ => ports_pruefen(&mut w),
                    },
                    K_ZIEL => {
                        if let Some(n) = crate::dateimanager::name_dialog(t("Target (name or IP)", "Ziel (Name oder IP)"), &w.ziel) {
                            w.ziel = n.trim().to_string();
                        }
                        false
                    }
                    K_WLAN => {
                        crate::einstellungen::oeffnen("wifi");
                        false
                    }
                    id if id >= K_GERAET => match w.geraete.get((id - K_GERAET) as usize) {
                        Some((ip, _)) => {
                            w.ziel = ip_text(*ip);
                            w.reiter = 3;
                            zeichnen(&w);
                            ports_pruefen(&mut w)
                        }
                        None => false,
                    },
                    id if (K_REITER..K_REITER + 5).contains(&id) => {
                        w.reiter = (id - K_REITER) as u8;
                        w.meldung = None;
                        false
                    }
                    _ => false,
                };
                if ende {
                    return;
                }
                zeichnen(&w);
            }
            _ => {}
        }
        // Wischen rollt die Geräteliste
        let s = sys::rollen().1;
        if s != 0 && w.reiter == 2 && w.lauf.schieben(s, w.geraete.len() as i32 * ZEILE_H, inhalt(&w).3) {
            zeichnen(&w);
        }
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
