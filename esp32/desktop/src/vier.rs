//! Vier in einer Reihe: 7 Spalten × 6 Reihen gegen den Computer. Spalte
//! antippen (oder Taste 1–7) wirft einen roten Stein ein, der Computer
//! antwortet mit Gelb. Wer zuerst vier in einer Reihe hat (waagrecht,
//! senkrecht oder schräg), gewinnt. Drei Stufen (Suchtiefe 2, 4, 6 Züge
//! mit Alpha-Beta-Suche); wer beginnt, wechselt mit jedem Spiel.

use kern::sprache::t;
use kern::sys;

// Fenster (Bildschirmkoordinaten) – Arbeitsbereich 610 × 253
pub const FX: i32 = 10;
pub const FY: i32 = 4;
pub const FW: i32 = 620;
pub const FH: i32 = 306;

pub const SPALTEN: usize = 7;
pub const REIHEN: usize = 6;
/// Spielfeld (Arbeitsbereich-Koordinaten)
pub const BX: i32 = 8;
pub const BY: i32 = 8;
pub const ZELLE: i32 = 38;
const SX: i32 = BX + SPALTEN as i32 * ZELLE + 16;
const SW: i32 = FW - 10 - SX - 6;
const KH: i32 = 44;
const STUFE_Y: i32 = 118;
const NEU_Y: i32 = 168;
pub const K_STUFE: u32 = 10;
pub const K_NEU: u32 = 11;

pub const DU: u8 = 1;
pub const COMPUTER: u8 = 2;
const TIEFE: [u32; 3] = [2, 4, 6];
const SIEG: i32 = 1_000_000;

fn stufe_name(stufe: usize) -> &'static str {
    match stufe {
        0 => t("Easy", "Leicht"),
        1 => t("Medium", "Mittel"),
        _ => t("Hard", "Schwer"),
    }
}

pub type Brett = [[u8; SPALTEN]; REIHEN];

/// Alle Viererreihen – 69 Stück, beim Übersetzen berechnet (die Suche
/// prüft sie in jedem Knoten; Review 18.12.).
const REIHEN4: [[(usize, usize); 4]; 69] = {
    let mut r = [[(0, 0); 4]; 69];
    let richtungen: [(i32, i32); 4] = [(1, 0), (0, 1), (1, 1), (1, -1)];
    let mut n = 0;
    let mut d = 0;
    while d < 4 {
        let (dx, dy) = richtungen[d];
        let mut y = 0;
        while y < REIHEN as i32 {
            let mut x = 0;
            while x < SPALTEN as i32 {
                let (ex, ey) = (x + 3 * dx, y + 3 * dy);
                if ex >= 0 && ey >= 0 && ex < SPALTEN as i32 && ey < REIHEN as i32 {
                    let mut k = 0;
                    while k < 4 {
                        r[n][k] = ((x + k as i32 * dx) as usize, (y + k as i32 * dy) as usize);
                        k += 1;
                    }
                    n += 1;
                }
                x += 1;
            }
            y += 1;
        }
        d += 1;
    }
    assert!(n == 69);
    r
};

fn viererreihen() -> impl Iterator<Item = [(usize, usize); 4]> {
    REIHEN4.into_iter()
}

/// Vier Steine von `wer` in einer Reihe?
pub fn vier(b: &Brett, wer: u8) -> Option<[(usize, usize); 4]> {
    viererreihen().find(|r| r.iter().all(|&(x, y)| b[y][x] == wer))
}

fn voll(b: &Brett) -> bool {
    b[0].iter().all(|&z| z != 0)
}

/// Stein in Spalte `sp` fallen lassen; liefert die Reihe (0 = oben).
fn fallen(b: &mut Brett, sp: usize, wer: u8) -> Option<usize> {
    let y = (0..REIHEN).rev().find(|&y| b[y][sp] == 0)?;
    b[y][sp] = wer;
    Some(y)
}

fn heben(b: &mut Brett, sp: usize) {
    if let Some(y) = (0..REIHEN).find(|&y| b[y][sp] != 0) {
        b[y][sp] = 0;
    }
}

/// Bewertung aus Sicht von `wer`: offene Reihen mit 2 oder 3 eigenen
/// Steinen zählen, gegnerische abziehen, Mitte bevorzugen.
fn bewerten(b: &Brett, wer: u8) -> i32 {
    let gegner = 3 - wer;
    let mut p = 0;
    for r in viererreihen() {
        let eigen = r.iter().filter(|&&(x, y)| b[y][x] == wer).count();
        let fremd = r.iter().filter(|&&(x, y)| b[y][x] == gegner).count();
        p += match (eigen, fremd) {
            (3, 0) => 50,
            (2, 0) => 10,
            (0, 3) => -60,
            (0, 2) => -10,
            _ => 0,
        };
    }
    p + (0..REIHEN).map(|y| match b[y][3] {
        z if z == wer => 6,
        0 => 0,
        _ => -6,
    }).sum::<i32>()
}

/// Spalten von der Mitte nach aussen (gute Züge zuerst – schnellere Suche).
const REIHENFOLGE: [usize; SPALTEN] = [3, 2, 4, 1, 5, 0, 6];

/// Negamax mit Alpha-Beta; `wer` ist am Zug.
fn suche(b: &mut Brett, tiefe: u32, mut alpha: i32, beta: i32, wer: u8) -> i32 {
    if vier(b, 3 - wer).is_some() {
        // der Gegner hat mit dem letzten Zug gewonnen – je früher, desto schlimmer
        return -SIEG - tiefe as i32;
    }
    if voll(b) {
        return 0;
    }
    if tiefe == 0 {
        return bewerten(b, wer);
    }
    let mut best = i32::MIN + 1;
    for sp in REIHENFOLGE {
        if fallen(b, sp, wer).is_none() {
            continue;
        }
        let w = -suche(b, tiefe - 1, -beta, -alpha, 3 - wer);
        heben(b, sp);
        best = best.max(w);
        alpha = alpha.max(w);
        if alpha >= beta {
            break;
        }
    }
    best
}

/// Bester Zug für `wer` mit Suchtiefe `tiefe`.
pub fn bester_zug(b: &Brett, tiefe: u32, wer: u8) -> Option<usize> {
    let mut b = *b;
    let mut best: Option<(usize, i32)> = None;
    for sp in REIHENFOLGE {
        if fallen(&mut b, sp, wer).is_none() {
            continue;
        }
        // Fenster ab dem bisher besten Zug: schlechtere Züge brechen früh ab
        // (ihr Wert ist dann höchstens der beste – gewählt wird nur ein besserer)
        let alpha = best.map_or(-SIEG * 2, |(_, bw)| bw);
        let w = -suche(&mut b, tiefe.saturating_sub(1), -SIEG * 2, -alpha, 3 - wer);
        heben(&mut b, sp);
        if best.is_none_or(|(_, bw)| w > bw) {
            best = Some((sp, w));
        }
    }
    best.map(|(sp, _)| sp)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Zustand {
    DuDran,
    ComputerDran,
    Gewonnen,
    Verloren,
    Unentschieden,
}

/// Spielstand (ohne Oberfläche – auch für Tests).
pub struct Spiel {
    pub brett: Brett,
    pub zustand: Zustand,
    pub reihe: Option<[(usize, usize); 4]>,
    pub zuege: u32,
    pub stufe: usize,
}

impl Spiel {
    pub fn neu(stufe: usize, computer_beginnt: bool) -> Spiel {
        Spiel {
            brett: [[0; SPALTEN]; REIHEN],
            zustand: if computer_beginnt { Zustand::ComputerDran } else { Zustand::DuDran },
            reihe: None,
            zuege: 0,
            stufe: stufe.min(2),
        }
    }

    fn nach_zug(&mut self, wer: u8) {
        self.zuege += 1;
        if let Some(r) = vier(&self.brett, wer) {
            self.reihe = Some(r);
            self.zustand = if wer == DU { Zustand::Gewonnen } else { Zustand::Verloren };
        } else if voll(&self.brett) {
            self.zustand = Zustand::Unentschieden;
        } else {
            self.zustand = if wer == DU { Zustand::ComputerDran } else { Zustand::DuDran };
        }
    }

    /// Dein Zug in Spalte `sp`; liefert, ob er gültig war.
    pub fn du(&mut self, sp: usize) -> bool {
        if self.zustand != Zustand::DuDran || sp >= SPALTEN || fallen(&mut self.brett, sp, DU).is_none() {
            return false;
        }
        self.nach_zug(DU);
        true
    }

    /// Zug des Computers; liefert die Spalte.
    pub fn computer(&mut self) -> Option<usize> {
        if self.zustand != Zustand::ComputerDran {
            return None;
        }
        let sp = bester_zug(&self.brett, TIEFE[self.stufe], COMPUTER)?;
        fallen(&mut self.brett, sp, COMPUTER);
        self.nach_zug(COMPUTER);
        Some(sp)
    }
}

static ZULETZT: crate::Textmerker = crate::Textmerker::neu();

/// Letzter Stand als Text („Zuege 4, du 1, Computer 0, DuDran“).
pub fn zuletzt() -> String {
    ZULETZT.holen()
}

/// Mitte des Felds (Spalte, Reihe) bzw. eines Knopfs – für Tests.
pub fn feld_mitte(x: usize, y: usize) -> (i32, i32) {
    (BX + x as i32 * ZELLE + ZELLE / 2, BY + y as i32 * ZELLE + ZELLE / 2)
}

pub fn knopf_mitte(id: u32) -> (i32, i32) {
    (SX + SW / 2, if id == K_STUFE { STUFE_Y } else { NEU_Y } + KH / 2)
}

fn spalte_bei(x: i32, y: i32) -> Option<usize> {
    let sp = (x - BX).div_euclid(ZELLE);
    (x >= BX && sp < SPALTEN as i32 && y >= BY && y < BY + REIHEN as i32 * ZELLE).then_some(sp as usize)
}

fn text(x: i32, y: i32, s: &str, farbe: u32) {
    sys::text((x as u32) << 16 | y as u32 & 0xFFFF, 0x3000_0000 | farbe & 0xFF_FFFF, s.as_bytes(), s.chars().count() as u32, 0);
}

fn rechteck(x: i32, y: i32, w: i32, h: i32, farbe: u32) {
    sys::rechteck((x as u32) << 16 | w as u32, (y as u32) << 16 | h as u32, farbe);
}

/// Gefüllter Kreis aus waagrechten Streifen.
fn kreis(mx: i32, my: i32, r: i32, farbe: u32) {
    for dy in -r..=r {
        let dx = ((r * r - dy * dy) as f32).sqrt() as i32;
        rechteck(mx - dx, my + dy, 2 * dx + 1, 1, farbe);
    }
}

fn feld_zeichnen(s: &Spiel, x: usize, y: usize) {
    let (mx, my) = feld_mitte(x, y);
    rechteck(mx - ZELLE / 2, my - ZELLE / 2, ZELLE, ZELLE, 0x1E5AA8);
    let (farbe, rand) = match s.brett[y][x] {
        DU => (0xE53935, 0xB71C1C),
        COMPUTER => (0xFBC02D, 0xC49000),
        _ => (0xE8EEF5, 0x174A8C),
    };
    kreis(mx, my, ZELLE / 2 - 3, rand);
    kreis(mx, my, ZELLE / 2 - 6, farbe);
    if s.reihe.is_some_and(|r| r.contains(&(x, y))) {
        kreis(mx, my, 6, 0xFFFFFF);
    }
}

fn brett_zeichnen(s: &Spiel) {
    for y in 0..REIHEN {
        for x in 0..SPALTEN {
            feld_zeichnen(s, x, y);
        }
    }
}

fn leiste_zeichnen(s: &Spiel, du: u32, computer: u32) {
    rechteck(SX, BY, SW, 100, 0xE8EAEE);
    kreis(SX + 10, BY + 10, 8, 0xE53935);
    text(SX + 26, BY + 2, &format!("{} {du}", t("You", "Du")), 0x10202F);
    kreis(SX + 130, BY + 10, 8, 0xFBC02D);
    text(SX + 146, BY + 2, &format!("{} {computer}", t("Computer", "Computer")), 0x10202F);
    let (z, f) = match s.zustand {
        Zustand::DuDran => (t("Your turn: tap a column", "Du bist dran: Spalte antippen"), 0x50606F),
        Zustand::ComputerDran => (t("Computer is thinking …", "Computer denkt nach …"), 0x50606F),
        Zustand::Gewonnen => (t("You won!", "Du hast gewonnen!"), 0x2E9E6F),
        Zustand::Verloren => (t("The computer won.", "Der Computer hat gewonnen."), 0xC62828),
        Zustand::Unentschieden => (t("Draw – board full.", "Unentschieden."), 0x50606F),
    };
    text(SX, BY + 34, z, f);
    if matches!(s.zustand, Zustand::Gewonnen | Zustand::Verloren | Zustand::Unentschieden) {
        text(SX, BY + 56, t("New game: button below", "Neues Spiel: Knopf unten"), 0x50606F);
    }
    ZULETZT.setzen(&format!("Zuege {}, du {du}, Computer {computer}, {}, {:?}", s.zuege, stufe_name(s.stufe), s.zustand));
}

fn zeichnen(s: &Spiel, du: u32, computer: u32) {
    sys::neuzeichnen(1);
    sys::fenster((FX as u32) << 16 | (FW - 1) as u32, (FY as u32) << 16 | (FH - 1) as u32, 0x33 << 24 | 0xE8EAEE, 0, Some(t("Four in a Row", "Vier in einer Reihe")));
    let stufe = format!("{}: {}", t("Level", "Stufe"), stufe_name(s.stufe));
    for (id, y, name) in [(K_STUFE, STUFE_Y, stufe.as_str()), (K_NEU, NEU_Y, t("New game", "Neues Spiel"))] {
        let neu = id == K_NEU;
        sys::knopf((SX as u32) << 16 | (SW - 1) as u32, (y as u32) << 16 | (KH - 1) as u32, id, if neu { 0x3A7BD5 } else { 0xFFFFFF });
        text(SX + (SW - name.chars().count() as i32 * 8) / 2, y + (KH - 16) / 2, name, if neu { 0xFFFFFF } else { 0x202020 });
    }
    brett_zeichnen(s);
    leiste_zeichnen(s, du, computer);
    sys::neuzeichnen(2);
}

/// Programm „vier“.
pub fn programm() {
    let mut stufe = 1;
    let mut spiele = 0u32;
    let mut s = Spiel::neu(stufe, false);
    let (mut du, mut computer) = (0u32, 0u32);
    // Computer zieht erst beim nächsten Leerlauf: der eigene Stein ist dann schon zu sehen
    sys::maske(0xC000_0027);
    loop {
        let warten = if s.zustand == Zustand::ComputerDran { 25 } else { 100 };
        let ende_vorher = matches!(s.zustand, Zustand::Gewonnen | Zustand::Verloren | Zustand::Unentschieden);
        let gezogen = match sys::warte_ereignis_max(warten) {
            0 => s.computer().is_some(),
            1 => {
                zeichnen(&s, du, computer);
                false
            }
            2 => {
                let mut g = false;
                loop {
                    let c = sys::taste();
                    if c & 0xFF == 1 {
                        break;
                    }
                    if let k @ 0x31..=0x37 = (c >> 8) & 0xFF {
                        g |= s.du((k - 0x31) as usize);
                    }
                }
                g
            }
            3 => match sys::knopf_id() >> 8 {
                1 => return,
                id @ (K_STUFE | K_NEU) => {
                    if id == K_STUFE {
                        stufe = (stufe + 1) % 3;
                    }
                    spiele += 1;
                    s = Spiel::neu(stufe, spiele % 2 == 1);
                    zeichnen(&s, du, computer);
                    sys::debug_text(&format!("Vier: neu → {}", zuletzt()));
                    false
                }
                _ => false,
            },
            6 => {
                let m = sys::maus(3);
                match sys::druck_lage_holen().and_then(|(px, py)| spalte_bei(px, py)) {
                    // Tippen oder Halten (rechte Taste) werfen ein
                    Some(sp) if m & 3 << 8 != 0 => s.du(sp),
                    _ => false,
                }
            }
            _ => false,
        };
        if gezogen {
            if !ende_vorher {
                match s.zustand {
                    Zustand::Gewonnen => du += 1,
                    Zustand::Verloren => computer += 1,
                    _ => {}
                }
            }
            brett_zeichnen(&s);
            leiste_zeichnen(&s, du, computer);
            sys::debug_text(&format!("Vier: Zug → {}", zuletzt()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn viererreihen_und_sieg() {
        assert_eq!(viererreihen().count(), 69);
        let mut b: Brett = [[0; SPALTEN]; REIHEN];
        for sp in [0, 1, 1, 2, 2, 2] {
            fallen(&mut b, sp, COMPUTER);
        }
        // Treppe für DU schräg: (0,5) (1,4) (2,3) (3,2)
        b[5][0] = DU;
        b[4][1] = DU;
        b[3][2] = DU;
        assert!(vier(&b, DU).is_none());
        for _ in 0..3 {
            fallen(&mut b, 3, COMPUTER);
        }
        assert_eq!(fallen(&mut b, 3, DU), Some(2));
        assert_eq!(vier(&b, DU), Some([(0, 5), (1, 4), (2, 3), (3, 2)]));
        // volle Spalte nimmt nichts mehr
        let mut c: Brett = [[0; SPALTEN]; REIHEN];
        for _ in 0..REIHEN {
            assert!(fallen(&mut c, 6, DU).is_some());
        }
        assert_eq!(fallen(&mut c, 6, DU), None);
    }

    #[test]
    fn computer_gewinnt_und_blockt() {
        for tiefe in TIEFE {
            // drei gelbe unten nebeneinander → vierten setzen
            let mut b: Brett = [[0; SPALTEN]; REIHEN];
            b[5][1] = COMPUTER;
            b[5][2] = COMPUTER;
            b[5][3] = COMPUTER;
            b[4][1] = DU;
            b[4][2] = DU;
            let z = bester_zug(&b, tiefe, COMPUTER).unwrap();
            assert!(z == 0 || z == 4, "Tiefe {tiefe}: Sieg in 0 oder 4, nicht {z}");
            // drei rote senkrecht → oben drauf blocken
            let mut b: Brett = [[0; SPALTEN]; REIHEN];
            b[5][5] = DU;
            b[4][5] = DU;
            b[3][5] = DU;
            b[5][0] = COMPUTER;
            b[5][1] = COMPUTER;
            assert_eq!(bester_zug(&b, tiefe, COMPUTER), Some(5), "Tiefe {tiefe}: blocken");
        }
    }

    /// Rechenzeit je Zug (PC, Bauart wie der Test) – zur Abschätzung fürs Board.
    #[test]
    fn rechenzeit_schwer() {
        let mut s = Spiel::neu(2, true);
        let mut laengste = std::time::Duration::ZERO;
        while matches!(s.zustand, Zustand::DuDran | Zustand::ComputerDran) {
            if s.zustand == Zustand::DuDran {
                let sp = REIHENFOLGE.into_iter().rev().find(|&sp| s.brett[0][sp] == 0).unwrap();
                s.du(sp);
            } else {
                let t = std::time::Instant::now();
                s.computer();
                laengste = laengste.max(t.elapsed());
            }
        }
        eprintln!("Vier Schwer: längster Zug {laengste:?}");
        // am PC ~10 ms; das Board (360 MHz) ist etwa 20–40-mal langsamer
        assert!(laengste < std::time::Duration::from_millis(100), "{laengste:?}");
    }

    #[test]
    fn ganzes_spiel_endet() {
        for stufe in 0..3 {
            let mut s = Spiel::neu(stufe, stufe == 1);
            let mut n = 0;
            while !matches!(s.zustand, Zustand::Gewonnen | Zustand::Verloren | Zustand::Unentschieden) {
                if s.zustand == Zustand::DuDran {
                    // „Du“ spielt die erste freie Spalte von links
                    let sp = (0..SPALTEN).find(|&sp| s.brett[0][sp] == 0).unwrap();
                    assert!(s.du(sp));
                    assert!(!s.du(sp), "nicht zweimal hintereinander");
                } else {
                    assert!(s.computer().is_some());
                }
                n += 1;
                assert!(n <= 42);
            }
            // der Computer schlägt diesen schlichten Gegner
            assert_eq!(s.zustand, Zustand::Verloren, "Stufe {stufe}");
            assert!(s.reihe.is_some());
            assert!(!s.du(3));
        }
        assert_eq!(spalte_bei(feld_mitte(4, 2).0, feld_mitte(4, 2).1), Some(4));
        assert_eq!(spalte_bei(BX - 1, BY), None);
        assert_eq!(spalte_bei(BX, BY + REIHEN as i32 * ZELLE), None);
    }
}
