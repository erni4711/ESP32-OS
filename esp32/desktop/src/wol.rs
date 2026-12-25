//! Z58: Wake-on-LAN – Rechner im eigenen Netz aufwecken.
//!
//! Gespeicherte Geräte (Name und MAC, Schlüssel `wol` der Konfiguration,
//! höchstens [`MAX`]) stehen als Liste da; „Wecken“ schickt das „Magic
//! Packet“ (6 × 0xFF, dann 16 × die MAC) per UDP an Port 9 – an die
//! Rundsendeadresse 255.255.255.255 und an die des eigenen Netzes. Ob der
//! Rechner aufwacht, hängt an seinen Einstellungen (BIOS, Netzwerkkarte);
//! eine Antwort gibt es nicht. „Neues Gerät“ fragt Name und MAC ab. Der
//! Papierkorb fragt in der Zeile nach: „Löschen“ steht dann an der Stelle von
//! „Wecken“, unter dem Finger liegt „Abbrechen“ (ein Doppeltipp löscht nichts).

use crate::ui::{self, Art, Bildlauf, Lage, Schrift, Zeichen};
use kern::sprache::t;
use kern::sys;
use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};
use std::sync::atomic::{AtomicU16, AtomicU32, Ordering::Relaxed};

// Fenster – Arbeitsbereich 590 × 253
const FX: i32 = 20;
const FY: i32 = 4;
const FW: i32 = 600;
const FH: i32 = 306;
pub const MAX: usize = 5;
pub const K_NEU: u32 = 2;
/// Wecken: 10 + Zeile, Papierkorb und danach „Löschen“: 20 + Zeile,
/// „Abbrechen“: 30 + Zeile.
pub const K_WECKEN: u32 = 10;
pub const K_LOESCHEN: u32 = 20;
pub const K_ABBRECHEN: u32 = 30;
const NEU: Lage = (10, 6, 160, 44);
/// Geräteliste (rollt ab dem fünften Gerät)
const LISTE: Lage = (10, 58, 570, 184);
const ZEILE_H: i32 = 46;

/// Für Tests: statt der Rundsendeadressen an diese Adresse senden (0 = aus).
pub static TEST_ZIEL_IP: AtomicU32 = AtomicU32::new(0);
pub static TEST_ZIEL_PORT: AtomicU16 = AtomicU16::new(0);

/// MAC aus Text lesen: „AA:BB:CC:DD:EE:FF“, mit „-“ oder ohne Trenner.
pub fn mac_lesen(s: &str) -> Option<[u8; 6]> {
    let hex: String = s.chars().filter(|c| !matches!(c, ':' | '-' | ' ' | '.')).collect();
    if hex.len() != 12 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let mut m = [0u8; 6];
    for (i, b) in m.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(m)
}

pub fn mac_text(m: &[u8; 6]) -> String {
    m.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":")
}

/// Das „Magic Packet“: 6 × 0xFF, dann 16 × die MAC (102 Bytes).
pub fn paket(m: &[u8; 6]) -> Vec<u8> {
    let mut p = vec![0xFF; 6];
    for _ in 0..16 {
        p.extend_from_slice(m);
    }
    p
}

/// Geräteliste aus der Konfiguration (`Name=MAC;…`).
pub fn geraete_lesen(s: &str) -> Vec<(String, [u8; 6])> {
    s.split(';')
        .filter_map(|e| {
            let (n, m) = e.rsplit_once('=')?;
            Some((n.trim().to_string(), mac_lesen(m)?))
        })
        .filter(|(n, _)| !n.is_empty())
        .take(MAX)
        .collect()
}

pub fn geraete_text(g: &[(String, [u8; 6])]) -> String {
    g.iter().map(|(n, m)| format!("{}={}", n.replace([';', '='], " "), mac_text(m))).collect::<Vec<_>>().join(";")
}

/// Rundsendeadresse des eigenen Netzes (IP | ¬Maske), wenn verbunden.
pub fn netz_rundsendung(ip: [u8; 4], maske: [u8; 4]) -> Option<[u8; 4]> {
    (ip != [0; 4] && maske != [0; 4]).then(|| std::array::from_fn(|i| ip[i] | !maske[i]))
}

/// Paket senden; Ok(Anzahl der Ziele).
fn senden(m: &[u8; 6]) -> Result<usize, String> {
    let p = paket(m);
    let test = TEST_ZIEL_PORT.load(Relaxed);
    let ziele: Vec<SocketAddrV4> = if test != 0 {
        vec![SocketAddrV4::new(Ipv4Addr::from(TEST_ZIEL_IP.load(Relaxed)), test)]
    } else {
        let z = kern::wlan::zustand();
        if !z.verbunden {
            return Err(t("Not connected to Wi-Fi", "Nicht mit WLAN verbunden").into());
        }
        let mut v = vec![SocketAddrV4::new(Ipv4Addr::BROADCAST, 9)];
        if let Some(b) = netz_rundsendung(z.ip, z.maske).filter(|b| *b != [255; 4]) {
            v.push(SocketAddrV4::new(Ipv4Addr::from(b), 9));
        }
        v
    };
    kern::geschuetzt(|| {
        let s = UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0)).map_err(|e| e.to_string())?;
        s.set_broadcast(true).map_err(|e| e.to_string())?;
        let mut n = 0;
        let mut fehler = None;
        for z in &ziele {
            match s.send_to(&p, z) {
                Ok(_) => n += 1,
                Err(e) => fehler = Some(e.to_string()),
            }
        }
        if n == 0 { Err(fehler.unwrap_or_default()) } else { Ok(n) }
    })
}

struct Zustand {
    geraete: Vec<(String, [u8; 6])>,
    /// Zeile, die gerade nachfragt, ob sie gelöscht werden soll.
    loeschen: Option<usize>,
    /// Meldung und ob es gut ging
    meldung: Option<(String, bool)>,
    lauf: Bildlauf,
}

fn zeichnen(z: &Zustand) {
    sys::neuzeichnen(1);
    sys::fenster_fuellend((FX, FY, FW, FH), 0xF0F0F0, "Wake-on-LAN");
    ui::seite();
    ui::knopf_mit(K_NEU, NEU, Art::Haupt, Some(Zeichen::Plus), t("New device", "Neues Gerät"));
    if let Some((m, gut)) = &z.meldung {
        ui::meldung((NEU.0 + NEU.2 + 10, NEU.1 + 4, LISTE.2 - NEU.2 - 10, 36), m, *gut);
    }
    if z.geraete.is_empty() {
        let satz = t("Add one with its MAC address (network settings of the PC).", "Mit der MAC-Adresse aus den Netzwerkeinstellungen des PCs anlegen.");
        crate::netzwerk::leerzustand(LISTE, Zeichen::Monitor, t("No devices yet", "Noch keine Geräte"), satz, false);
    } else {
        liste_zeichnen(z);
    }
    sys::neuzeichnen(2);
}

fn liste_zeichnen(z: &Zustand) {
    let f = ui::farben();
    let (x, y, b, h) = LISTE;
    let n = z.geraete.len();
    let hoch = h.min(n as i32 * ZEILE_H);
    let zeilen: Vec<(usize, i32, String, String)> = z
        .lauf
        .zeilen(n, ZEILE_H, h)
        .map(|(i, zy)| {
            let (name, mac) = &z.geraete[i];
            // gerade Anführungszeichen: die Pixelschrift kennt keine anderen
            let name = if z.loeschen == Some(i) { format!("{}\"{name}\"{}", t("Delete ", ""), t("?", " löschen?")) } else { name.clone() };
            (i, y + zy, name, mac_text(mac))
        })
        .collect();
    // links die Hauptsache der Zeile, rechts Papierkorb bzw. Abbrechen
    let lagen = |zy: i32| ((x + b - 180, zy + 3, 116, 40), (x + b - 56, zy + 3, 44, 40));
    sys::malen(|m| {
        ui::z_karte(m, f, (x, y, b, hoch));
        let alt = m.clip;
        m.clip = alt.schnitt(kern::grafik::Clip { x0: x + m.ox, y0: y + m.oy, x1: x + b + m.ox, y1: y + hoch + m.oy });
        for (i, zy, name, mac) in &zeilen {
            if *zy > y {
                ui::z_linie(m, f, x + 16, *zy, b - 28);
            }
            ui::z_text(m, x + 16, zy + 16, b - 212, Schrift::TextFett, name, f.text);
            ui::z_text(m, x + 16, zy + 33, b - 212, Schrift::Klein, mac, f.text2);
            let (links, rechts) = lagen(*zy);
            if z.loeschen == Some(*i) {
                ui::z_knopf(m, f, links, Art::Gefahr, None, t("Delete", "Löschen"));
                ui::z_knopf(m, f, rechts, Art::Normal, Some(Zeichen::Zu), "");
            } else {
                ui::z_knopf(m, f, links, Art::Normal, Some(Zeichen::Aus), t("Wake", "Wecken"));
                ui::z_knopf(m, f, rechts, Art::Flach, Some(Zeichen::Papierkorb), "");
            }
        }
        m.clip = alt;
        ui::z_bildlauf(m, f, (x + b - 6, y + 10, 3, hoch - 20), n as i32 * ZEILE_H, h, z.lauf.oben);
    });
    for (i, zy, ..) in &zeilen {
        let (links, rechts) = lagen(*zy);
        let i = *i as u32;
        let fragt = z.loeschen == Some(i as usize);
        ui::ziel_in(if fragt { K_LOESCHEN } else { K_WECKEN } + i, links, LISTE);
        ui::ziel_in(if fragt { K_ABBRECHEN } else { K_LOESCHEN } + i, rechts, LISTE);
    }
}

fn speichern(z: &Zustand) {
    crate::konfig::wol_setzen(&geraete_text(&z.geraete));
}

/// Neues Gerät: Name, dann MAC abfragen.
fn neu(z: &mut Zustand) {
    if z.geraete.len() >= MAX {
        z.meldung = Some((t("List is full (5 devices)", "Liste ist voll (5 Geräte)").into(), false));
        return;
    }
    let Some(name) = crate::dateimanager::name_dialog(t("Device name", "Name des Geräts"), "") else { return };
    let Some(mac) = crate::dateimanager::name_dialog(t("MAC address (AA:BB:CC:DD:EE:FF)", "MAC-Adresse (AA:BB:CC:DD:EE:FF)"), "") else { return };
    match mac_lesen(&mac) {
        Some(m) => {
            z.geraete.push((name.replace([';', '='], " "), m));
            speichern(z);
            z.lauf.zeigen(z.geraete.len() as i32 - 1, ZEILE_H, z.geraete.len() as i32 * ZEILE_H, LISTE.3);
            z.meldung = Some((format!("{} {}", t("Saved:", "Gespeichert:"), mac_text(&m)), true));
        }
        None => z.meldung = Some((t("Invalid MAC address", "Ungültige MAC-Adresse").into(), false)),
    }
}

/// Programm „wol“.
pub fn programm() {
    let mut z = Zustand { geraete: geraete_lesen(&crate::konfig::wol()), loeschen: None, meldung: None, lauf: Bildlauf::default() };
    // Neuzeichnen, Tasten, Knöpfe, Maus (Wischen in der Liste)
    sys::maske(0x27);
    loop {
        match sys::warte_ereignis() {
            1 => zeichnen(&z),
            2 => while sys::taste() & 0xFF != 1 {},
            3 => {
                let id = sys::knopf_id() >> 8;
                let loeschen_vorher = z.loeschen.take();
                match id {
                    1 => return,
                    K_NEU => neu(&mut z),
                    id if (K_WECKEN..K_WECKEN + MAX as u32).contains(&id) => {
                        if let Some((n, m)) = z.geraete.get((id - K_WECKEN) as usize).cloned() {
                            z.meldung = Some(match senden(&m) {
                                Ok(_) => {
                                    sys::debug_text(&format!("Wake-on-LAN: Paket an {}", mac_text(&m)));
                                    (format!("{} {n}", t("Wake-up packet sent to", "Weckpaket gesendet an")), true)
                                }
                                Err(e) => (format!("{} {e}", t("Error:", "Fehler:")), false),
                            });
                        }
                    }
                    id if (K_LOESCHEN..K_LOESCHEN + MAX as u32).contains(&id) => {
                        let i = (id - K_LOESCHEN) as usize;
                        if loeschen_vorher == Some(i) && i < z.geraete.len() {
                            let (n, _) = z.geraete.remove(i);
                            speichern(&z);
                            z.lauf.rollen(0, z.geraete.len() as i32 * ZEILE_H, LISTE.3);
                            z.meldung = Some((format!("{} {n}", t("Deleted:", "Gelöscht:")), true));
                        } else {
                            z.loeschen = Some(i);
                            z.meldung = None;
                        }
                    }
                    _ => {}
                }
                zeichnen(&z);
            }
            _ => {}
        }
        // Wischen rollt die Liste
        let s = sys::rollen().1;
        if s != 0 && z.lauf.schieben(s, z.geraete.len() as i32 * ZEILE_H, LISTE.3) {
            zeichnen(&z);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mac_paket_liste() {
        let m = [0x00, 0x1A, 0x2B, 0x3C, 0x4D, 0x5E];
        assert_eq!(mac_lesen("00:1a:2b:3c:4d:5e"), Some(m));
        assert_eq!(mac_lesen("00-1A-2B-3C-4D-5E"), Some(m));
        assert_eq!(mac_lesen("001A2B3C4D5E"), Some(m));
        assert_eq!(mac_lesen("00:1A:2B:3C:4D"), None);
        assert_eq!(mac_lesen("00:1A:2B:3C:4D:ZZ"), None);
        assert_eq!(mac_text(&m), "00:1A:2B:3C:4D:5E");
        let p = paket(&m);
        assert_eq!(p.len(), 102);
        assert_eq!(&p[..6], &[0xFF; 6]);
        assert_eq!(&p[96..], &m);
        let g = vec![("PC Büro".to_string(), m), ("NAS".to_string(), [1, 2, 3, 4, 5, 6])];
        assert_eq!(geraete_lesen(&geraete_text(&g)), g);
        assert_eq!(geraete_lesen("kaputt;=00:11:22:33:44:55;X=zz"), vec![]);
        assert_eq!(netz_rundsendung([192, 168, 1, 23], [255, 255, 255, 0]), Some([192, 168, 1, 255]));
        assert_eq!(netz_rundsendung([0; 4], [255, 255, 255, 0]), None);
    }
}
