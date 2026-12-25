//! Ersteinrichtung (P4, neu gestaltet mit Z81): startet von `@start`, solange
//! in den Einstellungen `setup=1` fehlt. Schritte per Touch: Sprache →
//! Aussehen (Stil, hell oder dunkel) → Tastaturlayout → WLAN (W3,
//! überspringbar) → Datum & Uhrzeit → fertig.

use crate::einstellungen::{
    FELDER, Kleinbilder, feld_aendern, felder_zu_utc, kacheln_zeichnen, ortszeit_felder, stil_kacheln, uhr_zeichnen,
};
use crate::konfig::{self, Design};
use crate::shell::{LEISTE_H, bild_auf, bildschirm};
use crate::tastatur::{Layout, layout};
use crate::ui::{self, Art, Lage, Schrift, UEBERALL, Zeichen};
use kern::sprache::{Sprache, aktuell, t};
use kern::sys;
use kern::thema;

pub const WEITER: u32 = 2;
pub const ZURUECK: u32 = 3;
/// Sprache: 10 Englisch, 11 Deutsch; Layout: 20 CH, 21 US.
pub const SPRACHE: u32 = 10;
pub const LAYOUT: u32 = 20;
/// Z81: Stil 50 + i, Design 60 + i.
pub const STIL: u32 = 50;
pub const DESIGN: u32 = 60;
/// Z78: Einstellungen von der SD-Karte zurückholen (nur mit Sicherung).
pub const HOLEN: u32 = 12;
/// Uhr: Plus 30 + Feld, Minus 40 + Feld.
pub const PLUS: u32 = 30;
pub const MINUS: u32 = 40;
/// WLAN-Liste: Knöpfe ab 100 (siehe `wlan`).
pub const WLAN: u32 = 100;
pub const WLAN_ZEILEN: usize = 3;

/// Schritte des Assistenten.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Schritt {
    Sprache,
    Aussehen,
    Tastatur,
    Wlan,
    Uhr,
    Fertig,
}

pub const SCHRITTE: [Schritt; 6] =
    [Schritt::Sprache, Schritt::Aussehen, Schritt::Tastatur, Schritt::Wlan, Schritt::Uhr, Schritt::Fertig];

/// Höhe des Arbeitsbereichs; Inhalt zwischen `X` und `X + B`.
const HOCH: i32 = 360 - LEISTE_H - 48 - 6;
const X: i32 = 100;
const B: i32 = 430;
/// Unterste Zeile: Zurück, Fortschritt, Weiter.
const FUSS: i32 = HOCH - 48;
const ZURUECK_LAGE: Lage = (10, FUSS, 130, 42);

/// „Weiter“ unten rechts im Arbeitsbereich.
pub fn weiter_lage() -> (i32, i32, i32, i32) {
    let skin = sys::stil(4, 0, 0, &mut []).0 as i32;
    let (sw, sh) = bildschirm();
    let h = sh - LEISTE_H - skin - 5;
    (sw - 10 - 8 - 160, h - 8 - 44, 160, 44)
}

/// Bildschirm-Mitte des Knopfs „Weiter“ (Tests).
pub fn weiter_mitte() -> (i32, i32) {
    let (x, y, w, h) = weiter_lage();
    (5 + x + w / 2, 48 + y + h / 2)
}

/// Alles, was die Schritte zeigen.
struct Zustand {
    schritt: usize,
    zeit: [i64; FELDER],
    /// Uhrzeit im Uhr-Schritt von Hand geändert? Nur dann wird sie gesetzt –
    /// sonst bliebe die eben per WLAN (NTP) gestellte Zeit nicht stehen
    zeit_geaendert: bool,
    logo: kolibri::dekoder::Rgba,
    wl: crate::wlan::Liste,
    /// Bildlauf der Netze
    lauf: ui::Bildlauf,
    bilder: Kleinbilder,
    meldung: String,
}

/// Grosse Überschrift eines Schritts mit Erklärung darunter.
fn ueberschrift(titel: &str, unter: &str) {
    let f = ui::farben();
    ui::text(X, 22, B + 80, Schrift::Gross, titel, f.text);
    ui::text(X, 48, B + 80, Schrift::Klein, unter, f.text2);
}

/// Zeile zum Auswählen mit Haken.
fn wahl(id: u32, (y, h): (i32, i32), name: &str, unter: &str, an: bool) {
    let f = ui::farben();
    let l = (X, y, B, h);
    if thema::oldschool() {
        let s = if unter.is_empty() { name.to_string() } else { format!("{name} ({unter})") };
        return ui::knopf(id, l, if an { Art::Haupt } else { Art::Normal }, &s);
    }
    sys::malen(|z| {
        ui::z_schleier(z, l, 14, if an { (thema::akzent(), if f.dunkel { 80 } else { 36 }) } else { f.fuellung });
        ui::z_text(z, X + 18, y + if unter.is_empty() { h / 2 } else { 17 }, B - 80, Schrift::TextFett, name, f.text);
        ui::z_text(z, X + 18, y + 35, B - 80, Schrift::Klein, unter, f.text2);
        ui::z_haken(z, f, X + B - 26, y + h / 2, an);
    });
    ui::ziel(id, l);
}

/// Sicht auf die Netze (Schritt WLAN).
const NETZE: Lage = (12, 0, 610, FUSS - 4);

fn netze_zeichnen(lauf: &ui::Bildlauf, wl: &crate::wlan::Liste) {
    let inhalt = crate::wlan::hoehe(wl);
    // nach einer neuen Suche können es weniger sein
    let oben = lauf.oben.min((inhalt - NETZE.3).max(0));
    let kanten = ui::Kanten::merken(NETZE, oben, inhalt);
    sys::malbereich(Some(NETZE));
    crate::wlan::zeichnen(wl, (20, -oben, 590), NETZE, WLAN_ZEILEN, WLAN);
    kanten.malen();
    sys::malbereich(None);
    if !thema::oldschool() {
        sys::malen(|m| ui::z_bildlauf(m, ui::farben(), (616, 6, 3, NETZE.3 - 12), inhalt, NETZE.3, oben));
    }
}

fn zeichnen(z: &Zustand) {
    zeichnen_mit(z, &z.wl);
}

fn zeichnen_mit(z: &Zustand, wl: &crate::wlan::Liste) {
    let f = ui::farben();
    let titel = &format!("{} {}", t("Welcome to", "Willkommen bei"), crate::shell::name());
    sys::neuzeichnen(1);
    let (sw, sh) = bildschirm();
    sys::fenster((sw - 1) as u32, (sh - LEISTE_H - 1) as u32, 0x33 << 24 | 0xF0F0F0, 0, Some(titel));
    sys::titel(titel);
    ui::seite();
    let mut meldung = (z.meldung.as_str(), false);
    match SCHRITTE[z.schritt] {
        Schritt::Sprache => {
            bild_auf(&z.logo, 18, 6, |_, _| 0);
            ueberschrift("Hello! / Hallo!", "Choose your language / Sprache wählen");
            let sicherung = crate::sicherung::info();
            // mit Sicherung rücken die Zeilen zusammen: der Knopf darunter
            // soll sich auch gut treffen lassen
            let h = if sicherung.is_some() { 42 } else { 50 };
            for (k, (name, s)) in [("English", Sprache::Englisch), ("Deutsch", Sprache::Deutsch)].iter().enumerate() {
                wahl(SPRACHE + k as u32, (66 + k as i32 * (h + 4 + (h - 42) / 4), h), name, "", aktuell() == *s);
            }
            if let Some(s) = sicherung {
                let text = format!(
                    "{} {}",
                    t("Restore from SD card:", "Von der SD-Karte zurückholen:"),
                    crate::sicherung::zeit_text(&s)
                );
                ui::knopf(HOLEN, (X, 162, B, 40), Art::Gewaehlt, &text);
            }
        }
        Schritt::Aussehen => {
            ueberschrift(
                t("How should it look?", "Wie soll es aussehen?"),
                t("You can change everything later under Personalise.", "Alles später änderbar unter Personalisieren."),
            );
            kacheln_zeichnen(&z.bilder, (X, B), 3, 100, &stil_kacheln(STIL), 62, UEBERALL);
            let namen = [t("Light", "Hell"), t("Dark", "Dunkel"), t("Automatic", "Automatisch")];
            ui::reiter(DESIGN, (X, 166, B, 38), &namen, konfig::design() as usize);
        }
        Schritt::Tastatur => {
            ueberschrift(
                t("Keyboard", "Tastatur"),
                t("Layout of the on-screen keyboard", "Layout der Bildschirmtastatur"),
            );
            let l = layout();
            wahl(LAYOUT, (66, 50), t("Swiss German", "Schweizerdeutsch"), "QWERTZ", l == Layout::Ch);
            wahl(LAYOUT + 1, (122, 50), "US", "QWERTY", l == Layout::Us);
        }
        Schritt::Wlan => {
            netze_zeichnen(&z.lauf, wl);
            meldung = (&wl.meldung, wl.meldung_ok || wl.meldung.ends_with("..."));
        }
        Schritt::Uhr => {
            ueberschrift(
                t("Date and time", "Datum und Uhrzeit"),
                t("With Wi-Fi the clock sets itself.", "Mit WLAN stellt sich die Uhr von selbst."),
            );
            uhr_zeichnen((X, 64, B), &z.zeit, PLUS, MINUS, UEBERALL);
        }
        Schritt::Fertig => {
            bild_auf(&z.logo, 18, 6, |_, _| 0);
            ueberschrift(
                t("All set", "Alles bereit"),
                t("Three things worth knowing:", "Drei Dinge, die sich lohnen:"),
            );
            let zweiter = if thema::oldschool() {
                (
                    Zeichen::Suche,
                    t("Start, then Search", "Start, dann Suchen"),
                    t("finds programs, files and calculates", "findet Programme und rechnet"),
                )
            } else {
                (
                    Zeichen::Hoch,
                    t("Swipe up from the taskbar", "Von der Taskleiste nach oben wischen"),
                    t("shows all open windows", "zeigt alle offenen Fenster"),
                )
            };
            // (Personalisieren stand schon bei „Wie soll es aussehen?“)
            let dritter = if thema::oldschool() {
                (
                    Zeichen::Palette,
                    t("Settings, Personalise", "Einstellungen, Personalisieren"),
                    t("style, colours, icons, wallpaper", "Stil, Farben, Symbole, Hintergrund"),
                )
            } else {
                (
                    Zeichen::Zurueck,
                    t("Swipe in from the left edge", "Vom linken Rand nach innen wischen"),
                    t("goes back", "geht zurück"),
                )
            };
            let tipps = [
                (
                    Zeichen::Maus,
                    t("Touch and hold", "Länger halten"),
                    t("opens a menu, like a right click", "öffnet ein Menü, wie ein Rechtsklick"),
                ),
                zweiter,
                dritter,
            ];
            sys::malen(|m| {
                for (i, (was, a, b)) in tipps.iter().enumerate() {
                    let y = 86 + i as i32 * 44;
                    ui::z_schleier(m, (X, y - 18, 36, 36), 18, (thema::akzent(), if f.dunkel { 80 } else { 36 }));
                    ui::z_zeichen(m, X + 18, y, 20, *was, thema::akzent_text());
                    ui::z_text(m, X + 50, y - 9, B, Schrift::TextFett, a, f.text);
                    ui::z_text(m, X + 50, y + 9, B, Schrift::Klein, b, f.text2);
                }
            });
        }
    }
    if !meldung.0.is_empty() {
        let l = (150, FUSS + 2, 290, 38);
        ui::meldung(l, meldung.0, meldung.1);
    } else if thema::oldschool() {
        let s = format!("{} {}/{}", t("Step", "Schritt"), z.schritt + 1, SCHRITTE.len());
        ui::mitte(150, FUSS + 21, 290, Schrift::Text, &s, f.text2);
    } else {
        // Fortschritt: ein Punkt je Schritt, der jetzige länger
        sys::malen(|m| {
            let n = SCHRITTE.len() as i32;
            let mut x = 315 - (n * 14 + 12) / 2;
            for i in 0..n {
                let jetzt = i == z.schritt as i32;
                let b = if jetzt { 20 } else { 8 };
                ui::z_schleier(m, (x, FUSS + 17, b, 8), 4, if jetzt { (thema::akzent(), 256) } else { f.bahn });
                x += b + 6;
            }
        });
    }
    if z.schritt > 0 {
        ui::knopf_mit(ZURUECK, ZURUECK_LAGE, Art::Normal, Some(Zeichen::Zurueck), t("Back", "Zurück"));
        sys::zurueck_setzen(ZURUECK);
    }
    let w = match SCHRITTE[z.schritt] {
        Schritt::Fertig => t("Finish", "Fertig"),
        Schritt::Uhr if z.zeit_geaendert => t("Set clock", "Uhr stellen"),
        Schritt::Wlan if !kern::wlan::zustand().verbunden => t("Skip", "Überspringen"),
        _ => t("Next", "Weiter"),
    };
    ui::knopf(WEITER, weiter_lage(), Art::Haupt, w);
    sys::neuzeichnen(2);
}

/// Programm „ersteinrichtung“.
pub fn programm() {
    let mut z = Zustand {
        schritt: 0,
        zeit: ortszeit_felder(),
        zeit_geaendert: false,
        logo: crate::shell::logo(64),
        wl: Default::default(),
        lauf: Default::default(),
        bilder: Kleinbilder::neu(),
        meldung: String::new(),
    };
    let mut wlan_zustand = kern::wlan::zustand();
    let mut dunkel = ui::farben().dunkel;
    // Neuzeichnen, Tasten, Knöpfe, Maus (Rollen)
    sys::maske(0x27);
    loop {
        // WLAN-Schritt: beim ersten Mal Netze suchen, danach den Zustand
        // alle 0,5 s prüfen
        let im_wlan = SCHRITTE[z.schritt] == Schritt::Wlan;
        if im_wlan && !z.wl.gesucht && kern::wlan::vorhanden() {
            crate::wlan::suchen(&mut z.wl);
            zeichnen(&z);
        }
        if crate::wlan::suche_abholen(&mut z.wl) && im_wlan {
            zeichnen(&z);
        }
        let e = match (im_wlan, z.wl.suche.is_some()) {
            (_, true) => sys::warte_ereignis_max(10),
            (true, false) => sys::warte_ereignis_max(50),
            (false, false) => sys::warte_ereignis(),
        };
        let s = sys::rollen().1;
        if s != 0 && im_wlan && !thema::oldschool() && z.lauf.schieben(s, crate::wlan::hoehe(&z.wl), NETZE.3) {
            let (x, y, w, h) = NETZE;
            sys::neuzeichnen(3);
            sys::knoepfe_weg(NETZE);
            ui::grund((x, y, w + 8, h));
            netze_zeichnen(&z.lauf, &z.wl);
            sys::neuzeichnen(2);
        }
        match e {
            0 if im_wlan => {
                let neu = kern::wlan::zustand();
                if neu != wlan_zustand {
                    wlan_zustand = neu;
                    zeichnen(&z);
                }
            }
            1 => {
                // Stil oder Design umgeschaltet: anderes Logo
                z.logo = crate::shell::logo(64);
                // Design umgeschaltet: Vorschaubild passend dazu
                if SCHRITTE[z.schritt] == Schritt::Aussehen && ui::farben().dunkel != dunkel {
                    dunkel = ui::farben().dunkel;
                    z.bilder.laden_erstes(dunkel);
                }
                zeichnen(&z);
            }
            3 => {
                let id = sys::knopf_id() >> 8;
                z.meldung.clear();
                match id {
                    // Schliessen ohne Abschluss: beim nächsten Start wieder
                    1 => {
                        // S4: Schliessen mit dem X gilt als erledigt – sonst
                        // kam die Einrichtung bei jedem Start wieder
                        let _ = konfig::einrichtung_abschliessen();
                        sys::ende()
                    }
                    ZURUECK => z.schritt = z.schritt.saturating_sub(1),
                    WEITER => {
                        match SCHRITTE[z.schritt] {
                            Schritt::Uhr if z.zeit_geaendert => {
                                let _ = konfig::uhr_setzen(felder_zu_utc(&z.zeit));
                                z.zeit_geaendert = false;
                            }
                            Schritt::Fertig => {
                                if !konfig::einrichtung_abschliessen() {
                                    sys::debug_text("Ersteinrichtung: nicht gespeichert\n");
                                }
                                sys::ende();
                            }
                            _ => {}
                        }
                        z.schritt += 1;
                    }
                    id if (SPRACHE..SPRACHE + 2).contains(&id) => {
                        let _ = konfig::sprache_setzen([Sprache::Englisch, Sprache::Deutsch][(id - SPRACHE) as usize]);
                    }
                    id if (STIL..STIL + 3).contains(&id) => {
                        let _ = konfig::stil_setzen((id - STIL) as u8);
                    }
                    id if (DESIGN..DESIGN + 3).contains(&id) => {
                        let _ =
                            konfig::design_setzen([Design::Hell, Design::Dunkel, Design::Auto][(id - DESIGN) as usize]);
                    }
                    HOLEN if SCHRITTE[z.schritt] == Schritt::Sprache => {
                        z.meldung = t("Restoring...", "Hole zurück...").into();
                        zeichnen(&z);
                        match crate::sicherung::zurueckholen() {
                            Ok((_, gescheitert)) => {
                                z.meldung = crate::einstellungen::zurueck_text(gescheitert);
                                zeichnen(&z);
                                crate::shell::starten("@neustart");
                                sys::ende();
                            }
                            Err(f) => {
                                sys::debug_text(&format!("Ersteinrichtung: {f:?}\n"));
                                z.meldung = f.text().into();
                            }
                        }
                    }
                    id if (LAYOUT..LAYOUT + 2).contains(&id) => {
                        let _ = konfig::layout_setzen([Layout::Ch, Layout::Us][(id - LAYOUT) as usize]);
                    }
                    id if (PLUS..PLUS + FELDER as u32).contains(&id) => {
                        feld_aendern(&mut z.zeit, (id - PLUS) as usize, 1);
                        z.zeit_geaendert = true;
                    }
                    id if (MINUS..MINUS + FELDER as u32).contains(&id) => {
                        feld_aendern(&mut z.zeit, (id - MINUS) as usize, -1);
                        z.zeit_geaendert = true;
                    }
                    id if SCHRITTE[z.schritt] == Schritt::Wlan && id >= WLAN => {
                        let mut wl = core::mem::take(&mut z.wl);
                        crate::wlan::knopf_behandeln(&mut wl, id, WLAN, WLAN_ZEILEN, &mut |l| zeichnen_mit(&z, l));
                        z.wl = wl;
                    }
                    _ => {}
                }
                match SCHRITTE[z.schritt] {
                    // Uhr-Schritt: aktuelle Zeit zeigen (beim Start gelesen
                    // wäre sie veraltet, nach dem WLAN-Schritt oft schon per
                    // NTP gestellt)
                    Schritt::Uhr if !z.zeit_geaendert => z.zeit = ortszeit_felder(),
                    Schritt::Aussehen if z.bilder.leer() => z.bilder.laden_erstes(dunkel),
                    _ => {}
                }
                if !crate::shell::aussehen_kommt() {
                    zeichnen(&z);
                }
            }
            _ => {}
        }
    }
}
