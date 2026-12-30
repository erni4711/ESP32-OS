//! Schnelleinstellungen (`@schnell`, Z81): Tipp auf WLAN oder Akku in der
//! Taskleiste. Auf einer Glasplatte (Z117, wie das Startmenü; vorher schien
//! zwischen den Kacheln die Schrift der Widgets durch): WLAN, dunkles Design,
//! Sperren, Ruhe und zwei senkrechte Regler für Helligkeit und Lautstärke.
//! Links daneben die letzten Mitteilungen (Z90), wenn es welche gibt.

use crate::konfig;
use crate::shell::starten;
use crate::ui::{self, Lage, Schrift, Zeichen, Zug, Zugbild};
use core::sync::atomic::Ordering::Relaxed;
use kern::glas::Kulisse;
use kern::sprache::t;
use kern::sys;

/// Höhe einer Kachel und Breite der Regler, Abstand.
const U: i32 = 50;
const L: i32 = 8;
/// Fenster auf dem Bildschirm (rechts unten über der Taskleiste): Rand für
/// den Schatten der Platte und in ihr bis zu den Kacheln.
const SCHATTEN: i32 = 4;
const RAND: i32 = SCHATTEN + 10;
const RADIUS: i32 = 26;
const FH: i32 = 3 * U + 2 * L + 2 * RAND;
const FY: i32 = 314 - FH;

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
const LISTE: Lage = (SCHATTEN, SCHATTEN, LISTE_B, FH - 2 * SCHATTEN);
/// Mit der Karte ist das Fenster um so viel breiter; die Kacheln rücken im
/// Fenster nach rechts und bleiben auf dem Bildschirm, wo sie sind.
const MIT_LISTE: i32 = LISTE_B + 6;

/// Lage von allem im Fenster; hängt am Stil.
struct Masse {
    /// Breite des Fensters und seine Stelle auf dem Bildschirm
    fw: i32,
    fx: i32,
    platte: Lage,
    wlan: Lage,
    design: Lage,
    sperren: Lage,
    ruhe: Lage,
    hell: Lage,
    ton: Lage,
    /// beide Regler: hier zieht der Finger sofort
    regler: Lage,
}

impl Masse {
    /// `b` = Breite der Kacheln links.
    const fn neu(b: i32) -> Masse {
        const fn kachel(b: i32, s: i32, z: i32, breit: i32) -> Lage {
            (RAND + s * (b + L), RAND + z * (U + L), breit * b + (breit - 1) * L, U)
        }
        // die Regler rechts davon, über alle Zeilen
        const fn saeule(b: i32, s: i32) -> Lage {
            (RAND + 2 * (b + L) + s * (U + L), RAND, U, 3 * U + 2 * L)
        }
        let fw = 2 * b + 2 * U + 3 * L + 2 * RAND;
        let (hell, ton) = (saeule(b, 0), saeule(b, 1));
        Masse {
            fw,
            fx: 640 - fw,
            platte: (SCHATTEN, SCHATTEN, fw - 2 * SCHATTEN, FH - 2 * SCHATTEN),
            wlan: kachel(b, 0, 0, 2),
            design: kachel(b, 0, 1, 1),
            sperren: kachel(b, 1, 1, 1),
            ruhe: kachel(b, 0, 2, 2),
            hell,
            ton,
            regler: (hell.0, hell.1, ton.0 + ton.2 - hell.0, hell.3),
        }
    }
}

/// So breit, dass zwei Kacheln den Namen des WLANs zeigen (mit 50 blieb davon
/// „Heim…“).
static NEU: Masse = Masse::neu(64);
/// Stil „KolibriOS“: wie immer.
static ALT: Masse = Masse::neu(50);

fn masse() -> &'static Masse {
    if kern::thema::oldschool() { &ALT } else { &NEU }
}

/// Bildschirm-Mitte einer Kachel – für Tests und den Autopiloten.
pub fn mitte(was: &str) -> Option<(i32, i32)> {
    let m = masse();
    let (x, y, w, h) = match was {
        "wlan" => m.wlan,
        "design" => m.design,
        "sperren" => m.sperren,
        "ruhe" => m.ruhe,
        "hell" => m.hell,
        "ton" => m.ton,
        _ => return None,
    };
    Some((m.fx + x + w / 2, FY + y + h / 2))
}

/// Stufe 0–10 für den Finger bei `y` auf dem Regler `l`; unten und oben etwas
/// Spielraum, damit 0 und 10 leicht zu treffen sind.
fn stufe((_, ry, _, h): Lage, y: i32) -> u8 {
    let weg = h - 28;
    ((ry + h - 14 - y) * 10 + weg / 2).div_euclid(weg).clamp(0, 10) as u8
}

/// So hoch ist der Regler `l` bei Stufe `v` gefüllt …
fn fuellung((.., h): Lage, v: u8) -> i32 {
    (h * i32::from(v) + 5) / 10
}

/// … und so hoch unter dem Finger bei `y`: Dazwischen folgt sie ihm.
fn fuellung_bei((_, ry, _, h): Lage, y: i32, min: u8) -> i32 {
    let weg = h - 28;
    (h * (ry + h - 14 - y).clamp(weg * i32::from(min) / 10, weg) + weg / 2) / weg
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

/// Die letzten Mitteilungen auf der Karte links.
struct Liste {
    /// samt Uhrzeit oder Datum
    alle: Vec<(crate::notify::Eintrag, String)>,
    lauf: ui::Bildlauf,
    /// Breite des Fensters
    fw: i32,
}

impl Liste {
    fn holen(&mut self) {
        self.alle = crate::notify::verlauf().into_iter().map(|e| (wann(e.zeit), e)).map(|(w, e)| (e, w)).collect();
    }

    /// Kopf der Karte.
    fn kopf_malen(&self, z: &mut kern::grafik::Zeichner<'_>) {
        let f = ui::farben();
        let (x, y, w, h) = LISTE;
        let cy = y + LISTE_KOPF / 2 + 2;
        let b = ui::z_text(z, x + 16, cy, 200, Schrift::KleinFett, t("Notifications", "Mitteilungen"), f.text2);
        if self.alle.is_empty() {
            ui::z_mitte(z, x, y + h / 2 + 8, w, Schrift::Text, t("Nothing new", "Nichts Neues"), f.text2);
            return;
        }
        if self.alle.len() > LISTE_N {
            ui::z_text(z, x + 16 + b + 8, cy, 120, Schrift::Klein, &self.alle.len().to_string(), f.text2);
        }
        ui::z_zeichen(z, x + w - 24, cy, 20, Zeichen::Papierkorb, f.text);
    }

    /// Die Mitteilungen als Rollfläche. (Nr. 1: Neben der Karte bewegt der
    /// Finger etwas anderes.)
    fn mit<R>(&mut self, k: Option<&Kulisse>, f: impl FnOnce(&ui::Rollbild<'_>, &mut ui::Bildlauf, &mut dyn FnMut(&ui::Teil)) -> R) -> R {
        let (alle, fw) = (&self.alle, self.fw);
        let grund = |l: Lage| {
            sys::malbereich(Some(l));
            sys::malen(|z| {
                untergrund(z, k, fw);
                platte(z, k, fw, LISTE);
            });
            sys::malbereich(None);
        };
        let l = (LISTE.0, LISTE.1 + LISTE_KOPF, LISTE.2, LISTE_N as i32 * LISTE_ZEILE);
        let leiste = (l.0 + l.2 - 7, l.1 + 4, 4, l.3 - 24);
        let r = ui::Rollbild::neu(l, alle.len() as i32 * LISTE_ZEILE).nr(1, 0).zeilen(0, LISTE_ZEILE).leiste(leiste, 0).grund(&grund);
        f(&r, &mut self.lauf, &mut |teil| {
            sys::malen(|z| teil.zeilen(alle.len(), LISTE_ZEILE).for_each(|(i, y)| zeile_malen(z, &alle[i], y)));
            for (i, y) in teil.zeilen(alle.len(), LISTE_ZEILE) {
                let e = &alle[i].0;
                if !e.ziel.is_empty() {
                    teil.ziel(K_MITTEILUNG + e.nr, (l.0 + 6, y + 1, l.2 - 12, LISTE_ZEILE - 2));
                }
            }
        })
    }
}

/// Eine Mitteilung, Oberkante `zy`.
fn zeile_malen(z: &mut kern::grafik::Zeichner<'_>, (e, wann): &(crate::notify::Eintrag, String), zy: i32) {
    let f = ui::farben();
    let fett = Schrift::KleinFett;
    let (x, _, w, _) = LISTE;
    ui::z_linie(z, f, x + 14, zy, w - 28);
    let cy = zy + LISTE_ZEILE / 2;
    let (farbe, zeichen) = crate::notify::symbol(e.symbol.unwrap_or(' '));
    z.scheibe(x + 29, cy, 28, farbe);
    ui::z_zeichen(z, x + 29, cy, 18, zeichen, 0xFFFFFF);
    let zb = kern::glatt::breite(Schrift::Klein, wann);
    ui::z_rechts(z, x + w - 14, cy - if e.text.is_empty() { 0 } else { 8 }, 60, Schrift::Klein, wann, f.text2);
    let platz = w - 52 - 14;
    if e.text.is_empty() {
        // eine Zeile, oder zwei, wenn der Satz länger ist
        let (a, b) = if kern::thema::oldschool() { (e.titel.as_str(), "") } else { ui::zwei_zeilen(fett, &e.titel, platz - zb - 8) };
        let versatz = if b.is_empty() { 0 } else { 8 };
        ui::z_text(z, x + 52, cy - versatz, platz - zb - 8, fett, a, f.text);
        ui::z_text(z, x + 52, cy + versatz, platz - zb - 8, fett, b, f.text);
    } else {
        ui::z_text(z, x + 52, cy - 8, platz - zb - 8, fett, &e.titel, f.text);
        let pfeil = if e.ziel.is_empty() { 0 } else { 16 };
        ui::z_text(z, x + 52, cy + 9, platz - pfeil, Schrift::Klein, &e.text, f.text2);
        if pfeil > 0 {
            ui::z_zeichen(z, x + w - 21, cy + 9, 14, Zeichen::Vor, f.text2);
        }
    }
}

/// Was hinter dem `fw` breiten Fenster liegt.
fn untergrund(z: &mut kern::grafik::Zeichner<'_>, k: Option<&Kulisse>, fw: i32) {
    match k {
        Some(k) => k.einsetzen(z, (0, 0, fw, FH), (640 - fw, FY)),
        None => z.fuellen565(0, 0, fw, FH, kern::grafik::zu565(ui::farben().grund)),
    }
}

/// Glasplatte `l` im Fenster (Breite `fw`).
fn platte(z: &mut kern::grafik::Zeichner<'_>, k: Option<&Kulisse>, fw: i32, l: Lage) {
    // Rand weich: gespiegelte Schrift darin sähe wie ein Fehler aus
    let glas = kern::glas::Material { scharf: 0, ..ui::farben().feld };
    ui::z_platte_in(z, (0, 0, fw, FH), l, RADIUS, &glas, k, (640 - fw, FY));
}

/// `hoch` = Höhe der Füllung ([`fuellung`]).
fn regler(z: &mut kern::grafik::Zeichner<'_>, l: Lage, hoch: i32, was: Zeichen) {
    let f = ui::farben();
    let (x, y, w, h) = l;
    ui::z_schleier(z, l, w / 2, f.bahn);
    // Füllung von unten, in der Form der Kapsel beschnitten. Weiss hebt sich
    // nur auf Glas ab; auf einer hellen Platte trägt sie die Akzentfarbe
    let glas = kern::thema::STIL.load(Relaxed) == kern::thema::GLAS;
    if hoch > 0 {
        let alt = z.clip;
        z.clip = alt.schnitt(kern::grafik::Clip { x0: 0, y0: y + h - hoch, x1: z.ox + masse().fw, y1: FH });
        ui::z_schleier(z, l, w / 2, if glas { (0xFFFFFF, if f.dunkel { 226 } else { 246 }) } else { (kern::thema::akzent(), 256) });
        z.clip = alt;
    }
    // Zeichen unten: auf der Füllung in deren Gegenfarbe
    let farbe = if hoch <= 32 { f.text } else if glas { 0x101624 } else { 0xFFFFFF };
    ui::z_zeichen(z, x + w / 2, y + h - 25, 24, was, farbe);
}

fn ton_zeichen(v: u8) -> Zeichen {
    if v == 0 { Zeichen::LautsprecherAus } else { Zeichen::Lautsprecher }
}

/// Ein Regler unter dem Finger (Helligkeit oder Ton): Nur er entsteht neu.
struct Gehalten {
    hell: bool,
    v: u8,
    hoch: i32,
    /// die Platte darunter, und mit dem wievielten Bild des Fensters gemerkt
    grund: ui::Hinten,
    nr: u32,
}

impl Gehalten {
    fn lage(&self) -> Lage {
        if self.hell { masse().hell } else { masse().ton }
    }

    fn malen(&mut self, k: Option<&Kulisse>, dx: i32, nr: u32) {
        let (m, l, was) = (masse(), self.lage(), if self.hell { Zeichen::Sonne } else { ton_zeichen(self.v) });
        if core::mem::replace(&mut self.nr, nr) != nr {
            self.grund.weg();
        }
        self.grund.platz((l.0 + dx, l.1, l.2, l.3), kern::mass::display());
        let (hoch, fw) = (self.hoch, m.fw + dx);
        sys::neuzeichnen(3);
        sys::malen(|z| {
            self.grund.setzen(z, |z| {
                untergrund(z, k, fw);
                platte(z, k, fw, (m.platte.0 + dx, m.platte.1, m.platte.2, m.platte.3));
            });
            z.ox += dx;
            regler(z, l, hoch, was);
        });
        sys::neuzeichnen(2);
    }
}

/// `dx` = Breite der Karte links (0 oder [`MIT_LISTE`]).
fn zeichnen(k: Option<&Kulisse>, dx: i32, liste: &mut Liste) {
    let f = ui::farben();
    let wlan = crate::leiste::wlan_stand();
    let netz = kern::wlan::verbunden_mit();
    let m = masse();
    if dx > 0 {
        liste.holen();
    }
    sys::neuzeichnen(1);
    let (fx, fw) = (m.fx - dx, m.fw + dx);
    sys::fenster((fx as u32) << 16 | (fw - 1) as u32, (FY as u32) << 16 | (FH - 1) as u32, 0x01_000000, 0, Some("@schnell"));
    sys::malen(|z| {
        untergrund(z, k, fw);
        if dx > 0 {
            platte(z, k, fw, LISTE);
            liste.kopf_malen(z);
        }
        platte(z, k, fw, (m.platte.0 + dx, m.platte.1, m.platte.2, m.platte.3));
        z.ox += dx;
        for l in [m.wlan, m.design, m.sperren, m.ruhe] {
            ui::z_perle(z, l, U / 2, f.perle);
        }
        let (x, y, w, h) = m.wlan;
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
        // (neu stehen Sonne und Mond für Helligkeit und Ruhe)
        let (design, ruhe) = match (kern::thema::oldschool(), f.dunkel) {
            (false, _) => (Zeichen::Kontrast, Zeichen::Mond),
            (true, true) => (Zeichen::Sonne, Zeichen::Aus),
            (true, false) => (Zeichen::Mond, Zeichen::Aus),
        };
        for ((x, y, w, h), was) in [(m.design, design), (m.sperren, Zeichen::Schloss)] {
            ui::z_zeichen(z, x + w / 2, y + h / 2, 24, was, f.text);
        }
        let (x, y, w, h) = m.ruhe;
        ui::z_zeichen(z, x + 25, y + h / 2, 24, ruhe, f.text);
        ui::z_text(z, x + 49, y + h / 2, w - 58, Schrift::KleinFett, t("Sleep", "Ruhe"), f.text);
    });
    sys::malen(|z| {
        z.ox += dx;
        regler(z, m.hell, fuellung(m.hell, konfig::HELLIGKEIT.load(Relaxed)), Zeichen::Sonne);
        let v = konfig::LAUTSTAERKE.load(Relaxed);
        regler(z, m.ton, fuellung(m.ton, v), ton_zeichen(v));
    });
    for (id, l) in [(K_WLAN, m.wlan), (K_DESIGN, m.design), (K_SPERREN, m.sperren), (K_RUHE, m.ruhe)] {
        ui::ziel(id, (l.0 + dx, l.1, l.2, l.3));
    }
    if dx > 0 && !liste.alle.is_empty() {
        liste.mit(k, |r, lauf, malen| r.zeichnen(lauf, malen));
        ui::ziel(K_LEEREN, (LISTE.0 + LISTE.2 - 46, LISTE.1, 44, LISTE_KOPF + 4));
    }
    sys::zeichenflaeche_setzen(Some((m.regler.0 + dx, m.regler.1, m.regler.2, m.regler.3)));
    sys::neuzeichnen(2);
}

/// Schnelleinstellungen.
#[cfg_attr(target_os = "espidf", optimize(size))]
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
    let m = masse();
    let holen = || sys::unterlage(m.fx - dx, FY, m.fw + dx, FH, 18);
    let mut dahinter = crate::shell::dahinter();
    let mut k = holen();
    // Z117: Wechselt das Aussehen (die Kachel „Dunkel“), gilt das Bild von
    // unten nicht mehr: erst über dem neuen Hintergrundbild zeichnen, und
    // sobald alles andere fertig ist, das Bild neu holen
    let mut aussehen = crate::leiste::aussehen_stand();
    let mut veraltet = false;
    // so oft ist das ganze Fenster entstanden
    let bilder = core::cell::Cell::new(0u32);
    let bild = |k: &Option<kern::glas::Unterlage>, veraltet: bool, liste: &mut Liste| {
        bilder.set(bilder.get() + 1);
        if veraltet { zeichnen(kern::glas::desktop().as_deref(), dx, liste) } else { zeichnen(k.as_deref(), dx, liste) }
    };
    let mut zug = Zug::neu((m.regler.0 + dx, m.regler.1, m.regler.2, m.regler.3));
    // welchen Regler der Finger hält
    let mut haelt: Option<Gehalten> = None;
    let mut gezeigt = false;
    let mut liste = Liste { alle: Vec::new(), lauf: ui::Bildlauf::default(), fw: m.fw + dx };
    // (die Nummer zählt nur, wenn die Liste zu sehen ist)
    let stand_jetzt = || (ui::farben().dunkel, crate::leiste::wlan_stand(), if dx > 0 { crate::notify::NUMMER.load(Relaxed) } else { 0 });
    let mut stand = stand_jetzt();
    let still = crate::uhr::KLINGELN.load(Relaxed) == 0;
    loop {
        match if haelt.is_some() { sys::warte_bild() } else { sys::warte_ereignis_max(10) } {
            1 => {
                if core::mem::replace(&mut aussehen, crate::leiste::aussehen_stand()) != aussehen {
                    k = None;
                    veraltet = true;
                }
                bild(&k, veraltet, &mut liste);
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
                    konfig::design_umschalten();
                }
                K_LEEREN => {
                    crate::notify::verlauf_leeren();
                    liste.lauf = ui::Bildlauf::default();
                    bild(&k, veraltet, &mut liste);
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
            6 if !liste.alle.is_empty() => {
                let neu = if veraltet { kern::glas::desktop() } else { None };
                let k = if veraltet { neu.as_deref() } else { k.as_deref() };
                liste.mit(k, |r, lauf, malen| r.rollen(lauf, malen));
            }
            _ => {}
        }
        // (klingelt es, kommt die Uhr nach vorn: Dahinter bliebe das hier offen)
        if still && crate::uhr::KLINGELN.load(Relaxed) != 0 {
            // (liegt der Finger noch auf einem Regler, gilt sein Wert)
            if let Some(h) = haelt {
                let _ = if h.hell { konfig::helligkeit_setzen(h.v) } else { konfig::lautstaerke_setzen(h.v) };
            }
            return;
        }
        let tasten = sys::maus(3);
        match zug.schritt(tasten) {
            Zugbild::Zieht(x, y) => {
                let h = haelt.get_or_insert_with(|| Gehalten { hell: x - dx < m.ton.0 - L / 2, v: u8::MAX, hoch: -1, grund: ui::Hinten::default(), nr: 0 });
                let (l, min) = (h.lage(), u8::from(h.hell));
                let v = stufe(l, y).max(min);
                // (im Stil „KolibriOS“ von Stufe zu Stufe wie immer)
                let hoch = if kern::thema::oldschool() { fuellung(l, v) } else { fuellung_bei(l, y, min) };
                if h.v != v {
                    // gleich anwenden, erst beim Loslassen speichern
                    if h.hell { &konfig::HELLIGKEIT } else { &konfig::LAUTSTAERKE }.store(v, Relaxed);
                }
                if (h.v, h.hoch) != (v, hoch) {
                    (h.v, h.hoch) = (v, hoch);
                    let neu = if veraltet { kern::glas::desktop() } else { None };
                    h.malen(if veraltet { neu.as_deref() } else { k.as_deref() }, dx, bilder.get());
                }
            }
            Zugbild::Los => {
                if let Some(mut h) = haelt.take() {
                    // auf die Stufe, die jetzt gilt
                    let (l, neu) = (h.lage(), if veraltet { kern::glas::desktop() } else { None });
                    let (von, nach) = (h.hoch, fuellung(l, h.v));
                    ui::einrasten(von, nach, &mut |hoch| {
                        h.hoch = hoch;
                        h.malen(if veraltet { neu.as_deref() } else { k.as_deref() }, dx, bilder.get());
                    });
                    let _ = if h.hell { konfig::helligkeit_setzen(h.v) } else { konfig::lautstaerke_setzen(h.v) };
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
            if !leiste && !(m.fx - dx..m.fx + m.fw).contains(&x) || !leiste && !(FY..FY + FH).contains(&y) {
                return;
            }
        }
        if veraltet && !crate::shell::aussehen_kommt() && sys::andere_fertig() {
            veraltet = false;
            k = holen();
            bild(&k, veraltet, &mut liste);
        }
        if gezeigt && !veraltet && crate::shell::dahinter_neu(&mut dahinter) {
            // (das alte zuerst weg: Mit der Liste passen am Guition nicht
            // beide in den Heap)
            drop(k.take());
            k = holen();
            bild(&k, veraltet, &mut liste);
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
                bild(&k, veraltet, &mut liste);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stufen_ueber_die_ganze_hoehe() {
        let hell = NEU.hell;
        let (_, y, _, h) = hell;
        assert_eq!((stufe(hell, y), stufe(hell, y + h), stufe(hell, y + h / 2)), (10, 0, 5));
        // auf einer Stufe ist der Regler unter dem Finger so voll wie danach
        assert!((0..=10).all(|v| (fuellung_bei(hell, y + h - 14 - (h - 28) * i32::from(v) / 10, 0) - fuellung(hell, v)).abs() <= 1));
        let mut vorher = 10;
        for i in 0..h {
            let s = stufe(hell, y + i);
            assert!(s <= vorher && vorher - s <= 1);
            vorher = s;
        }
    }

    #[test]
    fn liegt_auf_dem_bildschirm() {
        const { assert!(LISTE_KOPF + LISTE_N as i32 * LISTE_ZEILE <= LISTE.3) };
        for m in [&NEU, &ALT] {
            assert!(m.fx - MIT_LISTE >= 0 && m.fx > 320);
            assert!(m.fx + m.ton.0 + m.ton.2 <= 636 && FY + m.ton.1 + m.ton.3 <= 312);
        }
    }
}
