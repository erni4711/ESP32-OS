//! Sudoku: 9 × 9 Felder, drei Stufen (Leicht, Mittel, Schwer). Jedes Rätsel
//! wird neu erzeugt und hat genau eine Lösung. Feld antippen wählt es aus,
//! eine Ziffer aus dem Zahlenblock trägt sie ein (auch Tasten 1–9, 0 oder
//! Rücktaste löscht, Pfeiltasten bewegen die Auswahl). Widersprüche in
//! Zeile, Spalte oder Block sind rot, gleiche Ziffern hell markiert.
//! „Hinweis“ trägt die richtige Ziffer ins gewählte Feld ein.

use kern::sprache::t;
use kern::sys;

// Fenster (Bildschirmkoordinaten) – Arbeitsbereich 610 × 253
pub const FX: i32 = 10;
pub const FY: i32 = 4;
pub const FW: i32 = 620;
pub const FH: i32 = 306;

/// Spielfeld (Arbeitsbereich-Koordinaten)
pub const BX: i32 = 8;
pub const BY: i32 = 8;
pub const ZELLE: i32 = 26;
/// Zahlenblock 3 × 3 rechts vom Feld
const SX: i32 = BX + 9 * ZELLE + 16;
const PW: i32 = 64;
const PH: i32 = 48;
const PL: i32 = 6;
/// Knopfspalte rechts vom Zahlenblock
const KX: i32 = SX + 3 * PW + 2 * PL + 12;
const KW: i32 = FW - 10 - KX - 6;
const KH: i32 = 36;
const KL: i32 = 4;
pub const K_ZIFFER: u32 = 20;
pub const K_LOESCHEN: u32 = 30;
pub const K_HINWEIS: u32 = 31;
pub const K_STUFE: u32 = 32;
pub const K_NEU: u32 = 33;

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
}

impl Spiel {
    pub fn neu(saat: u32, stufe: usize) -> Spiel {
        let mut s = Spiel {
            feld: [0; 81],
            vorgabe: [false; 81],
            loesung: [0; 81],
            stufe: stufe.min(2),
            auswahl: None,
            hinweise: 0,
            zustand: Zustand::Laeuft,
            zufall: saat.max(1),
        };
        s.erzeugen();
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

    /// Ziffer (0 = löschen) ins gewählte Feld; liefert, ob sich etwas geändert hat.
    pub fn setzen(&mut self, z: u8) -> bool {
        let Some(i) = self.auswahl else { return false };
        if self.zustand == Zustand::Geloest || self.vorgabe[i] || self.feld[i] == z || z > 9 {
            return false;
        }
        self.feld[i] = z;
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
        self.setzen(self.loesung[i])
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

/// Mitte des Felds (Spalte, Zeile) bzw. eines Knopfs – für Tests.
pub fn feld_mitte(x: usize, y: usize) -> (i32, i32) {
    (BX + x as i32 * ZELLE + ZELLE / 2, BY + y as i32 * ZELLE + ZELLE / 2)
}

pub fn knopf_mitte(id: u32) -> (i32, i32) {
    let (x, y, w, h) = knopf_lage(id);
    (x + w / 2, y + h / 2)
}

fn knopf_lage(id: u32) -> (i32, i32, i32, i32) {
    if (K_ZIFFER..K_ZIFFER + 9).contains(&id) {
        let n = (id - K_ZIFFER) as i32;
        (SX + n % 3 * (PW + PL), BY + n / 3 * (PH + PL), PW, PH)
    } else {
        (KX, BY + (id - K_LOESCHEN) as i32 * (KH + KL), KW, KH)
    }
}

fn feld_bei(x: i32, y: i32) -> Option<usize> {
    let (fx, fy) = ((x - BX).div_euclid(ZELLE), (y - BY).div_euclid(ZELLE));
    (x >= BX && y >= BY && fx < 9 && fy < 9).then_some((fy * 9 + fx) as usize)
}

fn text(x: i32, y: i32, s: &str, farbe: u32) {
    sys::text((x as u32) << 16 | y as u32 & 0xFFFF, 0x3000_0000 | farbe & 0xFF_FFFF, s.as_bytes(), s.chars().count() as u32, 0);
}

fn rechteck(x: i32, y: i32, w: i32, h: i32, farbe: u32) {
    sys::rechteck((x as u32) << 16 | w as u32, (y as u32) << 16 | h as u32, farbe);
}

fn brett_zeichnen(s: &Spiel) {
    let seite = 9 * ZELLE;
    rechteck(BX - 2, BY - 2, seite + 3, seite + 3, 0xB4C0CC);
    let gewaehlt = s.auswahl.map(|i| (i % 9, i / 9, s.feld[i]));
    for i in 0..81 {
        let (x, y) = (i % 9, i / 9);
        let z = s.feld[i];
        let hg = match gewaehlt {
            Some((gx, gy, _)) if (gx, gy) == (x, y) => 0x90CAF9,
            Some((_, _, gz)) if gz != 0 && gz == z => 0xCFE5FB,
            Some((gx, gy, _)) if gx == x || gy == y || (gx / 3, gy / 3) == (x / 3, y / 3) => 0xEDF2F7,
            _ => 0xFFFFFF,
        };
        let (x0, y0) = (BX + x as i32 * ZELLE, BY + y as i32 * ZELLE);
        rechteck(x0, y0, ZELLE - 1, ZELLE - 1, hg);
        if z != 0 {
            let farbe = if s.konflikt(i) {
                0xD32F2F
            } else if s.vorgabe[i] {
                0x1A2530
            } else {
                0x1E66D0
            };
            let ziffer = (b'0' + z) as char;
            let (tx, ty) = (x0 + (ZELLE - 1) / 2 - 4, y0 + (ZELLE - 1) / 2 - 8);
            // doppelt, um einen Pixel versetzt: kräftigere Ziffer
            text(tx, ty, ziffer.encode_utf8(&mut [0; 4]), farbe);
            text(tx + 1, ty, ziffer.encode_utf8(&mut [0; 4]), farbe);
        }
    }
    // Blockgrenzen
    for k in 0..4 {
        rechteck(BX - 2 + k * 3 * ZELLE, BY - 2, 2, seite + 3, 0x30404F);
        rechteck(BX - 2, BY - 2 + k * 3 * ZELLE, seite + 3, 2, 0x30404F);
    }
}

fn leiste_zeichnen(s: &Spiel, sekunden: u32) {
    let y = BY + 3 * PH + 2 * PL + 12;
    rechteck(SX, y, FW - 10 - SX - 6, 64, 0xE8EAEE);
    text(SX, y, &format!("{}: {}   {} {}:{:02}", t("Level", "Stufe"), stufe_name(s.stufe), t("Time", "Zeit"), sekunden / 60, sekunden % 60), 0x10202F);
    let frei = s.frei();
    let (z, f) = match s.zustand {
        Zustand::Geloest if s.hinweise == 0 => (t("Solved!", "Gelöst!").to_string(), 0x2E9E6F),
        Zustand::Geloest => (format!("{} ({} {})", t("Solved!", "Gelöst!"), s.hinweise, t("hints", "Hinweise")), 0x2E9E6F),
        Zustand::Laeuft if s.konflikte() > 0 => (t("Red: digit twice", "Rot: Ziffer doppelt").to_string(), 0xC62828),
        Zustand::Laeuft => (format!("{} {frei}", t("Empty fields:", "Freie Felder:")), 0x50606F),
    };
    text(SX, y + 22, &z, f);
    if s.auswahl.is_none() && s.zustand == Zustand::Laeuft {
        text(SX, y + 44, t("Tap a field, then a digit", "Feld antippen, dann Ziffer"), 0x50606F);
    }
    ZULETZT.setzen(&format!("frei {frei}, Konflikte {}, Zeit {sekunden}, {}, {:?}", s.konflikte(), stufe_name(s.stufe), s.zustand));
}

fn zeichnen(s: &Spiel, sekunden: u32) {
    sys::neuzeichnen(1);
    sys::fenster((FX as u32) << 16 | (FW - 1) as u32, (FY as u32) << 16 | (FH - 1) as u32, 0x33 << 24 | 0xE8EAEE, 0, Some("Sudoku"));
    let stufe = format!("{}: {}", t("Level", "Stufe"), stufe_name(s.stufe));
    let knoepfe: [(u32, String); 13] = core::array::from_fn(|i| match i {
        0..=8 => (K_ZIFFER + i as u32, ((b'1' + i as u8) as char).to_string()),
        9 => (K_LOESCHEN, t("Erase", "Löschen").to_string()),
        10 => (K_HINWEIS, t("Hint", "Hinweis").to_string()),
        11 => (K_STUFE, stufe.clone()),
        _ => (K_NEU, t("New game", "Neues Spiel").to_string()),
    });
    for (id, name) in &knoepfe {
        let (x, y, w, h) = knopf_lage(*id);
        let ziffer = *id < K_LOESCHEN;
        let farbe = if *id == K_NEU { 0x3A7BD5 } else { 0xFFFFFF };
        sys::knopf((x as u32) << 16 | (w - 1) as u32, (y as u32) << 16 | (h - 1) as u32, *id, farbe);
        let tf = if *id == K_NEU { 0xFFFFFF } else { 0x202020 };
        let n = name.chars().count() as i32;
        if ziffer {
            // Ziffern gross (16 × 32)
            sys::text(((x + (w - 16) / 2) as u32) << 16 | (y + (h - 32) / 2) as u32, 0x3100_0000 | tf, name.as_bytes(), 1, 0);
        } else {
            text(x + (w - n * 8) / 2, y + (h - 16) / 2, name, tf);
        }
    }
    brett_zeichnen(s);
    leiste_zeichnen(s, sekunden);
    sys::neuzeichnen(2);
}

/// Programm „sudoku“.
pub fn programm() {
    let mut stufe = 0;
    let saat = SAAT.swap(0, core::sync::atomic::Ordering::Relaxed);
    let mut s = Spiel::neu(if saat != 0 { saat } else { sys::zeitzaehler() ^ 0x2545_F491 }, stufe);
    let mut start = sys::zeitzaehler();
    let mut ende: Option<u32> = None;
    let sekunden = |start: u32, ende: Option<u32>| ende.unwrap_or_else(sys::zeitzaehler).wrapping_sub(start) / 100;
    sys::maske(0xC000_0027);
    loop {
        let ereignis = sys::warte_ereignis_max(50);
        let geaendert = match ereignis {
            0 => {
                if ende.is_none() {
                    leiste_zeichnen(&s, sekunden(start, ende));
                }
                false
            }
            1 => {
                zeichnen(&s, sekunden(start, ende));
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
                        k @ 0x31..=0x39 => s.setzen(k as u8 - b'0'),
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
                1 => return,
                id @ K_ZIFFER..=28 => s.setzen((id - K_ZIFFER + 1) as u8),
                K_LOESCHEN => s.setzen(0),
                K_HINWEIS => s.hinweis(),
                id @ (K_STUFE | K_NEU) => {
                    if id == K_STUFE {
                        stufe = (stufe + 1) % 3;
                    }
                    s = Spiel::neu(sys::zeitzaehler() ^ s.zufall, stufe);
                    (start, ende) = (sys::zeitzaehler(), None);
                    zeichnen(&s, 0);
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
            if s.zustand == Zustand::Geloest && ende.is_none() {
                ende = Some(sys::zeitzaehler());
            }
            brett_zeichnen(&s);
            leiste_zeichnen(&s, sekunden(start, ende));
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
        assert_eq!(feld_bei(BX + 9 * ZELLE, BY), None);
        let (x, y) = knopf_mitte(K_ZIFFER + 4);
        assert_eq!((x, y), (SX + PW + PL + PW / 2, BY + PH + PL + PH / 2));
        let (_, ky, _, kh) = knopf_lage(K_NEU);
        assert!(ky + kh <= BY + 3 * PH + 2 * PL);
    }
}
