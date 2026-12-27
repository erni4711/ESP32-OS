//! Sudoku: 9 × 9 Felder, drei Stufen (Leicht, Mittel, Schwer). Jedes Rätsel
//! wird neu erzeugt und hat genau eine Lösung. Feld antippen wählt es aus,
//! eine Ziffer aus dem Zahlenblock trägt sie ein (auch Tasten 1–9, 0 oder
//! Rücktaste löscht, Pfeiltasten bewegen die Auswahl). Widersprüche in
//! Zeile, Spalte oder Block sind rot, gleiche Ziffern getönt.
//! „Hinweis“ trägt die richtige Ziffer ins gewählte Feld ein. Z39:
//! „Zug zurück“ (unter „Löschen“) nimmt die letzten Einträge der Reihe nach
//! zurück (auch Hinweise und Löschen), nach „Neues Spiel“ das ganze Rätsel.
//! „Notiz“: Ziffern werden klein ins Feld gemerkt; was in Zeile, Spalte oder
//! Block schon steht, verschwindet dort von selbst.

use crate::konfig;
use crate::spielstand::{Stand, Uhr};
use crate::ui::{self, Art, Lage, Schrift, Zeichen};
use kern::grafik::{Ecken, Zeichner, zu565};
use kern::sprache::t;
use kern::sys;
use kern::thema::{Grundart, Schleier, akzent, akzent_text, misch};

// Fenster (Bildschirmkoordinaten) – Arbeitsbereich 610 × 253
pub const FX: i32 = 10;
pub const FY: i32 = 4;
pub const FW: i32 = 620;
pub const FH: i32 = 306;

/// Spielfeld (Arbeitsbereich-Koordinaten) bei 360 Punkten Schirmhöhe
pub const BX: i32 = 8;
pub const BY: i32 = 2;
pub const ZELLE: i32 = 27;

/// Kantenlänge eines Felds: auf dem höheren Schirm 28 (dort genau 35
/// Displaypunkte: alle Felder und Linien sind gleich).
fn zelle() -> i32 {
    ZELLE + crate::hoeher(9) / 9
}

fn oben() -> i32 {
    BY + crate::hoeher(3)
}

fn seite() -> i32 {
    9 * zelle()
}

/// Rechts daneben: Zeit und Stand, Zahlenblock 3 × 3 mit den Werkzeugen,
/// unten Stufe und Neues Spiel
const PW: i32 = 60;
const PL: i32 = 6;
const BLOCK_W: i32 = 3 * PW + 2 * PL;

/// Linke Kante und Breite der rechten Seite.
fn tafel() -> (i32, i32) {
    let x = BX + seite() + 14;
    (x, FW - 10 - x - 8)
}

/// Höhe aller Tasten.
fn ph() -> i32 {
    44 + crate::hoeher(2)
}

/// Oberkante der Tastenreihe `n`; die vierte steht unten bündig mit dem Feld,
/// die anderen im gleichen Abstand darüber.
fn reihe(n: i32) -> i32 {
    oben() + seite() - ph() - (3 - n) * (ph() + PL)
}
pub const K_ZIFFER: u32 = 20;
pub const K_LOESCHEN: u32 = 30;
pub const K_HINWEIS: u32 = 31;
pub const K_STUFE: u32 = 32;
pub const K_NEU: u32 = 33;
/// Z39: Rückgängig
pub const K_ZURUECK: u32 = 34;
/// Ziffern als Notiz
pub const K_NOTIZ: u32 = 35;
/// Schlüssel der gewählten Stufe
const S_STUFE: &str = "sudoku_level";

/// Vorgegebene Ziffern je Stufe (Ziel; bei „Schwer“ bleiben es mehr, wenn
/// sich keine weitere entfernen lässt, ohne dass die Lösung mehrdeutig wird)
const VORGABEN: [usize; 3] = [38, 31, 25];

fn stufe_name(stufe: usize) -> &'static str {
    match stufe {
        0 => t("Easy", "Leicht"),
        1 => t("Medium", "Mittel"),
        _ => t("Hard", "Schwer"),
    }
}

/// Erlaubte Ziffern für Feld `i` als Bitmaske (Bit 1–9).
fn erlaubt(f: &[u8; 81], i: usize) -> u16 {
    let (x, y) = (i % 9, i / 9);
    let (bx, by) = (x / 3 * 3, y / 3 * 3);
    let mut belegt = 0u16;
    for k in 0..9 {
        belegt |= 1 << f[y * 9 + k];
        belegt |= 1 << f[k * 9 + x];
        belegt |= 1 << f[(by + k / 3) * 9 + bx + k % 3];
    }
    !belegt & 0x3FE
}

/// Zahl der Lösungen, höchstens `grenze` (Feld mit den wenigsten
/// Möglichkeiten zuerst, damit es auch am Board schnell geht).
fn loesungen(f: &mut [u8; 81], grenze: usize) -> usize {
    let mut best: Option<(usize, u16)> = None;
    for i in 0..81 {
        if f[i] == 0 {
            let m = erlaubt(f, i);
            if m == 0 {
                return 0;
            }
            if best.is_none_or(|(_, bm)| m.count_ones() < bm.count_ones()) {
                best = Some((i, m));
            }
        }
    }
    let Some((i, m)) = best else { return 1 };
    let mut n = 0;
    for z in 1..=9u8 {
        if m & 1 << z != 0 {
            f[i] = z;
            n += loesungen(f, grenze - n);
            f[i] = 0;
            if n >= grenze {
                break;
            }
        }
    }
    n
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Zustand {
    Laeuft,
    Geloest,
}

/// Spielstand (ohne Oberfläche – auch für Tests).
pub struct Spiel {
    pub feld: [u8; 81],
    pub vorgabe: [bool; 81],
    pub loesung: [u8; 81],
    pub stufe: usize,
    pub auswahl: Option<usize>,
    pub hinweise: u32,
    pub zustand: Zustand,
    zufall: u32,
    /// Notizen je Feld (Bit 1–9)
    pub notiz: [u16; 81],
    /// Feld, das eine Notiz eben nicht annahm: Die Ziffer steht schon daneben.
    pub nicht: Option<usize>,
    /// Ziffern kommen als Notiz ins Feld
    pub notieren: bool,
    uhr: Uhr,
    /// Z39: (Feld, Ziffer und Notizen vorher) je Änderung, für „Zurück“
    verlauf: Vec<(usize, u8, u16)>,
    /// das angefangene Rätsel vor „Neues Spiel“, bis zum ersten Eintrag
    vorige: Option<Box<Spiel>>,
}

impl Spiel {
    pub fn neu(saat: u32, stufe: usize) -> Spiel {
        let mut s = Spiel::leer(saat, stufe);
        s.erzeugen();
        s
    }

    fn leer(saat: u32, stufe: usize) -> Spiel {
        Spiel {
            feld: [0; 81],
            vorgabe: [false; 81],
            loesung: [0; 81],
            stufe: stufe.min(2),
            auswahl: None,
            hinweise: 0,
            zustand: Zustand::Laeuft,
            zufall: saat.max(1),
            notiz: [0; 81],
            nicht: None,
            notieren: false,
            uhr: Uhr::default(),
            verlauf: Vec::new(),
            vorige: None,
        }
    }

    /// Neues Rätsel; das angefangene holt „Zurück“ bis zum ersten Eintrag wieder.
    pub fn neues(&mut self, stufe: usize) {
        let alt = core::mem::replace(self, Spiel::neu(sys::zeitzaehler() ^ self.zufall, stufe));
        self.vorige = if alt.angefangen() { Some(Box::new(alt)) } else { alt.vorige };
    }

    fn angefangen(&self) -> bool {
        self.zustand == Zustand::Laeuft && !self.verlauf.is_empty()
    }

    /// Für die Datei: Stufe und Hinweise, Zeit, je Feld und je Schritt für
    /// „Zurück“ vier Byte; leer, wenn nichts angefangen ist.
    pub fn packen(&self) -> Vec<u8> {
        let s = self.vorige.as_deref().unwrap_or(self);
        if !s.angefangen() {
            return Vec::new();
        }
        let mut v = vec![s.stufe as u8, s.hinweise.min(255) as u8, 0, 0];
        v.extend(s.uhr.bytes());
        let mut dazu = |a: u8, b: u8, n: u16| v.extend([a, b, n as u8, (n >> 8) as u8]);
        for i in 0..81 {
            dazu(s.feld[i] | u8::from(s.vorgabe[i]) << 4, s.loesung[i], s.notiz[i]);
        }
        for &(i, z, n) in &s.verlauf[s.verlauf.len().saturating_sub(1500)..] {
            dazu(i as u8, z, n);
        }
        v
    }

    pub fn auspacken(d: &[u8]) -> Option<Spiel> {
        let (kopf, rest) = d.as_chunks::<4>().0.split_at_checked(2)?;
        let (felder, verlauf) = rest.split_at_checked(81)?;
        let mut s = Spiel::leer(sys::zeitzaehler(), kopf[0][0].into());
        s.hinweise = kopf[0][1].into();
        s.uhr = Uhr::aus(kopf[1]);
        for (i, &[z, l, a, b]) in felder.iter().enumerate() {
            (s.feld[i], s.vorgabe[i], s.loesung[i], s.notiz[i]) = (z & 15, z >> 4 != 0, l, u16::from_le_bytes([a, b]));
        }
        s.verlauf = verlauf.iter().map(|&[i, z, a, b]| (usize::from(i) % 81, z, u16::from_le_bytes([a, b]))).collect();
        Some(s)
    }

    fn zufall(&mut self) -> u32 {
        let mut x = self.zufall;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.zufall = x;
        x
    }

    fn mischen<T>(&mut self, v: &mut [T]) {
        for i in (1..v.len()).rev() {
            let j = self.zufall() as usize % (i + 1);
            v.swap(i, j);
        }
    }

    /// Volles Feld zufällig füllen (Rückverfolgung, Ziffern gemischt).
    fn voll(&mut self, f: &mut [u8; 81], i: usize) -> bool {
        if i == 81 {
            return true;
        }
        let mut z: [u8; 9] = [1, 2, 3, 4, 5, 6, 7, 8, 9];
        self.mischen(&mut z);
        let m = erlaubt(f, i);
        for &d in &z {
            if m & 1 << d != 0 {
                f[i] = d;
                if self.voll(f, i + 1) {
                    return true;
                }
            }
        }
        f[i] = 0;
        false
    }

    fn erzeugen(&mut self) {
        let mut f = [0u8; 81];
        self.voll(&mut f, 0);
        self.loesung = f;
        // Felder in zufälliger Reihenfolge leeren, solange die Lösung eindeutig bleibt
        let mut reihe: [usize; 81] = core::array::from_fn(|i| i);
        self.mischen(&mut reihe);
        let mut uebrig = 81;
        for &i in &reihe {
            if uebrig <= VORGABEN[self.stufe] {
                break;
            }
            let z = f[i];
            f[i] = 0;
            if loesungen(&mut f.clone(), 2) == 1 {
                uebrig -= 1;
            } else {
                f[i] = z;
            }
        }
        self.feld = f;
        self.vorgabe = core::array::from_fn(|i| f[i] != 0);
    }

    /// Steht in Zeile, Spalte oder Block von `i` dieselbe Ziffer?
    pub fn konflikt(&self, i: usize) -> bool {
        let z = self.feld[i];
        if z == 0 {
            return false;
        }
        let (x, y) = (i % 9, i / 9);
        let (bx, by) = (x / 3 * 3, y / 3 * 3);
        (0..9).any(|k| {
            [y * 9 + k, k * 9 + x, (by + k / 3) * 9 + bx + k % 3].into_iter().any(|j| j != i && self.feld[j] == z)
        })
    }

    pub fn konflikte(&self) -> usize {
        (0..81).filter(|&i| self.konflikt(i)).count()
    }

    pub fn frei(&self) -> usize {
        self.feld.iter().filter(|&&z| z == 0).count()
    }

    /// Ziffer (0 = löschen) ins gewählte Feld, bei „Notiz“ klein; liefert, ob
    /// sich etwas geändert hat.
    pub fn setzen(&mut self, z: u8) -> bool {
        self.nicht = None;
        let Some(i) = self.auswahl else { return false };
        if !self.notieren || z == 0 {
            return self.eintragen(i, z);
        }
        // (nur, was dort noch möglich ist: Anderes sähe man nicht)
        if self.zustand != Zustand::Laeuft || self.feld[i] != 0 || z > 9 {
            return false;
        }
        let geht = erlaubt(&self.feld, i) & 1 << z != 0;
        if geht {
            self.merken(i);
            self.notiz[i] ^= 1 << z;
        } else {
            self.nicht = Some(i);
        }
        geht
    }

    /// Ziffer getippt: Gibt es etwas neu zu zeichnen?
    fn getippt(&mut self, z: u8) -> bool {
        self.setzen(z) || self.nicht.is_some()
    }

    fn merken(&mut self, i: usize) {
        self.vorige = None;
        self.verlauf.push((i, self.feld[i], self.notiz[i]));
    }

    fn eintragen(&mut self, i: usize, z: u8) -> bool {
        // (Löschen nimmt erst die Ziffer weg, dann die Notizen darunter)
        let notizen_weg = z == 0 && self.feld[i] == 0 && self.notiz[i] != 0;
        if self.zustand == Zustand::Geloest || self.vorgabe[i] || (self.feld[i] == z && !notizen_weg) || z > 9 {
            return false;
        }
        self.merken(i);
        self.feld[i] = z;
        if notizen_weg {
            self.notiz[i] = 0;
        }
        if self.frei() == 0 && self.konflikte() == 0 {
            self.zustand = Zustand::Geloest;
        }
        true
    }

    /// Richtige Ziffer ins gewählte Feld (sonst ins erste freie).
    pub fn hinweis(&mut self) -> bool {
        if self.zustand == Zustand::Geloest {
            return false;
        }
        let i = match self.auswahl {
            Some(i) if !self.vorgabe[i] && self.feld[i] != self.loesung[i] => i,
            _ => match (0..81).find(|&i| self.feld[i] != self.loesung[i]) {
                Some(i) => i,
                None => return false,
            },
        };
        self.auswahl = Some(i);
        self.hinweise += 1;
        self.eintragen(i, self.loesung[i])
    }

    /// Z39: letzte Änderung zurücknehmen (wählt das Feld aus); gelöst ist
    /// gelöst.
    pub fn rueckgaengig(&mut self) -> bool {
        if self.zustand == Zustand::Geloest {
            return false;
        }
        if let Some(v) = self.vorige.take() {
            *self = *v;
            self.uhr.los();
            return true;
        }
        let Some((i, z, n)) = self.verlauf.pop() else { return false };
        (self.feld[i], self.notiz[i]) = (z, n);
        self.auswahl = Some(i);
        true
    }

    /// Auswahl mit den Pfeiltasten bewegen.
    pub fn bewegen(&mut self, dx: i32, dy: i32) {
        let i = self.auswahl.unwrap_or(40) as i32;
        let (x, y) = ((i % 9 + dx).rem_euclid(9), (i / 9 + dy).rem_euclid(9));
        self.auswahl = Some((y * 9 + x) as usize);
    }
}

static ZULETZT: crate::Textmerker = crate::Textmerker::neu();

/// Feste Saat für das erste Spiel (nur Tests; 0 = nach der Uhr).
pub static SAAT: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// Letzter Stand als Text („frei 43, Konflikte 0, Zeit 12, Leicht, Laeuft“).
pub fn zuletzt() -> String {
    ZULETZT.holen()
}

/// Mitte des Felds (Spalte, Zeile) im Arbeitsbereich – für Tests.
pub fn feld_mitte(x: usize, y: usize) -> (i32, i32) {
    let z = zelle();
    (BX + x as i32 * z + z / 2, oben() + y as i32 * z + z / 2)
}

fn knopf_lage(id: u32) -> Lage {
    let ((sx, sw), ph) = (tafel(), ph());
    // Spalte der Werkzeuge rechts vom Zahlenblock
    let (kx, kw) = (sx + BLOCK_W + 11, sw - BLOCK_W - 11);
    match id {
        K_LOESCHEN => (kx, reihe(0), kw, ph),
        K_ZURUECK => (kx, reihe(1), kw, ph),
        K_HINWEIS => (kx, reihe(2), kw, ph),
        // unter der 7 bzw. unter 8 und 9
        K_NOTIZ => (sx, reihe(3), PW, ph),
        K_STUFE => (sx + PW + PL, reihe(3), 2 * PW + PL, ph),
        K_NEU => (kx, reihe(3), kw, ph),
        _ => {
            let n = (id - K_ZIFFER) as i32;
            (sx + n % 3 * (PW + PL), reihe(n / 3), PW, ph)
        }
    }
}

fn feld_bei(x: i32, y: i32) -> Option<usize> {
    let (fx, fy) = ((x - BX).div_euclid(zelle()), (y - oben()).div_euclid(zelle()));
    (x >= BX && y >= oben() && fx < 9 && fy < 9).then_some((fy * 9 + fx) as usize)
}

/// Tönung eines Felds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ton {
    Keiner,
    /// Zeile, Spalte oder Block der Auswahl
    Nachbar,
    /// dieselbe Ziffer wie in der Auswahl
    Gleich,
    Auswahl,
    /// Ziffer doppelt
    Doppelt,
}

/// Farbe einer Ziffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tinte {
    Vorgabe,
    Eigen,
    Falsch,
}

/// Was auf einem Feld zu sehen ist: Ziffer, Tönung, Farbe, Notizen.
type Bild = (u8, Ton, Tinte, u16);

fn bild(s: &Spiel, i: usize) -> Bild {
    let (x, y, z) = (i % 9, i / 9, s.feld[i]);
    let falsch = s.konflikt(i);
    let ton = match s.auswahl.map(|a| (a % 9, a / 9, s.feld[a])) {
        Some((gx, gy, _)) if (gx, gy) == (x, y) => Ton::Auswahl,
        _ if falsch => Ton::Doppelt,
        Some((_, _, gz)) if gz != 0 && gz == z => Ton::Gleich,
        Some((gx, gy, _)) if gx == x || gy == y || (gx / 3, gy / 3) == (x / 3, y / 3) => Ton::Nachbar,
        _ => Ton::Keiner,
    };
    let notiz = if z == 0 && s.notiz[i] != 0 { s.notiz[i] & erlaubt(&s.feld, i) } else { 0 };
    (z, ton, if falsch { Tinte::Falsch } else if s.vorgabe[i] { Tinte::Vorgabe } else { Tinte::Eigen }, notiz)
}

/// Radius der Ecken des Spielfelds.
const RADIUS: i32 = 10;

/// Fläche von Feld `i` zwischen den Linien (rechts und unten von jedem Feld
/// ein Punkt, zwischen den Blöcken zwei).
fn feld_lage(i: usize) -> Lage {
    let z = zelle();
    let kante = |k: i32| k * z + i32::from(k > 0 && k % 3 == 0);
    let ende = |k: i32| (k + 1) * z - i32::from(k < 8);
    let (x, y) = (i as i32 % 9, i as i32 / 9);
    (BX + kante(x), oben() + kante(y), ende(x) - kante(x), ende(y) - kante(y))
}

fn z_feld(z: &mut Zeichner<'_>, i: usize, (ziffer, ton, tinte, notiz): Bild) {
    let f = ui::farben();
    let alt = kern::thema::oldschool();
    let (x0, y0, w, h) = feld_lage(i);
    let mut ecken = Ecken::default();
    match i {
        _ if alt => {}
        0 => ecken.ol = RADIUS,
        8 => ecken.or = RADIUS,
        80 => ecken.ur = RADIUS,
        72 => ecken.ul = RADIUS,
        _ => {}
    }
    let mut flaeche = |(c, a): Schleier| {
        let c = zu565(c);
        z.rund_mit(x0, y0, w, h, ecken, ((a + 4) / 8).clamp(1, 32) as u32, &|_| c);
    };
    flaeche(if alt { (f.flaeche, 256) } else { (0xFFFFFF, if f.dunkel { 20 } else { 168 }) });
    match ton {
        Ton::Keiner => {}
        Ton::Nachbar => flaeche((akzent(), if f.dunkel { 56 } else { 26 })),
        Ton::Gleich => flaeche((akzent(), if f.dunkel { 128 } else { 80 })),
        Ton::Auswahl => flaeche((if tinte == Tinte::Falsch { f.rot } else { akzent() }, 256)),
        Ton::Doppelt => flaeche((f.rot, if f.dunkel { 72 } else { 40 })),
    }
    if ziffer == 0 {
        // klein in 3 × 3, jede an ihrem Platz
        let farbe = zu565(if ton == Ton::Auswahl { 0xFFFFFF } else { f.text2 });
        for n in (0..9).filter(|n| notiz & 2 << n != 0) {
            let (x, y) = (x0 + w / 2 - 11 + n % 3 * 8, y0 + h / 2 - 11 + n / 3 * 8);
            kern::schrift::glatt_zeichnen(z, &[0x31 + n as u32], kern::schrift::Kodierung::Cp866Klein, 1, x, y, farbe);
        }
        return;
    }
    let farbe = match tinte {
        _ if ton == Ton::Auswahl => 0xFFFFFF,
        Tinte::Falsch => if f.dunkel { misch(f.rot, 0xFFFFFF, 120) } else { f.rot },
        Tinte::Vorgabe => f.text,
        Tinte::Eigen => akzent_text(),
    };
    if tinte == Tinte::Falsch {
        // auch ohne Farbe zu erkennen: Strich unter der Ziffer
        z.rund(x0 + w / 2 - 6, y0 + h - 4, 12, 2, Ecken::default(), farbe);
    }
    let t = (b'0' + ziffer) as char;
    ui::z_mitte(z, x0, y0 + h / 2, w, Schrift::Titel, t.encode_utf8(&mut [0; 4]), farbe);
}

/// Im hellen Design ohne Glas ist der Grund fast so weiss wie die Felder: ein
/// feiner Rand darum wie bei den Karten.
fn z_rand(z: &mut Zeichner<'_>) {
    let f = ui::farben();
    if !(f.dunkel || kern::thema::klarheit(&f.fenster).is_some() || kern::thema::oldschool()) {
        z.rund_rand(BX - 1, oben() - 1, seite() + 2, seite() + 2, Ecken::rund(RADIUS + 1), f.grund, misch(f.grund, f.text, 34));
    }
}

/// Linien zwischen den Feldern, dicker zwischen den Blöcken.
fn z_linien(z: &mut Zeichner<'_>) {
    let f = ui::farben();
    let (g, lang, y) = (zelle(), seite(), oben());
    for k in 1..9 {
        let (dick, a) = if k % 3 == 0 { (2, 21) } else { (1, if f.dunkel { 10 } else { (f.linie.1 / 8 + 1) as u32 }) };
        z.haarschleier(BX + k * g - 1, y, dick, lang, f.text, a);
        z.haarschleier(BX, y + k * g - 1, lang, dick, f.text, a);
    }
}

/// Felder zeichnen, die seit `alt` anders aussehen; `ganz` = mit Grund und
/// Linien.
fn brett_zeichnen(s: &Spiel, alt: &mut [Option<Bild>; 81], ganz: bool) {
    if ganz {
        *alt = [None; 81];
    }
    let neu: [Bild; 81] = core::array::from_fn(|i| bild(s, i));
    sys::malen(|z| {
        if ganz {
            z_rand(z);
        }
        for (i, (a, n)) in alt.iter_mut().zip(neu).enumerate() {
            if *a == Some(n) {
                continue;
            }
            if !ganz {
                let l = feld_lage(i);
                kern::fenster::grund_malen(z, l, Grundart::Grund);
                // (die Rundung des Rands liegt in den Eckfeldern)
                z.nur(l, z_rand);
            }
            *a = Some(n);
            z_feld(z, i, n);
        }
        if ganz {
            z_linien(z);
        }
    });
}

fn zeit_text(s: u32) -> String {
    format!("{}:{:02}", s / 60, s % 60)
}

/// Zeit und Stand über dem Zahlenblock; nach dem Lösen steht hier und
/// darunter das Ergebnis.
fn leiste_zeichnen(s: &Spiel) {
    let f = ui::farben();
    let sekunden = s.uhr.sekunden();
    let (frei, konflikte) = (s.frei(), s.konflikte());
    ZULETZT.setzen(&format!("frei {frei}, Konflikte {konflikte}, Zeit {sekunden}, {}, {:?}", stufe_name(s.stufe), s.zustand));
    if s.zustand == Zustand::Geloest {
        return;
    }
    let zeit = zeit_text(sekunden);
    let (stand, farbe) = if konflikte > 0 {
        (t("Red: digit twice", "Rot: Ziffer doppelt").to_string(), if f.dunkel { misch(f.rot, 0xFFFFFF, 120) } else { f.rot })
    } else {
        (format!("{} {frei}", t("Empty fields:", "Freie Felder:")), f.text)
    };
    let hilfe = if s.auswahl.is_none() {
        t("Tap a field, then a digit", "Feld antippen, dann Ziffer")
    } else if s.notieren && s.nicht == s.auswahl {
        // sonst sähe der Knopf kaputt aus
        t("Already in this line or block", "Steht schon in Reihe oder Block")
    } else {
        ""
    };
    let (x, w) = tafel();
    let (y, h) = (oben(), 40);
    sys::malen(|z| {
        ui::z_grund(z, (x, y, w, h));
        let tx = x + 84;
        ui::z_text(z, x + 2, y + h / 2, 80, Schrift::Gross, &zeit, f.text);
        if !hilfe.is_empty() {
            ui::z_text(z, tx, y + 10, x + w - tx, Schrift::Text, &stand, farbe);
            ui::z_text(z, tx, y + 29, x + w - tx, Schrift::Klein, hilfe, f.text2);
        } else {
            ui::z_text(z, tx, y + h / 2, x + w - tx, Schrift::Text, &stand, farbe);
        }
    });
}

/// Gelöst: Ergebnis statt Zahlenblock und Werkzeugen.
fn ergebnis_zeichnen(s: &Spiel) {
    let f = ui::farben();
    let (x, w) = tafel();
    let l = (x, oben(), w, reihe(2) + ph() - oben());
    let zeit = format!("{} {}", t("Time", "Zeit"), zeit_text(s.uhr.sekunden()));
    let hinweise = if s.hinweise > 0 { crate::anzahl(s.hinweise as usize, ("hint", "Hinweis"), ("hints", "Hinweise")) } else { String::new() };
    let mitte = l.0 + l.2 / 2;
    let y0 = l.1 + crate::hoeher(8) / 2 + if hinweise.is_empty() { 10 } else { 0 };
    sys::malen(|z| {
        ui::z_schleier(z, l, 16, (f.gruen, if f.dunkel { 56 } else { 34 }));
        ui::z_schleier(z, (mitte - 26, y0 + 18, 52, 52), 26, (f.gruen, if f.dunkel { 90 } else { 56 }));
        ui::z_zeichen(z, mitte, y0 + 44, 30, Zeichen::SternVoll, f.gruen);
        ui::z_mitte(z, l.0 + 8, y0 + 96, l.2 - 16, Schrift::Gross, t("Solved!", "Gelöst!"), f.text);
        ui::z_mitte(z, l.0 + 8, y0 + 126, l.2 - 16, Schrift::Text, &zeit, f.text);
        ui::z_mitte(z, l.0 + 8, y0 + 150, l.2 - 16, Schrift::Text, &hinweise, f.text2);
    });
}

/// „Zug zurück“ erst, wenn es etwas zurückzunehmen gibt („KolibriOS“: immer).
fn zurueck_an(s: &Spiel) -> bool {
    !s.verlauf.is_empty() || s.vorige.is_some() || kern::thema::oldschool()
}

fn zeichnen(s: &Spiel, alt: &mut [Option<Bild>; 81]) {
    let geloest = s.zustand == Zustand::Geloest;
    sys::neuzeichnen(1);
    sys::fenster_fuellend((FX, FY, FW, FH + crate::hoeher(24)), 0xF0F0F0, "Sudoku");
    let g = zelle();
    sys::tippfelder(&[kern::fenster::Tippfeld { lage: (BX, oben(), g, g), schritt: (g, g), anzahl: (9, 9), rund: 0 }]);
    ui::seite();
    brett_zeichnen(s, alt, true);
    if geloest {
        ergebnis_zeichnen(s);
    } else {
        let f = ui::farben();
        // „KolibriOS“: Pixelschrift doppelt so gross
        let stil = if kern::thema::oldschool() { Schrift::Riesig } else { Schrift::Gross };
        sys::malen(|z| {
            for n in 0..9u8 {
                let l = knopf_lage(K_ZIFFER + u32::from(n));
                ui::z_perle(z, l, ui::KNOPF_R, f.perle);
                ui::z_mitte(z, l.0, l.1 + l.3 / 2, l.2, stil, ((b'1' + n) as char).encode_utf8(&mut [0; 4]), f.text);
            }
        });
        for id in K_ZIFFER..K_ZIFFER + 9 {
            ui::ziel(id, knopf_lage(id));
        }
        for (id, was, name) in [
            (K_LOESCHEN, Some(Zeichen::Radierer), t("Erase", "Löschen")),
            (K_ZURUECK, Some(Zeichen::Rueckgaengig), if s.vorige.is_some() { t("Old game", "Altes Spiel") } else { t("Undo", "Zug zurück") }),
            (K_HINWEIS, Some(Zeichen::Info), t("Hint", "Hinweis")),
            (K_NOTIZ, None, t("Notes", "Notiz")),
        ] {
            let art = match id {
                K_ZURUECK if !zurueck_an(s) => Art::Aus,
                K_NOTIZ if s.notieren => Art::Haupt,
                _ => Art::Normal,
            };
            ui::knopf_mit(id, knopf_lage(id), art, was, name);
        }
    }
    leiste_zeichnen(s);
    ui::knopf(K_STUFE, knopf_lage(K_STUFE), Art::Normal, &format!("{}: {}", t("Level", "Stufe"), stufe_name(s.stufe)));
    ui::knopf_mit(K_NEU, knopf_lage(K_NEU), if geloest { Art::Haupt } else { Art::Normal }, Some(Zeichen::Neustart), t("New game", "Neues Spiel"));
    sys::neuzeichnen(2);
}

/// Programm „sudoku“.
pub fn programm() {
    let saat = SAAT.swap(0, core::sync::atomic::Ordering::Relaxed);
    let (mut stand, da) = Stand::laden("sudoku");
    let mut s = if saat != 0 {
        Spiel::neu(saat, 0)
    } else {
        Spiel::auspacken(&da).unwrap_or_else(|| Spiel::neu(sys::zeitzaehler() ^ 0x2545_F491, konfig::widget_lesen(S_STUFE).and_then(|w| w.trim().parse().ok()).unwrap_or(0)))
    };
    s.uhr.los();
    let mut alt = [None; 81];
    let mut gezeigt = 0;
    sys::maske(0xC000_0027);
    loop {
        let ereignis = sys::warte_ereignis_max(50);
        if stand.takt(&mut s.uhr) {
            stand.sichern(s.packen());
        }
        let konnte_zurueck = (s.vorige.is_some(), zurueck_an(&s));
        let geaendert = match ereignis {
            0 => {
                if s.uhr.laeuft() && s.uhr.sekunden() != gezeigt {
                    gezeigt = s.uhr.sekunden();
                    leiste_zeichnen(&s);
                }
                false
            }
            1 => {
                zeichnen(&s, &mut alt);
                false
            }
            2 => {
                let mut g = false;
                loop {
                    let c = sys::taste();
                    if c & 0xFF == 1 {
                        break;
                    }
                    g |= match (c >> 8) & 0xFF {
                        k @ 0x31..=0x39 => s.getippt(k as u8 - b'0'),
                        0x30 | 8 | 0xB6 => s.setzen(0),
                        0xB0 => {
                            s.bewegen(-1, 0);
                            true
                        }
                        0xB3 => {
                            s.bewegen(1, 0);
                            true
                        }
                        0xB2 => {
                            s.bewegen(0, -1);
                            true
                        }
                        0xB1 => {
                            s.bewegen(0, 1);
                            true
                        }
                        _ => false,
                    };
                }
                g
            }
            3 => match sys::knopf_id() >> 8 {
                1 => {
                    stand.sichern(s.packen());
                    return;
                }
                id @ K_ZIFFER..=28 => s.getippt((id - K_ZIFFER + 1) as u8),
                K_LOESCHEN => s.setzen(0),
                K_HINWEIS => s.hinweis(),
                K_ZURUECK if s.vorige.is_none() => s.rueckgaengig(),
                K_NOTIZ => {
                    s.notieren = !s.notieren;
                    zeichnen(&s, &mut alt);
                    false
                }
                id @ (K_STUFE | K_NEU | K_ZURUECK) => {
                    let stufe = s.stufe;
                    if id == K_ZURUECK {
                        s.rueckgaengig();
                    } else {
                        s.neues(if id == K_STUFE { (stufe + 1) % 3 } else { stufe });
                        s.uhr.los();
                    }
                    if s.stufe != stufe && !konfig::widget_speichern(S_STUFE, &s.stufe.to_string()) {
                        sys::debug_text("Sudoku: Stufe nicht gespeichert");
                    }
                    zeichnen(&s, &mut alt);
                    sys::debug_text(&format!("Sudoku: neu → {}", zuletzt()));
                    false
                }
                _ => false,
            },
            6 => {
                let m = sys::maus(3);
                match sys::druck_lage_holen().and_then(|(px, py)| feld_bei(px, py)) {
                    Some(i) if m & 3 << 8 != 0 && s.auswahl != Some(i) => {
                        s.auswahl = Some(i);
                        true
                    }
                    _ => false,
                }
            }
            _ => false,
        };
        if geaendert {
            let geloest = s.zustand == Zustand::Geloest && s.uhr.laeuft();
            if geloest {
                s.uhr.halt();
            }
            if geloest || konnte_zurueck != (s.vorige.is_some(), zurueck_an(&s)) {
                zeichnen(&s, &mut alt);
            } else {
                brett_zeichnen(&s, &mut alt, false);
                leiste_zeichnen(&s);
            }
            sys::debug_text(&format!("Sudoku: Auswahl {:?} → {}", s.auswahl, zuletzt()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raetsel_eindeutig_und_loesung_gueltig() {
        for (saat, stufe) in [(1, 0), (7, 1), (42, 2), (1234, 2)] {
            let s = Spiel::neu(saat, stufe);
            // Lösung: jede Zeile, Spalte, jeder Block 1–9
            let mut l = Spiel::neu(saat, stufe);
            l.feld = s.loesung;
            assert_eq!(l.konflikte(), 0);
            assert!(s.loesung.iter().all(|&z| (1..=9).contains(&z)));
            // Vorgaben stimmen mit der Lösung überein, Rätsel eindeutig
            assert!((0..81).all(|i| s.feld[i] == 0 || s.feld[i] == s.loesung[i]));
            assert_eq!(loesungen(&mut s.feld.clone(), 2), 1, "Saat {saat}");
            let vorgaben = 81 - s.frei();
            assert!(vorgaben >= VORGABEN[stufe] && vorgaben <= VORGABEN[stufe] + 6, "Saat {saat} Stufe {stufe}: {vorgaben} Vorgaben");
        }
    }

    /// Erzeugungszeit je Stufe (PC) – zur Abschätzung fürs Board.
    #[test]
    fn erzeugungszeit() {
        for stufe in 0..3 {
            let t = std::time::Instant::now();
            for saat in 1..=20 {
                Spiel::neu(saat * 7919, stufe);
            }
            let je = t.elapsed() / 20;
            eprintln!("Sudoku Stufe {stufe}: {je:?} je Rätsel");
            // am PC höchstens ~3 ms; das Board ist etwa 20–40-mal langsamer
            assert!(je < std::time::Duration::from_millis(30), "{je:?}");
        }
    }

    #[test]
    fn zurueck_der_reihe_nach() {
        let mut s = Spiel::neu(11, 0);
        let i = (0..81).find(|&i| !s.vorgabe[i]).unwrap();
        s.auswahl = Some(i);
        assert!(s.setzen(3));
        assert!(s.setzen(4));
        assert!(s.setzen(0));
        assert!(s.rueckgaengig());
        assert_eq!(s.feld[i], 4);
        assert!(s.rueckgaengig());
        assert_eq!(s.feld[i], 3);
        assert!(s.rueckgaengig());
        assert_eq!(s.feld[i], 0);
        assert!(!s.rueckgaengig(), "Verlauf leer");
        // Vorgabe bleibt fest (kein Eintrag im Verlauf)
        s.auswahl = (0..81).find(|&i| s.vorgabe[i]);
        assert!(!s.setzen(0));
        assert!(!s.rueckgaengig());
    }

    #[test]
    fn eintragen_konflikt_und_loesen() {
        let mut s = Spiel::neu(5, 0);
        let leer: Vec<usize> = (0..81).filter(|&i| s.feld[i] == 0).collect();
        // Vorgaben lassen sich nicht ändern
        let fest = (0..81).find(|&i| s.vorgabe[i]).unwrap();
        s.auswahl = Some(fest);
        assert!(!s.setzen(0));
        // falsche Ziffer, die in der Zeile schon steht → Konflikt
        let i = leer[0];
        let y = i / 9;
        let doppelt = (0..9).map(|k| s.feld[y * 9 + k]).find(|&z| z != 0).unwrap();
        s.auswahl = Some(i);
        assert!(s.setzen(doppelt));
        assert!(s.konflikt(i));
        assert!(s.setzen(0));
        assert_eq!(s.konflikte(), 0);
        // alles richtig eintragen (das letzte per Hinweis) → gelöst
        for &j in &leer[..leer.len() - 1] {
            s.auswahl = Some(j);
            assert!(s.setzen(s.loesung[j]));
        }
        assert_eq!(s.zustand, Zustand::Laeuft);
        s.auswahl = None;
        assert!(s.hinweis());
        assert_eq!((s.zustand, s.hinweise, s.frei()), (Zustand::Geloest, 1, 0));
        assert!(!s.setzen(0), "nach dem Lösen keine Änderung");
    }

    #[test]
    fn auswahl_und_lage() {
        let mut s = Spiel::neu(3, 1);
        s.bewegen(1, 0);
        assert_eq!(s.auswahl, Some(41));
        s.auswahl = Some(0);
        s.bewegen(-1, -1);
        assert_eq!(s.auswahl, Some(80));
        assert_eq!(feld_bei(feld_mitte(4, 7).0, feld_mitte(4, 7).1), Some(7 * 9 + 4));
        assert_eq!(feld_bei(BX - 1, BY), None);
        assert_eq!(feld_bei(BX + seite(), BY), None);
        // Ziffer 5 in der Mitte des Zahlenblocks, nichts überlappt, alles im
        // Arbeitsbereich
        let ((sx, _), ph) = (tafel(), ph());
        assert_eq!(knopf_lage(K_ZIFFER + 4), (sx + PW + PL, reihe(3) - 2 * (ph + PL), PW, ph));
        let alle: Vec<Lage> = (K_ZIFFER..K_ZIFFER + 9).chain(K_LOESCHEN..=K_NOTIZ).map(knopf_lage).collect();
        for (i, a) in alle.iter().enumerate() {
            assert!(a.0 >= sx && a.0 + a.2 <= 602 && a.1 + a.3 <= oben() + seite() && a.2 >= ui::FINGER && a.3 >= ui::FINGER, "{a:?}");
            assert!(alle[..i].iter().all(|b| a.0 + a.2 + 4 <= b.0 || b.0 + b.2 + 4 <= a.0 || a.1 + a.3 + 4 <= b.1 || b.1 + b.3 + 4 <= a.1), "{a:?}");
        }
    }

    #[test]
    fn feld_bilder() {
        let mut s = Spiel::neu(5, 0);
        let i = (0..81).find(|&i| !s.vorgabe[i]).unwrap();
        assert_eq!(bild(&s, i), (0, Ton::Keiner, Tinte::Eigen, 0));
        s.auswahl = Some(i);
        assert_eq!(bild(&s, i).1, Ton::Auswahl);
        assert_eq!(bild(&s, i / 9 * 9 + (i + 1) % 9).1, Ton::Nachbar);
        // Ziffer, die in der Zeile schon steht: beide rot
        let k = (0..9).map(|k| i / 9 * 9 + k).find(|&k| s.vorgabe[k]).unwrap();
        assert!(s.setzen(s.feld[k]));
        assert_eq!((bild(&s, i).2, bild(&s, k)), (Tinte::Falsch, (s.feld[k], Ton::Doppelt, Tinte::Falsch, 0)));
    }

    #[test]
    fn notizen() {
        let mut s = Spiel::neu(5, 2);
        // ein Feld mit zwei Möglichkeiten und ein freies daneben
        let i = (0..81).find(|&i| s.feld[i] == 0 && erlaubt(&s.feld, i).count_ones() >= 2).unwrap();
        let geht = |z: u8, s: &Spiel| erlaubt(&s.feld, i) & 1 << z != 0;
        let a = (1..=9).find(|&z| geht(z, &s)).unwrap();
        let b = (a + 1..=9).find(|&z| geht(z, &s)).unwrap();
        let nicht = (1..=9).find(|&z| !geht(z, &s)).unwrap();
        (s.auswahl, s.notieren) = (Some(i), true);
        assert!(s.setzen(a) && s.setzen(b) && !s.setzen(nicht), "nur Mögliches");
        assert_eq!((bild(&s, i).3, s.frei()), (1 << a | 1 << b, s.feld.iter().filter(|&&z| z == 0).count()));
        // steht die Ziffer daneben, ist die Notiz dort weg (und kommt wieder)
        let j = (0..9).map(|k| i / 9 * 9 + k).find(|&j| j != i && s.feld[j] == 0).unwrap();
        (s.auswahl, s.notieren) = (Some(j), false);
        assert!(s.setzen(a));
        assert_eq!(bild(&s, i).3, 1 << b);
        assert!(s.setzen(0));
        assert_eq!(bild(&s, i).3, 1 << a | 1 << b);
        // eine Ziffer liegt über den Notizen; Löschen nimmt erst sie, dann die
        // Notizen weg; „Zurück“ holt beides
        s.auswahl = Some(i);
        assert!(s.setzen(b));
        assert_eq!((bild(&s, i).0, bild(&s, i).3), (b, 0));
        assert!(s.setzen(0) && bild(&s, i).3 != 0 && s.setzen(0) && bild(&s, i).3 == 0 && !s.setzen(0));
        assert!(s.rueckgaengig());
        assert_eq!(bild(&s, i).3, 1 << a | 1 << b);
    }

    #[test]
    fn neues_raetsel_und_datei() {
        let mut s = Spiel::neu(5, 1);
        assert!(s.packen().is_empty(), "noch nichts angefangen");
        let i = (0..81).find(|&i| !s.vorgabe[i]).unwrap();
        s.auswahl = Some(i);
        assert!(s.setzen(s.loesung[i]) && s.hinweis());
        s.notiz[7] = 0x3FE;
        let alt = (s.feld, s.vorgabe, s.loesung, s.notiz, s.verlauf.clone(), s.stufe, s.hinweise);
        s.neues(2);
        s.neues(0);
        let n = Spiel::auspacken(&s.packen()).unwrap();
        assert_eq!((n.feld, n.vorgabe, n.loesung, n.notiz, n.verlauf, n.stufe, n.hinweise), alt, "ein Rätsel ohne Eintrag verdrängt das alte nicht");
        assert!(s.rueckgaengig());
        assert_eq!((s.feld, s.stufe), (alt.0, 1));
        s.neues(0);
        s.auswahl = (0..81).find(|&i| !s.vorgabe[i]);
        assert!(s.setzen(1) && s.rueckgaengig() && !s.rueckgaengig(), "nach dem ersten Eintrag gilt das neue");
        assert!(Spiel::auspacken(&[0; 99]).is_none());
    }
}
