//! Zahlenschieber: Schiebe-Puzzle auf 4 × 4 Feldern. Ein Wisch (oder eine
//! Pfeiltaste) schiebt alle Steine in eine Richtung; zwei gleiche Steine,
//! die aufeinandertreffen, verschmelzen zu ihrer Summe und bringen sie als
//! Punkte. Nach jedem Zug erscheint ein neuer Stein (2, selten 4). Ziel ist
//! der Stein 2048; danach geht es weiter, bis kein Zug mehr möglich ist.
//! Der Rekord bleibt in den Einstellungen gespeichert.

use kern::sprache::t;
use kern::sys;

// Fenster (Bildschirmkoordinaten) – Arbeitsbereich 430 × 253
pub const FX: i32 = 100;
pub const FY: i32 = 4;
pub const FW: i32 = 440;
pub const FH: i32 = 306;

/// Spielfeld (Arbeitsbereich-Koordinaten)
pub const BX: i32 = 8;
pub const BY: i32 = 8;
pub const ZELLE: i32 = 52;
pub const LUECKE: i32 = 6;
pub const BRETT: i32 = 4 * ZELLE + 5 * LUECKE;
/// Knopf „Neu“ (Arbeitsbereich-Koordinaten x, y, w, h)
pub const NEU: (i32, i32, i32, i32) = (BX + BRETT + 18, 170, 140, 44);
const K_NEU: u32 = 10;
pub const ZIEL: u32 = 2048;

/// Zugrichtung (wohin die Steine rutschen).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Richtung {
    Links,
    Rechts,
    Hoch,
    Runter,
}

/// Spielstand (ohne Oberfläche – auch für Tests).
pub struct Spiel {
    pub feld: [[u32; 4]; 4],
    pub punkte: u32,
    pub gewonnen: bool,
    zufall: u32,
}

impl Spiel {
    /// Neues Spiel mit zwei Startsteinen; `saat` ≠ 0 für den Zufall.
    pub fn neu(saat: u32) -> Spiel {
        let mut s = Spiel { feld: [[0; 4]; 4], punkte: 0, gewonnen: false, zufall: saat.max(1) };
        s.stein_setzen();
        s.stein_setzen();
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

    /// Neuen Stein (90 % eine 2, sonst eine 4) auf ein zufälliges freies Feld.
    pub fn stein_setzen(&mut self) -> bool {
        let frei: Vec<(usize, usize)> = (0..16).map(|i| (i / 4, i % 4)).filter(|&(y, x)| self.feld[y][x] == 0).collect();
        if frei.is_empty() {
            return false;
        }
        let (y, x) = frei[self.zufall() as usize % frei.len()];
        self.feld[y][x] = if self.zufall() % 10 == 0 { 4 } else { 2 };
        true
    }

    /// Eine Reihe nach links schieben und verschmelzen; liefert die Punkte.
    fn reihe_schieben(r: &mut [u32; 4]) -> u32 {
        let steine: Vec<u32> = r.iter().copied().filter(|&v| v != 0).collect();
        let mut neu = Vec::with_capacity(4);
        let mut punkte = 0;
        let mut i = 0;
        while i < steine.len() {
            if i + 1 < steine.len() && steine[i] == steine[i + 1] {
                neu.push(steine[i] * 2);
                punkte += steine[i] * 2;
                i += 2;
            } else {
                neu.push(steine[i]);
                i += 1;
            }
        }
        neu.resize(4, 0);
        r.copy_from_slice(&neu);
        punkte
    }

    /// Zug ohne neuen Stein; liefert, ob sich etwas bewegt hat.
    pub fn schieben(&mut self, r: Richtung) -> bool {
        let vorher = self.feld;
        for i in 0..4 {
            // Reihe so auslesen, dass die Zielseite vorne liegt
            let pos = |j: usize| match r {
                Richtung::Links => (i, j),
                Richtung::Rechts => (i, 3 - j),
                Richtung::Hoch => (j, i),
                Richtung::Runter => (3 - j, i),
            };
            let mut reihe = [0; 4];
            for (j, v) in reihe.iter_mut().enumerate() {
                let (y, x) = pos(j);
                *v = self.feld[y][x];
            }
            self.punkte += Self::reihe_schieben(&mut reihe);
            for (j, v) in reihe.iter().enumerate() {
                let (y, x) = pos(j);
                self.feld[y][x] = *v;
            }
        }
        if self.feld.iter().flatten().any(|&v| v >= ZIEL) {
            self.gewonnen = true;
        }
        self.feld != vorher
    }

    /// Ganzer Zug: schieben und, wenn sich etwas bewegt hat, neuer Stein.
    pub fn zug(&mut self, r: Richtung) -> bool {
        let bewegt = self.schieben(r);
        if bewegt {
            self.stein_setzen();
        }
        bewegt
    }

    /// Kein Zug mehr möglich (voll und keine gleichen Nachbarn)?
    pub fn vorbei(&self) -> bool {
        let f = &self.feld;
        !(0..4).any(|y| (0..4).any(|x| f[y][x] == 0 || (x < 3 && f[y][x] == f[y][x + 1]) || (y < 3 && f[y][x] == f[y + 1][x])))
    }

    pub fn groesster(&self) -> u32 {
        self.feld.iter().flatten().copied().max().unwrap_or(0)
    }
}

static ZULETZT: crate::Textmerker = crate::Textmerker::neu();
static ZUEGE: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// Anzahl Züge, die etwas bewegt haben (seit dem Start des Systems) – Tests.
pub fn zuege() -> u32 {
    ZUEGE.load(core::sync::atomic::Ordering::Relaxed)
}

/// Letzter Stand als Text („Punkte 12, grösster 8“) – für Tests/Board-Log.
pub fn zuletzt() -> String {
    ZULETZT.holen()
}

/// Farbe von Stein und Zahl.
fn farben(v: u32) -> (u32, u32) {
    match v {
        0 => (0xC9D3DF, 0),
        2 => (0xE6F0FA, 0x23364A),
        4 => (0xCFE3F7, 0x23364A),
        8 => (0x8EC5F0, 0x10202F),
        16 => (0x5AA9E6, 0xFFFFFF),
        32 => (0x3A8BD8, 0xFFFFFF),
        64 => (0x2D6CC0, 0xFFFFFF),
        128 => (0x7FD1AE, 0x10302A),
        256 => (0x4CBF8F, 0xFFFFFF),
        512 => (0x2E9E6F, 0xFFFFFF),
        1024 => (0x9B7FE0, 0xFFFFFF),
        2048 => (0x7A4FD6, 0xFFFFFF),
        _ => (0x3B2A66, 0xFFFFFF),
    }
}

fn text(x: i32, y: i32, s: &str, farbe: u32, gross: bool) {
    let f = if gross { 0x3100_0000 } else { 0x3000_0000 };
    sys::text((x as u32) << 16 | y as u32 & 0xFFFF, f | farbe & 0xFF_FFFF, s.as_bytes(), s.chars().count() as u32, 0);
}

/// Mitte des Felds (Zeile, Spalte) bzw. des Knopfs „Neu“ – für Tests.
pub fn feld_mitte(y: usize, x: usize) -> (i32, i32) {
    (BX + LUECKE + x as i32 * (ZELLE + LUECKE) + ZELLE / 2, BY + LUECKE + y as i32 * (ZELLE + LUECKE) + ZELLE / 2)
}

pub fn neu_mitte() -> (i32, i32) {
    (NEU.0 + NEU.2 / 2, NEU.1 + NEU.3 / 2)
}

fn brett_zeichnen(s: &Spiel, rekord: u32) {
    sys::rechteck((BX as u32) << 16 | BRETT as u32, (BY as u32) << 16 | BRETT as u32, 0x9AAABB);
    for y in 0..4 {
        for x in 0..4 {
            let v = s.feld[y][x];
            let (mx, my) = feld_mitte(y, x);
            let (hg, vg) = farben(v);
            sys::rechteck(((mx - ZELLE / 2) as u32) << 16 | ZELLE as u32, ((my - ZELLE / 2) as u32) << 16 | ZELLE as u32, hg);
            if v != 0 {
                let z = v.to_string();
                // bis drei Ziffern gross (16 px je Zeichen), sonst klein
                let gross = z.len() <= 3;
                let (cw, ch) = if gross { (16, 32) } else { (8, 16) };
                text(mx - z.len() as i32 * cw / 2, my - ch / 2, &z, vg, gross);
            }
        }
    }
    // Seitenleiste: Punkte, Rekord, Zustand
    let sx = BX + BRETT + 18;
    sys::rechteck((sx as u32) << 16 | 160, (BY as u32) << 16 | 156, 0xE8EAEE);
    text(sx, BY + 4, t("Score", "Punkte"), 0x50606F, false);
    text(sx, BY + 22, &s.punkte.to_string(), 0x10202F, true);
    text(sx, BY + 64, t("Best", "Rekord"), 0x50606F, false);
    text(sx, BY + 82, &rekord.max(s.punkte).to_string(), 0x10202F, true);
    let zustand = if s.vorbei() {
        (t("No moves left", "Kein Zug mehr"), 0xB03020)
    } else if s.gewonnen {
        (t("2048 reached!", "2048 erreicht!"), 0x2E9E6F)
    } else {
        (t("Swipe to play", "Wischen zum Spielen"), 0x50606F)
    };
    text(sx, BY + 128, zustand.0, zustand.1, false);
    ZULETZT.setzen(&format!("Punkte {}, grösster {}{}", s.punkte, s.groesster(), if s.vorbei() { ", vorbei" } else { "" }));
}

fn zeichnen(s: &Spiel, rekord: u32) {
    sys::neuzeichnen(1);
    sys::fenster((FX as u32) << 16 | (FW - 1) as u32, (FY as u32) << 16 | (FH - 1) as u32, 0x33 << 24 | 0xE8EAEE, 0, Some(t("Number Slide", "Zahlenschieber")));
    let (x, y, w, h) = NEU;
    sys::knopf((x as u32) << 16 | (w - 1) as u32, (y as u32) << 16 | (h - 1) as u32, K_NEU, 0x3A7BD5);
    let n = t("New game", "Neues Spiel");
    text(x + (w - n.chars().count() as i32 * 8) / 2, y + (h - 16) / 2, n, 0xFFFFFF, false);
    text(x, y + h + 10, t("Arrow keys too", "Auch Pfeiltasten"), 0x7A8794, false);
    brett_zeichnen(s, rekord);
    sys::neuzeichnen(2);
}

/// Programm „zahlenschieber“.
pub fn programm() {
    let mut s = Spiel::neu(sys::zeitzaehler() ^ 0x9E37_79B9);
    // Rekord: gespeichert wird er nur bei Spielende, neuem Spiel und
    // Schliessen (nicht nach jedem Zug – schont den Flash)
    let mut rekord = crate::konfig::rekord_zahlenschieber();
    let rekord_sichern = |s: &Spiel, rekord: u32| {
        if s.punkte >= rekord && s.punkte > crate::konfig::rekord_zahlenschieber() {
            crate::konfig::rekord_zahlenschieber_setzen(s.punkte);
        }
    };
    // Wischen kommt als Scrollen (37.7) – ein Zug je Wisch: nach dem Zug
    // ruhen weitere Schritte, bis 0,3 s lang keiner mehr kam
    sys::maske(0xC000_0027);
    let mut wisch_t = 0u32;
    let mut wisch_fertig = false;
    let zug = |s: &mut Spiel, r: Richtung, rekord: &mut u32| {
        if s.zug(r) {
            ZUEGE.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
            *rekord = (*rekord).max(s.punkte);
            if s.vorbei() {
                rekord_sichern(s, *rekord);
            }
            brett_zeichnen(s, *rekord);
            sys::debug_text(&format!("Zahlenschieber: {r:?} → {}", zuletzt()));
        }
    };
    loop {
        match sys::warte_ereignis() {
            1 => zeichnen(&s, rekord),
            2 => loop {
                let c = sys::taste();
                if c & 0xFF == 1 {
                    break;
                }
                let r = match (c >> 8) & 0xFF {
                    0xB0 => Richtung::Links,
                    0xB3 => Richtung::Rechts,
                    0xB2 => Richtung::Hoch,
                    0xB1 => Richtung::Runter,
                    _ => continue,
                };
                zug(&mut s, r, &mut rekord);
            },
            3 => match sys::knopf_id() >> 8 {
                1 => {
                    rekord_sichern(&s, rekord);
                    return;
                }
                K_NEU => {
                    rekord_sichern(&s, rekord);
                    s = Spiel::neu(sys::zeitzaehler() ^ s.punkte.wrapping_mul(2_654_435_761));
                    brett_zeichnen(&s, rekord);
                }
                _ => {}
            },
            6 => {
                let w = sys::maus(7);
                let (sx, sy) = ((w >> 16) as i16 as i32, w as i16 as i32);
                if sx == 0 && sy == 0 {
                    continue;
                }
                let jetzt = sys::zeitzaehler();
                if jetzt.wrapping_sub(wisch_t) > 30 {
                    wisch_fertig = false;
                }
                wisch_t = jetzt;
                if wisch_fertig {
                    continue;
                }
                wisch_fertig = true;
                // Scrollrichtung ist der Fingerbewegung entgegengesetzt
                let r = if sx.abs() > sy.abs() {
                    if sx < 0 { Richtung::Rechts } else { Richtung::Links }
                } else if sy < 0 {
                    Richtung::Runter
                } else {
                    Richtung::Hoch
                };
                zug(&mut s, r, &mut rekord);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reihe(v: [u32; 4]) -> ([u32; 4], u32) {
        let mut r = v;
        let p = Spiel::reihe_schieben(&mut r);
        (r, p)
    }

    #[test]
    fn verschmelzen() {
        assert_eq!(reihe([2, 2, 0, 0]), ([4, 0, 0, 0], 4));
        assert_eq!(reihe([2, 2, 2, 2]), ([4, 4, 0, 0], 8), "jeder Stein verschmilzt nur einmal je Zug");
        assert_eq!(reihe([2, 2, 2, 0]), ([4, 2, 0, 0], 4), "vorne zuerst");
        assert_eq!(reihe([0, 4, 0, 4]), ([8, 0, 0, 0], 8));
        assert_eq!(reihe([4, 2, 2, 4]), ([4, 4, 4, 0], 4));
        assert_eq!(reihe([2, 4, 8, 16]), ([2, 4, 8, 16], 0));
    }

    #[test]
    fn richtungen_und_ende() {
        let mut s = Spiel::neu(7);
        s.feld = [[2, 0, 0, 2], [0, 0, 0, 0], [0, 0, 0, 0], [4, 0, 0, 0]];
        assert!(s.schieben(Richtung::Rechts));
        assert_eq!(s.feld[0], [0, 0, 0, 4]);
        assert_eq!(s.punkte, 4);
        assert!(s.schieben(Richtung::Runter));
        assert_eq!(s.feld[3], [0, 0, 0, 8], "beide 4er der rechten Spalte verschmelzen unten");
        assert!(s.schieben(Richtung::Links));
        assert_eq!(s.feld[3], [8, 0, 0, 0]);
        assert!(s.schieben(Richtung::Hoch));
        assert_eq!(s.feld[0], [8, 0, 0, 0]);
        assert!(!s.schieben(Richtung::Hoch), "nichts bewegt");
        assert_eq!(s.punkte, 12);
        // Zug setzt einen neuen Stein
        assert!(s.zug(Richtung::Rechts));
        assert_eq!(s.feld.iter().flatten().filter(|&&v| v != 0).count(), 2);
        // volles Brett ohne gleiche Nachbarn: vorbei
        s.feld = [[2, 4, 2, 4], [4, 2, 4, 2], [2, 4, 2, 4], [4, 2, 4, 2]];
        assert!(s.vorbei());
        s.feld[3][3] = 4;
        assert!(!s.vorbei());
        // 2048 erreicht
        s.feld = [[1024, 1024, 0, 0], [0; 4], [0; 4], [0; 4]];
        s.schieben(Richtung::Links);
        assert!(s.gewonnen);
    }

    #[test]
    fn neue_steine_nur_2_und_4() {
        let mut s = Spiel::neu(12345);
        for _ in 0..14 {
            s.stein_setzen();
        }
        assert!(s.feld.iter().flatten().all(|&v| v == 2 || v == 4));
        assert!(!s.stein_setzen(), "Brett voll");
    }
}
