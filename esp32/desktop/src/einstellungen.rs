//! Einstellungen (P3, neu gestaltet mit Z81): links eine Seitenleiste mit den
//! Bereichen, rechts der gewählte Bereich als Liste von Zeilen (Schalter,
//! Regler, Auswahl), die man wischt, wenn sie nicht ganz passt.
//!
//! Jede Seite ist eine Liste aus [`Zeile`]n; Lage, Zeichnen, Bildlauf und
//! Antippen sind für alle gleich. „Personalisieren“ stellt das ganze Aussehen
//! um: Stil (Liquid Glass, Schlicht, KolibriOS), Design, Glas, Akzentfarbe,
//! Symbole, Hintergrund, Widgets.
//!
//! Alles wird sofort in `/sys/settings/esp32os.ini` gespeichert (`konfig`).

use crate::konfig::{self, Design, Hintergrund, VERLAEUFE};
use crate::shell::{LEISTE_H, MOTIVE, NAME, VERSION, bildschirm, starten};
use crate::ui::{self, Art, Bildlauf, Lage, Schrift, Zeichen, Zug, Zugbild};
use core::sync::atomic::Ordering::Relaxed;
use kern::glatt;
use kern::sprache::{Sprache, t};
use kern::thema;
use kern::{sys, zeit};

// ------------------------------------------------------------- Kennungen
// Tests finden Knöpfe mit `ui::knopf_mitte("einstellungen", KENNUNG)`.

/// Seitenleiste: 200 + Index in [`SEITEN`].
pub const SEITE: u32 = 200;
/// Regler (Helligkeit bzw. Lautstärke) liegen in der Zeichenfläche und haben
/// keinen Knopf; ihre Lage liefert [`regler_lage`]. Im Stil „KolibriOS“ stehen
/// daneben zusätzlich − und +.
pub const MINUS: u32 = 55;
pub const PLUS: u32 = 56;
pub const NTP: u32 = 51;
/// Datum/Uhrzeit: Plus = 30 + Feld, Minus = 40 + Feld, Übernehmen 50.
pub const FELD_PLUS: u32 = 30;
pub const FELD_MINUS: u32 = 40;
pub const UEBERNEHMEN: u32 = 50;
pub const TOUCHPAD: u32 = 60;
pub const BEWEGUNG: u32 = 61;
/// Tastaturlayout: 70 + i (CH, US).
pub const LAYOUT: u32 = 70;
pub const DREHEN: u32 = 62;
/// Z85: Glas-Insel in der Taskleiste
pub const INSEL: u32 = 63;
/// Z161: freier Arbeitsspeicher in der Taskleiste
pub const LEISTE_SPEICHER: u32 = 168;
/// Z140: Weckton (Reihe `toene::NAMEN`); leise beginnen, Tasten, Mitteilungen.
pub const WECKTON: u32 = 400;
pub const TON: u32 = 64;
/// Sprache: 80 Englisch, 81 Deutsch.
pub const SPRACHE: u32 = 80;
/// „Licht aus nach“ 90 + i, „Ruhezustand nach“ 100 + i.
pub const AUS: u32 = 90;
pub const RUHE: u32 = 100;
/// WLAN-Liste: Knöpfe ab 110 (siehe `wlan`).
pub const WLAN: u32 = 110;
/// Sichtbare Netze auf der WLAN-Seite (Stil „KolibriOS“).
pub const WLAN_ZEILEN: usize = 4;
pub const UPDATE_SUCHEN: u32 = 160;
pub const UPDATE_INSTALLIEREN: u32 = 161;
pub const BROWSER: u32 = 177;
#[cfg(feature = "experimental-hati-eapps")]
pub const HATI_ADMIN: u32 = 179;
#[cfg(feature = "esphome-ota")]
pub const OTA_PASSWORD: u32 = 181;
/// Z78: jetzt sichern, zurückholen, automatisch.
pub const SICHERN: u32 = 165;
pub const ZURUECKHOLEN: u32 = 166;
pub const AUTO_SICHERN: u32 = 167;
/// Z50: Widgets an/aus (170 + Index in `widgets::ALLE`).
pub const WIDGET: u32 = 170;
pub const WETTER_ORT: u32 = 180;
/// Z51/Z67: Always-on (185 aus, 186 Uhr, 187 Fotos), PIN, jetzt sperren.
pub const ALWAYS_ON: u32 = 185;
pub const PIN: u32 = 182;
pub const JETZT_SPERREN: u32 = 183;
/// Z67: „Sperren nach“ 190 + Index in `konfig::SPERREN_WAHL` (190 = Aus).
pub const SPERREN: u32 = 190;
/// Personalisieren: Stil 300 + i, Design 310 + i, Glas 320 + i, Akzent
/// 330 + i, Symbole 340 + i, Motiv 350 + i, Verlauf 360 + i, eigenes Bild.
pub const STIL: u32 = 300;
pub const DESIGN: u32 = 310;
pub const GLAS: u32 = 320;
pub const AKZENT: u32 = 330;
pub const SYMBOLE: u32 = 340;
pub const MOTIV: u32 = 350;
pub const VERLAUF: u32 = 360;
pub const BILD: u32 = 370;
/// Uhr auf dem Sperrbildschirm (Reihe `uhrstile::NAMEN`)
pub const UHRSTIL: u32 = 380;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seite {
    Start,
    Wlan,
    Stil,
    Anzeige,
    Ton,
    Energie,
    Akku,
    Zeit,
    Touch,
    Sprache,
    Speicher,
    System,
}

/// Seitenleiste: (Seite, Parameter beim Start, englisch, deutsch, Zeichen).
pub const SEITEN: [(Seite, &str, &str, &str, Zeichen); 12] = [
    (Seite::Start, "", "Overview", "Übersicht", Zeichen::Info),
    (Seite::Wlan, "wifi", "Wi-Fi", "WLAN", Zeichen::Wlan3),
    (Seite::Stil, "style", "Personalise", "Personalisieren", Zeichen::Palette),
    (Seite::Anzeige, "display", "Display", "Anzeige", Zeichen::Sonne),
    (Seite::Ton, "sound", "Sound", "Ton", Zeichen::Lautsprecher),
    (Seite::Energie, "power", "Lock & power", "Sperre & Energie", Zeichen::Schloss),
    (Seite::Akku, "battery", "Battery", "Akku", Zeichen::AkkuRahmen),
    (Seite::Zeit, "time", "Date & time", "Datum & Zeit", Zeichen::Uhr),
    (Seite::Touch, "touch", "Touch & keys", "Touch & Tasten", Zeichen::Tastatur),
    (Seite::Sprache, "language", "Language", "Sprache", Zeichen::Welt),
    (Seite::Speicher, "storage", "Storage", "Speicher", Zeichen::Sd),
    (Seite::System, "system", "Updates", "Updates", Zeichen::Aktualisieren),
];

fn seite_von(name: &str) -> Seite {
    // Abschnitte einer Seite, siehe `abschnitt_von`
    if abschnitt_von(name) != 0 {
        return Seite::Stil;
    }
    SEITEN.iter().find(|s| s.1 == name && !name.is_empty()).map_or(Seite::Start, |s| s.0)
}

/// Abschnitt von „Personalisieren“, zu dem die Seite gleich rollt: 1
/// Hintergrund, 2 Widgets (0 = von vorn).
fn abschnitt_von(name: &str) -> u32 {
    match name {
        "wallpaper" => 1,
        "widgets" => 2,
        _ => 0,
    }
}

fn abschnitt_titel(a: u32) -> &'static str {
    match a {
        1 => t("Wallpaper", "Hintergrund"),
        _ => t("Widgets on the desktop", "Widgets auf dem Desktop"),
    }
}

/// Stelle in der Seitenleiste.
fn stelle(s: Seite) -> usize {
    SEITEN.iter().position(|x| x.0 == s).unwrap_or(0)
}

/// Kennung des Eintrags von `s` in der Seitenleiste (Tests).
pub fn seiten_knopf(s: Seite) -> u32 {
    SEITE + stelle(s) as u32
}

// ------------------------------------------------------------- Zeilen

/// Bild einer Kachel in einer Auswahl.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kachelbild {
    /// Vorschau eines Stils (`thema::GLAS` …)
    Stil(u8),
    /// Drei Symbole in der Darstellung `symbole::NAMEN[i]`
    Symbole(u8),
    /// Motiv (Index) bzw. Verlauf
    Motiv(usize),
    Verlauf(usize),
    /// eigenes Bild: Zeichen mit Text
    Datei,
    /// Uhr des Sperrbildschirms (`uhrstile`)
    Uhr(u8),
}

enum Zeile {
    /// Überschrift einer Gruppe
    Titel(&'static str),
    /// Fliesstext, umbrochen
    Text(String),
    Wert {
        id: u32,
        name: &'static str,
        wert: String,
    },
    Schalter {
        id: u32,
        name: &'static str,
        an: bool,
    },
    /// Regler mit Namen und Wert (höchstens einer je Seite)
    Regler {
        name: &'static str,
        wert: u8,
        min: u8,
        max: u8,
        links: Zeichen,
        rechts: Zeichen,
    },
    /// Name, darunter die Möglichkeiten als Reiter; `aktiv` = wählbar
    Wahl {
        id: u32,
        name: &'static str,
        texte: Vec<String>,
        gewaehlt: Option<usize>,
        aktiv: bool,
    },
    /// Auswahl mit Haken, eine je Zeile
    Haken {
        id: u32,
        name: &'static str,
        an: bool,
    },
    /// Farbkreise, der letzte „automatisch“
    Farben {
        id: u32,
        gewaehlt: usize,
    },
    /// Kacheln mit Bild, `spalten` nebeneinander
    Kacheln {
        spalten: i32,
        hoch: i32,
        kacheln: Vec<(u32, &'static str, Kachelbild, bool)>,
    },
    Knoepfe(Vec<(u32, Art, String)>),
    /// Speicherbalken: Name, Text rechts, Anteil in Promille
    Balken {
        name: &'static str,
        text: String,
        belegt: Option<i32>,
    },
    /// Kopf der Übersicht: Gerät mit Hintergrundbild, Name, Version
    Geraet,
    /// grosser Akku
    Akku(u8),
    /// Tag, Monat, Jahr, Stunde, Minute mit Pfeilen
    Uhr([i64; FELDER]),
    /// WLAN-Liste (füllt mindestens die Seite), mit ihrer Höhe
    Wlan(i32),
}

/// Linker Rand und Breite der Zeilen (rechte Seite des Fensters; im Stil
/// „KolibriOS“ das ganze Fenster).
fn mass() -> (i32, i32) {
    if thema::oldschool() { (20, 590) } else { (198, 420) }
}
/// Seitenleiste.
pub(crate) const LEISTE: Lage = (2, 0, 184, 258);

impl Zeile {
    fn hoehe(&self) -> i32 {
        match self {
            Zeile::Titel(_) => 32,
            Zeile::Text(s) => glatt::umbrechen(Schrift::Klein, s, mass().1).len() as i32 * 18 + 10,
            Zeile::Wert { .. } | Zeile::Schalter { .. } | Zeile::Haken { .. } => 46,
            Zeile::Regler { .. } => 82,
            Zeile::Wahl { .. } => 78,
            Zeile::Farben { .. } => 52,
            Zeile::Kacheln { spalten, hoch, kacheln } => (kacheln.len() as i32 + spalten - 1) / spalten * (hoch + 8),
            Zeile::Knoepfe(_) => 54,
            Zeile::Balken { .. } => 50,
            Zeile::Geraet => 78,
            Zeile::Akku(_) => 96,
            Zeile::Uhr(_) => 128,
            // mit dem Rand unten (6) mindestens so hoch wie die Sicht
            Zeile::Wlan(h) => (sicht_hoehe() - 6).max(*h),
        }
    }
}

/// Höhe des Arbeitsbereichs.
const HOCH: i32 = 360 - LEISTE_H - 48 - 6;

/// Oberkante der sichtbaren Zeilen: im Stil „KolibriOS“ unter dem Kopf.
fn oberkante() -> i32 {
    if thema::oldschool() { crate::alt::seiten::KOPF } else { 0 }
}

/// Höhe der sichtbaren Seite.
fn sicht_hoehe() -> i32 {
    HOCH - oberkante()
}

/// Datum/Uhrzeit-Felder: Tag, Monat, Jahr, Stunde, Minute.
pub const FELDER: usize = 5;

pub(crate) struct Zustand {
    pub(crate) seite: Seite,
    lauf: Bildlauf,
    leiste: Bildlauf,
    /// Eingestellte Ortszeit (Tag, Monat, Jahr, Stunde, Minute).
    pub(crate) zeit: [i64; FELDER],
    pub(crate) meldung: String,
    /// Die Meldung ist kein Fehler
    pub(crate) meldung_gut: bool,
    pub(crate) wlan: crate::wlan::Liste,
    /// System (U1): gefundene neuere Version, Stand der Suche/Installation.
    pub(crate) update: Option<kern::aktualisierung::Freigabe>,
    pub(crate) update_text: String,
    /// Z78: Zurückholen einmal angetippt (der zweite Tipp gilt)
    pub(crate) zurueck_frage: bool,
}

pub(crate) fn dauer(s: u32) -> String {
    match s {
        0 => t("Never", "Nie").to_string(),
        s if s < 60 => format!("{s} s"),
        s => format!("{} min", s / 60),
    }
}

pub(crate) fn mb(b: u64) -> String {
    match b {
        b if b >= 10 << 30 => format!("{} GB", kern::sprache::zahl(b as f64 / (1u64 << 30) as f64, 1)),
        b if b >= 10 << 20 => format!("{} MB", b >> 20),
        b => format!("{} KB", b >> 10),
    }
}

/// „frei von“-Text eines Laufwerks.
pub(crate) fn platz_text(pfad: &str) -> Option<(String, i32)> {
    kern::datei::speicherplatz(pfad).filter(|p| p.0 > 0).map(|(ges, frei)| {
        let belegt = ges.saturating_sub(frei);
        (format!("{} {} {}", mb(frei), t("free of", "frei von"), mb(ges)), (belegt * 1000 / ges) as i32)
    })
}

/// Angaben zur letzten Sicherung.
pub(crate) fn sicherung_text(i: &crate::sicherung::Info) -> String {
    let n = if i.dateien == 1 { t("file", "Datei") } else { t("files", "Dateien") };
    format!(
        "{} {}, {} {n}, {}",
        t("Last:", "Letzte:"),
        crate::sicherung::zeit_text(i),
        i.dateien,
        mb(i.bytes.max(1024))
    )
}

/// Zeilen der Seite.
fn aufbau(z: &Zustand) -> Vec<Zeile> {
    let mut v = Vec::new();
    match z.seite {
        Seite::Start => {
            v.push(Zeile::Geraet);
            if kern::wlan::vorhanden() {
                let wert = kern::wlan::verbunden_mit().unwrap_or_else(|| t("Not connected", "Nicht verbunden").into());
                v.push(Zeile::Wert { id: seiten_knopf(Seite::Wlan), name: t("Wi-Fi", "WLAN"), wert });
            }
            let akku = konfig::AKKU.load(Relaxed);
            if akku <= 100 {
                v.push(Zeile::Wert {
                    id: seiten_knopf(Seite::Akku),
                    name: t("Battery", "Akku"),
                    wert: format!("{akku} %"),
                });
            }
            let sd = platz_text("/sd0/1").map_or_else(|| t("None inserted", "Keine eingelegt").to_string(), |p| p.0);
            v.push(Zeile::Wert { id: seiten_knopf(Seite::Speicher), name: t("SD card", "SD-Karte"), wert: sd });
            let sprache = if kern::sprache::aktuell() == Sprache::Deutsch { "Deutsch" } else { "English" };
            v.push(Zeile::Wert {
                id: seiten_knopf(Seite::Sprache),
                name: t("Language", "Sprache"),
                wert: sprache.into(),
            });
            let stil = thema::STILE[usize::from(thema::STIL.load(Relaxed)).min(2)];
            v.push(Zeile::Wert {
                id: seiten_knopf(Seite::Stil),
                name: t("Style", "Stil"),
                wert: t(stil.0, stil.1).into(),
            });
        }
        // steht unten eine Meldung, ist dahinter noch Platz: sonst verdeckte
        // sie das letzte Netz
        Seite::Wlan => {
            v.push(Zeile::Wlan(crate::wlan::hoehe(&z.wlan) + if z.wlan.meldung.is_empty() { 0 } else { 36 }))
        }
        Seite::Stil => personalisieren(&mut v),
        Seite::Anzeige => {
            v.push(Zeile::Regler {
                name: t("Brightness", "Helligkeit"),
                wert: konfig::HELLIGKEIT.load(Relaxed),
                min: 1,
                max: 10,
                links: Zeichen::Sonne,
                rechts: Zeichen::Sonne,
            });
            // Y10: ganzes Bild samt Touch um 180° drehen (z. B. Board steht
            // auf dem Kopf im Gehäuse); gilt sofort, auch in Doom und Quake
            v.push(Zeile::Schalter {
                id: DREHEN,
                name: t("Rotate by 180°", "Um 180° drehen"),
                an: konfig::GEDREHT.load(Relaxed),
            });
            v.push(Zeile::Wert {
                id: seiten_knopf(Seite::Stil),
                name: t("Light, dark, colours", "Hell, dunkel, Farben"),
                wert: t("Personalise", "Personalisieren").into(),
            });
            v.push(Zeile::Wert {
                id: seiten_knopf(Seite::Energie),
                name: t("Screen off", "Bildschirm aus"),
                wert: dauer(konfig::BILDSCHIRM_AUS.load(Relaxed)),
            });
        }
        Seite::Ton => {
            v.push(Zeile::Regler {
                name: t("Volume", "Lautstärke"),
                wert: konfig::LAUTSTAERKE.load(Relaxed),
                min: 0,
                max: 10,
                links: Zeichen::LautsprecherAus,
                rechts: Zeichen::Lautsprecher,
            });
            if thema::oldschool() {
                v.push(Zeile::Text(
                    t("A short tone plays when you let go.", "Beim Loslassen erklingt ein kurzer Ton.").into(),
                ));
                return v;
            }
            use crate::toene::{ANSCHWELLEN, HINWEISTON, NAMEN, TASTENTON, WECKTON as TON_NR};
            v.push(Zeile::Wahl {
                id: WECKTON,
                name: t("Alarm and timer", "Wecker und Timer"),
                texte: NAMEN.iter().map(|n| t(n.0, n.1).into()).collect(),
                gewaehlt: Some(usize::from(TON_NR.load(Relaxed))),
                aktiv: true,
            });
            let schalter = [
                (t("Start quietly, get louder", "Leise beginnen, lauter werden"), &ANSCHWELLEN),
                (t("Keyboard clicks", "Tastatur klickt"), &TASTENTON),
                (t("Sound for notifications", "Ton bei Mitteilungen"), &HINWEISTON),
            ];
            v.extend(schalter.iter().zip(TON..).map(|((name, an), id)| Zeile::Schalter {
                id,
                name,
                an: an.load(Relaxed),
            }));
        }
        Seite::Energie => energie(&mut v),
        Seite::Akku => match konfig::AKKU.load(Relaxed) {
            255 => {
                v.push(Zeile::Titel(t("Not measurable", "Nicht messbar")));
                v.push(Zeile::Text(
                    t(
                        "This board charges the battery but does not measure its voltage.",
                        "Diese Platine lädt den Akku, misst seine Spannung aber nicht.",
                    )
                    .into(),
                ));
            }
            p => {
                v.push(Zeile::Akku(p));
                v.push(Zeile::Wert {
                    id: seiten_knopf(Seite::Energie),
                    name: t("Save power", "Strom sparen"),
                    wert: t("Lock & power", "Sperre & Energie").into(),
                });
            }
        },
        Seite::Zeit => {
            // Internetzeit (W3b): ein/aus, letzter Abgleich
            let an = kern::zeit::ntp_an();
            v.push(Zeile::Schalter { id: NTP, name: t("Set from the internet", "Aus dem Internet stellen"), an });
            let status = match (an, kern::zeit::ntp_gestellt_um()) {
                (false, _) => None,
                (true, Some(u)) => {
                    let l = zeit::lokal(u).rem_euclid(86_400);
                    Some(format!("{} {:02}:{:02}", t("Last set at", "Zuletzt gestellt um"), l / 3600, l / 60 % 60))
                }
                (true, None) if kern::wlan::zustand().verbunden => {
                    Some(t("Waiting for the time server.", "Wartet auf den Zeitserver.").to_string())
                }
                (true, None) => Some(t("Needs Wi-Fi.", "Braucht WLAN.").to_string()),
            };
            if let Some(s) = status {
                v.push(Zeile::Text(s));
            }
            v.push(Zeile::Uhr(z.zeit));
            v.push(Zeile::Knoepfe(vec![(UEBERNEHMEN, Art::Haupt, t("Set clock", "Uhr stellen").into())]));
        }
        Seite::Touch => {
            v.push(Zeile::Schalter {
                id: TOUCHPAD,
                name: t("Touchpad mode", "Touchpad-Modus"),
                an: sys::eingabe::touchpad(),
            });
            v.push(Zeile::Text(
                t(
                    "The finger moves a pointer, a tap clicks. Helps with tiny buttons in old programs.",
                    "Der Finger bewegt einen Zeiger, Tippen klickt. Hilft bei winzigen Knöpfen alter Programme.",
                )
                .into(),
            ));
            let us = crate::tastatur::layout() == crate::tastatur::Layout::Us;
            v.push(Zeile::Wahl {
                id: LAYOUT,
                name: t("Keyboard layout", "Tastaturlayout"),
                texte: vec![t("Swiss German", "Schweizerdeutsch").into(), "US".into()],
                gewaehlt: Some(usize::from(us)),
                aktiv: true,
            });
        }
        Seite::Sprache => {
            let s = kern::sprache::aktuell();
            v.push(Zeile::Haken { id: SPRACHE, name: "English", an: s == Sprache::Englisch });
            v.push(Zeile::Haken { id: SPRACHE + 1, name: "Deutsch", an: s == Sprache::Deutsch });
        }
        Seite::Speicher => {
            for (pfad, name) in [("/sd0/1", t("SD card", "SD-Karte")), ("/rd/1", t("Internal", "Intern"))] {
                match platz_text(pfad) {
                    Some((text, belegt)) => v.push(Zeile::Balken { name, text, belegt: Some(belegt) }),
                    None => {
                        v.push(Zeile::Balken {
                            name, text: t("not available", "nicht verfügbar").into(), belegt: None
                        })
                    }
                }
            }
            // Z78: Sicherung auf die SD-Karte
            v.push(Zeile::Titel(t("Backup on the SD card", "Sicherung auf der SD-Karte")));
            let i = crate::sicherung::info();
            v.push(Zeile::Text(match &i {
                Some(i) => sicherung_text(i),
                None => t("No backup yet. Holds settings, appointments, bookmarks and saved games, never the Wi-Fi password or the PIN.", "Noch keine Sicherung. Enthält Einstellungen, Termine, Lesezeichen und Spielstände, nie WLAN-Passwort oder PIN.").into(),
            }));
            let zurueck = if z.zurueck_frage {
                (ZURUECKHOLEN, Art::Gefahr, t("Tap again", "Nochmals tippen").to_string())
            } else {
                (
                    ZURUECKHOLEN,
                    if i.is_some() { Art::Normal } else { Art::Aus },
                    t("Restore", "Zurückholen").to_string(),
                )
            };
            v.push(Zeile::Knoepfe(vec![(SICHERN, Art::Haupt, t("Back up now", "Jetzt sichern").into()), zurueck]));
            v.push(Zeile::Schalter {
                id: AUTO_SICHERN,
                name: t("Back up automatically", "Automatisch sichern"),
                an: crate::sicherung::AUTOMATISCH.load(Relaxed),
            });
        }
        Seite::System => {
            v.push(Zeile::Wert { id: 0, name: NAME, wert: format!("Version {VERSION}") });
            let geht = kern::aktualisierung::vorhanden();
            v.push(Zeile::Text(
                t(
                    "Updates come from the GitHub release. Connection and checksum are verified.",
                    "Updates kommen vom GitHub-Release. Verbindung und Prüfsumme werden geprüft.",
                )
                .into(),
            ));
            if !z.update_text.is_empty() {
                v.push(Zeile::Titel(""));
                v.push(Zeile::Text(z.update_text.clone()));
            }
            let mut k = vec![(
                UPDATE_SUCHEN,
                if geht { Art::Normal } else { Art::Aus },
                t("Check for updates", "Nach Updates suchen").to_string(),
            )];
            if let Some(f) = &z.update {
                k.push((UPDATE_INSTALLIEREN, Art::Haupt, format!("{} {}", t("Install", "Installieren:"), f.version)));
            }
            v.push(Zeile::Knoepfe(k));
            if !geht {
                v.push(Zeile::Text(t("Updates need Wi-Fi.", "Updates brauchen WLAN.").into()));
            }
            v.push(Zeile::Knoepfe(vec![(
                BROWSER,
                Art::Normal,
                if konfig::BROWSER_NAECHSTER_START.load(Relaxed) {
                    t("Browser: on (restart)", "Browser: an (Neustart)").into()
                } else {
                    t("Browser: off (restart)", "Browser: aus (Neustart)").into()
                },
            )]));
            #[cfg(feature = "esphome-ota")]
            v.push(Zeile::Knoepfe(vec![(
                OTA_PASSWORD,
                Art::Normal,
                match konfig::ota_password() {
                    Ok(Some(_)) => t("OTA password: set", "OTA-Passwort: gesetzt").into(),
                    Ok(None) => t("OTA password: off", "OTA-Passwort: aus").into(),
                    Err(_) => t("OTA password: error", "OTA-Passwort: Fehler").into(),
                },
            )]));
            #[cfg(feature = "experimental-hati-eapps")]
            v.push(Zeile::Knoepfe(vec![(HATI_ADMIN, Art::Normal, t("Start HATi Admin", "HATi Admin starten").into())]));
        }
    }
    v
}

/// Kacheln zur Wahl des Stils, KolibriOS zuerst; Kennungen `ab` + Stil.
pub(crate) fn stil_kacheln(ab: u32) -> Vec<(u32, &'static str, Kachelbild, bool)> {
    let stil = thema::STIL.load(Relaxed);
    thema::REIHE
        .into_iter()
        .map(|i| {
            (
                ab + u32::from(i),
                t(thema::STILE[usize::from(i)].0, thema::STILE[usize::from(i)].1),
                Kachelbild::Stil(i),
                i == stil,
            )
        })
        .collect()
}

/// Seite „Personalisieren“.
fn personalisieren(v: &mut Vec<Zeile>) {
    let stil = thema::STIL.load(Relaxed).min(thema::OLDSCHOOL);
    v.push(Zeile::Titel(t("Style", "Stil")));
    let kacheln = stil_kacheln(STIL);
    v.push(Zeile::Kacheln { spalten: 3, hoch: 100, kacheln });
    let texte = vec![t("Light", "Hell").into(), t("Dark", "Dunkel").into(), t("Automatic", "Automatisch").into()];
    v.push(Zeile::Wahl {
        id: DESIGN,
        name: t("Appearance", "Design"),
        texte,
        gewaehlt: Some(konfig::design() as usize),
        aktiv: true,
    });
    if konfig::design() == Design::Auto {
        v.push(Zeile::Text(t("Dark from 7 pm to 7 am.", "Dunkel von 19 bis 7 Uhr.").into()));
    }
    if stil == thema::GLAS {
        let texte = vec![t("Clear", "Klar").into(), t("Medium", "Mittel").into(), t("Frosted", "Matt").into()];
        v.push(Zeile::Wahl {
            id: GLAS,
            name: t("Glass", "Glas"),
            texte,
            gewaehlt: Some(usize::from(thema::KLARHEIT.load(Relaxed)).min(2)),
            aktiv: true,
        });
    }
    if stil != thema::OLDSCHOOL {
        v.push(Zeile::Schalter {
            id: BEWEGUNG,
            name: t("Animations", "Animationen"),
            an: kern::fenster::BEWEGUNG.load(Relaxed),
        });
        v.push(Zeile::Schalter {
            id: INSEL,
            name: t("Music and timer in the taskbar", "Musik und Timer in der Taskleiste"),
            an: crate::insel::AN.load(Relaxed),
        });
        if crate::taskmanager::frei().is_some() {
            v.push(Zeile::Schalter {
                id: LEISTE_SPEICHER,
                name: t("Free memory in the taskbar", "Freier Speicher in der Taskleiste"),
                an: crate::leiste::SPEICHER.load(Relaxed),
            });
        }
    }
    v.push(Zeile::Titel(t("Accent colour", "Akzentfarbe")));
    let auto = crate::akzent::automatisch();
    v.push(Zeile::Farben {
        id: AKZENT,
        gewaehlt: if auto { thema::AKZENTE.len() } else { usize::from(thema::AKZENT.load(Relaxed)) },
    });
    if auto {
        v.push(Zeile::Text(t("Matches the wallpaper.", "Richtet sich nach dem Hintergrund.").into()));
    }
    v.push(Zeile::Titel(t("Icons", "Symbole")));
    let art = crate::symbole::ART.load(Relaxed);
    let kacheln = crate::symbole::NAMEN
        .iter()
        .enumerate()
        .map(|(i, s)| (SYMBOLE + i as u32, t(s.0, s.1), Kachelbild::Symbole(i as u8), i == usize::from(art)))
        .collect::<Vec<_>>();
    v.push(Zeile::Kacheln { spalten: 3, hoch: 84, kacheln });
    v.push(Zeile::Titel(t("Wallpaper", "Hintergrund")));
    let akt = konfig::hintergrund();
    let mut kacheln: Vec<_> = MOTIVE
        .iter()
        .enumerate()
        .map(|(i, m)| (MOTIV + i as u32, t(m.0, m.1), Kachelbild::Motiv(i), akt == Hintergrund::Motiv(i)))
        .collect();
    kacheln.extend(
        VERLAEUFE
            .iter()
            .enumerate()
            .map(|(i, m)| (VERLAUF + i as u32, t(m.0, m.1), Kachelbild::Verlauf(i), akt == Hintergrund::Verlauf(i))),
    );
    kacheln.push((BILD, t("Own picture", "Eigenes Bild"), Kachelbild::Datei, matches!(akt, Hintergrund::Bild(_))));
    v.push(Zeile::Kacheln { spalten: 3, hoch: 100, kacheln });
    if let Hintergrund::Bild(pfad) = &akt {
        v.push(Zeile::Text(format!("{} {pfad}", t("Own picture:", "Eigenes Bild:"))));
    }
    v.push(Zeile::Titel(t("Widgets on the desktop", "Widgets auf dem Desktop")));
    let bits = crate::widgets::AN.load(Relaxed);
    // (im Stil „KolibriOS“ gibt es nur die ersten)
    let n = if stil == thema::OLDSCHOOL { crate::widgets::ALLE_ALT } else { crate::widgets::ALLE.len() };
    for (i, k) in crate::widgets::ALLE[..n].iter().enumerate() {
        v.push(Zeile::Schalter { id: WIDGET + i as u32, name: k.name(), an: bits & k.bit() != 0 });
    }
    if stil != thema::OLDSCHOOL {
        v.push(Zeile::Text(t("What does not fit goes behind a widget of the same size: swipe up on it to see the next one.", "Was nicht mehr passt, liegt hinter einem gleich grossen Widget: darauf nach oben wischen zeigt das nächste.").into()));
    }
    let ort = konfig::wetter_ort().map_or_else(|| t("Not chosen", "Nicht gewählt").to_string(), |o| o.name);
    v.push(Zeile::Wert { id: WETTER_ORT, name: t("Place for the weather", "Ort für das Wetter"), wert: ort });
}

/// Seite „Sperre & Energie“ (Z67: Zeiten wie bei Windows – erst sperren,
/// später Licht aus bzw. Always-on, dann Ruhezustand; alles ohne Berührung).
fn energie(v: &mut Vec<Zeile>) {
    let m = crate::sperre::MODUS.load(Relaxed);
    let sperre = m & crate::sperre::SPERRE_AN != 0;
    let aod = sperre && m & crate::sperre::ALWAYS_ON != 0;
    let kurz = |s: u32, null: &str| if s == 0 { null.to_string() } else { dauer(s) };
    let nach = crate::sperre::SPERREN_NACH.load(Relaxed);
    let gewaehlt = if sperre { konfig::SPERREN_WAHL.iter().position(|&s| s == nach && s != 0) } else { Some(0) };
    v.push(Zeile::Wahl {
        id: SPERREN,
        name: t("Lock after", "Sperren nach"),
        texte: konfig::SPERREN_WAHL.iter().map(|&s| kurz(s, t("Off", "Aus"))).collect(),
        gewaehlt,
        aktiv: true,
    });
    let stufe = match (aod, m & crate::sperre::FOTOS != 0) {
        (false, _) => 0,
        (true, false) => 1,
        (true, true) => 2,
    };
    v.push(Zeile::Wahl {
        id: ALWAYS_ON,
        name: t("Always-on display", "Always-on-Anzeige"),
        texte: vec![t("Off", "Aus").into(), t("Clock", "Uhr").into(), t("Photos", "Fotos").into()],
        gewaehlt: Some(stufe),
        aktiv: true,
    });
    let aus = konfig::BILDSCHIRM_AUS.load(Relaxed);
    let name = if aod { t("Always-on after", "Always-on nach") } else { t("Screen off after", "Bildschirm aus nach") };
    v.push(Zeile::Wahl {
        id: AUS,
        name,
        texte: konfig::AUS_WAHL.iter().map(|&s| kurz(s, t("Never", "Nie"))).collect(),
        gewaehlt: konfig::AUS_WAHL.iter().position(|&s| s == aus),
        aktiv: true,
    });
    // mit Always-on gibt es keinen Ruhezustand
    let ruhe = konfig::RUHE_NACH.load(Relaxed);
    v.push(Zeile::Wahl {
        id: RUHE,
        name: t("Sleep after", "Ruhezustand nach"),
        texte: konfig::RUHE_WAHL.iter().map(|&s| kurz(s, t("Never", "Nie"))).collect(),
        gewaehlt: konfig::RUHE_WAHL.iter().position(|&s| s == ruhe),
        aktiv: !aod,
    });
    let pin = crate::sperre::PIN.load(Relaxed) != 0;
    v.push(Zeile::Knoepfe(vec![
        (PIN, Art::Normal, if pin { t("Remove PIN", "PIN entfernen") } else { t("Set a PIN", "PIN festlegen") }.into()),
        (JETZT_SPERREN, Art::Normal, t("Lock now", "Jetzt sperren").into()),
    ]));
    v.push(Zeile::Titel(t("Clock on the lock screen", "Uhr auf dem Sperrbildschirm")));
    let uhr = crate::uhrstile::gewaehlt();
    let kacheln = crate::uhrstile::NAMEN
        .iter()
        .enumerate()
        .map(|(i, n)| (UHRSTIL + i as u32, t(n.0, n.1), Kachelbild::Uhr(i as u8), i == usize::from(uhr)))
        .collect();
    v.push(Zeile::Kacheln { spalten: 3, hoch: 100, kacheln });
}

// ---------------------------------------------------------------- Uhr

/// Ortszeit als Felder; Uhr nicht gestellt (vor 2020) → 01.01.2026 12:00.
pub fn ortszeit_felder() -> [i64; FELDER] {
    felder_von_utc(zeit::unix())
}

/// UTC → Ortszeit-Felder (Z78).
pub fn felder_von_utc(utc: i64) -> [i64; FELDER] {
    let l = zeit::lokal(utc);
    let (y, m, d) = zeit::datum_aus_tagen(l.div_euclid(86_400));
    if y < 2020 {
        return [1, 1, 2026, 12, 0];
    }
    let s = l.rem_euclid(86_400);
    [i64::from(d), i64::from(m), y, s / 3600, s / 60 % 60]
}

fn monatstage(y: i64, m: i64) -> i64 {
    let erster = zeit::tage_aus_datum(y, m as u32, 1);
    let naechster = if m == 12 { zeit::tage_aus_datum(y + 1, 1, 1) } else { zeit::tage_aus_datum(y, m as u32 + 1, 1) };
    naechster - erster
}

/// Feld `i` um `d` ändern (mit Umlauf, Tag passend zum Monat).
pub fn feld_aendern(z: &mut [i64; FELDER], i: usize, d: i64) {
    let (min, max) = match i {
        0 => (1, monatstage(z[2], z[1])),
        1 => (1, 12),
        2 => (2020, 2099),
        3 => (0, 23),
        _ => (0, 59),
    };
    let n = max - min + 1;
    z[i] = (z[i] - min + d).rem_euclid(n) + min;
    z[0] = z[0].min(monatstage(z[2], z[1]));
}

/// Ortszeit-Felder → UTC (Zeitzone/Sommerzeit wie `zeit::lokal`).
pub fn felder_zu_utc(z: &[i64; FELDER]) -> i64 {
    let lokal = zeit::tage_aus_datum(z[2], z[1] as u32, z[0] as u32) * 86_400 + z[3] * 3600 + z[4] * 60;
    // Versatz an der gesuchten Stelle (zweimal: Sommerzeit-Grenze)
    let mut utc = lokal - (zeit::lokal(lokal) - lokal);
    utc = lokal - (zeit::lokal(utc) - utc);
    utc
}

// ------------------------------------------------------------ Zeichnen

/// Sicht der rechten Seite.
fn sicht_lage() -> Lage {
    let (x, b) = mass();
    (x - 8, oberkante(), b + 16, sicht_hoehe())
}

/// Zeichenfläche des Reglers bei Zeilenoberkante `y`.
fn regler_flaeche(y: i32) -> Lage {
    if thema::oldschool() {
        return crate::alt::seiten::REGLER;
    }
    let (x, b) = mass();
    (x + 28, y + 34, b - 60, 42)
}

/// Lage des Reglers auf dem Bildschirm, solange die Seite oben steht: (x, y
/// der Mitte, Breite) – für Tests und den Autopiloten.
pub fn regler_lage() -> (i32, i32, i32) {
    let (x, y, w, h) = regler_flaeche(0);
    (5 + x, 48 + y + h / 2, w)
}

/// Bildschirm-x für den Wert `v` von `min..=max` auf dem Regler.
pub fn regler_x(v: u8, min: u8, max: u8) -> i32 {
    let (x, _, w) = regler_lage();
    x + 19 + (w - 38) * i32::from(v - min) / i32::from(max - min)
}

/// Kleines Bild eines Hintergrunds (Kachel, Gerät) in den Zeichner.
pub(crate) struct Kleinbilder {
    motive: Vec<kern::grafik::Puffer>,
    /// der jetzige Hintergrund (Vorschau der Stile)
    grund: Option<kern::grafik::Puffer>,
    /// Z95: Symbole der Vorschau, je Satz drei, mit dem Aussehen, für das sie
    /// gelten: sie bei jedem Rollschritt neu auszupacken kostete am Board so
    /// viel wie alles Zeichnen
    symbole: core::cell::RefCell<Vec<(u8, u32, [kolibri::dekoder::Rgba; 3])>>,
}

const KB: i32 = 128;
const KH: i32 = 72;

impl Kleinbilder {
    pub(crate) fn neu() -> Kleinbilder {
        Kleinbilder { motive: Vec::new(), grund: None, symbole: Default::default() }
    }
    pub(crate) fn leer(&self) -> bool {
        self.grund.is_none()
    }
    /// Nur den jetzigen Hintergrund (Grund der Stil-Vorschau): aus dem Bild
    /// des Desktops verkleinert, ohne etwas zu laden (die Ersteinrichtung
    /// hat dafür zu wenig Speicher).
    pub(crate) fn laden_erstes(&mut self, dunkel: bool) {
        self.grund = Some(match kern::glas::desktop() {
            Some(k) => k.verkleinert(KB as usize, KH as usize),
            None => crate::shell::hintergrund_puffer(&Hintergrund::Verlauf(0), dunkel, KB, KH),
        });
    }
    /// Für die Seite „Personalisieren“: sofort der jetzige Hintergrund, die
    /// Motive (je ein JPEG) danach einzeln mit [`Self::naechstes`] – die
    /// Seite steht so rund 0,3 s früher.
    fn laden(&mut self, dunkel: bool) {
        self.motive.clear();
        self.laden_erstes(dunkel);
    }
    fn unvollstaendig(&self) -> bool {
        self.grund.is_some() && self.motive.len() < MOTIVE.len()
    }
    /// Das nächste Motiv verkleinern; true, wenn das das letzte war.
    fn naechstes(&mut self, dunkel: bool) -> bool {
        let i = self.motive.len();
        self.motive.push(crate::shell::hintergrund_puffer(&Hintergrund::Motiv(i), dunkel, KB, KH));
        !self.unvollstaendig()
    }
    fn weg(&mut self) {
        *self = Kleinbilder::neu();
    }
    /// Symbole des Satzes `art` auspacken, wenn sie noch fehlen (vor dem
    /// Zeichnen: das belegt Speicher).
    fn symbole_bereit(&self, art: u8) {
        let stand = crate::leiste::aussehen_stand();
        let mut v = self.symbole.borrow_mut();
        v.retain(|s| s.1 == stand);
        if !v.iter().any(|s| s.0 == art) {
            v.push((art, stand, [0usize, 9, 65].map(|i| crate::symbole::holen_als(art, i, 40))));
        }
    }
}

/// Puffer mit runden Ecken einsetzen (im Stil „KolibriOS“ eckig).
pub(crate) fn z_bild_rund(z: &mut kern::grafik::Zeichner<'_>, p: &kern::grafik::Puffer, x: i32, y: i32, r: i32) {
    z.bild_rund(x, y, p.w as i32, &p.px, if thema::oldschool() { 0 } else { r });
}

/// Farbkreis „automatisch“: alle Farben rundherum, innen die jetzige `c`.
fn z_farbrad(z: &mut kern::grafik::Zeichner<'_>, (cx, cy): (i32, i32), r: i32, c: u32) {
    // Achtel im Kreis (rechts, dann im Uhrzeigersinn), damit Nachbarn
    // zusammenpassen
    const RUND: [usize; 8] = [5, 6, 7, 1, 0, 2, 3, 4];
    let farben = RUND.map(|i| kern::grafik::zu565(thema::akzent_von(i)));
    for y in -r..r {
        for x in -r..r {
            let deckung = kern::grafik::eckendeckung(
                if x < 0 { x + r } else { r - 1 - x },
                if y < 0 { y + r } else { r - 1 - y },
                r,
            );
            let (qx, qy) = (2 * x + 1, 2 * y + 1);
            let steil = qy.abs() > qx.abs();
            let achtel = match (qx > 0, qy > 0) {
                (true, true) => usize::from(steil),
                (false, true) => 2 + usize::from(!steil),
                (false, false) => 4 + usize::from(steil),
                (true, false) => 6 + usize::from(!steil),
            };
            z.mischen565_bei(cx + x, cy + y, farben[achtel], deckung);
        }
    }
    ui::z_schleier(z, (cx - r + 6, cy - r + 6, 2 * r - 12, 2 * r - 12), r - 6, (c, 256));
}

/// Vorschau eines Stils: ein Fenster vor dem Hintergrundbild.
fn z_stilbild(z: &mut kern::grafik::Zeichner<'_>, (x, y, w, h): Lage, stil: u8) {
    let f = ui::farben();
    let (fx, fy, fw, fh) = (x + 16, y + 10, w - 32, h - 26);
    let (hell, linie, punkt) = if f.dunkel { (0x1C2638, 0x7C8699, 0x3A465C) } else { (0xFFFFFF, 0x8A94A6, 0xD0D8E4) };
    let kern::grafik::Clip { .. } = z.clip;
    use kern::grafik::Ecken;
    let grund = kern::grafik::zu565(hell);
    match stil {
        thema::GLAS => {
            z.schatten(fx, fy, fw, fh, 8, 5, 2, 6);
            z.rund_mit(fx, fy, fw, fh, Ecken::rund(8), 19, &|_| grund);
            z.rund_mit(x + 16, y + h - 13, 30, 9, Ecken::rund(4), 17, &|_| grund);
            z.rund_mit(x + w - 50, y + h - 13, 34, 9, Ecken::rund(4), 17, &|_| grund);
        }
        thema::SCHLICHT => {
            z.schatten(fx, fy, fw, fh, 8, 5, 2, 6);
            z.rund(fx, fy, fw, fh, Ecken::rund(8), hell);
            z.rund(x + 16, y + h - 13, 30, 9, Ecken::rund(4), hell);
            z.rund(x + w - 50, y + h - 13, 34, 9, Ecken::rund(4), hell);
        }
        _ => {
            // blauer Verlauf, graues Fenster mit rotem Schliessen-Knopf, Leiste
            let v = VERLAEUFE[0];
            for i in 0..h {
                z.rechteck(x, y + i, w, 1, thema::misch(v.2, v.3, i * 256 / h));
            }
            z.rechteck(fx, fy, fw, fh, if f.dunkel { 0x29292D } else { 0xF0F0F0 });
            z.rechteck(fx, fy, fw, 9, if f.dunkel { 0x404044 } else { 0xC8C8C8 });
            z.rechteck(fx + fw - 12, fy, 12, 9, 0xE88080);
            z.rechteck(x, y + h - 12, w, 12, 0x5A6484);
            z.rechteck(x + 2, y + h - 10, 24, 8, 0x3A7AC0);
        }
    }
    // angedeuteter Inhalt
    let r = if stil == thema::OLDSCHOOL { 0 } else { 2 };
    for (i, b) in [fw - 40, fw - 28, fw - 52].into_iter().enumerate() {
        z.rund(fx + 8, fy + 14 + i as i32 * 9, b, 4, Ecken::rund(r), if i == 0 { linie } else { punkt });
    }
    z.rund(fx + fw - 24, fy + fh - 14, 16, 8, Ecken::rund(if r == 0 { 0 } else { 4 }), thema::akzent());
}

#[allow(non_snake_case)]
fn zeile_zeichnen(z: &Zustand, k: &Kleinbilder, zeile: &Zeile, y: i32, letzte: bool) {
    let f = ui::farben();
    let sicht = sicht_lage();
    let (X, B) = mass();
    match zeile {
        Zeile::Titel(s) => ui::text(X, y + 19, B, Schrift::KleinFett, s, f.text2),
        Zeile::Text(s) => {
            let zeilen = glatt::umbrechen(Schrift::Klein, s, B);
            sys::malen(|m| {
                for (i, s) in zeilen.iter().enumerate() {
                    ui::z_text(m, X, y + 11 + i as i32 * 18, B, Schrift::Klein, s, f.text2);
                }
            });
        }
        Zeile::Wert { id, name, wert } => ui::wert_zeile_in(*id, (X, y, B, 46), name, wert, !letzte, sicht),
        Zeile::Schalter { id, name, an } => ui::schalter_zeile_in(*id, (X, y, B, 46), name, *an, !letzte, sicht),
        Zeile::Haken { id, name, an } => {
            sys::malen(|m| {
                ui::z_text(m, X, y + 23, B - 40, Schrift::Text, name, f.text);
                ui::z_haken(m, f, X + B - 14, y + 23, *an);
                if !letzte {
                    ui::z_linie(m, f, X, y + 45, B);
                }
            });
            ui::ziel_in(*id, (X - 6, y, B + 12, 46), sicht);
        }
        Zeile::Regler { name, wert, min, max, links, rechts } => {
            let (rx, ry, rw, rh) = regler_flaeche(y);
            let cy = ry + rh / 2;
            let stelle = i32::from(wert - min) * 1000 / i32::from(max - min);
            sys::malen(|m| {
                ui::z_text(m, X, y + 20, B - 60, Schrift::Text, name, f.text);
                ui::z_rechts(
                    m,
                    X + B,
                    y + 20,
                    60,
                    Schrift::Text,
                    &format!("{} %", i32::from(*wert) * 100 / i32::from(*max)),
                    f.text2,
                );
                ui::z_zeichen(m, X + 9, cy, 16, *links, f.text2);
                ui::z_zeichen(m, X + B - 11, cy, 20, *rechts, f.text2);
                ui::z_regler(m, f, rx, cy, rw, stelle);
                if !letzte {
                    ui::z_linie(m, f, X, y + 81, B);
                }
            });
        }
        Zeile::Wahl { id, name, texte, gewaehlt, aktiv } => {
            ui::text(X, y + 15, B, Schrift::Text, name, if *aktiv { f.text } else { f.text3 });
            let t: Vec<&str> = texte.iter().map(String::as_str).collect();
            ui::reiter_in(*id, (X, y + 30, B, 40), &t, *gewaehlt, *aktiv, sicht);
        }
        Zeile::Farben { id, gewaehlt } => {
            let n = thema::AKZENTE.len();
            let schritt = B / (n as i32 + 1);
            sys::malen(|m| {
                for i in 0..=n {
                    let cx = X + schritt * i as i32 + schritt / 2;
                    let c = if i == n { thema::akzent() } else { thema::akzent_von(i) };
                    if i == *gewaehlt {
                        ui::z_schleier(m, (cx - 21, y + 3, 42, 42), 21, (c, 90));
                    }
                    if i == n {
                        z_farbrad(m, (cx, y + 24), 16, c);
                    } else {
                        ui::z_schleier(m, (cx - 16, y + 8, 32, 32), 16, (c, 256));
                    }
                    if i == *gewaehlt {
                        ui::z_zeichen(m, cx, y + 24, 20, Zeichen::Haken, 0xFFFFFF);
                    }
                }
            });
            for i in 0..=n as i32 {
                ui::ziel_in(id + i as u32, (X + schritt * i, y, schritt, 48), sicht);
            }
        }
        Zeile::Kacheln { spalten, hoch, kacheln } => kacheln_zeichnen(k, (X, B), *spalten, *hoch, kacheln, y, sicht),
        Zeile::Knoepfe(v) => {
            let b = (B - (v.len() as i32 - 1) * 10) / v.len().max(1) as i32;
            // ein Knopf allein wirkt über die ganze Breite zu wuchtig
            let b = if v.len() == 1 { b.min(220) } else { b };
            for (i, (id, art, s)) in v.iter().enumerate() {
                let l = (X + i as i32 * (b + 10), y + 6, b, 42);
                sys::malen(|m| ui::z_knopf(m, f, l, *art, None, s));
                // auch gesperrte Knöpfe melden sich (sie sagen, was fehlt)
                ui::ziel_in(*id, l, sicht);
            }
        }
        Zeile::Balken { name, text, belegt } => sys::malen(|m| {
            ui::z_text(m, X, y + 14, 160, Schrift::Text, name, f.text);
            ui::z_rechts(m, X + B, y + 14, B - 170, Schrift::Klein, text, f.text2);
            ui::z_balken(m, f, (X, y + 28, B, 10), belegt.unwrap_or(0));
        })
        .unwrap_or(()),
        Zeile::Geraet => {
            let bild = kern::glas::desktop();
            sys::malen(|m| {
                m.rund(X, y + 4, 106, 64, kern::grafik::Ecken::rund(if thema::oldschool() { 0 } else { 9 }), 0x10151F);
                if let Some(k) = &bild {
                    // Bildschirm im Kleinen: jeder 6. bis 7. Punkt
                    for j in 0..54 {
                        for i in 0..96 {
                            m.setzen565(X + 5 + i, y + 9 + j, k.punkt(i * 640 / 96 + 3, j * 360 / 54 + 3));
                        }
                    }
                }
                ui::z_text(m, X + 124, y + 26, B - 130, Schrift::Gross, NAME, f.text);
                ui::z_text(m, X + 124, y + 50, B - 130, Schrift::Klein, &format!("Version {VERSION}"), f.text2);
            });
        }
        Zeile::Akku(p) => sys::malen(|m| {
            let (bx, by) = (X, y + 14);
            ui::z_schleier(m, (bx, by, 124, 60), 16, f.bahn);
            ui::z_schleier(m, (bx + 127, by + 20, 7, 20), 3, f.bahn);
            let b = (112 * i32::from(*p) / 100).max(12);
            ui::z_schleier(m, (bx + 6, by + 6, b, 48), 11, (if *p < 20 { f.rot } else { f.gruen }, 256));
            ui::z_text(m, bx + 156, by + 22, 200, Schrift::Riesig, &format!("{p} %"), f.text);
            ui::z_text(
                m,
                bx + 156,
                by + 50,
                260,
                Schrift::Klein,
                if *p < 20 { t("Please charge soon", "Bitte bald laden") } else { t("Battery level", "Akkustand") },
                f.text2,
            );
        })
        .unwrap_or(()),
        Zeile::Uhr(w) => uhr_zeichnen((X, y, B), w, FELD_PLUS, FELD_MINUS, sicht),
        Zeile::Wlan(_) => crate::wlan::zeichnen(&z.wlan, (X, y, B), sicht, WLAN_ZEILEN, WLAN),
    }
}

/// Tag, Monat, Jahr, Stunde, Minute: je eine Spalte mit Pfeilen nach oben
/// (`plus` + i) und unten (`minus` + i).
pub(crate) fn uhr_zeichnen((x0, y, b0): (i32, i32, i32), w: &[i64; FELDER], plus: u32, minus: u32, sicht: Lage) {
    let f = ui::farben();
    let namen = [t("Day", "Tag"), t("Month", "Monat"), t("Year", "Jahr"), t("Hour", "Stunde"), t("Minute", "Minute")];
    let b = b0 / FELDER as i32;
    for (i, name) in namen.iter().enumerate() {
        let x = x0 + b * i as i32;
        let wert = if i == 2 { format!("{}", w[i]) } else { format!("{:02}", w[i]) };
        if thema::oldschool() {
            // früher: Name, darunter + und − als Knöpfe
            sys::malen(|m| {
                ui::z_mitte(m, x, y + 8, b, Schrift::Text, name, f.text2);
                ui::z_mitte(m, x, y + 74, b, Schrift::Text, &wert, f.text);
            });
            ui::knopf(plus + i as u32, (x + 3, y + 20, b - 6, 42), Art::Normal, "+");
            ui::knopf(minus + i as u32, (x + 3, y + 86, b - 6, 42), Art::Normal, "-");
            continue;
        }
        sys::malen(|m| {
            ui::z_schleier(m, (x + 3, y + 2, b - 6, 122), 16, f.fuellung);
            ui::z_zeichen(m, x + b / 2, y + 20, 20, Zeichen::Hoch, f.text2);
            ui::z_mitte(m, x, y + 54, b, Schrift::Gross, &wert, f.text);
            ui::z_mitte(m, x, y + 77, b, Schrift::Klein, name, f.text2);
            ui::z_zeichen(m, x + b / 2, y + 106, 20, Zeichen::Runter, f.text2);
        });
        ui::ziel_in(plus + i as u32, (x + 3, y + 2, b - 6, 44), sicht);
        ui::ziel_in(minus + i as u32, (x + 3, y + 84, b - 6, 40), sicht);
    }
}

/// Kacheln mit Bild und Namen; die gewählte mit Rahmen in der Akzentfarbe.
/// `x0`, `b0`: linker Rand und Breite der Reihe.
pub(crate) fn kacheln_zeichnen(
    k: &Kleinbilder,
    (x0, b0): (i32, i32),
    spalten: i32,
    hoch: i32,
    kacheln: &[(u32, &'static str, Kachelbild, bool)],
    y: i32,
    sicht: Lage,
) {
    let f = ui::farben();
    let bb = (b0 - (spalten - 1) * 10) / spalten;
    let kulisse = kern::glas::desktop();
    for (i, (id, name, bild, an)) in kacheln.iter().enumerate() {
        let (x, ky) = (x0 + i as i32 % spalten * (bb + 10), y + i as i32 / spalten * (hoch + 8));
        if ky + hoch < 0 || ky > HOCH {
            continue;
        }
        let bild_h = hoch - 24;
        let (bx, by) = (x + (bb - KB) / 2, ky + 2);
        if let Kachelbild::Symbole(a) = bild {
            k.symbole_bereit(*a);
        }
        let symbole = k.symbole.borrow();
        sys::malen(|m| {
            if *an {
                ui::z_schleier(m, (bx - 4, by - 4, KB + 8, bild_h + 6), 16, (thema::akzent(), 256));
            }
            let l = (bx, by, KB, bild_h - 2);
            match bild {
                Kachelbild::Motiv(n) => {
                    if let Some(p) = k.motive.get(*n) {
                        z_bild_rund(m, p, bx, by, 12);
                    }
                }
                Kachelbild::Verlauf(n) => {
                    let v = VERLAEUFE[*n];
                    let r = if thema::oldschool() { 0 } else { 12 };
                    m.rund_mit(bx, by, KB, bild_h - 2, kern::grafik::Ecken::rund(r), 32, &|j| {
                        kern::grafik::zu565(thema::misch(v.2, v.3, j * 256 / KH))
                    });
                }
                Kachelbild::Stil(s) => {
                    if let Some(p) = k.grund.as_ref() {
                        z_bild_rund(m, p, bx, by, 12);
                    }
                    let alt = m.clip;
                    m.clip = alt.schnitt(kern::grafik::Clip {
                        x0: bx + m.ox,
                        y0: by + m.oy,
                        x1: bx + KB + m.ox,
                        y1: by + bild_h - 2 + m.oy,
                    });
                    z_stilbild(m, l, *s);
                    m.clip = alt;
                }
                Kachelbild::Symbole(a) => {
                    if *an {
                        ui::z_schleier(m, l, 12, (f.grund, 256));
                    }
                    ui::z_schleier(m, l, 12, f.fuellung);
                    let schirm = (m.schirm.0 + m.ox, m.schirm.1 + m.oy);
                    for (n, s) in symbole.iter().filter(|s| s.0 == *a).flat_map(|s| &s.2).enumerate() {
                        crate::symbole::zeichnen_als(
                            *a,
                            m,
                            s,
                            bx + 24 + n as i32 * 40,
                            by + (bild_h - 2) / 2,
                            36,
                            kulisse.as_deref(),
                            schirm,
                            true,
                        );
                    }
                }
                Kachelbild::Uhr(n) => {
                    // Sperrbild angedeutet: dunkles Blau, zehn nach zehn
                    m.rund_mit(bx, by, KB, bild_h - 2, kern::grafik::Ecken::rund(12), 32, &|j| {
                        kern::grafik::zu565(thema::misch(0x3D5A9C, 0x182850, j * 256 / KH))
                    });
                    let farben = crate::uhrstile::Farben {
                        text: 0xFFFFFF,
                        blass: 0x8495BC,
                        akzent: thema::misch(thema::akzent(), 0xFFFFFF, 120),
                    };
                    crate::uhrstile::zeichnen(
                        m,
                        *n,
                        (bx + KB / 2, by + (bild_h - 2) / 2),
                        Some(10 * 60 + 9),
                        28,
                        farben,
                    );
                }
                Kachelbild::Datei => {
                    if *an {
                        ui::z_schleier(m, l, 12, (f.grund, 256));
                    }
                    ui::z_schleier(m, l, 12, f.fuellung);
                    ui::z_zeichen(m, bx + KB / 2, by + (bild_h - 2) / 2, 24, Zeichen::Bild, f.text2);
                }
            }
            ui::z_mitte(m, x, ky + hoch - 10, bb, if *an { Schrift::KleinFett } else { Schrift::Klein }, name, f.text);
        });
        ui::ziel_in(*id, (x, ky, bb, hoch), sicht);
    }
}

fn zeichnen(z: &mut Zustand, k: &Kleinbilder) {
    let f = ui::farben();
    let titel = t("Settings", "Einstellungen");
    let alt = thema::oldschool();
    if alt && z.seite != Seite::Stil {
        // die übrigen Seiten wie früher, ohne Zeilen und Leiste
        z.lauf = Bildlauf::default();
        sys::neuzeichnen(1);
        let (sw, sh) = bildschirm();
        sys::fenster((sw - 1) as u32, (sh - LEISTE_H - 1) as u32, 0x33 << 24 | 0xF0F0F0, 0, Some(titel));
        sys::titel(titel);
        ui::seite();
        crate::alt::seiten::zeichnen(z);
        sys::zeichenflaeche_setzen(matches!(z.seite, Seite::Anzeige | Seite::Ton).then(|| regler_flaeche(0)));
        sys::neuzeichnen(2);
        return;
    }
    let sicht_h = sicht_hoehe();
    let zeilen = aufbau(z);
    let inhalt: i32 = zeilen.iter().map(Zeile::hoehe).sum::<i32>() + 6;
    z.lauf.setzen(z.lauf.oben, inhalt, sicht_h);
    sys::neuzeichnen(1);
    let (sw, sh) = bildschirm();
    sys::fenster((sw - 1) as u32, (sh - LEISTE_H - 1) as u32, 0x33 << 24 | 0xF0F0F0, 0, Some(titel));
    sys::titel(titel);
    ui::seite();
    let gewaehlt = stelle(z.seite);
    let namen: Vec<_> = SEITEN.iter().map(|s| ui::Seite { was: s.4, name: t(s.2, s.3) }).collect();
    let oben = z.leiste.oben;
    if alt {
        crate::alt::seiten::kopf(z.seite);
    } else {
        let mut ziele = Vec::with_capacity(namen.len());
        let mut kanten = ui::leisten_kanten(LEISTE, namen.len(), oben);
        sys::malen(|m| {
            ui::z_seitenleiste(m, LEISTE, &namen, gewaehlt, oben, &mut kanten, &mut ziele);
            let (x, y, w, h) = LEISTE;
            ui::z_bildlauf(m, f, (x + w - 6, y + 8, 3, h - 16), namen.len() as i32 * ui::SEITE_ZEILE + 10, h, oben);
        });
        for (i, l) in ziele {
            ui::ziel_in(SEITE + i as u32, l, LEISTE);
        }
    }
    zeilen_zeichnen(z, k, &zeilen, inhalt);
    meldung_zeichnen(z);
    sys::neuzeichnen(2);
}

/// Nur die Zeilen neu (Wischen): Leiste, Titel und Rahmen bleiben stehen.
fn seite_rollen(z: &mut Zustand, k: &Kleinbilder, zeilen: &[Zeile], inhalt: i32) {
    let (x, y, w, h) = sicht_lage();
    sys::neuzeichnen(3);
    sys::knoepfe_weg((x, y, w + 8, h));
    ui::grund((x, y, w + 8, h));
    zeilen_zeichnen(z, k, zeilen, inhalt);
    meldung_zeichnen(z);
    sys::neuzeichnen(2);
}

/// Zeilen der Seite und Bildlaufleiste auf den schon gemalten Grund.
fn zeilen_zeichnen(z: &Zustand, k: &Kleinbilder, zeilen: &[Zeile], inhalt: i32) {
    let f = ui::farben();
    let (x0, b0) = mass();
    let (sicht, sicht_h, oberkante) = (sicht_lage(), sicht_hoehe(), oberkante());
    let mut regler = None;
    let mut y = oberkante - z.lauf.oben;
    // Zeilen auf die Sicht beschneiden: halbe Zeilen oben und unten
    let kanten = ui::Kanten::merken(sicht, z.lauf.oben, inhalt);
    sys::malbereich(Some(sicht));
    let n = zeilen.len();
    for (i, zeile) in zeilen.iter().enumerate() {
        let h = zeile.hoehe();
        if y + h > oberkante && y < HOCH {
            // Linie nur zwischen gewöhnlichen Zeilen
            let folgt = |z: &Zeile| {
                matches!(z, Zeile::Wert { .. } | Zeile::Schalter { .. } | Zeile::Haken { .. } | Zeile::Regler { .. })
            };
            let letzte = i + 1 == n || !folgt(&zeilen[i + 1]);
            zeile_zeichnen(z, k, zeile, y, letzte);
            if matches!(zeile, Zeile::Regler { .. }) {
                regler = Some(regler_flaeche(y));
            }
        }
        y += h;
    }
    kanten.malen();
    sys::malbereich(None);
    let oben = z.lauf.oben;
    sys::malen(|m| ui::z_bildlauf(m, f, (x0 + b0 + 6, oberkante + 6, 3, sicht_h - 12), inhalt, sicht_h, oben));
    sys::zeichenflaeche_setzen(regler);
}

/// Meldung unten, wenn es eine gibt; sie schwebt über der Liste.
fn meldung_zeichnen(z: &Zustand) {
    let (x0, b0) = mass();
    let (text, gut) = if z.seite == Seite::Wlan && z.meldung.is_empty() {
        (z.wlan.meldung.clone(), z.wlan.meldung_ok || z.wlan.meldung.ends_with("..."))
    } else {
        (z.meldung.clone(), z.meldung_gut)
    };
    if !text.is_empty() {
        // bis zum Rand: unter der Meldung schaute sonst die nächste Zeile hervor
        ui::grund((x0 - 8, HOCH - 38, b0 + 16, 38));
        ui::meldung((x0, HOCH - 36, b0, 32), &text, gut);
    }
}

/// Regler unter dem Finger: gleich anwenden, erst beim Loslassen speichern.
fn regler_ziehen(z: &mut Zustand, k: &Kleinbilder, fx: i32) -> u8 {
    let (min, max) = if z.seite == Seite::Anzeige { (1, 10) } else { (0, 10) };
    let (x, _, w, _) = regler_flaeche(0);
    let v = (min + (ui::regler_stelle(x, w, fx) * (max - min) + 500) / 1000) as u8;
    let ziel = if z.seite == Seite::Anzeige { &konfig::HELLIGKEIT } else { &konfig::LAUTSTAERKE };
    if ziel.swap(v, Relaxed) != v {
        if thema::oldschool() {
            zeichnen(z, k);
            return v;
        }
        // nur diese Zeile neu (die Seite steht oben: ein Regler ist immer
        // die erste Zeile)
        let y = -z.lauf.oben;
        let zeilen = aufbau(z);
        sys::neuzeichnen(3);
        sys::malbereich(Some(sicht_lage()));
        let (x, b) = mass();
        ui::grund((x - 4, y, b + 8, 80));
        let kanten = ui::Kanten::merken(sicht_lage(), z.lauf.oben, zeilen.iter().map(Zeile::hoehe).sum::<i32>() + 6);
        zeile_zeichnen(z, k, &zeilen[0], y, true);
        kanten.malen();
        sys::malbereich(None);
        sys::neuzeichnen(2);
    }
    v
}

/// Zwischenstand der WLAN-Liste zeichnen (Suchen, Verbinden).
fn wlan_neu(z: &mut Zustand, k: &Kleinbilder, l: &crate::wlan::Liste) {
    let alt = core::mem::replace(
        &mut z.wlan,
        crate::wlan::Liste {
            netze: l.netze.clone(),
            erste: l.erste,
            meldung: l.meldung.clone(),
            meldung_ok: l.meldung_ok,
            gesucht: l.gesucht,
            suche: l.suche,
        },
    );
    zeichnen(z, k);
    z.wlan = alt;
}

/// Z78: Meldung nach dem Zurückholen.
pub(crate) fn zurueck_text(gescheitert: usize) -> String {
    match gescheitert {
        0 => t("Restored, restarting...", "Zurückgeholt, Neustart...").to_string(),
        n => format!(
            "{} {n}, {}",
            t("Restored, files failed:", "Zurückgeholt, Dateien gescheitert:"),
            t("restarting...", "Neustart...")
        ),
    }
}

fn gespeichert(ok: bool) -> String {
    if ok { String::new() } else { t("Could not save the setting", "Einstellung nicht gespeichert").to_string() }
}

#[cfg(feature = "experimental-hati-eapps")]
pub(crate) fn hati_admin_starten(pfad: Option<&str>) -> String {
    const ENDPOINT: &str = "hati.admin.experimental";
    match kern::native_ipc_discover(ENDPOINT, 1) {
        Ok(_) => return t("HATi Admin is already running.", "HATi Admin läuft bereits.").to_string(),
        Err(kern::NATIVE_IPC_NO_PEER) => {}
        Err(error) => {
            sys::debug_text(&format!("HATi Admin endpoint: {error}"));
            return t("Could not check HATi Admin status; see log.", "HATi Admin-Status nicht lesbar; siehe Log.")
                .to_string();
        }
    }
    let apps = if pfad.is_none() {
        match crate::apps::discover() {
            Ok(apps) => apps,
            Err(error) => return format!("{}: {error}", t("Could not find HATi Admin", "HATi Admin nicht gefunden")),
        }
    } else {
        Vec::new()
    };
    let path = match pfad.or_else(|| {
        apps.iter().find(|app| app.name.eq_ignore_ascii_case("hati-admin.eapp")).map(|app| app.path.as_str())
    }) {
        Some(path) => path,
        None => {
            return t(
                "Install hati-admin.eapp in /sys/apps or the SD apps folder.",
                "hati-admin.eapp unter /sys/apps oder im SD-Apps-Ordner installieren.",
            )
            .to_string();
        }
    };
    if let Err((stage, error)) = crate::shell::hati_eapps_services_sicherstellen() {
        return format!(
            "{}: {stage} ({error})",
            t("Could not start HATi Services", "HATi Services konnte nicht starten")
        );
    }
    let pid = kern::datei::starten(path, "");
    if pid <= 0 {
        return crate::dateimanager::startfehler("HATi Admin", pid);
    }
    let pid = pid as u32;
    for _ in 0..100 {
        match kern::native_ipc_discover(ENDPOINT, 1) {
            Ok(owner) if owner == pid => return t("HATi Admin started.", "HATi Admin gestartet.").to_string(),
            Ok(_) => return t("HATi Admin is already running.", "HATi Admin läuft bereits.").to_string(),
            Err(kern::NATIVE_IPC_NO_PEER) if kern::ende_von(pid).is_none() => sys::warten(10),
            Err(kern::NATIVE_IPC_NO_PEER) => {
                return t("HATi Admin stopped before becoming ready.", "HATi Admin wurde vor dem Start beendet.")
                    .to_string();
            }
            Err(error) => {
                sys::debug_text(&format!("HATi Admin endpoint: {error}"));
                return t("Could not start HATi Admin; see log.", "HATi Admin konnte nicht starten; siehe Log.")
                    .to_string();
            }
        }
    }
    t("HATi Admin startup timed out.", "Zeitüberschreitung beim Start von HATi Admin.").to_string()
}

#[cfg(feature = "esphome-ota")]
fn ota_password_einstellen() -> String {
    let Some(password) = crate::dateimanager::passwort_dialog(
        t(
            "OTA password: 16-64 letters/digits; blank disables",
            "OTA-Passwort: 16-64 Buchstaben/Ziffern; leer schaltet aus",
        ),
        "",
    ) else {
        return String::new();
    };
    if password.is_empty()
        && !crate::dateimanager::frage(
            t("Disable OTA", "OTA ausschalten"),
            t("Disable network firmware uploads?", "Netzwerk-Firmwareupdates ausschalten?"),
            t("Disable", "Ausschalten"),
        )
    {
        return String::new();
    }
    if !password.is_empty() {
        if !konfig::ota_password_valid(&password) {
            return t("Use 16-64 ASCII letters or digits.", "16-64 ASCII-Buchstaben oder Ziffern eingeben.")
                .to_string();
        }
        let Some(confirm) =
            crate::dateimanager::passwort_dialog(t("Repeat OTA password", "OTA-Passwort wiederholen"), "")
        else {
            return String::new();
        };
        if password != confirm {
            return t("Passwords do not match.", "Passwoerter stimmen nicht ueberein.").to_string();
        }
    }
    match konfig::ota_password_setzen((!password.is_empty()).then_some(password.as_str())) {
        Ok(()) => String::new(),
        Err(error) => {
            sys::debug_text(&format!("OTA settings: {error}"));
            t("Could not save OTA password.", "OTA-Passwort nicht gespeichert.").to_string()
        }
    }
}

static FOTO_STATUS: crate::Textmerker = crate::Textmerker::neu();

/// Heap-intensives Hintergrundbildladen in einem separaten, kurzlebigen Task.
pub fn hintergrundfoto_programm() {
    let pfad = kern::argumente();
    let status = match crate::bildbetrachter::laden(&pfad) {
        Ok(bilder) if !bilder.is_empty() => {
            let (w, h) = crate::shell::bildschirm();
            if konfig::hintergrund_vorbereiten(&bilder[0], w as u32, h as u32)
                && konfig::hintergrund_setzen(Hintergrund::Bild(pfad))
            {
                t("Wallpaper saved", "Hintergrundbild gespeichert").to_string()
            } else {
                gespeichert(false)
            }
        }
        Ok(_) => gespeichert(false),
        Err(error) => error,
    };
    FOTO_STATUS.setzen(&status);
    sys::ende()
}

/// Seite, auf die ein schon offenes Einstellungsfenster springen soll
/// (Index + 1, ab Bit 8 der Abschnitt; 0 = keine).
static WUNSCH: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// Einstellungen auf der Seite `name` öffnen. Läuft das Programm schon, kommt
/// sein Fenster nach vorn und wechselt die Seite (vorher standen zwei gleiche
/// Einträge „Einstellungen“ in der Taskleiste).
pub fn oeffnen(name: &str) -> i32 {
    let pids: Vec<u32> =
        kern::liste().iter().filter(|p| p.name == "einstellungen" && !p.endet).map(|p| p.pid).collect();
    if let Some(f) = sys::fenster_liste().into_iter().find(|f| pids.contains(&f.pid)) {
        WUNSCH.store((stelle(seite_von(name)) as u32 + 1) | abschnitt_von(name) << 8, Relaxed);
        sys::minimieren(2, f.slot as u32);
        kern::fenster::neu_zeichnen(f.pid);
        return f.pid as i32;
    }
    kern::datei::starten("/sys/einstellungen", name)
}

/// Seite wechseln: von vorn, mit dem Eintrag der Leiste im Bild.
fn seite_oeffnen(z: &mut Zustand, k: &mut Kleinbilder, s: Seite) {
    z.seite = s;
    z.lauf = Bildlauf::default();
    let n = SEITEN.len() as i32;
    z.leiste.zeigen_frei(stelle(s) as i32, ui::SEITE_ZEILE, n * ui::SEITE_ZEILE + 10, LEISTE.3);
    match s {
        Seite::Zeit => z.zeit = ortszeit_felder(),
        Seite::Stil => k.laden(ui::farben().dunkel),
        // Bilder nur halten, solange man sie sieht
        _ => k.weg(),
    }
}

/// Zu einem Abschnitt der offenen Seite rollen (0 = bleibt oben).
fn zum_abschnitt(z: &mut Zustand, a: u32) {
    if a == 0 {
        return;
    }
    let titel = abschnitt_titel(a);
    let zeilen = aufbau(z);
    if let Some(i) = zeilen.iter().position(|r| matches!(r, Zeile::Titel(s) if *s == titel)) {
        // (das Zeichnen begrenzt am Ende der Seite)
        z.lauf.oben = zeilen[..i].iter().map(Zeile::hoehe).sum();
    }
}

/// Knopf auf einer Seite; true = gehört dazu.
fn knopf(z: &mut Zustand, k: &mut Kleinbilder, id: u32) {
    let frage = core::mem::take(&mut z.zurueck_frage);
    let in_reihe = |ab: u32, n: usize| (ab..ab + n as u32).contains(&id).then(|| (id - ab) as usize);
    if let Some(i) = in_reihe(SEITE, SEITEN.len()) {
        seite_oeffnen(z, k, SEITEN[i].0);
    } else if let Some(i) = in_reihe(STIL, thema::STILE.len()) {
        z.meldung = gespeichert(konfig::stil_setzen(i as u8));
    } else if let Some(i) = in_reihe(DESIGN, 3) {
        z.meldung = gespeichert(konfig::design_setzen([Design::Hell, Design::Dunkel, Design::Auto][i]));
    } else if let Some(i) = in_reihe(GLAS, 3) {
        z.meldung = gespeichert(konfig::klarheit_setzen(i as u8));
    } else if let Some(i) = in_reihe(AKZENT, thema::AKZENTE.len() + 1) {
        z.meldung = gespeichert(konfig::akzent_setzen(i as u8));
    } else if let Some(i) = in_reihe(SYMBOLE, crate::symbole::NAMEN.len()) {
        z.meldung = gespeichert(konfig::symbole_setzen(i as u8));
    } else if let Some(i) = in_reihe(MOTIV, MOTIVE.len()) {
        z.meldung = gespeichert(konfig::hintergrund_setzen(Hintergrund::Motiv(i)));
    } else if let Some(i) = in_reihe(VERLAUF, VERLAEUFE.len()) {
        z.meldung = gespeichert(konfig::hintergrund_setzen(Hintergrund::Verlauf(i)));
    } else if let Some(i) = in_reihe(WIDGET, crate::widgets::ALLE.len()) {
        z.meldung =
            gespeichert(konfig::widgets_setzen(crate::widgets::AN.load(Relaxed) ^ crate::widgets::ALLE[i].bit()));
    } else if let Some(i) = in_reihe(UHRSTIL, crate::uhrstile::NAMEN.len()) {
        z.meldung = gespeichert(konfig::uhrstil_setzen(i as u8));
    } else if let Some(i) = in_reihe(SPERREN, konfig::SPERREN_WAHL.len()) {
        z.meldung = gespeichert(konfig::sperren_nach_setzen(konfig::SPERREN_WAHL[i]));
    } else if let Some(i) = in_reihe(AUS, konfig::AUS_WAHL.len()) {
        z.meldung = gespeichert(konfig::bildschirm_aus_setzen(konfig::AUS_WAHL[i]));
    } else if let Some(i) = in_reihe(RUHE, konfig::RUHE_WAHL.len()) {
        z.meldung = gespeichert(konfig::ruhe_nach_setzen(konfig::RUHE_WAHL[i]));
    } else if let Some(i) = in_reihe(ALWAYS_ON, 3) {
        always_on(z, i);
    } else if let Some(i) = in_reihe(WECKTON, crate::toene::NAMEN.len()) {
        z.meldung = gespeichert(konfig::weckton_setzen(i as u8));
    } else if let Some(i) = in_reihe(TON, 3) {
        z.meldung = gespeichert(konfig::ton_umschalten(i));
    } else if let Some(i) = in_reihe(LAYOUT, 2) {
        z.meldung = gespeichert(konfig::layout_setzen([crate::tastatur::Layout::Ch, crate::tastatur::Layout::Us][i]));
    } else if let Some(i) = in_reihe(FELD_PLUS, FELDER) {
        feld_aendern(&mut z.zeit, i, 1);
    } else if let Some(i) = in_reihe(FELD_MINUS, FELDER) {
        feld_aendern(&mut z.zeit, i, -1);
    } else if let Some(i) = in_reihe(SPRACHE, 2) {
        z.meldung = gespeichert(konfig::sprache_setzen([Sprache::Englisch, Sprache::Deutsch][i]));
    } else {
        einzeln(z, k, id, frage);
    }
}

/// Always-on: aus, Uhr, Fotos (Z79). Gilt nur mit Sperrbildschirm: schaltet
/// ihn mit ein.
fn always_on(z: &mut Zustand, stufe: usize) {
    use crate::sperre::{ALWAYS_ON as AOD, FOTOS, SPERRE_AN};
    let m = crate::sperre::MODUS.load(Relaxed) & !(AOD | FOTOS);
    let neu = match stufe {
        0 => m,
        1 => m | AOD | SPERRE_AN,
        _ => m | AOD | SPERRE_AN | FOTOS,
    };
    z.meldung = gespeichert(konfig::sperre_setzen(neu));
    if stufe == 2 && z.meldung.is_empty() && crate::fotorahmen::bilder().is_empty() {
        z.meldung = t(
            "No pictures yet: put them into ESP32-OS/Fotos on the card",
            "Noch keine Bilder: auf der Karte in ESP32-OS/Fotos ablegen",
        )
        .to_string();
        z.meldung_gut = true;
    }
}

/// Knöpfe ohne Reihe.
fn einzeln(z: &mut Zustand, k: &mut Kleinbilder, id: u32, frage: bool) {
    match id {
        UEBERNEHMEN => {
            // Die Taskleiste zeigt die neue Zeit beim nächsten Takt (0,5 s)
            let ok = konfig::uhr_setzen(felder_zu_utc(&z.zeit));
            z.meldung = gespeichert(ok);
        }
        NTP => z.meldung = gespeichert(konfig::ntp_setzen(!kern::zeit::ntp_an())),
        MINUS | PLUS => {
            // − und + neben dem Regler (Stil „KolibriOS“)
            let d = if id == PLUS { 1 } else { -1 };
            let neu = |v: u8, min: u8| v.saturating_add_signed(d).clamp(min, 10);
            z.meldung = gespeichert(if z.seite == Seite::Anzeige {
                konfig::helligkeit_setzen(neu(konfig::HELLIGKEIT.load(Relaxed), 1))
            } else {
                konfig::lautstaerke_setzen(neu(konfig::LAUTSTAERKE.load(Relaxed), 0))
            });
        }
        DREHEN => z.meldung = gespeichert(konfig::gedreht_setzen(!konfig::GEDREHT.load(Relaxed))),
        INSEL => z.meldung = gespeichert(konfig::insel_setzen(!crate::insel::AN.load(Relaxed))),
        LEISTE_SPEICHER => {
            z.meldung = gespeichert(konfig::leiste_speicher_setzen(!crate::leiste::SPEICHER.load(Relaxed)))
        }
        BEWEGUNG => z.meldung = gespeichert(konfig::bewegung_setzen(!kern::fenster::BEWEGUNG.load(Relaxed))),
        TOUCHPAD => z.meldung = gespeichert(konfig::touchpad_setzen(!sys::eingabe::touchpad())),
        JETZT_SPERREN => crate::sperre::sperren(),
        WETTER_ORT => {
            // Ortssuche der Wetter-App (Touch, Bildschirmtastatur)
            let r = kern::datei::starten("/sys/wetter", "ort");
            if r <= 0 {
                // Start gescheitert (z. B. Speicher): sichtbar melden (Q1 Fund 1)
                z.meldung = crate::dateimanager::startfehler(t("Weather", "Wetter"), r);
            }
        }
        PIN if crate::sperre::PIN.load(Relaxed) != 0 => z.meldung = gespeichert(konfig::pin_setzen(None)),
        PIN => {
            if let Some(p) = crate::dateimanager::name_dialog(t("New PIN (4-8 digits)", "Neue PIN (4-8 Ziffern)"), "") {
                let p = p.trim().to_string();
                z.meldung = if !crate::sperre::pin_gueltig(&p) {
                    t("PIN: 4 to 8 digits", "PIN: 4 bis 8 Ziffern").to_string()
                } else if crate::dateimanager::name_dialog(t("Repeat PIN", "PIN wiederholen"), "")
                    .is_some_and(|q| q.trim() == p)
                {
                    // PIN ohne Sperrbildschirm wäre wirkungslos: mit einschalten
                    let m = crate::sperre::MODUS.load(Relaxed);
                    let ok = konfig::pin_setzen(Some(&p)) && konfig::sperre_setzen(m | crate::sperre::SPERRE_AN);
                    gespeichert(ok)
                } else {
                    t("The PINs differ, nothing set", "PINs verschieden, nichts gesetzt").to_string()
                };
            }
        }
        BILD => {
            if let Some(p) = kolibri::dialog::datei_waehlen(kolibri::dialog::BILDER, (100, 6)) {
                let (sw, sh) = crate::shell::bildschirm();
                // Platz für das Foto schaffen
                k.weg();
                z.meldung = match crate::bildbetrachter::laden(&p) {
                    Ok(v) if konfig::hintergrund_vorbereiten(&v[0], sw as u32, sh as u32) => {
                        gespeichert(konfig::hintergrund_setzen(Hintergrund::Bild(p)))
                    }
                    Ok(_) => gespeichert(false),
                    Err(f) => f,
                };
                k.laden(ui::farben().dunkel);
            }
        }
        id if z.seite == Seite::Wlan && id >= WLAN => {
            let mut wl = core::mem::take(&mut z.wlan);
            crate::wlan::knopf_behandeln(&mut wl, id, WLAN, WLAN_ZEILEN, &mut |l| wlan_neu(z, k, l));
            z.wlan = wl;
        }
        UPDATE_SUCHEN if kern::aktualisierung::vorhanden() => {
            z.update = None;
            z.update_text = t("Checking for updates...", "Suche nach Updates...").to_string();
            zeichnen(z, k);
            z.update_text = match kern::aktualisierung::pruefen(VERSION) {
                Ok(Some(f)) => {
                    let s = format!("{} {}", t("New version available:", "Neue Version verfügbar:"), f.version);
                    z.update = Some(f);
                    s
                }
                Ok(None) => t("ESP32-OS is up to date.", "ESP32-OS ist aktuell.").to_string(),
                Err(e) => e,
            };
            sys::debug_text(&format!("Update: {}\n", z.update_text));
        }
        UPDATE_INSTALLIEREN => {
            if let Some(f) = z.update.clone() {
                let laden = t("Downloading", "Lade");
                let r = kern::aktualisierung::installieren(&f, &mut |p| {
                    z.update_text = format!("{laden} {} ... {p} %", f.version);
                    zeichnen(z, k);
                });
                let ok = r.is_ok();
                z.update_text = match r {
                    Ok(()) => t("Installed, restarting...", "Installiert, Neustart...").to_string(),
                    Err(e) => e,
                };
                sys::debug_text(&format!("Update: {}\n", z.update_text));
                zeichnen(z, k);
                if ok {
                    starten("@neustart");
                }
            }
        }
        BROWSER => {
            let an = !konfig::BROWSER_NAECHSTER_START.load(Relaxed);
            z.meldung = if konfig::browser_setzen(an) {
                t("Restart to apply the browser setting.", "Neustart für Browser-Einstellung nötig.").to_string()
            } else {
                gespeichert(false)
            };
        }
        #[cfg(feature = "experimental-hati-eapps")]
        HATI_ADMIN => {
            z.meldung = t("Starting HATi Admin...", "Starte HATi Admin...").to_string();
            zeichnen(z, k);
            z.meldung = hati_admin_starten(None);
        }
        #[cfg(feature = "esphome-ota")]
        OTA_PASSWORD => z.meldung = ota_password_einstellen(),
        // Z78: Sicherung auf die SD-Karte
        SICHERN => {
            z.meldung = t("Backing up...", "Sichere...").to_string();
            z.meldung_gut = true;
            zeichnen(z, k);
            let r = crate::sicherung::sichern();
            z.meldung_gut = r.is_ok();
            z.meldung = match r {
                Ok((_, 0)) => t("Backup saved.", "Sicherung gespeichert.").to_string(),
                Ok((_, n)) => format!(
                    "{} {n}",
                    t(
                        "Backup saved. Files skipped (too large or too many):",
                        "Gespeichert. Ausgelassen (zu gross oder zu viele):"
                    )
                ),
                Err(f) => f.text().to_string(),
            };
        }
        ZURUECKHOLEN if !frage => {
            if crate::sicherung::info().is_some() {
                z.zurueck_frage = true;
                z.meldung = t(
                    "Replaces settings and saved games, then restarts.",
                    "Ersetzt Einstellungen und Spielstände, dann Neustart.",
                )
                .to_string();
            } else {
                z.meldung = crate::sicherung::Fehler::KeineSicherung.text().to_string();
            }
        }
        ZURUECKHOLEN => {
            z.meldung = t("Restoring...", "Hole zurück...").to_string();
            z.meldung_gut = true;
            zeichnen(z, k);
            match crate::sicherung::zurueckholen() {
                Ok((_, gescheitert)) => {
                    z.meldung = zurueck_text(gescheitert);
                    zeichnen(z, k);
                    starten("@neustart");
                }
                Err(f) => {
                    z.meldung = f.text().to_string();
                    z.meldung_gut = false;
                }
            }
        }
        AUTO_SICHERN => {
            z.meldung = gespeichert(konfig::sicherung_automatisch_setzen(!crate::sicherung::AUTOMATISCH.load(Relaxed)))
        }
        _ => {}
    }
}

/// Programm „einstellungen“ (Parameter: Seite, z. B. „language“).
pub fn programm() {
    WUNSCH.store(0, Relaxed);
    let mut z = Zustand {
        seite: Seite::Start,
        lauf: Bildlauf::default(),
        leiste: Bildlauf::default(),
        zeit: ortszeit_felder(),
        meldung: String::new(),
        meldung_gut: false,
        wlan: Default::default(),
        update: None,
        update_text: String::new(),
        zurueck_frage: false,
    };
    let mut k = Kleinbilder::neu();
    let wunsch = kern::argumente();
    seite_oeffnen(&mut z, &mut k, seite_von(&wunsch));
    zum_abschnitt(&mut z, abschnitt_von(&wunsch));
    // Neuzeichnen, Tasten, Knöpfe, Maus (Wischen, Regler)
    // Finger nur, solange das Fenster vorn ist: Der Regler hat keinen Knopf und
    // verstellte sich sonst unter dem Fenster davor
    sys::maske(0x8000_0027);
    let mut wlan_zustand = kern::wlan::zustand();
    let mut zug = Zug::neu((0, 0, 0, 0));
    let mut haelt: Option<u8> = None;
    let mut bilder_dunkel = ui::farben().dunkel;
    let mut bild_stand = kern::glas::DESKTOP_STAND.load(Relaxed);
    // Datum & Zeit: Minute und Stand der Internetzeit, wie gezeigt
    let zeitstand = || (zeit::unix() / 60, zeit::ntp_gestellt_um(), kern::wlan::zustand().verbunden);
    let mut zeit_gezeigt = zeitstand();
    loop {
        // schon offen und von woanders aufgerufen: Seite wechseln
        let wunsch = WUNSCH.swap(0, Relaxed);
        if let Some(s) = (wunsch & 0xFF).checked_sub(1).and_then(|i| SEITEN.get(i as usize)) {
            seite_oeffnen(&mut z, &mut k, s.0);
            zum_abschnitt(&mut z, wunsch >> 8);
            z.meldung.clear();
            zeichnen(&mut z, &k);
        }
        // WLAN: erstes Öffnen sucht Netze
        if z.seite == Seite::Wlan && !z.wlan.gesucht && kern::wlan::vorhanden() {
            crate::wlan::suchen(&mut z.wlan);
            zeichnen(&mut z, &k);
        }
        let warten = match (zug.aktiv(), z.seite == Seite::Stil && k.unvollstaendig()) {
            (true, _) => 5,
            (false, true) => 1,
            _ if z.wlan.suche.is_some() => 10,
            _ => 50,
        };
        // Z95: Die Suche läuft nebenher; das Ergebnis kommt an, auch wenn
        // inzwischen eine andere Seite offen ist
        if crate::wlan::suche_abholen(&mut z.wlan) && z.seite == Seite::Wlan {
            zeichnen(&mut z, &k);
        }
        match sys::warte_ereignis_max(warten) {
            0 if z.seite == Seite::Stil && k.unvollstaendig() => {
                // Die Motive stehen weiter unten: nur neu zeichnen, wenn
                // schon gerollt wurde
                if k.naechstes(ui::farben().dunkel) && z.lauf.oben > 0 {
                    zeichnen(&mut z, &k);
                }
            }
            0 if z.seite == Seite::Wlan => {
                // Zustand (Verbindung, Signal) alle 0,5 s prüfen
                let neu = kern::wlan::zustand();
                if neu != wlan_zustand {
                    wlan_zustand = neu;
                    zeichnen(&mut z, &k);
                }
            }
            0 if z.seite == Seite::Zeit && zeitstand() != zeit_gezeigt => {
                zeit_gezeigt = zeitstand();
                zeichnen(&mut z, &k);
            }
            1 => {
                // Design umgeschaltet: Vorschaubilder passend dazu
                let stand = kern::glas::DESKTOP_STAND.load(Relaxed);
                if z.seite == Seite::Stil && ui::farben().dunkel != bilder_dunkel {
                    k.laden(ui::farben().dunkel);
                } else if z.seite == Seite::Stil && stand != bild_stand {
                    // anderer Hintergrund: nur die Vorschau der Stile
                    k.laden_erstes(ui::farben().dunkel);
                }
                (bilder_dunkel, bild_stand) = (ui::farben().dunkel, stand);
                zeichnen(&mut z, &k);
            }
            3 => {
                let id = sys::knopf_id() >> 8;
                if id == 1 {
                    sys::ende();
                }
                z.meldung.clear();
                z.meldung_gut = false;
                knopf(&mut z, &mut k, id);
                if !z.meldung.is_empty() {
                    sys::debug_text(&format!("Einstellungen: {}\n", z.meldung));
                }
                // sonst gleich zweimal: jetzt und mit dem neuen Aussehen
                if !crate::shell::aussehen_kommt() {
                    zeichnen(&mut z, &k);
                }
            }
            _ => {}
        }
        // Wischen: die Seite oder die Leiste, je nachdem, wo der Finger ist
        let s = sys::rollen().1;
        if s != 0 {
            let x = (sys::maus(1) >> 16) as i16 as i32;
            let alt = thema::oldschool();
            if !alt && x < mass().0 - 8 {
                if z.leiste.schieben(s, SEITEN.len() as i32 * ui::SEITE_ZEILE + 10, LEISTE.3) {
                    zeichnen(&mut z, &k);
                }
            } else if !alt || z.seite == Seite::Stil {
                let zeilen = aufbau(&z);
                let inhalt = zeilen.iter().map(Zeile::hoehe).sum::<i32>() + 6;
                if z.lauf.schieben(s, inhalt, sicht_hoehe()) {
                    seite_rollen(&mut z, &k, &zeilen, inhalt);
                }
            }
        }
        // Regler (erste Zeile von Anzeige und Ton)
        let mit_regler = matches!(z.seite, Seite::Anzeige | Seite::Ton);
        zug.flaeche = if mit_regler { regler_flaeche(-z.lauf.oben) } else { (0, 0, 0, 0) };
        match zug.schritt(sys::maus(3)) {
            Zugbild::Zieht(fx, _) if mit_regler => haelt = Some(regler_ziehen(&mut z, &k, fx)),
            Zugbild::Los => {
                if let Some(v) = haelt.take() {
                    let ok = if z.seite == Seite::Anzeige {
                        konfig::helligkeit_setzen(v)
                    } else {
                        konfig::lautstaerke_setzen(v)
                    };
                    z.meldung = gespeichert(ok);
                    if !ok {
                        zeichnen(&mut z, &k);
                    }
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seiten_aus_dem_parameter() {
        for s in SEITEN {
            assert_eq!(seite_von(s.1), s.0);
        }
        assert_eq!(
            [seite_von("wallpaper"), seite_von("widgets"), seite_von("gibtsnicht")],
            [Seite::Stil, Seite::Stil, Seite::Start]
        );
    }

    #[test]
    fn regler_trifft_jede_stufe() {
        for (min, max) in [(1u8, 10u8), (0, 10)] {
            for v in min..=max {
                let (x, _, w, _) = regler_flaeche(0);
                let fx = regler_x(v, min, max) - 5;
                let (min, max) = (i32::from(min), i32::from(max));
                assert_eq!(min + (ui::regler_stelle(x, w, fx) * (max - min) + 500) / 1000, i32::from(v));
            }
        }
    }

    /// Kennungen der Reihen überschneiden sich nicht.
    #[test]
    fn kennungen_getrennt() {
        let mut alle: Vec<u32> = Vec::new();
        for (ab, n) in [
            (SEITE, SEITEN.len()),
            (STIL, 3),
            (DESIGN, 3),
            (GLAS, 3),
            (AKZENT, thema::AKZENTE.len() + 1),
            (SYMBOLE, crate::symbole::NAMEN.len()),
            (MOTIV, MOTIVE.len()),
            (VERLAUF, VERLAEUFE.len()),
            (WIDGET, crate::widgets::ALLE.len()),
            (SPERREN, konfig::SPERREN_WAHL.len()),
            (AUS, konfig::AUS_WAHL.len()),
            (RUHE, konfig::RUHE_WAHL.len()),
            (ALWAYS_ON, 3),
            (UHRSTIL, crate::uhrstile::NAMEN.len()),
            (LAYOUT, 2),
            (WECKTON, crate::toene::NAMEN.len()),
            (TON, 3),
            (FELD_PLUS, FELDER),
            (FELD_MINUS, FELDER),
            (SPRACHE, 2),
            (WLAN, 4),
            (WLAN + crate::wlan::ZEILE, 100),
            (WLAN + crate::wlan::VERGESSEN, 100),
        ] {
            alle.extend(ab..ab + n as u32);
        }
        alle.extend([
            MINUS,
            PLUS,
            NTP,
            UEBERNEHMEN,
            TOUCHPAD,
            BEWEGUNG,
            INSEL,
            LEISTE_SPEICHER,
            DREHEN,
            UPDATE_SUCHEN,
            UPDATE_INSTALLIEREN,
            SICHERN,
            ZURUECKHOLEN,
            AUTO_SICHERN,
            WETTER_ORT,
            PIN,
            JETZT_SPERREN,
            BILD,
        ]);
        let n = alle.len();
        alle.sort_unstable();
        alle.dedup();
        assert_eq!(alle.len(), n);
    }
}
