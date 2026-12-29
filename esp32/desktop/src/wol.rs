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
use std::cell::Cell;
use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};
use std::sync::atomic::{AtomicU16, AtomicU32, Ordering::Relaxed};

// Fenster – Arbeitsbereich 590 × 253
const FY: i32 = 4;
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
fn liste_lage() -> Lage {
    crate::breit((10, 58, 570, 184 + crate::hoeher(18)))
}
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
            return Err(crate::netzwerk::ohne_wlan());
        }
        let mut v = vec![SocketAddrV4::new(Ipv4Addr::BROADCAST, 9)];
        if let Some(b) = netz_rundsendung(z.ip, z.maske).filter(|b| *b != [255; 4]) {
            v.push(SocketAddrV4::new(Ipv4Addr::from(b), 9));
        }
        v
    };
    kern::geschuetzt(|| {
        let s = UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0)).ok()?;
        s.set_broadcast(true).ok()?;
        let n = ziele.iter().filter(|z| s.send_to(&p, z).is_ok()).count();
        (n > 0).then_some(n)
    })
    .ok_or_else(|| t("Not sent. Check the Wi-Fi and try again.", "Nicht gesendet. Prüfe das WLAN und versuche es nochmals.").into())
}

struct Zustand {
    geraete: Vec<(String, [u8; 6])>,
    /// Zeile, die gerade nachfragt, ob sie gelöscht werden soll.
    loeschen: Option<usize>,
    /// Meldung und ob es gut ging
    meldung: Option<(String, bool)>,
    lauf: Cell<Bildlauf>,
}

fn zeichnen(z: &Zustand) {
    sys::neuzeichnen(1);
    let (fx, fw) = crate::breites_fenster();
    sys::fenster_fuellend((fx, FY, fw, FH + crate::hoeher(24)), 0xF0F0F0, "Wake-on-LAN");
    ui::seite();
    // Ohne Geräte steht der Knopf unter dem Satz, wie in den anderen Programmen
    let leer = z.geraete.is_empty() && !kern::thema::oldschool();
    let neu = t("New device", "Neues Gerät");
    if !leer {
        ui::knopf_mit(K_NEU, NEU, Art::Haupt, Some(Zeichen::Plus), neu);
    }
    if let Some((m, gut)) = &z.meldung {
        let x = if leer { 0 } else { NEU.2 + 10 };
        ui::meldung((NEU.0 + x, NEU.1 + 4, liste_lage().2 - x, 36), m, *gut);
    }
    if z.geraete.is_empty() {
        let satz = t("Add one with its MAC address (network settings of the PC).", "Mit der MAC-Adresse aus den Netzwerkeinstellungen des PCs anlegen.");
        let mut l = liste_lage();
        if leer && z.meldung.is_none() {
            (l.1, l.3) = (NEU.1, l.1 + l.3 - NEU.1);
        }
        let y = crate::netzwerk::leerzustand(l, Zeichen::Monitor, t("No devices yet", "Noch keine Geräte"), satz, leer);
        if leer {
            crate::netzwerk::leerknopf(K_NEU, l, y, Some(Zeichen::Plus), neu);
        }
    } else {
        sys::malen(|m| ui::z_karte(m, ui::farben(), karte(z)));
        mit_liste(z, |r, lauf, malen| r.zeichnen(lauf, malen));
    }
    sys::neuzeichnen(2);
}

/// Die Karte unter der Liste.
fn karte(z: &Zustand) -> Lage {
    let (x, y, b, h) = liste_lage();
    (x, y, b, h.min(z.geraete.len() as i32 * ZEILE_H))
}

/// Die Liste als Rollfläche.
fn mit_liste<R>(z: &Zustand, f: impl FnOnce(&ui::Rollbild<'_>, &mut Bildlauf, &mut dyn FnMut(&ui::Teil)) -> R) -> R {
    let k = karte(z);
    let grund = ui::karte_grund(k);
    let r = ui::Rollbild::neu(liste_lage(), z.geraete.len() as i32 * ZEILE_H).zeilen(0, ZEILE_H).leiste((k.0 + k.2 - 6, k.1 + 10, 3, k.3 - 20), 0).grund(&grund);
    let mut lauf = z.lauf.get();
    let e = f(&r, &mut lauf, &mut |teil| liste_malen(z, teil));
    z.lauf.set(lauf);
    e
}

fn liste_malen(z: &Zustand, teil: &ui::Teil) {
    let f = ui::farben();
    let (x, _, b, _) = teil.sicht;
    for (i, y) in teil.zeilen(z.geraete.len(), ZEILE_H) {
        let (name, mac) = &z.geraete[i];
        let fragt = z.loeschen == Some(i);
        let name = if fragt { format!("{}{}{}", t("Delete ", ""), crate::in_anfuehrung(&name), t("?", " löschen?")) } else { name.clone() };
        let mac = mac_text(mac);
        // links die Hauptsache der Zeile, rechts Papierkorb bzw. Abbrechen
        let (links, rechts) = ((x + b - 180, y + 3, 116, 40), (x + b - 56, y + 3, 44, 40));
        sys::malen(|m| {
            if i > 0 {
                ui::z_linie(m, f, x + 16, y, b - 28);
            }
            ui::z_text(m, x + 16, y + 16, b - 212, Schrift::TextFett, &name, f.text);
            ui::z_text(m, x + 16, y + 33, b - 212, Schrift::Klein, &mac, f.text2);
            if fragt {
                ui::z_knopf(m, f, links, Art::Gefahr, None, t("Delete", "Löschen"));
                ui::z_knopf(m, f, rechts, Art::Normal, Some(Zeichen::Zu), "");
            } else {
                ui::z_knopf(m, f, links, Art::Normal, Some(Zeichen::Aus), t("Wake", "Wecken"));
                ui::z_knopf(m, f, rechts, Art::Flach, Some(Zeichen::Papierkorb), "");
            }
        });
        let i = i as u32;
        teil.ziel(if fragt { K_LOESCHEN } else { K_WECKEN } + i, links);
        teil.ziel(if fragt { K_ABBRECHEN } else { K_LOESCHEN } + i, rechts);
    }
}

/// Frisch lesen, ändern, speichern: Ein zweites Fenster kann inzwischen
/// selbst etwas gespeichert haben.
fn aendern(z: &mut Zustand, f: impl FnOnce(&mut Vec<(String, [u8; 6])>)) {
    let mut v = geraete_lesen(&crate::konfig::wol());
    f(&mut v);
    let text = geraete_text(&v);
    crate::konfig::wol_setzen(&text);
    z.geraete = geraete_lesen(&text);
}

fn voll(z: &mut Zustand) {
    z.meldung = Some((t("List is full (5 devices)", "Liste ist voll (5 Geräte)").into(), false));
}

/// Neues Gerät: Name, dann MAC abfragen.
fn neu(z: &mut Zustand) {
    z.geraete = geraete_lesen(&crate::konfig::wol());
    if z.geraete.len() >= MAX {
        voll(z);
        return;
    }
    let Some(name) = crate::dateimanager::name_dialog(t("Device name", "Name des Geräts"), "") else { return };
    // Ein Tippfehler: Das Getippte bleibt stehen, der Titel sagt, was fehlt
    let (mut frage, mut text) = (t("MAC address, e.g. AABBCCDDEEFF", "MAC-Adresse, z. B. AABBCCDDEEFF"), String::new());
    let m = loop {
        let Some(s) = crate::dateimanager::nochmal_dialog(frage, &text) else { return };
        if let Some(m) = mac_lesen(&s) {
            break m;
        }
        (frage, text) = (t("MAC address: 12 characters, 0-9 and A-F", "MAC-Adresse: 12 Zeichen, 0-9 und A-F"), s);
    };
    let mut platz = true;
    aendern(z, |v| {
        platz = v.len() < MAX;
        if platz {
            v.push((name, m));
        }
    });
    if !platz {
        voll(z);
        return;
    }
    z.lauf.get_mut().zeigen(z.geraete.len() as i32 - 1, ZEILE_H, z.geraete.len() as i32 * ZEILE_H, liste_lage().3);
    z.meldung = Some((format!("{} {}", t("Saved:", "Gespeichert:"), mac_text(&m)), true));
}

/// Programm „wol“.
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn programm() {
    let mut z = Zustand { geraete: geraete_lesen(&crate::konfig::wol()), loeschen: None, meldung: None, lauf: Default::default() };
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
                                Err(e) => (e, false),
                            });
                        }
                    }
                    id if (K_LOESCHEN..K_LOESCHEN + MAX as u32).contains(&id) => {
                        let i = (id - K_LOESCHEN) as usize;
                        if let Some(g) = z.geraete.get(i).filter(|_| loeschen_vorher == Some(i)).cloned() {
                            aendern(&mut z, |v| {
                                if let Some(i) = v.iter().position(|a| *a == g) {
                                    v.remove(i);
                                }
                            });
                            z.lauf.get_mut().rollen(0, z.geraete.len() as i32 * ZEILE_H, liste_lage().3);
                            z.meldung = Some((format!("{} {}", t("Deleted:", "Gelöscht:"), g.0), true));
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
        if z.geraete.is_empty() {
            sys::rollen();
        } else {
            mit_liste(&z, |r, lauf, malen| r.rollen(lauf, malen));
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
