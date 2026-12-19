//! Minenfeld: 14 × 8 Felder, 18 Minen. Antippen deckt ein Feld auf (eine
//! Zahl sagt, wie viele Minen ringsum liegen; leere Bereiche öffnen sich
//! von selbst), lange halten setzt oder entfernt eine Fahne. Für den Finger
//! gibt es zusätzlich den Schalter „Tippen: Fahne“. Der erste Tipp ist immer
//! sicher (die Minen werden erst danach verteilt, nicht um diese Stelle).
//! Gewonnen ist, wenn alle Felder ohne Mine offen sind.

use kern::sprache::t;
use kern::sys;

// Fenster (Bildschirmkoordinaten) – Arbeitsbereich 610 × 253
pub const FX: i32 = 10;
pub const FY: i32 = 4;
pub const FW: i32 = 620;
pub const FH: i32 = 306;

pub const SPALTEN: usize = 14;
pub const ZEILEN: usize = 8;
pub const MINEN: usize = 18;
/// Spielfeld (Arbeitsbereich-Koordinaten), Feldgrösse 30 px (5,2 mm)
pub const BX: i32 = 6;
pub const BY: i32 = 6;
pub const ZELLE: i32 = 30;
/// Seitenleiste
const SX: i32 = BX + SPALTEN as i32 * ZELLE + 14;
const SW: i32 = FW - 10 - SX - 6;
/// Knöpfe (y, Höhe)
const MODUS_Y: i32 = 86;
const NEU_Y: i32 = 140;
const KNOPF_H: i32 = 44;
pub const K_MODUS: u32 = 10;
pub const K_NEU: u32 = 11;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Zustand {
    Bereit,
    Laeuft,
    Gewonnen,
    Verloren,
}

/// Spielstand (ohne Oberfläche – auch für Tests).
pub struct Spiel {
    pub mine: [[bool; SPALTEN]; ZEILEN],
    pub offen: [[bool; SPALTEN]; ZEILEN],
    pub fahne: [[bool; SPALTEN]; ZEILEN],
    pub zustand: Zustand,
    /// getroffene Mine (rot)
    pub treffer: Option<(usize, usize)>,
    zufall: u32,
}

fn nachbarn(x: usize, y: usize) -> impl Iterator<Item = (usize, usize)> {
    (-1i32..=1).flat_map(move |dy| (-1i32..=1).map(move |dx| (x as i32 + dx, y as i32 + dy))).filter(move |&(nx, ny)| {
        (nx, ny) != (x as i32, y as i32) && nx >= 0 && ny >= 0 && (nx as usize) < SPALTEN && (ny as usize) < ZEILEN
    })
    .map(|(nx, ny)| (nx as usize, ny as usize))
}

impl Spiel {
    pub fn neu(saat: u32) -> Spiel {
        Spiel {
            mine: [[false; SPALTEN]; ZEILEN],
            offen: [[false; SPALTEN]; ZEILEN],
            fahne: [[false; SPALTEN]; ZEILEN],
            zustand: Zustand::Bereit,
            treffer: None,
            zufall: saat.max(1),
        }
    }

    fn zufall(&mut self) -> u32 {
        let mut x = self.zufall;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.zufall = x;
        x
    }

    /// Minen verteilen, nicht auf (x, y) und seine Nachbarn.
    fn verteilen(&mut self, x: usize, y: usize) {
        let frei: Vec<(usize, usize)> = (0..SPALTEN * ZEILEN)
            .map(|i| (i % SPALTEN, i / SPALTEN))
            .filter(|&(fx, fy)| fx.abs_diff(x) > 1 || fy.abs_diff(y) > 1)
            .collect();
        let mut frei = frei;
        for _ in 0..MINEN.min(frei.len()) {
            let i = self.zufall() as usize % frei.len();
            let (mx, my) = frei.swap_remove(i);
            self.mine[my][mx] = true;
        }
    }

    /// Minen rings um (x, y).
    pub fn zahl(&self, x: usize, y: usize) -> usize {
        nachbarn(x, y).filter(|&(nx, ny)| self.mine[ny][nx]).count()
    }

    pub fn fahnen(&self) -> usize {
        self.fahne.iter().flatten().filter(|&&f| f).count()
    }

    pub fn offene(&self) -> usize {
        self.offen.iter().flatten().filter(|&&o| o).count()
    }

    /// Feld aufdecken (Fahnen schützen); liefert, ob sich etwas geändert hat.
    pub fn aufdecken(&mut self, x: usize, y: usize) -> bool {
        if matches!(self.zustand, Zustand::Gewonnen | Zustand::Verloren) || self.offen[y][x] || self.fahne[y][x] {
            return false;
        }
        if self.zustand == Zustand::Bereit {
            self.verteilen(x, y);
            self.zustand = Zustand::Laeuft;
        }
        if self.mine[y][x] {
            self.offen[y][x] = true;
            self.treffer = Some((x, y));
            self.zustand = Zustand::Verloren;
            return true;
        }
        // Leere Felder öffnen ihre Nachbarn (ohne Rekursion: Stapel)
        let mut stapel = vec![(x, y)];
        while let Some((cx, cy)) = stapel.pop() {
            if self.offen[cy][cx] || self.fahne[cy][cx] {
                continue;
            }
            self.offen[cy][cx] = true;
            if self.zahl(cx, cy) == 0 {
                stapel.extend(nachbarn(cx, cy).filter(|&(nx, ny)| !self.offen[ny][nx]));
            }
        }
        if self.offene() == SPALTEN * ZEILEN - MINEN {
            self.zustand = Zustand::Gewonnen;
        }
        true
    }

    /// Fahne setzen/entfernen (nur auf verdeckten Feldern im laufenden Spiel).
    pub fn fahne_umschalten(&mut self, x: usize, y: usize) -> bool {
        if matches!(self.zustand, Zustand::Gewonnen | Zustand::Verloren) || self.offen[y][x] {
            return false;
        }
        self.fahne[y][x] = !self.fahne[y][x];
        true
    }
}

static ZULETZT: crate::Textmerker = crate::Textmerker::neu();

/// Letzter Stand als Text („offen 12, Fahnen 1, Laeuft“) – Tests/Board-Log.
pub fn zuletzt() -> String {
    ZULETZT.holen()
}

/// Mitte des Felds (Spalte, Zeile) bzw. eines Knopfs – für Tests.
pub fn feld_mitte(x: usize, y: usize) -> (i32, i32) {
    (BX + x as i32 * ZELLE + ZELLE / 2, BY + y as i32 * ZELLE + ZELLE / 2)
}

pub fn knopf_mitte(id: u32) -> (i32, i32) {
    (SX + SW / 2, if id == K_MODUS { MODUS_Y } else { NEU_Y } + KNOPF_H / 2)
}

fn feld_bei(x: i32, y: i32) -> Option<(usize, usize)> {
    let (fx, fy) = ((x - BX).div_euclid(ZELLE), (y - BY).div_euclid(ZELLE));
    (x >= BX && y >= BY && (fx as usize) < SPALTEN && (fy as usize) < ZEILEN).then_some((fx as usize, fy as usize))
}

fn text(x: i32, y: i32, s: &str, farbe: u32, gross: bool) {
    let f = if gross { 0x3100_0000 } else { 0x3000_0000 };
    sys::text((x as u32) << 16 | y as u32 & 0xFFFF, f | farbe & 0xFF_FFFF, s.as_bytes(), s.chars().count() as u32, 0);
}

fn rechteck(x: i32, y: i32, w: i32, h: i32, farbe: u32) {
    sys::rechteck((x as u32) << 16 | w as u32, (y as u32) << 16 | h as u32, farbe);
}

const ZAHLFARBEN: [u32; 9] = [0, 0x1E66D0, 0x2E8B57, 0xC62828, 0x5E35B1, 0x8D3B1F, 0x00838F, 0x202020, 0x707070];

fn feld_zeichnen(s: &Spiel, x: usize, y: usize) {
    let (mx, my) = feld_mitte(x, y);
    let (x0, y0) = (mx - ZELLE / 2 + 1, my - ZELLE / 2 + 1);
    let w = ZELLE - 2;
    let aufgedeckt = s.offen[y][x] || (s.zustand == Zustand::Verloren && s.mine[y][x] && !s.fahne[y][x]);
    if !aufgedeckt {
        rechteck(x0, y0, w, w, 0x8FA6BF);
        rechteck(x0, y0, w, 2, 0xB7C7D8);
        rechteck(x0, y0, 2, w, 0xB7C7D8);
        if s.fahne[y][x] {
            // Fahne: Stange und rotes Tuch; falsch gesetzt (Spielende) durchgestrichen
            rechteck(mx - 1, my - 8, 2, 17, 0x303030);
            rechteck(mx - 7, my + 8, 14, 2, 0x303030);
            rechteck(mx + 1, my - 8, 8, 7, 0xE53935);
            if s.zustand == Zustand::Verloren && !s.mine[y][x] {
                sys::linie(((mx - 9) as u32) << 16 | (mx + 9) as u32, ((my - 9) as u32) << 16 | (my + 9) as u32, 0x000000);
            }
        }
        return;
    }
    let hg = if s.treffer == Some((x, y)) { 0xE53935 } else { 0xEEF2F6 };
    rechteck(x0, y0, w, w, hg);
    if s.mine[y][x] {
        rechteck(mx - 6, my - 4, 12, 8, 0x202020);
        rechteck(mx - 4, my - 6, 8, 12, 0x202020);
        rechteck(mx - 1, my - 9, 2, 18, 0x202020);
        rechteck(mx - 9, my - 1, 18, 2, 0x202020);
        rechteck(mx - 3, my - 3, 3, 3, 0xFFFFFF);
    } else {
        let n = s.zahl(x, y);
        if n > 0 {
            text(mx - 4, my - 8, &n.to_string(), ZAHLFARBEN[n], false);
        }
    }
}

fn brett_zeichnen(s: &Spiel) {
    rechteck(BX, BY, SPALTEN as i32 * ZELLE, ZEILEN as i32 * ZELLE, 0x6F849B);
    for y in 0..ZEILEN {
        for x in 0..SPALTEN {
            feld_zeichnen(s, x, y);
        }
    }
}

fn leiste_zeichnen(s: &Spiel, sekunden: u32) {
    rechteck(SX, BY, SW, 76, 0xE8EAEE);
    text(SX, BY + 2, &format!("{} {}", t("Mines", "Minen"), MINEN as i32 - s.fahnen() as i32), 0x10202F, false);
    text(SX, BY + 22, &format!("{} {sekunden} s", t("Time", "Zeit")), 0x10202F, false);
    let (z, f) = match s.zustand {
        Zustand::Gewonnen => (t("You won!", "Gewonnen!"), 0x2E9E6F),
        Zustand::Verloren => (t("Boom!", "Bumm!"), 0xC62828),
        Zustand::Bereit => (t("Tap a field", "Feld antippen"), 0x50606F),
        Zustand::Laeuft => (t("Hold = flag", "Halten = Fahne"), 0x50606F),
    };
    text(SX, BY + 44, z, f, false);
    ZULETZT.setzen(&format!("offen {}, Fahnen {}, Zeit {sekunden}, {:?}", s.offene(), s.fahnen(), s.zustand));
}

fn zeichnen(s: &Spiel, fahnenmodus: bool, sekunden: u32) {
    sys::neuzeichnen(1);
    sys::fenster((FX as u32) << 16 | (FW - 1) as u32, (FY as u32) << 16 | (FH - 1) as u32, 0x33 << 24 | 0xE8EAEE, 0, Some(t("Mine Field", "Minenfeld")));
    for (id, y, name, an) in [
        (K_MODUS, MODUS_Y, if fahnenmodus { t("Tap: flag", "Tippen: Fahne") } else { t("Tap: open", "Tippen: öffnen") }, fahnenmodus),
        (K_NEU, NEU_Y, t("New game", "Neues Spiel"), true),
    ] {
        sys::knopf((SX as u32) << 16 | (SW - 1) as u32, (y as u32) << 16 | (KNOPF_H - 1) as u32, id, if an { 0x3A7BD5 } else { 0xFFFFFF });
        text(SX + (SW - name.chars().count() as i32 * 8) / 2, y + (KNOPF_H - 16) / 2, name, if an { 0xFFFFFF } else { 0x202020 }, false);
    }
    brett_zeichnen(s);
    leiste_zeichnen(s, sekunden);
    sys::neuzeichnen(2);
}

/// Programm „minenfeld“.
pub fn programm() {
    let mut s = Spiel::neu(sys::zeitzaehler() ^ 0x5851_F42D);
    let mut fahnenmodus = false;
    // Spielzeit: Start beim ersten Aufdecken, steht am Spielende
    let mut start: Option<u32> = None;
    let mut ende: Option<u32> = None;
    let sekunden = |start: Option<u32>, ende: Option<u32>| start.map_or(0, |a| ende.unwrap_or_else(sys::zeitzaehler).wrapping_sub(a) / 100);
    sys::maske(0xC000_0027);
    loop {
        match sys::warte_ereignis_max(50) {
            0 => {
                if start.is_some() && ende.is_none() {
                    leiste_zeichnen(&s, sekunden(start, ende));
                }
            }
            1 => zeichnen(&s, fahnenmodus, sekunden(start, ende)),
            2 => while sys::taste() & 0xFF != 1 {},
            3 => match sys::knopf_id() >> 8 {
                1 => return,
                K_MODUS => {
                    fahnenmodus = !fahnenmodus;
                    zeichnen(&s, fahnenmodus, sekunden(start, ende));
                }
                K_NEU => {
                    s = Spiel::neu(sys::zeitzaehler() ^ s.zufall);
                    (start, ende) = (None, None);
                    zeichnen(&s, fahnenmodus, 0);
                }
                _ => {}
            },
            6 => {
                // Bit 8: linke Taste gedrückt (Tippen), Bit 9: rechte (Halten)
                let m = sys::maus(3);
                let Some((x, y)) = sys::druck_lage_holen().and_then(|(px, py)| feld_bei(px, py)) else { continue };
                let rechts = m & 1 << 9 != 0;
                if m & 3 << 8 == 0 {
                    continue;
                }
                let vorher = s.zustand;
                let geaendert = if rechts || fahnenmodus { s.fahne_umschalten(x, y) } else { s.aufdecken(x, y) };
                if !geaendert {
                    continue;
                }
                if vorher == Zustand::Bereit && s.zustand != Zustand::Bereit {
                    start = Some(sys::zeitzaehler());
                }
                if matches!(s.zustand, Zustand::Gewonnen | Zustand::Verloren) && ende.is_none() {
                    ende = Some(sys::zeitzaehler());
                }
                // Fahne: nur dieses Feld; Aufdecken kann eine Fläche öffnen
                if rechts || fahnenmodus {
                    feld_zeichnen(&s, x, y);
                } else {
                    brett_zeichnen(&s);
                }
                leiste_zeichnen(&s, sekunden(start, ende));
                sys::debug_text(&format!("Minenfeld: ({x}, {y}) {} → {}", if rechts || fahnenmodus { "Fahne" } else { "auf" }, zuletzt()));
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn erster_tipp_sicher_und_flaeche_oeffnet() {
        for saat in 1..50 {
            let mut s = Spiel::neu(saat);
            assert!(s.aufdecken(7, 4));
            assert_eq!(s.mine.iter().flatten().filter(|&&m| m).count(), MINEN);
            assert_ne!(s.zustand, Zustand::Verloren, "Saat {saat}: erster Tipp sicher");
            // Tipp-Stelle hat keine Mine ringsum → Zahl 0 → Nachbarn offen
            assert_eq!(s.zahl(7, 4), 0);
            assert!(nachbarn(7, 4).all(|(x, y)| s.offen[y][x]), "Saat {saat}");
            // jede offene Null hat nur offene Nachbarn
            for y in 0..ZEILEN {
                for x in 0..SPALTEN {
                    if s.offen[y][x] && s.zahl(x, y) == 0 {
                        assert!(nachbarn(x, y).all(|(nx, ny)| s.offen[ny][nx]));
                    }
                }
            }
        }
    }

    #[test]
    fn fahne_schuetzt_mine_verliert_alles_offen_gewinnt() {
        let mut s = Spiel::neu(99);
        s.aufdecken(0, 0);
        let (mx, my) = (0..SPALTEN * ZEILEN).map(|i| (i % SPALTEN, i / SPALTEN)).find(|&(x, y)| s.mine[y][x]).unwrap();
        assert!(s.fahne_umschalten(mx, my));
        assert!(!s.aufdecken(mx, my), "Fahne schützt");
        assert_eq!(s.fahnen(), 1);
        // alle Felder ohne Mine öffnen → gewonnen
        let mut g = Spiel::neu(99);
        g.aufdecken(0, 0);
        for y in 0..ZEILEN {
            for x in 0..SPALTEN {
                if !g.mine[y][x] {
                    g.aufdecken(x, y);
                }
            }
        }
        assert_eq!(g.zustand, Zustand::Gewonnen);
        assert!(!g.fahne_umschalten(mx, my), "nach dem Ende keine Änderung");
        // Mine aufdecken → verloren
        assert!(s.fahne_umschalten(mx, my));
        assert!(s.aufdecken(mx, my));
        assert_eq!((s.zustand, s.treffer), (Zustand::Verloren, Some((mx, my))));
        assert!(!s.aufdecken(0, 1));
    }

    #[test]
    fn feld_lage() {
        assert_eq!(feld_bei(feld_mitte(3, 5).0, feld_mitte(3, 5).1), Some((3, 5)));
        assert_eq!(feld_bei(BX - 1, BY), None);
        assert_eq!(feld_bei(BX + SPALTEN as i32 * ZELLE, BY), None);
    }
}
