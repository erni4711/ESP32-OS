//! Paare (Gedächtnisspiel): 24 verdeckte Karten, je zwei mit demselben
//! Bild (Symbole des Systems, jedes Spiel eine andere Auswahl). Zwei Karten
//! antippen: gleiche Bilder bleiben offen, sonst drehen sie sich nach
//! kurzer Zeit wieder um (oder sofort beim nächsten Tipp). Ziel: alle Paare
//! mit möglichst wenigen Zügen; der beste Wert steht in den Einstellungen
//! (`best_pairs`).

use crate::konfig;
use crate::shell::{bild_auf, symbol_eigen};
use kern::sprache::t;
use kern::sys;

// Fenster (Bildschirmkoordinaten) – Arbeitsbereich 610 × 253
pub const FX: i32 = 10;
pub const FY: i32 = 4;
pub const FW: i32 = 620;
pub const FH: i32 = 306;

pub const SPALTEN: usize = 6;
pub const ZEILEN: usize = 4;
pub const KARTEN: usize = SPALTEN * ZEILEN;
/// Karten (Arbeitsbereich-Koordinaten)
pub const BX: i32 = 6;
pub const BY: i32 = 6;
pub const KW: i32 = 64;
pub const KH: i32 = 56;
pub const LUECKE: i32 = 6;
const SX: i32 = BX + SPALTEN as i32 * (KW + LUECKE) + 10;
const SW: i32 = FW - 10 - SX - 6;
const NEU_Y: i32 = 192;
const NEU_H: i32 = 44;
pub const K_NEU: u32 = 10;
/// Symbolgrösse auf der Karte
const BILD: u32 = 48;
/// Zwei falsche Karten bleiben so lange offen (Hundertstel)
const ZEIGEN: u32 = 90;

/// Symbole, aus denen jedes Spiel zwölf zieht (gut unterscheidbar).
const MOTIVE: [usize; 20] = [0, 4, 5, 9, 27, 31, 46, 52, 59, 65, 81, 82, 97, 101, 110, 119, 120, 125, 128, 130];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Zustand {
    Bereit,
    Laeuft,
    Gewonnen,
}

/// Spielstand (ohne Oberfläche – auch für Tests).
pub struct Spiel {
    /// Motiv-Nummer (0..12) je Karte
    pub karte: [u8; KARTEN],
    pub gefunden: [bool; KARTEN],
    /// offen, aber noch nicht gefunden (höchstens zwei)
    pub offen: Vec<usize>,
    /// Symbolnummer je Motiv
    pub motive: [usize; KARTEN / 2],
    pub zuege: u32,
    pub zustand: Zustand,
    zufall: u32,
}

impl Spiel {
    pub fn neu(saat: u32) -> Spiel {
        let mut s = Spiel {
            karte: core::array::from_fn(|i| (i / 2) as u8),
            gefunden: [false; KARTEN],
            offen: Vec::new(),
            motive: [0; KARTEN / 2],
            zuege: 0,
            zustand: Zustand::Bereit,
            zufall: saat.max(1),
        };
        let mut m = MOTIVE;
        s.mischen(&mut m);
        s.motive.copy_from_slice(&m[..KARTEN / 2]);
        let mut k = s.karte;
        s.mischen(&mut k);
        s.karte = k;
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

    fn mischen<T>(&mut self, v: &mut [T]) {
        for i in (1..v.len()).rev() {
            let j = self.zufall() as usize % (i + 1);
            v.swap(i, j);
        }
    }

    pub fn paare(&self) -> usize {
        self.gefunden.iter().filter(|&&g| g).count() / 2
    }

    pub fn sichtbar(&self, i: usize) -> bool {
        self.gefunden[i] || self.offen.contains(&i)
    }

    /// Zwei offene, verschiedene Karten wieder umdrehen; liefert sie.
    pub fn zudecken(&mut self) -> Vec<usize> {
        if self.offen.len() == 2 {
            core::mem::take(&mut self.offen)
        } else {
            Vec::new()
        }
    }

    /// Karte `i` antippen; liefert die Karten, die neu zu zeichnen sind.
    pub fn tippen(&mut self, i: usize) -> Vec<usize> {
        if i >= KARTEN || self.zustand == Zustand::Gewonnen || self.sichtbar(i) {
            return Vec::new();
        }
        // zwei falsche sind noch offen: erst umdrehen
        let mut neu = self.zudecken();
        self.zustand = Zustand::Laeuft;
        self.offen.push(i);
        neu.push(i);
        if let [a, b] = self.offen[..] {
            self.zuege += 1;
            if self.karte[a] == self.karte[b] {
                self.gefunden[a] = true;
                self.gefunden[b] = true;
                self.offen.clear();
                neu.extend([a, b]);
                if self.paare() == KARTEN / 2 {
                    self.zustand = Zustand::Gewonnen;
                }
            }
        }
        neu
    }
}

static ZULETZT: crate::Textmerker = crate::Textmerker::neu();

/// Feste Saat für das erste Spiel (nur Tests; 0 = nach der Uhr).
pub static SAAT: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// Letzter Stand als Text („Zuege 3, Paare 1, offen 0, Zeit 12, Laeuft“).
pub fn zuletzt() -> String {
    ZULETZT.holen()
}

/// Mitte von Karte `i` bzw. des Knopfs – für Tests.
pub fn karte_mitte(i: usize) -> (i32, i32) {
    let (x, y) = karte_lage(i);
    (x + KW / 2, y + KH / 2)
}

pub fn knopf_mitte() -> (i32, i32) {
    (SX + SW / 2, NEU_Y + NEU_H / 2)
}

fn karte_lage(i: usize) -> (i32, i32) {
    (BX + (i % SPALTEN) as i32 * (KW + LUECKE), BY + (i / SPALTEN) as i32 * (KH + LUECKE))
}

fn karte_bei(x: i32, y: i32) -> Option<usize> {
    (0..KARTEN).find(|&i| {
        let (kx, ky) = karte_lage(i);
        x >= kx && y >= ky && x < kx + KW && y < ky + KH
    })
}

fn text(x: i32, y: i32, s: &str, farbe: u32) {
    sys::text((x as u32) << 16 | y as u32 & 0xFFFF, 0x3000_0000 | farbe & 0xFF_FFFF, s.as_bytes(), s.chars().count() as u32, 0);
}

fn rechteck(x: i32, y: i32, w: i32, h: i32, farbe: u32) {
    sys::rechteck((x as u32) << 16 | w as u32, (y as u32) << 16 | h as u32, farbe);
}

/// Bilder der Motive (einmal je Spiel entpackt und vergrössert).
type Bilder = Vec<kolibri::dekoder::Rgba>;

fn karte_zeichnen(s: &Spiel, bilder: &Bilder, i: usize) {
    let (x, y) = karte_lage(i);
    if !s.sichtbar(i) {
        // Rückseite: blau mit hellem Rautenmuster
        rechteck(x, y, KW, KH, 0x2B5797);
        rechteck(x + 3, y + 3, KW - 6, KH - 6, 0x3A6EC0);
        for k in 0..4 {
            rechteck(x + 10 + k * 12, y + KH / 2 - 2, 4, 4, 0x9DBCEB);
            rechteck(x + 16 + k * 12, y + KH / 2 - 10, 3, 3, 0x6F97D8);
            rechteck(x + 16 + k * 12, y + KH / 2 + 8, 3, 3, 0x6F97D8);
        }
        return;
    }
    let rand = if s.gefunden[i] { 0x2E9E6F } else { 0xF0A030 };
    rechteck(x, y, KW, KH, rand);
    rechteck(x + 3, y + 3, KW - 6, KH - 6, 0xFFFFFF);
    if let Some(b) = bilder.get(s.karte[i] as usize) {
        bild_auf(b, x + (KW - BILD as i32) / 2, y + (KH - BILD as i32) / 2, |_, _| 0xFFFFFF);
    }
}

fn leiste_zeichnen(s: &Spiel, sekunden: u32, bester: u32) {
    rechteck(SX, BY, SW, 130, 0xE8EAEE);
    text(SX, BY + 2, &format!("{} {}", t("Moves", "Züge"), s.zuege), 0x10202F);
    text(SX, BY + 24, &format!("{} {} / {}", t("Pairs", "Paare"), s.paare(), KARTEN / 2), 0x10202F);
    text(SX, BY + 46, &format!("{} {}:{:02}", t("Time", "Zeit"), sekunden / 60, sekunden % 60), 0x10202F);
    if bester > 0 {
        text(SX, BY + 68, &format!("{} {bester} {}", t("Best", "Bestwert"), t("moves", "Züge")), 0x50606F);
    }
    match s.zustand {
        Zustand::Gewonnen => text(SX, BY + 98, t("All pairs found!", "Alle Paare!"), 0x2E9E6F),
        Zustand::Bereit => text(SX, BY + 98, t("Tap two cards", "Zwei Karten tippen"), 0x50606F),
        Zustand::Laeuft => {}
    }
    ZULETZT.setzen(&format!("Zuege {}, Paare {}, offen {}, Zeit {sekunden}, {:?}", s.zuege, s.paare(), s.offen.len(), s.zustand));
}

fn zeichnen(s: &Spiel, bilder: &Bilder, sekunden: u32, bester: u32) {
    sys::neuzeichnen(1);
    sys::fenster((FX as u32) << 16 | (FW - 1) as u32, (FY as u32) << 16 | (FH - 1) as u32, 0x33 << 24 | 0xE8EAEE, 0, Some(t("Pairs", "Paare")));
    sys::knopf((SX as u32) << 16 | (SW - 1) as u32, (NEU_Y as u32) << 16 | (NEU_H - 1) as u32, K_NEU, 0x3A7BD5);
    let name = t("New game", "Neues Spiel");
    text(SX + (SW - name.chars().count() as i32 * 8) / 2, NEU_Y + (NEU_H - 16) / 2, name, 0xFFFFFF);
    for i in 0..KARTEN {
        karte_zeichnen(s, bilder, i);
    }
    leiste_zeichnen(s, sekunden, bester);
    sys::neuzeichnen(2);
}

fn bilder_laden(s: &Spiel) -> Bilder {
    // eigene Kopien (nicht im gemeinsamen Zwischenspeicher des System-Heaps)
    s.motive.iter().map(|&m| symbol_eigen(m, BILD)).collect()
}

/// Programm „paare“.
pub fn programm() {
    let mut bester = konfig::bestwert_paare();
    let saat = SAAT.swap(0, core::sync::atomic::Ordering::Relaxed);
    let mut s = Spiel::neu(if saat != 0 { saat } else { sys::zeitzaehler() ^ 0x85EB_CA6B });
    let mut bilder = bilder_laden(&s);
    let mut start: Option<u32> = None;
    let mut ende: Option<u32> = None;
    // Zeitpunkt, zu dem zwei falsche Karten umgedreht werden
    let mut zudecken_um: Option<u32> = None;
    let sekunden = |start: Option<u32>, ende: Option<u32>| start.map_or(0, |a| ende.unwrap_or_else(sys::zeitzaehler).wrapping_sub(a) / 100);
    sys::maske(0xC000_0027);
    loop {
        let warten = match zudecken_um {
            Some(z) => z.wrapping_sub(sys::zeitzaehler()).clamp(1, ZEIGEN),
            None => 50,
        };
        let geaendert: Vec<usize> = match sys::warte_ereignis_max(warten) {
            1 => {
                zeichnen(&s, &bilder, sekunden(start, ende), bester);
                Vec::new()
            }
            2 => {
                while sys::taste() & 0xFF != 1 {}
                Vec::new()
            }
            3 => match sys::knopf_id() >> 8 {
                1 => return,
                K_NEU => {
                    s = Spiel::neu(sys::zeitzaehler() ^ s.zufall);
                    bilder = bilder_laden(&s);
                    (start, ende, zudecken_um) = (None, None, None);
                    zeichnen(&s, &bilder, 0, bester);
                    Vec::new()
                }
                _ => Vec::new(),
            },
            6 => {
                let m = sys::maus(3);
                match sys::druck_lage_holen().and_then(|(px, py)| karte_bei(px, py)) {
                    Some(i) if m & 3 << 8 != 0 => {
                        let neu = s.tippen(i);
                        if !neu.is_empty() && start.is_none() {
                            start = Some(sys::zeitzaehler());
                        }
                        neu
                    }
                    _ => Vec::new(),
                }
            }
            _ => Vec::new(),
        };
        let mut neu = geaendert;
        // zwei falsche offen: nach der Zeigezeit umdrehen
        if s.offen.len() == 2 {
            match zudecken_um {
                None => zudecken_um = Some(sys::zeitzaehler().wrapping_add(ZEIGEN)),
                Some(z) if sys::zeitzaehler().wrapping_sub(z) < u32::MAX / 2 => {
                    neu.extend(s.zudecken());
                    zudecken_um = None;
                }
                Some(_) => {}
            }
        } else {
            zudecken_um = None;
        }
        if s.zustand == Zustand::Gewonnen && ende.is_none() {
            ende = Some(sys::zeitzaehler());
            if bester == 0 || s.zuege < bester {
                bester = s.zuege;
                if !konfig::bestwert_paare_setzen(bester) {
                    sys::debug_text("Paare: Bestwert nicht gespeichert");
                }
            }
        }
        for &i in &neu {
            karte_zeichnen(&s, &bilder, i);
        }
        if !neu.is_empty() || (start.is_some() && ende.is_none()) {
            leiste_zeichnen(&s, sekunden(start, ende), bester);
        }
        if !neu.is_empty() {
            sys::debug_text(&format!("Paare: {}", zuletzt()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn je_motiv_zwei_karten() {
        for saat in [1, 2, 99] {
            let s = Spiel::neu(saat);
            for m in 0..KARTEN as u8 / 2 {
                assert_eq!(s.karte.iter().filter(|&&k| k == m).count(), 2);
            }
            let mut motive = s.motive.to_vec();
            motive.sort();
            motive.dedup();
            assert_eq!(motive.len(), KARTEN / 2, "verschiedene Symbole");
        }
    }

    #[test]
    fn paar_falsch_und_gewonnen() {
        let mut s = Spiel::neu(7);
        let a = 0;
        let b = (1..KARTEN).find(|&i| s.karte[i] == s.karte[a]).unwrap();
        let falsch = (1..KARTEN).find(|&i| s.karte[i] != s.karte[a]).unwrap();
        // falsches Paar bleibt offen, bis zugedeckt oder weitergetippt wird
        s.tippen(a);
        assert!(s.tippen(a).is_empty(), "offene Karte zählt nicht");
        s.tippen(falsch);
        assert_eq!((s.zuege, s.offen.len(), s.paare()), (1, 2, 0));
        // nächster Tipp deckt beide zu und öffnet die neue Karte
        let neu = s.tippen(b);
        assert!(neu.contains(&a) && neu.contains(&falsch) && neu.contains(&b));
        assert_eq!(s.offen, [b]);
        s.tippen(a);
        assert_eq!((s.zuege, s.paare(), s.offen.len()), (2, 1, 0));
        // Rest paarweise lösen
        for i in 0..KARTEN {
            if s.gefunden[i] {
                continue;
            }
            let j = (0..KARTEN).find(|&j| j != i && s.karte[j] == s.karte[i]).unwrap();
            s.tippen(i);
            s.tippen(j);
        }
        assert_eq!((s.zustand, s.paare(), s.zuege), (Zustand::Gewonnen, KARTEN / 2, 13));
        assert!(s.tippen(0).is_empty());
    }

    #[test]
    fn lage() {
        assert_eq!(karte_bei(karte_mitte(13).0, karte_mitte(13).1), Some(13));
        assert_eq!(karte_bei(BX + KW + 1, BY + 1), None, "Lücke");
        let (x, y) = karte_lage(KARTEN - 1);
        assert!(x + KW < SX && y + KH <= 253);
    }
}
