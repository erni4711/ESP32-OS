//! Solitär (Klondike, eine Karte ziehen): sieben Spalten, Stapel, Ablage
//! und vier Zielstapel (je Farbe einer, von Ass bis König).
//!
//! Bedienung per Finger: Stapel antippen = eine Karte ziehen (leer: Ablage
//! wieder umdrehen). Eine offene Karte (in einer Spalte samt den Karten
//! darauf) an ihren Platz ziehen, oder sie und danach das Ziel antippen.
//! Dieselbe Karte zweimal antippen legt sie selbst ab – zuerst auf den
//! Zielstapel, sonst auf die erste passende Spalte. „Zurück“ nimmt Züge
//! zurück, nach „Neu“ das ganze neue Spiel. Liegen alle Karten offen und
//! Stapel und Ablage sind leer, räumt das Spiel selbst ab.
//! Die kürzeste Zeit steht in den Einstellungen (`best_solitaire`).

use crate::konfig;
use crate::spielstand::{self, Uhr};
use crate::ui::{self, Art, Lage, Schrift, Zeichen, Zug, Zugbild};
use kern::grafik::{Ecken, Zeichner, zu565};
use kern::sprache::t;
use kern::sys;
use kern::thema::{Grundart, akzent, misch, oldschool};

// Fenster (Bildschirmkoordinaten) – Arbeitsbereich 610 × 253
pub const FX: i32 = 10;
pub const FY: i32 = 4;
pub const FW: i32 = 620;
pub const FH: i32 = 306;

/// Karten (Arbeitsbereich-Koordinaten), Höhe bei 360 Punkten Schirmhöhe
pub const KW: i32 = 54;
pub const KH: i32 = 76;
/// Abstand der Spalten
const SP: i32 = 59;
const TX: i32 = 8;
const TY: i32 = 4;
/// Versatz verdeckter und (höchstens) offener Karten in einer Spalte
const ZU: i32 = 5;
const OFFEN: i32 = 24;
/// rechte Seite: oben Stapel und Ablage, darunter die Zielstapel 2 × 2
const RX: i32 = TX + 7 * SP + 5;
const RP: i32 = 60;
/// Spalte ganz rechts: Züge, Zeit, Bestzeit, darunter die Knöpfe
const SX: i32 = RX + 2 * RP + 4;
const SW: i32 = FW - 10 - SX - 8;
const KNOPF_H: i32 = 52;

/// Höhe einer Karte: auf dem höheren Schirm 80 (dort genau 100
/// Displaypunkte).
fn kh() -> i32 {
    KH + crate::hoeher(4)
}

/// Von einem Platz rechts zum nächsten darunter.
fn zeile() -> i32 {
    kh() + 4 + crate::hoeher(3)
}

/// Unterkante, bis zu der eine Spalte reichen darf; darunter bleiben vier
/// Punkte.
fn spalten_ende() -> i32 {
    249 + crate::hoeher(24)
}

/// Die Knöpfe „Neu“ und darüber „Zurück“, unten bündig mit den Zielstapeln.
fn neu_y() -> i32 {
    TY + 2 * zeile() + kh() - KNOPF_H
}

fn zurueck_y() -> i32 {
    neu_y() - KNOPF_H - 4
}

fn text_lage() -> Lage {
    (SX, TY, SW, zurueck_y() - TY - 4)
}

/// Gewonnen: Ergebnis mittig über den leeren Spalten
fn ergebnis() -> Lage {
    (TX + 64, TY + 14 + crate::hoeher(24) / 2, 7 * SP - 5 - 128, 212)
}
pub const K_NEU: u32 = 10;
pub const K_ZURUECK: u32 = 11;
/// „Neues Spiel“ im Ergebnis
pub const K_NOCHMAL: u32 = 12;

/// höchstens so viele Züge lassen sich zurücknehmen, nach dem Öffnen
const VERLAUF: usize = 300;
const VERLAUF_DATEI: usize = 20;

/// Schlüssel: Der Hinweis hat seinen Dienst getan.
const S_HINWEIS: &str = "solitaire_hint";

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

impl Stand {
    /// Züge, dann jeder Haufen: Zahl der Karten, die Karten (offene mit Bit 7).
    fn packen(&self, v: &mut Vec<u8>) {
        v.extend((self.zuege as u16).to_le_bytes());
        for h in [&self.stapel, &self.ablage].into_iter().chain(&self.ziele) {
            v.push(h.len() as u8);
            v.extend(h);
        }
        for s in &self.spalten {
            v.push(s.len() as u8);
            v.extend(s.iter().map(|&(k, offen)| k | u8::from(offen) << 7));
        }
    }

    /// Der nächste Stand in `d`; nur mit allen 52 Karten.
    fn auspacken(d: &mut impl Iterator<Item = u8>) -> Option<Stand> {
        let zuege = u32::from(d.next()?) | u32::from(d.next()?) << 8;
        let mut da = 0u64;
        let mut haufen = || -> Vec<u8> {
            let n = d.next().unwrap_or(0);
            let v: Vec<u8> = d.by_ref().take(n.into()).collect();
            v.iter().for_each(|k| da |= 1 << (k & 63));
            v
        };
        let st = Stand {
            stapel: haufen(),
            ablage: haufen(),
            ziele: core::array::from_fn(|_| haufen()),
            spalten: core::array::from_fn(|_| haufen().into_iter().map(|k| (k & 127, k >> 7 != 0)).collect()),
            zuege,
        };
        (da == (1 << 52) - 1).then_some(st)
    }

    /// Der Tisch ohne diese Karten.
    fn ohne(&self, karten: &[u8]) -> Stand {
        let mut b = self.clone();
        b.spalten.iter_mut().for_each(|s| s.retain(|(k, _)| !karten.contains(k)));
        b.ziele.iter_mut().chain([&mut b.ablage]).for_each(|h| h.retain(|k| !karten.contains(k)));
        b
    }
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
    /// läuft ab dem ersten Zug
    uhr: Uhr,
    /// das angefangene Spiel vor „Neu“, bis zum ersten Zug
    vorige: Option<Box<Spiel>>,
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
            uhr: Uhr::default(),
            vorige: None,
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

    /// Neu austeilen; das angefangene Spiel holt „Zurück“ bis zum ersten Zug
    /// wieder.
    pub fn neues(&mut self, saat: u32) {
        let alt = core::mem::replace(self, Spiel::neu(saat));
        self.vorige = if alt.angefangen() { Some(Box::new(alt)) } else { alt.vorige };
    }

    fn angefangen(&self) -> bool {
        self.zustand == Zustand::Laeuft && self.st.zuege > 0
    }

    /// Für die Datei: Zeit, der Tisch und die letzten Stände für „Zurück“;
    /// leer, wenn nichts angefangen ist.
    pub fn packen(&self) -> Vec<u8> {
        let s = self.vorige.as_deref().unwrap_or(self);
        if !s.angefangen() {
            return Vec::new();
        }
        let mut v = s.uhr.bytes().to_vec();
        s.st.packen(&mut v);
        s.verlauf[s.verlauf.len().saturating_sub(VERLAUF_DATEI)..].iter().for_each(|st| st.packen(&mut v));
        v
    }

    pub fn auspacken(d: &[u8]) -> Option<Spiel> {
        let (zeit, rest) = d.split_first_chunk::<4>()?;
        let mut rest = rest.iter().copied();
        let mut s = Spiel::neu(sys::zeitzaehler());
        s.st = Stand::auspacken(&mut rest)?;
        s.verlauf = core::iter::from_fn(|| Stand::auspacken(&mut rest)).collect();
        (s.uhr, s.zustand) = (Uhr::aus(*zeit), Zustand::Laeuft);
        Some(s)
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
        self.vorige = None;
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
        if let Some(v) = self.vorige.take() {
            *self = *v;
            self.uhr.los();
            return true;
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

    /// Was sich an dieser Stelle wählen oder ziehen lässt.
    fn wahl_bei(&self, ort: Ort) -> Option<Wahl> {
        match ort {
            Ort::Ablage => Some(Wahl::Ablage),
            Ort::Ziel(f) => Some(Wahl::Ziel(f)),
            Ort::Spalte(c, Some(i)) => Some(Wahl::Spalte(c, i)),
            Ort::Stapel | Ort::Spalte(_, None) => None,
        }
        .filter(|&w| !self.karten(w).is_empty())
    }

    /// Gezogene Karten loslassen: beim Finger, sonst dort, wo ihre Mitte ist.
    fn loslassen(&mut self, w: Wahl, stellen: [(i32, i32); 2]) -> bool {
        stellen.into_iter().any(|(x, y)| match self.ort_bei(x, y) {
            // (es gibt für jede Karte nur einen Zielstapel)
            Some(Ort::Ziel(_)) => {
                let f = self.karten(w).first().map_or(0, |&k| farbe(k));
                self.bewegen(w, Ort::Ziel(f))
            }
            Some(ort) => self.bewegen(w, ort),
            None => false,
        })
    }

    /// Eine Stelle antippen; true, wenn sich etwas geändert hat.
    pub fn tippen(&mut self, ort: Ort) -> bool {
        if self.zustand == Zustand::Gewonnen {
            return false;
        }
        let vorher = self.wahl;
        if ort == Ort::Stapel {
            self.wahl = None;
            return self.ziehen() || vorher.is_some();
        }
        let karte = self.wahl_bei(ort);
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
        let in_karte = |kx: i32, ky: i32| x >= kx && x < kx + KW && y >= ky && y < ky + kh();
        if x >= TX && x < TX + 7 * SP && (x - TX) % SP < KW && (TY..spalten_ende() + 4).contains(&y) {
            let c = ((x - TX) / SP) as usize;
            let ys = self.spalte_ys(c);
            let i = (0..ys.len()).rev().find(|&i| y >= ys[i] && y < ys[i] + kh());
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
    let schritt = if offen > 1 { ((spalten_ende() - TY - zu * ZU - kh()) / (offen - 1)).clamp(6, OFFEN) } else { OFFEN };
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
    (RX + f as i32 % 2 * RP, TY + (1 + f as i32 / 2) * zeile())
}

/// Mitte des Stapels, der Ablage bzw. eines Zielstapels – für Tests
/// (Arbeitsbereich).
pub fn stapel_mitte() -> (i32, i32) {
    (RX + KW / 2, TY + kh() / 2)
}

pub fn ablage_mitte() -> (i32, i32) {
    (RX + RP + KW / 2, TY + kh() / 2)
}

pub fn ziel_mitte(f: usize) -> (i32, i32) {
    let (x, y) = ziel_lage(f);
    (x + KW / 2, y + kh() / 2)
}

/// Sichtbarer Teil von Karte `i` in Spalte `c` (Mitte des oberen Streifens).
pub fn spalte_karte(s: &Spiel, c: usize, i: usize) -> (i32, i32) {
    let ys = s.spalte_ys(c);
    let bis = ys.get(i + 1).copied().unwrap_or(ys[i] + kh());
    (TX + c as i32 * SP + KW / 2, (ys[i] + bis) / 2)
}

/// Unter der Spalte (leere Spalte oder freier Platz darunter).
pub fn spalte_frei(s: &Spiel, c: usize) -> (i32, i32) {
    let y = s.spalte_ys(c).last().map_or(TY + kh() / 2, |&y| (y + kh() + 4).min(spalten_ende()));
    (TX + c as i32 * SP + KW / 2, y)
}

// ---------------------------------------------------------------- Zeichnen

/// Kantenlänge der Farbzeichen: in der Ecke, gross auf der Karte.
const KLEIN: i32 = 13;
const GROSS: i32 = 28;

/// Farbzeichen (Herz, Karo, Pik, Kreuz) als Deckung mit 4 Bit je Gerätepunkt,
/// geglättet; einmal beim Start gerechnet.
struct Formen {
    klein: [Vec<u8>; 4],
    gross: [Vec<u8>; 4],
}

/// Liegt der Punkt x in der Farbe `f`? Für viele Punkte einer Zeile `y` (beide
/// −1 bis 1): Was nur von ihr abhängt, ist schon gerechnet.
fn form_zeile(f: usize, y: f32) -> impl Fn(f32) -> bool {
    const R: f32 = 0.5;
    let (dx, dy) = (-0.46f32, -0.38 - 0.92);
    let l2 = dx * dx + dy * dy;
    let (tangente, ende) = ((l2 - R * R).sqrt(), l2 - R * R);
    // Herz: Höhe über den Kreisen und über der Spitze
    let hy = if f == 2 { -(y + 0.13) * 1.12 } else { y };
    let (ky, py) = (hy + 0.38, hy - 0.92);
    let (ky2, py_dy, py_dx) = (ky * ky, py * dy, py * dx);
    let herz = move |x: f32| {
        let (kx, px) = (-x.abs() - dx, -x.abs());
        kx * kx + ky2 <= R * R || {
            let (laengs, quer) = (px * dx + py_dy, (px * dy - py_dx).abs());
            laengs >= 0.0 && laengs <= ende && quer * tangente <= laengs * R
        }
    };
    let stiel = if (0.2..0.95).contains(&y) { 0.09 + 0.36 * ((y - 0.2) / 0.75).powi(3) } else { -1.0 };
    let kreise = [(0.0f32, -0.5f32, 0.42f32), (-0.5, 0.2, 0.42), (0.5, 0.2, 0.42), (0.0, 0.0, 0.22)].map(|(mx, my, r)| (mx, (y - my) * (y - my), r * r));
    move |x| match f {
        0 => herz(x),
        1 => x.abs() / 0.76 + y.abs() <= 0.98,
        2 => herz(x) || x.abs() <= stiel,
        _ => kreise.iter().any(|&(mx, y2, r2)| (x - mx) * (x - mx) + y2 <= r2) || x.abs() <= stiel,
    }
}

/// Zeichen der Farbe `f` aus `g` × `g` Punkten: `aus(x, y, Deckung 0–15)`.
fn zeichen(f: usize, g: i32, mut aus: impl FnMut(i32, i32, u8)) {
    for y in 0..g {
        // 4 × 4 Proben je Punkt; die rechte Hälfte ist die linke, gespiegelt
        let stelle = |v: i32, k: i32| ((v * 8 + k * 2 + 1) as f32) / (4 * g) as f32 - 1.0;
        let zeilen: [_; 4] = core::array::from_fn(|k| form_zeile(f, stelle(y, k as i32)));
        for x in 0..(g + 1) / 2 {
            let n: usize = (0..4).map(|k| stelle(x, k)).map(|x| zeilen.iter().filter(|z| z(x)).count()).sum();
            let n = ((n * 15 + 8) / 16) as u8;
            aus(x, y, n);
            if 2 * x + 1 != g {
                aus(g - 1 - x, y, n);
            }
        }
    }
}

impl Formen {
    fn neu() -> Formen {
        let form = |g: i32, f: usize| {
            let g = kern::mass::punkte(g);
            let zb = (g as usize).div_ceil(2);
            let mut px = vec![0u8; zb * g as usize];
            zeichen(f, g, |x, y, n| px[y as usize * zb + x as usize / 2] |= n << (4 * (x & 1)));
            px
        };
        Formen { klein: core::array::from_fn(|f| form(KLEIN, f)), gross: core::array::from_fn(|f| form(GROSS, f)) }
    }

    fn klein(&self, z: &mut Zeichner<'_>, x: i32, y: i32, f: usize, farbe: u32) {
        z.geraet(|z, l| z.deckung(l.x(x), l.y(y), l.l(KLEIN), l.l(KLEIN), &self.klein[f], zu565(farbe)));
    }

    fn gross(&self, z: &mut Zeichner<'_>, x: i32, y: i32, f: usize, farbe: u32) {
        z.geraet(|z, l| z.deckung(l.x(x), l.y(y), l.l(GROSS), l.l(GROSS), &self.gross[f], zu565(farbe)));
    }
}

/// Wert, wie er auf der Karte steht: Bube und Dame je nach Sprache.
fn wert_text(w: u8) -> &'static str {
    match w {
        11 => t("J", "B"),
        12 => t("Q", "D"),
        _ => ["A", "2", "3", "4", "5", "6", "7", "8", "9", "10", "", "", "K"][usize::from(w - 1)],
    }
}

/// Rundung der Karten.
const RUND: i32 = 6;

fn ecken() -> Ecken {
    Ecken::rund(if oldschool() { 0 } else { RUND })
}

/// Karte an (x, y); `streifen` = so viele Punkte davon bleiben sichtbar.
fn z_karte(z: &mut Zeichner<'_>, formen: &Formen, x: i32, y: i32, k: u8, offen: bool, streifen: i32) {
    if !offen {
        // Rückseite in der Akzentfarbe
        let a = akzent();
        z.rund_rand(x, y, KW, kh(), ecken(), a, misch(a, 0x000000, 90));
        z.rund_rand(x + 5, y + 5, KW - 10, kh() - 10, ecken().kleiner(3), misch(a, 0xFFFFFF, 26), misch(a, 0xFFFFFF, 90));
        return;
    }
    z.rund_rand(x, y, KW, kh(), ecken(), 0xFFFFFF, 0x8A93A3);
    let farbe_k = if rot(k) { 0xCC2A26 } else { 0x15181E };
    // oben links der Wert, rechts das Farbzeichen; in engen Spalten kleiner,
    // damit beides über der nächsten Karte zu lesen ist
    let eng = streifen < 20;
    let cy = y + if eng { (streifen / 2 + 1).clamp(7, 10) } else { 13 };
    let stil = if eng { Schrift::TextFett } else { Schrift::Titel };
    // „KolibriOS“: Pixelschrift doppelt gezogen, damit sie kräftig ist
    for d in 0..=i32::from(oldschool()) {
        ui::z_text(z, x + 5 + d, cy, 26, stil, wert_text(wert(k)), farbe_k);
    }
    formen.klein(z, x + KW - KLEIN - 5, cy - KLEIN / 2 - 1, farbe(k), farbe_k);
    if streifen > kh() / 2 {
        formen.gross(z, x + (KW - GROSS) / 2, y + kh() / 2 - 2, farbe(k), farbe_k);
    }
}

/// Leerer Platz: vertieftes Feld.
fn z_leer(z: &mut Zeichner<'_>, x: i32, y: i32) {
    let f = ui::farben();
    ui::z_schleier(z, (x, y, KW, kh()), 6, f.fuellung);
}

/// Rahmen in der Akzentfarbe hinter den gewählten Karten.
fn z_wahl(z: &mut Zeichner<'_>, x: i32, y: i32, h: i32) {
    z.rund(x - 2, y - 2, KW + 4, h + 4, Ecken::rund(if oldschool() { 0 } else { 8 }), if ui::farben().dunkel { misch(akzent(), 0xFFFFFF, 90) } else { akzent() });
}

/// Spalte `c`; `neu` = es liegt schon etwas dort, zuerst den Grund.
fn z_spalte(z: &mut Zeichner<'_>, formen: &Formen, st: &Stand, wahl: Option<Wahl>, c: usize, ys: &[i32], neu: bool) {
    let x = TX + c as i32 * SP;
    if neu {
        kern::fenster::grund_malen(z, (x - 2, 0, KW + 4, spalten_ende() + 4), Grundart::Grund);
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
            z_wahl(z, x, ys[i], ys[ys.len() - 1] + kh() - ys[i]);
        }
        // (Karten im Flug fehlen noch: Die letzte liegende ist ganz zu sehen)
        let naechste = ys.get(i + 1).filter(|_| i + 1 < st.spalten[c].len());
        let streifen = naechste.map_or(kh(), |y| y - ys[i]);
        // (den Rest verdeckt die nächste Karte, bis auf ihre runden Ecken; die
        // sind in Gerätepunkten aufgerundet, darum eine Reihe mehr)
        z.nur((x, ys[i], KW, streifen + RUND + 1), |z| z_karte(z, formen, x, ys[i], k, o, streifen));
    }
}

/// Platz rechts (Stapel, Ablage, Ziel) mit der obersten Karte.
fn z_platz(z: &mut Zeichner<'_>, formen: &Formen, (x, y): (i32, i32), karte: Option<(u8, bool)>, gewaehlt: bool, neu: bool) {
    if neu {
        kern::fenster::grund_malen(z, (x - 2, y - 2, KW + 4, kh() + 4), Grundart::Grund);
    }
    if gewaehlt {
        z_wahl(z, x, y, kh());
    }
    match karte {
        Some((k, offen)) => z_karte(z, formen, x, y, k, offen, kh()),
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
        ui::z_zeichen(z, x + KW / 2, y + kh() / 2, 24, Zeichen::Wiederholen, f.text2);
    }
    if p >= 2 && platz_karten(st, p).is_empty() {
        formen.gross(z, x + (KW - GROSS) / 2, y + (kh() - GROSS) / 2, p - 2, misch(f.text3, f.grund, 100));
    }
}

/// Was sich antippen lässt: die Plätze rechts, leere Spalten und jede offene
/// Karte samt denen, die mit ihr gehen.
fn tippfelder(st: &Stand, ys: &[Vec<i32>; 7]) {
    use kern::fenster::Tippfeld;
    let r = ecken().ol;
    let mut v: Vec<Tippfeld> = Vec::with_capacity(48);
    v.extend((0..PLAETZE).map(platz_lage).map(|(x, y)| Tippfeld::eins((x, y, KW, kh()), r)));
    for (c, karten) in st.spalten.iter().enumerate() {
        let (x, unten) = (TX + c as i32 * SP, ys[c].last().copied().unwrap_or(TY) + kh());
        let offen = karten.iter().zip(&ys[c]).filter(|((_, offen), _)| *offen).map(|(_, &y)| y);
        v.extend(offen.chain(karten.is_empty().then_some(TY)).map(|y| Tippfeld::eins((x, y, KW, unten - y), r)));
    }
    sys::tippfelder(&v);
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
            if offen && flug(k, c, (TX + c as i32 * SP, ys[i]), ys.get(i + 1).map_or(kh(), |y| y - ys[i])) {
                basis.spalten[c].retain(|&(q, _)| q != k);
            }
        }
    }
    if let Some(&k) = neu.ablage.last()
        && flug(k, 8, platz_lage(1), kh())
    {
        basis.ablage.pop();
    }
    for f in 0..4 {
        if let Some(&k) = neu.ziele[f].last()
            && flug(k, 9 + f, ziel_lage(f), kh())
        {
            basis.ziele[f].pop();
        }
    }
    (v, basis)
}

/// Karten am Finger.
struct Hand {
    wahl: Wahl,
    karten: Vec<u8>,
    /// Wo die erste lag, und die übrigen unter ihr
    von: (i32, i32),
    ys: Vec<i32>,
    /// so weit ist der Finger seither
    weg: (i32, i32),
    /// was sie gerade verdecken
    darunter: ui::Darunter,
}

impl Hand {
    fn neu(s: &Spiel, wahl: Wahl) -> Option<Hand> {
        let karten = s.karten(wahl);
        let (_, von) = lage_von(&s.st, *karten.first()?)?;
        let ys: Vec<i32> = karten.iter().filter_map(|&k| lage_von(&s.st, k)).map(|(_, l)| l.1 - von.1).collect();
        let darunter = ui::Darunter::neu(1, (KW + 4, ys.last()? + kh() + 4), kern::mass::display());
        Some(Hand { wahl, karten, von, ys, weg: (0, 0), darunter })
    }

    fn hoehe(&self) -> i32 {
        self.ys.last().map_or(0, |y| y + kh())
    }

    /// Dorthin, wo der Finger jetzt ist.
    fn malen(&mut self, z: &mut Zeichner<'_>, formen: &Formen) {
        self.darunter.zurueck(z);
        let ((x, y), h) = (self.von, self.hoehe());
        let weg = ui::unterwegs((x + self.weg.0, y + self.weg.1), (x, y), 0.0);
        let (karten, ys) = (&self.karten, &self.ys);
        self.darunter.malen(z, (x - 2, y - 2, KW + 4, h + 4), weg, |z| {
            z_wahl(z, x, y, h);
            for (i, &k) in karten.iter().enumerate() {
                z_karte(z, formen, x, y + ys[i], k, true, ys.get(i + 1).map_or(kh(), |n| n - ys[i]));
            }
        });
    }

    /// Losgelassen: von hier an ihre Plätze in `st`, dazu der Tisch ohne sie.
    fn fluege(&self, st: &Stand) -> (Vec<Flug>, Stand) {
        let nach: Vec<(i32, i32)> = self.karten.iter().filter_map(|&k| lage_von(st, k)).map(|l| l.1).collect();
        let flug = |(i, &nach): (usize, &(i32, i32))| Flug {
            k: self.karten[i],
            von: (self.von.0 + self.weg.0, self.von.1 + self.weg.1 + self.ys[i]),
            nach,
            streifen: self.ys.get(i + 1).map_or(kh(), |n| n - self.ys[i]),
        };
        (nach.iter().enumerate().map(flug).collect(), st.ohne(&self.karten))
    }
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
        tippfelder(st, ys);
    }

    /// Z135: Die Karten des letzten Zugs (oder die aus der Hand) fliegen in
    /// `ms` an ihren Platz. Liefert, was unter ihrem letzten Bild liegt: Es
    /// muss weg, wenn sie dort fest gezeichnet werden.
    fn fliegen(&mut self, s: &Spiel, formen: &Formen, ms: i32, mut hand: Option<Hand>) -> Option<ui::Darunter> {
        if !crate::bewegt() {
            return hand.map(|h| h.darunter);
        }
        let (fluege, basis) = match &hand {
            Some(h) => h.fluege(&s.st),
            None => fluege(&self.gezeigt.as_ref()?.0, &s.st),
        };
        if fluege.is_empty() {
            return None;
        }
        let ys: [Vec<i32>; 7] = core::array::from_fn(|c| s.spalte_ys(c));
        let mut darunter = ui::Darunter::neu(fluege.len(), (KW, kh()), kern::mass::display());
        let t0 = sys::zeit_ns();
        loop {
            let t = sys::bild_zeit().saturating_sub(t0) as f32 / (ms as f32 * 1e6);
            if t >= 1.0 && hand.is_none() {
                return Some(darunter);
            }
            let rest = 1.0 - t.min(1.0);
            let anteil = 1.0 - rest * rest * rest;
            sys::neuzeichnen(3);
            if let Some(mut h) = hand.take() {
                sys::malen(|z| h.darunter.zurueck(z));
            }
            self.zeigen(&basis, None, &ys, formen);
            sys::malen(|z| {
                darunter.zurueck(z);
                for f in &fluege {
                    let (x, y) = f.nach;
                    darunter.malen(z, (x, y, KW, kh()), ui::unterwegs(f.von, f.nach, anteil), |z| z_karte(z, formen, x, y, f.k, true, f.streifen));
                }
            });
            sys::neuzeichnen(2);
            sys::warten_bild();
        }
    }
}

fn zeit_text(s: u32) -> String {
    format!("{}:{:02}", s / 60, s % 60)
}

/// Züge, Zeit und Bestzeit.
fn leiste_zeichnen(s: &Spiel, sekunden: u32, beste: u32) {
    let f = ui::farben();
    let zeilen = [(t("Moves", "Züge"), s.st.zuege.to_string()), (t("Time", "Zeit"), zeit_text(sekunden)), (t("Best", "Rekord"), zeit_text(beste))];
    let n = if beste > 0 { 3 } else { 2 };
    let l = text_lage();
    let (x, y, w, _) = l;
    sys::malen(|z| {
        ui::z_grund(z, l);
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
fn knopf_malen(y: i32, was: Zeichen, name: &str, art: Art) {
    let l = (SX, y, SW, KNOPF_H);
    // unten ist der runde Knopf für „Zurück“ zu schmal: beides näher zur Mitte
    let (oben, seite, unten) = if oldschool() { (18, 20, 39) } else { (15, 18, 33) };
    ui::grund(l);
    sys::malen(|z| {
        let farbe = ui::z_flaeche(z, ui::farben(), l, art);
        ui::z_zeichen(z, SX + SW / 2, y + oben, seite, was, farbe);
        ui::z_mitte(z, SX + 1, y + unten, SW - 2, Schrift::Klein, name, farbe);
    });
}

/// „Zurück“ erst, wenn es etwas zurückzunehmen gibt, und nicht mehr nach dem
/// Sieg („KolibriOS“: immer).
fn zurueck_an(s: &Spiel) -> bool {
    s.zustand != Zustand::Gewonnen && (!s.verlauf.is_empty() || s.vorige.is_some()) || kern::thema::oldschool()
}

fn zurueck_malen(s: &Spiel) {
    knopf_malen(zurueck_y(), Zeichen::Rueckgaengig, t("Undo", "Zurück"), if zurueck_an(s) { Art::Normal } else { Art::Aus });
}

/// Gewonnen: Ergebnis mit „Neues Spiel“ über den leeren Spalten.
fn ergebnis_zeichnen(s: &Spiel, sekunden: u32, beste: u32, rekord: bool) {
    let f = ui::farben();
    let (x, y, w, h) = ergebnis();
    let mitte = x + w / 2;
    let oben = format!("{} {}   {} {}", t("Time", "Zeit"), zeit_text(sekunden), t("Moves", "Züge"), s.st.zuege);
    let unten = if rekord { t("New best time!", "Neue Bestzeit!").to_string() } else { format!("{} {}", t("Best time", "Bestzeit"), zeit_text(beste)) };
    sys::malen(|z| {
        kern::fenster::grund_malen(z, (TX - 2, 0, 7 * SP, spalten_ende() + 4), Grundart::Grund);
        ui::z_schleier(z, (x, y, w, h), 16, (f.gruen, if f.dunkel { 56 } else { 34 }));
        ui::z_schleier(z, (mitte - 24, y + 14, 48, 48), 24, (f.gruen, if f.dunkel { 90 } else { 56 }));
        ui::z_zeichen(z, mitte, y + 38, 24, Zeichen::SternVoll, f.gruen);
        ui::z_mitte(z, x + 8, y + 84, w - 16, Schrift::Gross, t("You won!", "Gewonnen!"), f.text);
        ui::z_mitte(z, x + 8, y + 112, w - 16, Schrift::Text, &oben, f.text);
        ui::z_mitte(z, x + 8, y + 134, w - 16, Schrift::Text, &unten, f.text2);
    });
    ui::knopf_mit(K_NOCHMAL, (mitte - 80, y + h - 56, 160, 44), Art::Haupt, Some(Zeichen::Neustart), t("New game", "Neues Spiel"));
}

/// Der Tisch: Hier zieht der Finger Karten.
fn tisch_flaeche() -> Lage {
    (0, 0, SX - 2, spalten_ende() + 4)
}

/// Beim ersten Mal: unter den Spalten, wie man spielt. (So breit, dass der
/// Satz auch in der Pixelschrift ganz dasteht.)
const HINWEIS: (&str, &str) = ("Drag a card, or tap it and its place.", "Karte ziehen oder Karte und Ziel antippen.");
fn hinweis_lage() -> Lage {
    (TX + 26, spalten_ende() - 62, 7 * SP - 57, 48)
}

fn hinweis_zeichnen() {
    let f = ui::farben();
    let l = hinweis_lage();
    sys::malen(|z| {
        ui::z_schleier(z, l, 16, (f.grund, 190));
        ui::z_mitte(z, l.0 + 6, l.1 + 15, l.2 - 12, Schrift::Klein, t(HINWEIS.0, HINWEIS.1), f.text);
        ui::z_mitte(z, l.0 + 6, l.1 + 33, l.2 - 12, Schrift::Klein, t("Tap twice to put it away.", "Zweimal antippen legt sie ab."), f.text2);
    });
}

/// Der Hinweis hat seinen Dienst getan und kommt nicht wieder.
fn hinweis_weg(hinweis: &mut bool) {
    *hinweis = false;
    let _ = konfig::widget_speichern(S_HINWEIS, "1");
}

fn fenster() {
    sys::fenster_fuellend((FX, FY, FW, FH + crate::hoeher(24)), 0xF0F0F0, t("Solitaire", "Solitär"));
}

fn zeichnen(s: &Spiel, tisch: &mut Tisch, formen: &Formen, hinweis: bool, beste: u32, rekord: bool) {
    let sekunden = s.uhr.sekunden();
    sys::neuzeichnen(1);
    fenster();
    ui::seite();
    tisch.gezeigt = None;
    tisch.zeichnen(s, formen);
    if s.zustand == Zustand::Gewonnen {
        ergebnis_zeichnen(s, sekunden, beste, rekord);
    } else {
        sys::zeichenflaeche_setzen(Some(tisch_flaeche()));
    }
    if hinweis {
        hinweis_zeichnen();
    }
    leiste_zeichnen(s, sekunden, beste);
    zurueck_malen(s);
    knopf_malen(neu_y(), Zeichen::Neustart, t("New", "Neu"), Art::Normal);
    for (id, y) in [(K_ZURUECK, zurueck_y()), (K_NEU, neu_y())] {
        ui::ziel(id, (SX, y, SW, KNOPF_H));
    }
    sys::neuzeichnen(2);
}

/// Programm „solitaer“.
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn programm() {
    sys::fenster_voraus(&fenster);
    let mut beste = konfig::bestzeit_solitaer();
    let saat = SAAT.swap(0, core::sync::atomic::Ordering::Relaxed);
    let (mut stand, da) = spielstand::Stand::laden("solitaer");
    let mut s = if FAST_GELOEST.swap(false, core::sync::atomic::Ordering::Relaxed) {
        Spiel::fast_geloest()
    } else if saat != 0 {
        Spiel::neu(saat)
    } else {
        Spiel::auspacken(&da).unwrap_or_else(|| Spiel::neu(sys::zeitzaehler() ^ 0x2545_F491))
    };
    let formen = Formen::neu();
    let mut tisch = Tisch::default();
    let mut rekord = false;
    let mut gezeigt = 0;
    let mut hinweis = s.zustand == Zustand::Bereit && konfig::widget_lesen(S_HINWEIS).is_none();
    // Finger auf dem Tisch: wo er aufsetzte, und die Karten, die er zieht
    let mut zug = Zug::neu(tisch_flaeche());
    let mut griff: Option<(Ort, (i32, i32))> = None;
    let mut hand: Option<Hand> = None;
    sys::maske(0xC000_0027);
    loop {
        // beim Abräumen alle 8 Hundertstel eine Karte
        let abraeumen = hand.is_none() && s.zustand == Zustand::Laeuft && !s.abraeumen_ruht && s.st.stapel.is_empty() && s.st.ablage.is_empty() && s.st.spalten.iter().flatten().all(|&(_, o)| o);
        // (mit Animationen fliegen sie statt zu warten)
        let mut ausgeteilt = false;
        let konnte_zurueck = zurueck_an(&s);
        let ereignis = if abraeumen && crate::bewegt() { sys::warte_bild() } else { sys::warte_ereignis_max(if abraeumen { 8 } else { 50 }) };
        if stand.takt(&mut s.uhr) {
            stand.sichern(s.packen());
        }
        // Fenster neu oder ein Knopf (zweiter Finger): Karten zurück
        if matches!(ereignis, 1 | 3) && hand.take().is_some() {
            zug.loslassen();
            zeichnen(&s, &mut tisch, &formen, hinweis, beste, rekord);
        }
        let mut los = false;
        let mut geaendert = match ereignis {
            0 => abraeumen && s.abraeumen(),
            1 => {
                zug.flaeche = tisch_flaeche();
                zeichnen(&s, &mut tisch, &formen, hinweis, beste, rekord);
                false
            }
            2 => {
                while sys::taste() & 0xFF != 1 {}
                false
            }
            3 => match sys::knopf_id() >> 8 {
                1 => {
                    stand.sichern(s.packen());
                    return;
                }
                K_NEU | K_NOCHMAL => {
                    let gewonnen = s.zustand == Zustand::Gewonnen;
                    s.neues(sys::zeitzaehler() ^ s.zufall);
                    ausgeteilt = true;
                    rekord = false;
                    if gewonnen {
                        // das Ergebnis muss weg
                        zeichnen(&s, &mut tisch, &formen, hinweis, beste, rekord);
                    }
                    true
                }
                K_ZURUECK => {
                    ausgeteilt = s.vorige.is_some();
                    s.zurueck()
                }
                _ => false,
            },
            6 => {
                let (m, druck) = (sys::maus(3), sys::druck_lage_holen());
                if m & 1 << 8 != 0 {
                    griff = druck.and_then(|(x, y)| Some((s.ort_bei(x, y)?, (x, y))));
                }
                let bild = zug.schritt_ab(m, druck);
                los = bild == Zugbild::Los;
                match (bild, griff) {
                    (Zugbild::Zieht(x, y), Some((ort, (gx, gy)))) => {
                        // (weiter weg ist es kein Tippen mehr, wie in `gesten`)
                        let nehmen = hand.is_none() && (x - gx).abs().max((y - gy).abs()) > 8;
                        if nehmen {
                            hand = s.wahl_bei(ort).and_then(|w| Hand::neu(&s, w));
                            griff = griff.filter(|_| hand.is_some());
                        }
                        if let Some(h) = &mut hand {
                            h.weg = (x - gx, y - gy);
                            sys::neuzeichnen(3);
                            if nehmen {
                                s.wahl = None;
                                if hinweis {
                                    hinweis_weg(&mut hinweis);
                                    zeichnen(&s, &mut tisch, &formen, false, beste, rekord);
                                    sys::neuzeichnen(3);
                                }
                                let ys: [Vec<i32>; 7] = core::array::from_fn(|c| s.spalte_ys(c));
                                tisch.zeigen(&s.st.ohne(&h.karten), None, &ys, &formen);
                            }
                            sys::malen(|z| h.malen(z, &formen));
                            sys::neuzeichnen(2);
                        }
                        false
                    }
                    // (die rechte Taste einer Maus tippt auch)
                    (Zugbild::Nichts, _) if m & 2 << 8 != 0 => druck.and_then(|(x, y)| s.ort_bei(x, y)).is_some_and(|ort| s.tippen(ort)),
                    _ => false,
                }
            }
            _ => false,
        };
        // (ein kurzer Tipp ist schon vorbei, oder der Finger ging neben dem
        // Fenster hoch)
        if zug.aktiv() && sys::maus(2) & 1 == 0 {
            zug.loslassen();
            los = true;
        }
        let mut abgelegt = None;
        if los && let Some((ort, (gx, gy))) = griff.take() {
            // (ein schneller Zug kann ganz zwischen zwei Abfragen liegen)
            let m = sys::maus(1);
            let (wx, wy) = ((m >> 16) as i16 as i32 - gx, m as i16 as i32 - gy);
            let weit = wx.abs().max(wy.abs()) > 8;
            if hand.is_none() && weit {
                s.wahl = None;
                hand = s.wahl_bei(ort).and_then(|w| Hand::neu(&s, w));
            }
            if let Some(mut h) = hand.take() {
                h.weg = (wx, wy);
                let (x, y) = h.von;
                s.loslassen(h.wahl, [(gx + wx, gy + wy), (x + wx + KW / 2, y + wy + kh() / 2)]);
                // (passt sie nicht, fliegt sie zurück)
                abgelegt = Some(h);
                geaendert = true;
            } else if !weit {
                geaendert |= s.tippen(ort);
            }
        }
        if s.zustand == Zustand::Laeuft && !s.uhr.laeuft() {
            s.uhr.los();
        }
        let rest = if geaendert && !ausgeteilt { tisch.fliegen(&s, &formen, if abraeumen { 80 } else { 170 }, abgelegt) } else { None };
        if s.zustand == Zustand::Gewonnen && s.uhr.laeuft() {
            s.uhr.halt();
            let zeit = s.uhr.sekunden().max(1);
            if beste == 0 || zeit < beste {
                beste = zeit;
                rekord = true;
                if !konfig::bestzeit_solitaer_setzen(beste) {
                    sys::debug_text("Solitaer: Bestzeit nicht gespeichert");
                }
            }
            zeichnen(&s, &mut tisch, &formen, false, beste, rekord);
        } else if geaendert && hinweis {
            // (die Spalten reichen unter ihn)
            if s.st.zuege > 0 {
                hinweis_weg(&mut hinweis);
            }
            zeichnen(&s, &mut tisch, &formen, hinweis, beste, rekord);
        } else if geaendert {
            // Quelle und Ziel eines Zugs zusammen zeigen
            sys::neuzeichnen(3);
            if let Some(mut darunter) = rest {
                sys::malen(|z| darunter.zurueck(z));
            }
            tisch.zeichnen(&s, &formen);
            if konnte_zurueck != zurueck_an(&s) {
                zurueck_malen(&s);
            }
            sys::neuzeichnen(2);
        }
        let jetzt = s.uhr.sekunden();
        // (nicht unter den Karten am Finger)
        if hand.is_none() && (geaendert || jetzt != gezeigt) {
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

    /// Der Satz passt auch in der Pixelschrift (8 je Zeichen); Bube und Dame
    /// heissen je nach Sprache anders.
    #[test]
    fn hinweis_und_werte() {
        assert!(HINWEIS.1.chars().count() as i32 * 8 <= hinweis_lage().2 - 12);
        assert_eq!([1, 10, 13].map(wert_text), ["A", "10", "K"]);
        assert_eq!([11, 12].map(wert_text), if t("e", "d") == "d" { ["B", "D"] } else { ["J", "Q"] });
    }

    /// Zeilenweise und gespiegelt gerechnet: jedes Zeichen bei jeder Grösse, die
    /// es gibt, wie mit allen Proben an jedem Punkt.
    #[test]
    fn zeichen_wie_mit_allen_proben() {
        for g in [KLEIN, GROSS].into_iter().flat_map(|g| [g, (g * 5 + 2) / 4, g * 2]) {
            for f in 0..4 {
                let mut gezaehlt = 0;
                zeichen(f, g, |x, y, ist| {
                    gezaehlt += 1;
                    let n = (0..16).filter(|k| in_form(f, ((x * 8 + k % 4 * 2 + 1) as f32) / (4 * g) as f32 - 1.0, ((y * 8 + k / 4 * 2 + 1) as f32) / (4 * g) as f32 - 1.0)).count();
                    assert_eq!(ist, ((n * 15 + 8) / 16) as u8, "Farbe {f}, {g} Punkte, ({x}, {y})");
                });
                assert_eq!(gezaehlt, g * g);
            }
        }
    }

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
    fn datei_hin_und_zurueck() {
        let mut s = Spiel::neu(5);
        assert!(s.packen().is_empty(), "nichts angefangen");
        for _ in 0..30 {
            assert!(s.ziehen());
        }
        let mut n = Spiel::auspacken(&s.packen()).unwrap();
        assert!(n.st == s.st && n.zustand == Zustand::Laeuft);
        // „Zurück“ reicht nach dem Öffnen noch einige Züge weit
        for _ in 0..VERLAUF_DATEI {
            assert!(n.zurueck() && s.zurueck());
            assert!(n.st == s.st);
        }
        assert!(!n.zurueck());
        // „Neu“ gibt es zurück, auch wenn dazwischen zweimal neu ausgeteilt wird
        let alt = s.st.clone();
        s.neues(6);
        s.neues(7);
        assert!(s.st != alt && !s.packen().is_empty());
        assert!(s.zurueck() && s.st == alt);
        s.neues(6);
        assert!(s.ziehen() && s.vorige.is_none(), "nach dem ersten Zug gilt das neue");
        // eine Karte doppelt, eine fehlt
        let mut d = s.packen();
        d[7] = d[8];
        assert!(Spiel::auspacken(&d).is_none());
    }

    #[test]
    fn gezogene_karten_loslassen() {
        let mut s = Spiel::neu(5);
        s.st.spalten[0] = vec![(6, true)];
        s.st.spalten[1] = vec![(26 + 5, true), (4, true)];
        // Finger neben den Spalten, aber die Karte liegt über der ersten
        let ((x, y), w) = (spalte_karte(&s, 0, 0), Wahl::Spalte(1, 0));
        assert!(!s.loslassen(Wahl::Spalte(1, 1), [(x, y), (x, y)]), "Fünf auf Sieben passt nicht");
        assert!(s.loslassen(w, [(-5, y), (x, y)]));
        assert_eq!(s.st.spalten[0], [(6, true), (26 + 5, true), (4, true)]);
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
        assert!(ys[18] + kh() <= spalten_ende(), "unterste Karte {}", ys[18]);
        assert!(ys[18] - ys[17] >= 6);
        // rechte Seite passt: Ziele neben der Spalte mit Text und Knöpfen
        assert!(TX + 6 * SP + KW + 8 <= RX && RX + RP + KW < SX - 2 && SX + SW <= 602);
        assert!(neu_y() + KNOPF_H <= spalten_ende() && TY + 3 * 42 - 8 <= zurueck_y() && SW >= ui::FINGER);
        assert_eq!(ziel_lage(3).1 + kh(), neu_y() + KNOPF_H, "unten bündig");
    }
}
