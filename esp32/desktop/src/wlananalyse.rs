//! Z45: WLAN-Analyse – zeigt die Funknetze in der Umgebung, ohne selbst zu
//! senden (nur die Suche des Funkteils). Vier Reiter:
//!
//! - „Kanäle“: jedes Netz als Kurve über seinem Kanal (2,4 GHz, 20 MHz
//!   breit = ±2 Kanäle), Höhe = Signalstärke in dBm; grün hinterlegt der
//!   ruhigste der überlappungsfreien Kanäle 1, 6 und 11.
//! - „Liste“: Name, Kanal, Signal (dBm und Bögen), Sicherheit, Wi-Fi 6;
//!   das verbundene Netz ist markiert. Der Finger rollt die Liste.
//! - „Verlauf“: Signal der sechs stärksten Netze über die letzten 40
//!   Suchen (z. B. um den besten Platz für das Gerät zu finden).
//! - „Karte“ ([`crate::wlankarte`], Z88): Signal je Stelle der Wohnung.
//!
//! Gesucht wird alle 5 s, solange „Auto-Suche“ an ist; der Schalter hält die
//! Suche an und startet sie wieder. Versteckte Netze und mehrere Zugangspunkte
//! mit demselben Namen zählen mit (sie belegen den Kanal auch).
//! Ist der Funkteil noch nicht bereit (gleich nach dem Start braucht der C6
//! einige Sekunden – am Board gesehen), wartet die App und versucht es bei
//! jeder Suche wieder.

use kern::ordnen::Ordnen;
use crate::Satz;
use crate::ui::{self, Bildlauf, Lage, Schrift, Zeichen};
use crate::wlankarte::Neu;
use kern::grafik::{Zeichner, zu565};
use kern::sprache::t;
use kern::sys;
use kern::thema::Farben;
use kern::wlan::{self, Netz};
use std::cell::Cell;
use std::collections::VecDeque;

// Fenster (Bildschirmkoordinaten) – Arbeitsbereich 590 × 253
pub const FY: i32 = 4;
pub const FH: i32 = 306;

const REITER: Lage = (10, 6, 336, 44);
/// Auto-Suche an/aus
const AUTO: Lage = (408, 6, 168, 44);
const INHALT: Lage = (10, 58, 570, 192);
fn inhalt() -> Lage {
    let (x, y, b, h) = crate::kopf_breit(INHALT);
    (x, y, b, h + mehr())
}
/// So viel höher sind Diagramm und Liste (nicht im Stil „KolibriOS“).
pub(crate) fn mehr() -> i32 {
    crate::kopf_hoeher(14)
}
/// Zeile unter Diagramm und Liste
pub(crate) fn fuss_lage() -> Lage {
    crate::kopf_breit((10, 226 + mehr(), 570, 24))
}

/// Reiter: Kanäle, Liste, Verlauf, Karte
pub const K_REITER: u32 = 10;
pub const K_AUTO: u32 = 20;

/// Abstand der Suchen (Hundertstel)
pub const ABSTAND: u32 = 500;
/// Länge des Verlaufs (Suchen) und höchstens so viele Netze darin
pub const VERLAUF_LAENGE: usize = 40;
const VERLAUF_NETZE: usize = 32;
/// Zeilen der Liste (nicht antippbar, der Finger rollt)
const LISTE: Lage = (10, 82, 570, 142);
fn liste_lage() -> Lage {
    let (x, y, b, h) = crate::kopf_breit(LISTE);
    (x, y, b, h + mehr())
}
pub const LISTE_ZEILE_H: i32 = 34;

// Diagramm (Kanäle und Verlauf)
const PX: i32 = 54;
fn py() -> i32 {
    inhalt().1 + 8
}

/// Farben der Netze auf hellem und dunklem Grund: mindestens 3 : 1 zum Grund,
/// Nachbarn auch bei Farbfehlsichtigkeit zu unterscheiden. Der Name steht
/// immer dabei.
const FARBEN: [[u32; 8]; 2] = [
    [0x1F6FD6, 0xD9571A, 0x00927C, 0xB57A00, 0xD9508C, 0x0A7D1C, 0x6A4CE2, 0xD43538],
    [0x338CED, 0xE76624, 0x00A888, 0xD28E05, 0xE24D8B, 0x0AAC23, 0x9887EF, 0xEB6263],
];

static ZULETZT: crate::Textmerker = crate::Textmerker::neu();

/// Zustand für die Tests: „Netze N, Reiter R, Tipp K, Auto an|aus, Suchen S“.
pub fn zuletzt() -> String {
    ZULETZT.holen()
}

/// Belegung der Kanäle 1..=14 (Index = Kanal): jedes Netz belastet seinen
/// Kanal und die Nachbarn bis ±4 (22 MHz breit, 5 MHz Raster), nach
/// Abstand schwächer, mit seiner Stärke über −100 dBm.
pub fn kanal_last(netze: &[Netz]) -> [u32; 15] {
    let mut last = [0u32; 15];
    for n in netze {
        let k = n.kanal as i32;
        if !(1..=14).contains(&k) {
            continue;
        }
        let staerke = (n.rssi + 100).max(0) as u32;
        for (c, l) in last.iter_mut().enumerate().skip(1) {
            let d = (c as i32 - k).unsigned_abs();
            if d <= 4 {
                *l += staerke * (5 - d);
            }
        }
    }
    last
}

/// Ruhigster der überlappungsfreien Kanäle 1, 6, 11 (bei Gleichstand der
/// kleinere).
pub fn bester_kanal(netze: &[Netz]) -> u8 {
    let last = kanal_last(netze);
    [1u8, 6, 11].into_iter().min_by_key(|&k| last[k as usize]).unwrap_or(1)
}

/// Name zum Anzeigen (versteckte Netze ohne Namen).
pub fn anzeigename(n: &Netz) -> String {
    if n.ssid.is_empty() { t("(hidden)", "(versteckt)").to_string() } else { n.ssid.clone() }
}

/// Farbe je Netzname: in der Reihenfolge des ersten Funds (gleich in allen
/// Reitern und bleibt, solange das Programm läuft); `namen` wächst dabei.
pub fn farbe(namen: &mut Vec<String>, name: &str) -> u32 {
    let i = namen.iter().position(|s| s == name).unwrap_or_else(|| {
        namen.push(name.to_string());
        namen.len() - 1
    });
    let reihe = &FARBEN[usize::from(ui::farben().dunkel)];
    reihe[i % reihe.len()]
}

/// Neue Suche in den Verlauf: je Name der stärkste Wert (oder None, wenn
/// nicht gefunden); neue Namen beginnen mit Lücken. Höchstens
/// [`VERLAUF_LAENGE`] Einträge je Netz und [`VERLAUF_NETZE`] Netze (wer am
/// längsten fehlt, fällt heraus).
pub fn verlauf_eintragen(verlauf: &mut Vec<(String, VecDeque<Option<i32>>)>, netze: &[Netz]) {
    let laenge = verlauf.first().map_or(0, |(_, v)| v.len());
    for n in netze {
        let name = anzeigename(n);
        if !verlauf.iter().any(|(s, _)| *s == name) {
            verlauf.push((name, std::iter::repeat_n(None, laenge).collect()));
        }
    }
    for (name, werte) in verlauf.iter_mut() {
        let wert = netze.iter().filter(|n| anzeigename(n) == *name).map(|n| n.rssi).max();
        werte.push_back(wert);
        while werte.len() > VERLAUF_LAENGE {
            werte.pop_front();
        }
    }
    // zu viele Netze: die mit dem ältesten letzten Fund zuerst entfernen
    while verlauf.len() > VERLAUF_NETZE {
        let alter = |w: &VecDeque<Option<i32>>| w.iter().rev().position(Option::is_some).unwrap_or(usize::MAX);
        let i = (0..verlauf.len()).max_by_key(|&i| alter(&verlauf[i].1)).unwrap_or(0);
        verlauf.remove(i);
    }
}

struct Analyse {
    netze: Vec<Netz>,
    verlauf: Vec<(String, VecDeque<Option<i32>>)>,
    reiter: u8,
    auto: bool,
    lauf: Cell<Bildlauf>,
    /// Meldung; false = etwas ging nicht
    meldung: Option<(Satz, bool)>,
    /// Laufende Suche: Sie dauert Sekunden und geht neben dem Programm her,
    /// Reiter und Liste bleiben bedienbar.
    suche: Option<u32>,
    /// Wann die nächste beginnt (Zeitzähler, 1/100 s)
    naechste: u32,
    suchen: u32,
    /// Namen in der Reihenfolge des ersten Funds (für die Farben)
    namen: std::cell::RefCell<Vec<String>>,
    karte: crate::wlankarte::Karte,
}

const KARTE: u8 = 3;

impl Analyse {
    fn farbe(&self, name: &str) -> u32 {
        farbe(&mut self.namen.borrow_mut(), name)
    }
}

/// Höhe im Diagramm für dBm (−100 unten, −30 oben).
fn y_dbm(r: i32, ph: i32) -> i32 {
    let r = r.clamp(-100, -30);
    py() + ph - (r + 100) * ph / 70
}

/// Breite des Diagramms.
fn pw() -> i32 {
    let (x, _, b, _) = inhalt();
    x + b - 12 - PX
}

/// Karte mit Raster und dBm-Beschriftung links.
fn z_raster(z: &mut Zeichner<'_>, f: &Farben, karte_h: i32, ph: i32) {
    let (x, y, b, _) = inhalt();
    ui::z_karte(z, f, (x, y, b, karte_h));
    ui::z_rechts(z, PX - 8, py() + ph, 34, Schrift::Klein, "dBm", f.text2);
    let alt = kern::thema::oldschool();
    for (r, s) in [(-40, ["−40", "-40"]), (-60, ["−60", "-60"]), (-80, ["−80", "-80"])] {
        let y = y_dbm(r, ph);
        ui::z_linie(z, f, PX, y, pw());
        ui::z_rechts(z, PX - 8, y, 34, Schrift::Klein, s[usize::from(alt)], f.text2);
    }
    // Grundlinie etwas kräftiger
    z.haarschleier(PX, py() + ph, pw(), 1, f.text2, 16);
}

/// Kurve über den Spalten `x0..x1` mit der Oberkante `y(x)`: Linie 2 Punkte
/// dick und geglättet, darunter bis `unten` leicht getönt – gleichmässig oder
/// nach unten auslaufend.
pub(crate) fn z_kurve(z: &mut Zeichner<'_>, (x0, x1): (i32, i32), unten: i32, y: &dyn Fn(f32) -> f32, farbe: u32, auslaufend: bool) {
    if !z.p.mass().eins() {
        // dieselbe Kurve in Gerätepunkten
        return z.geraet(|z, l| {
            let f = l.mass.faktor();
            z_kurve_dick(z, (l.x(x0), l.x(x1)), l.y(unten), &|x| l.genau((0.0, y((x - l.genau((0.0, 0.0)).0) / f))).1, farbe, auslaufend, f)
        });
    }
    z_kurve_dick(z, (x0, x1), unten, y, farbe, auslaufend, 1.0);
}

/// Wie [`z_kurve`], `halb` = halbe Dicke der Linie; der Zeichner hat den
/// Massstab 1.
fn z_kurve_dick(z: &mut Zeichner<'_>, (x0, x1): (i32, i32), unten: i32, y: &dyn Fn(f32) -> f32, farbe: u32, auslaufend: bool, halb: f32) {
    let c = zu565(farbe);
    for x in x0..x1 {
        let (a, b) = (y(x as f32), y(x as f32 + 1.0));
        // halbe Dicke senkrecht gemessen: steile Stellen brauchen mehr
        let d = halb * (1.0 + (b - a) * (b - a)).sqrt();
        let (von, bis) = ((a + b) / 2.0 - d, ((a + b) / 2.0 + d).min(unten as f32));
        for zeile in von.floor() as i32..bis.ceil() as i32 {
            let deckung = bis.min(zeile as f32 + 1.0) - von.max(zeile as f32);
            z.mischen565_bei(x, zeile, c, (deckung * 32.0 + 0.5) as u32);
        }
        let ab = bis.ceil() as i32;
        if !auslaufend {
            z.schleier(x, ab, 1, unten - ab, farbe, 4);
            continue;
        }
        const STUFEN: i32 = 12;
        for s in 0..STUFEN {
            let (o, u) = (ab + (unten - ab) * s / STUFEN, ab + (unten - ab) * (s + 1) / STUFEN);
            z.schleier(x, o, 1, u - o, farbe, (STUFEN - s) as u32);
        }
    }
}

/// Namensschild im Kanaldiagramm: Mitte y, linke Kante, Breite, Name, Farbe.
struct Schild {
    cy: i32,
    x: i32,
    w: i32,
    name: String,
    farbe: u32,
}

/// Schilder über den Spitzen, das stärkste Netz zuerst; belegte Stellen
/// weichen nach oben, dann nach unten aus. Findet eines keinen Platz, entfällt
/// es (der Name steht in der Liste).
fn schilder(a: &Analyse, x_kanal: &dyn Fn(f32) -> i32, ph: i32) -> Vec<Schild> {
    let mut v: Vec<Schild> = Vec::new();
    let mut da: Vec<(&str, u8)> = Vec::new();
    for n in a.netze.iter().filter(|n| (1..=14).contains(&n.kanal)) {
        // mehrere Zugangspunkte eines Netzes auf einem Kanal: ein Schild
        if da.contains(&(n.ssid.as_str(), n.kanal)) && !n.ssid.is_empty() {
            continue;
        }
        da.push((&n.ssid, n.kanal));
        let name = kern::glatt::kuerzen(Schrift::Klein, &anzeigename(n), 104);
        let w = kern::glatt::breite(Schrift::Klein, &name) + 24;
        let x = (x_kanal(f32::from(n.kanal)) - w / 2).clamp(PX + 2, PX + pw() - w - 2);
        let spitze = (y_dbm(n.rssi, ph) - 13).max(py() + 6);
        let frei = |cy: i32| cy >= py() + 6 && cy <= py() + ph - 9 && !v.iter().any(|s| x < s.x + s.w + 4 && s.x < x + w + 4 && (cy - s.cy).abs() < 20);
        let Some(cy) = [0, -20, 20, -40, 40, -60, 60].into_iter().map(|d| spitze + d).find(|&cy| frei(cy)) else { continue };
        v.push(Schild { cy, x, w, farbe: a.farbe(&anzeigename(n)), name });
    }
    v
}

fn kanaele_zeichnen(a: &Analyse) {
    let f = ui::farben();
    let ph = 128 + mehr();
    let hoechster = a.netze.iter().map(|n| n.kanal).filter(|k| *k <= 14).max().unwrap_or(13).max(13);
    // Kanal c (auch Bruchteile) → x: zwei Kanäle Rand auf jeder Seite, so
    // breit ist ein Netz
    let schritt = pw() as f32 / (f32::from(hoechster) + 3.0);
    let x_kanal = |c: f32| PX + ((c + 1.0) * schritt) as i32;
    let tipp = bester_kanal(&a.netze);
    let nummern: Vec<String> = (1..=hoechster).map(|c| c.to_string()).collect();
    // schwache zuerst, damit starke oben liegen
    let mut reihe: Vec<(u8, i32, u32)> = a.netze.iter().filter(|n| (1..=14).contains(&n.kanal)).map(|n| (n.kanal, y_dbm(n.rssi, ph), a.farbe(&anzeigename(n)))).collect();
    reihe.reverse();
    let schilder = schilder(a, &x_kanal, ph);
    let unten = py() + ph;
    sys::malen(|z| {
        z_raster(z, f, 162 + mehr(), ph);
        // Spalte des empfohlenen Kanals
        let (tx, tb) = (x_kanal(f32::from(tipp)), schritt as i32);
        ui::z_schleier(z, (tx - tb / 2, py() - 2, tb, ph + 24), 9, (f.gruen, if f.dunkel { 56 } else { 40 }));
        for (i, s) in nummern.iter().enumerate() {
            let (an, x) = (i + 1 == usize::from(tipp), x_kanal(i as f32 + 1.0));
            ui::z_mitte(z, x - 16, unten + 12, 32, if an { Schrift::KleinFett } else { Schrift::Klein }, s, if an { f.text } else { f.text2 });
        }
        for &(kanal, oben, farbe) in &reihe {
            let c = f32::from(kanal);
            let mitte = PX as f32 + (c + 1.0) * schritt;
            let hoch = (unten - oben) as f32;
            // Flanken weich, in der Mitte eben (20 MHz breit)
            let y = |x: f32| {
                let t = (2.0 - (x - mitte).abs() / schritt).clamp(0.0, 1.0);
                unten as f32 - hoch * t * t * (3.0 - 2.0 * t)
            };
            z_kurve(z, (x_kanal(c - 2.0), x_kanal(c + 2.0) + 1), unten, &y, farbe, false);
        }
        for s in &schilder {
            ui::z_schleier(z, (s.x, s.cy - 9, s.w, 18), 9, (f.grund, 236));
            ui::z_schleier(z, (s.x + 7, s.cy - 4, 8, 8), 4, (s.farbe, 256));
            ui::z_text(z, s.x + 19, s.cy, s.w - 20, Schrift::Klein, &s.name, f.text);
        }
    });
}

/// Spalten der Liste, ab ihrem Rand.
const SPALTEN: [i32; 4] = [32, 236, 292, 402];

fn liste_zeichnen(a: &Analyse) {
    let f = ui::farben();
    let (x, y, ..) = liste_lage();
    sys::malen(|z| {
        for (sx, s) in SPALTEN.into_iter().zip([t("Network", "Netz"), t("Ch.", "Kanal"), "Signal", t("Security", "Sicherheit")]) {
            ui::z_text(z, x + sx, y - 12, 100, Schrift::KleinFett, s, f.text2);
        }
    });
    mit_liste(a, |r, lauf, malen| r.zeichnen(lauf, malen));
}

/// Die Netze als Rollfläche.
fn mit_liste<R>(a: &Analyse, f: impl FnOnce(&ui::Rollbild<'_>, &mut Bildlauf, &mut dyn FnMut(&ui::Teil)) -> R) -> R {
    let l @ (x, y, b, h) = liste_lage();
    let r = ui::Rollbild::neu(l, a.netze.len() as i32 * LISTE_ZEILE_H).zeilen(0, LISTE_ZEILE_H).leiste((x + b - 3, y + 2, 3, h - 4), 0);
    let verbunden = wlan::verbunden_mit();
    let mut lauf = a.lauf.get();
    let e = f(&r, &mut lauf, &mut |teil| zeilen_malen(a, verbunden.as_deref(), teil));
    a.lauf.set(lauf);
    e
}

fn zeilen_malen(a: &Analyse, verbunden: Option<&str>, teil: &ui::Teil) {
    let f = ui::farben();
    let (x, _, b, _) = teil.sicht;
    for (i, y) in teil.zeilen(a.netze.len(), LISTE_ZEILE_H) {
        let n = &a.netze[i];
        let name = anzeigename(n);
        let farbe = a.farbe(&name);
        let ist = verbunden == Some(n.ssid.as_str()) && !n.ssid.is_empty();
        let (kanal, dbm) = (n.kanal.to_string(), crate::minus(&format!("{} dBm", n.rssi)));
        let cy = y + LISTE_ZEILE_H / 2;
        sys::malen(|z| {
            if ist {
                ui::z_schleier(z, (x, y + 1, b - 8, LISTE_ZEILE_H - 2), 11, (kern::thema::akzent(), if f.dunkel { 84 } else { 36 }));
            } else {
                ui::z_linie(z, f, x + 12, y + LISTE_ZEILE_H - 1, b - 32);
            }
            ui::z_schleier(z, (x + 14, cy - 5, 10, 10), 5, (farbe, 256));
            let nb = ui::z_text(z, x + SPALTEN[0], cy, 172, if ist { Schrift::TextFett } else { Schrift::Text }, &name, if n.ssid.is_empty() { f.text2 } else { f.text });
            if ist {
                ui::z_zeichen(z, x + SPALTEN[0] + nb + 13, cy, 16, Zeichen::Haken, kern::thema::akzent_text());
            }
            ui::z_text(z, x + SPALTEN[1], cy, 40, Schrift::Klein, &kanal, f.text);
            let bogen = [Zeichen::Wlan0, Zeichen::Wlan0, Zeichen::Wlan1, Zeichen::Wlan2, Zeichen::Wlan3][usize::from(wlan::balken(n.rssi).min(4))];
            ui::z_zeichen(z, x + SPALTEN[2] + 10, cy, 20, bogen, f.text);
            ui::z_text(z, x + SPALTEN[2] + 28, cy, 78, Schrift::Klein, &dbm, f.text);
            // was das Gerät nicht kann (z. B. WPA), fällt auf
            ui::z_text(z, x + SPALTEN[3], cy, 84, Schrift::Klein, n.sicherheit.name(), if n.sicherheit.unterstuetzt() { f.text } else { f.orange });
            if n.ax {
                ui::z_rechts(z, x + b - 20, cy, 64, Schrift::Klein, "Wi-Fi 6", f.text2);
            }
        });
    }
}

/// Die stärksten Netze der letzten Suche (für Verlauf und Legende).
fn staerkste(a: &Analyse, n: usize) -> Vec<String> {
    let mut namen: Vec<String> = Vec::new();
    for x in &a.netze {
        let s = anzeigename(x);
        if !namen.contains(&s) {
            namen.push(s);
        }
    }
    namen.truncate(n);
    namen
}

fn verlauf_zeichnen(a: &Analyse) {
    let f = ui::farben();
    let ph = 96 + mehr();
    let namen = staerkste(a, 6);
    let reihen: Vec<(&String, u32, Option<&VecDeque<Option<i32>>>, String)> = namen
        .iter()
        .map(|name| {
            let werte = a.verlauf.iter().find(|(s, _)| s == name).map(|(_, w)| w);
            let jetzt = werte.and_then(|w| w.back().copied().flatten()).map(|r| crate::minus(&r.to_string())).unwrap_or_default();
            (name, a.farbe(name), werte, jetzt)
        })
        .collect();
    let alt = crate::minus(&format!("-{} s", ABSTAND as usize / 100 * (VERLAUF_LAENGE - 1)));
    sys::malen(|z| {
        z_raster(z, f, 126 + mehr(), ph);
        ui::z_text(z, PX, py() + ph + 12, 100, Schrift::Klein, &alt, f.text2);
        ui::z_rechts(z, PX + pw(), py() + ph + 12, 100, Schrift::Klein, t("now", "jetzt"), f.text2);
        // das stärkste Netz zuletzt, damit es oben liegt
        for (k, (name, farbe, werte, jetzt)) in reihen.iter().enumerate().rev() {
            if let Some(werte) = werte {
                // neuester Wert rechts; Zehntelpunkte für den Strich
                let versatz = VERLAUF_LAENGE - werte.len();
                let punkt = |i: usize, r: i32| ((PX * 10) + (versatz + i) as i32 * (pw() * 10 - 40) / (VERLAUF_LAENGE as i32 - 1), y_dbm(r, ph) * 10);
                let mut vorher: Option<(i32, i32)> = None;
                for (i, w) in werte.iter().enumerate() {
                    let p = w.map(|r| punkt(i, r));
                    if let Some(p) = p {
                        z.strich(vorher.unwrap_or(p), p, 20, *farbe);
                    }
                    vorher = p;
                }
                // Punkt am neuesten Wert
                if let Some(p) = vorher {
                    ui::z_schleier(z, (p.0 / 10 - 4, p.1 / 10 - 4, 8, 8), 4, (*farbe, 256));
                }
            }
            // Legende: drei Spalten, zwei Zeilen
            let (x, y, ..) = inhalt();
            let (lx, cy) = (x + 12 + (k as i32 % 3) * 190, y + 126 + mehr() + 13 + (k as i32 / 3) * 18);
            ui::z_schleier(z, (lx, cy - 4, 8, 8), 4, (*farbe, 256));
            let b = ui::z_text(z, lx + 15, cy, 128, Schrift::Klein, name, f.text);
            ui::z_text(z, lx + 15 + b + 8, cy, 32, Schrift::Klein, jetzt, f.text2);
        }
    });
}

/// Zeile unter dem Diagramm: ruhigster Kanal, Zahl der Netze, Verbindung.
fn fuss_zeichnen(a: &Analyse) {
    let f = ui::farben();
    let l @ (x, y, b, h) = fuss_lage();
    if let Some((s, false)) = &a.meldung {
        ui::meldung(l, &s.text(), false);
        return;
    }
    let kanal = format!("{}: {}", t("Quietest channel", "Ruhigster Kanal"), bester_kanal(&a.netze));
    let rest = match &a.meldung {
        Some((s, _)) => s.text(),
        None => {
            let verbunden = wlan::verbunden_mit().map(|s| format!(", {} {s}", t("connected to", "verbunden mit"))).unwrap_or_default();
            format!("{}{verbunden}", crate::anzahl(a.netze.len(), ("network", "Netz"), ("networks", "Netze")))
        }
    };
    sys::malen(|z| {
        let cy = y + h / 2;
        ui::z_zeichen(z, x + 12, cy, 16, Zeichen::Haken, f.gruen);
        ui::z_text(z, x + 26, cy, 200, Schrift::KleinFett, &kanal, f.text);
        ui::z_rechts(z, x + b - 6, cy, 330, Schrift::Klein, &rest, f.text2);
    });
}

fn melden(a: &Analyse) {
    ZULETZT.setzen(&format!(
        "Netze {}, Reiter {}, Tipp {}, Auto {}, Suchen {}, oben {}",
        a.netze.len(),
        a.reiter,
        bester_kanal(&a.netze),
        if a.auto { "an" } else { "aus" },
        a.suchen,
        a.lauf.get().oben / LISTE_ZEILE_H
    ));
}

fn inhalt_zeichnen(a: &Analyse) {
    melden(a);
    if a.reiter == KARTE {
        a.karte.zeichnen();
        return;
    }
    if a.netze.is_empty() {
        let s = a.meldung.as_ref().map_or(String::new(), |(m, _)| m.text());
        let (was, titel, satz) = match &a.meldung {
            Some((_, true)) if !wlan::vorhanden() => (Zeichen::Funk, s.as_str(), t("This takes a few seconds after switching on.", "Das dauert nach dem Einschalten einige Sekunden.")),
            Some((_, true)) => (Zeichen::Suche, s.as_str(), ""),
            Some((_, false)) => (Zeichen::Warnung, s.as_str(), ""),
            None => (Zeichen::Funk, t("No networks found", "Keine Netze gefunden"), t("The next scan may find some.", "Vielleicht findet die nächste Suche welche.")),
        };
        crate::netzwerk::leerzustand(inhalt(), was, titel, satz, false);
        return;
    }
    match a.reiter {
        0 => kanaele_zeichnen(a),
        1 => liste_zeichnen(a),
        _ => verlauf_zeichnen(a),
    }
    fuss_zeichnen(a);
}

fn reiternamen() -> [&'static str; 4] {
    [t("Channels", "Kanäle"), t("List", "Liste"), t("History", "Verlauf"), t("Map", "Karte")]
}

/// Schalter „Auto-Suche“, bündig mit der Karte darunter
fn auto_lage() -> ui::Lage {
    if kern::thema::oldschool() { AUTO } else { crate::kopf_rechts((AUTO.0, AUTO.1, AUTO.2 + 4, AUTO.3)) }
}

fn zeichnen(a: &Analyse) {
    sys::neuzeichnen(1);
    let (fx, fw) = crate::breites_fenster();
    sys::fenster_fuellend((fx, FY, fw, FH + crate::hoeher(24)), 0xF0F0F0, t("Wi-Fi analyser", "WLAN-Analyse"));
    ui::seite();
    ui::reiter(K_REITER, crate::kopf_breit(REITER), &reiternamen(), a.reiter as usize);
    if a.reiter == KARTE {
        a.karte.knoepfe();
    } else {
        ui::schalter_zeile(K_AUTO, auto_lage(), t("Auto scan", "Auto-Suche"), a.auto, false);
    }
    inhalt_zeichnen(a);
    sys::zeichenflaeche_setzen((a.reiter == KARTE).then_some(crate::wlankarte::flaeche()));
    sys::neuzeichnen(2);
}

/// Nur der Inhalt (nach jeder Suche); Reiter und Schalter bleiben.
fn neu_zeichnen(a: &Analyse) {
    sys::neuzeichnen(3);
    ui::grund(inhalt());
    inhalt_zeichnen(a);
    sys::neuzeichnen(2);
}

/// Suche beginnen; das Ergebnis holt [`abholen`].
fn suchen(a: &mut Analyse) {
    let in_ = |n: u32| sys::zeitzaehler().wrapping_add(n);
    if !wlan::vorhanden() {
        a.naechste = in_(100);
        if a.meldung.is_none() {
            a.meldung = Some((Satz::neu("Wi-Fi is starting...", "WLAN startet..."), true));
            neu_zeichnen(a);
        }
        return;
    }
    a.naechste = in_(ABSTAND);
    if a.suche.is_some() {
        return;
    }
    a.suche = Some(wlan::suche_beginnen());
    a.meldung = Some((Satz::neu("Scanning...", "Suche..."), true));
    if a.netze.is_empty() {
        neu_zeichnen(a);
    } else {
        sys::neuzeichnen(3);
        ui::grund(fuss_lage());
        fuss_zeichnen(a);
        sys::neuzeichnen(2);
    }
}

/// Ist die Suche fertig? Dann zeigen, was sie fand.
fn abholen(a: &mut Analyse) {
    let Some(r) = a.suche.and_then(wlan::suche_ergebnis_alle) else { return };
    a.suche = None;
    a.naechste = sys::zeitzaehler().wrapping_add(ABSTAND);
    match r {
        Ok(mut n) => {
            n.ordnen_nach(|x, y| y.rssi.cmp(&x.rssi));
            verlauf_eintragen(&mut a.verlauf, &n);
            for x in &n {
                a.farbe(&anzeigename(x));
            }
            a.netze = n;
            a.lauf.get_mut().rollen(0, a.netze.len() as i32 * LISTE_ZEILE_H, liste_lage().3);
            a.meldung = None;
            a.suchen += 1;
            sys::debug_text(&format!("WLAN-Analyse: {} Netze, bester Kanal {}", a.netze.len(), bester_kanal(&a.netze)));
        }
        Err(e) => {
            _ = crate::wlan::mit_nummer("Suche fehlgeschlagen", e);
            a.meldung = Some((Satz::neu("Scan failed", "Suche fehlgeschlagen"), false));
        }
    }
    neu_zeichnen(a);
}

/// Ein Schritt im Reiter „Karte“; false = Programm schliessen. `signal`:
/// zuletzt gezeigtes Signal und wann.
fn karte_schritt(a: &mut Analyse, zug: &mut ui::Zug, signal: &mut (i32, u32)) -> bool {
    // (am Finger: mit jedem Bild ein Stück weiter)
    match if zug.aktiv() { sys::warte_bild() } else { sys::warte_ereignis_max(5) } {
        1 => {
            zeichnen(a);
            a.karte.strich_neu();
        }
        2 => while sys::taste() & 0xFF != 1 {},
        3 => match sys::knopf_id() >> 8 {
            1 => return false,
            id if (K_REITER..K_REITER + 4).contains(&id) => {
                a.karte.verlassen();
                a.reiter = (id - K_REITER) as u8;
                zeichnen(a);
                return true;
            }
            id => {
                a.karte.knopf(id);
                zeichnen(a);
            }
        },
        _ => {}
    }
    let vorher = a.karte.zahl();
    let mut neu = match zug.schritt(sys::maus(3)) {
        ui::Zugbild::Zieht(x, y) => a.karte.finger(Some((x, y))),
        ui::Zugbild::Los => a.karte.finger(None),
        ui::Zugbild::Nichts => Neu::Nichts,
    };
    match a.karte.takt() {
        Neu::Nichts if neu == Neu::Strich && !a.karte.strich_weiter() => neu = Neu::Alles,
        Neu::Nichts => {}
        weiter => neu = if neu == Neu::Nichts { weiter } else { Neu::Alles },
    }
    match neu {
        Neu::Nichts | Neu::Strich => {}
        Neu::Teil(l) => {
            sys::neuzeichnen(3);
            a.karte.teil_zeichnen(l);
            sys::neuzeichnen(2);
        }
        Neu::Alles => {
            if vorher != a.karte.zahl() {
                // auch die Knöpfe (jetzt gibt es etwas zurückzunehmen)
                zeichnen(a);
            } else {
                neu_zeichnen(a);
            }
            a.karte.strich_neu();
        }
    }
    // Signal unter der Karte einmal je Sekunde
    let jetzt = (wlan::zustand().rssi, sys::zeitzaehler());
    if !a.karte.misst() && !zug.aktiv() && jetzt.0 != signal.0 && jetzt.1.wrapping_sub(signal.1) >= 100 {
        *signal = jetzt;
        sys::neuzeichnen(3);
        ui::grund(fuss_lage());
        a.karte.fuss();
        sys::neuzeichnen(2);
    }
    true
}

/// Programm „wlananalyse“.
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn programm() {
    let mut a = Analyse { netze: Vec::new(), verlauf: Vec::new(), reiter: 0, auto: true, lauf: Default::default(), meldung: None, suche: None, naechste: 0, suchen: 0, namen: Default::default(), karte: Default::default() };
    // Neuzeichnen, Tasten, Knöpfe, Maus (Wischen in der Liste)
    // Finger nur, solange das Fenster vorn ist (Karte)
    sys::maske(0x8000_0027);
    zeichnen(&a);
    suchen(&mut a);
    let mut zug = ui::Zug::neu(crate::wlankarte::flaeche());
    let mut signal = (0, 0u32);
    loop {
        if a.reiter == KARTE {
            // Karte: keine Suche (sie stört die Messung), dafür der Finger
            if !karte_schritt(&mut a, &mut zug, &mut signal) {
                return;
            }
            a.naechste = sys::zeitzaehler().wrapping_add(ABSTAND);
            continue;
        }
        abholen(&mut a);
        // Frist schon vorbei (Differenz „negativ“): gleich suchen (Review Z51)
        let rest = a.naechste.wrapping_sub(sys::zeitzaehler());
        let faellig = rest == 0 || rest > u32::MAX / 2;
        if a.auto && faellig {
            suchen(&mut a);
        }
        let ereignis = match () {
            _ if a.suche.is_some() => sys::warte_ereignis_max(10),
            _ if a.auto => sys::warte_ereignis_max(rest.clamp(1, ABSTAND)),
            _ => sys::warte_ereignis(),
        };
        match ereignis {
            1 => zeichnen(&a),
            2 => {
                while sys::taste() & 0xFF != 1 {}
            }
            3 => match sys::knopf_id() >> 8 {
                1 => return,
                K_AUTO => {
                    a.auto = !a.auto;
                    ui::schalter_gleiten(auto_lage(), a.auto);
                    if a.auto {
                        suchen(&mut a);
                    }
                    zeichnen(&a);
                }
                id if (K_REITER..K_REITER + 4).contains(&id) => {
                    let neu = id - K_REITER;
                    ui::reiter_gleiten(K_REITER, crate::kopf_breit(REITER), &reiternamen(), a.reiter as usize, neu as usize);
                    a.reiter = neu as u8;
                    if a.reiter == KARTE {
                        a.karte.oeffnen();
                    }
                    zeichnen(&a);
                }
                _ => {}
            },
            _ => {}
        }
        // Wischen rollt die Liste
        if a.reiter != 1 || a.netze.is_empty() {
            sys::rollen();
        } else if mit_liste(&a, |r, lauf, malen| r.rollen(lauf, malen)) {
            melden(&a);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kern::wlan::Sicherheit;

    fn n(ssid: &str, rssi: i32, kanal: u8) -> Netz {
        Netz { ssid: ssid.into(), rssi, kanal, sicherheit: Sicherheit::Wpa2, ax: false }
    }

    #[test]
    fn kanaele_und_tipp() {
        // viel auf 1 und 6, nichts auf 11 → 11
        let netze = [n("a", -40, 1), n("b", -50, 6), n("c", -60, 3)];
        assert_eq!(bester_kanal(&netze), 11);
        let last = kanal_last(&netze);
        assert_eq!(last[1], 60 * 5 + 40 * 3, "a voll, c (Abstand 2) mit 3/5");
        assert_eq!(last[11], 0);
        // 11 stark belegt, 1 nur schwach → 1
        assert_eq!(bester_kanal(&[n("x", -30, 11), n("y", -45, 6), n("z", -95, 1)]), 1);
        // leer → 1; Kanal 14 und Unsinn stören nicht
        assert_eq!(bester_kanal(&[]), 1);
        assert_eq!(kanal_last(&[n("j", -50, 14), n("q", -50, 0)])[14], 50 * 5);
    }

    #[test]
    fn verlauf() {
        let mut v = Vec::new();
        verlauf_eintragen(&mut v, &[n("a", -50, 1), n("a", -45, 6)]);
        verlauf_eintragen(&mut v, &[n("b", -70, 1)]);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].1, [Some(-45), None], "stärkster Punkt, dann fehlend");
        assert_eq!(v[1].1, [None, Some(-70)], "neu mit Lücke");
        for _ in 0..50 {
            verlauf_eintragen(&mut v, &[n("a", -50, 1)]);
        }
        assert_eq!(v[0].1.len(), VERLAUF_LAENGE);
        // zu viele Namen: wer am längsten fehlt, fällt heraus
        for i in 0..40 {
            verlauf_eintragen(&mut v, &[n(&format!("n{i}"), -60, 6), n("a", -50, 1)]);
        }
        assert!(v.len() <= VERLAUF_NETZE);
        assert!(v.iter().any(|(s, _)| s == "a"), "a bleibt (immer gefunden)");
        assert!(!v.iter().any(|(s, _)| s == "b"), "b fällt heraus");
        assert_eq!(anzeigename(&n("", -50, 1)).starts_with('('), true);
        let mut namen = Vec::new();
        let f: Vec<u32> = ["a", "b", "a", "c"].iter().map(|s| farbe(&mut namen, s)).collect();
        assert_eq!((f[0], f[2]), (FARBEN[0][0], FARBEN[0][0]), "gleicher Name, gleiche Farbe");
        assert_eq!((f[1], f[3]), (FARBEN[0][1], FARBEN[0][2]), "neue Namen der Reihe nach");
    }
}
