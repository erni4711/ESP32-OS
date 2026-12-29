//! Schlange: Die Schlange läuft über ein Feld 24 × 12 und frisst Äpfel;
//! jeder Apfel macht sie länger und schneller. Gegen den Rand oder den
//! eigenen Körper ist das Spiel vorbei. Steuerung: Wischen in die neue
//! Richtung, Tippen neben den Kopf (die Schlange biegt dorthin ab), das
//! Steuerkreuz rechts oder Pfeiltasten; Leertaste oder Knopf „Pause“ hält
//! an. Sieht niemand mehr zu, macht sie von selbst Pause. Rekord in den
//! Einstellungen (`best_snake`).

use crate::konfig;
use crate::spielstand::{Stand, Uhr};
use crate::ui::{self, Art, Lage, Schrift, Zeichen, Zug, Zugbild};
use kern::grafik::{Clip, Ecken, Zeichner, zu565};
use kern::ordnen::Ordnen;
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
/// Zeilen; auf dem höheren Schirm des Guition eine mehr
pub fn zeilen() -> i32 {
    12 + crate::hoeher(24) / 24
}
/// Spielfeld (Arbeitsbereich-Koordinaten)
pub const BX: i32 = 10;
pub fn by() -> i32 {
    14 + crate::hoeher(24) / 8
}
pub const ZELLE: i32 = 19;
fn spielfeld() -> Lage {
    (BX, by(), SPALTEN * ZELLE, zeilen() * ZELLE)
}
/// Ecken des Spielfelds
const ECKE: i32 = 10;
/// Spalte rechts: Punkte und Rekord, Pause und Neu, Steuerkreuz
const SX: i32 = BX + SPALTEN * ZELLE + 14;
const SW: i32 = 140;
fn knopf_y() -> i32 {
    by() + 42
}
/// Steuerkreuz: drei Tasten von 44 mit 4 Abstand
fn kreuz() -> Lage {
    (SX, by() + zeilen() * ZELLE - SW, SW, SW)
}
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
#[derive(Clone, Copy, Debug, Default, PartialEq)]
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
        let y = zeilen() / 2;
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
        let frei: Vec<(i32, i32)> = (0..SPALTEN * zeilen()).map(|i| (i % SPALTEN, i / SPALTEN)).filter(|p| !self.koerper.contains(p)).collect();
        if !frei.is_empty() {
            self.apfel = frei[self.zufall() as usize % frei.len()];
        }
    }

    /// Läuft (oder pausiert) eine Partie, um die es schade wäre?
    fn angefangen(&self) -> bool {
        self.punkte > 0 && matches!(self.zustand, Zustand::Laeuft | Zustand::Pause)
    }

    /// Für die Datei: Richtung, Apfel, Körper; leer, wenn nichts angefangen ist.
    pub fn packen(&self) -> Vec<u8> {
        let mut v = Vec::new();
        if self.angefangen() {
            v.push(self.richtung as u8);
            v.extend([self.apfel].iter().chain(&self.koerper).flat_map(|p| [p.0 as u8, p.1 as u8]));
        }
        v
    }

    /// Weiter geht es in der Pause.
    pub fn auspacken(d: &[u8]) -> Option<Spiel> {
        let (&r, felder) = d.split_first()?;
        let mut p = felder.as_chunks::<2>().0.iter().map(|f| (i32::from(f[0]), i32::from(f[1])));
        let mut s = Spiel::neu(sys::zeitzaehler());
        s.apfel = p.next()?;
        s.koerper = p.collect();
        s.richtung = [Richtung::Hoch, Richtung::Runter, Richtung::Links, Richtung::Rechts][usize::from(r & 3)];
        s.punkte = s.koerper.len().checked_sub(3)? as u32;
        s.zustand = Zustand::Pause;
        // (der höhere Schirm hat eine Zeile mehr als der Stil „KolibriOS“)
        let passt = s.koerper.iter().chain([&s.apfel]).all(|p| p.0 < SPALTEN && p.1 < zeilen());
        passt.then_some(s)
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

    /// Wohin der Kopf schaut: nach einem Wisch gleich in die neue Richtung,
    /// auch wenn er erst mit dem nächsten Schritt abbiegt.
    fn blick(&self) -> Richtung {
        *self.wunsch.front().unwrap_or(&self.richtung)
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
        if kopf.0 < 0 || kopf.1 < 0 || kopf.0 >= SPALTEN || kopf.1 >= zeilen() || in_sich {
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
    (BX + x * ZELLE + ZELLE / 2, by() + y * ZELLE + ZELLE / 2)
}

/// Mitte einer Taste des Steuerkreuzes. Es sind keine Knöpfe des Kerns:
/// die melden sich erst beim Loslassen, hier zählt schon das Aufsetzen.
pub fn kreuz_mitte(r: Richtung) -> (i32, i32) {
    let (x, y, w, h) = kreuz();
    let (dx, dy) = r.d();
    (x + w / 2 + dx * (TASTE + 4), y + h / 2 + dy * (TASTE + 4))
}

/// Richtung für den Finger auf dem Steuerkreuz: die nächste Seite, auch in
/// den Ecken; ganz in der Mitte keine.
fn kreuz_richtung(x: i32, y: i32) -> Option<Richtung> {
    let (dx, dy) = (x - kreuz().0 - kreuz().2 / 2, y - kreuz().1 - kreuz().3 / 2);
    match (dx.abs(), dy.abs()) {
        (a, b) if a.max(b) < 14 => None,
        (a, b) if a > b => Some(if dx > 0 { Richtung::Rechts } else { Richtung::Links }),
        _ => Some(if dy > 0 { Richtung::Runter } else { Richtung::Hoch }),
    }
}

fn feld_bei(x: i32, y: i32) -> Option<(i32, i32)> {
    let (fx, fy) = ((x - BX).div_euclid(ZELLE), (y - by()).div_euclid(ZELLE));
    (x >= BX && y >= by() && fx < SPALTEN && fy < zeilen()).then_some((fx, fy))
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
    Ecken { ol: r(0, 0), or: r(SPALTEN - 1, 0), ur: r(SPALTEN - 1, zeilen() - 1), ul: r(0, zeilen() - 1) }
}

/// Rasen auf Feld `p`: grün getöntes Glas, jedes zweite Feld etwas kräftiger
/// (hilft beim Zielen auf den Apfel).
fn rasen_malen(z: &mut Zeichner<'_>, f: &Farben, p: (i32, i32)) {
    let (x, y) = (BX + p.0 * ZELLE, by() + p.1 * ZELLE);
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
    let (x, y) = (BX + p.0 * ZELLE, by() + p.1 * ZELLE);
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
    (BX * 10 + p.0 * ZELLE * 10 + ZELLE * 5, by() * 10 + p.1 * ZELLE * 10 + ZELLE * 5)
}

/// Zwischen zwei Schritten: Die Regeln sehen Kopf und Schwanz schon auf dem
/// nächsten Feld, zu sehen gleiten sie erst dorthin.
#[derive(Clone, Copy)]
struct Gleiten {
    sch: Schritt,
    /// Beginn des Schritts, seine Dauer (ns)
    ab: u64,
    dauer: u64,
    /// so weit ist er (0–1)
    q: f32,
}

impl Gleiten {
    /// Der Kopf verdeckt den Apfel fast: Jetzt ist er weg, der neue liegt da.
    fn gefressen(&self) -> bool {
        self.sch.apfel.is_none() || self.q > 0.7
    }
    /// Wo sich etwas bewegt.
    fn felder(&self, s: &Spiel) -> [Option<(i32, i32)>; 5] {
        [self.sch.weg, s.koerper.back().copied(), Some(self.sch.alter_kopf), Some(self.sch.kopf), self.sch.apfel]
    }
    /// Zehntelpunkt auf dem Weg von `a` nach `b`.
    fn bei(&self, a: (i32, i32), b: (i32, i32)) -> (i32, i32) {
        let (a, b) = (mitte10(a), mitte10(b));
        let v = |a: i32, b: i32| a + ((b - a) as f32 * self.q).round() as i32;
        (v(a.0, b.0), v(a.1, b.1))
    }
}

/// Schlange auf Feld `nur` (None: ganz). Der Körper ist ein durchgehender
/// runder Strich von Feld zu Feld, 15 breit: Seine Kanten liegen genau auf
/// Bildpunkten, übereinander gezeichnete Stücke bleiben glatt.
fn schlange_malen(z: &mut Zeichner<'_>, f: &Farben, s: &Spiel, nur: Option<(i32, i32)>, gleiten: Option<&Gleiten>) {
    let tot = s.zustand == Zustand::Vorbei;
    let (kopf, koerper) = match (tot, f.dunkel) {
        (true, true) => (0x8A94A6, 0x6A7486),
        (true, false) => (0x6E7888, 0x98A1AF),
        (_, true) => (0x72DB9C, 0x3FAE6C),
        (_, false) => (0x187A3E, 0x3BAF68),
    };
    // Kopf und Schwanz, wo sie zu sehen sind
    let (vorne, hinten) = match gleiten {
        Some(g) => (g.bei(g.sch.alter_kopf, g.sch.kopf), g.sch.weg.zip(s.koerper.back()).map(|(a, &b)| (g.bei(a, b), a, b))),
        None => (mitte10(s.kopf()), None),
    };
    if let Some((schwanz, _, ende)) = hinten.filter(|h| nur.is_none_or(|n| n == h.1 || n == h.2)) {
        z.strich(schwanz, mitte10(ende), 150, koerper);
    }
    let mitte = |i: usize, p: (i32, i32)| if i == 0 { vorne } else { mitte10(p) };
    for (i, &p) in s.koerper.iter().enumerate().rev() {
        // (unterwegs ist der Kopf auch noch auf dem Feld dahinter)
        if nur.is_some_and(|n| n != p) {
            continue;
        }
        if oldschool() {
            z.fuellen565(BX + p.0 * ZELLE + 1, by() + p.1 * ZELLE + 1, ZELLE - 2, ZELLE - 2, zu565(if i == 0 { kopf } else { koerper }));
            continue;
        }
        let m = mitte(i, p);
        for j in [i.checked_sub(1), nur.map(|_| i + 1)].into_iter().flatten() {
            if let Some(&nachbar) = s.koerper.get(j) {
                z.strich(m, mitte(j, nachbar), 150, koerper);
            }
        }
    }
    if nur.is_some_and(|n| n != s.kopf() && gleiten.is_none_or(|g| n != g.sch.alter_kopf)) {
        return;
    }
    // Kopf mit Augen in Blickrichtung
    let (mx, my) = vorne;
    if !oldschool() {
        z.strich((mx, my), (mx, my), 170, kopf);
    }
    let (dx, dy) = s.blick().d();
    for seite in [-1, 1] {
        let (ax, ay) = (mx + dx * 22 + dy * 40 * seite, my + dy * 22 + dx * 40 * seite);
        z.strich((ax, ay), (ax, ay), 56, 0xFFFFFF);
        let (px, py) = (ax + dx * 9, ay + dy * 9);
        z.strich((px, py), (px, py), 28, 0x101624);
    }
}

/// Ein Feld neu: Grund, Rasen und was darauf liegt.
fn feld_malen(z: &mut Zeichner<'_>, f: &Farben, s: &Spiel, p: (i32, i32), gleiten: Option<&Gleiten>) {
    let (x, y) = (BX + p.0 * ZELLE, by() + p.1 * ZELLE);
    let alt = z.clip;
    z.clip = alt.schnitt(Clip { x0: x + z.ox, y0: y + z.oy, x1: x + z.ox + ZELLE, y1: y + z.oy + ZELLE });
    kern::fenster::grund_malen(z, (x, y, ZELLE, ZELLE), Grundart::Grund);
    rasen_malen(z, f, p);
    if p == gleiten.filter(|g| !g.gefressen()).map_or(s.apfel, |g| g.sch.kopf) {
        apfel_malen(z, p);
    }
    schlange_malen(z, f, s, Some(p), gleiten);
    z.clip = alt;
}

/// Ganzes Spielfeld auf dem frischen Fenstergrund.
fn brett_malen(z: &mut Zeichner<'_>, f: &Farben, s: &Spiel) {
    for i in 0..SPALTEN * zeilen() {
        rasen_malen(z, f, (i % SPALTEN, i / SPALTEN));
    }
    apfel_malen(z, s.apfel);
    schlange_malen(z, f, s, None, None);
}

// ---------------------------------------------------------------- Spalte

/// Punkte und Rekord.
fn punkte_zeichnen(s: &Spiel, rekord: u32) {
    let (punkte, rekord) = (s.punkte.to_string(), rekord.max(s.punkte).to_string());
    let f = ui::farben();
    let b = (SW - 8) / 2;
    ui::grund((SX, by(), SW, 36));
    sys::malen(|z| {
        z_wert(z, f, (SX, by(), b), t("Score", "Punkte"), &punkte);
        z_wert(z, f, (SX + b + 8, by(), b), t("Best", "Rekord"), &rekord);
    });
}

/// Steuerkreuz; `gedrueckt` = Taste unter dem Finger.
fn kreuz_zeichnen(s: &Spiel, gedrueckt: Option<Richtung>) {
    let f = ui::farben();
    let aktiv = matches!(s.zustand, Zustand::Bereit | Zustand::Laeuft);
    // auf festem weissem Grund sähe man weisse Tasten kaum
    let erhaben = oldschool() || kern::thema::klarheit(&f.fenster).is_some();
    let (x, y, w, h) = kreuz();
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
    crate::anzahl(n as usize, ("point", "Punkt"), ("points", "Punkte"))
}

/// Der Satz auf dem Feld, ehe es losgeht, und seine Lage.
fn hinweis(s: &Spiel) -> (&'static str, Lage) {
    let h = t("Swipe or tap to start", "Wischen oder tippen zum Start");
    let w = kern::glatt::breite(Schrift::Klein, h) + 28;
    // nicht über den Apfel: dann steht der Satz oben statt unten
    let reihe = if (8..=11).contains(&s.apfel.1) { 2 } else { 10 };
    (h, (BX + (spielfeld().2 - w) / 2, by() + reihe * ZELLE - 14, w, 28))
}

fn pause_zeichnen(s: &Spiel) {
    let pause = if s.zustand == Zustand::Pause { Zeichen::Start } else { Zeichen::Pause };
    let art = if matches!(s.zustand, Zustand::Laeuft | Zustand::Pause) { Art::Normal } else { Art::Aus };
    ui::knopf_mit(K_PAUSE, (SX, knopf_y(), (SW - 8) / 2, 40), art, Some(pause), "");
}

/// Es geht los: Nur der Satz verschwindet, und Pause geht nun. Das ganze
/// Fenster neu zu zeichnen dauerte am Guition 86 ms, so lange stand der
/// erste Wisch ohne Antwort da.
fn loslaufen(s: &Spiel, rekord: u32, gedrueckt: Option<Richtung>) {
    sys::neuzeichnen(3);
    let satz = hinweis(s).1;
    sys::malen(|z| {
        // (die Wiese ist durchscheinend: Darunter bliebe der Satz stehen)
        ui::z_grund(z, satz);
        z.nur(satz, |z| brett_malen(z, ui::farben(), s));
    });
    pause_zeichnen(s);
    kreuz_zeichnen(s, gedrueckt);
    merken(s, rekord);
    sys::neuzeichnen(2);
}

/// Ganzes Fenster (bei jedem neuen Zustand; während des Laufs nur die
/// geänderten Felder). `neuer_rekord`: Das beendete Spiel hat ihn gebracht.
fn zeichnen(s: &Spiel, stand: &Stand, rekord: u32, neuer_rekord: bool, gedrueckt: Option<Richtung>) {
    sys::neuzeichnen(1);
    sys::fenster((FX as u32) << 16 | (FW - 1) as u32, (FY as u32) << 16 | (FH + crate::hoeher(24) - 1) as u32, 0x33 << 24 | 0xE8EAEE, 0, Some(t("Snake", "Schlange")));
    ui::seite();
    let f = ui::farben();
    sys::malen(|z| brett_malen(z, f, s));
    punkte_zeichnen(s, rekord);
    let b = (SW - 8) / 2;
    pause_zeichnen(s);
    ui::knopf(K_NEU, (SX + b + 8, knopf_y(), b, 40), Art::Normal, if stand.fragt(K_NEU) { t("Sure?", "Sicher?") } else { t("New", "Neu") });
    kreuz_zeichnen(s, gedrueckt);
    sys::zeichenflaeche_setzen(Some(kreuz()));
    // (wer auf das Feld tippt, lenkt dorthin)
    if matches!(s.zustand, Zustand::Bereit | Zustand::Laeuft) {
        let anzahl = (SPALTEN, zeilen());
        sys::tippfelder(&[kern::fenster::Tippfeld { lage: (BX, by(), ZELLE, ZELLE), schritt: (ZELLE, ZELLE), anzahl, rund: 4 }]);
    }
    match s.zustand {
        Zustand::Laeuft => {}
        Zustand::Bereit => {
            let (h, l) = hinweis(s);
            sys::malen(|z| {
                ui::z_schleier(z, l, 14, (f.grund, 190));
                ui::z_mitte(z, l.0, l.1 + 14, l.2, Schrift::Klein, h, f.text2);
            });
        }
        Zustand::Pause => spielkarte(K_PAUSE, spielfeld(), ECKE, "Pause", &punkte_text(s.punkte), t("Resume", "Weiter")),
        Zustand::Vorbei => {
            let zeile = if neuer_rekord {
                format!("{}, {}", punkte_text(s.punkte), t("new best", "neuer Rekord"))
            } else {
                format!("{}, {} {}", punkte_text(s.punkte), t("best", "Rekord"), rekord.max(s.punkte))
            };
            spielkarte(K_NEU, spielfeld(), ECKE, t("Game over", "Vorbei"), &zeile, t("Play again", "Nochmal"));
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
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn programm() {
    let mut rekord = konfig::rekord_schlange();
    let saat = SAAT.swap(0, core::sync::atomic::Ordering::Relaxed);
    let (mut stand, da) = Stand::laden("schlange");
    let mut s = match Spiel::auspacken(&da) {
        Some(da) if saat == 0 => da,
        _ => Spiel::neu(if saat != 0 { saat } else { sys::zeitzaehler() ^ 0x9E37_79B9 }),
    };
    let mut naechster = sys::zeit_ns();
    let mut neuer_rekord = false;
    // Steuerkreuz: Finger verfolgen, Taste darunter hervorheben
    let mut zug = Zug::neu(kreuz());
    let mut gedrueckt: Option<Richtung> = None;
    // ein Wisch lenkt einmal: weitere Bildlauf-Ereignisse derselben Bewegung
    // (bis 0,15 s Pause) zählen nicht – sonst könnte ein schräger Wisch
    // eine zweite, ungewollte Abbiegung vormerken (Review 18.12.)
    let mut wisch_t = 0u32;
    sys::maske(0xC000_0027);
    let mut gleiten: Option<Gleiten> = None;
    let mut punkte_offen = false;
    loop {
        let laeuft = s.zustand == Zustand::Laeuft;
        let (vorher, blick) = (s.zustand, s.blick());
        let mut alles = stand.frage_vorbei();
        let mut taste = gedrueckt;
        let ereignis = if laeuft && crate::bewegt() {
            sys::warte_bild()
        } else {
            sys::warte_ereignis_max(if laeuft { (naechster.saturating_sub(sys::zeit_ns()) / 10_000_000).clamp(1, 20) as u32 } else { 100 })
        };
        if stand.takt(&mut Uhr::default()) {
            if laeuft {
                s.zustand = Zustand::Pause;
            }
            stand.sichern(s.packen());
        }
        match ereignis {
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
                    stand.sichern(s.packen());
                    return;
                }
                K_PAUSE => {
                    pause_umschalten(&mut s);
                }
                K_NEU if !stand.darf(K_NEU, s.angefangen()) => {
                    // (während der Frage kriecht sie nicht weiter)
                    s.zustand = Zustand::Pause;
                    alles = true;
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
        if s.zustand != Zustand::Laeuft || alles {
            gleiten = None;
        }
        if s.zustand == Zustand::Laeuft && vorher != Zustand::Laeuft {
            // Am Anfang geht es gleich los, nach der Pause bleibt noch Zeit
            let warten = if vorher == Zustand::Bereit { 0 } else { s.schritt_ms() * 1_000_000 };
            naechster = warten + if crate::bewegt() { sys::bild_zeit() } else { sys::zeit_ns() };
        }
        if alles || vorher != s.zustand {
            if !alles && (vorher, s.zustand) == (Zustand::Bereit, Zustand::Laeuft) {
                loslaufen(&s, rekord, taste);
            } else {
                zeichnen(&s, &stand, rekord, neuer_rekord, taste);
            }
            if vorher != s.zustand {
                sys::debug_text(&format!("Schlange: {}", zuletzt()));
            }
        } else if taste != gedrueckt {
            kreuz_zeichnen(&s, taste);
        }
        gedrueckt = taste;
        let f = ui::farben();
        // Mit Bewegung rechnet alles mit der Zeit des nächsten Bilds: Der Kopf
        // geht ohne Halt von einem Schritt in den anderen
        let bewegt = crate::bewegt();
        let jetzt = if bewegt { sys::bild_zeit() } else { sys::zeit_ns() };
        let mut neu: Vec<(i32, i32)> = Vec::new();
        if blick != s.blick() {
            neu.push(s.kopf());
            neu.extend(gleiten.as_ref().map(|g| g.sch.alter_kopf));
        }
        if s.zustand == Zustand::Laeuft && jetzt >= naechster {
            // (was der vorige Schritt offen liess, zeigt sich jetzt fertig)
            if let Some(g) = gleiten.take() {
                neu.extend(g.felder(&s).into_iter().flatten());
            }
            let dauer = s.schritt_ms() * 1_000_000;
            let ab = naechster.max(jetzt.saturating_sub(dauer));
            naechster = ab + dauer;
            let alte_punkte = s.punkte;
            if let Some(sch) = s.schritt() {
                if s.zustand == Zustand::Vorbei {
                    neuer_rekord = s.punkte > rekord;
                    rekord_merken(&s, &mut rekord);
                    zeichnen(&s, &stand, rekord, neuer_rekord, gedrueckt);
                    sys::debug_text(&format!("Schlange: vorbei → {}", zuletzt()));
                } else {
                    let g = Gleiten { sch, ab, dauer, q: 1.0 };
                    if bewegt {
                        gleiten = Some(g);
                    } else {
                        // Schwanz: sein neues Ende ist wieder rund
                        neu.extend(g.felder(&s).into_iter().flatten());
                    }
                    punkte_offen |= s.punkte != alte_punkte;
                    merken(&s, rekord);
                }
            }
        }
        if s.zustand != Zustand::Laeuft {
            continue;
        }
        if let Some(g) = &mut gleiten {
            let q = if bewegt { (jetzt.saturating_sub(g.ab) as f32 / g.dauer as f32).min(1.0) } else { 1.0 };
            if q != g.q || !neu.is_empty() {
                g.q = q;
                neu.extend(g.felder(&s).into_iter().flatten());
            }
        }
        if !neu.is_empty() {
            neu.ordnen();
            neu.dedup();
            sys::neuzeichnen(3);
            sys::malen(|z| neu.iter().for_each(|&p| feld_malen(z, f, &s, p, gleiten.as_ref())));
            // (gezählt wird, wenn der Apfel auch zu sehen weg ist)
            if punkte_offen && gleiten.is_none_or(|g| g.gefressen()) {
                punkte_offen = false;
                punkte_zeichnen(&s, rekord);
            }
            sys::neuzeichnen(2);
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
    fn datei_hin_und_zurueck() {
        let mut s = Spiel::neu(7);
        assert!(s.packen().is_empty());
        s.lenken(Richtung::Hoch);
        let k = s.kopf();
        s.apfel = (k.0, k.1 - 1);
        s.schritt();
        let n = Spiel::auspacken(&s.packen()).unwrap();
        assert_eq!((n.koerper, n.richtung, n.apfel, n.punkte, n.zustand), (s.koerper.clone(), Richtung::Hoch, s.apfel, 1, Zustand::Pause));
        s.apfel = (3, zeilen());
        assert!(Spiel::auspacken(&s.packen()).is_none(), "neben dem Feld");
        assert!(Spiel::auspacken(&[0, 1, 1, 2, 2]).is_none(), "zu kurz");
    }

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
        s.apfel = (0, zeilen() - 1);
        for _ in 0..zeilen() {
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
        assert_eq!((s.blick(), s.richtung), (Richtung::Hoch, Richtung::Rechts), "sie schaut schon hin");
        assert!(s.lenken(Richtung::Links), "zweiter Wunsch quer zum ersten");
        assert!(!s.lenken(Richtung::Hoch), "höchstens zwei Wünsche");
        s.schritt();
        s.schritt();
        assert_eq!(s.richtung, Richtung::Links);
        assert_eq!(s.kopf(), (kx - 1, ky - 1));
        assert_eq!(feld_bei(feld_mitte(3, 4).0, feld_mitte(3, 4).1), Some((3, 4)));
        assert_eq!(feld_bei(BX + SPALTEN * ZELLE, by()), None);
    }

    #[test]
    fn steuerkreuz() {
        for r in [Richtung::Hoch, Richtung::Runter, Richtung::Links, Richtung::Rechts] {
            let (x, y) = kreuz_mitte(r);
            assert_eq!(kreuz_richtung(x, y), Some(r));
        }
        let (x, y, w, h) = kreuz();
        assert_eq!(kreuz_richtung(x + w / 2 + 5, y + h / 2 - 5), None, "Mitte");
        assert_eq!(kreuz_richtung(x + w - 10, y + 2), Some(Richtung::Hoch), "Ecke: nächste Seite");
        assert!(x + w <= FW - 20 && y + h <= FH - 53 && knopf_y() + 40 < y);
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
                let ok = (0..SPALTEN).contains(&x) && (0..zeilen()).contains(&y) && !s.koerper.contains(&(x, y));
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
            {
                // (unterwegs bleibt auch nichts stehen)
                let mut z = Zeichner::neu(&mut p);
                for q in [0.0, 0.4, 0.8, 1.0] {
                    let g = Gleiten { sch, ab: 0, dauer: 1, q };
                    for p in g.felder(&s).into_iter().flatten() {
                        feld_malen(&mut z, f, &s, p, Some(&g).filter(|_| q < 1.0));
                    }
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
