//! Solitär (Klondike, eine Karte ziehen): sieben Spalten, Stapel, Ablage
//! und vier Zielstapel (je Farbe einer, von Ass bis König).
//!
//! Bedienung per Finger: Stapel antippen = eine Karte ziehen (leer: Ablage
//! wieder umdrehen). Eine offene Karte antippen wählt sie (in einer Spalte
//! samt den Karten darauf) aus, danach das Ziel antippen. Dieselbe Karte
//! zweimal antippen legt sie selbst ab – zuerst auf den Zielstapel, sonst
//! auf die erste passende Spalte. „Zurück“ nimmt Züge zurück. Liegen alle
//! Karten offen und Stapel und Ablage sind leer, räumt das Spiel selbst ab.
//! Die kürzeste Zeit steht in den Einstellungen (`best_solitaire`).

use crate::konfig;
use crate::ui::{self, Art, Lage, Schrift, Zeichen};
use kern::grafik::{Ecken, Zeichner, zu565};
use kern::sprache::t;
use kern::sys;
use kern::thema::{Grundart, akzent, misch, oldschool};

// Fenster (Bildschirmkoordinaten) – Arbeitsbereich 610 × 253
pub const FX: i32 = 10;
pub const FY: i32 = 4;
pub const FW: i32 = 620;
pub const FH: i32 = 306;

/// Karten (Arbeitsbereich-Koordinaten)
pub const KW: i32 = 54;
pub const KH: i32 = 76;
/// Abstand der Spalten
const SP: i32 = 59;
const TX: i32 = 8;
const TY: i32 = 4;
/// Unterkante, bis zu der eine Spalte reichen darf
const UNTEN: i32 = 249;
/// Versatz verdeckter und (höchstens) offener Karten in einer Spalte
const ZU: i32 = 5;
const OFFEN: i32 = 24;
/// rechte Seite: oben Stapel und Ablage, darunter die Zielstapel 2 × 2
const RX: i32 = TX + 7 * SP + 5;
const RP: i32 = 60;
const ZEILE: i32 = KH + 4;
/// Spalte ganz rechts: Züge, Zeit, Bestzeit, darunter die Knöpfe
const SX: i32 = RX + 2 * RP + 4;
const SW: i32 = FW - 10 - SX - 8;
const KNOPF_H: i32 = 52;
const NEU_Y: i32 = TY + 3 * ZEILE - 4 - KNOPF_H;
const ZURUECK_Y: i32 = NEU_Y - KNOPF_H - 4;
const TEXT: Lage = (SX, TY, SW, ZURUECK_Y - TY - 4);
/// Gewonnen: Ergebnis mittig über den leeren Spalten
const ERGEBNIS: Lage = (TX + 64, TY + 14, 7 * SP - 5 - 128, 212);
pub const K_NEU: u32 = 10;
pub const K_ZURUECK: u32 = 11;
/// „Neues Spiel“ im Ergebnis
pub const K_NOCHMAL: u32 = 12;

/// höchstens so viele Züge lassen sich zurücknehmen
const VERLAUF: usize = 300;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Zustand {
    Bereit,
    Laeuft,
    Gewonnen,
}

/// Angetippte Stelle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ort {
    Stapel,
    Ablage,
    Ziel(usize),
    /// Spalte, Karte darin (None: leere Spalte oder darunter)
    Spalte(usize, Option<usize>),
}

/// Ausgewählte Karte(n).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Wahl {
    Ablage,
    Ziel(usize),
    /// Spalte, erste gewählte Karte (alle darüber liegenden gehen mit)
    Spalte(usize, usize),
}

/// Karte 0..52: Farbe = k / 13 (0 Herz, 1 Karo, 2 Pik, 3 Kreuz),
/// Wert = k % 13 + 1 (1 Ass … 13 König).
pub fn wert(k: u8) -> u8 {
    k % 13 + 1
}

pub fn farbe(k: u8) -> usize {
    usize::from(k / 13)
}

pub fn rot(k: u8) -> bool {
    k / 13 < 2
}

/// Alles, was ein Zug verändert (für „Zurück“ ganz gespeichert).
#[derive(Clone, Debug, PartialEq)]
pub struct Stand {
    pub stapel: Vec<u8>,
    pub ablage: Vec<u8>,
    pub ziele: [Vec<u8>; 4],
    /// (Karte, offen)
    pub spalten: [Vec<(u8, bool)>; 7],
    pub zuege: u32,
}

/// Spielstand (ohne Oberfläche – auch für Tests).
pub struct Spiel {
    pub st: Stand,
    pub wahl: Option<Wahl>,
    pub zustand: Zustand,
    /// Nach „Zurück“ räumt das Spiel nicht selbst ab (sonst legte es die
    /// zurückgenommene Karte sofort wieder hin) – bis zum nächsten Zug.
    pub abraeumen_ruht: bool,
    verlauf: Vec<Stand>,
    zufall: u32,
}

impl Spiel {
    pub fn neu(saat: u32) -> Spiel {
        let mut s = Spiel {
            st: Stand { stapel: Vec::new(), ablage: Vec::new(), ziele: Default::default(), spalten: Default::default(), zuege: 0 },
            wahl: None,
            zustand: Zustand::Bereit,
            abraeumen_ruht: false,
            verlauf: Vec::new(),
            // Saat mischen (benachbarte Saaten geben verschiedene Spiele), nie 0
            zufall: (saat ^ 0x9E37_79B9).wrapping_mul(0x85EB_CA6B).max(1),
        };
        let mut karten: Vec<u8> = (0..52).collect();
        for i in (1..karten.len()).rev() {
            let j = s.zufall() as usize % (i + 1);
            karten.swap(i, j);
        }
        for c in 0..7 {
            for j in 0..=c {
                let k = karten.pop().unwrap_or(0);
                s.st.spalten[c].push((k, j == c));
            }
        }
        s.st.stapel = karten;
        s
    }

    /// Fast gelöstes Spiel (nur Tests): je Farbe eine offene, absteigende
    /// Spalte (König unten, Ass oben), Stapel und Ablage leer – das Spiel
    /// räumt gleich selbst ab.
    pub fn fast_geloest() -> Spiel {
        let mut s = Spiel::neu(1);
        s.st = Stand { stapel: Vec::new(), ablage: Vec::new(), ziele: Default::default(), spalten: Default::default(), zuege: 0 };
        for f in 0..4u8 {
            s.st.spalten[usize::from(f)] = (0..13).rev().map(|w| (f * 13 + w, true)).collect();
        }
        s.zustand = Zustand::Laeuft;
        s
    }

    fn zufall(&mut self) -> u32 {
        // xorshift32
        let mut x = self.zufall;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.zufall = x;
        x
    }

    pub fn abgelegt(&self) -> usize {
        self.st.ziele.iter().map(Vec::len).sum()
    }

    fn passt_auf_spalte(&self, k: u8, c: usize) -> bool {
        match self.st.spalten[c].last() {
            None => wert(k) == 13,
            Some(&(o, true)) => rot(o) != rot(k) && wert(o) == wert(k) + 1,
            Some(_) => false,
        }
    }

    fn passt_auf_ziel(&self, k: u8, f: usize) -> bool {
        farbe(k) == f && self.st.ziele[f].len() + 1 == usize::from(wert(k))
    }

    /// Die Karten, die mit der Wahl bewegt würden (unterste zuerst).
    pub fn karten(&self, w: Wahl) -> Vec<u8> {
        match w {
            Wahl::Ablage => self.st.ablage.last().copied().into_iter().collect(),
            Wahl::Ziel(f) => self.st.ziele[f].last().copied().into_iter().collect(),
            Wahl::Spalte(c, i) => match self.st.spalten[c].get(i) {
                Some(&(_, true)) => self.st.spalten[c][i..].iter().map(|&(k, _)| k).collect(),
                _ => Vec::new(),
            },
        }
    }

    fn merken(&mut self) {
        if self.verlauf.len() >= VERLAUF {
            self.verlauf.remove(0);
        }
        self.verlauf.push(self.st.clone());
    }

    fn nach_zug(&mut self) {
        self.abraeumen_ruht = false;
        self.st.zuege += 1;
        self.zustand = if self.abgelegt() == 52 { Zustand::Gewonnen } else { Zustand::Laeuft };
    }

    /// Wahl `w` nach `nach` legen, wenn es die Regeln erlauben.
    pub fn bewegen(&mut self, w: Wahl, nach: Ort) -> bool {
        if self.zustand == Zustand::Gewonnen {
            return false;
        }
        let karten = self.karten(w);
        let Some(&k) = karten.first() else {
            return false;
        };
        let erlaubt = match nach {
            Ort::Ziel(f) => karten.len() == 1 && !matches!(w, Wahl::Ziel(_)) && self.passt_auf_ziel(k, f),
            Ort::Spalte(c, _) => !matches!(w, Wahl::Spalte(q, _) if q == c) && self.passt_auf_spalte(k, c),
            Ort::Stapel | Ort::Ablage => false,
        };
        if !erlaubt {
            return false;
        }
        self.merken();
        match w {
            Wahl::Ablage => {
                self.st.ablage.pop();
            }
            Wahl::Ziel(f) => {
                self.st.ziele[f].pop();
            }
            Wahl::Spalte(c, i) => {
                let s = &mut self.st.spalten[c];
                s.truncate(i);
                // oberste verdeckte Karte umdrehen
                if let Some(o) = s.last_mut() {
                    o.1 = true;
                }
            }
        }
        match nach {
            Ort::Ziel(f) => self.st.ziele[f].push(k),
            Ort::Spalte(c, _) => self.st.spalten[c].extend(karten.iter().map(|&k| (k, true))),
            Ort::Stapel | Ort::Ablage => {}
        }
        self.nach_zug();
        true
    }

    /// Selbst ablegen: zuerst auf den Zielstapel, sonst auf die erste
    /// passende Spalte (einen König, der schon unten liegt, nicht auf eine
    /// leere Spalte).
    pub fn selbst(&mut self, w: Wahl) -> bool {
        let karten = self.karten(w);
        let Some(&k) = karten.first() else {
            return false;
        };
        if karten.len() == 1 && self.bewegen(w, Ort::Ziel(farbe(k))) {
            return true;
        }
        for c in 0..7 {
            if self.st.spalten[c].is_empty() && matches!(w, Wahl::Spalte(_, 0)) {
                continue;
            }
            if self.bewegen(w, Ort::Spalte(c, None)) {
                return true;
            }
        }
        false
    }

    /// Stapel antippen: eine Karte ziehen oder die Ablage umdrehen.
    pub fn ziehen(&mut self) -> bool {
        if self.zustand == Zustand::Gewonnen || (self.st.stapel.is_empty() && self.st.ablage.is_empty()) {
            return false;
        }
        self.merken();
        match self.st.stapel.pop() {
            Some(k) => self.st.ablage.push(k),
            None => {
                self.st.stapel = self.st.ablage.drain(..).rev().collect();
            }
        }
        self.nach_zug();
        true
    }

    /// Letzten Zug zurücknehmen.
    pub fn zurueck(&mut self) -> bool {
        if self.zustand == Zustand::Gewonnen {
            return false;
        }
        match self.verlauf.pop() {
            Some(st) => {
                self.st = st;
                self.wahl = None;
                self.abraeumen_ruht = true;
                true
            }
            None => false,
        }
    }

    /// Eine Stelle antippen; true, wenn sich etwas geändert hat.
    pub fn tippen(&mut self, ort: Ort) -> bool {
        if self.zustand == Zustand::Gewonnen {
            return false;
        }
        let vorher = self.wahl;
        let karte = match ort {
            Ort::Stapel => {
                self.wahl = None;
                return self.ziehen() || vorher.is_some();
            }
            Ort::Ablage => Some(Wahl::Ablage),
            Ort::Ziel(f) => Some(Wahl::Ziel(f)),
            Ort::Spalte(c, Some(i)) => Some(Wahl::Spalte(c, i)),
            Ort::Spalte(_, None) => None,
        }
        .filter(|&w| !self.karten(w).is_empty());
        if let Some(sel) = vorher {
            self.wahl = None;
            if karte == Some(sel) {
                self.selbst(sel);
                return true;
            }
            if self.bewegen(sel, ort) {
                return true;
            }
        }
        self.wahl = karte;
        self.wahl != vorher
    }

    /// Zum Schluss selbst abräumen: alles offen, Stapel und Ablage leer –
    /// die kleinste passende Karte auf ihren Zielstapel (ein Zug je Aufruf).
    pub fn abraeumen(&mut self) -> bool {
        if self.zustand == Zustand::Gewonnen || self.abraeumen_ruht || !self.st.stapel.is_empty() || !self.st.ablage.is_empty() || self.st.spalten.iter().flatten().any(|&(_, offen)| !offen) {
            return false;
        }
        let beste = (0..7).filter_map(|c| self.st.spalten[c].last().map(|&(k, _)| (wert(k), c))).filter(|&(_, c)| {
            let k = self.st.spalten[c].last().map_or(0, |&(k, _)| k);
            self.passt_auf_ziel(k, farbe(k))
        });
        match beste.min() {
            Some((_, c)) => {
                self.wahl = None;
                let i = self.st.spalten[c].len() - 1;
                let k = self.st.spalten[c][i].0;
                self.bewegen(Wahl::Spalte(c, i), Ort::Ziel(farbe(k)))
            }
            None => false,
        }
    }

    /// Lage der Karten einer Spalte (Arbeitsbereich, y je Karte). Lange
    /// Spalten rücken die offenen Karten enger zusammen.
    pub fn spalte_ys(&self, c: usize) -> Vec<i32> {
        ys_von(&self.st.spalten[c])
    }

    /// Welche Stelle liegt bei (x, y) im Arbeitsbereich?
    pub fn ort_bei(&self, x: i32, y: i32) -> Option<Ort> {
        let in_karte = |kx: i32, ky: i32| x >= kx && x < kx + KW && y >= ky && y < ky + KH;
        if x >= TX && x < TX + 7 * SP && (x - TX) % SP < KW && (TY..UNTEN + 4).contains(&y) {
            let c = ((x - TX) / SP) as usize;
            let ys = self.spalte_ys(c);
            let i = (0..ys.len()).rev().find(|&i| y >= ys[i] && y < ys[i] + KH);
            return Some(Ort::Spalte(c, i));
        }
        if in_karte(RX, TY) {
            return Some(Ort::Stapel);
        }
        if in_karte(RX + RP, TY) {
            return Some(Ort::Ablage);
        }
        (0..4).find(|&f| in_karte(ziel_lage(f).0, ziel_lage(f).1)).map(Ort::Ziel)
    }

    /// Kurzer Stand (höchstens 64 Byte): „Laeuft, Zuege 12, St 23, Ab 1,
    /// Zi 1/0/0/0, Wahl S3.3“ (Wahl: - keine, A Ablage, Z2 Ziel, S Spalte.Karte).
    fn text(&self) -> String {
        let z: Vec<String> = self.st.ziele.iter().map(|v| v.len().to_string()).collect();
        let wahl = match self.wahl {
            None => "-".to_string(),
            Some(Wahl::Ablage) => "A".to_string(),
            Some(Wahl::Ziel(f)) => format!("Z{f}"),
            Some(Wahl::Spalte(c, i)) => format!("S{c}.{i}"),
        };
        format!("{:?}, Zuege {}, St {}, Ab {}, Zi {}, Wahl {wahl}", self.zustand, self.st.zuege, self.st.stapel.len(), self.st.ablage.len(), z.join("/"))
    }
}

/// y je Karte einer Spalte (siehe [`Spiel::spalte_ys`]).
fn ys_von(s: &[(u8, bool)]) -> Vec<i32> {
    let zu = s.iter().filter(|&&(_, o)| !o).count() as i32;
    let offen = s.len() as i32 - zu;
    let schritt = if offen > 1 { ((UNTEN - TY - zu * ZU - KH) / (offen - 1)).clamp(6, OFFEN) } else { OFFEN };
    let mut y = TY;
    s.iter()
        .map(|&(_, o)| {
            let jetzt = y;
            y += if o { schritt } else { ZU };
            jetzt
        })
        .collect()
}

static ZULETZT: crate::Textmerker = crate::Textmerker::neu();

/// Feste Saat für das erste Spiel (nur Tests; 0 = nach der Uhr).
pub static SAAT: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// Erstes Spiel fast gelöst (`Spiel::fast_geloest`, nur Tests).
pub static FAST_GELOEST: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// Letzter Stand als Text (siehe `Spiel::text`).
pub fn zuletzt() -> String {
    ZULETZT.holen()
}

/// Linke obere Ecke von Zielstapel `f` (Herz, Karo; darunter Pik, Kreuz).
fn ziel_lage(f: usize) -> (i32, i32) {
    (RX + f as i32 % 2 * RP, TY + (1 + f as i32 / 2) * ZEILE)
}

/// Mitte des Stapels, der Ablage bzw. eines Zielstapels – für Tests
/// (Arbeitsbereich).
pub fn stapel_mitte() -> (i32, i32) {
    (RX + KW / 2, TY + KH / 2)
}

pub fn ablage_mitte() -> (i32, i32) {
    (RX + RP + KW / 2, TY + KH / 2)
}

pub fn ziel_mitte(f: usize) -> (i32, i32) {
    let (x, y) = ziel_lage(f);
    (x + KW / 2, y + KH / 2)
}

/// Sichtbarer Teil von Karte `i` in Spalte `c` (Mitte des oberen Streifens).
pub fn spalte_karte(s: &Spiel, c: usize, i: usize) -> (i32, i32) {
    let ys = s.spalte_ys(c);
    let bis = ys.get(i + 1).copied().unwrap_or(ys[i] + KH);
    (TX + c as i32 * SP + KW / 2, (ys[i] + bis) / 2)
}

/// Unter der Spalte (leere Spalte oder freier Platz darunter).
pub fn spalte_frei(s: &Spiel, c: usize) -> (i32, i32) {
    let y = s.spalte_ys(c).last().map_or(TY + KH / 2, |&y| (y + KH + 4).min(UNTEN));
    (TX + c as i32 * SP + KW / 2, y)
}

// ---------------------------------------------------------------- Zeichnen

/// Kantenlänge der Farbzeichen: in der Ecke, gross auf der Karte.
const KLEIN: i32 = 13;
const GROSS: i32 = 28;

/// Farbzeichen (Herz, Karo, Pik, Kreuz) als Deckung mit 4 Bit je Punkt,
/// geglättet; einmal beim Start gerechnet.
struct Formen {
    klein: [Vec<u8>; 4],
    gross: [Vec<u8>; 4],
}

/// Liegt der Punkt in der Form `f`? `x`, `y` von -1 bis 1, `y` nach unten.
fn in_form(f: usize, x: f32, y: f32) -> bool {
    // zwei Kreise oben, von jedem die Tangenten zur Spitze unten
    let herz = |x: f32, y: f32| {
        const R: f32 = 0.5;
        let (dx, dy) = (-0.46f32, -0.38 - 0.92);
        let (kx, ky) = (-x.abs() - dx, y + 0.38);
        let l2 = dx * dx + dy * dy;
        let (px, py) = (-x.abs(), y - 0.92);
        // entlang und quer zur Achse Spitze–Kreismitte, mal deren Länge
        let (laengs, quer) = (px * dx + py * dy, (px * dy - py * dx).abs());
        kx * kx + ky * ky <= R * R || (laengs >= 0.0 && laengs <= l2 - R * R && quer * (l2 - R * R).sqrt() <= laengs * R)
    };
    let kreis = |mx: f32, my: f32, r: f32| (x - mx) * (x - mx) + (y - my) * (y - my) <= r * r;
    // Stiel von Pik und Kreuz: unten breiter
    let stiel = (0.2..0.95).contains(&y) && x.abs() <= 0.09 + 0.36 * ((y - 0.2) / 0.75).powi(3);
    match f {
        0 => herz(x, y),
        1 => x.abs() / 0.76 + y.abs() <= 0.98,
        2 => herz(x, -(y + 0.13) * 1.12) || stiel,
        _ => kreis(0.0, -0.5, 0.42) || kreis(-0.5, 0.2, 0.42) || kreis(0.5, 0.2, 0.42) || kreis(0.0, 0.0, 0.22) || stiel,
    }
}

impl Formen {
    fn neu() -> Formen {
        let form = |g: i32, f: usize| {
            let zb = (g as usize).div_ceil(2);
            let mut px = vec![0u8; zb * g as usize];
            for i in 0..g * g {
                let (x, y) = (i % g, i / g);
                // 4 × 4 Proben je Punkt
                let n = (0..16).filter(|k| in_form(f, ((x * 8 + k % 4 * 2 + 1) as f32) / (4 * g) as f32 - 1.0, ((y * 8 + k / 4 * 2 + 1) as f32) / (4 * g) as f32 - 1.0)).count();
                px[y as usize * zb + x as usize / 2] |= ((n * 15 + 8) / 16) as u8 * if x % 2 == 0 { 1 } else { 16 };
            }
            px
        };
        Formen { klein: core::array::from_fn(|f| form(KLEIN, f)), gross: core::array::from_fn(|f| form(GROSS, f)) }
    }

    fn klein(&self, z: &mut Zeichner<'_>, x: i32, y: i32, f: usize, farbe: u32) {
        z.deckung(x, y, KLEIN, KLEIN, &self.klein[f], zu565(farbe));
    }

    fn gross(&self, z: &mut Zeichner<'_>, x: i32, y: i32, f: usize, farbe: u32) {
        z.deckung(x, y, GROSS, GROSS, &self.gross[f], zu565(farbe));
    }
}

const WERTE: [&str; 13] = ["A", "2", "3", "4", "5", "6", "7", "8", "9", "10", "J", "Q", "K"];

fn ecken() -> Ecken {
    Ecken::rund(if oldschool() { 0 } else { 6 })
}

/// Karte an (x, y); `streifen` = so viele Punkte davon bleiben sichtbar.
fn z_karte(z: &mut Zeichner<'_>, formen: &Formen, x: i32, y: i32, k: u8, offen: bool, streifen: i32) {
    if !offen {
        // Rückseite in der Akzentfarbe
        let a = akzent();
        z.rund_rand(x, y, KW, KH, ecken(), a, misch(a, 0x000000, 90));
        z.rund_rand(x + 5, y + 5, KW - 10, KH - 10, ecken().kleiner(3), misch(a, 0xFFFFFF, 26), misch(a, 0xFFFFFF, 90));
        return;
    }
    z.rund_rand(x, y, KW, KH, ecken(), 0xFFFFFF, 0x8A93A3);
    let farbe_k = if rot(k) { 0xCC2A26 } else { 0x15181E };
    // oben links der Wert, rechts das Farbzeichen; in engen Spalten kleiner,
    // damit beides über der nächsten Karte zu lesen ist
    let eng = streifen < 20;
    let cy = y + if eng { (streifen / 2 + 1).clamp(7, 10) } else { 13 };
    let stil = if eng { Schrift::TextFett } else { Schrift::Titel };
    // „KolibriOS“: Pixelschrift doppelt gezogen, damit sie kräftig ist
    for d in 0..=i32::from(oldschool()) {
        ui::z_text(z, x + 5 + d, cy, 26, stil, WERTE[usize::from(wert(k) - 1)], farbe_k);
    }
    formen.klein(z, x + KW - KLEIN - 5, cy - KLEIN / 2 - 1, farbe(k), farbe_k);
    if streifen > KH / 2 {
        formen.gross(z, x + (KW - GROSS) / 2, y + 36, farbe(k), farbe_k);
    }
}

/// Leerer Platz: vertieftes Feld.
fn z_leer(z: &mut Zeichner<'_>, x: i32, y: i32) {
    let f = ui::farben();
    ui::z_schleier(z, (x, y, KW, KH), 6, f.fuellung);
}

/// Rahmen in der Akzentfarbe hinter den gewählten Karten.
fn z_wahl(z: &mut Zeichner<'_>, x: i32, y: i32, h: i32) {
    z.rund(x - 2, y - 2, KW + 4, h + 4, Ecken::rund(if oldschool() { 0 } else { 8 }), if ui::farben().dunkel { misch(akzent(), 0xFFFFFF, 90) } else { akzent() });
}

/// Spalte `c`; `neu` = es liegt schon etwas dort, zuerst den Grund.
fn z_spalte(z: &mut Zeichner<'_>, formen: &Formen, st: &Stand, wahl: Option<Wahl>, c: usize, ys: &[i32], neu: bool) {
    let x = TX + c as i32 * SP;
    if neu {
        kern::fenster::grund_malen(z, (x - 2, 0, KW + 4, 253), Grundart::Grund);
    }
    if st.spalten[c].is_empty() {
        z_leer(z, x, TY);
    }
    let wahl = match wahl {
        Some(Wahl::Spalte(wc, wi)) if wc == c => Some(wi),
        _ => None,
    };
    for (i, &(k, o)) in st.spalten[c].iter().enumerate() {
        if wahl == Some(i) {
            z_wahl(z, x, ys[i], ys[ys.len() - 1] + KH - ys[i]);
        }
        // (Karten im Flug fehlen noch: Die letzte liegende ist ganz zu sehen)
        let naechste = ys.get(i + 1).filter(|_| i + 1 < st.spalten[c].len());
        z_karte(z, formen, x, ys[i], k, o, naechste.map_or(KH, |y| y - ys[i]));
    }
}

/// Platz rechts (Stapel, Ablage, Ziel) mit der obersten Karte.
fn z_platz(z: &mut Zeichner<'_>, formen: &Formen, (x, y): (i32, i32), karte: Option<(u8, bool)>, gewaehlt: bool, neu: bool) {
    if neu {
        kern::fenster::grund_malen(z, (x - 2, y - 2, KW + 4, KH + 4), Grundart::Grund);
    }
    if gewaehlt {
        z_wahl(z, x, y, KH);
    }
    match karte {
        Some((k, offen)) => z_karte(z, formen, x, y, k, offen, KH),
        None => z_leer(z, x, y),
    }
}

/// Plätze rechts: Stapel, Ablage, vier Zielstapel.
const PLAETZE: usize = 6;

fn platz_lage(p: usize) -> (i32, i32) {
    match p {
        0 => (RX, TY),
        1 => (RX + RP, TY),
        _ => ziel_lage(p - 2),
    }
}

/// Karten auf Platz `p`.
fn platz_karten(st: &Stand, p: usize) -> &[u8] {
    match p {
        0 => &st.stapel,
        1 => &st.ablage,
        _ => &st.ziele[p - 2],
    }
}

/// Platz `p` mit allem, was dort liegt.
fn platz_malen(z: &mut Zeichner<'_>, formen: &Formen, st: &Stand, wahl: Option<Wahl>, p: usize, neu: bool) {
    let f = ui::farben();
    let (x, y) = platz_lage(p);
    let gewaehlt = match wahl {
        Some(Wahl::Ablage) => p == 1,
        Some(Wahl::Ziel(i)) => p == i + 2,
        _ => false,
    };
    z_platz(z, formen, (x, y), platz_karten(st, p).last().map(|&k| (k, p != 0)), gewaehlt, neu);
    if p == 0 && st.stapel.is_empty() && !st.ablage.is_empty() {
        // leer: Zeichen für „wieder umdrehen“
        ui::z_zeichen(z, x + KW / 2, y + KH / 2, 24, Zeichen::Wiederholen, f.text2);
    }
    if p >= 2 && platz_karten(st, p).is_empty() {
        formen.gross(z, x + (KW - GROSS) / 2, y + (KH - GROSS) / 2, p - 2, misch(f.text3, f.grund, 100));
    }
}

/// Z135: Karte im Flug: (Karte, von, nach, sichtbarer Streifen am Ziel).
#[derive(Debug, PartialEq)]
struct Flug {
    k: u8,
    von: (i32, i32),
    nach: (i32, i32),
    streifen: i32,
}

/// Wo liegt Karte `k`? (Stelle, Lage); Stellen 0–6 Spalten, dann Plätze.
fn lage_von(st: &Stand, k: u8) -> Option<(usize, (i32, i32))> {
    for (c, s) in st.spalten.iter().enumerate() {
        if let Some(i) = s.iter().position(|&(q, _)| q == k) {
            return Some((c, (TX + c as i32 * SP, ys_von(s)[i])));
        }
    }
    (0..PLAETZE).find(|&p| platz_karten(st, p).contains(&k)).map(|p| (7 + p, platz_lage(p)))
}

/// Z135: Welche offenen Karten liegen in `neu` woanders als in `alt`? Dazu
/// der Tisch ohne sie. Mehr als ein Zug (neu ausgeteilt): keine.
fn fluege(alt: &Stand, neu: &Stand) -> (Vec<Flug>, Stand) {
    let mut v = Vec::new();
    let mut basis = neu.clone();
    if alt.zuege.abs_diff(neu.zuege) != 1 {
        return (v, basis);
    }
    let mut flug = |k: u8, stelle: usize, nach: (i32, i32), streifen: i32| -> bool {
        match lage_von(alt, k) {
            Some((s, von)) if s != stelle => {
                v.push(Flug { k, von, nach, streifen });
                true
            }
            _ => false,
        }
    };
    for (c, s) in neu.spalten.iter().enumerate() {
        let ys = ys_von(s);
        for (i, &(k, offen)) in s.iter().enumerate() {
            if offen && flug(k, c, (TX + c as i32 * SP, ys[i]), ys.get(i + 1).map_or(KH, |y| y - ys[i])) {
                basis.spalten[c].retain(|&(q, _)| q != k);
            }
        }
    }
    if let Some(&k) = neu.ablage.last()
        && flug(k, 8, platz_lage(1), KH)
    {
        basis.ablage.pop();
    }
    for f in 0..4 {
        if let Some(&k) = neu.ziele[f].last()
            && flug(k, 9 + f, ziel_lage(f), KH)
        {
            basis.ziele[f].pop();
        }
    }
    (v, basis)
}

/// Was vom Tisch gerade zu sehen ist (nur neu zeichnen, was anders ist).
#[derive(Default)]
struct Tisch {
    gezeigt: Option<(Stand, Option<Wahl>)>,
}

impl Tisch {
    fn zeichnen(&mut self, s: &Spiel, formen: &Formen) {
        let ys: [Vec<i32>; 7] = core::array::from_fn(|c| s.spalte_ys(c));
        self.zeigen(&s.st, s.wahl, &ys, formen);
    }

    fn zeigen(&mut self, st: &Stand, wahl: Option<Wahl>, ys: &[Vec<i32>; 7], formen: &Formen) {
        let alt = self.gezeigt.take();
        let neu = alt.is_some();
        for c in 0..7 {
            let hier = |w: Option<Wahl>| w.filter(|w| matches!(w, Wahl::Spalte(q, _) if *q == c));
            if alt.as_ref().is_none_or(|(a, aw)| a.spalten[c] != st.spalten[c] || hier(*aw) != hier(wahl)) {
                sys::malen(|z| z_spalte(z, formen, st, wahl, c, &ys[c], neu));
            }
        }
        for p in 0..PLAETZE {
            let hier = |w: Option<Wahl>| (p == 1 && w == Some(Wahl::Ablage)) || (p >= 2 && w == Some(Wahl::Ziel(p.wrapping_sub(2))));
            let anders = |(a, aw): &(Stand, Option<Wahl>)| match p {
                // vom Stapel sieht man nur, ob er leer ist
                0 => (a.stapel.is_empty(), a.ablage.is_empty()) != (st.stapel.is_empty(), st.ablage.is_empty()),
                _ => platz_karten(a, p) != platz_karten(st, p) || hier(*aw) != hier(wahl),
            };
            if alt.as_ref().is_none_or(anders) {
                sys::malen(|z| platz_malen(z, formen, st, wahl, p, neu));
            }
        }
        self.gezeigt = Some((st.clone(), wahl));
    }

    /// Z135: Die Karten des letzten Zugs fliegen in `ms` an ihren Platz.
    /// Danach sind sie dort noch nicht gezeichnet; liefert den Bereich, in
    /// dem noch ihr letztes Bild steht.
    fn fliegen(&mut self, s: &Spiel, formen: &Formen, ms: i32) -> Option<Lage> {
        let (fluege, basis) = fluege(&self.gezeigt.as_ref()?.0, &s.st);
        if fluege.is_empty() {
            return None;
        }
        let ys: [Vec<i32>; 7] = core::array::from_fn(|c| s.spalte_ys(c));
        let t0 = sys::zeit_ns();
        let mut vorher: Option<Lage> = None;
        loop {
            let t = ((sys::zeit_ns() - t0) / 1_000_000) as i32;
            if t >= ms {
                return vorher;
            }
            let rest = 1.0 - t as f32 / ms as f32;
            let weg = 1.0 - rest * rest * rest;
            let bei = |a: i32, b: i32| a + ((b - a) as f32 * weg) as i32;
            let lagen: Vec<(i32, i32)> = fluege.iter().map(|f| (bei(f.von.0, f.nach.0), bei(f.von.1, f.nach.1))).collect();
            sys::neuzeichnen(3);
            if vorher.is_none() {
                self.zeigen(&basis, None, &ys, formen);
            }
            sys::malen(|z| {
                if let Some(l) = vorher {
                    bereich_malen(z, formen, &basis, &ys, l);
                }
                for (f, &(x, y)) in fluege.iter().zip(&lagen) {
                    z_karte(z, formen, x, y, f.k, true, f.streifen);
                }
            });
            sys::neuzeichnen(2);
            let (x0, y0) = (lagen.iter().map(|l| l.0).min()?, lagen.iter().map(|l| l.1).min()?);
            let (x1, y1) = (lagen.iter().map(|l| l.0).max()?, lagen.iter().map(|l| l.1).max()?);
            vorher = Some((x0, y0, x1 - x0 + KW, y1 - y0 + KH));
            sys::warten(1);
        }
    }
}

/// Alles neu, was im Bereich `l` liegt.
fn bereich_malen(z: &mut Zeichner<'_>, formen: &Formen, st: &Stand, ys: &[Vec<i32>; 7], l: Lage) {
    kern::fenster::grund_malen(z, l, Grundart::Grund);
    let trifft = |(x, y, w, h): Lage| x < l.0 + l.2 && l.0 < x + w && y < l.1 + l.3 && l.1 < y + h;
    for c in 0..7 {
        if trifft((TX + c as i32 * SP - 2, 0, KW + 4, 253)) {
            z_spalte(z, formen, st, None, c, &ys[c], true);
        }
    }
    for p in 0..PLAETZE {
        let (x, y) = platz_lage(p);
        if trifft((x - 2, y - 2, KW + 4, KH + 4)) {
            platz_malen(z, formen, st, None, p, true);
        }
    }
}

fn zeit_text(s: u32) -> String {
    format!("{}:{:02}", s / 60, s % 60)
}

/// Züge, Zeit und Bestzeit.
fn leiste_zeichnen(s: &Spiel, sekunden: u32, beste: u32) {
    let f = ui::farben();
    let zeilen = [(t("Moves", "Züge"), s.st.zuege.to_string()), (t("Time", "Zeit"), zeit_text(sekunden)), (t("Best", "Beste"), zeit_text(beste))];
    let n = if beste > 0 { 3 } else { 2 };
    let (x, y, w, _) = TEXT;
    sys::malen(|z| {
        kern::fenster::grund_malen(z, TEXT, Grundart::Grund);
        for (i, (name, wert)) in zeilen.iter().take(n).enumerate() {
            let y = y + i as i32 * 42;
            ui::z_mitte(z, x, y + 8, w, Schrift::Klein, name, f.text2);
            let stil = if kern::glatt::breite(Schrift::TextFett, wert) <= w { Schrift::TextFett } else { Schrift::Klein };
            ui::z_mitte(z, x, y + 25, w, stil, wert, f.text);
        }
    });
    ZULETZT.setzen(&s.text());
}

/// Knopf mit Zeichen und Beschriftung darunter.
fn knopf(id: u32, y: i32, was: Zeichen, name: &str) {
    let l = (SX, y, SW, KNOPF_H);
    sys::malen(|z| {
        let farbe = ui::z_flaeche(z, ui::farben(), l, Art::Normal);
        ui::z_zeichen(z, SX + SW / 2, y + 18, 20, was, farbe);
        ui::z_mitte(z, SX + 1, y + 39, SW - 2, Schrift::Klein, name, farbe);
    });
    ui::ziel(id, l);
}

/// Gewonnen: Ergebnis mit „Neues Spiel“ über den leeren Spalten.
fn ergebnis_zeichnen(s: &Spiel, sekunden: u32, beste: u32, rekord: bool) {
    let f = ui::farben();
    let (x, y, w, h) = ERGEBNIS;
    let mitte = x + w / 2;
    let oben = format!("{} {}   {} {}", t("Time", "Zeit"), zeit_text(sekunden), t("Moves", "Züge"), s.st.zuege);
    let unten = if rekord { t("New best time!", "Neue Bestzeit!").to_string() } else { format!("{} {}", t("Best time", "Bestzeit"), zeit_text(beste)) };
    sys::malen(|z| {
        kern::fenster::grund_malen(z, (TX - 2, 0, 7 * SP, 253), Grundart::Grund);
        ui::z_schleier(z, (x, y, w, h), 16, (f.gruen, if f.dunkel { 56 } else { 34 }));
        ui::z_schleier(z, (mitte - 24, y + 14, 48, 48), 24, (f.gruen, if f.dunkel { 90 } else { 56 }));
        ui::z_zeichen(z, mitte, y + 38, 24, Zeichen::SternVoll, f.gruen);
        ui::z_mitte(z, x + 8, y + 84, w - 16, Schrift::Gross, t("You won!", "Gewonnen!"), f.text);
        ui::z_mitte(z, x + 8, y + 112, w - 16, Schrift::Text, &oben, f.text);
        ui::z_mitte(z, x + 8, y + 134, w - 16, Schrift::Text, &unten, f.text2);
    });
    ui::knopf_mit(K_NOCHMAL, (mitte - 80, y + h - 56, 160, 44), Art::Haupt, Some(Zeichen::Neustart), t("New game", "Neues Spiel"));
}

fn zeichnen(s: &Spiel, tisch: &mut Tisch, formen: &Formen, sekunden: u32, beste: u32, rekord: bool) {
    sys::neuzeichnen(1);
    sys::fenster_fuellend((FX, FY, FW, FH), 0xF0F0F0, t("Solitaire", "Solitär"));
    ui::seite();
    tisch.gezeigt = None;
    tisch.zeichnen(s, formen);
    if s.zustand == Zustand::Gewonnen {
        ergebnis_zeichnen(s, sekunden, beste, rekord);
    }
    leiste_zeichnen(s, sekunden, beste);
    knopf(K_ZURUECK, ZURUECK_Y, Zeichen::Rueckgaengig, t("Undo", "Zurück"));
    knopf(K_NEU, NEU_Y, Zeichen::Neustart, t("New", "Neu"));
    sys::neuzeichnen(2);
}

/// Programm „solitaer“.
pub fn programm() {
    let mut beste = konfig::bestzeit_solitaer();
    let saat = SAAT.swap(0, core::sync::atomic::Ordering::Relaxed);
    let mut s = Spiel::neu(if saat != 0 { saat } else { sys::zeitzaehler() ^ 0x2545_F491 });
    if FAST_GELOEST.swap(false, core::sync::atomic::Ordering::Relaxed) {
        s = Spiel::fast_geloest();
    }
    let formen = Formen::neu();
    let mut tisch = Tisch::default();
    let mut rekord = false;
    let mut gezeigt = 0;
    let mut start: Option<u32> = None;
    let mut ende: Option<u32> = None;
    let sekunden = |start: Option<u32>, ende: Option<u32>| start.map_or(0, |a| ende.unwrap_or_else(sys::zeitzaehler).wrapping_sub(a) / 100);
    sys::maske(0xC000_0027);
    loop {
        // beim Abräumen alle 8 Hundertstel eine Karte
        let abraeumen = s.zustand == Zustand::Laeuft && !s.abraeumen_ruht && s.st.stapel.is_empty() && s.st.ablage.is_empty() && s.st.spalten.iter().flatten().all(|&(_, o)| o);
        // (mit Animationen fliegen sie statt zu warten)
        let mut ausgeteilt = false;
        let geaendert = match sys::warte_ereignis_max(if !abraeumen { 50 } else if crate::bewegt() { 1 } else { 8 }) {
            0 => abraeumen && s.abraeumen(),
            1 => {
                zeichnen(&s, &mut tisch, &formen, sekunden(start, ende), beste, rekord);
                false
            }
            2 => {
                while sys::taste() & 0xFF != 1 {}
                false
            }
            3 => match sys::knopf_id() >> 8 {
                1 => return,
                K_NEU | K_NOCHMAL => {
                    let gewonnen = s.zustand == Zustand::Gewonnen;
                    s = Spiel::neu(sys::zeitzaehler() ^ s.zufall);
                    ausgeteilt = true;
                    (start, ende, rekord) = (None, None, false);
                    if gewonnen {
                        // das Ergebnis muss weg
                        zeichnen(&s, &mut tisch, &formen, 0, beste, rekord);
                    }
                    true
                }
                K_ZURUECK => s.zurueck(),
                _ => false,
            },
            6 => {
                let m = sys::maus(3);
                match sys::druck_lage_holen().and_then(|(px, py)| s.ort_bei(px, py)) {
                    Some(ort) if m & 3 << 8 != 0 => s.tippen(ort),
                    _ => false,
                }
            }
            _ => false,
        };
        if s.zustand != Zustand::Bereit && start.is_none() {
            start = Some(sys::zeitzaehler());
        }
        let rest = if geaendert && !ausgeteilt && crate::bewegt() { tisch.fliegen(&s, &formen, if abraeumen { 80 } else { 170 }) } else { None };
        if s.zustand == Zustand::Gewonnen && ende.is_none() {
            ende = Some(sys::zeitzaehler());
            let zeit = sekunden(start, ende).max(1);
            if beste == 0 || zeit < beste {
                beste = zeit;
                rekord = true;
                if !konfig::bestzeit_solitaer_setzen(beste) {
                    sys::debug_text("Solitaer: Bestzeit nicht gespeichert");
                }
            }
            zeichnen(&s, &mut tisch, &formen, sekunden(start, ende), beste, rekord);
        } else if geaendert {
            // Quelle und Ziel eines Zugs zusammen zeigen
            sys::neuzeichnen(3);
            if let Some(l) = rest {
                let ys: [Vec<i32>; 7] = core::array::from_fn(|c| s.spalte_ys(c));
                if let Some((basis, _)) = &tisch.gezeigt {
                    sys::malen(|z| bereich_malen(z, &formen, basis, &ys, l));
                }
            }
            tisch.zeichnen(&s, &formen);
            sys::neuzeichnen(2);
        }
        let jetzt = sekunden(start, ende);
        if geaendert || jetzt != gezeigt {
            gezeigt = jetzt;
            leiste_zeichnen(&s, jetzt, beste);
        }
        if geaendert {
            sys::debug_text(&format!("Solitaer: {}", zuletzt()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Z135: Aus dem Tisch ohne die fliegenden Karten und ihren Zielen wird
    /// wieder der Tisch nach dem Zug; neu ausgeteilt fliegt nichts.
    #[test]
    fn fluege_je_zug() {
        for saat in 1..60 {
            let mut s = Spiel::neu(saat);
            for i in 0..60 {
                let alt = s.st.clone();
                let ort = match i % 4 {
                    0 => Ort::Stapel,
                    1 => Ort::Ablage,
                    _ => {
                        let c = i * 5 % 7;
                        Ort::Spalte(c, s.st.spalten[c].len().checked_sub(1))
                    }
                };
                // zweimal antippen legt selbst ab
                s.tippen(ort);
                if ort != Ort::Stapel {
                    s.tippen(ort);
                }
                let (v, mut basis) = fluege(&alt, &s.st);
                if s.st.zuege == alt.zuege {
                    assert!(v.is_empty());
                    continue;
                }
                for f in &v {
                    let (stelle, nach) = lage_von(&s.st, f.k).unwrap();
                    assert_eq!(nach, f.nach);
                    assert_eq!(lage_von(&alt, f.k).unwrap().1, f.von);
                    match stelle {
                        0..=6 => basis.spalten[stelle].push((f.k, true)),
                        7 | 8 => basis.ablage.push(f.k),
                        _ => basis.ziele[stelle - 9].push(f.k),
                    }
                }
                assert_eq!(basis, s.st);
            }
        }
        // mehr als ein Zug auf einmal: nichts fliegt
        let mut s = Spiel::neu(1);
        let alt = s.st.clone();
        s.tippen(Ort::Stapel);
        s.tippen(Ort::Stapel);
        assert!(fluege(&alt, &s.st).0.is_empty());
    }

    fn leeres() -> Spiel {
        let mut s = Spiel::neu(1);
        s.st = Stand { stapel: Vec::new(), ablage: Vec::new(), ziele: Default::default(), spalten: Default::default(), zuege: 0 };
        s
    }

    #[test]
    fn austeilen() {
        let s = Spiel::neu(42);
        assert_eq!(s.st.stapel.len(), 24);
        for c in 0..7 {
            assert_eq!(s.st.spalten[c].len(), c + 1);
            assert!(s.st.spalten[c].iter().enumerate().all(|(i, &(_, o))| o == (i == c)), "nur die oberste offen");
        }
        let mut alle: Vec<u8> = s.st.stapel.clone();
        alle.extend(s.st.spalten.iter().flatten().map(|&(k, _)| k));
        alle.sort();
        assert_eq!(alle, (0..52).collect::<Vec<u8>>());
        assert_ne!(Spiel::neu(43).st.stapel, s.st.stapel, "anderes Spiel");
    }

    #[test]
    fn regeln_ziel_und_spalte() {
        let mut s = leeres();
        // Herz-Ass (0) und Herz-2 (1) in der Ablage, Pik-3 (28) in Spalte 0
        s.st.ablage = vec![1, 0];
        s.st.spalten[0] = vec![(28, true)];
        s.st.spalten[1] = vec![(40, false), (14, true)];
        assert!(!s.bewegen(Wahl::Ablage, Ort::Ziel(1)), "Herz nicht auf Karo");
        assert!(s.bewegen(Wahl::Ablage, Ort::Ziel(0)));
        // Herz-2 auf Pik-3 (rot auf schwarz, eins tiefer)
        assert!(s.bewegen(Wahl::Ablage, Ort::Spalte(0, None)));
        assert_eq!(s.st.spalten[0], vec![(28, true), (1, true)]);
        // Karo-2 (14) passt nicht auf Herz-2; Spalte 1 dreht danach um
        assert!(!s.bewegen(Wahl::Spalte(1, 1), Ort::Spalte(0, None)));
        assert!(!s.bewegen(Wahl::Spalte(1, 0), Ort::Spalte(0, None)), "verdeckt");
        // zwei Karten zusammen auf den Zielstapel geht nicht
        assert!(!s.bewegen(Wahl::Spalte(0, 0), Ort::Ziel(2)));
        // leere Spalte nur für Könige
        s.st.spalten[2].clear();
        assert!(!s.bewegen(Wahl::Spalte(0, 0), Ort::Spalte(2, None)));
        s.st.ablage = vec![12];
        assert!(s.bewegen(Wahl::Ablage, Ort::Spalte(2, None)));
        assert_eq!(s.st.zuege, 3);
        // Herz-2 von Spalte 0 auf den Zielstapel; Spalte 0 bleibt Pik-3
        assert!(s.selbst(Wahl::Spalte(0, 1)));
        assert_eq!(s.st.ziele[0], vec![0, 1]);
        // Zurück: Herz-2 wieder auf Pik-3
        assert!(s.zurueck());
        assert_eq!(s.st.spalten[0], vec![(28, true), (1, true)]);
        assert_eq!(s.st.zuege, 3);
    }

    #[test]
    fn umdrehen_nach_zug() {
        let mut s = leeres();
        s.st.spalten[0] = vec![(5, false), (13 * 2 + 6, true)];
        s.st.spalten[1] = vec![(7, true)];
        // Pik-7 auf Herz-8
        assert!(s.bewegen(Wahl::Spalte(0, 1), Ort::Spalte(1, None)));
        assert_eq!(s.st.spalten[0], vec![(5, true)], "verdeckte Karte umgedreht");
    }

    #[test]
    fn stapel_und_ablage() {
        let mut s = Spiel::neu(3);
        for _ in 0..24 {
            assert!(s.ziehen());
        }
        assert_eq!((s.st.stapel.len(), s.st.ablage.len()), (0, 24));
        let oberste = *s.st.ablage.last().unwrap();
        // leerer Stapel: Ablage umdrehen, Reihenfolge bleibt
        assert!(s.ziehen());
        assert_eq!((s.st.stapel.len(), s.st.ablage.len()), (24, 0));
        assert!(s.ziehen());
        assert_ne!(s.st.ablage[0], oberste);
        assert_eq!(s.st.zuege, 26);
    }

    #[test]
    fn tippen_waehlen_und_ablegen() {
        let mut s = leeres();
        s.st.spalten[0] = vec![(28, true)];
        s.st.spalten[1] = vec![(1, true)];
        s.st.spalten[2] = vec![(0, true)];
        // Herz-2 wählen, Pik-3 antippen → liegt darauf
        assert!(s.tippen(Ort::Spalte(1, Some(0))));
        assert_eq!(s.wahl, Some(Wahl::Spalte(1, 0)));
        assert!(s.tippen(Ort::Spalte(0, Some(0))));
        assert_eq!(s.st.spalten[0].len(), 2);
        assert_eq!(s.wahl, None);
        // Herz-Ass zweimal antippen → Zielstapel
        s.tippen(Ort::Spalte(2, Some(0)));
        assert!(s.tippen(Ort::Spalte(2, Some(0))));
        assert_eq!(s.st.ziele[0], vec![0]);
        // falsches Ziel: neue Wahl statt Zug
        s.tippen(Ort::Spalte(0, Some(1)));
        assert!(s.tippen(Ort::Spalte(0, Some(0))));
        assert_eq!(s.wahl, Some(Wahl::Spalte(0, 0)));
        // leere Stelle hebt die Wahl auf
        assert!(s.tippen(Ort::Spalte(5, None)));
        assert_eq!(s.wahl, None);
    }

    #[test]
    fn abraeumen_bis_gewonnen() {
        let mut s = leeres();
        // jede Farbe als absteigende Spalte (König unten … Ass oben)
        for f in 0..4u8 {
            s.st.spalten[usize::from(f)] = (0..13).rev().map(|w| (f * 13 + w, true)).collect();
        }
        let mut n = 0;
        while s.abraeumen() {
            n += 1;
        }
        assert_eq!((n, s.zustand, s.abgelegt()), (52, Zustand::Gewonnen, 52));
        assert!(!s.zurueck(), "nach dem Sieg kein Zurück");
        assert!(!s.tippen(Ort::Stapel));
        assert!(!s.tippen(Ort::Ziel(0)) && s.wahl.is_none(), "nach dem Sieg keine Wahl");
        // längster Stand passt in den Textmerker
        s.st.zuege = 9999;
        s.wahl = Some(Wahl::Spalte(6, 18));
        assert!(s.text().len() <= 64, "{}", s.text());
    }

    #[test]
    fn zurueck_beim_abraeumen() {
        let mut s = Spiel::fast_geloest();
        assert!(s.abraeumen() && s.abraeumen());
        assert_eq!(s.abgelegt(), 2);
        assert!(s.zurueck());
        assert_eq!(s.abgelegt(), 1);
        assert!(!s.abraeumen(), "nach Zurück räumt das Spiel nicht gleich wieder ab");
        assert!(s.zurueck());
        assert_eq!(s.abgelegt(), 0);
        // ein eigener Zug: danach räumt es wieder ab
        assert!(s.bewegen(Wahl::Spalte(0, 12), Ort::Ziel(0)));
        assert!(!s.abraeumen_ruht);
        let mut n = 1;
        while s.abraeumen() {
            n += 1;
        }
        assert_eq!((n, s.zustand), (52, Zustand::Gewonnen));
    }

    #[test]
    fn lage_und_treffer() {
        let mut s = Spiel::neu(9);
        assert_eq!(s.ort_bei(stapel_mitte().0, stapel_mitte().1), Some(Ort::Stapel));
        assert_eq!(s.ort_bei(ablage_mitte().0, ablage_mitte().1), Some(Ort::Ablage));
        assert_eq!(s.ort_bei(ziel_mitte(3).0, ziel_mitte(3).1), Some(Ort::Ziel(3)));
        for c in 0..7 {
            for i in 0..=c {
                let (x, y) = spalte_karte(&s, c, i);
                assert_eq!(s.ort_bei(x, y), Some(Ort::Spalte(c, Some(i))));
            }
            let (x, y) = spalte_frei(&s, c);
            assert_eq!(s.ort_bei(x, y), Some(Ort::Spalte(c, None)));
        }
        // lange Spalte: 6 verdeckt + 13 offen passt in den Arbeitsbereich
        s.st.spalten[6] = (0..6).map(|k| (k, false)).chain((0..13).map(|k| (13 + k, true))).collect();
        let ys = s.spalte_ys(6);
        assert!(ys[18] + KH <= UNTEN, "unterste Karte {}", ys[18]);
        assert!(ys[18] - ys[17] >= 6);
        // rechte Seite passt: Ziele neben der Spalte mit Text und Knöpfen
        assert!(TX + 6 * SP + KW + 8 <= RX && RX + RP + KW < SX - 2 && SX + SW <= 602);
        assert!(NEU_Y + KNOPF_H <= UNTEN && TEXT.1 + 3 * 42 - 8 <= ZURUECK_Y && SW >= ui::FINGER);
        assert_eq!(ziel_lage(3).1 + KH, NEU_Y + KNOPF_H, "unten bündig");
    }
}
