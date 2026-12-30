//! Startmenü (`@menu`, Z81): eine Glasplatte über dem, was gerade zu sehen
//! ist, mit Suche, den wichtigsten Programmen als Raster und den Ordnern
//! „Spiele“, „Mehr“ und „System“ in der letzten Spalte. Ein Ordner öffnet sich
//! an derselben Stelle; passt er nicht ganz, wischt man ihn. Langer Druck auf
//! ein Programm legt es auf den Desktop oder nimmt es dort weg (Z125).
//!
//! Parameter: Ordner („mehr“, „spiele“, „netz“, „system“), leer = Hauptmenü.

use crate::shell::{self, Anwendung, LEISTE_H, NAME, bildschirm, starten};
use crate::ui::{self, Bildlauf, Lage, Schrift, Zeichen};
use core::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering::SeqCst as R};
use kern::glas::{Fuer, Kulisse, Merkmal};
use kern::sprache::t;
use kern::sys;

/// Zustand mit atomaren Übergängen statt Raten an Prozessliste und Fenster
/// (Q2.3). Vorher ging beim schnellen Auf und Zu ein Tipp verloren (genau
/// beim Start oder beim Schliessen des Menüs), danach war Auf und Zu
/// vertauscht und das Menü blieb offen.
/// - `MENUE_OFFEN`: das Menü läuft und soll offen bleiben,
/// - `MENUE_ZU_ANGEFORDERT`: der Startknopf will es zu (das Menü sieht es
///   bei seinem nächsten Durchlauf),
/// - `MENUE_SCHLIESST`: es schliesst (oder ist zu) – ein Tipp öffnet neu.
const MENUE_OFFEN: u8 = 1;
const MENUE_ZU_ANGEFORDERT: u8 = 0;
const MENUE_SCHLIESST: u8 = 2;
static MENUE_ZUSTAND: AtomicU8 = AtomicU8::new(MENUE_SCHLIESST);
/// PID des zuletzt gestarteten Menüs (lebt es noch? auch wenn es ohne
/// Rückmeldung endete – Speicher voll, Absturz)
static MENUE_PID: AtomicU32 = AtomicU32::new(0);
/// Der Start des nächsten Menüs kam von `starten` (sonst, z. B. direkt
/// gestartet, soll es offen sein).
static MENUE_ANGEFORDERT: AtomicBool = AtomicBool::new(false);

/// Menü oder Unterordner starten (soll offen sein).
pub(crate) fn menue_starten(ordner: &str) {
    MENUE_ZUSTAND.store(MENUE_OFFEN, R);
    MENUE_ANGEFORDERT.store(true, R);
    let r = kern::datei::starten("/sys/@menu", ordner);
    MENUE_PID.store(if r > 0 { r as u32 } else { 0 }, R);
}

/// Startknopf: Menü auf oder zu.
pub(crate) fn umschalten() {
    let pid = MENUE_PID.load(R);
    let lebt = pid != 0 && kern::ende_von(pid).is_none() && kern::liste().iter().any(|p| p.pid == pid && !p.endet);
    let vorher = MENUE_ZUSTAND.load(R);
    if lebt {
        // offen → zu anfordern; zu angefordert, noch nicht gesehen → bleibt
        // doch offen
        if MENUE_ZUSTAND.compare_exchange(MENUE_OFFEN, MENUE_ZU_ANGEFORDERT, R, R).is_ok()
            || MENUE_ZUSTAND.compare_exchange(MENUE_ZU_ANGEFORDERT, MENUE_OFFEN, R, R).is_ok()
        {
            sys::debug_text(&format!("Startknopf: Menü {pid} {vorher} -> {}", MENUE_ZUSTAND.load(R)));
            return;
        }
    }
    // kein Menü, oder es schliesst gerade: neues öffnen
    menue_starten("");
    sys::debug_text(&format!("Startknopf: Menü {pid} ({}) {vorher} -> neu {}", if lebt { "lebt" } else { "weg" }, MENUE_PID.load(R)));
}

// ------------------------------------------------------------- Einträge

/// Gehört in den Ordner „Spiele“: die Vollbild-Spiele (Start per Neustart)
/// und die Fenster-Spiele.
pub(crate) fn ist_spiel(programm: &str) -> bool {
    programm.starts_with("@spiel_") || matches!(programm, "zahlenschieber" | "minenfeld" | "sudoku" | "vier" | "schlange" | "paare" | "solitaer" | "schach")
}

/// Z58: Netzwerk-Programme stehen im Unterordner „Netzwerk“ von „Mehr“.
pub(crate) fn ist_netz(programm: &str) -> bool {
    matches!(programm, "wlananalyse" | "netzwerk" | "wol" | "dateiserver" | "meshtastic" | "fern" | "http_tcp_demo" | "netz_laden")
}

/// Füllt das Hauptmenü auf, solange Platz ist.
const AUCH: [&str; 6] = ["bildbetrachter", "rss", "radio", "appstore", "umrechner", "pdfbetrachter"];

/// Weg vom Hauptmenü in den Ordner `ordner`: (Ordner, Eintrag) zum
/// Antippen – „netz“ liegt in „Mehr“, wenn dort noch anderes ist.
pub fn ordner_weg(ordner: &str) -> Vec<(&'static str, &'static str)> {
    match ordner {
        "" => vec![],
        "netz" if nur_netz() => vec![("", "@netz")],
        "netz" => vec![("", "@mehr"), ("mehr", "@netz")],
        "mehr" => vec![("", "@mehr")],
        "system" => vec![("", "@system")],
        _ => vec![("", "@spiele")],
    }
}

/// Alle Ordner des Startmenüs.
pub const ORDNER: [&str; 5] = ["", "mehr", "spiele", "netz", "system"];

/// Name eines Ordners.
fn ordner_name(ordner: &str) -> &'static str {
    match ordner {
        "mehr" => t("More", "Mehr"),
        "spiele" => t("Games", "Spiele"),
        "netz" => t("Network", "Netzwerk"),
        "system" => t("System", "System"),
        _ => NAME,
    }
}

/// Ordner, den ein Eintrag öffnet.
fn ordner_von(programm: &str) -> Option<&'static str> {
    Some(match programm {
        "@spiele" => "spiele",
        "@mehr" => "mehr",
        "@system" => "system",
        "@netz" => "netz",
        _ => return None,
    })
}

/// Eintrag: Name, Programm, Symbol.
pub(crate) type Eintrag = (String, &'static str, usize);

/// Höchstens so viele Programme zeigt das Hauptmenü (fünf Spalten; die
/// sechste gehört den Ordnern).
pub const MENUE_MAX: usize = 15;

/// Programme für das Hauptmenü (mit Desktop-Symbol, dann beliebte) und die,
/// die deshalb in „Mehr“ stehen.
fn aufteilen(alle: &[Anwendung]) -> (Vec<&Anwendung>, Vec<&Anwendung>) {
    let kein_spiel = |a: &&Anwendung| !ist_spiel(a.programm);
    let mut haupt: Vec<&Anwendung> = alle.iter().filter(|a| a.auf_desktop).filter(kein_spiel).collect();
    let mut mehr = if haupt.len() > MENUE_MAX { haupt.split_off(MENUE_MAX) } else { Vec::new() };
    for p in AUCH {
        if haupt.len() < MENUE_MAX {
            haupt.extend(alle.iter().filter(|a| !a.auf_desktop && a.programm == p));
        }
    }
    let rest: Vec<&Anwendung> = alle.iter().filter(|a| !a.auf_desktop).filter(kein_spiel).filter(|a| !haupt.iter().any(|h| h.programm == a.programm)).collect();
    mehr.extend(rest);
    (haupt, mehr)
}

/// Einträge eines Ordners in der Reihenfolge des Rasters; im Hauptmenü ohne
/// die Ordner (die stehen in der letzten Spalte, siehe [`ordner_spalte`]).
pub(crate) fn eintraege(ordner: &str) -> Vec<Eintrag> {
    let alle = shell::anwendungen();
    let eintrag = |a: &Anwendung| (a.name().to_string(), a.programm, a.symbol);
    let (haupt, mehr) = aufteilen(&alle);
    match ordner {
        "mehr" => {
            let mut v: Vec<Eintrag> = mehr.iter().filter(|a| !ist_netz(a.programm)).map(|a| eintrag(a)).collect();
            if mehr.iter().any(|a| ist_netz(a.programm)) {
                v.insert(0, (ordner_name("netz").into(), "@netz", 33));
            }
            v
        }
        "netz" => mehr.iter().filter(|a| ist_netz(a.programm)).map(|a| eintrag(a)).collect(),
        "spiele" => alle.iter().filter(|a| ist_spiel(a.programm)).map(eintrag).collect(),
        "system" => {
            let mut v: Vec<Eintrag> = vec![
                (t("Task manager", "Task-Manager").into(), "taskmanager", 57),
                (t("Screenshot", "Bildschirmfoto").into(), "@screenshot", 70),
                (if sys::eingabe::touchpad() { t("Touchpad off", "Touchpad aus") } else { t("Touchpad on", "Touchpad ein") }.into(), "@touchpad", 54),
                // Z67: jederzeit in den Sperrbildschirm
                (t("Lock", "Sperren").into(), "@sperren", 132),
                (t("Sleep", "Ruhezustand").into(), "@ruhe", 76),
                (t("Restart", "Neustart").into(), "@neustart", 12),
            ];
            if !haupt.iter().any(|a| a.programm == "info") {
                v.push((format!("{} {NAME}", t("About", "Über")), "info", 113));
            }
            v
        }
        _ => haupt.iter().map(|a| eintrag(a)).collect(),
    }
}

/// Läge in „Mehr“ allein der Ordner „Netzwerk“? Dann steht er selbst im
/// Hauptmenü.
fn nur_netz() -> bool {
    !kern::thema::oldschool() && matches!(eintraege("mehr")[..], [(_, "@netz", _)])
}

/// Ordner in der letzten Spalte des Hauptmenüs (nur, was etwas enthält).
fn ordner_spalte() -> Vec<&'static str> {
    let mehr = if nur_netz() { ("@netz", "netz") } else { ("@mehr", "mehr") };
    [("@spiele", "spiele"), mehr, ("@system", "system")].into_iter().filter(|(_, o)| !eintraege(o).is_empty()).map(|(p, _)| p).collect()
}

// ---------------------------------------------------------------- Aufbau

/// Glasplatte auf dem Bildschirm. Das Fenster beginnt oben links am
/// Bildschirm und ist rechts und unten um den Schatten grösser.
const PLATTE: Lage = (4, 4, 548, 304);
const RAND: i32 = 8;
const RADIUS: i32 = 26;
const FW: i32 = PLATTE.0 + PLATTE.2 + RAND;
const FH: i32 = PLATTE.1 + PLATTE.3 + RAND / 2;
/// Raster: Mitte der ersten Spalte, Schritt (Zehntel), Oberkante, Zeilen.
const SPALTEN: i32 = 6;
const X0: i32 = 52;
const SCHRITT10: i32 = 888;
const Y0: i32 = 60;
const ZH: i32 = 80;
const SYMBOL: i32 = 48;
/// Symbole auf der Kachel eines Ordners.
const KLEIN: i32 = 17;
/// Suchfeld und die Knöpfe daneben (relativ zur Platte).
const SUCHE: Lage = (12, 10, 316, 42);
const SPERREN: Lage = (338, 9, 98, 44);
const RUHE: Lage = (440, 9, 100, 44);
const ZURUECK: Lage = (8, 9, 48, 44);

const K_SUCHE: u32 = 2;
const K_SPERREN: u32 = 3;
const K_RUHE: u32 = 4;
const K_ZURUECK: u32 = 5;
const K_EINTRAG: u32 = 10;

/// Mitte der Spalte `s` und Oberkante der Zeile `z` (relativ zur Platte).
fn zelle(s: i32, z: i32) -> (i32, i32) {
    (X0 + s * SCHRITT10 / 10, Y0 + z * ZH)
}

/// Stelle (Spalte, Zeile) des Eintrags `i`; im Hauptmenü fünf Spalten.
fn stelle(ordner: &str, i: usize) -> (i32, i32) {
    let n = if ordner.is_empty() { SPALTEN - 1 } else { SPALTEN };
    (i as i32 % n, i as i32 / n)
}

/// Von der Platte auf den Bildschirm (und ins Fenster).
fn im_fenster((x, y, w, h): Lage) -> Lage {
    (PLATTE.0 + x, PLATTE.1 + y, w, h)
}

/// Bildschirm-Mitte des Eintrags `programm` im Hauptmenü bzw. im Ordner
/// (`menue_eintrag_mitte_in("system", …)`) – für Tests und den Autopiloten,
/// damit neue Programme sie nicht verschieben.
pub fn menue_eintrag_mitte(programm: &str) -> Option<(i32, i32)> {
    menue_eintrag_mitte_in("", programm)
}

/// Wie [`menue_eintrag_mitte`], im Ordner `ordner` ("", "mehr", "system",
/// "spiele", "netz"), solange er nicht gerollt ist.
pub fn menue_eintrag_mitte_in(ordner: &str, programm: &str) -> Option<(i32, i32)> {
    if kern::thema::oldschool() {
        return crate::alt::menue_eintrag_mitte_in(ordner, programm);
    }
    let mitte = |l: Lage| {
        let (x, y, w, h) = im_fenster(l);
        (x + w / 2, y + h / 2)
    };
    let im_raster = |(s, z): (i32, i32)| {
        let (cx, y) = zelle(s, z);
        (PLATTE.0 + cx, PLATTE.1 + y + 30)
    };
    if ordner.is_empty() {
        match programm {
            "@suche" => return Some(mitte(SUCHE)),
            "@sperren" => return Some(mitte(SPERREN)),
            "@ruhe" => return Some(mitte(RUHE)),
            _ => {}
        }
        if let Some(i) = ordner_spalte().iter().position(|p| *p == programm) {
            return Some(im_raster((SPALTEN - 1, i as i32)));
        }
    }
    let i = eintraege(ordner).iter().position(|e| e.1 == programm)?;
    Some(im_raster(stelle(ordner, i)))
}

/// Was das Menü gerade zeigt.
struct Ansicht {
    ordner: String,
    eintraege: Vec<Eintrag>,
    /// Ordner der letzten Spalte (nur im Hauptmenü)
    spalte: Vec<&'static str>,
    lauf: Bildlauf,
}

impl Ansicht {
    fn neu(ordner: &str) -> Ansicht {
        if kern::thema::oldschool() {
            return Ansicht { ordner: ordner.into(), eintraege: crate::alt::menue_eintraege(ordner), spalte: Vec::new(), lauf: Bildlauf::default() };
        }
        let spalte = if ordner.is_empty() { ordner_spalte() } else { Vec::new() };
        Ansicht { ordner: ordner.into(), eintraege: eintraege(ordner), spalte, lauf: Bildlauf::default() }
    }
    /// Reihen eines Ordners.
    fn reihen(&self) -> usize {
        self.eintraege.len().div_ceil(SPALTEN as usize)
    }

    /// Zelle des Eintrags `i` samt ihrem Bild; `y`: Oberkante im Fenster.
    fn zelle(&self, i: usize, y: i32) -> Zelle<'_> {
        let (name, p, s) = &self.eintraege[i];
        let (sp, ze) = stelle(&self.ordner, i);
        let lage = (zelle(sp, ze).0 + PLATTE.0, y);
        if let Some(o) = ordner_von(p) {
            return Zelle { bild: ordnerbild(o), name, platz: 88, lage };
        }
        // Ein langer Name darf über seine Zelle hinaus, soweit die Nachbarn
        // in der Reihe Platz lassen
        let breite = |j: Option<usize>| {
            let nachbar = j.filter(|&j| stelle(&self.ordner, j).1 == ze).and_then(|j| self.eintraege.get(j));
            nachbar.map_or(0, |e| kern::glatt::breite(Schrift::Klein, &e.0).min(88))
        };
        let nachbar = breite(i.checked_sub(1)).max(breite(Some(i + 1)));
        let platz = (2 * 88 - 10 - nachbar).clamp(86, 106);
        Zelle { bild: Zellbild::Symbol(crate::symbole::bereit(*s, SYMBOL)), name, platz, lage }
    }

    /// Der Inhalt eines Ordners als Rollfläche.
    fn mit_ordner<R>(&mut self, k: Option<&Kulisse>, f: impl FnOnce(&ui::Rollbild<'_>, &mut Bildlauf, &mut dyn FnMut(&ui::Teil)) -> R) -> R {
        let l = sicht();
        let grund = |l: Lage| {
            sys::malbereich(Some(l));
            sys::malen(|z| plattengrund(z, k));
            sys::malbereich(None);
        };
        let seite = ORDNER.iter().position(|o| *o == self.ordner).unwrap_or(0) as u32;
        let r = ui::Rollbild::neu(l, self.reihen() as i32 * ZH).nr(0, seite).zeilen(0, ZH).leiste((l.0 + l.2 - 9, l.1 + 4, 4, l.3 - 23), 0).grund(&grund);
        let mut lauf = self.lauf;
        let e = f(&r, &mut lauf, &mut |teil| {
            for (reihe, y) in teil.zeilen(self.reihen(), ZH) {
                let i = reihe * SPALTEN as usize..((reihe + 1) * SPALTEN as usize).min(self.eintraege.len());
                let zellen: Vec<Zelle<'_>> = i.clone().map(|i| self.zelle(i, y)).collect();
                sys::malen(|z| zellen.iter().for_each(|e| e.malen(z, k)));
                for i in i {
                    let cx = zelle(stelle(&self.ordner, i).0, 0).0 + PLATTE.0;
                    teil.ziel(K_EINTRAG + i as u32, (cx - 43, y, 86, ZH - 2));
                }
            }
        });
        self.lauf = lauf;
        e
    }
}

/// Die leere Platte.
fn plattengrund(z: &mut kern::grafik::Zeichner<'_>, k: Option<&Kulisse>) {
    let f = ui::farben();
    match k {
        Some(k) => k.einsetzen(z, (0, 0, FW, FH), (0, 0)),
        None => z.fuellen565(0, 0, FW, FH, kern::grafik::zu565(f.grund)),
    }
    // Rand weich: gespiegelte Schrift darin sähe wie ein Fehler aus (und
    // ohne gebrochenes Bild ist er viel schneller gezeichnet)
    ui::z_platte_in(z, (0, 0, FW, FH), PLATTE, RADIUS, &kern::glas::Material { scharf: 0, ..f.feld }, k, (0, 0));
}

/// So weit weicht die alte Ansicht beim Blättern zur Seite.
const ZURUECK_WEG: i32 = 20;

/// Sicht auf den Inhalt eines Ordners im Fenster.
fn sicht() -> Lage {
    im_fenster((0, Y0, PLATTE.2, PLATTE.3 - Y0 - 3))
}

/// Wo die Zellen hin dürfen.
fn sicht_clip() -> kern::grafik::Clip {
    kern::grafik::Clip { x0: PLATTE.0, y0: PLATTE.1 + Y0 - 4, x1: PLATTE.0 + PLATTE.2, y1: PLATTE.1 + PLATTE.3 - 3 }
}

/// Eine Zelle, die Bilder schon geholt (in `sys::malen` ist die Fensterwelt
/// gesperrt).
struct Zelle<'a> {
    bild: Zellbild,
    name: &'a str,
    /// Breite für den Namen
    platz: i32,
    /// Mitte und Oberkante
    lage: (i32, i32),
}

enum Zellbild {
    Symbol(crate::symbole::Merkbild),
    /// Kachel mit den ersten vier Symbolen des Ordners
    Ordner(Vec<crate::symbole::Merkbild>),
}

impl Zelle<'_> {
    fn malen(&self, z: &mut kern::grafik::Zeichner<'_>, k: Option<&Kulisse>) {
        let f = ui::farben();
        let (cx, y) = self.lage;
        match &self.bild {
            Zellbild::Symbol(b) => b.mit(|b| crate::symbole::zeichnen(z, b, cx, y + 6 + SYMBOL / 2, SYMBOL, k, (0, 0), true)),
            Zellbild::Ordner(kleine) => {
                let (x0, y0) = (cx - SYMBOL / 2, y + 6);
                ui::z_perle(z, (x0, y0, SYMBOL, SYMBOL), 13, if f.dunkel { (0xFFFFFF, 34) } else { (0xFFFFFF, 110) });
                for (i, b) in kleine.iter().enumerate() {
                    b.mit(|b| ui::z_symbol(z, b, x0 + 6 + i as i32 % 2 * 19, y0 + 6 + i as i32 / 2 * 19));
                }
            }
        }
        let x = cx - self.platz / 2;
        let (a, b) = zwei_zeilen(self.name, self.platz);
        ui::z_mitte(z, x, y + 65, self.platz, Schrift::Klein, a, f.text);
        ui::z_mitte(z, x, y + 77, self.platz, Schrift::Klein, b, f.text);
    }
}

/// Ein Name, der nicht in eine Zeile passt, geteilt ([`ui::zwei_zeilen`]).
fn zwei_zeilen(name: &str, platz: i32) -> (&str, &str) {
    match ui::zwei_zeilen(Schrift::Klein, name, platz) {
        // (das einzige zu lange Wort ohne eine Stelle zum Teilen)
        ("Bildschirmfoto", "") if kern::glatt::breite(Schrift::Klein, name) > platz => ("Bildschirm-", "foto"),
        zeilen => zeilen,
    }
}

/// Malt eine Portion des Bilds: ins Fenster ([`sys::malen`]) oder ins Bild,
/// das für später vorgezeichnet wird ([`vorzeichnen`]).
type Malen<'a> = dyn FnMut(&mut dyn FnMut(&mut kern::grafik::Zeichner<'_>)) + 'a;

/// Zellen zusammen malen und die Liste leeren: jedes `sys::malen` wartet auf
/// die Fensterwelt – einzeln wartete das Menü am Board länger, als es malte.
fn zellen_malen(zellen: &mut Vec<Zelle<'_>>, k: Option<&Kulisse>, malen: &mut Malen<'_>) {
    malen(&mut |z| {
        let ganz = z.clip;
        z.clip = ganz.schnitt(sicht_clip());
        zellen.iter().for_each(|e| e.malen(z, k));
        z.clip = ganz;
    });
    zellen.clear();
}

/// Ein Bild des Menüs: Symbol, Grösse, mit eigener Platte?
pub type Vorrat = (usize, i32, bool);

/// Alle Symbole der ersten Seite. Das Auspacken dauert am Board über 100 ms;
/// die Taskleiste holt sie vorab in Ruhe, eins nach dem anderen – dann öffnet
/// das Menü auch beim ersten Mal ohne diese Pause.
pub fn vorrat() -> Vec<Vorrat> {
    let mut v = Vec::new();
    for (_, programm, symbol) in eintraege("") {
        match ordner_von(programm) {
            Some(o) => v.extend(eintraege(o).iter().take(4).map(|e| (e.2, KLEIN, false))),
            None => v.push((symbol, SYMBOL, true)),
        }
    }
    v
}

/// Ein Bild davon in den gemeinsamen Zwischenspeicher legen.
pub fn vorladen((i, g, platte): Vorrat) {
    let _ = if platte { crate::symbole::bereit(i, g) } else { crate::symbole::bereit_ohne_platte(i, g) };
}

fn ordnerbild(ordner: &str) -> Zellbild {
    Zellbild::Ordner(eintraege(ordner).iter().take(4).map(|e| crate::symbole::bereit_ohne_platte(e.2, KLEIN)).collect())
}

/// So oft hat das Menü seine erste Seite selbst gezeichnet, statt das fertige
/// Bild einzusetzen (für Tests).
pub static SELBST: AtomicU32 = AtomicU32::new(0);

/// Liefert, wie lange Platte, Symbole holen und Zellen brauchten (µs).
fn zeichnen(a: &mut Ansicht, k: Option<&Kulisse>) -> [u32; 3] {
    if kern::thema::oldschool() {
        crate::alt::menue_zeichnen(&a.eintraege, K_EINTRAG);
        return [0; 3];
    }
    SELBST.fetch_add(u32::from(a.ordner.is_empty()), R);
    sys::neuzeichnen(1);
    sys::fenster((FW - 1) as u32, (FH - 1) as u32, 0x01_000000, 0, Some(NAME));
    let zeiten = bild_malen(a, k, &mut |f| _ = sys::malen(f));
    ziele_setzen(a);
    if !a.ordner.is_empty() {
        a.mit_ordner(k, |r, lauf, malen| r.zeichnen(lauf, malen));
    }
    sys::neuzeichnen(2);
    zeiten
}

/// Das Bild des Menüs, Portion für Portion.
fn bild_malen(a: &Ansicht, k: Option<&Kulisse>, malen: &mut Malen<'_>) -> [u32; 3] {
    let mut zeiten = [0u32; 3];
    let mut t0 = sys::zeit_ns();
    let mut messen = |i: usize| {
        let t = sys::zeit_ns();
        zeiten[i] += ((t - t0) / 1000) as u32;
        t0 = t;
    };
    let f = ui::farben();
    let (px, py, ..) = PLATTE;
    malen(&mut |z| {
        plattengrund(z, k);
        if a.ordner.is_empty() {
            let (x, y, w, h) = im_fenster(SUCHE);
            ui::z_schleier(z, (x, y, w, h), h / 2, f.fuellung);
            ui::z_zeichen(z, x + 22, y + h / 2, 20, Zeichen::Suche, f.text2);
            ui::z_text(z, x + 40, y + h / 2, w - 50, Schrift::Text, t("Search", "Suchen"), f.text2);
            for (l, was, name) in [(SPERREN, Zeichen::Schloss, t("Lock", "Sperren")), (RUHE, Zeichen::Mond, t("Sleep", "Ruhe"))] {
                let (x, y, w, h) = im_fenster(l);
                let b = kern::glatt::breite(Schrift::KleinFett, name).min(w - 34);
                let x0 = x + (w - b - 28) / 2;
                ui::z_zeichen(z, x0 + 10, y + h / 2, 20, was, f.text);
                ui::z_text(z, x0 + 26, y + h / 2, w - 34, Schrift::KleinFett, name, f.text);
            }
        } else {
            let (x, y, w, h) = im_fenster(ZURUECK);
            ui::z_rund(z, f, x + w / 2, y + h / 2, 18, Zeichen::Zurueck);
            ui::z_text(z, x + w + 8, y + h / 2, 300, Schrift::Titel, ordner_name(&a.ordner), f.text);
        }
    });
    messen(0);
    if !a.ordner.is_empty() {
        // (den Inhalt zeichnet [`Ansicht::mit_ordner`])
        return zeiten;
    }
    let mut zellen: Vec<Zelle<'_>> = Vec::with_capacity(SPALTEN as usize);
    for i in 0..a.eintraege.len() {
        zellen.push(a.zelle(i, zelle(0, stelle(&a.ordner, i).1).1 + py));
        // eine Reihe (alle auf einmal fasste der Heap des Menüs knapp)
        if zellen.len() >= SPALTEN as usize {
            messen(1);
            zellen_malen(&mut zellen, k, malen);
            messen(2);
        }
    }
    for (i, p) in a.spalte.iter().enumerate() {
        let (cx, y) = zelle(SPALTEN - 1, i as i32);
        let o = ordner_von(p).unwrap_or("mehr");
        zellen.push(Zelle { bild: ordnerbild(o), name: ordner_name(o), platz: 88, lage: (cx + px, y + py) });
    }
    messen(1);
    zellen_malen(&mut zellen, k, malen);
    messen(2);
    zeiten
}

/// Antippbare Stellen des Menüs; die im Ordner setzt [`Ansicht::mit_ordner`].
fn ziele_setzen(a: &Ansicht) {
    if !a.ordner.is_empty() {
        ui::ziel(K_ZURUECK, im_fenster(ZURUECK));
        sys::zurueck_setzen(K_ZURUECK);
        return;
    }
    ui::ziel(K_SUCHE, im_fenster(SUCHE));
    ui::ziel(K_SPERREN, im_fenster(SPERREN));
    ui::ziel(K_RUHE, im_fenster(RUHE));
    let stellen = (0..a.eintraege.len()).map(|i| stelle("", i)).chain((0..a.spalte.len() as i32).map(|i| (SPALTEN - 1, i)));
    for (i, (sp, ze)) in stellen.enumerate() {
        let (cx, y) = zelle(sp, ze);
        ui::ziel_in(K_EINTRAG + i as u32, (cx + PLATTE.0 - 43, y + PLATTE.1, 86, ZH - 2), sicht());
    }
}

/// Alles, was das Bild der ersten Seite ausmacht ausser dem Untergrund.
fn merkmale(a: &Ansicht) -> String {
    let mut s = crate::leiste::aussehen_stand().to_string();
    a.eintraege.iter().for_each(|e| s.push_str(&format!("|{}{}", e.0, e.2)));
    for o in a.spalte.iter().filter_map(|p| ordner_von(p)) {
        s.push_str(ordner_name(o));
        eintraege(o).iter().take(4).for_each(|e| s.push_str(&format!(",{}", e.2)));
    }
    s
}

/// Wozu ein Bild der ersten Seite über `b` passt.
fn merkmal(a: &Ansicht, b: &kern::grafik::Puffer) -> Merkmal {
    let m = merkmale(a);
    let (umstand, stand) = kern::glas::umstand(&m, (FW, FH));
    Merkmal { kennung: kern::glas::kennung(b, &m), umstand, stand, ..Merkmal::default() }
}

/// Das Menü aus dem gemerkten Bild (Z95); None, wenn es nicht passt. Sonst
/// die Zeiten (µs) für Fenster, Bild und den Rest.
fn fertig_zeichnen(a: &Ansicht, zu: Option<Merkmal>) -> Option<[u32; 3]> {
    let kennung = zu.map(|m| m.kennung).filter(|k| a.ordner.is_empty() && kern::glas::merkbild_da(*k))?;
    let t0 = sys::zeit_ns();
    sys::neuzeichnen(1);
    sys::fenster((FW - 1) as u32, (FH - 1) as u32, 0x01_000000, 0, Some(NAME));
    let t1 = sys::zeit_ns();
    sys::malen(|z| kern::glas::merkbild_malen(z, kennung)).filter(|da| *da)?;
    let t2 = sys::zeit_ns();
    ziele_setzen(a);
    sys::neuzeichnen(2);
    Some([t1 - t0, t2 - t1, sys::zeit_ns() - t2].map(|t| (t / 1000) as u32))
}

/// Das Bild der ersten Seite neben dem Schirm zeichnen und merken, solange
/// `ruhig`; true: Es ist fertig.
fn merkbild_malen(a: &Ansicht, k: &Kulisse, zu: Merkmal, ruhig: &dyn Fn() -> bool) -> bool {
    kern::glas::merkbild_zeichnen(zu, (FW as usize, FH as usize), &mut |z| {
        bild_malen(a, Some(k), &mut |f| {
            if ruhig() {
                f(z);
            }
        });
        ruhig()
    })
}

/// Das vorgezeichnete Bild sofort zeigen, wenn seither weder das Menü noch die
/// Fenster darunter anders sind. Unter dem Glas kann sich etwas geändert
/// haben: Das holt [`menu`] nach, sobald das Menü steht.
fn sofort_zeigen(a: &Ansicht) -> Option<(Merkmal, u32)> {
    let (umstand, stand) = kern::glas::umstand(&merkmale(a), (FW, FH));
    sys::neuzeichnen(1);
    let zu = kern::glas::merkbild_zeigen(Fuer::Menue, umstand, (FW, FH), NAME);
    if zu.is_some() {
        ziele_setzen(a);
    }
    sys::neuzeichnen(2);
    zu.map(|zu| (zu, stand))
}

/// Zeichnet die Taskleiste das Menü in Ruhe vor? Am Gerät ja; am PC schaltet
/// es der Test dafür ein (ein Programm mehr verschöbe die Nummern der anderen).
pub static VORZEICHNEN: AtomicBool = AtomicBool::new(cfg!(target_os = "espidf"));

/// Z122 (Dienst `@menubild`): das Bild der ersten Seite vorzeichnen. Unter dem
/// Glas liegt die Uhr des Schreibtischs, also passte das gemerkte Bild nur bis
/// zur nächsten Minute, und fast jedes Öffnen rechnete es neu (am Board
/// 200 ms). Ist ein Programm offen, dazu der Grund der Übersicht.
pub fn vorzeichnen() {
    if kern::thema::oldschool() {
        return;
    }
    // Ein Tipp geht vor: den Rest dann nicht mehr zeichnen. Und ein Finger, der
    // gerade etwas zieht (am Waveshare brauchten die ersten Bilder sonst 25 bis
    // 32 statt 15 ms, K362)
    let tipps = kern::fenster::BERUEHRT.load(R);
    let ruhig = || kern::fenster::BERUEHRT.load(R) == tipps && sys::eingabe::beruehrung().is_none();
    erste_seite(&ruhig);
    if ruhig() && !crate::leiste::programmfenster(kern::eigene_pid().unwrap_or(0)).is_empty() {
        crate::uebersicht::vorzeichnen(&ruhig);
    }
    if ruhig() {
        kern::ablegen::luft();
    } else {
        UNTERBROCHEN.store(true, R);
    }
}

/// Kam [`vorzeichnen`] ein Finger dazwischen? Dann steht es noch einmal an.
static UNTERBROCHEN: AtomicBool = AtomicBool::new(false);

fn erste_seite(ruhig: &dyn Fn() -> bool) {
    let t0 = sys::zeit_ns();
    let a = Ansicht::neu("");
    let merkmale = merkmale(&a);
    // (vor dem Abholen: Was sich danach ändert, fällt beim Öffnen auf)
    let (umstand, stand) = kern::glas::umstand(&merkmale, (FW, FH));
    if kern::glas::merkbild_steht(Fuer::Menue, umstand, stand) {
        return;
    }
    let Some(b) = sys::untergrund_solange(0, 0, FW, FH, ruhig) else { return };
    let zu = Merkmal { kennung: kern::glas::kennung(&b, &merkmale), umstand, stand, ..Merkmal::default() };
    if kern::glas::merkbild_gilt(zu) {
        return;
    }
    let Some(k) = Kulisse::neu(b, 0, 0, 18) else { return };
    let da = merkbild_malen(&a, &k, zu, ruhig);
    if kern::fenster::MESSEN.load(R) {
        sys::debug_text(&format!("Startmenü vorgezeichnet: {da}, {} ms", (sys::zeit_ns() - t0) / 1_000_000));
    }
}

/// Was unter dem Menü liegen kann und wann es sich zuletzt änderte.
#[derive(Default)]
pub(crate) struct Ruhe {
    stand: (u32, Vec<(usize, bool, bool)>, u32, u32),
    seit: u32,
    platz: bool,
    nochmal: u32,
    fertig: bool,
}

/// So lange (1/100 s) muss alles still sein: Übergänge sind dann vorbei, und
/// wer ein Programm schliesst, will oft gleich das nächste.
const RUHE_ZEIT: u32 = 40;
/// So lange höchstens, solange die Seite vorne sich noch vorbereitet.
const RUHE_LANG: u32 = 200;

impl Ruhe {
    /// Steht das Vorzeichnen gleich an?
    pub(crate) fn gleich(&self) -> bool {
        !self.fertig && sys::zeitzaehler().wrapping_sub(self.seit) < RUHE_LANG + RUHE_ZEIT
    }

    /// Bei jedem Durchgang der Taskleiste: Hat sich etwas geändert (der
    /// Schreibtisch mit seiner Uhr, Fenster, Aussehen, ein Tipp) und ist
    /// seither Ruhe, entsteht das Bild des Menüs neu.
    pub(crate) fn pruefen(&mut self, fenster: &[(usize, bool, bool)], aussehen: u32) {
        use crate::sperre::{GESPERRT, SCHLAEFT, SCHONER};
        if !VORZEICHNEN.load(R) || kern::thema::oldschool() {
            return;
        }
        let (jetzt, tipps) = (sys::zeitzaehler(), kern::fenster::BERUEHRT.load(R));
        // (nicht die Minute selbst: der Schreibtisch zeichnet sie erst danach)
        let unten = crate::widgets::GEZEICHNET.load(R);
        let s = &self.stand;
        if (s.0, s.2, s.3) != (unten, aussehen, tipps) || s.1 != fenster {
            *self = Ruhe { stand: (unten, fenster.to_vec(), aussehen, tipps), seit: jetzt, ..Ruhe::default() };
            return;
        }
        if UNTERBROCHEN.swap(false, R) {
            self.fertig = false;
        }
        if !self.fertig && (kern::blaettern::in_bewegung() || sys::eingabe::beruehrung().is_some()) {
            self.seit = jetzt;
        }
        let seit = jetzt.wrapping_sub(self.seit);
        if !self.platz && seit >= RUHE_ZEIT && !kern::start_laeuft() {
            self.platz = true;
            kern::ablegen::platz_fuer_vorn();
        } else if self.platz && self.nochmal < 2 && (kern::rollflaeche::ohne_grund().is_some() || seit >= (2 + self.nochmal) * RUHE_ZEIT && kern::rollflaeche::ohne_ring()) && !kern::start_laeuft() {
            // (sie entstand, während hier noch Platz wurde: Dann fehlt ihr das
            // Glas, oder es gab sie gar nicht. Ihr Programm versuchte es erst
            // nach 2 s wieder, und da nahm das Startmenü den Platz)
            self.nochmal += 1;
            kern::ablegen::platz_fuer_vorn();
        }
        let still = seit >= RUHE_ZEIT && (seit >= RUHE_LANG || !kern::rollflaeche::steht_an()) && sys::maus(2) == 0 && !kern::start_laeuft();
        if self.fertig || !still || MENUE_ZUSTAND.load(R) != MENUE_SCHLIESST || GESPERRT.load(R) || SCHONER.load(R) || SCHLAEFT.load(R) {
            return;
        }
        self.fertig = true;
        // (vor dem Menü: Ein Fenster zu verschieben kommt öfter vor)
        kern::ablegen::hervorholen();
        // nur, wenn dafür nichts anderes weichen muss: Platz für das Programm,
        // das Bild und das, was unter dem Glas liegt
        let bild = 2 * kern::mass::display().anzahl(FW as usize, FH as usize).unwrap_or(0);
        let passt = || {
            let neu = if kern::glas::merkbild_kennung().is_some() { 0 } else { bild };
            kern::bereichspool::stand().is_none_or(|s| s.1 >= bild.max(700 * 1024) && s.0 >= bild + neu + 700 * 1024 + kern::blaettern::vorn_braucht())
        };
        // (das der Übersicht schon: Es entsteht danach wieder, wenn es passt)
        if (passt() || kern::glas::merkbild_uebersicht_weg() > 0 && passt()) && kern::glas::merkbild_passt(FW as usize, FH as usize) {
            shell::starten("@menubild");
        }
    }
}

/// Einträge des Kontextmenüs für ein Programm (`offen`: hat ein Fenster).
pub fn desktop_menue(da: bool, offen: bool) -> Vec<&'static str> {
    let mut v = vec![t("Open", "Öffnen"), if da { t("Remove from desktop", "Vom Desktop nehmen") } else { t("Add to desktop", "Auf den Desktop") }];
    v.extend(offen.then(|| t("New window", "Neues Fenster")));
    v.push(t("Cancel", "Abbrechen"));
    v
}

/// Z125: Kontextmenü für ein Programm; Some = öffnen (true: neues Fenster).
fn desktop_wahl(programm: &str) -> Option<bool> {
    let alle = shell::anwendungen();
    let a = alle.iter().find(|a| a.programm == programm)?;
    let offen = crate::leiste::offen(programm);
    let da = crate::ordner::auf_desktop(a);
    let m = sys::maus(0);
    match kolibri::dialog::kontextmenue((m >> 16) as i32, (m & 0xFFFF) as i32, &desktop_menue(da, offen)) {
        Some(0) => return Some(false),
        Some(2) if offen => return Some(true),
        Some(1) if da => {
            crate::ordner::vom_desktop(a);
        }
        Some(1) if crate::ordner::platz_fuer_neues() => {
            crate::ordner::legen(a, true);
            crate::notify::erledigt(&format!("{} {}", a.name(), t("is now on the desktop", "liegt jetzt auf dem Desktop")), "");
        }
        _ => {}
    }
    None
}

/// Startmenü.
pub fn menu() {
    let t0 = sys::zeit_ns();
    let mut a = Ansicht::neu(&kern::argumente());
    // Tasten, Knöpfe, Maus (Wischen in den Ordnern)
    sys::maske(0x27);
    sys::klappe();
    sys::startet_programme();
    let (_, sh) = bildschirm();
    // Stil „KolibriOS“: gewöhnliches Fenster; wechselt der Stil, während das
    // Menü offen ist, schliesst es (die Fenster sind verschieden gross)
    // Stil oder Design wechselt, solange es offen ist: zu – der Untergrund
    // stimmt nicht mehr
    let aussehen = || (kern::thema::STIL.load(R), ui::farben().dunkel);
    let beginn = aussehen();
    let alt = kern::thema::oldschool();
    let (px, py, pw, ph) = if alt { crate::alt::menue_lage(a.eintraege.len()) } else { PLATTE };
    let mut dahinter = shell::dahinter();
    let ta = sys::zeit_ns();
    let sofort = if alt || !a.ordner.is_empty() { None } else { sofort_zeigen(&a) };
    if let Some((zu, stand)) = sofort {
        sys::debug_text(&format!("Startmenü: sofort nach {} ms{}", (sys::zeit_ns() - t0) / 1_000_000, if zu.stand == stand { "" } else { ", das Glas folgt" }));
    }
    // Sein Bild ist noch zu merken (es war das gemerkte) oder das Glas zu
    // erneuern: gleich, wenn es steht und kein Finger darauf liegt
    let mut offen = sofort.map(|(zu, stand)| (sys::zeit_ns(), (zu.stand == stand).then_some(zu)));
    // Was unter dem Glas liegt: einmal beim Öffnen
    let mut bild = if alt || sofort.is_some() { None } else { sys::untergrund(0, 0, FW, FH) };
    let tb = sys::zeit_ns();
    let mut zu = bild.as_ref().map(|b| merkmal(&a, b));
    // weichgezeichnet erst, wenn wirklich gezeichnet wird
    let mut k: Option<Kulisse> = None;
    let weich = |bild: &mut Option<kern::grafik::Puffer>, k: &mut Option<Kulisse>| {
        if bild.is_none() && k.is_none() && !alt {
            *bild = sys::untergrund(0, 0, FW, FH);
        }
        if let Some(b) = bild.take() {
            *k = Kulisse::neu(b, 0, 0, 18);
        }
    };
    let t1 = sys::zeit_ns();
    let eigen = kern::eigene_tid();
    let mut gezeigt = sofort.is_some();
    // Fenster, deren Aktivierung ohne Tipp schon einmal abgewehrt wurde
    let mut abgewehrt: Vec<(usize, u32)> = Vec::new();
    // letzter Druck (globaler Tastenzustand, auch auf der Taskleiste)
    let mut letzter_druck: Option<u64> = None;
    // Taste beim Start als gedrückt annehmen: der Tipp auf den Startknopf
    // hält sie oft noch – erst ein neuer Druck zählt
    let mut war_unten = true;
    // direkt gestartet (nicht über den Startknopf): soll offen sein
    if !MENUE_ANGEFORDERT.swap(false, R) {
        MENUE_ZUSTAND.store(MENUE_OFFEN, R);
        if let Some(pid) = kern::eigene_pid() {
            MENUE_PID.store(pid, R);
        }
    }
    // Erst zu, dann starten (ein Tipp genau jetzt öffnet neu). Die Kulisse
    // braucht es nicht mehr: am Waveshare 1,4 MB, und neben Dateien und Uhr
    // fehlten dem Browser 0,7 (28.12.)
    let zu_und_starten = |p: &str, kulisse: (Option<kern::grafik::Puffer>, Option<Kulisse>)| {
        MENUE_ZUSTAND.store(MENUE_SCHLIESST, R);
        drop(kulisse);
        starten(p);
    };
    loop {
        // Startknopf noch einmal gedrückt: zu (atomar – ein Tipp genau jetzt
        // findet „schliesst“ und öffnet ein neues Menü)
        if MENUE_ZUSTAND.compare_exchange(MENUE_ZU_ANGEFORDERT, MENUE_SCHLIESST, R, R).is_ok() {
            return;
        }
        if aussehen() != beginn {
            MENUE_ZUSTAND.store(MENUE_SCHLIESST, R);
            return;
        }
        match sys::warte_ereignis_max(10) {
            1 => {
                let warten = sys::zeichnen_gewartet_us();
                let bereit = fertig_zeichnen(&a, zu);
                let zeiten = if let Some(z) = bereit {
                    z
                } else {
                    weich(&mut bild, &mut k);
                    let z = zeichnen(&mut a, k.as_ref());
                    if let Some(zu) = zu.filter(|_| a.ordner.is_empty()) {
                        sys::malen(|z| kern::glas::merkbild_setzen(z, zu));
                    }
                    z
                };
                if !gezeigt {
                    // Messwert fürs Board: wie lange das Menü auf sich warten lässt
                    let ms = |t: u64| t / 1_000_000;
                    // (Platte, Symbole holen, Zellen; war es bereit: Fenster,
                    // Bild, Rest)
                    let z = zeiten.map(|z| z / 1000);
                    sys::debug_text(&format!("Startmenü: {}+{}+{}+{} ms, bereit {}, gewartet {}, Teile {z:?}", ms(ta - t0), ms(tb - ta), ms(t1 - tb), ms(sys::zeit_ns() - t1), bereit.is_some(), sys::zeichnen_gewartet_us().saturating_sub(warten) / 1000));
                }
                gezeigt = true;
            }
            2 => {
                // Esc: zurück bzw. zu
                let c = sys::taste();
                if c & 0xFF == 0 && (c >> 8) & 0xFF == 27 {
                    if a.ordner.is_empty() || alt {
                        MENUE_ZUSTAND.store(MENUE_SCHLIESST, R);
                        return;
                    }
                    a = Ansicht::neu("");
                    weich(&mut bild, &mut k);
                    zeichnen(&mut a, k.as_ref());
                }
            }
            3 => {
                let k_id = sys::knopf_id();
                let (id, rechts) = (k_id >> 8, k_id & 2 != 0);
                match id {
                    1 => {
                        MENUE_ZUSTAND.store(MENUE_SCHLIESST, R);
                        return;
                    }
                    K_SUCHE => return zu_und_starten("@suche", (bild, k)),
                    K_SPERREN => return zu_und_starten("@sperren", (bild, k)),
                    K_RUHE => return zu_und_starten("@ruhe", (bild, k)),
                    K_ZURUECK => {
                        a = Ansicht::neu(ordner_weg(&a.ordner).last().map_or("", |w| w.0));
                        sys::uebergang(ZURUECK_WEG);
                        if fertig_zeichnen(&a, zu).is_none() {
                            weich(&mut bild, &mut k);
                            zeichnen(&mut a, k.as_ref());
                        }
                    }
                    _ => {
                        let i = id.wrapping_sub(K_EINTRAG) as usize;
                        let p = a.eintraege.get(i).map(|e| e.1).or_else(|| a.spalte.get(i.wrapping_sub(a.eintraege.len())).copied());
                        match p.map(|p| (p, ordner_von(p))) {
                            // jeder Ordner ist ein eigenes Fenster
                            Some((p, Some(_))) if alt => return zu_und_starten(p, (bild, k)),
                            Some((_, Some(o))) => {
                                a = Ansicht::neu(o);
                                sys::uebergang(-ZURUECK_WEG);
                                weich(&mut bild, &mut k);
                                zeichnen(&mut a, k.as_ref());
                            }
                            Some((p, None)) if rechts && !alt && shell::anwendungen().iter().any(|a| a.programm == p) => {
                                match desktop_wahl(p) {
                                    Some(false) => return zu_und_starten(p, (bild, k)),
                                    Some(true) => {
                                        MENUE_ZUSTAND.store(MENUE_SCHLIESST, R);
                                        drop((bild, k));
                                        return shell::neu_starten(p);
                                    }
                                    None => {}
                                }
                                // Tipps im Kontextmenü gelten nicht dem Menü
                                let _ = sys::maus(3);
                                war_unten = true;
                                continue;
                            }
                            Some((p, None)) => return zu_und_starten(p, (bild, k)),
                            None => {}
                        }
                    }
                }
            }
            6 => {
                if !alt && !a.ordner.is_empty() {
                    weich(&mut bild, &mut k);
                    a.mit_ordner(k.as_ref(), |r, lauf, malen| r.rollen(lauf, malen));
                } else {
                    sys::rollen();
                }
            }
            0 if gezeigt && !alt && shell::dahinter_neu(&mut dahinter) => {
                // (beide Bilder zugleich passen nicht in den Heap des Menüs)
                (bild, k, offen) = (None, None, None);
                if let Some(b) = sys::untergrund(0, 0, FW, FH) {
                    zu = a.ordner.is_empty().then(|| merkmal(&a, &b));
                    bild = Some(b);
                    weich(&mut bild, &mut k);
                    zeichnen(&mut a, k.as_ref());
                }
            }
            // (die Einblendung ist vorbei)
            0 if a.ordner.is_empty() && sys::maus(2) & 1 == 0 && offen.is_some_and(|(t, _)| sys::zeit_ns() - t > 350_000_000) => match offen.take() {
                Some((_, Some(m))) => {
                    zu = Some(m);
                    sys::malen(|z| kern::glas::merkbild_setzen(z, m));
                }
                _ => {
                    let tipps = kern::fenster::BERUEHRT.load(R);
                    let ruhig = || kern::fenster::BERUEHRT.load(R) == tipps;
                    if let Some(b) = sys::untergrund(0, 0, FW, FH) {
                        let m = merkmal(&a, &b);
                        k = Kulisse::neu(b, 0, 0, 18);
                        if k.as_ref().is_some_and(|k| merkbild_malen(&a, k, m, &ruhig)) {
                            zu = Some(m);
                            sys::malen(|z| kern::glas::merkbild_malen(z, m.kennung));
                        } else if ruhig() {
                            // (kein Platz für ein zweites Bild)
                            zeichnen(&mut a, k.as_ref());
                        }
                    }
                }
            },
            _ => {}
        }
        // Bits 0–4: Tasten jetzt (global, auch Taskleiste), Bit 8: Druck seit
        // dem letzten Abruf (an alle Programme ausser bei Ebene ≥ 1)
        let maus = sys::maus(3);
        let unten = maus & 1 != 0;
        if (unten && !war_unten) || maus & 1 << 8 != 0 {
            letzter_druck = Some(sys::zeit_ns());
        }
        war_unten = unten;
        // Tipp neben das Menü (auch auf den Desktop, Ebene −1, der nie aktiv
        // wird): zu. Die Tasten der Taskleiste nicht – dort schaltet der
        // Startknopf das Menü selbst, Einträge aktivieren ein Fenster (unten);
        // zwischen ihren Kapseln liegt wieder der Desktop. Auch ein langer
        // Druck; im Stil „KolibriOS“ gilt der wie früher dem, was darunter liegt.
        let daneben = if kern::thema::oldschool() { 1 << 8 } else { 3 << 8 };
        if maus & daneben != 0 && gezeigt {
            let p = sys::maus(0);
            let (x, y) = ((p >> 16) as i32, (p & 0xFFFF) as i32);
            let im_menue = x >= px && x < px + pw && y >= py && y < py + ph;
            let leiste = y >= sh - LEISTE_H && (kern::thema::oldschool() || kern::fenster::auf_knopf("@taskbar", x, y));
            if !leiste && !im_menue {
                sys::debug_text("Startmenü: zu, Tipp daneben");
                MENUE_ZUSTAND.store(MENUE_SCHLIESST, R);
                return;
            }
        }
        // Menü schliesst, sobald etwas anderes angetippt wird
        let aktiv = sys::system(7, 0);
        if gezeigt && eigen.is_some_and(|t| sys::system(21, t) != aktiv) && sys::fenster_liste().iter().any(|f| f.aktiv) {
            let liste = sys::fenster_liste();
            let Some(f) = liste.iter().find(|f| f.aktiv) else { continue };
            // Fokuswechsel ohne Tipp in den letzten 500 ms kommt nicht vom
            // Nutzer (neues Fenster eines langsam startenden Programms, oder
            // ein Programm holt sich nach vorn): Menü einmal je Fenster
            // wieder nach vorn, offen lassen. Extremtest X4: die Bild-Demo
            // wurde 77 ms nach dem Öffnen aktiv und schloss das Menü.
            // (Ein Wecker darf es: „Stopp“ läge sonst unter dem Menü)
            let vom_nutzer = crate::uhr::KLINGELN.load(R) != 0 || letzter_druck.is_some_and(|t| sys::zeit_ns().saturating_sub(t) < 500_000_000);
            if !vom_nutzer && !abgewehrt.contains(&(f.slot, f.pid)) {
                abgewehrt.push((f.slot, f.pid));
                sys::debug_text(&format!("Startmenü: {} wurde ohne Tipp aktiv – Menü bleibt vorn", f.titel));
                if let Some(t) = eigen {
                    sys::system(3, sys::system(21, t));
                }
                continue;
            }
            // im Log, welches Fenster den Fokus nahm
            sys::debug_text(&format!("Startmenü: zu, aktiv wurde {} (Slot {}, Ebene {})", f.titel, f.slot, f.ebene));
            MENUE_ZUSTAND.store(MENUE_SCHLIESST, R);
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(programm: &'static str, auf_desktop: bool) -> Anwendung {
        Anwendung { programm, titel: programm, titel_de: programm, symbol: 0, auf_desktop }
    }

    #[test]
    fn hauptmenue_hoechstens_15() {
        let mut alle: Vec<Anwendung> = ["info", "a", "b", "c", "d", "e", "f", "g", "h", "browser", "i", "j", "k", "l"].into_iter().map(|p| a(p, true)).collect();
        alle.push(a("radio", false));
        alle.push(a("rss", false));
        alle.push(a("@spiel_doom", true));
        // 14 Programme mit Symbol, dazu das erste beliebte
        let (h, m) = aufteilen(&alle);
        assert_eq!((h.len(), h[14].programm), (MENUE_MAX, "rss"));
        assert_eq!(m.iter().map(|a| a.programm).collect::<Vec<_>>(), ["radio"]);
        // zu viele mit Symbol: die letzten wandern nach „Mehr“
        alle.insert(0, a("x", true));
        alle.insert(0, a("y", true));
        let (h, m) = aufteilen(&alle);
        assert_eq!((h.len(), m.iter().map(|a| a.programm).collect::<Vec<_>>()), (MENUE_MAX, vec!["l", "radio", "rss"]));
    }

    /// Jedes Programm steht genau einmal im Menü oder in einem Ordner.
    #[test]
    fn alles_erreichbar() {
        let alle = crate::anwendungen();
        let (h, m) = aufteilen(&alle);
        for p in &alle {
            let n = usize::from(h.iter().any(|a| a.programm == p.programm)) + usize::from(m.iter().any(|a| a.programm == p.programm)) + usize::from(ist_spiel(p.programm));
            assert_eq!(n, 1, "{}", p.programm);
        }
        let spiele = alle.iter().filter(|a| ist_spiel(a.programm)).count();
        assert!((10..=18).contains(&spiele), "{spiele} Spiele: passen ohne Rollen");
    }

    #[test]
    fn raster_in_der_platte() {
        for i in 0..MENUE_MAX {
            let (s, z) = stelle("", i);
            let (cx, y) = zelle(s, z);
            assert!(s < SPALTEN - 1 && cx - 43 >= 0 && y + ZH <= PLATTE.3, "{i}");
        }
        let (cx, _) = zelle(SPALTEN - 1, 0);
        assert!(cx + 43 <= PLATTE.2);
    }
}
