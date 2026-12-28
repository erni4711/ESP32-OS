//! D3: App-Store. Katalog (Vorgabe des Nutzers 27.11.): die Spiele, PasswordGen,
//! TinyHashView und die laufenden KolibriOS-Programme; das Grundsystem ist
//! fest. Alle GPL-2.0 bzw. eigener Code.
//!
//! * **Mit eigenem Abbild** (Doom, Quake): Installieren lädt die Datei aus
//!   dem neuesten GitHub-Release (HTTPS mit Zertifikatsprüfung, SHA-256 aus
//!   `SHA256SUMS`) in ihre Partition, ohne den Startplatz zu ändern;
//!   Entfernen löscht den Kopf des Abbilds ([`kern::aktualisierung`]).
//! * **In die Firmware einkompiliert** (alle anderen Katalogeinträge):
//!   Installieren/Entfernen blendet sie in Startmenü und Desktop ein bzw. aus.
//!   Unabhängige `.eapp`-Programme verwenden den separaten Speicher-App-Lader
//!   (`kern::native`, `crate::apps`), nicht diesen statischen Katalog.
//!
//! Eine Zeile je Programm: Symbol, Name, Kurzbeschreibung mit Grösse, Stand
//! und ein Knopf; beim Laden steht dort der Fortschritt, und der Knopf bricht
//! ab. Wischen rollt, auch beim Laden.
//!
//! Der Zustand „ausgeblendet“ ist eine Bitmaske über [`KATALOG`] (keine
//! Belegung, gespeichert in den Einstellungen als `hidden_apps`).

use crate::ui::{self, Art, Bildlauf, Lage, Schrift, Zeichen};
use core::cell::RefCell;
use core::sync::atomic::{AtomicU32, Ordering};
use kern::sprache::t;
use kern::sys;
use kolibri::dekoder::Rgba;

/// Ein Programm im App-Store.
pub struct Eintrag {
    pub programm: &'static str,
    /// Titel wie im Startmenü
    pub titel: &'static str,
    pub titel_de: &'static str,
    /// Kurzbeschreibung (englisch, deutsch)
    pub info: (&'static str, &'static str),
    /// Stelle in den Programmsymbolen
    pub symbol: usize,
    /// (Partition, Datei im Release) bei Programmen mit eigenem Abbild
    pub abbild: Option<(&'static str, &'static str)>,
}

const fn e(programm: &'static str, (titel, titel_de): (&'static str, &'static str), info: (&'static str, &'static str), symbol: usize, abbild: Option<(&'static str, &'static str)>) -> Eintrag {
    Eintrag { programm, titel, titel_de, info, symbol, abbild }
}

/// Grösse der Abbilder von Doom und Quake (beide rund 1,7 MB).
const GROESSE: (&str, &str) = ("1.7 MB", "1,7 MB");

pub const KATALOG: [Eintrag; 12] = [
    e("@spiel_doom", ("Doom", "Doom"), ("Shooter from 1993", "Ego-Shooter von 1993"), 43, Some(("doomapp", "doomapp.bin"))),
    e("@spiel_quake", ("Quake", "Quake"), ("3D shooter from 1996", "3D-Shooter von 1996"), 56, Some(("quakeapp", "quakeapp.bin"))),
    e("@spiel_pudding", ("Pudding Panic", "Pudding-Panik"), ("3D game with a wobbly pudding", "3D-Spiel mit Wackelpudding"), 98, None),
    e("@spiel_wuerfelwelt", ("Cube World", "Würfelwelt"), ("Build in a world of blocks", "Bauen in einer Welt aus Würfeln"), 130, None),
    e("passwordgen", ("Passwords", "Passwörter"), ("Creates random passwords", "Erzeugt zufällige Passwörter"), 69, None),
    e("thashview", ("Checksums", "Prüfsummen"), ("MD5, SHA-1 and SHA-256 of a file", "MD5, SHA-1 und SHA-256 einer Datei"), 58, None),
    e("basic_gui", ("Example GUI", "Beispiel-GUI"), ("KolibriOS sample: a window", "KolibriOS-Beispiel: ein Fenster"), 2, None),
    e("boxlib_demo", ("Controls", "Steuerelemente"), ("KolibriOS sample: fields, lists", "KolibriOS-Beispiel: Felder, Listen"), 6, None),
    e("libimg_demo", ("Image demo", "Bild-Demo"), ("KolibriOS sample: show a picture", "KolibriOS-Beispiel: Bild anzeigen"), 70, None),
    e("http_tcp_demo", ("Network test", "Netzwerk-Test"), ("Fetches a web page and prints it", "Holt eine Webseite und zeigt sie"), 33, None),
    e("netz_laden", ("Download test", "Download-Test"), ("Saves a web page as a file", "Speichert eine Webseite als Datei"), 51, None),
    e("matrix", ("Matrix", "Matrix"), ("Falling characters in the console", "Fallende Zeichen in der Konsole"), 104, None),
];

/// Bit i = KATALOG[i] ausgeblendet (entfernt).
static AUSGEBLENDET: AtomicU32 = AtomicU32::new(0);

fn index(programm: &str) -> Option<usize> {
    KATALOG.iter().position(|e| e.programm == programm)
}

/// Erscheint das Programm in Startmenü und Desktop? (Programme ausserhalb
/// des Katalogs immer.)
pub fn sichtbar(programm: &str) -> bool {
    index(programm).is_none_or(|i| AUSGEBLENDET.load(Ordering::Relaxed) & (1 << i) == 0)
}

/// Ein-/ausblenden; liefert den Wert für die Einstellungen.
pub fn setzen(programm: &str, sichtbar: bool) -> String {
    if let Some(i) = index(programm) {
        if sichtbar {
            AUSGEBLENDET.fetch_and(!(1 << i), Ordering::Relaxed);
        } else {
            AUSGEBLENDET.fetch_or(1 << i, Ordering::Relaxed);
        }
    }
    text()
}

/// Ausgeblendete Programme als Liste für die Einstellungen.
pub fn text() -> String {
    let m = AUSGEBLENDET.load(Ordering::Relaxed);
    KATALOG.iter().enumerate().filter(|(i, _)| m & (1 << i) != 0).map(|(_, e)| e.programm).collect::<Vec<_>>().join(",")
}

/// Aus den Einstellungen laden (unbekannte Namen werden übergangen).
pub fn laden(wert: &str) {
    let m = wert.split(',').filter_map(|n| index(n.trim())).fold(0u32, |m, i| m | 1 << i);
    AUSGEBLENDET.store(m, Ordering::Relaxed);
}

// ------------------------------------------------------------ Fenster

const FX: i32 = 10;
const FY: i32 = 4;
const FW: i32 = 620;
const FH: i32 = 306;
/// Höhe des Arbeitsbereichs; steht unten eine Meldung, ist die Liste kürzer
fn innen_hoehe() -> i32 {
    253 + crate::hoeher(24)
}
fn meldung_lage() -> Lage {
    (X, 212 + crate::hoeher(14), B, 34)
}
const X: i32 = 8;
const B: i32 = 590;
const ZEILE_H: i32 = 56;
/// Zeile unter der Liste (Grundsystem)
const FUSS_H: i32 = 38;
const INHALT: i32 = KATALOG.len() as i32 * ZEILE_H + FUSS_H;
const SYMBOL: i32 = 36;
/// Text neben dem Symbol
const TEXT_X: i32 = X + 58;
const KNOPF_W: i32 = 112;
const KNOPF_H: i32 = 40;
/// Installieren, Entfernen, Abbrechen
pub const K_ZEILE: u32 = 0x100;
/// Öffnen
pub const K_OEFFNEN: u32 = 0x200;
/// Neue Version laden (statt „Öffnen“, die Zeile daneben öffnet weiter)
pub const K_NEU: u32 = 0x300;
/// Papierkorb neben „Öffnen“
const KORB_W: i32 = 40;

/// Spalte der Knöpfe (x, Breite). Im Stil „KolibriOS“ je Zeile einer.
fn spalte() -> (i32, i32) {
    let b = if kern::thema::oldschool() { KNOPF_W } else { 100 + 8 + KORB_W };
    (X + B - 8 - b, b)
}

/// Installiert, und kein Tipp auf den Papierkorb wartet auf den zweiten:
/// Dann stehen „Öffnen“ und der Papierkorb nebeneinander.
fn mit_oeffnen(l: &Zustand, i: usize) -> bool {
    !kern::thema::oldschool() && l.bestaetigen.is_none_or(|b| b.0 != i) && l.laedt.is_none_or(|a| a.0 != i) && installiert(&KATALOG[i], &l.abbilder)
}

/// Installiert? Bei Abbildern der Blick in die Partition (unbekannt am PC:
/// wie „ausgeblendet“ sagt).
fn installiert(e: &Eintrag, abbilder: &[Option<bool>]) -> bool {
    let i = index(e.programm).unwrap_or(0);
    match e.abbild {
        Some(_) => abbilder.get(i).copied().flatten().unwrap_or(true) && sichtbar(e.programm),
        None => sichtbar(e.programm),
    }
}

/// Mitte des Knopfs „Installieren/Entfernen“ von KATALOG[zeile]
/// (Bildschirmkoordinaten; Tests), wenn die Zeile zu sehen ist.
pub fn knopf_mitte(zeile: usize) -> Option<(i32, i32)> {
    ui::knopf_mitte("appstore", K_ZEILE + zeile as u32)
}

/// Wo dieser Knopf liegt, wenn die Liste um `oben` Punkte gerollt ist
/// (Bildschirm; Tests).
pub fn knopf_bei_versatz(zeile: usize, oben: i32) -> (i32, i32) {
    let (x, y) = kern::fenster::mit_welt(|w| {
        let f = w.aktiv().and_then(|s| w.slots[s].as_ref()?.fenster.as_ref());
        f.map_or((0, 0), |f| (f.x + f.arbeitsbereich(&w.skin).0, f.y + f.arbeitsbereich(&w.skin).1))
    });
    let (kx, kb) = spalte();
    let mitte = if kern::thema::oldschool() { kx + kb / 2 } else { kx + kb - KORB_W / 2 };
    (x + mitte, y + zeile as i32 * ZEILE_H + ZEILE_H / 2 - oben)
}

struct Zustand {
    lauf: Bildlauf,
    abbilder: Vec<Option<bool>>,
    /// Dieses Abbild ist von einer älteren Version
    alt: Vec<bool>,
    /// Meldung und ob alles gut ist
    status: Option<(String, bool)>,
    /// Abbild, dessen Entfernen noch bestätigt werden muss (zweites Tippen;
    /// danach ist ein neuer Download nötig).
    bestaetigen: Option<(usize, u32)>,
    /// Lädt gerade: Zeile, Prozent
    laedt: Option<(usize, u32)>,
    /// Programmsymbole und das Aussehen, für das sie gelten. Ausgepackt wird
    /// eines, wenn seine Zeile zu zeichnen ist, die übrigen danach in Ruhe:
    /// alle auf einmal hielten das Fenster am Board 0,2 s auf
    symbole: RefCell<[Option<Rgba>; KATALOG.len()]>,
    aussehen: u32,
}

impl Zustand {
    /// Sichtbarer Teil der Liste.
    fn sicht(&self) -> Lage {
        (X, 0, B + 8, if self.status.is_some() { meldung_lage().1 - 4 } else { innen_hoehe() })
    }

    fn rollbild(&self) -> ui::Rollbild<'static> {
        let sicht = self.sicht();
        ui::Rollbild::neu(sicht, INHALT).zeilen(0, ZEILE_H).leiste((X + B + 3, 4, 3, sicht.3 - 8), 0)
    }

    /// Nach einem Wechsel des Aussehens gelten die Symbole nicht mehr.
    fn symbole_pruefen(&mut self) {
        let aussehen = crate::leiste::aussehen_stand();
        if core::mem::replace(&mut self.aussehen, aussehen) != aussehen {
            self.symbole = Default::default();
        }
    }

    /// Das nächste fehlende Symbol auspacken; false: alle da.
    fn symbol_nachladen(&self) -> bool {
        let mut v = self.symbole.borrow_mut();
        let fehlt = v.iter().position(Option::is_none);
        if let Some(i) = fehlt {
            v[i] = Some(crate::symbole::holen(KATALOG[i].symbol, SYMBOL));
        }
        fehlt.is_some()
    }
}

fn zeichnen(l: &mut Zustand) {
    l.symbole_pruefen();
    sys::neuzeichnen(1);
    sys::fenster_fuellend((FX, FY, FW, FH + crate::hoeher(24)), 0xF0F0F0, t("App store", "App-Store"));
    ui::seite();
    STATUS.setzen(l.status.as_ref().map_or("", |(s, _)| s.as_str()));
    if let Some((s, gut)) = &l.status {
        ui::meldung(meldung_lage(), s, *gut);
    }
    liste_zeichnen(l);
    sys::neuzeichnen(2);
}

/// Was von der Liste zu zeichnen ist, mit Knöpfen.
fn liste_malen(l: &Zustand, teil: &ui::Teil) {
    for (i, y) in teil.zeilen(KATALOG.len(), ZEILE_H) {
        zeile_zeichnen(l, i, y);
        let ((x, b), oben) = (spalte(), y + (ZEILE_H - KNOPF_H) / 2);
        if mit_oeffnen(l, i) {
            // (die ganze Zeile öffnet, nur der Papierkorb nicht)
            teil.ziel(K_OEFFNEN + i as u32, (X, y, x + b - KORB_W - 4 - X, ZEILE_H));
            teil.ziel(K_ZEILE + i as u32, (x + b - KORB_W, oben, KORB_W, KNOPF_H));
            if l.alt[i] {
                teil.ziel(K_NEU + i as u32, (x, oben, b - KORB_W - 8, KNOPF_H));
            }
        } else {
            teil.ziel(K_ZEILE + i as u32, (x, oben, b, KNOPF_H));
        }
    }
    let fuss = KATALOG.len() as i32 * ZEILE_H;
    if teil.trifft(fuss, FUSS_H) {
        ui::mitte(X, teil.y(fuss) + FUSS_H / 2, B, Schrift::Klein, t("Core system is always installed.", "Das Grundsystem ist immer installiert."), ui::farben().text2);
    }
}

fn liste_zeichnen(l: &mut Zustand) {
    let mut lauf = l.lauf;
    l.rollbild().zeichnen(&mut lauf, &mut |teil| liste_malen(l, teil));
    l.lauf = lauf;
}

/// Beim Wischen; true = die Liste liegt jetzt anderswo.
fn liste_rollen(l: &mut Zustand) -> bool {
    let mut lauf = l.lauf;
    let gerollt = l.rollbild().rollen(&mut lauf, &mut |teil| liste_malen(l, teil));
    l.lauf = lauf;
    gerollt
}

/// Zeile `i` mit Oberkante `y` (Grund schon gemalt).
fn zeile_zeichnen(l: &Zustand, i: usize, y: i32) {
    let f = ui::farben();
    let e = &KATALOG[i];
    let da = installiert(e, &l.abbilder);
    let laedt = l.laedt.filter(|l| l.0 == i).map(|l| l.1);
    let mut info = t(e.info.0, e.info.1).to_string();
    if l.alt[i] && da {
        // („KolibriOS“ hat je Zeile nur einen Knopf, dort „Entfernen“)
        info = if kern::thema::oldschool() {
            t("Old version: remove and reinstall", "Alt: entfernen, neu installieren").into()
        } else {
            t("New version available", "Neue Version verfügbar").into()
        };
    } else if e.abbild.is_some() {
        info.push_str(" · ");
        info.push_str(t(GROESSE.0, GROESSE.1));
    }
    let stand = match (e.abbild.is_some(), da) {
        (_, true) => t("Installed", "Installiert"),
        (true, false) => t("Not installed", "Nicht installiert"),
        (false, false) => t("Removed", "Entfernt"),
    };
    let (art, knopf) = match (laedt, da) {
        (Some(_), _) => (Art::Normal, t("Cancel", "Abbrechen")),
        // zweites Tippen löscht: rot
        (_, true) if l.bestaetigen.is_some_and(|b| b.0 == i) => (Art::Gefahr, t("Remove", "Entfernen")),
        (_, true) => (Art::Normal, t("Remove", "Entfernen")),
        (_, false) => (Art::Gewaehlt, t("Install", "Installieren")),
    };
    let prozent = laedt.map(|p| format!("{p} %")).unwrap_or_default();
    let k = kern::glas::desktop();
    let cy = y + ZEILE_H / 2;
    let (kx, kb) = spalte();
    let oeffnen = mit_oeffnen(l, i);
    // Stand (mit Haken) links neben dem Knopf, davor der Text; „Öffnen“ sagt
    // schon, dass es installiert ist
    let xr = kx - 16;
    let xs = if oeffnen { xr } else { xr - kern::glatt::breite(Schrift::Klein, stand) };
    let breit = xs - if oeffnen { 0 } else if da { 36 } else { 12 } - TEXT_X;
    let mut symbole = l.symbole.borrow_mut();
    let symbol = symbole[i].get_or_insert_with(|| crate::symbole::holen(e.symbol, SYMBOL));
    sys::malen(|z| {
        let schirm = (z.schirm.0 + z.ox, z.schirm.1 + z.oy);
        crate::symbole::zeichnen(z, symbol, X + 8 + SYMBOL / 2, cy, SYMBOL, k.as_deref(), schirm, true);
        ui::z_text(z, TEXT_X, cy - 9, breit, Schrift::TextFett, t(e.titel, e.titel_de), f.text);
        if let Some(p) = laedt {
            ui::z_balken(z, f, (TEXT_X, cy + 7, xr - 44 - TEXT_X, 6), p as i32 * 10);
            ui::z_rechts(z, xr, cy + 10, 42, Schrift::Klein, &prozent, f.text2);
        } else {
            ui::z_text(z, TEXT_X, cy + 11, breit, Schrift::Klein, &info, f.text2);
            if !oeffnen {
                ui::z_text(z, xs, cy, xr - xs, Schrift::Klein, stand, f.text2);
                if da {
                    ui::z_zeichen(z, xs - 12, cy, 16, Zeichen::Haken, f.gruen);
                }
            }
        }
        if oeffnen {
            let (art, was) = if l.alt[i] { (Art::Gewaehlt, "Update") } else { (Art::Normal, t("Open", "Öffnen")) };
            ui::z_knopf(z, f, (kx, cy - KNOPF_H / 2, kb - KORB_W - 8, KNOPF_H), art, None, was);
            ui::z_knopf(z, f, (kx + kb - KORB_W, cy - KNOPF_H / 2, KORB_W, KNOPF_H), Art::Normal, Some(Zeichen::Papierkorb), "");
        } else {
            ui::z_knopf(z, f, (kx, cy - KNOPF_H / 2, kb, KNOPF_H), art, None, knopf);
        }
        ui::z_linie(z, f, TEXT_X, y + ZEILE_H - 1, X + B - 8 - TEXT_X);
    });
}

/// Fortschritt des Downloads: nur diese Zeile.
fn fortschritt_zeichnen(l: &mut Zustand, i: usize, p: u32) {
    l.laedt = Some((i, p.min(100)));
    let y = i as i32 * ZEILE_H - l.lauf.oben;
    sys::neuzeichnen(3);
    sys::malbereich(Some(l.sicht()));
    ui::grund((X, y, B, ZEILE_H));
    let kanten = ui::Kanten::merken(l.sicht(), l.lauf.oben, INHALT);
    zeile_zeichnen(l, i, y);
    kanten.malen();
    sys::malbereich(None);
    sys::neuzeichnen(2);
}

/// Zuletzt gezeigte Statuszeile (Tests, Board-Log).
static STATUS: crate::Textmerker = crate::Textmerker::neu();

pub fn status_zuletzt() -> String {
    STATUS.holen()
}

/// Auswahl in die Einstellungen; false = nicht gespeichert (dann meldet
/// der Store das, statt „installiert“/„entfernt“ zu zeigen, die nach dem
/// Neustart nicht mehr stimmen).
fn speichern() -> bool {
    crate::konfig::ausgeblendet_speichern(&text())
}

fn ergebnis(name: &str, ok_en: &'static str, ok_de: &'static str) -> (String, bool) {
    if speichern() {
        (format!("{name}: {}", t(ok_en, ok_de)), true)
    } else {
        (format!("{name}: {}", t("not saved. Is the storage full?", "nicht gespeichert. Ist der Speicher voll?")), false)
    }
}

/// Ein Ereignis des Fensters mitten im Download von KATALOG[i]:
/// (abbrechen, Fenster schliessen).
fn beim_laden(l: &mut Zustand, i: usize) -> (bool, bool) {
    match sys::pruefe_ereignis() {
        1 => zeichnen(l),
        2 => while sys::taste() & 0xFF != 1 {},
        3 => {
            let id = sys::knopf_id() >> 8;
            let halt = id == 1 || id == K_ZEILE + i as u32;
            if !halt {
                l.status = Some((t("Wait for the download to finish, or cancel it.", "Warte, bis der Download fertig ist, oder brich ihn ab.").into(), true));
                zeichnen(l);
            }
            return (halt, id == 1);
        }
        6 => {
            liste_rollen(l);
        }
        _ => {}
    }
    (false, false)
}

/// Installieren (`neu`: die neue Version über die alte) bzw. Entfernen von
/// KATALOG[i]; true = Fenster schliessen.
fn umschalten(l: &mut Zustand, i: usize, neu: bool) -> bool {
    let mut zu = false;
    let e = &KATALOG[i];
    let name = t(e.titel, e.titel_de);
    let da = installiert(e, &l.abbilder) && !neu;
    let gefragt = l.bestaetigen.take().filter(|b| b.0 == i);
    let bestaetigt = gefragt.is_some_and(|b| !crate::doppeltipp(b.1));
    match (e.abbild, da) {
        (Some(_), true) if !bestaetigt => {
            l.bestaetigen = gefragt.or_else(|| Some((i, sys::zeitzaehler())));
            l.status = Some((format!("{name}: {}", t("tap Remove to confirm. You can download it again later.", "zum Bestätigen „Entfernen“ tippen. Später lässt es sich wieder laden.")), false));
        }
        (Some((platz, _)), true) => match kern::aktualisierung::abbild_entfernen(platz) {
            Ok(()) => {
                l.abbilder[i] = Some(false);
                setzen(e.programm, false);
                l.status = Some(ergebnis(name, "removed", "entfernt"));
            }
            Err(f) => l.status = Some((format!("{name}: {f}"), false)),
        },
        (Some((platz, datei)), false) => {
            // Zeile ganz ins Bild, dort läuft der Balken
            l.status = None;
            l.laedt = Some((i, 0));
            l.lauf.zeigen_frei(i as i32, ZEILE_H, INHALT, innen_hoehe());
            zeichnen(l);
            STATUS.setzen(&format!("{name}: {}", t("downloading...", "wird geladen...")));
            // (der zweite Tipp eines Doppeltipps träfe schon „Abbrechen“)
            let ab = sys::zeitzaehler();
            while crate::doppeltipp(ab) {
                if beim_laden(l, i).1 {
                    return true;
                }
                sys::warten(2);
            }
            let mut halt = false;
            let r = kern::aktualisierung::abbild_installieren(platz, datei, &mut |p| {
                let (h, z) = beim_laden(l, i);
                (halt, zu) = (halt || h, zu || z);
                if l.laedt != Some((i, p)) {
                    fortschritt_zeichnen(l, i, p);
                }
                halt
            });
            l.laedt = None;
            match r {
                Ok(()) => {
                    (l.abbilder[i], l.alt[i]) = (Some(true), false);
                    setzen(e.programm, true);
                    l.status = Some(ergebnis(name, "installed", "installiert"));
                }
                Err(f) => {
                    // (vom alten Spiel ist dann vielleicht nichts mehr da)
                    l.abbilder[i] = kern::aktualisierung::abbild_vorhanden(platz).or(l.abbilder[i]);
                    l.status = Some((format!("{name}: {f}"), halt));
                }
            }
        }
        (None, true) => {
            setzen(e.programm, false);
            l.status = Some(ergebnis(name, "removed", "entfernt"));
        }
        (None, false) => {
            setzen(e.programm, true);
            l.status = Some(ergebnis(name, "installed", "installiert"));
        }
    }
    // Startmenü und Desktop neu aufbauen
    kern::sys::alle_neu_zeichnen();
    zu
}

/// Programm „appstore“.
pub fn programm() {
    let alt = KATALOG.iter().map(|e| e.abbild.is_some_and(|(platz, _)| kern::aktualisierung::abbild_alt(platz, crate::shell::VERSION))).collect();
    let abbilder = KATALOG.iter().map(|e| e.abbild.and_then(|(platz, _)| kern::aktualisierung::abbild_vorhanden(platz))).collect();
    let mut l = Zustand { lauf: Bildlauf::default(), abbilder, alt, status: None, bestaetigen: None, laedt: None, symbole: Default::default(), aussehen: 0 };
    // Neuzeichnen, Tasten, Knöpfe, Maus (Wischen)
    sys::maske(0x27);
    let mut fehlen = true;
    let mut sprache = kern::sprache::aktuell();
    loop {
        match if fehlen { sys::warte_ereignis_max(1) } else { sys::warte_ereignis() } {
            0 => fehlen = l.symbol_nachladen(),
            1 => {
                if crate::sprache_neu(&mut sprache) {
                    (l.status, l.bestaetigen) = (None, None);
                }
                zeichnen(&mut l);
                fehlen = true;
            }
            2 => while sys::taste() & 0xFF != 1 {},
            3 => {
                let id = sys::knopf_id() >> 8;
                match id {
                    1 => return,
                    k if k >= K_NEU && ((k - K_NEU) as usize) < KATALOG.len() => {
                        if umschalten(&mut l, (k - K_NEU) as usize, true) {
                            return;
                        }
                    }
                    k if k >= K_OEFFNEN && ((k - K_OEFFNEN) as usize) < KATALOG.len() => {
                        crate::shell::starten(KATALOG[(k - K_OEFFNEN) as usize].programm);
                        continue;
                    }
                    k if k >= K_ZEILE && ((k - K_ZEILE) as usize) < KATALOG.len() => {
                        if umschalten(&mut l, (k - K_ZEILE) as usize, false) {
                            return;
                        }
                    }
                    _ => continue,
                }
                zeichnen(&mut l);
            }
            6 => {
                // Blättern bricht eine offene Rückfrage ab
                if liste_rollen(&mut l) && l.bestaetigen.take().is_some() {
                    l.status = None;
                    zeichnen(&mut l);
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
    fn ausblenden_und_laden() {
        laden("");
        assert!(sichtbar("matrix") && sichtbar("@spiel_doom") && sichtbar("info"));
        assert_eq!(setzen("matrix", false), "matrix");
        assert!(!sichtbar("matrix"));
        assert_eq!(setzen("@spiel_doom", false), "@spiel_doom,matrix");
        laden("matrix, unbekannt ,thashview");
        assert!(!sichtbar("matrix") && !sichtbar("thashview") && sichtbar("@spiel_doom"));
        assert!(sichtbar("einstellungen"), "Grundsystem nie ausgeblendet");
        assert_eq!(setzen("info", false), "thashview,matrix", "nicht im Katalog");
        laden("");
    }

    /// Titel und Symbol wie im Startmenü; Texte passen in die Zeile.
    #[test]
    fn eintraege_wie_im_startmenue() {
        for a in crate::anwendungen() {
            if let Some(e) = KATALOG.iter().find(|e| e.programm == a.programm) {
                assert_eq!((e.titel, e.titel_de, e.symbol), (a.titel, a.titel_de, a.symbol), "{}", a.programm);
            }
        }
        // Pixelschrift („KolibriOS“): 8 Punkte je Zeichen
        for e in &KATALOG {
            for (i, groesse, stand) in [(e.info.0, GROESSE.0, "Installed"), (e.info.1, GROESSE.1, "Installiert")] {
                let n = i.chars().count() + if e.abbild.is_some() { 3 + groesse.len() } else { 0 };
                assert!(n as i32 * 8 <= X + B - 8 - KNOPF_W - 16 - 8 * stand.len() as i32 - 36 - TEXT_X, "{i}");
            }
        }
    }
}
