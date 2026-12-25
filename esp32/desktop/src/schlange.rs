//! Schlange: Die Schlange läuft über ein Feld 24 × 12 und frisst Äpfel;
//! jeder Apfel macht sie länger und schneller. Gegen den Rand oder den
//! eigenen Körper ist das Spiel vorbei. Steuerung: Wischen in die neue
//! Richtung, Tippen neben den Kopf (die Schlange biegt dorthin ab), das
//! Steuerkreuz rechts oder Pfeiltasten; Leertaste oder Knopf „Pause“ hält
//! an. Rekord in den Einstellungen (`best_snake`).

use crate::konfig;
use crate::ui::{self, Art, Lage, Schrift, Zeichen, Zug, Zugbild};
use kern::grafik::{Clip, Ecken, Zeichner, zu565};
use kern::sprache::t;
use kern::sys;
use kern::thema::{Farben, Grundart, oldschool};
use std::collections::VecDeque;

// Fenster über die ganze Breite – Arbeitsbereich 630 × 259
pub const FX: i32 = 0;
pub const FY: i32 = 0;
pub const FW: i32 = 640;
pub const FH: i32 = 312;

pub const SPALTEN: i32 = 24;
pub const ZEILEN: i32 = 12;
/// Spielfeld (Arbeitsbereich-Koordinaten)
pub const BX: i32 = 10;
pub const BY: i32 = 14;
pub const ZELLE: i32 = 19;
const FELD: Lage = (BX, BY, SPALTEN * ZELLE, ZEILEN * ZELLE);
/// Ecken des Spielfelds
const ECKE: i32 = 10;
/// Spalte rechts: Punkte und Rekord, Pause und Neu, Steuerkreuz
const SX: i32 = BX + SPALTEN * ZELLE + 14;
const SW: i32 = 140;
const KNOPF_Y: i32 = BY + 42;
/// Steuerkreuz: drei Tasten von 44 mit 4 Abstand
const KREUZ: Lage = (SX, BY + ZEILEN * ZELLE - SW, SW, SW);
const TASTE: i32 = 44;
pub const K_PAUSE: u32 = 10;
pub const K_NEU: u32 = 11;

/// Schrittdauer am Anfang und kürzeste (Millisekunden)
const SCHRITT_MS: u64 = 170;
const SCHRITT_MIN_MS: u64 = 75;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Richtung {
    Hoch,
    Runter,
    Links,
    Rechts,
}

impl Richtung {
    fn d(self) -> (i32, i32) {
        match self {
            Richtung::Hoch => (0, -1),
            Richtung::Runter => (0, 1),
            Richtung::Links => (-1, 0),
            Richtung::Rechts => (1, 0),
        }
    }

    fn waagrecht(self) -> bool {
        matches!(self, Richtung::Links | Richtung::Rechts)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Zustand {
    Bereit,
    Laeuft,
    Pause,
    Vorbei,
}

/// Was ein Schritt geändert hat (zum Neuzeichnen einzelner Felder).
#[derive(Debug, Default, PartialEq)]
pub struct Schritt {
    pub kopf: (i32, i32),
    pub alter_kopf: (i32, i32),
    pub weg: Option<(i32, i32)>,
    pub apfel: Option<(i32, i32)>,
}

/// Spielstand (ohne Oberfläche – auch für Tests).
pub struct Spiel {
    /// Kopf vorne
    pub koerper: VecDeque<(i32, i32)>,
    pub richtung: Richtung,
    /// gewünschte Abbiegungen (höchstens zwei, für schnelle Wische)
    wunsch: VecDeque<Richtung>,
    pub apfel: (i32, i32),
    pub punkte: u32,
    pub zustand: Zustand,
    zufall: u32,
}

impl Spiel {
    pub fn neu(saat: u32) -> Spiel {
        let y = ZEILEN / 2;
        let mut s = Spiel {
            koerper: (0..3).map(|i| (SPALTEN / 2 - 4 - i, y)).collect(),
            richtung: Richtung::Rechts,
            wunsch: VecDeque::new(),
            apfel: (0, 0),
            punkte: 0,
            zustand: Zustand::Bereit,
            zufall: saat.max(1),
        };
        s.apfel_legen();
        s
    }

    fn zufall(&mut self) -> u32 {
        let mut x = self.zufall;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.zufall = x;
        x
    }

    fn apfel_legen(&mut self) {
        let frei: Vec<(i32, i32)> = (0..SPALTEN * ZEILEN).map(|i| (i % SPALTEN, i / SPALTEN)).filter(|p| !self.koerper.contains(p)).collect();
        if !frei.is_empty() {
            self.apfel = frei[self.zufall() as usize % frei.len()];
        }
    }

    pub fn kopf(&self) -> (i32, i32) {
        self.koerper[0]
    }

    /// Abbiegen wünschen (nur quer zur letzten Richtung); startet das Spiel.
    pub fn lenken(&mut self, r: Richtung) -> bool {
        if matches!(self.zustand, Zustand::Vorbei | Zustand::Pause) {
            return false;
        }
        let letzte = *self.wunsch.back().unwrap_or(&self.richtung);
        // am Anfang darf es auch geradeaus losgehen, nur nicht rückwärts
        let ok = r.waagrecht() != letzte.waagrecht() || (self.zustand == Zustand::Bereit && r == letzte);
        if !ok || self.wunsch.len() >= 2 {
            return false;
        }
        if !(self.zustand == Zustand::Bereit && r == letzte) {
            self.wunsch.push_back(r);
        }
        self.zustand = Zustand::Laeuft;
        true
    }

    /// Tipp auf Feld (x, y): zur Seite des Kopfs abbiegen, auf der getippt wurde.
    pub fn tippen(&mut self, x: i32, y: i32) -> bool {
        let letzte = *self.wunsch.back().unwrap_or(&self.richtung);
        let (kx, ky) = self.kopf();
        let r = if letzte.waagrecht() {
            if y < ky {
                Richtung::Hoch
            } else if y > ky {
                Richtung::Runter
            } else {
                return self.zustand == Zustand::Bereit && self.lenken(letzte);
            }
        } else if x < kx {
            Richtung::Links
        } else if x > kx {
            Richtung::Rechts
        } else {
            return false;
        };
        self.lenken(r)
    }

    /// Ein Schritt; `None`, wenn das Spiel nicht läuft.
    pub fn schritt(&mut self) -> Option<Schritt> {
        if self.zustand != Zustand::Laeuft {
            return None;
        }
        if let Some(r) = self.wunsch.pop_front() {
            self.richtung = r;
        }
        let (dx, dy) = self.richtung.d();
        let alter_kopf = self.kopf();
        let kopf = (alter_kopf.0 + dx, alter_kopf.1 + dy);
        let frisst = kopf == self.apfel;
        // Schwanz rückt weiter, wenn nicht gefressen wird – dann darf der Kopf auf sein Feld
        let schwanz = *self.koerper.back().unwrap_or(&kopf);
        let in_sich = self.koerper.iter().any(|&p| p == kopf && (frisst || p != schwanz));
        if kopf.0 < 0 || kopf.1 < 0 || kopf.0 >= SPALTEN || kopf.1 >= ZEILEN || in_sich {
            self.zustand = Zustand::Vorbei;
            return Some(Schritt { kopf: alter_kopf, alter_kopf, weg: None, apfel: None });
        }
        self.koerper.push_front(kopf);
        let mut s = Schritt { kopf, alter_kopf, weg: None, apfel: None };
        if frisst {
            self.punkte += 1;
            self.apfel_legen();
            s.apfel = Some(self.apfel);
        } else {
            s.weg = self.koerper.pop_back();
        }
        Some(s)
    }

    /// Dauer eines Schritts: mit jedem Apfel etwas schneller.
    pub fn schritt_ms(&self) -> u64 {
        SCHRITT_MS.saturating_sub(u64::from(self.punkte) * 4).max(SCHRITT_MIN_MS)
    }
}

static ZULETZT: crate::Textmerker = crate::Textmerker::neu();

/// Feste Saat für das erste Spiel (nur Tests; 0 = nach der Uhr).
pub static SAAT: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// Letzter Stand als Text („Laenge 3, Punkte 0, Rekord 0, Kopf 8/6, Bereit“).
pub fn zuletzt() -> String {
    ZULETZT.holen()
}

/// Mitte des Felds (Spalte, Zeile) – für Tests.
pub fn feld_mitte(x: i32, y: i32) -> (i32, i32) {
    (BX + x * ZELLE + ZELLE / 2, BY + y * ZELLE + ZELLE / 2)
}

/// Mitte einer Taste des Steuerkreuzes. Es sind keine Knöpfe des Kerns:
/// die melden sich erst beim Loslassen, hier zählt schon das Aufsetzen.
pub fn kreuz_mitte(r: Richtung) -> (i32, i32) {
    let (x, y, w, h) = KREUZ;
    let (dx, dy) = r.d();
    (x + w / 2 + dx * (TASTE + 4), y + h / 2 + dy * (TASTE + 4))
}

/// Richtung für den Finger auf dem Steuerkreuz: die nächste Seite, auch in
/// den Ecken; ganz in der Mitte keine.
fn kreuz_richtung(x: i32, y: i32) -> Option<Richtung> {
    let (dx, dy) = (x - KREUZ.0 - KREUZ.2 / 2, y - KREUZ.1 - KREUZ.3 / 2);
    match (dx.abs(), dy.abs()) {
        (a, b) if a.max(b) < 14 => None,
        (a, b) if a > b => Some(if dx > 0 { Richtung::Rechts } else { Richtung::Links }),
        _ => Some(if dy > 0 { Richtung::Runter } else { Richtung::Hoch }),
    }
}

fn feld_bei(x: i32, y: i32) -> Option<(i32, i32)> {
    let (fx, fy) = ((x - BX).div_euclid(ZELLE), (y - BY).div_euclid(ZELLE));
    (x >= BX && y >= BY && fx < SPALTEN && fy < ZEILEN).then_some((fx, fy))
}

// ---------------------------------------------- Bausteine der kleinen Spiele
// (auch für `paare` und `zahlenschieber`)

/// Beschriftung mit grossem Wert darunter; 34 hoch, `b` breit.
pub(crate) fn z_wert(z: &mut Zeichner<'_>, f: &Farben, (x, y, b): (i32, i32, i32), name: &str, wert: &str) {
    ui::z_text(z, x, y + 5, b, Schrift::Klein, name, f.text2);
    let gross = if oldschool() { Schrift::Riesig } else { Schrift::Gross };
    let stil = [gross, Schrift::Titel].into_iter().find(|&s| kern::glatt::breite(s, wert) <= b).unwrap_or(Schrift::Klein);
    ui::z_text(z, x, y + 25, b, stil, wert, f.text);
}

/// Spielfeld `feld` zurücktreten lassen und darauf eine Karte (Pause,
/// Spielende): Titel, eine Zeile und der Hauptknopf `id`.
pub(crate) fn spielkarte(id: u32, feld: Lage, ecke: i32, titel: &str, zeile: &str, knopf: &str) {
    let f = ui::farben();
    let (w, h) = (216, 128);
    let l = (feld.0 + (feld.2 - w) / 2, feld.1 + (feld.3 - h) / 2, w, h);
    sys::malen(|z| {
        ui::z_schleier(z, feld, ecke, (f.grund, 104));
        ui::z_glas(z, l, 18, &f.feld, None, (0, 0), true);
        ui::z_mitte(z, l.0 + 12, l.1 + 24, w - 24, Schrift::Titel, titel, f.text);
        ui::z_mitte(z, l.0 + 12, l.1 + 49, w - 24, Schrift::Klein, zeile, f.text2);
    });
    ui::knopf(id, (l.0 + 14, l.1 + h - 58, w - 28, 44), Art::Haupt, knopf);
}

// ------------------------------------------------------------- Spielfeld

/// Ecken des Felds `p`: die vier Eckfelder sind aussen rund.
fn ecken(p: (i32, i32)) -> Ecken {
    let r = |x: i32, y: i32| if p == (x, y) && !oldschool() { ECKE } else { 0 };
    Ecken { ol: r(0, 0), or: r(SPALTEN - 1, 0), ur: r(SPALTEN - 1, ZEILEN - 1), ul: r(0, ZEILEN - 1) }
}

/// Rasen auf Feld `p`: grün getöntes Glas, jedes zweite Feld etwas kräftiger
/// (hilft beim Zielen auf den Apfel).
fn rasen_malen(z: &mut Zeichner<'_>, f: &Farben, p: (i32, i32)) {
    let (x, y) = (BX + p.0 * ZELLE, BY + p.1 * ZELLE);
    let hell = (p.0 + p.1) % 2 == 0;
    if oldschool() {
        let c = match (f.dunkel, hell) {
            (false, true) => 0xDCEDC8,
            (false, false) => 0xD0E6B8,
            (true, true) => 0x2C3A2A,
            (true, false) => 0x334430,
        };
        z.fuellen565(x, y, ZELLE, ZELLE, zu565(c));
        return;
    }
    let (c, a) = if f.dunkel { (0x4FBF7C, if hell { 5 } else { 7 }) } else { (0x2E9E5A, if hell { 5 } else { 7 }) };
    let c = zu565(c);
    z.rund_mit(x, y, ZELLE, ZELLE, ecken(p), a, &|_| c);
}

fn apfel_malen(z: &mut Zeichner<'_>, p: (i32, i32)) {
    let (x, y) = (BX + p.0 * ZELLE, BY + p.1 * ZELLE);
    if oldschool() {
        for (dx, dy, w, h, c) in [(4, 6, 12, 10, 0xE53935), (6, 4, 8, 14, 0xE53935), (9, 1, 2, 5, 0x6D4C41), (11, 2, 4, 3, 0x43A047), (7, 7, 3, 3, 0xFF8A80)] {
            z.fuellen565(x + dx, y + dy, w, h, zu565(c));
        }
        return;
    }
    // Zehntelpunkte
    let (x, y) = (x * 10, y * 10);
    z.strich((x + 95, y + 50), (x + 104, y + 20), 16, 0x8A5A3C);
    z.strich((x + 118, y + 36), (x + 142, y + 26), 30, 0x4CB866);
    z.strich((x + 85, y + 109), (x + 105, y + 109), 120, 0xE5433D);
    z.strich((x + 68, y + 84), (x + 68, y + 84), 28, 0xFFA8A2);
}

/// Mitte von Feld `p` in Zehntelpunkten.
fn mitte10(p: (i32, i32)) -> (i32, i32) {
    (BX * 10 + p.0 * ZELLE * 10 + ZELLE * 5, BY * 10 + p.1 * ZELLE * 10 + ZELLE * 5)
}

/// Schlange auf Feld `nur` (None: ganz). Der Körper ist ein durchgehender
/// runder Strich von Feld zu Feld, 15 breit: Seine Kanten liegen genau auf
/// Bildpunkten, übereinander gezeichnete Stücke bleiben glatt.
fn schlange_malen(z: &mut Zeichner<'_>, f: &Farben, s: &Spiel, nur: Option<(i32, i32)>) {
    let tot = s.zustand == Zustand::Vorbei;
    let (kopf, koerper) = match (tot, f.dunkel) {
        (true, true) => (0x8A94A6, 0x6A7486),
        (true, false) => (0x6E7888, 0x98A1AF),
        (_, true) => (0x72DB9C, 0x3FAE6C),
        (_, false) => (0x187A3E, 0x3BAF68),
    };
    for (i, &p) in s.koerper.iter().enumerate().rev() {
        if nur.is_some_and(|n| n != p) {
            continue;
        }
        if oldschool() {
            z.fuellen565(BX + p.0 * ZELLE + 1, BY + p.1 * ZELLE + 1, ZELLE - 2, ZELLE - 2, zu565(if i == 0 { kopf } else { koerper }));
            continue;
        }
        let m = mitte10(p);
        for nachbar in [i.checked_sub(1), nur.map(|_| i + 1)].into_iter().flatten().filter_map(|j| s.koerper.get(j)) {
            z.strich(m, mitte10(*nachbar), 150, koerper);
        }
    }
    if nur.is_some_and(|n| n != s.kopf()) {
        return;
    }
    // Kopf mit Augen in Blickrichtung
    let (mx, my) = mitte10(s.kopf());
    if !oldschool() {
        z.strich((mx, my), (mx, my), 170, kopf);
    }
    let (dx, dy) = s.richtung.d();
    for seite in [-1, 1] {
        let (ax, ay) = (mx + dx * 22 + dy * 40 * seite, my + dy * 22 + dx * 40 * seite);
        z.strich((ax, ay), (ax, ay), 56, 0xFFFFFF);
        let (px, py) = (ax + dx * 9, ay + dy * 9);
        z.strich((px, py), (px, py), 28, 0x101624);
    }
}

/// Ein Feld neu: Grund, Rasen und was darauf liegt.
fn feld_malen(z: &mut Zeichner<'_>, f: &Farben, s: &Spiel, p: (i32, i32)) {
    let (x, y) = (BX + p.0 * ZELLE, BY + p.1 * ZELLE);
    let alt = z.clip;
    z.clip = alt.schnitt(Clip { x0: x + z.ox, y0: y + z.oy, x1: x + z.ox + ZELLE, y1: y + z.oy + ZELLE });
    kern::fenster::grund_malen(z, (x, y, ZELLE, ZELLE), Grundart::Grund);
    rasen_malen(z, f, p);
    if p == s.apfel {
        apfel_malen(z, p);
    }
    schlange_malen(z, f, s, Some(p));
    z.clip = alt;
}

/// Ganzes Spielfeld auf dem frischen Fenstergrund.
fn brett_malen(z: &mut Zeichner<'_>, f: &Farben, s: &Spiel) {
    for i in 0..SPALTEN * ZEILEN {
        rasen_malen(z, f, (i % SPALTEN, i / SPALTEN));
    }
    apfel_malen(z, s.apfel);
    schlange_malen(z, f, s, None);
}

// ---------------------------------------------------------------- Spalte

/// Punkte und Rekord.
fn punkte_zeichnen(s: &Spiel, rekord: u32) {
    let (punkte, rekord) = (s.punkte.to_string(), rekord.max(s.punkte).to_string());
    let f = ui::farben();
    let b = (SW - 8) / 2;
    ui::grund((SX, BY, SW, 36));
    sys::malen(|z| {
        z_wert(z, f, (SX, BY, b), t("Score", "Punkte"), &punkte);
        z_wert(z, f, (SX + b + 8, BY, b), t("Best", "Rekord"), &rekord);
    });
}

/// Steuerkreuz; `gedrueckt` = Taste unter dem Finger.
fn kreuz_zeichnen(s: &Spiel, gedrueckt: Option<Richtung>) {
    let f = ui::farben();
    let aktiv = matches!(s.zustand, Zustand::Bereit | Zustand::Laeuft);
    // auf festem weissem Grund sähe man weisse Tasten kaum
    let erhaben = oldschool() || kern::thema::klarheit(&f.fenster).is_some();
    let (x, y, w, h) = KREUZ;
    ui::grund((x - 4, y - 4, w + 8, h + 8));
    sys::malen(|z| {
        for (r, was) in [(Richtung::Hoch, Zeichen::Hoch), (Richtung::Runter, Zeichen::Runter), (Richtung::Links, Zeichen::Zurueck), (Richtung::Rechts, Zeichen::Vor)] {
            let (mx, my) = kreuz_mitte(r);
            let l = (mx - TASTE / 2, my - TASTE / 2, TASTE, TASTE);
            let farbe = if !aktiv {
                ui::z_schleier(z, l, TASTE / 2, (f.fuellung.0, f.fuellung.1 / 2));
                f.text3
            } else if gedrueckt == Some(r) {
                ui::z_schleier(z, l, TASTE / 2, (kern::thema::akzent(), 256));
                0xFFFFFF
            } else if erhaben {
                ui::z_perle(z, l, TASTE / 2, f.perle);
                f.text
            } else {
                ui::z_schleier(z, l, TASTE / 2, f.fuellung);
                f.text
            };
            ui::z_zeichen(z, mx, my, 24, was, farbe);
        }
    });
}

/// Stand für Tests und das Board-Log.
fn merken(s: &Spiel, rekord: u32) {
    let (kx, ky) = s.kopf();
    ZULETZT.setzen(&format!("Laenge {}, Punkte {}, Rekord {}, Kopf {kx}/{ky}, {:?}", s.koerper.len(), s.punkte, rekord.max(s.punkte), s.zustand));
}

/// „1 Punkt“, „12 Punkte“.
fn punkte_text(n: u32) -> String {
    format!("{n} {}", if n == 1 { t("point", "Punkt") } else { t("points", "Punkte") })
}

/// Ganzes Fenster (bei jedem neuen Zustand; während des Laufs nur die
/// geänderten Felder). `neuer_rekord`: Das beendete Spiel hat ihn gebracht.
fn zeichnen(s: &Spiel, rekord: u32, neuer_rekord: bool, gedrueckt: Option<Richtung>) {
    sys::neuzeichnen(1);
    sys::fenster((FX as u32) << 16 | (FW - 1) as u32, (FY as u32) << 16 | (FH - 1) as u32, 0x33 << 24 | 0xE8EAEE, 0, Some(t("Snake", "Schlange")));
    ui::seite();
    let f = ui::farben();
    sys::malen(|z| brett_malen(z, f, s));
    punkte_zeichnen(s, rekord);
    let b = (SW - 8) / 2;
    let pause = if s.zustand == Zustand::Pause { Zeichen::Start } else { Zeichen::Pause };
    let art = if matches!(s.zustand, Zustand::Laeuft | Zustand::Pause) { Art::Normal } else { Art::Aus };
    ui::knopf_mit(K_PAUSE, (SX, KNOPF_Y, b, 40), art, Some(pause), "");
    ui::knopf(K_NEU, (SX + b + 8, KNOPF_Y, b, 40), Art::Normal, t("New", "Neu"));
    kreuz_zeichnen(s, gedrueckt);
    sys::zeichenflaeche_setzen(Some(KREUZ));
    match s.zustand {
        Zustand::Laeuft => {}
        Zustand::Bereit => {
            let h = t("Swipe or tap to start", "Wischen oder tippen zum Start");
            sys::malen(|z| {
                let w = kern::glatt::breite(Schrift::Klein, h) + 28;
                let l = (BX + (FELD.2 - w) / 2, BY + 10 * ZELLE - 14, w, 28);
                ui::z_schleier(z, l, 14, (f.grund, 190));
                ui::z_mitte(z, l.0, l.1 + 14, w, Schrift::Klein, h, f.text2);
            });
        }
        Zustand::Pause => spielkarte(K_PAUSE, FELD, ECKE, "Pause", &punkte_text(s.punkte), t("Resume", "Weiter")),
        Zustand::Vorbei => {
            let zeile = if neuer_rekord {
                format!("{}, {}", punkte_text(s.punkte), t("new best", "neuer Rekord"))
            } else {
                format!("{}, {} {}", punkte_text(s.punkte), t("best", "Rekord"), rekord.max(s.punkte))
            };
            spielkarte(K_NEU, FELD, ECKE, t("Game over", "Vorbei"), &zeile, t("Play again", "Nochmal"));
        }
    }
    merken(s, rekord);
    sys::neuzeichnen(2);
}

/// Spielende: Rekord speichern (nur wenn verbessert – schont den Flash).
fn rekord_merken(s: &Spiel, rekord: &mut u32) {
    if s.punkte > *rekord {
        *rekord = s.punkte;
        if !konfig::rekord_schlange_setzen(s.punkte) {
            sys::debug_text("Schlange: Rekord nicht gespeichert");
        }
    }
}

/// Programm „schlange“.
pub fn programm() {
    let mut rekord = konfig::rekord_schlange();
    let saat = SAAT.swap(0, core::sync::atomic::Ordering::Relaxed);
    let mut s = Spiel::neu(if saat != 0 { saat } else { sys::zeitzaehler() ^ 0x9E37_79B9 });
    let mut naechster = sys::zeit_ns();
    let mut neuer_rekord = false;
    // Steuerkreuz: Finger verfolgen, Taste darunter hervorheben
    let mut zug = Zug::neu(KREUZ);
    let mut gedrueckt: Option<Richtung> = None;
    // ein Wisch lenkt einmal: weitere Bildlauf-Ereignisse derselben Bewegung
    // (bis 0,15 s Pause) zählen nicht – sonst könnte ein schräger Wisch
    // eine zweite, ungewollte Abbiegung vormerken (Review 18.12.)
    let mut wisch_t = 0u32;
    sys::maske(0xC000_0027);
    loop {
        let jetzt = sys::zeit_ns();
        let warten = if s.zustand == Zustand::Laeuft { (naechster.saturating_sub(jetzt) / 10_000_000).clamp(1, 20) as u32 } else { 100 };
        let vorher = s.zustand;
        let mut alles = false;
        let mut taste = gedrueckt;
        match sys::warte_ereignis_max(warten) {
            1 => alles = true,
            2 => loop {
                let c = sys::taste();
                if c & 0xFF == 1 {
                    break;
                }
                match (c >> 8) & 0xFF {
                    0xB0 => s.lenken(Richtung::Links),
                    0xB3 => s.lenken(Richtung::Rechts),
                    0xB2 => s.lenken(Richtung::Hoch),
                    0xB1 => s.lenken(Richtung::Runter),
                    0x20 => pause_umschalten(&mut s),
                    _ => false,
                };
            },
            3 => match sys::knopf_id() >> 8 {
                1 => {
                    rekord_merken(&s, &mut rekord);
                    return;
                }
                K_PAUSE => {
                    pause_umschalten(&mut s);
                }
                K_NEU => {
                    rekord_merken(&s, &mut rekord);
                    s = Spiel::neu(sys::zeitzaehler() ^ s.zufall);
                    alles = true;
                }
                _ => {}
            },
            6 => {
                // Steuerkreuz, Wischen (Bildlauf entgegen der Fingerbewegung)
                // oder Tippen
                let w = sys::maus(7);
                let (sx, sy) = ((w >> 16) as i16 as i32, w as i16 as i32);
                let m = sys::maus(3);
                match zug.schritt(m) {
                    Zugbild::Zieht(x, y) => {
                        taste = kreuz_richtung(x, y);
                        if let Some(r) = taste {
                            s.lenken(r);
                        }
                    }
                    Zugbild::Los => taste = None,
                    Zugbild::Nichts if sx != 0 || sy != 0 => {
                        let jetzt = sys::zeitzaehler();
                        let neu = jetzt.wrapping_sub(wisch_t) > 15;
                        wisch_t = jetzt;
                        let r = if sx.abs() > sy.abs() {
                            if sx < 0 { Richtung::Rechts } else { Richtung::Links }
                        } else if sy < 0 {
                            Richtung::Runter
                        } else {
                            Richtung::Hoch
                        };
                        if neu {
                            s.lenken(r);
                        }
                    }
                    Zugbild::Nichts if m & 3 << 8 != 0 => {
                        // Tippen oder Halten
                        if let Some((x, y)) = sys::druck_lage_holen().and_then(|(px, py)| feld_bei(px, py)) {
                            s.tippen(x, y);
                        }
                    }
                    Zugbild::Nichts => {}
                }
            }
            _ => {}
        }
        // Finger ausserhalb des Fensters gehoben: kein Ereignis
        if zug.aktiv() && sys::maus(2) & 1 == 0 {
            zug.schritt(0);
            taste = None;
        }
        if s.zustand == Zustand::Laeuft && vorher != Zustand::Laeuft {
            naechster = sys::zeit_ns() + s.schritt_ms() * 1_000_000;
        }
        if alles || vorher != s.zustand {
            zeichnen(&s, rekord, neuer_rekord, taste);
            if vorher != s.zustand {
                sys::debug_text(&format!("Schlange: {}", zuletzt()));
            }
        } else if taste != gedrueckt {
            kreuz_zeichnen(&s, taste);
        }
        gedrueckt = taste;
        if s.zustand == Zustand::Laeuft && sys::zeit_ns() >= naechster {
            naechster = naechster.max(sys::zeit_ns().saturating_sub(s.schritt_ms() * 1_000_000)) + s.schritt_ms() * 1_000_000;
            let alte_punkte = s.punkte;
            if let Some(sch) = s.schritt() {
                if s.zustand == Zustand::Vorbei {
                    neuer_rekord = s.punkte > rekord;
                    rekord_merken(&s, &mut rekord);
                    zeichnen(&s, rekord, neuer_rekord, gedrueckt);
                    sys::debug_text(&format!("Schlange: vorbei → {}", zuletzt()));
                } else {
                    // Schwanz: sein neues Ende ist wieder rund
                    let ende = s.koerper.back().copied();
                    let f = ui::farben();
                    sys::malen(|z| {
                        for p in [sch.weg, sch.apfel, ende, Some(sch.alter_kopf), Some(sch.kopf)].into_iter().flatten() {
                            feld_malen(z, f, &s, p);
                        }
                    });
                    if s.punkte != alte_punkte {
                        punkte_zeichnen(&s, rekord);
                    }
                    merken(&s, rekord);
                }
            }
        }
    }
}

fn pause_umschalten(s: &mut Spiel) -> bool {
    s.zustand = match s.zustand {
        Zustand::Laeuft => Zustand::Pause,
        Zustand::Pause => Zustand::Laeuft,
        z => z,
    };
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn laufen_fressen_wachsen() {
        let mut s = Spiel::neu(7);
        assert_eq!(s.schritt(), None, "steht bis zur ersten Eingabe");
        assert!(!s.lenken(Richtung::Links), "nicht rückwärts");
        assert!(s.lenken(Richtung::Rechts));
        let k = s.kopf();
        s.apfel = (k.0 + 1, k.1);
        let sch = s.schritt().unwrap();
        assert_eq!((sch.kopf, sch.weg, s.punkte, s.koerper.len()), ((k.0 + 1, k.1), None, 1, 4));
        assert!(!s.koerper.contains(&s.apfel), "neuer Apfel nicht auf der Schlange");
        assert!(s.schritt_ms() < SCHRITT_MS);
        let sch = s.schritt().unwrap();
        assert!(sch.weg.is_some(), "ohne Apfel rückt der Schwanz nach");
        assert_eq!(s.koerper.len(), 4);
    }

    #[test]
    fn wand_und_eigener_koerper() {
        let mut s = Spiel::neu(3);
        s.lenken(Richtung::Hoch);
        s.apfel = (0, ZEILEN - 1);
        for _ in 0..ZEILEN {
            s.schritt();
        }
        assert_eq!(s.zustand, Zustand::Vorbei, "Rand");
        assert!(!s.lenken(Richtung::Links));
        // Schlange der Länge 5 im Kreis: Kopf auf den eigenen Körper
        let mut s = Spiel::neu(3);
        s.koerper = [(5, 5), (4, 5), (4, 6), (5, 6), (6, 6)].into_iter().collect();
        s.apfel = (0, 0);
        s.richtung = Richtung::Rechts;
        s.zustand = Zustand::Laeuft;
        assert!(s.lenken(Richtung::Runter));
        s.schritt();
        assert_eq!(s.zustand, Zustand::Vorbei, "eigener Körper");
        // auf das Feld des Schwanzes darf der Kopf (er rückt im selben Schritt weiter)
        let mut s = Spiel::neu(3);
        s.koerper = [(5, 5), (4, 5), (4, 6), (5, 6)].into_iter().collect();
        s.apfel = (0, 0);
        s.zustand = Zustand::Laeuft;
        s.lenken(Richtung::Runter);
        s.schritt();
        assert_eq!(s.zustand, Zustand::Laeuft);
    }

    #[test]
    fn tippen_und_wuensche() {
        let mut s = Spiel::neu(5);
        let (kx, ky) = s.kopf();
        assert!(s.tippen(kx + 3, ky), "Tipp vor den Kopf startet geradeaus");
        assert!(s.tippen(kx, ky - 3), "Tipp über dem Kopf: hoch");
        assert!(s.lenken(Richtung::Links), "zweiter Wunsch quer zum ersten");
        assert!(!s.lenken(Richtung::Hoch), "höchstens zwei Wünsche");
        s.schritt();
        s.schritt();
        assert_eq!(s.richtung, Richtung::Links);
        assert_eq!(s.kopf(), (kx - 1, ky - 1));
        assert_eq!(feld_bei(feld_mitte(3, 4).0, feld_mitte(3, 4).1), Some((3, 4)));
        assert_eq!(feld_bei(BX + SPALTEN * ZELLE, BY), None);
    }

    #[test]
    fn steuerkreuz() {
        for r in [Richtung::Hoch, Richtung::Runter, Richtung::Links, Richtung::Rechts] {
            let (x, y) = kreuz_mitte(r);
            assert_eq!(kreuz_richtung(x, y), Some(r));
        }
        let (x, y, w, h) = KREUZ;
        assert_eq!(kreuz_richtung(x + w / 2 + 5, y + h / 2 - 5), None, "Mitte");
        assert_eq!(kreuz_richtung(x + w - 10, y + 2), Some(Richtung::Hoch), "Ecke: nächste Seite");
        assert!(x + w <= FW - 20 && y + h <= FH - 53 && KNOPF_Y + 40 < y);
    }

    /// Nur die geänderten Felder gezeichnet ergibt dasselbe wie alles neu.
    #[test]
    fn teilweise_wie_ganz_gezeichnet() {
        use kern::grafik::Puffer;
        let f = ui::farben();
        let ganz = |s: &Spiel| {
            let mut p = Puffer::neu(480, 250, f.grund);
            brett_malen(&mut Zeichner::neu(&mut p), f, s);
            p
        };
        let mut s = Spiel::neu(11);
        s.lenken(Richtung::Rechts);
        let mut p = ganz(&s);
        let mut kurven = 0;
        for schritt in 0..400 {
            // freies Nachbarfeld, das dem Apfel am nächsten liegt
            let (kx, ky) = s.kopf();
            let frei = [Richtung::Rechts, Richtung::Links, Richtung::Hoch, Richtung::Runter].into_iter().filter_map(|r| {
                let (x, y) = (kx + r.d().0, ky + r.d().1);
                let ok = (0..SPALTEN).contains(&x) && (0..ZEILEN).contains(&y) && !s.koerper.contains(&(x, y));
                ok.then_some(((x - s.apfel.0).abs() + (y - s.apfel.1).abs(), r))
            });
            if let Some((_, r)) = frei.min_by_key(|k| k.0)
                && s.lenken(r)
            {
                kurven += 1;
            }
            let Some(sch) = s.schritt() else { break };
            if s.zustand == Zustand::Vorbei {
                break;
            }
            let ende = s.koerper.back().copied();
            {
                let mut z = Zeichner::neu(&mut p);
                for q in [sch.weg, sch.apfel, ende, Some(sch.alter_kopf), Some(sch.kopf)].into_iter().flatten() {
                    feld_malen(&mut z, f, &s, q);
                }
            }
            let g = ganz(&s);
            if let Some(i) = (0..p.px.len()).find(|&i| p.px[i] != g.px[i]) {
                panic!("Schritt {schritt}: Bildpunkt {}/{} anders, Kopf {:?}, Länge {}", i % 480, i / 480, s.kopf(), s.koerper.len());
            }
        }
        assert!(kurven > 20 && s.koerper.len() > 20, "{kurven} Kurven, Länge {}", s.koerper.len());
    }
}
