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
use std::rc::Rc;
use kern::abruf::Nebenher;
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
/// Zeitzone: Liste öffnen und schliessen; Zone 501 + Index in `zonen::ZONEN`.
pub const ZONE: u32 = 500;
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
/// Satzanfänge gross (in einer Reihe mit [`TON`])
pub const SATZ_GROSS: u32 = 67;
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
pub const FTP: u32 = 169;
#[cfg(feature = "experimental-hati-eapps")]
pub const HATI_ADMIN: u32 = 179;
#[cfg(feature = "esphome-ota")]
pub const OTA_PASSWORD: u32 = 189;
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
pub const PIN_AENDERN: u32 = 184;
/// Seite „Updates“: alles Eigene im Gerät löschen.
pub const WERKSZUSTAND: u32 = 181;
pub const KARTE_SUCHEN: u32 = 188;
/// Z67: „Sperren nach“ 190 + Index in `konfig::SPERREN_WAHL` (190 = Nie).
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
    /// Stand einer Arbeit mit Zeichen davor (true: kein Fehler)
    Stand(String, bool),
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
    /// Seite, die nichts zu zeigen hat: Zeichen und ein Satz, mittig
    Leer { was: Zeichen, titel: &'static str, satz: &'static str },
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
/// Abstand des Texts vom Rand in [`Zeile::Stand`].
const STAND_TEXT: i32 = 30;
/// Seitenleiste, bis zum selben Rand unten wie die Seite (auch auf 384 Punkten).
pub(crate) fn leiste() -> Lage {
    (2, 0, 184, hoehe_seite())
}

impl Zeile {
    fn hoehe(&self) -> i32 {
        match self {
            Zeile::Titel(_) => 32,
            Zeile::Text(s) => glatt::umbrechen(Schrift::Klein, s, mass().1).len() as i32 * 18 + 10,
            Zeile::Wert { .. } | Zeile::Schalter { .. } | Zeile::Haken { .. } => 46,
            Zeile::Stand(s, _) => glatt::umbrechen(Schrift::Text, s, mass().1 - STAND_TEXT).len() as i32 * 20 + 16,
            Zeile::Regler { .. } => 82,
            Zeile::Wahl { .. } => 78,
            Zeile::Farben { .. } => 52,
            Zeile::Kacheln { spalten, hoch, kacheln } => (kacheln.len() as i32 + spalten - 1) / spalten * (hoch + 8),
            Zeile::Knoepfe(_) => 54,
            Zeile::Balken { belegt, .. } => if belegt.is_some() { 50 } else { 34 },
            Zeile::Geraet => 78,
            Zeile::Akku(_) => 96,
            Zeile::Uhr(_) => 128,
            // mit dem Rand unten (6) mindestens so hoch wie die Sicht
            Zeile::Wlan(h) => (sicht_hoehe() - 6).max(*h),
            Zeile::Leer { .. } => sicht_hoehe() - 6,
        }
    }
}

impl Zeile {
    /// Wo ein Streifen des Inhalts enden darf, wenn die Zeile bei `c` beginnt.
    fn grenzen(&self, c: i32, aus: &mut Vec<i32>) {
        match self {
            // unter dem Bild einer Kachel steht noch ihr Name
            Zeile::Kacheln { hoch, .. } => aus.extend((c..c + self.hoehe()).step_by((hoch + 8) as usize).flat_map(|c| [c, c + hoch - 20])),
            Zeile::Wlan(_) => {
                aus.push(c);
                aus.extend((c + crate::wlan::KOPF..c + self.hoehe()).step_by(crate::wlan::ZEILE_H as usize));
            }
            _ => aus.push(c),
        }
    }
}

/// Höhe des Arbeitsbereichs.
fn hoehe_seite() -> i32 {
    kern::fenster::hoehe() - LEISTE_H - 48 - 6
}

/// Oberkante der sichtbaren Zeilen: im Stil „KolibriOS“ unter dem Kopf.
fn oberkante() -> i32 {
    if thema::oldschool() { crate::alt::seiten::KOPF } else { 0 }
}

/// Höhe der sichtbaren Seite.
fn sicht_hoehe() -> i32 {
    hoehe_seite() - oberkante()
}

/// Datum/Uhrzeit-Felder: Tag, Monat, Jahr, Stunde, Minute.
pub const FELDER: usize = 5;

pub(crate) struct Zustand {
    pub(crate) seite: Seite,
    lauf: Bildlauf,
    /// Die Zeilen, wie sie zuletzt gezeichnet wurden (beim Rollen dieselben)
    zeilen: Rc<Vec<Zeile>>,
    leiste: Bildlauf,
    /// Eingestellte Ortszeit (Tag, Monat, Jahr, Stunde, Minute).
    pub(crate) zeit: [i64; FELDER],
    /// daran gedreht, aber noch nicht gestellt
    zeit_geaendert: bool,
    /// Update liegt bereit, es fehlt nur der Neustart
    pub(crate) update_fertig: bool,
    /// Seite „Datum & Zeit“: Die Liste der Zeitzonen ist offen
    zonen: bool,
    pub(crate) meldung: String,
    /// Die Meldung ist kein Fehler
    pub(crate) meldung_gut: bool,
    pub(crate) wlan: crate::wlan::Liste,
    /// System (U1): gefundene neuere Version, Stand der Suche/Installation.
    pub(crate) update: Option<kern::aktualisierung::Freigabe>,
    pub(crate) update_text: String,
    /// `update_text` ist kein Fehler
    pub(crate) update_gut: bool,
    /// geladene Prozent, solange installiert wird
    pub(crate) update_laedt: Option<u32>,
    /// sucht oder installiert gerade
    pub(crate) update_arbeitet: bool,
    /// Die Suche nach Updates läuft nebenher: Ohne Internet dauert sie lange
    sucht: Option<Nebenher<Result<Option<kern::aktualisierung::Freigabe>, String>>>,
    /// Z78: Zurückholen einmal angetippt (der zweite Tipp gilt)
    pub(crate) zurueck_frage: Option<u32>,
    /// Ende der letzten Sicherung (1/100 s)
    gesichert: u32,
    /// Bildschirm im Kleinen und der Stand des Desktops dazu: Er entsteht aus
    /// jedem Punkt des Hintergrundbilds, das soll nicht bei jedem Rollen sein
    klein: core::cell::RefCell<Option<(u32, kern::grafik::Puffer)>>,
    /// Stellung des Reglers unter dem Finger (0–1000)
    stelle: Option<i32>,
    /// Schalter oder Wahl unterwegs: Kennung und Stelle in Tausendsteln
    gleitet: Option<(u32, i32)>,
    /// Suche nach der SD-Karte, wie gezeigt ([`kartenstand`])
    karte: (bool, bool),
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
    let n = crate::anzahl(i.dateien as usize, ("file", "Datei"), ("files", "Dateien"));
    format!("{} {}, {n}, {}", t("Last:", "Letzte:"), crate::sicherung::zeit_text(i), mb(i.bytes.max(1024)))
}

/// Was ohne SD-Karte zu tun ist.
pub(crate) fn ohne_karte() -> &'static str {
    t("Insert an SD card (FAT32). Then settings, appointments, notes and saved games can be backed up here.", "SD-Karte (FAT32) einlegen. Dann lassen sich hier Einstellungen, Termine, Notizen und Spielstände sichern.")
}

/// Wo das eigene Hintergrundbild liegt, wie es in „Dateien“ steht.
fn bild_ort(pfad: &str) -> String {
    match pfad.rsplit_once('/') {
        Some((_, name)) if !thema::oldschool() => format!("{} / {name}", kolibri::orte::weg_dorthin(pfad)),
        _ => pfad.into(),
    }
}

/// Zeilen der Seite.
#[cfg_attr(target_os = "espidf", optimize(size))]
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
            let sd = platz_text("/sd0/1").map_or_else(|| t("None found", "Keine gefunden").to_string(), |p| p.0);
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
        Seite::Wlan => v.push(Zeile::Wlan(crate::wlan::hoehe(&z.wlan))),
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
                name: aus_name(dauerhaft(crate::sperre::MODUS.load(Relaxed))),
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
                let satz = t("This device charges the battery but cannot tell how full it is.", "Dieses Gerät lädt den Akku, kann aber nicht messen, wie voll er ist.");
                v.push(Zeile::Leer { was: Zeichen::AkkuRahmen, titel: t("Battery level unknown", "Ladestand unbekannt"), satz });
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
        Seite::Zeit if z.zonen => {
            let da = crate::zonen::gewaehlt();
            v.push(Zeile::Knoepfe(vec![(ZONE, Art::Normal, t("Back", "Zurück").into())]));
            v.extend(crate::zonen::ZONEN.iter().enumerate().map(|(i, o)| Zeile::Haken { id: ZONE + 1 + i as u32, name: o.name(), an: i == da }));
        }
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
                (true, None) if kern::wlan::zustand().verbunden => Some(t("The clock is about to set itself.", "Die Uhr stellt sich gleich von selbst.").to_string()),
                (true, None) => Some(t("Needs Wi-Fi.", "Braucht WLAN.").to_string()),
            };
            if let Some(s) = status {
                v.push(Zeile::Text(s));
            }
            v.push(Zeile::Wert { id: ZONE, name: t("Time zone", "Zeitzone"), wert: crate::zonen::ZONEN[crate::zonen::gewaehlt()].name().into() });
            // (von Hand nur, wenn es sonst niemand tut)
            if !an || kern::zeit::ntp_gestellt_um().is_none() {
                v.push(Zeile::Uhr(z.zeit));
                v.push(Zeile::Knoepfe(vec![(UEBERNEHMEN, if z.zeit_geaendert { Art::Haupt } else { Art::Normal }, t("Set clock", "Uhr stellen").into())]));
            }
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
            if !thema::oldschool() {
                v.push(Zeile::Schalter { id: SATZ_GROSS, name: t("Capitalise sentences", "Satzanfänge gross"), an: crate::tastatur::SATZ_GROSS.load(Relaxed) });
            }
        }
        Seite::Sprache => {
            let s = kern::sprache::aktuell();
            v.push(Zeile::Haken { id: SPRACHE, name: "English", an: s == Sprache::Englisch });
            v.push(Zeile::Haken { id: SPRACHE + 1, name: "Deutsch", an: s == Sprache::Deutsch });
        }
        Seite::Speicher => {
            let karte = crate::sicherung::karte_da();
            for (pfad, name) in [("/sd0/1", t("SD card", "SD-Karte")), ("/rd/1", t("Internal", "Intern"))] {
                match platz_text(pfad) {
                    None if pfad == "/sd0/1" && !karte => v.push(Zeile::Balken { name, text: t("None found (FAT32 only)", "Keine gefunden (nur FAT32)").into(), belegt: None }),
                    Some((text, belegt)) => v.push(Zeile::Balken { name, text, belegt: Some(belegt) }),
                    None => {
                        v.push(Zeile::Balken {
                            name, text: t("not available", "nicht verfügbar").into(), belegt: None
                        })
                    }
                }
            }
            let address = crate::dateiserver::eigene_adresse()
                .map_or_else(|| t("Wi-Fi not connected", "WLAN nicht verbunden").to_string(),
                    |address| format!("{address}:21"));
            v.push(Zeile::Schalter {
                id: FTP,
                name: t("FTP server", "FTP-Server"),
                an: crate::ftp::ENABLED.load(Relaxed),
            });
            v.push(Zeile::Text(match crate::ftp::STATUS.load(Relaxed) {
                crate::ftp::READY => format!("{}: {address}", t("Anonymous FTP", "Anonymes FTP")),
                crate::ftp::WAITING => t("Waiting for Wi-Fi", "Warte auf WLAN").into(),
                crate::ftp::NO_STORAGE => t("Internal storage unavailable", "Interner Speicher nicht verfügbar").into(),
                crate::ftp::ERROR => t("FTP server failed; see log", "FTP-Server fehlgeschlagen; siehe Log").into(),
                _ => t("FTP is off", "FTP ist aus").into(),
            }));
            // Z78: Sicherung auf die SD-Karte
            v.push(Zeile::Titel(t("Backup on the SD card", "Sicherung auf der SD-Karte")));
            if !karte {
                v.push(Zeile::Text(ohne_karte().into()));
                let sucht = kern::datei::KARTE_SUCHT.load(Relaxed);
                v.push(Zeile::Knoepfe(vec![(KARTE_SUCHEN, if sucht { Art::Aus } else { Art::Haupt }, if sucht { t("Searching...", "Suche...") } else { t("Look for the card", "Karte suchen") }.into())]));
                return v;
            }
            let i = crate::sicherung::info();
            v.push(Zeile::Text(match &i {
                Some(i) => sicherung_text(i),
                None => t("No backup yet. Holds settings, appointments, notes, your files and saved games, never the Wi-Fi password or the PIN.", "Noch keine Sicherung. Enthält Einstellungen, Termine, Notizen, eigene Dateien und Spielstände, nie WLAN-Passwort oder PIN.").into(),
            }));
            let zurueck = if z.zurueck_frage.is_some() {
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
            v.push(Zeile::Text(t("Updates come from the project page on GitHub and are checked before they are installed.", "Updates kommen von der Projektseite auf GitHub und werden vor dem Installieren geprüft.").into()));
            // Stand: erst suchen, dann laden mit Balken
            if let (Some(p), Some(f)) = (z.update_laedt, &z.update) {
                v.push(Zeile::Balken { name: t("Downloading", "Wird geladen"), text: format!("{}, {p} %", nummer(&f.version)), belegt: Some(p as i32 * 10) });
            } else if !z.update_text.is_empty() {
                v.push(Zeile::Stand(z.update_text.replace("...", "…"), z.update_gut));
            }
            // (während der Arbeit nimmt die Seite nur „Abbrechen“ an)
            let frei = geht && !z.update_arbeitet;
            let mut k = vec![(UPDATE_SUCHEN, if frei && !z.update_fertig { Art::Normal } else { Art::Aus }, t("Check for updates", "Nach Updates suchen").to_string())];
            if let Some(f) = &z.update {
                let text = if z.update_fertig {
                    t("Restart now", "Jetzt neu starten").to_string()
                } else if kern::sprache::aktuell() == Sprache::Deutsch { format!("{} installieren", nummer(&f.version)) } else { format!("Install {}", nummer(&f.version)) };
                k.push(match z.update_laedt {
                    Some(_) => (UPDATE_INSTALLIEREN, Art::Normal, t("Cancel", "Abbrechen").to_string()),
                    None => (UPDATE_INSTALLIEREN, if frei { Art::Haupt } else { Art::Aus }, text),
                });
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
            v.push(Zeile::Titel(t("Factory settings", "Werkszustand")));
            v.push(Zeile::Text(t("Deletes settings, notes, appointments, pictures, saved games, Wi-Fi passwords and the PIN. The SD card stays as it is.", "Löscht Einstellungen, Notizen, Termine, Bilder, Spielstände, WLAN-Passwörter und PIN. Die SD-Karte bleibt, wie sie ist.").into()));
            v.push(Zeile::Knoepfe(vec![(WERKSZUSTAND, Art::Gefahr, t("Erase this device", "Gerät zurücksetzen").into())]));
        }
    }
    v
}

/// „v1.5“ (so heisst die Freigabe) wie die eigene Version: „1.5“.
fn nummer(version: &str) -> &str {
    version.trim_start_matches('v')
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
        v.push(Zeile::Text(format!("{} {}", t("Own picture:", "Eigenes Bild:"), bild_ort(pfad))));
    }
    v.push(Zeile::Titel(t("Widgets on the desktop", "Widgets auf dem Desktop")));
    let bits = crate::widgets::AN.load(Relaxed);
    for (i, k) in crate::widgets::angeboten() {
        v.push(Zeile::Schalter { id: WIDGET + i as u32, name: k.name(), an: bits & k.bit() != 0 });
    }
    if stil != thema::OLDSCHOOL {
        v.push(Zeile::Text(t("What does not fit goes behind a widget of the same size: swipe up on it to see the next one.", "Was nicht mehr passt, liegt hinter einem gleich grossen Widget: darauf nach oben wischen zeigt das nächste.").into()));
    }
    let ort = konfig::wetter_ort().map_or_else(|| t("Not chosen", "Nicht gewählt").to_string(), |o| o.name);
    v.push(Zeile::Wert { id: WETTER_ORT, name: t("Place for the weather", "Ort für das Wetter"), wert: ort });
}

/// „Dauerhaft anzeigen“: 0 aus, 1 Uhr, 2 Fotos.
fn dauerhaft(m: u8) -> usize {
    use crate::sperre::*;
    if m & (SPERRE_AN | ALWAYS_ON) != SPERRE_AN | ALWAYS_ON { 0 } else { 1 + usize::from(m & FOTOS != 0) }
}

/// Was nach der Zeit ohne Berührung kommt: Bei „Dauerhaft anzeigen“ geht der
/// Bildschirm nicht aus.
fn aus_name(stufe: usize) -> &'static str {
    [t("Screen off after", "Bildschirm aus nach"), t("Show clock after", "Uhr zeigen nach"), t("Show photos after", "Fotos zeigen nach")][stufe]
}

/// Seite „Sperre & Energie“ (Z67: Zeiten wie bei Windows – erst sperren,
/// später Licht aus bzw. Always-on, dann Ruhezustand; alles ohne Berührung).
fn energie(v: &mut Vec<Zeile>) {
    let m = crate::sperre::MODUS.load(Relaxed);
    let sperre = m & crate::sperre::SPERRE_AN != 0;
    let kurz = |s: u32, null: &str| if s == 0 { null.to_string() } else { dauer(s) };
    let nach = crate::sperre::SPERREN_NACH.load(Relaxed);
    let gewaehlt = if sperre { konfig::SPERREN_WAHL.iter().position(|&s| s == nach && s != 0) } else { Some(0) };
    v.push(Zeile::Wahl { id: SPERREN, name: t("Lock after", "Sperren nach"), texte: konfig::SPERREN_WAHL.iter().map(|&s| kurz(s, t("Never", "Nie"))).collect(), gewaehlt, aktiv: true });
    let stufe = dauerhaft(m);
    v.push(Zeile::Wahl { id: ALWAYS_ON, name: t("Always-on display", "Dauerhaft anzeigen"), texte: vec![t("Off", "Aus").into(), t("Clock", "Uhr").into(), t("Photos", "Fotos").into()], gewaehlt: Some(stufe), aktiv: true });
    let aus = konfig::BILDSCHIRM_AUS.load(Relaxed);
    v.push(Zeile::Wahl { id: AUS, name: aus_name(stufe), texte: konfig::AUS_WAHL.iter().map(|&s| kurz(s, t("Never", "Nie"))).collect(), gewaehlt: konfig::AUS_WAHL.iter().position(|&s| s == aus), aktiv: true });
    // mit Always-on gibt es keinen Ruhezustand
    let ruhe = konfig::RUHE_NACH.load(Relaxed);
    v.push(Zeile::Wahl { id: RUHE, name: t("Sleep after", "Ruhezustand nach"), texte: konfig::RUHE_WAHL.iter().map(|&s| kurz(s, t("Never", "Nie"))).collect(), gewaehlt: konfig::RUHE_WAHL.iter().position(|&s| s == ruhe), aktiv: stufe == 0 });
    if stufe != 0 {
        v.push(Zeile::Text(t("The device does not sleep while the always-on display is on.", "Solange „Dauerhaft anzeigen“ an ist, geht das Gerät nicht in den Ruhezustand.").into()));
    }
    let pin = crate::sperre::PIN.load(Relaxed) != 0;
    let mut k = vec![(PIN, Art::Normal, if pin { t("Remove PIN", "PIN entfernen") } else { t("Set a PIN", "PIN festlegen") }.to_string())];
    if pin {
        k.push((PIN_AENDERN, Art::Normal, t("Change PIN", "PIN ändern").into()));
    }
    k.push((JETZT_SPERREN, Art::Normal, t("Lock now", "Jetzt sperren").into()));
    v.push(Zeile::Knoepfe(k));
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
    /// … für dieses Design
    motive_dunkel: bool,
    /// der jetzige Hintergrund (Vorschau der Stile), mit dem Stand, für den
    /// er gilt: den ganzen Desktop dafür zu lesen kostet am Gerät mehr als
    /// die halbe Seite, darum bleibt er
    grund: Option<(Grundstand, kern::grafik::Puffer)>,
    /// Z95: Symbole der Vorschau, je Satz drei, mit dem Aussehen, für das sie
    /// gelten: sie bei jedem Rollschritt neu auszupacken kostete am Board so
    /// viel wie alles Zeichnen
    symbole: core::cell::RefCell<Vec<(u8, u32, [kolibri::dekoder::Rgba; 3])>>,
}

const KB: i32 = 128;
const KH: i32 = 72;

/// Hintergrund und Design, für die ein Vorschaubild gilt.
type Grundstand = (u32, bool);

fn grundstand(dunkel: bool) -> Grundstand {
    (kern::glas::DESKTOP_STAND.load(Relaxed), dunkel)
}

impl Kleinbilder {
    pub(crate) fn neu() -> Kleinbilder {
        Kleinbilder { motive: Vec::new(), motive_dunkel: false, grund: None, symbole: Default::default() }
    }
    pub(crate) fn leer(&self) -> bool {
        self.grund.is_none()
    }
    /// Nur den jetzigen Hintergrund (Grund der Stil-Vorschau): aus dem Bild
    /// des Desktops verkleinert, ohne etwas zu laden (die Ersteinrichtung
    /// hat dafür zu wenig Speicher).
    pub(crate) fn laden_erstes(&mut self, dunkel: bool) {
        if self.veraltet(dunkel) {
            // (den alten zuerst weg: Speicher)
            self.grund = None;
            let stand = grundstand(dunkel);
            self.grund = Some((stand, match kern::glas::desktop() {
                Some(k) => k.verkleinert(KB as usize, KH as usize),
                None => crate::shell::hintergrund_puffer(&Hintergrund::Verlauf(0), dunkel, KB, KH),
            }));
        }
    }
    fn veraltet(&self, dunkel: bool) -> bool {
        self.grund.as_ref().is_none_or(|g| g.0 != grundstand(dunkel))
    }
    /// Für die Seite „Personalisieren“: sofort der jetzige Hintergrund, die
    /// Motive (je ein JPEG) danach einzeln mit [`Self::naechstes`], wenn sie
    /// nicht schon da sind – die Seite steht so rund 0,3 s früher.
    fn laden(&mut self, dunkel: bool) {
        if self.motive_dunkel != dunkel {
            self.motive.clear();
        }
        self.laden_erstes(dunkel);
    }
    fn unvollstaendig(&self) -> bool {
        self.grund.is_some() && self.motive.len() < MOTIVE.len()
    }
    /// Das nächste Motiv verkleinern.
    fn naechstes(&mut self, dunkel: bool) {
        if self.motive_dunkel != dunkel {
            self.motive.clear();
            self.motive_dunkel = dunkel;
        }
        let i = self.motive.len();
        self.motive.push(crate::shell::hintergrund_puffer(&Hintergrund::Motiv(i), dunkel, KB, KH));
    }
    fn weg(&mut self) {
        *self = Kleinbilder { grund: self.grund.take(), ..Kleinbilder::neu() };
    }
    /// Symbole des Satzes `art` auspacken, wenn sie noch fehlen (vor dem
    /// Zeichnen: das belegt Speicher).
    fn symbole_bereit(&self, art: u8) {
        let stand = crate::leiste::aussehen_stand();
        let mut v = self.symbole.borrow_mut();
        v.retain(|s| s.1 == stand);
        if !v.iter().any(|s| s.0 == art) {
            v.push((art, stand, [0usize, 9, 65].map(|i| crate::symbole::holen_als(art, i, if thema::oldschool() { 40 } else { 32 }))));
        }
    }
}

/// Puffer mit runden Ecken einsetzen (im Stil „KolibriOS“ eckig).
pub(crate) fn z_bild_rund(z: &mut kern::grafik::Zeichner<'_>, p: &kern::grafik::Puffer, x: i32, y: i32, r: i32) {
    z.puffer_rund(p, x, y, if thema::oldschool() { 0 } else { r });
}

/// Farbkreis „automatisch“: alle Farben rundherum, innen die jetzige `c`.
fn z_farbrad(z: &mut kern::grafik::Zeichner<'_>, (cx, cy): (i32, i32), r: i32, c: u32) {
    // Achtel im Kreis (rechts, dann im Uhrzeigersinn), damit Nachbarn
    // zusammenpassen
    const RUND: [usize; 8] = [5, 6, 7, 1, 0, 2, 3, 4];
    let farben = RUND.map(|i| kern::grafik::zu565(thema::akzent_von(i)));
    z.geraet(|z, l| {
        let (cx, cy, r) = (l.x(cx), l.y(cy), l.l(r));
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
    });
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
fn zeile_zeichnen(z: &Zustand, k: &Kleinbilder, zeile: &Zeile, y: i32, letzte: bool, teil: &ui::Teil) {
    let f = ui::farben();
    let sicht = teil.sicht;
    let (X, B) = mass();
    let gleitet = |id: u32, ruht: i32| z.gleitet.filter(|g| g.0 == id).map_or(ruht * 1000, |g| g.1);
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
        Zeile::Stand(s, gut) => {
            let zeilen = glatt::umbrechen(Schrift::Text, s, B - STAND_TEXT);
            sys::malen(|m| {
                let (was, farbe) = if *gut { (Zeichen::Info, thema::akzent_text()) } else { (Zeichen::Warnung, f.orange) };
                ui::z_zeichen(m, X + 10, y + 17, 20, was, farbe);
                for (i, s) in zeilen.iter().enumerate() {
                    ui::z_text(m, X + STAND_TEXT, y + 17 + i as i32 * 20, B, Schrift::Text, s, f.text);
                }
            });
        }
        Zeile::Wert { id, name, wert } => ui::wert_zeile_in(*id, (X, y, B, 46), name, wert, !letzte, sicht),
        Zeile::Schalter { id, name, an } => ui::schalter_zeile_in(*id, (X, y, B, 46), name, gleitet(*id, i32::from(*an)), !letzte, sicht),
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
            let stelle = z.stelle.unwrap_or(i32::from(wert - min) * 1000 / i32::from(max - min));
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
            // wie die Überschrift über Kacheln: Name, darunter die Wahl
            let (stil, farbe) = if thema::oldschool() { (Schrift::Text, f.text) } else { (Schrift::KleinFett, f.text2) };
            ui::text(X, y + 15, B, stil, name, if *aktiv { farbe } else { f.text3 });
            let t: Vec<&str> = texte.iter().map(String::as_str).collect();
            let l = if thema::oldschool() { (X, y + 30, B, 40) } else { (X, y + 28, B, ui::REITER_H) };
            ui::reiter_in(*id, l, &t, gewaehlt.map(|i| gleitet(*id, i as i32)), *aktiv, sicht);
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
        Zeile::Kacheln { spalten, hoch, kacheln } => kacheln_zeichnen(k, (X, B), *spalten, *hoch, kacheln, y, teil),
        Zeile::Knoepfe(v) => {
            let b = (B - (v.len() as i32 - 1) * 10) / v.len().max(1) as i32;
            // ein Knopf allein wirkt über die ganze Breite zu wuchtig: so
            // breit wie einer von zweien
            let b = if v.len() == 1 { b.min(if thema::oldschool() { 220 } else { (B - 10) / 2 }) } else { b };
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
            // ohne Speicher gibt es nichts zu füllen: kein leerer Balken
            if let Some(b) = belegt {
                ui::z_balken(m, f, (X, y + 28, B, 10), *b);
            }
        })
        .unwrap_or(()),
        Zeile::Geraet => {
            // Bildschirm im Kleinen
            let mut bild = z.klein.borrow_mut();
            let k = kern::glas::desktop();
            if bild.as_ref().map(|b| b.0) != k.as_ref().map(|k| k.stand()) {
                *bild = k.map(|k| geraet_bild(&k));
            }
            sys::malen(|m| {
                m.rund(X, y + 4, 106, 64, kern::grafik::Ecken::rund(if thema::oldschool() { 0 } else { 9 }), 0x10151F);
                if let Some((_, p)) = &*bild {
                    m.puffer_rund(p, X + 5, y + 9, 0);
                }
                ui::z_text(m, X + 124, y + 26, B - 130, Schrift::Gross, NAME, f.text);
                ui::z_text(m, X + 124, y + 50, B - 130, Schrift::Klein, &format!("Version {VERSION}"), f.text2);
            });
        }
        Zeile::Leer { was, titel, satz } => {
            crate::netzwerk::leerzustand((X, y, B, sicht_hoehe() - 16), *was, titel, satz, false);
        }
        Zeile::Akku(p) => sys::malen(|m| {
            let (bx, by) = (X, y + 14);
            ui::z_schleier(m, (bx, by, 124, 60), 16, f.bahn);
            ui::z_schleier(m, (bx + 127, by + 20, 7, 20), 3, f.bahn);
            let b = (112 * i32::from(*p) / 100).max(12);
            ui::z_schleier(m, (bx + 6, by + 6, b, 48), 11, (if *p < 20 { f.rot } else { thema::GRUEN_FLAECHE }, 256));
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
        Zeile::Wlan(_) => crate::wlan::zeichnen(&z.wlan, (X, y, B), teil, WLAN_ZEILEN, WLAN),
    }
}

/// Der Schreibtisch im Kleinen ([`Zeile::Geraet`]) und zu welchem Stand er
/// gehört. Ihn zu rechnen dauert am Waveshare 67 ms.
static GERAET: std::sync::Mutex<Option<(u32, kern::grafik::Puffer)>> = std::sync::Mutex::new(None);

/// Das Bild von `k` für [`Zeile::Geraet`]: das vorbereitete, sonst ein neues.
fn geraet_bild(k: &kern::glas::Kulisse) -> (u32, kern::grafik::Puffer) {
    crate::shell::sperre_vorbereiten(&GERAET);
    // (nur mit Platz für die Kopie: Wer mit der Sperre in der Hand an „Speicher
    // voll“ endet, gibt sie nie mehr her)
    let passt = kern::sys::programm_passt_am_stueck(2 * kern::mass::display().anzahl(96, 54).unwrap_or(0) + 4096);
    let da = passt.then(|| kern::geschuetzt(|| GERAET.lock().unwrap_or_else(|e| e.into_inner()).as_ref().filter(|b| b.0 == k.stand()).cloned()));
    da.flatten().unwrap_or_else(|| (k.stand(), k.verkleinert(96, 54)))
}

/// Wie [`crate::glassymbole::kacheln_ruecken`] für dieses Bild.
pub(crate) fn geraet_ruecken() -> bool {
    kern::kern_abschnitt(|| GERAET.try_lock().is_ok_and(|mut b| b.as_mut().is_some_and(|b| kern::aus_dem_weg(&mut b.1.px))))
}

/// In Ruhe von der Taskleiste gerufen: das nächste Mal öffnen sich die
/// Einstellungen ohne diese Wartezeit.
pub(crate) fn geraet_vorbereiten() {
    let Some(k) = kern::glas::desktop() else { return };
    let b = geraet_bild(&k);
    if kern::sys::system_belegung_moeglich(2 * b.1.px.len()) {
        kern::kern_abschnitt(|| *GERAET.lock().unwrap_or_else(|e| e.into_inner()) = Some(b.clone()));
    }
}

/// Tag, Monat, Jahr, Stunde, Minute: je eine Spalte mit Pfeilen nach oben
/// (`plus` + i) und unten (`minus` + i).
pub(crate) fn uhr_zeichnen((x0, y, b0): (i32, i32, i32), w: &[i64; FELDER], plus: u32, minus: u32, sicht: Lage) {
    let f = ui::farben();
    let namen = [t("Day", "Tag"), t("Month", "Monat"), t("Year", "Jahr"), t("Hour", "Stunde"), t("Minute", "Minute")];
    for (i, name) in namen.iter().enumerate() {
        let wert = if i == 2 { format!("{}", w[i]) } else { format!("{:02}", w[i]) };
        if thema::oldschool() {
            let b = b0 / FELDER as i32;
            let x = x0 + b * i as i32;
            // früher: Name, darunter + und − als Knöpfe
            sys::malen(|m| {
                ui::z_mitte(m, x, y + 8, b, Schrift::Text, name, f.text2);
                ui::z_mitte(m, x, y + 74, b, Schrift::Text, &wert, f.text);
            });
            ui::knopf(plus + i as u32, (x + 3, y + 20, b - 6, 42), Art::Normal, "+");
            ui::knopf(minus + i as u32, (x + 3, y + 86, b - 6, 42), Art::Normal, "-");
            continue;
        }
        // von Rand zu Rand, 6 Punkte dazwischen
        let schritt = (b0 + 6) / FELDER as i32;
        let (x, b) = (x0 + schritt * i as i32, schritt - 6);
        sys::malen(|m| {
            ui::z_schleier(m, (x, y + 2, b, 122), 16, f.fuellung);
            ui::z_zeichen(m, x + b / 2, y + 20, 20, Zeichen::Hoch, f.text2);
            ui::z_mitte(m, x, y + 54, b, Schrift::Gross, &wert, f.text);
            ui::z_mitte(m, x, y + 77, b, Schrift::Klein, name, f.text2);
            ui::z_zeichen(m, x + b / 2, y + 106, 20, Zeichen::Runter, f.text2);
        });
        ui::ziel_in(plus + i as u32, (x, y + 2, b, 44), sicht);
        ui::ziel_in(minus + i as u32, (x, y + 84, b, 40), sicht);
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
    teil: &ui::Teil,
) {
    let f = ui::farben();
    let bb = (b0 - (spalten - 1) * 10) / spalten;
    let kulisse = kern::glas::desktop();
    for (i, (id, name, bild, an)) in kacheln.iter().enumerate() {
        let (x, ky) = (x0 + i as i32 % spalten * (bb + 10), y + i as i32 / spalten * (hoch + 8));
        // (der Rahmen der gewählten steht etwas über)
        if !teil.zeigt(ky - 2, hoch + 2) {
            continue;
        }
        // die Bilder reichen von Rand zu Rand wie alles andere auf der Seite,
        // alle gleich hoch wie die Motive
        let alt = thema::oldschool();
        let bild_h = hoch - if alt { 24 } else { 26 };
        let (bx, by) = (if alt || spalten < 2 { x + (bb - KB) / 2 } else { x0 + i as i32 % spalten * (b0 - KB) / (spalten - 1) }, ky + 2);
        let x = if alt { x } else { bx - (bb - KB) / 2 };
        if let Kachelbild::Symbole(a) = bild {
            k.symbole_bereit(*a);
        }
        let symbole = k.symbole.borrow();
        sys::malen(|m| {
            let l = (bx, by, KB, bild_h - 2);
            if *an && alt {
                ui::z_schleier(m, (bx - 4, by - 4, KB + 8, bild_h + 6), 16, (thema::akzent(), 256));
            } else if *an {
                m.ring((bx - 4, by - 4, KB + 8, bild_h + 6), 16, 2, thema::akzent());
            }
            match bild {
                Kachelbild::Motiv(n) => {
                    if let Some(p) = k.motive.get(*n) {
                        z_bild_rund(m, p, bx, by, 12);
                    }
                }
                Kachelbild::Verlauf(n) => {
                    let v = VERLAEUFE[*n];
                    if alt {
                        m.rund_mit(bx, by, KB, bild_h - 2, kern::grafik::Ecken::rund(0), 32, &|j| kern::grafik::zu565(thema::misch(v.2, v.3, j * 256 / KH)));
                    } else {
                        m.verlauf(l, 12, v.2, v.3);
                    }
                }
                Kachelbild::Stil(s) => {
                    if let Some((_, p)) = k.grund.as_ref() {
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
                    // 32 Punkte: so gross sind die klassischen Symbole, sie
                    // bleiben scharf, und die Platten der neuen berühren sich nicht
                    let g = if alt { 36 } else { 32 };
                    for (n, s) in symbole.iter().filter(|s| s.0 == *a).flat_map(|s| &s.2).enumerate() {
                        crate::symbole::zeichnen_als(
                            *a,
                            m,
                            s,
                            bx + 24 + n as i32 * 40,
                            by + (bild_h - 2) / 2,
                            g,
                            kulisse.as_deref(),
                            schirm,
                            true,
                        );
                    }
                }
                Kachelbild::Uhr(n) => {
                    // Sperrbild angedeutet: dunkles Blau, zehn nach zehn
                    m.verlauf(l, 12, 0x3D5A9C, 0x182850);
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
        teil.ziel(*id, (x, ky, bb, hoch));
    }
}

/// Wird die SD-Karte gerade gesucht, und ist eine da?
fn kartenstand() -> (bool, bool) {
    (kern::datei::KARTE_SUCHT.load(Relaxed), crate::sicherung::karte_da())
}

fn zeichnen(z: &mut Zustand, k: &Kleinbilder) {
    z.karte = kartenstand();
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
    sys::neuzeichnen(1);
    let (sw, sh) = bildschirm();
    sys::fenster((sw - 1) as u32, (sh - LEISTE_H - 1) as u32, 0x33 << 24 | 0xF0F0F0, 0, Some(titel));
    sys::titel(titel);
    // (erst jetzt: Wie viel auf der Karte frei ist, weiss sie erst nach rund
    // 80 ms, und so lange steht das leere Fenster schon da)
    z.zeilen = Rc::new(aufbau(z));
    ui::seite();
    if alt {
        crate::alt::seiten::kopf(z.seite);
    } else {
        let mut lauf = z.leiste;
        mit_leiste(z, |l| l.zeichnen(&mut lauf));
        z.leiste = lauf;
    }
    let meldung = meldung(z);
    mit_seite(z, k, |r, lauf, malen| r.zeichnen(lauf, malen));
    if let Some((text, gut)) = meldung {
        let (x0, b0) = mass();
        ui::meldung((x0, hoehe_seite() - 36, b0, 32), &text, gut);
    }
    if z.zonen {
        // („Zurück“ steht über der Liste, und die öffnet weiter unten)
        sys::zurueck_setzen(ZONE);
    }
    sys::neuzeichnen(2);
}

/// Seitenleiste mit den Namen der Seiten.
fn mit_leiste<R>(z: &Zustand, f: impl FnOnce(&ui::Rollleiste<'_>) -> R) -> R {
    let namen: Vec<_> = SEITEN.iter().map(|s| ui::Seite { was: s.4, name: t(s.2, s.3) }).collect();
    f(&ui::Rollleiste { l: leiste(), eintraege: &namen, gewaehlt: stelle(z.seite), basis: SEITE })
}

/// Die Zeilen der Seite als Rollfläche. Eine Meldung unten nimmt ihr Platz
/// weg, statt die letzten Zeilen zu verdecken.
fn mit_seite<R>(z: &mut Zustand, k: &Kleinbilder, f: impl FnOnce(&ui::Rollbild<'_>, &mut Bildlauf, &mut dyn FnMut(&ui::Teil)) -> R) -> R {
    let zeilen = z.zeilen.clone();
    let (x0, b0) = mass();
    let (x, y, w, h) = sicht_lage();
    let h = h - if meldung(z).is_some() { 38 } else { 0 };
    let mut grenzen = Vec::with_capacity(zeilen.len());
    let mut c = 0;
    for zeile in zeilen.iter() {
        zeile.grenzen(c, &mut grenzen);
        c += zeile.hoehe();
    }
    let r = ui::Rollbild::neu((x, y, w, h), c + 6).nr(0, stelle(z.seite) as u32).grenzen(grenzen).leiste((x0 + b0 + 6, y + 6, 3, h - 12), 0);
    let mut lauf = z.lauf;
    let e = f(&r, &mut lauf, &mut |teil| zeilen_zeichnen(z, k, &zeilen, teil));
    z.lauf = lauf;
    // Der Regler ist immer die erste Zeile
    let regler = zeilen.first().filter(|r| matches!(r, Zeile::Regler { .. }) && lauf.oben < r.hoehe());
    sys::zeichenflaeche_setzen(regler.map(|_| regler_flaeche(y - lauf.oben)));
    e
}

fn zeilen_zeichnen(z: &Zustand, k: &Kleinbilder, zeilen: &[Zeile], teil: &ui::Teil) {
    let mut c = 0;
    for (i, zeile) in zeilen.iter().enumerate() {
        let h = zeile.hoehe();
        if teil.trifft(c - 2, h + 2) {
            // Linie nur zwischen gewöhnlichen Zeilen
            let folgt = |z: &Zeile| matches!(z, Zeile::Wert { .. } | Zeile::Schalter { .. } | Zeile::Haken { .. } | Zeile::Regler { .. });
            let letzte = !zeilen.get(i + 1).is_some_and(folgt);
            zeile_zeichnen(z, k, zeile, teil.y(c), letzte, teil);
        }
        c += h;
    }
}

/// Meldung unten, wenn es eine gibt (und ob sie eine gute ist).
fn meldung(z: &Zustand) -> Option<(String, bool)> {
    let (text, gut) = match &z.wlan {
        w if z.seite == Seite::Wlan && z.meldung.is_empty() => (&w.meldung, w.meldung_ok || w.meldung.ends_with("...")),
        _ => (&z.meldung, z.meldung_gut),
    };
    (!text.is_empty()).then(|| (text.clone(), gut))
}

/// Regler unter dem Finger: gleich anwenden, erst beim Loslassen speichern.
fn regler_ziehen(z: &mut Zustand, k: &Kleinbilder, fx: i32) -> u8 {
    let (min, max) = if z.seite == Seite::Anzeige { (1, 10) } else { (0, 10) };
    let (x, _, w, _) = regler_flaeche(0);
    let stelle = ui::regler_stelle(x, w, fx);
    let v = (min + (stelle * (max - min) + 500) / 1000) as u8;
    let ziel = if z.seite == Seite::Anzeige { &konfig::HELLIGKEIT } else { &konfig::LAUTSTAERKE };
    let neu = ziel.swap(v, Relaxed) != v;
    if thema::oldschool() {
        if neu {
            zeichnen(z, k);
        }
        return v;
    }
    if neu {
        z.zeilen = Rc::new(aufbau(z));
    }
    // (der Griff folgt dem Finger, der Wert geht von Stufe zu Stufe)
    let vorher = z.stelle.replace(stelle);
    if neu || vorher != Some(stelle) {
        regler_neu(z, k, vorher.filter(|_| !neu));
    }
    v
}

/// Nur den Regler von der Stellung `vorher` weiter; None: die ganze Zeile.
fn regler_neu(z: &mut Zustand, k: &Kleinbilder, vorher: Option<i32>) {
    let (x, y, w, h) = regler_flaeche(0);
    let hoehe = z.zeilen[0].hoehe();
    let teil = vorher.zip(z.stelle).map(|(a, b)| ui::regler_teil(x, w, a, b));
    match teil {
        Some(_) => stueck_neu(z, k, (y, y + h), teil),
        None => stueck_neu(z, k, (0, hoehe), None),
    }
}

/// Die Seite von `von` bis `bis` neu, davon nur `teil` (x, Breite) oder alles.
#[inline(never)]
fn stueck_neu(z: &mut Zustand, k: &Kleinbilder, von_bis: (i32, i32), teil: Option<(i32, i32)>) {
    mit_seite(z, k, |r, lauf, malen| match teil {
        Some(teil) => r.erneuern_teil(lauf, von_bis, teil, malen),
        None => r.erneuern(lauf, von_bis, malen),
    });
}

/// Losgelassen: auf die Stufe, die jetzt gilt.
fn regler_los(z: &mut Zustand, k: &Kleinbilder) {
    let (Some(von), Some(&Zeile::Regler { wert, min, max, .. })) = (z.stelle, z.zeilen.first()) else { return };
    let nach = i32::from(wert - min) * 1000 / i32::from(max - min);
    ui::einrasten(von, nach, &mut |s| {
        let vorher = z.stelle.replace(s);
        regler_neu(z, k, vorher);
    });
    z.stelle = None;
}

/// Schalter oder Wahl angetippt: Erst gleitet die Zeile auf ihren neuen Stand,
/// dann gilt er (Speichern und neu zeichnen brauchen am Board länger).
fn gleiten(z: &mut Zustand, k: &Kleinbilder, id: u32) {
    let zeilen = z.zeilen.clone();
    let mut c = 0;
    for zeile in zeilen.iter().filter(|_| !thema::oldschool()) {
        let weg = match zeile {
            Zeile::Schalter { id: i, an, .. } if *i == id => Some((id, i32::from(*an), i32::from(!an), (0, 46))),
            Zeile::Wahl { id: i, texte, gewaehlt: Some(g), .. } if (*i..*i + texte.len() as u32).contains(&id) => Some((*i, *g as i32, (id - i) as i32, (26, 74))),
            _ => None,
        };
        if let Some((i, von, nach, (a, b))) = weg {
            ui::einrasten(von * 1000, nach * 1000, &mut |s| {
                z.gleitet = Some((i, s));
                stueck_neu(z, k, (c + a, c + b), None);
            });
            z.gleitet = None;
        }
        c += zeile.hoehe();
    }
}

/// Das eben geladene Vorschaubild zeigen.
fn motiv_erneuern(z: &mut Zustand, k: &Kleinbilder) {
    let neu = k.motive.len().saturating_sub(1);
    let zeilen = z.zeilen.clone();
    let mut c = 0;
    for zeile in zeilen.iter() {
        if let Zeile::Kacheln { spalten, hoch, kacheln } = zeile
            && let Some(i) = kacheln.iter().position(|a| matches!(a.2, Kachelbild::Motiv(n) if n == neu))
        {
            let ab = c + i as i32 / spalten * (hoch + 8);
            stueck_neu(z, k, (ab, ab + hoch), None);
        }
        c += zeile.hoehe();
    }
}

/// Liegt auf der Seite ein Finger, der gleich rollen könnte?
fn seite_gefasst(z: &mut Zustand, k: &Kleinbilder) -> bool {
    mit_seite(z, k, |r, _, _| r.gefasst())
}

/// Zwischenstand der WLAN-Liste zeichnen (Suchen, Verbinden).
fn wlan_neu(z: &mut Zustand, k: &Kleinbilder, l: &crate::wlan::Liste) {
    let alt = core::mem::replace(&mut z.wlan, l.clone());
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
    if ok { String::new() } else { crate::dateimanager::ungespeichert().to_string() }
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
    crate::shell::starten_mit("einstellungen", name)
}

/// Seite wechseln: von vorn, mit dem Eintrag der Leiste im Bild.
fn seite_oeffnen(z: &mut Zustand, k: &mut Kleinbilder, s: Seite) {
    z.seite = s;
    z.zonen = false;
    z.lauf = Bildlauf::default();
    let n = SEITEN.len() as i32;
    z.leiste.zeigen_frei(stelle(s) as i32, ui::SEITE_ZEILE, n * ui::SEITE_ZEILE + 10, leiste().3);
    match s {
        Seite::Zeit => (z.zeit, z.zeit_geaendert) = (ortszeit_felder(), false),
        Seite::Stil => k.laden(ui::farben().dunkel),
        // vielleicht steckt inzwischen eine Karte
        Seite::Speicher => kern::datei::karte_suchen(),
        // (beim ersten Mal tut es die Suche)
        Seite::Wlan if z.wlan.gesucht => kern::wlan::jetzt_versuchen(),
        _ => {}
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

/// Ein Update ist installiert und wartet auf den Neustart, auch wenn das
/// Fenster inzwischen zu war.
static UPDATE_BEREIT: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

fn installiert_text() -> String {
    t("Installed. It starts with the next restart.", "Installiert. Gilt ab dem nächsten Neustart.").to_string()
}

/// Ist die Suche nach Updates fertig? Dann steht das Ergebnis im Zustand.
fn update_abholen(z: &mut Zustand) -> bool {
    let Some(r) = z.sucht.as_ref().and_then(Nebenher::fertig) else { return false };
    z.sucht = None;
    (z.update_gut, z.update_arbeitet) = (r.is_ok(), false);
    z.update_text = match r {
        Ok(Some(f)) => {
            let s = format!("{} {}", t("New version available:", "Neue Version verfügbar:"), nummer(&f.version));
            z.update = Some(f);
            s
        }
        Ok(None) => t("ESP32-OS is up to date.", "ESP32-OS ist aktuell.").to_string(),
        Err(e) => e,
    };
    sys::debug_text(&format!("Update: {}\n", z.update_text));
    true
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
        // (ohne Sperre gilt die PIN nicht mehr: Das darf nur, wer sie kennt)
        let s = konfig::SPERREN_WAHL[i];
        if s != 0 || crate::sperre::MODUS.load(Relaxed) & crate::sperre::SPERRE_AN == 0 || crate::sperre::pin_pruefen() {
            z.meldung = gespeichert(konfig::sperren_nach_setzen(s));
        }
    } else if let Some(i) = in_reihe(AUS, konfig::AUS_WAHL.len()) {
        z.meldung = gespeichert(konfig::bildschirm_aus_setzen(konfig::AUS_WAHL[i]));
    } else if let Some(i) = in_reihe(RUHE, konfig::RUHE_WAHL.len()) {
        z.meldung = gespeichert(konfig::ruhe_nach_setzen(konfig::RUHE_WAHL[i]));
    } else if let Some(i) = in_reihe(ALWAYS_ON, 3) {
        always_on(z, i);
    } else if let Some(i) = in_reihe(WECKTON, crate::toene::NAMEN.len()) {
        z.meldung = gespeichert(konfig::weckton_setzen(i as u8));
    } else if let Some(i) = in_reihe(TON, 4) {
        z.meldung = gespeichert(konfig::ton_umschalten(i));
    } else if let Some(i) = in_reihe(LAYOUT, 2) {
        z.meldung = gespeichert(konfig::layout_setzen([crate::tastatur::Layout::Ch, crate::tastatur::Layout::Us][i]));
    } else if let Some(i) = in_reihe(FELD_PLUS, FELDER) {
        feld_aendern(&mut z.zeit, i, 1);
        z.zeit_geaendert = true;
    } else if let Some(i) = in_reihe(FELD_MINUS, FELDER) {
        feld_aendern(&mut z.zeit, i, -1);
        z.zeit_geaendert = true;
    } else if id == ZONE && thema::oldschool() {
        // (ein Knopf, der weiterschaltet)
        z.meldung = gespeichert(crate::zonen::setzen((crate::zonen::gewaehlt() + 1) % crate::zonen::ZONEN.len()));
        z.zeit = ortszeit_felder();
    } else if id == ZONE {
        z.zonen = !z.zonen;
        z.lauf = Bildlauf::default();
        if z.zonen {
            // die gewählte in der Mitte
            let bis: i32 = aufbau(z).iter().take(crate::zonen::gewaehlt() + 2).map(Zeile::hoehe).sum();
            z.lauf.oben = (bis - sicht_hoehe() / 2).max(0);
        }
    } else if let Some(i) = in_reihe(ZONE + 1, crate::zonen::ZONEN.len()) {
        z.meldung = gespeichert(crate::zonen::setzen(i));
        z.zeit = ortszeit_felder();
        z.zonen = false;
        z.lauf = Bildlauf::default();
    } else if let Some(i) = in_reihe(SPRACHE, 2) {
        z.meldung = gespeichert(konfig::sprache_setzen([Sprache::Englisch, Sprache::Deutsch][i]));
        // was auf den anderen Seiten steht, ist noch in der alten
        z.wlan.meldung.clear();
        z.update_text = if z.update_fertig { installiert_text() } else { String::new() };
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
        z.meldung = t("No pictures yet. Put photos into the folder “Fotos” on the SD card.", "Noch keine Bilder. Lege Fotos in den Ordner „Fotos“ der SD-Karte.").to_string();
        z.meldung_gut = true;
    }
}

/// Knöpfe ohne Reihe.
fn einzeln(z: &mut Zustand, k: &mut Kleinbilder, id: u32, frage: Option<u32>) {
    match id {
        UEBERNEHMEN => {
            // Die Taskleiste zeigt die neue Zeit beim nächsten Takt (0,5 s)
            let ok = konfig::uhr_setzen(felder_zu_utc(&z.zeit));
            z.meldung = gespeichert(ok);
            if ok {
                (z.zeit_geaendert, z.meldung_gut) = (false, true);
                z.meldung = format!("{} {:02}:{:02}", t("Clock set:", "Uhr gestellt:"), z.zeit[3], z.zeit[4]);
            }
        }
        NTP => {
            z.meldung = gespeichert(konfig::ntp_setzen(!kern::zeit::ntp_an()));
            (z.zeit, z.zeit_geaendert) = (ortszeit_felder(), false);
        }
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
            crate::shell::starten_mit("wetter", "ort");
        }
        PIN if !thema::oldschool() && crate::sperre::PIN.load(Relaxed) != 0 => {
            if crate::sperre::pin_pruefen() {
                let ok = konfig::pin_setzen(None);
                z.meldung = if ok { t("PIN removed", "PIN entfernt").into() } else { gespeichert(false) };
                z.meldung_gut = ok;
            }
        }
        PIN | PIN_AENDERN if !thema::oldschool() => {
            if crate::sperre::pin_pruefen()
                && let Some(p) = crate::sperre::pin_waehlen()
            {
                // PIN ohne Sperrbildschirm wäre wirkungslos: mit einschalten
                let m = crate::sperre::MODUS.load(Relaxed);
                let ok = konfig::pin_setzen(Some(&p)) && konfig::sperre_setzen(m | crate::sperre::SPERRE_AN);
                z.meldung = if ok { t("PIN set. Keep it safe: nobody can look it up.", "PIN gesetzt. Gut merken: Niemand kann sie nachsehen.").into() } else { gespeichert(false) };
                z.meldung_gut = ok;
            }
        }
        PIN if crate::sperre::PIN.load(Relaxed) != 0 => {
            if crate::sperre::pin_pruefen() {
                z.meldung = gespeichert(konfig::pin_setzen(None));
            }
        }
        PIN => {
            let frage = if thema::oldschool() { t("New PIN (4-8 digits)", "Neue PIN (4-8 Ziffern)") } else { t("New PIN (4–8 digits)", "Neue PIN (4–8 Ziffern)") };
            if let Some(p) = crate::dateimanager::name_dialog(frage, "") {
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
                // Platz für das Foto schaffen
                k.weg();
                z.meldung = t("Preparing the picture...", "Bild wird vorbereitet...").to_string();
                zeichnen(z, k);
                z.meldung = match crate::shell::hintergrund_waehlen(&p, &mut || ()) {
                    Ok(()) => gespeichert(true),
                    Err(f) if f.is_empty() => gespeichert(false),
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
        // (im Stil „KolibriOS“ sieht der Knopf auch dann normal aus)
        UPDATE_SUCHEN if kern::aktualisierung::vorhanden() && !z.update_arbeitet && !z.update_fertig => {
            z.update = None;
            z.update_text = t("Checking for updates...", "Suche nach Updates...").to_string();
            (z.update_gut, z.update_arbeitet) = (true, true);
            z.sucht = Some(Nebenher::neu(kern::abruf::STAPEL_TLS, || kern::aktualisierung::pruefen(VERSION)));
        }
        UPDATE_INSTALLIEREN if z.update_fertig => {
            if !crate::shell::neustart_sanft() {
                sys::debug_text("Update: Neustart wartet auf ein offenes Programm\n");
            }
        }
        WERKSZUSTAND => {
            let text = t(
                "Everything you saved on this device is deleted for good. A backup on the SD card stays.",
                "Alles, was auf diesem Gerät gespeichert ist, wird endgültig gelöscht. Eine Sicherung auf der SD-Karte bleibt.",
            );
            if crate::sperre::pin_pruefen() && crate::dateimanager::frage(t("Erase this device?", "Gerät zurücksetzen?"), text, t("Erase", "Löschen")) {
                crate::shell::werkszustand();
                z.meldung = t("That did not work. Nothing was deleted.", "Das ging nicht. Es wurde nichts gelöscht.").into();
            }
        }
        UPDATE_INSTALLIEREN => {
            if let Some(f) = z.update.clone() {
                let laden = t("Downloading", "Lade");
                z.update_arbeitet = true;
                let (mut halt, mut zu) = (false, false);
                let zeigen = |z: &mut Zustand, p: u32| {
                    z.update_text = format!("{laden} {}... {p} %", nummer(&f.version));
                    z.update_laedt = Some(p);
                    zeichnen(z, k);
                };
                zeigen(z, 0);
                // (der zweite Tipp eines Doppeltipps träfe schon „Abbrechen“)
                let ab = sys::zeitzaehler();
                while crate::doppeltipp(ab) {
                    match sys::pruefe_ereignis() {
                        1 => zeigen(z, 0),
                        3 if sys::knopf_id() >> 8 == 1 => sys::ende(),
                        _ => {}
                    }
                    sys::warten(2);
                }
                let r = kern::aktualisierung::installieren(&f, &mut |p| {
                    let e = sys::pruefe_ereignis();
                    match e {
                        2 => while sys::taste() & 0xFF != 1 {},
                        3 => {
                            let id = sys::knopf_id() >> 8;
                            zu |= id == 1;
                            halt |= zu || id == UPDATE_INSTALLIEREN;
                        }
                        6 => wischen(z, k),
                        _ => {}
                    }
                    // (die ganze Seite: nur alle 5 %)
                    if e == 1 || z.update_laedt.is_none_or(|v| v / 5 != p / 5) {
                        zeigen(z, p);
                    }
                    halt
                });
                let ok = r.is_ok();
                if zu && !ok {
                    sys::ende();
                }
                (z.update_gut, z.update_laedt) = (ok || halt, None);
                (z.update_arbeitet, z.update_fertig) = (false, ok);
                z.update_text = match r {
                    Ok(()) => installiert_text(),
                    Err(e) => e,
                };
                sys::debug_text(&format!("Update: {}\n", z.update_text));
                if ok {
                    UPDATE_BEREIT.store(true, Relaxed);
                    let _ = konfig::update_merken(&f.version);
                    // nicht jeder schaut dem Balken bis zum Ende zu
                    if !sys::fenster_liste().iter().any(|w| w.aktiv && Some(w.pid) == kern::eigene_pid()) {
                        crate::notify::erledigt(t("Update installed. Restart to use it", "Update installiert. Zum Benutzen neu starten"), "einstellungen system");
                    }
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
            z.gesichert = sys::zeitzaehler();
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
        ZURUECKHOLEN if frage.is_none_or(crate::doppeltipp) => {
            if crate::sicherung::info().is_some() {
                z.zurueck_frage = frage.or_else(|| Some(sys::zeitzaehler()));
                z.meldung = t("Replaces settings, appointments and saved games, then restarts.", "Ersetzt Einstellungen, Termine und Spielstände, dann Neustart.").to_string();
            } else {
                z.meldung = crate::sicherung::Fehler::KeineSicherung.text().to_string();
            }
        }
        ZURUECKHOLEN => {
            // Schliessende Programme sichern noch: Das darf die zurückgeholten
            // Dateien nicht wieder überschreiben
            if !crate::shell::bereit_zum_neustart(None) {
                z.zurueck_frage = frage;
                return;
            }
            z.meldung = t("Restoring...", "Hole zurück...").to_string();
            z.meldung_gut = true;
            zeichnen(z, k);
            match crate::sicherung::zurueckholen() {
                Ok((_, gescheitert)) => {
                    z.meldung = zurueck_text(gescheitert);
                    zeichnen(z, k);
                    crate::shell::neustart();
                }
                Err(f) => {
                    z.meldung = f.text().to_string();
                    z.meldung_gut = false;
                }
            }
        }
        KARTE_SUCHEN => {
            if !kern::datei::KARTE_SUCHT.load(Relaxed) {
                kern::datei::karte_suchen();
            }
        }
        FTP => {
            let enabled = !crate::ftp::ENABLED.load(Relaxed);
            if konfig::ftp_aktiv_setzen(enabled) {
                crate::ftp::ENABLED.store(enabled, Relaxed);
                z.meldung = if enabled {
                    t("FTP server enabled on port 21", "FTP-Server auf Port 21 eingeschaltet").into()
                } else {
                    t("FTP server disabled", "FTP-Server ausgeschaltet").into()
                };
                z.meldung_gut = true;
            } else {
                z.meldung = crate::dateimanager::ungespeichert().into();
                z.meldung_gut = false;
            }
        }
        AUTO_SICHERN => z.meldung = gespeichert(konfig::sicherung_automatisch_setzen(!crate::sicherung::AUTOMATISCH.load(Relaxed))),
        _ => {}
    }
}

/// Wischen: die Seite oder die Leiste, je nachdem, wo der Finger ist.
fn wischen(z: &mut Zustand, k: &Kleinbilder) {
    let alt = thema::oldschool();
    if alt && z.seite != Seite::Stil {
        return;
    }
    mit_seite(z, k, |r, lauf, malen| r.auftraege(lauf, malen));
    let mut leiste = z.leiste;
    if !alt {
        mit_leiste(z, |l| l.auftraege(&mut leiste));
    }
    let s = sys::rollen().1;
    if s != 0 && !alt && sys::wisch_x() < mass().0 - 8 {
        mit_leiste(z, |l| l.schieben(s, &mut leiste));
    } else {
        mit_seite(z, k, |r, lauf, malen| r.schieben(s, lauf, malen));
    }
    z.leiste = leiste;
}

/// Programm „einstellungen“ (Parameter: Seite, z. B. „language“).
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn programm() {
    WUNSCH.store(0, Relaxed);
    let bereit = UPDATE_BEREIT.load(Relaxed);
    let mut z = Zustand {
        seite: Seite::Start,
        lauf: Bildlauf::default(),
        zeilen: Rc::default(),
        leiste: Bildlauf::default(),
        zeit: ortszeit_felder(),
        zeit_geaendert: false,
        update_fertig: bereit,
        zonen: false,
        meldung: String::new(),
        meldung_gut: false,
        wlan: Default::default(),
        // (auf dem Knopf steht dann nur „Jetzt neu starten“)
        update: bereit.then(Default::default),
        update_text: if bereit { installiert_text() } else { String::new() },
        update_gut: true,
        update_laedt: None,
        update_arbeitet: false,
        sucht: None,
        zurueck_frage: None,
        gesichert: 0,
        klein: Default::default(),
        stelle: None,
        gleitet: None,
        karte: (false, false),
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
    // ein verkleinertes Motiv ist fertig, aber noch nicht gezeichnet
    let mut motiv_offen = false;
    let mut ruhig_seit = kern::zeit::nanos();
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
        let warten = match z.seite == Seite::Stil && (k.unvollstaendig() || motiv_offen) {
            true => 1,
            _ if z.wlan.wartet() || z.sucht.is_some() || z.seite == Seite::Speicher && kern::datei::KARTE_SUCHT.load(Relaxed) => 10,
            _ => 50,
        };
        // Z95: Die Suche läuft nebenher; das Ergebnis kommt an, auch wenn
        // inzwischen eine andere Seite offen ist
        if crate::wlan::suche_abholen(&mut z.wlan) && z.seite == Seite::Wlan {
            zeichnen(&mut z, &k);
        }
        if update_abholen(&mut z) && z.seite == Seite::System {
            zeichnen(&mut z, &k);
        }
        // Verbindungsaufbau, solange man die Seite sieht
        if z.seite == Seite::Wlan {
            let mut wl = core::mem::take(&mut z.wlan);
            let neu = crate::wlan::nachsehen(&mut wl, &mut |l| wlan_neu(&mut z, &k, l));
            z.wlan = wl;
            if neu {
                zeichnen(&mut z, &k);
            }
        } else {
            crate::wlan::verlassen(&mut z.wlan);
        }
        let ereignis = if zug.aktiv() { sys::warte_bild() } else { sys::warte_ereignis_max(warten) };
        if ereignis != 0 {
            ruhig_seit = kern::zeit::nanos();
        }
        match ereignis {
            // (unter dem Finger wartet es: Sonst bliebe die Seite beim ersten
            // Wischen stehen, bis das kleine Bild da ist)
            0 if z.seite == Seite::Stil && (k.unvollstaendig() || motiv_offen) => {
                if !motiv_offen && !seite_gefasst(&mut z, &k) {
                    k.naechstes(ui::farben().dunkel);
                    motiv_offen = true;
                }
                if motiv_offen && !seite_gefasst(&mut z, &k) {
                    motiv_erneuern(&mut z, &k);
                    motiv_offen = false;
                }
            }
            // in Ruhe, damit „Personalisieren“ gleich steht, wenn es kommt
            0 if !thema::oldschool() && k.veraltet(ui::farben().dunkel) => k.laden_erstes(ui::farben().dunkel),
            // … auch die Motive darin: Wer gleich nach dem Öffnen rollt, sah
            // sie eins nach dem andern erscheinen (K302)
            0 if kern::zeit::nanos().saturating_sub(ruhig_seit) > 500_000_000 && !kern::blaettern::in_bewegung() && !thema::oldschool() && k.unvollstaendig() => k.naechstes(ui::farben().dunkel),
            0 if z.seite == Seite::Wlan => {
                // Zustand (Verbindung, Signal) alle 0,5 s prüfen
                let neu = kern::wlan::zustand();
                if neu != wlan_zustand {
                    wlan_zustand = neu;
                    zeichnen(&mut z, &k);
                }
            }
            // (auch wenn die Suche fertig war, bevor es die Seite zeigte)
            0 if z.seite == Seite::Speicher && kartenstand() != z.karte => zeichnen(&mut z, &k),
            0 if z.seite == Seite::Zeit && zeitstand() != zeit_gezeigt => {
                zeit_gezeigt = zeitstand();
                if !z.zeit_geaendert {
                    z.zeit = ortszeit_felder();
                }
                zeichnen(&mut z, &k);
            }
            1 => {
                // Design umgeschaltet: Vorschaubilder passend dazu
                if z.seite == Seite::Stil && ui::farben().dunkel != bilder_dunkel {
                    k.laden(ui::farben().dunkel);
                } else if z.seite == Seite::Stil {
                    // anderer Hintergrund? dann nur die Vorschau der Stile
                    k.laden_erstes(ui::farben().dunkel);
                }
                bilder_dunkel = ui::farben().dunkel;
                zeichnen(&mut z, &k);
            }
            3 => {
                let id = sys::knopf_id() >> 8;
                if id == 1 {
                    sys::ende();
                }
                // (ein Tipp, der während des Sicherns kam, sicherte nochmals:
                // Die vorletzte wäre weg, und „Gesichert.“ gleich auch)
                if id == SICHERN && crate::doppeltipp(z.gesichert) {
                    continue;
                }
                z.meldung.clear();
                z.meldung_gut = false;
                gleiten(&mut z, &k, id);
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
        if ereignis == 6 {
            wischen(&mut z, &k);
        }
        // Regler (erste Zeile von Anzeige und Ton)
        let mit_regler = matches!(z.seite, Seite::Anzeige | Seite::Ton);
        zug.flaeche = if mit_regler { regler_flaeche(oberkante() - z.lauf.oben) } else { (0, 0, 0, 0) };
        match zug.schritt(sys::maus(3)) {
            Zugbild::Zieht(fx, _) if mit_regler => haelt = Some(regler_ziehen(&mut z, &k, fx)),
            Zugbild::Los => {
                if let Some(v) = haelt.take() {
                    regler_los(&mut z, &k);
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

    #[cfg(feature = "esphome-ota")]
    #[test]
    fn ota_password_and_factory_reset_use_distinct_actions() {
        assert_ne!(OTA_PASSWORD, WERKSZUSTAND);
    }

    #[test]
    fn neue_version_steht_da_wie_die_eigene() {
        assert_eq!((nummer("v1.5"), nummer("1.5")), ("1.5", "1.5"));
    }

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

    /// Beide Seiten nennen dasselbe: Bei „Dauerhaft anzeigen“ stand unter
    /// „Anzeige“ noch „Bildschirm aus“.
    #[test]
    fn name_der_zeit_ohne_beruehrung() {
        use crate::sperre::{ALWAYS_ON, FOTOS, SPERRE_AN};
        let namen = [0, SPERRE_AN, ALWAYS_ON, SPERRE_AN | ALWAYS_ON, SPERRE_AN | ALWAYS_ON | FOTOS].map(|m| aus_name(dauerhaft(m)));
        let aus = t("Screen off after", "Bildschirm aus nach");
        assert_eq!(namen, [aus, aus, aus, t("Show clock after", "Uhr zeigen nach"), t("Show photos after", "Fotos zeigen nach")]);
        // Damit ist „Ruhezustand nach“ grau: Ein Satz sagt, warum
        let saetze = [SPERRE_AN, SPERRE_AN | ALWAYS_ON].map(|m| {
            crate::sperre::MODUS.store(m, Relaxed);
            let mut v = Vec::new();
            energie(&mut v);
            v.iter().filter(|z| matches!(z, Zeile::Text(_))).count()
        });
        crate::sperre::MODUS.store(0, Relaxed);
        assert_eq!(saetze, [0, 1]);
    }

    #[test]
    fn eigenes_bild_ohne_geraetepfad() {
        assert_eq!(bild_ort("/sd0/1/Fotos/See.jpg"), format!("{} / Fotos / See.jpg", t("SD card", "SD-Karte")));
        assert_eq!(bild_ort("/sd0/1/See.jpg"), format!("{} / See.jpg", t("SD card", "SD-Karte")));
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
            (TON, 4),
            (FELD_PLUS, FELDER),
            (FELD_MINUS, FELDER),
            (SPRACHE, 2),
            (ZONE, crate::zonen::ZONEN.len() + 1),
            (WLAN, 5),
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
            PIN_AENDERN,
            WERKSZUSTAND,
            FTP,
            KARTE_SUCHEN,
            JETZT_SPERREN,
            BILD,
        ]);
        let n = alle.len();
        alle.sort_unstable();
        alle.dedup();
        assert_eq!(alle.len(), n);
    }
}
