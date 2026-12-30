//! Ersteinrichtung (P4, neu gestaltet mit Z81): startet von `@start`, solange
//! in den Einstellungen `setup=1` fehlt. Schritte per Touch: Sprache →
//! Aussehen (Stil, hell oder dunkel) → Tastaturlayout → WLAN (W3,
//! überspringbar) → Zeitzone → Datum & Uhrzeit → fertig.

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
/// Zeitzone: 70 westwärts, 71 ostwärts.
pub const ZONE: u32 = 70;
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
    Zone,
    Uhr,
    Fertig,
}

pub const SCHRITTE: [Schritt; 7] = [Schritt::Sprache, Schritt::Aussehen, Schritt::Tastatur, Schritt::Wlan, Schritt::Zone, Schritt::Uhr, Schritt::Fertig];

/// Höhe des Arbeitsbereichs; Inhalt zwischen `X` und `X + B`.
fn hoehe_seite() -> i32 {
    kern::fenster::hoehe() - LEISTE_H - 48 - 6
}
const X: i32 = 100;
const B: i32 = 430;
/// Unterste Zeile: Zurück, Fortschritt, Weiter.
fn fuss() -> i32 {
    hoehe_seite() - 48
}
fn zurueck_lage() -> Lage {
    (10, fuss(), 130, 42)
}
/// „Weiter“ unten rechts im Arbeitsbereich.
pub fn weiter_lage() -> Lage {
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
    lauf: core::cell::Cell<ui::Bildlauf>,
    bilder: Kleinbilder,
    meldung: String,
    meldung_gut: bool,
    /// Womit und wann (1/100 s) es zu diesem Schritt ging
    kam: (u32, u32),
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
fn netze() -> Lage {
    (12, 0, 610, fuss() - 4)
}

/// Die Netze als Rollfläche. (Im Stil „KolibriOS“ blättern Knöpfe.)
fn mit_netzen<R>(z: &Zustand, wl: &crate::wlan::Liste, f: impl FnOnce(&ui::Rollbild<'_>, &mut ui::Bildlauf, &mut dyn FnMut(&ui::Teil)) -> R) -> R {
    use crate::wlan::{KOPF, ZEILE_H};
    let r = ui::Rollbild::neu(netze(), crate::wlan::hoehe(wl)).zeilen(KOPF, ZEILE_H).leiste((616, 6, 3, netze().3 - 12), 0);
    let mut lauf = z.lauf.get();
    let e = f(&r, &mut lauf, &mut |t| crate::wlan::zeichnen(wl, (20, t.y(0), 590), t, WLAN_ZEILEN, WLAN));
    z.lauf.set(lauf);
    e
}

fn zeichnen(z: &Zustand) {
    zeichnen_mit(z, &z.wl);
}

#[cfg_attr(target_os = "espidf", optimize(size))]
fn zeichnen_mit(z: &Zustand, wl: &crate::wlan::Liste) {
    let f = ui::farben();
    let titel = &format!("{} {}", t("Welcome to", "Willkommen bei"), crate::shell::name());
    sys::neuzeichnen(1);
    let (sw, sh) = bildschirm();
    sys::fenster((sw - 1) as u32, (sh - LEISTE_H - 1) as u32, 0x33 << 24 | 0xF0F0F0, 0, Some(titel));
    sys::titel(titel);
    ui::seite();
    let mut meldung = (z.meldung.as_str(), z.meldung_gut);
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
            ueberschrift(t("How should it look?", "Wie soll es aussehen?"), t("You can change everything later in Settings.", "Alles lässt sich später in den Einstellungen ändern."));
            kacheln_zeichnen(&z.bilder, (X, B), 3, 100, &stil_kacheln(STIL), 62, &ui::Teil::GANZ);
            let namen = [t("Light", "Hell"), t("Dark", "Dunkel"), t("Automatic", "Automatisch")];
            // (unter den Namen der Kacheln; mehr Luft, wo der Schirm höher ist)
            let y = if thema::oldschool() { 166 } else { 161 + (fuss() - 210) / 3 };
            ui::reiter(DESIGN, (X, y, B, 38), &namen, konfig::design() as usize);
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
            if thema::oldschool() {
                crate::wlan::zeichnen(wl, (20, 0, 590), &ui::Teil::GANZ, WLAN_ZEILEN, WLAN);
            } else {
                mit_netzen(z, wl, |r, lauf, malen| r.zeichnen(lauf, malen));
            }
            meldung = (&wl.meldung, wl.meldung_ok || wl.meldung.ends_with("..."));
        }
        Schritt::Zone => {
            ueberschrift(t("Where are you?", "Wo bist du?"), t("So the clock is right, in summer too.", "Damit die Uhr stimmt, auch im Sommer."));
            let i = crate::zonen::gewaehlt();
            for (k, (x, was, da)) in [(X, Zeichen::Zurueck, i > 0), (X + B - 52, Zeichen::Vor, i + 1 < crate::zonen::ZONEN.len())].into_iter().enumerate() {
                ui::knopf_mit(ZONE + k as u32, (x, 92, 52, 52), if da { Art::Normal } else { Art::Aus }, Some(was), "");
            }
            // (die Zeit dort hilft beim Suchen, sobald die Uhr gestellt ist)
            let gestellt = kern::zeit::ntp_gestellt_um().is_some();
            ui::mitte(X + 56, if gestellt { 108 } else { 118 }, B - 112, Schrift::Titel, crate::zonen::ZONEN[i].name(), f.text);
            if gestellt {
                let l = kern::zeit::lokal(kern::zeit::unix()).rem_euclid(86_400);
                ui::mitte(X + 56, 134, B - 112, Schrift::Text, &format!("{} {:02}:{:02}", t("It is now", "Dort ist es jetzt"), l / 3600, l / 60 % 60), f.text2);
            }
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
                    t("finds programs and calculates", "findet Programme und rechnet"),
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
                    t("Settings, Personalise", "Einstellungen, Aussehen"),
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
        let l = (150, fuss() + 2, 290, 38);
        ui::meldung(l, meldung.0, meldung.1);
    } else if thema::oldschool() {
        let s = format!("{} {}/{}", t("Step", "Schritt"), z.schritt + 1, SCHRITTE.len());
        ui::mitte(150, fuss() + 21, 290, Schrift::Text, &s, f.text2);
    } else {
        // Fortschritt: ein Punkt je Schritt, der jetzige länger
        sys::malen(|m| {
            let n = SCHRITTE.len() as i32;
            let mut x = 315 - (n * 14 + 12) / 2;
            for i in 0..n {
                let jetzt = i == z.schritt as i32;
                let b = if jetzt { 20 } else { 8 };
                ui::z_schleier(m, (x, fuss() + 17, b, 8), 4, if jetzt { (thema::akzent(), 256) } else { f.bahn });
                x += b + 6;
            }
        });
    }
    if z.schritt > 0 {
        ui::knopf_mit(ZURUECK, zurueck_lage(), Art::Normal, Some(Zeichen::Zurueck), t("Back", "Zurück"));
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
        meldung_gut: false,
        kam: (0, 0),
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
        // Verbindungsaufbau, solange man den Schritt sieht
        if im_wlan {
            let mut wl = core::mem::take(&mut z.wl);
            let neu = crate::wlan::nachsehen(&mut wl, &mut |l| zeichnen_mit(&z, l));
            z.wl = wl;
            if neu {
                zeichnen(&z);
            }
        } else {
            crate::wlan::verlassen(&mut z.wl);
        }
        let e = match (im_wlan, z.wl.wartet()) {
            (_, true) => sys::warte_ereignis_max(10),
            (true, false) => sys::warte_ereignis_max(50),
            (false, false) => sys::warte_ereignis(),
        };
        if e == 6 && im_wlan && !thema::oldschool() {
            mit_netzen(&z, &z.wl, |r, lauf, malen| r.rollen(lauf, malen));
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
                let schritt = z.schritt;
                z.meldung.clear();
                match id {
                    // „Weiter“ und „Zurück“ stehen auf jeder Seite gleich: Der
                    // zweite Tipp eines Doppeltipps überspränge eine ungesehen
                    _ if id == z.kam.0 && crate::doppeltipp(z.kam.1) => {}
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
                        z.meldung_gut = true;
                        zeichnen(&z);
                        match crate::sicherung::zurueckholen() {
                            Ok((_, gescheitert)) => {
                                z.meldung = crate::einstellungen::zurueck_text(gescheitert);
                                z.meldung_gut = gescheitert == 0;
                                zeichnen(&z);
                                crate::shell::neustart();
                                sys::ende();
                            }
                            Err(f) => {
                                sys::debug_text(&format!("Ersteinrichtung: {f:?}\n"));
                                z.meldung = f.text().into();
                                z.meldung_gut = false;
                            }
                        }
                    }
                    id if (LAYOUT..LAYOUT + 2).contains(&id) => {
                        let _ = konfig::layout_setzen([Layout::Ch, Layout::Us][(id - LAYOUT) as usize]);
                    }
                    id @ (ZONE | 71) => {
                        let i = crate::zonen::gewaehlt();
                        let neu = if id == ZONE { i.saturating_sub(1) } else { (i + 1).min(crate::zonen::ZONEN.len() - 1) };
                        let _ = crate::zonen::setzen(neu);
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
                if z.schritt != schritt {
                    z.kam = (id, sys::zeitzaehler());
                }
            }
            _ => {}
        }
    }
}
