//! Vier in einer Reihe: 7 Spalten × 6 Reihen gegen den Computer. Spalte
//! antippen (oder Taste 1–7) wirft einen roten Stein ein, der Computer
//! antwortet mit Gelb. Wer zuerst vier in einer Reihe hat (waagrecht,
//! senkrecht oder schräg), gewinnt. Drei Stufen (Suchtiefe 2, 4, 6 Züge
//! mit Alpha-Beta-Suche); wer beginnt, wechselt mit jedem Spiel.

use crate::ui::{self, Art, Lage, Schrift};
use kern::grafik::{Ecken, Zeichner, zu565};
use kern::sprache::t;
use kern::sys;

// Fenster (Bildschirmkoordinaten) – Arbeitsbereich 610 × 255
pub const FX: i32 = 10;
pub const FY: i32 = 2;
pub const FW: i32 = 620;
pub const FH: i32 = 308;

pub const SPALTEN: usize = 7;
pub const REIHEN: usize = 6;
/// Spielfeld (Arbeitsbereich-Koordinaten): Felder, rundum 4 Punkte Rahmen
pub const BX: i32 = 12;
pub const BY: i32 = 6;
pub const ZELLE: i32 = 40;
const RAHMEN: Lage = (BX - 4, BY - 4, SPALTEN as i32 * ZELLE + 8, REIHEN as i32 * ZELLE + 8);
/// Tafel rechts: Zähler, Stand, Stufe, Neues Spiel (oben und unten bündig
/// mit dem Spielfeld)
const SX: i32 = RAHMEN.0 + RAHMEN.2 + 16;
const SW: i32 = FW - 10 - SX - 8;
const ZAEHLER: Lage = (SX, RAHMEN.1, SW, 60);
const STAND: Lage = (SX, ZAEHLER.1 + ZAEHLER.3 + 10, SW, 46);
const NEU: Lage = (SX, RAHMEN.1 + RAHMEN.3 - 44, SW, 44);
const STUFEN: Lage = (SX, NEU.1 - 10 - 40, SW, 40);
/// Stufe `i`: Kennung `K_STUFE + i`.
pub const K_STUFE: u32 = 10;
const K_STUFE_ENDE: u32 = K_STUFE + 2;
pub const K_NEU: u32 = 20;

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

/// Mitte des Felds (Spalte, Reihe) – für Tests.
pub fn feld_mitte(x: usize, y: usize) -> (i32, i32) {
    (BX + x as i32 * ZELLE + ZELLE / 2, BY + y as i32 * ZELLE + ZELLE / 2)
}

fn spalte_bei(x: i32, y: i32) -> Option<usize> {
    let sp = (x - BX).div_euclid(ZELLE);
    (x >= BX && sp < SPALTEN as i32 && y >= BY && y < BY + REIHEN as i32 * ZELLE).then_some(sp as usize)
}

/// Farben von Brett und Steinen: (Fläche, Rand), hell und dunkel gleich.
const BRETT: u32 = 0x2C62C0;
const BRETT_DUNKEL: u32 = 0x274E94;
const ROT: (u32, u32) = (0xE2423A, 0xB42A26);
const GELB: (u32, u32) = (0xF8C22E, 0xD0921A);

/// Stein mit Rand, Durchmesser `d`.
fn stein(z: &mut Zeichner<'_>, mx: i32, my: i32, d: i32, wer: u8) {
    let (farbe, rand) = if wer == DU { ROT } else { GELB };
    z.scheibe(mx, my, d, rand);
    z.scheibe(mx, my, d - (d / 5).max(4), farbe);
}

/// Farben des Bretts: Fläche, Loch, Schatten im Loch.
fn brettfarben() -> (u32, u32, u32) {
    if ui::farben().dunkel { (BRETT_DUNKEL, 0x101A2E, 0x0A1120) } else { (BRETT, 0xE6EDF8, 0xB9CAE6) }
}

/// Leeres Loch: oben der Schatten der Kante.
fn loch_malen(z: &mut Zeichner<'_>, mx: i32, my: i32, loch: u32, tiefe: u32) {
    z.scheibe(mx, my, 32, tiefe);
    z.rund(mx - 15, my - 13, 30, 29, Ecken::rund(15), loch);
}

/// Deckung (0–32) eines Kreises vom Durchmesser `d` um 0 im Punkt (x, y).
fn kreis(x: i32, y: i32, d: i32) -> u32 {
    let (x, y) = (x + d / 2, y + d / 2);
    if x < 0 || y < 0 || x >= d || y >= d {
        return 0;
    }
    kern::grafik::eckendeckung(x.min(d - 1 - x), y.min(d - 1 - y), d / 2)
}

/// Z134: Höhe über dem Ziel, `ms` nach dem Loslassen: freier Fall über
/// `weg` Punkte, dann ein kleiner Sprung. `None`: liegt.
fn fall(weg: i32, ms: i32) -> Option<i32> {
    /// Punkte je ms²
    const G: f32 = 0.0044;
    let (weg, ms) = (weg as f32, ms as f32);
    let unten = (2.0 * weg / G).sqrt();
    if ms < unten {
        return Some((weg - G * ms * ms / 2.0) as i32);
    }
    // ein Viertel des Tempos bleibt
    let (v, t) = (G * unten / 4.0, ms - unten);
    let h = v * t - G * t * t / 2.0;
    (h > 0.0).then_some(h as i32)
}

/// Z134: Der oberste Stein der Spalte `sp` fällt hinter dem Brett an seinen
/// Platz: zu sehen ist er nur durch die Löcher.
fn fallen_zeigen(b: &Brett, sp: usize) {
    let Some(ziel) = (0..REIHEN).find(|&y| b[y][sp] != 0) else { return };
    let (brett, loch, tiefe) = brettfarben();
    let wer = b[ziel][sp];
    let (farbe, rand) = if wer == DU { ROT } else { GELB };
    let (farbe, rand) = (zu565(farbe), zu565(rand));
    let (mx, unten) = feld_mitte(sp, ziel);
    let weg = unten - BY + ZELLE / 2;
    let t0 = sys::zeit_ns();
    let mut vorher = 0..0;
    while let Some(hoehe) = fall(weg, ((sys::zeit_ns() - t0) / 1_000_000) as i32) {
        let my = unten - hoehe;
        // nur die Löcher, die der Stein jetzt oder im vorigen Bild berührt
        let jetzt = my - 32..my + 32;
        sys::neuzeichnen(3);
        sys::malen(|z| {
            for y in 0..=ziel {
                let ly = feld_mitte(sp, y).1;
                if !jetzt.contains(&ly) && !vorher.contains(&ly) && !vorher.is_empty() {
                    continue;
                }
                z.rechteck(mx - 17, ly - 17, 34, 34, brett);
                loch_malen(z, mx, ly, loch, tiefe);
                if !jetzt.contains(&ly) {
                    continue;
                }
                for dy in -16..16 {
                    for dx in -16..16 {
                        let offen = kreis(dx, dy, 32);
                        let sy = ly + dy - my;
                        for (d, c) in [(32, rand), (26, farbe)] {
                            let a = kreis(dx, sy, d) * offen / 32;
                            if a != 0 {
                                z.mischen565_bei(mx + dx, ly + dy, c, a);
                            }
                        }
                    }
                }
            }
        });
        sys::neuzeichnen(2);
        vorher = jetzt;
        sys::warten(1);
    }
}

/// Ganzes Spielfeld in einem Zug; am Ende treten alle Steine zurück ausser
/// der Viererreihe.
fn brett_zeichnen(s: &Spiel) {
    let (brett, loch, tiefe) = brettfarben();
    sys::malen(|z| {
        let (x, y, w, h) = RAHMEN;
        let r = if kern::thema::oldschool() { 0 } else { 16 };
        for (x, y) in [(x, y), (x + w - r, y), (x, y + h - r), (x + w - r, y + h - r)] {
            // hinter den runden Ecken das Glas
            kern::fenster::grund_malen(z, (x, y, r, r), kern::thema::Grundart::Grund);
        }
        z.rund(x, y, w, h, Ecken::rund(r), brett);
        for y in 0..REIHEN {
            for x in 0..SPALTEN {
                let (mx, my) = feld_mitte(x, y);
                let wer = s.brett[y][x];
                if wer == 0 {
                    loch_malen(z, mx, my, loch, tiefe);
                    continue;
                }
                let gewinnt = s.reihe.is_some_and(|r| r.contains(&(x, y)));
                if gewinnt {
                    z.scheibe(mx, my, 38, 0xFFFFFF);
                }
                stein(z, mx, my, 32, wer);
                if s.reihe.is_some() && !gewinnt {
                    let c = zu565(brett);
                    z.rund_mit(mx - 16, my - 16, 32, 32, Ecken::rund(16), 9, &|_| c);
                }
            }
        }
    });
}

fn vorbei(s: &Spiel) -> bool {
    matches!(s.zustand, Zustand::Gewonnen | Zustand::Verloren | Zustand::Unentschieden)
}

/// Zähler und Stand.
fn leiste_zeichnen(s: &Spiel, du: u32, computer: u32) {
    let f = ui::farben();
    // Rot als Schrift: im dunklen Design heller, sonst schlecht zu lesen
    let rot = if f.dunkel { kern::thema::misch(f.rot, 0xFFFFFF, 80) } else { f.rot };
    let (titel, zusatz, farbe) = match s.zustand {
        Zustand::DuDran => (t("Your turn", "Du bist dran"), t("Tap a column.", "Spalte antippen."), f.text),
        Zustand::ComputerDran => (t("Computer is thinking …", "Computer denkt nach …"), "", f.text),
        Zustand::Gewonnen => (t("You won!", "Du hast gewonnen!"), t("Four in a row.", "Vier in einer Reihe."), f.gruen),
        Zustand::Verloren => (t("The computer won", "Der Computer gewinnt"), t("Four in a row.", "Vier in einer Reihe."), rot),
        Zustand::Unentschieden => (t("Draw", "Unentschieden"), t("The board is full.", "Das Brett ist voll."), f.text),
    };
    let zahlen = [du.to_string(), computer.to_string()];
    ui::grund((SX, ZAEHLER.1, SW, STAND.1 + STAND.3 - ZAEHLER.1));
    sys::malen(|z| {
        ui::z_karte(z, f, ZAEHLER);
        let (x, y, w, h) = ZAEHLER;
        let cy = y + h / 2;
        for (i, (name, wer)) in [(t("You", "Du"), DU), ("Computer", COMPUTER)].into_iter().enumerate() {
            let x = x + i as i32 * w / 2;
            stein(z, x + 28, cy, 28, wer);
            ui::z_text(z, x + 52, cy - 12, w / 2 - 58, Schrift::Klein, name, f.text2);
            ui::z_text(z, x + 52, cy + 8, w / 2 - 58, Schrift::Gross, &zahlen[i], f.text);
        }
        ui::z_senkrecht(z, f, x + w / 2, y + 12, h - 24);
        let (x, y, w, _) = STAND;
        ui::z_text(z, x + 4, y + 12, w - 8, Schrift::Titel, titel, farbe);
        ui::z_text(z, x + 4, y + 33, w - 8, Schrift::Text, zusatz, f.text2);
    });
    ZULETZT.setzen(&format!("Zuege {}, du {du}, Computer {computer}, {}, {:?}", s.zuege, stufe_name(s.stufe), s.zustand));
}

fn zeichnen(s: &Spiel, du: u32, computer: u32) {
    sys::neuzeichnen(1);
    sys::fenster_fuellend((FX, FY, FW, FH), 0xF0F0F0, t("Four in a Row", "Viererreihe"));
    ui::seite();
    ui::reiter(K_STUFE, STUFEN, &[stufe_name(0), stufe_name(1), stufe_name(2)], s.stufe);
    ui::knopf(K_NEU, NEU, if vorbei(s) { Art::Haupt } else { Art::Normal }, t("New game", "Neues Spiel"));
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
        // (mit Bewegung hat der eigene Stein schon genug Zeit gebraucht)
        let warten = if s.zustand != Zustand::ComputerDran { 100 } else if crate::bewegt() { 5 } else { 25 };
        let ende_vorher = vorbei(&s);
        let steine = s.brett;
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
                // die gewählte Stufe nochmals angetippt: das Spiel läuft weiter
                id if id == K_STUFE + s.stufe as u32 => false,
                id @ (K_STUFE..=K_STUFE_ENDE | K_NEU) => {
                    if id != K_NEU {
                        stufe = (id - K_STUFE) as usize;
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
            if crate::bewegt()
                && let Some(sp) = (0..SPALTEN).find(|&x| (0..REIHEN).any(|y| s.brett[y][x] != steine[y][x]))
            {
                fallen_zeigen(&s.brett, sp);
            }
            if vorbei(&s) {
                // „Neues Spiel“ wird zum Hauptknopf
                zeichnen(&s, du, computer);
            } else {
                sys::neuzeichnen(3);
                brett_zeichnen(&s);
                leiste_zeichnen(&s, du, computer);
                sys::neuzeichnen(2);
            }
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

    /// Z134: Der Stein fällt immer schneller, springt einmal kurz und liegt.
    #[test]
    fn stein_faellt() {
        let h: Vec<i32> = (0..).map_while(|t| fall(240, t * 10)).collect();
        assert_eq!(h[0], 240);
        let auf = h.iter().position(|&h| h == 0).unwrap();
        let schritt: Vec<i32> = h[..auf].windows(2).map(|w| w[0] - w[1]).collect();
        assert!(schritt.windows(2).all(|w| w[1] >= w[0] - 1), "immer schneller: {schritt:?}");
        assert!((5..30).contains(h[auf..].iter().max().unwrap()), "kleiner Sprung: {:?}", &h[auf..]);
        assert!((40..60).contains(&h.len()), "etwa eine halbe Sekunde: {}", h.len());
        assert!(fall(40, 210).is_none(), "ein kurzer Weg dauert kürzer");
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
