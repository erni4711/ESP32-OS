//! Schnelleinstellungen (`@schnell`, Z81): Tipp auf WLAN oder Akku in der
//! Taskleiste. Auf einer Glasplatte (Z117, wie das Startmenü; vorher schien
//! zwischen den Kacheln die Schrift der Widgets durch): WLAN, dunkles Design,
//! Sperren, Ruhe und zwei senkrechte Regler für Helligkeit und Lautstärke.
//! Links daneben die letzten Mitteilungen (Z90), wenn es welche gibt.

use crate::konfig::{self, Design};
use crate::shell::starten;
use crate::ui::{self, Lage, Schrift, Zeichen, Zug, Zugbild};
use core::sync::atomic::Ordering::Relaxed;
use kern::sprache::t;
use kern::sys;

/// Kantenlänge einer Kachel und Abstand.
const U: i32 = 50;
const L: i32 = 8;
/// Fenster auf dem Bildschirm (rechts unten über der Taskleiste): Rand für
/// den Schatten der Platte und in ihr bis zu den Kacheln.
const SCHATTEN: i32 = 4;
const RAND: i32 = SCHATTEN + 10;
const RADIUS: i32 = 26;
const FW: i32 = 4 * U + 3 * L + 2 * RAND;
const FH: i32 = 3 * U + 2 * L + 2 * RAND;
const FX: i32 = 640 - FW;
const FY: i32 = 314 - FH;
const PLATTE: Lage = (SCHATTEN, SCHATTEN, FW - 2 * SCHATTEN, FH - 2 * SCHATTEN);

const K_WLAN: u32 = 2;
const K_DESIGN: u32 = 3;
const K_SPERREN: u32 = 4;
const K_RUHE: u32 = 5;
pub const K_LEEREN: u32 = 6;
/// Mitteilung mit Ziel: K_MITTEILUNG + ihre Nummer (`Eintrag::nr`).
pub const K_MITTEILUNG: u32 = 20;

/// Karte mit den Mitteilungen: Breite, Kopf, Höhe einer Zeile.
const LISTE_B: i32 = 330;
const LISTE_KOPF: i32 = 36;
const LISTE_ZEILE: i32 = 49;
/// So viele passen hinein.
const LISTE_N: usize = 3;
const LISTE: Lage = (SCHATTEN, SCHATTEN, LISTE_B, PLATTE.3);
/// Mit der Karte ist das Fenster um so viel breiter; die Kacheln rücken im
/// Fenster nach rechts und bleiben auf dem Bildschirm, wo sie sind.
const MIT_LISTE: i32 = LISTE_B + 6;

/// Lage der Kachel in Spalte `s`, Zeile `z`, `b` Spalten breit, `h` Zeilen hoch.
const fn kachel(s: i32, z: i32, b: i32, h: i32) -> Lage {
    (RAND + s * (U + L), RAND + z * (U + L), b * U + (b - 1) * L, h * U + (h - 1) * L)
}
const WLAN: Lage = kachel(0, 0, 2, 1);
const DESIGN: Lage = kachel(0, 1, 1, 1);
const SPERREN: Lage = kachel(1, 1, 1, 1);
const RUHE: Lage = kachel(0, 2, 2, 1);
const HELL: Lage = kachel(2, 0, 1, 3);
const TON: Lage = kachel(3, 0, 1, 3);
/// Beide Regler: hier zieht der Finger sofort.
const REGLER: Lage = (HELL.0, HELL.1, TON.0 + TON.2 - HELL.0, HELL.3);

/// Bildschirm-Mitte einer Kachel – für Tests und den Autopiloten.
pub fn mitte(was: &str) -> Option<(i32, i32)> {
    let (x, y, w, h) = match was {
        "wlan" => WLAN,
        "design" => DESIGN,
        "sperren" => SPERREN,
        "ruhe" => RUHE,
        "hell" => HELL,
        "ton" => TON,
        _ => return None,
    };
    Some((FX + x + w / 2, FY + y + h / 2))
}

/// Stufe 0–10 für den Finger bei `y` auf dem Regler `l`; unten und oben etwas
/// Spielraum, damit 0 und 10 leicht zu treffen sind.
fn stufe((_, ry, _, h): Lage, y: i32) -> u8 {
    let weg = h - 28;
    ((ry + h - 14 - y) * 10 + weg / 2).div_euclid(weg).clamp(0, 10) as u8
}

/// Uhrzeit heute, sonst das Datum.
fn wann(zeit: i64) -> String {
    let (l, jetzt) = (kern::zeit::lokal(zeit), kern::zeit::lokal(kern::zeit::unix()));
    if l.div_euclid(86_400) == jetzt.div_euclid(86_400) {
        format!("{:02}:{:02}", l.rem_euclid(86_400) / 3600, l.rem_euclid(3600) / 60)
    } else {
        let (_, m, d) = kern::zeit::datum_aus_tagen(l.div_euclid(86_400));
        format!("{d}.{m}.")
    }
}

/// `liste` = die sichtbaren, `stelle` = „2–4 von 7“, wenn es mehr gibt.
fn liste_malen(z: &mut kern::grafik::Zeichner<'_>, liste: &[crate::notify::Eintrag], zeiten: &[String], stelle: &str) {
    let f = ui::farben();
    let (x, y, w, h) = LISTE;
    let titel = t("Notifications", "Mitteilungen");
    let b = ui::z_text(z, x + 16, y + LISTE_KOPF / 2 + 2, 200, Schrift::KleinFett, titel, f.text2);
    if liste.is_empty() {
        ui::z_mitte(z, x, y + h / 2 + 8, w, Schrift::Text, t("Nothing new", "Nichts Neues"), f.text2);
        return;
    }
    ui::z_text(z, x + 16 + b + 8, y + LISTE_KOPF / 2 + 2, 120, Schrift::Klein, stelle, f.text2);
    ui::z_zeichen(z, x + w - 24, y + LISTE_KOPF / 2 + 2, 20, Zeichen::Papierkorb, f.text);
    for (i, (e, wann)) in liste.iter().zip(zeiten).enumerate() {
        let zy = y + LISTE_KOPF + i as i32 * LISTE_ZEILE;
        ui::z_linie(z, f, x + 14, zy, w - 28);
        let cy = zy + LISTE_ZEILE / 2;
        let (farbe, zeichen) = crate::notify::symbol(e.symbol.unwrap_or(' '));
        z.scheibe(x + 29, cy, 28, farbe);
        ui::z_zeichen(z, x + 29, cy, 18, zeichen, 0xFFFFFF);
        let zb = kern::glatt::breite(Schrift::Klein, wann);
        ui::z_rechts(z, x + w - 14, cy - if e.text.is_empty() { 0 } else { 8 }, 60, Schrift::Klein, wann, f.text2);
        let platz = w - 52 - 14;
        if e.text.is_empty() {
            ui::z_text(z, x + 52, cy, platz - zb - 8, Schrift::KleinFett, &e.titel, f.text);
        } else {
            ui::z_text(z, x + 52, cy - 8, platz - zb - 8, Schrift::KleinFett, &e.titel, f.text);
            let pfeil = if e.ziel.is_empty() { 0 } else { 16 };
            ui::z_text(z, x + 52, cy + 9, platz - pfeil, Schrift::Klein, &e.text, f.text2);
            if pfeil > 0 {
                ui::z_zeichen(z, x + w - 21, cy + 9, 14, Zeichen::Vor, f.text2);
            }
        }
    }
}

fn regler(z: &mut kern::grafik::Zeichner<'_>, l: Lage, v: u8, was: Zeichen) {
    let f = ui::farben();
    let (x, y, w, h) = l;
    ui::z_schleier(z, l, w / 2, f.bahn);
    // Füllung von unten, in der Form der Kapsel beschnitten. Weiss hebt sich
    // nur auf Glas ab; auf einer hellen Platte trägt sie die Akzentfarbe
    let glas = kern::thema::STIL.load(Relaxed) == kern::thema::GLAS;
    let hoch = (h * i32::from(v) + 5) / 10;
    if hoch > 0 {
        let alt = z.clip;
        z.clip = alt.schnitt(kern::grafik::Clip { x0: 0, y0: y + h - hoch, x1: z.ox + FW, y1: FH });
        ui::z_schleier(z, l, w / 2, if glas { (0xFFFFFF, if f.dunkel { 226 } else { 246 }) } else { (kern::thema::akzent(), 256) });
        z.clip = alt;
    }
    // Zeichen unten: auf der Füllung in deren Gegenfarbe
    let farbe = if hoch <= 32 { f.text } else if glas { 0x101624 } else { 0xFFFFFF };
    ui::z_zeichen(z, x + w / 2, y + h - 25, 24, was, farbe);
}

/// `dx` = Breite der Karte links (0 oder [`MIT_LISTE`]), `oben` = erste
/// Mitteilung darin.
fn zeichnen(k: Option<&kern::glas::Kulisse>, dx: i32, oben: usize) {
    let f = ui::farben();
    let alle = if dx > 0 { crate::notify::verlauf() } else { Vec::new() };
    let oben = oben.min(alle.len().saturating_sub(LISTE_N));
    let liste: Vec<_> = alle.iter().skip(oben).take(LISTE_N).cloned().collect();
    let zeiten: Vec<String> = liste.iter().map(|e| wann(e.zeit)).collect();
    let stelle = if alle.len() > LISTE_N { format!("{}–{} {} {}", oben + 1, oben + LISTE_N, t("of", "von"), alle.len()) } else { String::new() };
    let wlan = crate::leiste::wlan_stand();
    let netz = kern::wlan::verbunden_mit();
    sys::neuzeichnen(1);
    let (fx, fw) = (FX - dx, FW + dx);
    sys::fenster((fx as u32) << 16 | (fw - 1) as u32, (FY as u32) << 16 | (FH - 1) as u32, 0x01_000000, 0, Some("@schnell"));
    sys::malen(|z| {
        match k {
            Some(k) => k.einsetzen(z, (0, 0, fw, FH), (fx, FY)),
            None => z.fuellen565(0, 0, fw, FH, kern::grafik::zu565(f.grund)),
        }
        // Rand weich: gespiegelte Schrift darin sähe wie ein Fehler aus
        let glas = kern::glas::Material { scharf: 0, ..f.feld };
        if dx > 0 {
            ui::z_glas(z, LISTE, RADIUS, &glas, k, (fx, FY), true);
            liste_malen(z, &liste, &zeiten, &stelle);
        }
        z.ox += dx;
        ui::z_glas(z, PLATTE, RADIUS, &glas, k, (FX, FY), true);
        for l in [WLAN, DESIGN, SPERREN, RUHE] {
            ui::z_perle(z, l, U / 2, f.perle);
        }
        let (x, y, w, h) = WLAN;
        let cy = y + h / 2;
        let an = wlan & 2 != 0;
        if an {
            z.scheibe(x + 25, cy, 38, kern::thema::akzent());
        } else {
            ui::z_schleier(z, (x + 6, cy - 19, 38, 38), 19, f.fuellung);
        }
        ui::z_zeichen(z, x + 25, cy - 1, 20, crate::leiste::wlan_zeichen(wlan), if an { 0xFFFFFF } else { f.text });
        let name = netz.as_deref().unwrap_or(t("Wi-Fi", "WLAN"));
        ui::z_text(z, x + 49, cy, w - 58, Schrift::KleinFett, name, if an { f.text } else { f.text2 });
        for ((x, y, w, h), was) in [(DESIGN, if f.dunkel { Zeichen::Sonne } else { Zeichen::Mond }), (SPERREN, Zeichen::Schloss)] {
            ui::z_zeichen(z, x + w / 2, y + h / 2, 24, was, f.text);
        }
        let (x, y, w, h) = RUHE;
        ui::z_zeichen(z, x + 25, y + h / 2, 24, Zeichen::Aus, f.text);
        ui::z_text(z, x + 49, y + h / 2, w - 58, Schrift::KleinFett, t("Sleep", "Ruhe"), f.text);
    });
    sys::malen(|z| {
        z.ox += dx;
        regler(z, HELL, konfig::HELLIGKEIT.load(Relaxed), Zeichen::Sonne);
        let v = konfig::LAUTSTAERKE.load(Relaxed);
        regler(z, TON, v, if v == 0 { Zeichen::LautsprecherAus } else { Zeichen::Lautsprecher });
    });
    for (id, l) in [(K_WLAN, WLAN), (K_DESIGN, DESIGN), (K_SPERREN, SPERREN), (K_RUHE, RUHE)] {
        ui::ziel(id, (l.0 + dx, l.1, l.2, l.3));
    }
    for (i, e) in liste.iter().enumerate() {
        if !e.ziel.is_empty() {
            ui::ziel(K_MITTEILUNG + e.nr, (LISTE.0 + 6, LISTE.1 + LISTE_KOPF + i as i32 * LISTE_ZEILE + 1, LISTE.2 - 12, LISTE_ZEILE - 2));
        }
    }
    if !liste.is_empty() {
        ui::ziel(K_LEEREN, (LISTE.0 + LISTE.2 - 46, LISTE.1, 44, LISTE_KOPF + 4));
    }
    sys::zeichenflaeche_setzen(Some((REGLER.0 + dx, REGLER.1, REGLER.2, REGLER.3)));
    sys::neuzeichnen(2);
}

/// Schnelleinstellungen.
pub fn programm() {
    // schon offen: der zweite Tipp auf die Leiste schliesst sie
    let eigen = kern::eigene_pid().unwrap_or(0);
    let andere: Vec<u32> = kern::liste().iter().filter(|p| p.name == "@schnell" && p.pid != eigen && !p.endet).map(|p| p.pid).collect();
    if !andere.is_empty() {
        for p in andere {
            kern::beende(p);
        }
        return;
    }
    sys::maske(0x27);
    sys::klappe();
    let dx = if crate::notify::verlauf().is_empty() { 0 } else { MIT_LISTE };
    crate::notify::UNGELESEN.store(0, Relaxed);
    let holen = || sys::unterlage(FX - dx, FY, FW + dx, FH, 18);
    let mut dahinter = crate::shell::dahinter();
    let mut k = holen();
    // Z117: Wechselt das Aussehen (die Kachel „Dunkel“), gilt das Bild von
    // unten nicht mehr: erst über dem neuen Hintergrundbild zeichnen, und
    // sobald alles andere fertig ist, das Bild neu holen
    let mut aussehen = crate::leiste::aussehen_stand();
    let mut veraltet = false;
    let bild = |k: &Option<kern::glas::Kulisse>, veraltet: bool, oben: usize| {
        if veraltet { zeichnen(kern::glas::desktop().as_deref(), dx, oben) } else { zeichnen(k.as_ref(), dx, oben) }
    };
    let mut zug = Zug::neu((REGLER.0 + dx, REGLER.1, REGLER.2, REGLER.3));
    // welchen Regler der Finger hält (true = Helligkeit) und der letzte Wert
    let mut haelt: Option<(bool, u8)> = None;
    let mut gezeigt = false;
    let mut oben = 0;
    // (die Nummer zählt nur, wenn die Liste zu sehen ist)
    let stand_jetzt = || (ui::farben().dunkel, crate::leiste::wlan_stand(), if dx > 0 { crate::notify::NUMMER.load(Relaxed) } else { 0 });
    let mut stand = stand_jetzt();
    loop {
        match sys::warte_ereignis_max(10) {
            1 => {
                if core::mem::replace(&mut aussehen, crate::leiste::aussehen_stand()) != aussehen {
                    k = None;
                    veraltet = true;
                }
                bild(&k, veraltet, oben);
                gezeigt = true;
            }
            2 => {
                let c = sys::taste();
                if c & 0xFF == 0 && (c >> 8) & 0xFF == 27 {
                    return;
                }
            }
            3 => match sys::knopf_id() >> 8 {
                K_WLAN => {
                    let _ = crate::einstellungen::oeffnen("wifi");
                    return;
                }
                K_DESIGN => {
                    let _ = konfig::design_setzen(if konfig::dunkel_soll() { Design::Hell } else { Design::Dunkel });
                }
                K_LEEREN => {
                    crate::notify::verlauf_leeren();
                    bild(&k, veraltet, oben);
                }
                id if id >= K_MITTEILUNG => {
                    if let Some(e) = crate::notify::verlauf().iter().find(|e| e.nr == id - K_MITTEILUNG) {
                        crate::notify::ziel_oeffnen(&e.ziel);
                        return;
                    }
                }
                K_SPERREN => return starten("@sperren"),
                K_RUHE => return starten("@ruhe"),
                1 => return,
                _ => {}
            },
            _ => {}
        }
        // Wischen blättert in den Mitteilungen
        let s = sys::maus(7) as i16 as i32;
        if s != 0 && dx > 0 {
            let hoechstens = crate::notify::verlauf().len().saturating_sub(LISTE_N) as i32;
            let neu = (oben as i32 + s.signum()).clamp(0, hoechstens) as usize;
            if neu != oben {
                oben = neu;
                bild(&k, veraltet, oben);
            }
        }
        let tasten = sys::maus(3);
        match zug.schritt(tasten) {
            Zugbild::Zieht(x, y) => {
                let hell = haelt.map_or(x - dx < TON.0 - L / 2, |h| h.0);
                let v = if hell { stufe(HELL, y).max(1) } else { stufe(TON, y) };
                if haelt.is_none_or(|h| h.1 != v) {
                    // gleich anwenden, erst beim Loslassen speichern
                    if hell { &konfig::HELLIGKEIT } else { &konfig::LAUTSTAERKE }.store(v, Relaxed);
                    haelt = Some((hell, v));
                    bild(&k, veraltet, oben);
                }
            }
            Zugbild::Los => {
                if let Some((hell, v)) = haelt.take() {
                    let _ = if hell { konfig::helligkeit_setzen(v) } else { konfig::lautstaerke_setzen(v) };
                }
            }
            Zugbild::Nichts => {}
        }
        // Druck daneben (auch auf die Leiste): zu
        if gezeigt && tasten & 3 << 8 != 0 {
            let p = sys::maus(0);
            let (x, y) = ((p >> 16) as i32, (p & 0xFFFF) as i32);
            // die Leiste startet uns bei WLAN/Akku ein zweites Mal – das
            // schliesst dann (oben)
            let leiste = y >= 312 && crate::leiste::auf_zustand(x);
            // (ein Tipp auf die Uhr öffnet dann wieder den Kalender: zu)
            if !leiste && !(FX - dx..FX + FW).contains(&x) || !leiste && !(FY..FY + FH).contains(&y) {
                return;
            }
        }
        if veraltet && !crate::shell::aussehen_kommt() && sys::andere_fertig() {
            veraltet = false;
            k = holen();
            bild(&k, veraltet, oben);
        }
        if gezeigt && !veraltet && crate::shell::dahinter_neu(&mut dahinter) {
            if let Some(neu) = holen() {
                k = Some(neu);
                bild(&k, veraltet, oben);
            }
        }
        // Design umgeschaltet, WLAN-Stand anders, neue Mitteilung: neu zeichnen
        let jetzt = stand_jetzt();
        if gezeigt && jetzt != stand {
            if jetzt.2 != stand.2 {
                crate::notify::UNGELESEN.store(0, Relaxed);
            }
            // (fürs Design kommt ein Neuzeichnen-Ereignis)
            let nur_design = (jetzt.1, jetzt.2) == (stand.1, stand.2);
            stand = jetzt;
            if !nur_design {
                bild(&k, veraltet, oben);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stufen_ueber_die_ganze_hoehe() {
        let (_, y, _, h) = HELL;
        assert_eq!((stufe(HELL, y), stufe(HELL, y + h), stufe(HELL, y + h / 2)), (10, 0, 5));
        let mut vorher = 10;
        for i in 0..h {
            let s = stufe(HELL, y + i);
            assert!(s <= vorher && vorher - s <= 1);
            vorher = s;
        }
    }

    #[test]
    fn liegt_auf_dem_bildschirm() {
        const { assert!(FX - MIT_LISTE >= 0 && LISTE_KOPF + LISTE_N as i32 * LISTE_ZEILE <= LISTE.3) };
        const { assert!(FX + TON.0 + TON.2 <= 636 && FY + TON.1 + TON.3 <= 312 && FX > 380) };
    }
}
