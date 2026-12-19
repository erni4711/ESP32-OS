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
use kern::sprache::t;
use kern::sys;

// Fenster (Bildschirmkoordinaten) – Arbeitsbereich 610 × 253
pub const FX: i32 = 10;
pub const FY: i32 = 4;
pub const FW: i32 = 620;
pub const FH: i32 = 306;

/// Karten (Arbeitsbereich-Koordinaten)
pub const KW: i32 = 48;
pub const KH: i32 = 64;
/// Abstand der Spalten
const SP: i32 = 54;
const TX: i32 = 6;
const TY: i32 = 6;
/// Unterkante, bis zu der eine Spalte reichen darf
const UNTEN: i32 = 249;
/// Versatz verdeckter und (höchstens) offener Karten in einer Spalte
const ZU: i32 = 6;
const OFFEN: i32 = 18;
/// rechte Seite: Stapel, Ablage, Text, darunter die Zielstapel und Knöpfe
const RX: i32 = TX + 7 * SP + 12;
const ZY: i32 = TY + KH + 8;
const TEXT_X: i32 = RX + 2 * SP + 4;
const NEU_Y: i32 = ZY + KH + 10;
const KNOPF_H: i32 = 40;
const ZURUECK_Y: i32 = NEU_Y + KNOPF_H + 6;
const RW: i32 = 4 * SP - 6;
pub const K_NEU: u32 = 10;
pub const K_ZURUECK: u32 = 11;

const FILZ: u32 = 0x2E7D4F;
const RAND: u32 = 0x8FC1A2;
const WAHL: u32 = 0xFFC107;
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
        let s = &self.st.spalten[c];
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
        if in_karte(RX + SP, TY) {
            return Some(Ort::Ablage);
        }
        (0..4).find(|&f| in_karte(RX + f as i32 * SP, ZY)).map(Ort::Ziel)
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

static ZULETZT: crate::Textmerker = crate::Textmerker::neu();

/// Feste Saat für das erste Spiel (nur Tests; 0 = nach der Uhr).
pub static SAAT: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// Erstes Spiel fast gelöst (`Spiel::fast_geloest`, nur Tests).
pub static FAST_GELOEST: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// Letzter Stand als Text (siehe `Spiel::text`).
pub fn zuletzt() -> String {
    ZULETZT.holen()
}

/// Mitte des Stapels, der Ablage, eines Zielstapels bzw. der Knöpfe – für
/// Tests (Arbeitsbereich).
pub fn stapel_mitte() -> (i32, i32) {
    (RX + KW / 2, TY + KH / 2)
}

pub fn ablage_mitte() -> (i32, i32) {
    (RX + SP + KW / 2, TY + KH / 2)
}

pub fn ziel_mitte(f: usize) -> (i32, i32) {
    (RX + f as i32 * SP + KW / 2, ZY + KH / 2)
}

pub fn neu_mitte() -> (i32, i32) {
    (RX + RW / 2, NEU_Y + KNOPF_H / 2)
}

pub fn zurueck_mitte() -> (i32, i32) {
    (RX + RW / 2, ZURUECK_Y + KNOPF_H / 2)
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

fn text(x: i32, y: i32, s: &str, farbe: u32) {
    sys::text((x as u32) << 16 | y as u32 & 0xFFFF, 0x3000_0000 | farbe & 0xFF_FFFF, s.as_bytes(), s.chars().count() as u32, 0);
}

fn rechteck(x: i32, y: i32, w: i32, h: i32, farbe: u32) {
    sys::rechteck((x as u32) << 16 | w as u32, (y as u32) << 16 | h as u32, farbe);
}

fn rahmen(x: i32, y: i32, w: i32, h: i32, d: i32, farbe: u32) {
    rechteck(x, y, w, d, farbe);
    rechteck(x, y + h - d, w, d, farbe);
    rechteck(x, y, d, h, farbe);
    rechteck(x + w - d, y, d, h, farbe);
}

/// Farbzeichen 7 × 7 (Herz, Karo, Pik, Kreuz), Zeilen als Bits.
const ZEICHEN: [[u8; 7]; 4] = [
    [0b0110110, 0b1111111, 0b1111111, 0b0111110, 0b0011100, 0b0001000, 0],
    [0b0001000, 0b0011100, 0b0111110, 0b1111111, 0b0111110, 0b0011100, 0b0001000],
    [0b0001000, 0b0011100, 0b0111110, 0b1111111, 0b1111111, 0b0001000, 0b0011100],
    [0b0011100, 0b0011100, 0b1111111, 0b1111111, 0b1101011, 0b0001000, 0b0011100],
];

fn zeichen(x: i32, y: i32, f: usize, g: i32, farbe: u32) {
    for (r, &bits) in ZEICHEN[f].iter().enumerate() {
        let mut s = 0;
        while s < 7 {
            if bits >> (6 - s) & 1 == 0 {
                s += 1;
                continue;
            }
            let a = s;
            while s < 7 && bits >> (6 - s) & 1 == 1 {
                s += 1;
            }
            rechteck(x + a * g, y + r as i32 * g, (s - a) * g, g, farbe);
        }
    }
}

const WERTE: [&str; 13] = ["A", "2", "3", "4", "5", "6", "7", "8", "9", "10", "J", "Q", "K"];

fn karte(x: i32, y: i32, k: u8, offen: bool) {
    rechteck(x, y, KW, KH, 0x3A4450);
    if !offen {
        rechteck(x + 1, y + 1, KW - 2, KH - 2, 0x2F5FA8);
        rechteck(x + 5, y + 5, KW - 10, KH - 10, 0x3A73C4);
        return;
    }
    rechteck(x + 1, y + 1, KW - 2, KH - 2, 0xFFFFFF);
    let farbe_k = if rot(k) { 0xD32F2F } else { 0x1A1A1A };
    let w = WERTE[usize::from(wert(k) - 1)];
    text(x + 3, y + 1, w, farbe_k);
    zeichen(x + 5 + w.len() as i32 * 8, y + 5, farbe(k), 1, farbe_k);
    zeichen(x + (KW - 21) / 2, y + 28, farbe(k), 3, farbe_k);
}

fn leer(x: i32, y: i32) {
    rahmen(x, y, KW, KH, 1, RAND);
}

fn tisch_zeichnen(s: &Spiel) {
    // Spalten
    rechteck(0, 0, RX - 6, 253, FILZ);
    for c in 0..7 {
        let x = TX + c as i32 * SP;
        let ys = s.spalte_ys(c);
        if ys.is_empty() {
            leer(x, TY);
        }
        for (i, &(k, o)) in s.st.spalten[c].iter().enumerate() {
            karte(x, ys[i], k, o);
        }
        if let Some(Wahl::Spalte(wc, wi)) = s.wahl
            && wc == c
            && let Some(&y0) = ys.get(wi)
        {
            rahmen(x - 1, y0 - 1, KW + 2, ys[ys.len() - 1] + KH - y0 + 2, 2, WAHL);
        }
    }
    // rechte Seite oben: Stapel, Ablage, Ziele
    rechteck(RX - 6, 0, 610 - RX + 6, NEU_Y - 2, FILZ);
    match s.st.stapel.last() {
        Some(&k) => karte(RX, TY, k, false),
        None => {
            leer(RX, TY);
            // Kreis als Zeichen für „wieder umdrehen“
            if !s.st.ablage.is_empty() {
                rahmen(RX + 14, TY + 22, 20, 20, 2, RAND);
            }
        }
    }
    match s.st.ablage.last() {
        Some(&k) => karte(RX + SP, TY, k, true),
        None => leer(RX + SP, TY),
    }
    if s.wahl == Some(Wahl::Ablage) {
        rahmen(RX + SP - 1, TY - 1, KW + 2, KH + 2, 2, WAHL);
    }
    for f in 0..4 {
        let x = RX + f as i32 * SP;
        match s.st.ziele[f].last() {
            Some(&k) => karte(x, ZY, k, true),
            None => {
                leer(x, ZY);
                zeichen(x + (KW - 21) / 2, ZY + (KH - 21) / 2, f, 3, 0x4F9A6E);
            }
        }
        if s.wahl == Some(Wahl::Ziel(f)) {
            rahmen(x - 1, ZY - 1, KW + 2, KH + 2, 2, WAHL);
        }
    }
}

fn zeit_text(s: u32) -> String {
    format!("{}:{:02}", s / 60, s % 60)
}

fn leiste_zeichnen(s: &Spiel, sekunden: u32, beste: u32) {
    rechteck(TEXT_X, TY, 610 - TEXT_X, KH, FILZ);
    text(TEXT_X, TY, &format!("{} {}", t("Moves", "Züge"), s.st.zuege), 0xFFFFFF);
    text(TEXT_X, TY + 16, &format!("{} {}", t("Time", "Zeit"), zeit_text(sekunden)), 0xFFFFFF);
    if beste > 0 {
        text(TEXT_X, TY + 32, &format!("{} {}", t("Best", "Beste"), zeit_text(beste)), 0xCFE8D8);
    }
    if s.zustand == Zustand::Gewonnen {
        text(TEXT_X, TY + 48, t("You won!", "Gewonnen!"), 0xFFE082);
    }
    ZULETZT.setzen(&s.text());
}

fn knopf(id: u32, y: i32, name: &str, farbe: u32) {
    sys::knopf((RX as u32) << 16 | (RW - 1) as u32, (y as u32) << 16 | (KNOPF_H - 1) as u32, id, farbe);
    text(RX + (RW - name.chars().count() as i32 * 8) / 2, y + (KNOPF_H - 16) / 2, name, 0xFFFFFF);
}

fn zeichnen(s: &Spiel, sekunden: u32, beste: u32) {
    sys::neuzeichnen(1);
    sys::fenster((FX as u32) << 16 | (FW - 1) as u32, (FY as u32) << 16 | (FH - 1) as u32, 0x33 << 24 | FILZ, 0, Some(t("Solitaire", "Solitär")));
    knopf(K_NEU, NEU_Y, t("New game", "Neues Spiel"), 0x3A7BD5);
    knopf(K_ZURUECK, ZURUECK_Y, t("Undo", "Zurück"), 0x5C6B7A);
    tisch_zeichnen(s);
    leiste_zeichnen(s, sekunden, beste);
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
    let mut start: Option<u32> = None;
    let mut ende: Option<u32> = None;
    let sekunden = |start: Option<u32>, ende: Option<u32>| start.map_or(0, |a| ende.unwrap_or_else(sys::zeitzaehler).wrapping_sub(a) / 100);
    sys::maske(0xC000_0027);
    loop {
        // beim Abräumen alle 8 Hundertstel eine Karte
        let abraeumen = s.zustand == Zustand::Laeuft && !s.abraeumen_ruht && s.st.stapel.is_empty() && s.st.ablage.is_empty() && s.st.spalten.iter().flatten().all(|&(_, o)| o);
        let geaendert = match sys::warte_ereignis_max(if abraeumen { 8 } else { 50 }) {
            0 => abraeumen && s.abraeumen(),
            1 => {
                zeichnen(&s, sekunden(start, ende), beste);
                false
            }
            2 => {
                while sys::taste() & 0xFF != 1 {}
                false
            }
            3 => match sys::knopf_id() >> 8 {
                1 => return,
                K_NEU => {
                    s = Spiel::neu(sys::zeitzaehler() ^ s.zufall);
                    (start, ende) = (None, None);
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
        if s.zustand == Zustand::Gewonnen && ende.is_none() {
            ende = Some(sys::zeitzaehler());
            let zeit = sekunden(start, ende).max(1);
            if beste == 0 || zeit < beste {
                beste = zeit;
                if !konfig::bestzeit_solitaer_setzen(beste) {
                    sys::debug_text("Solitaer: Bestzeit nicht gespeichert");
                }
            }
        }
        if geaendert {
            tisch_zeichnen(&s);
        }
        if geaendert || (start.is_some() && ende.is_none()) {
            leiste_zeichnen(&s, sekunden(start, ende), beste);
        }
        if geaendert {
            sys::debug_text(&format!("Solitaer: {}", zuletzt()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        // rechte Seite passt
        assert!(RX + RW <= 610 && ZURUECK_Y + KNOPF_H <= 253 && TEXT_X + 12 * 8 <= 610);
    }
}
