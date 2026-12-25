//! Paare (Gedächtnisspiel): 24 verdeckte Karten, je zwei mit demselben
//! Bild (Symbole des Systems, jedes Spiel eine andere Auswahl). Zwei Karten
//! antippen: gleiche Bilder bleiben offen, sonst drehen sie sich nach
//! kurzer Zeit wieder um (oder sofort beim nächsten Tipp). Ziel: alle Paare
//! mit möglichst wenigen Zügen; der beste Wert steht in den Einstellungen
//! (`best_pairs`).

use crate::konfig;
use crate::schlange::{spielkarte, z_wert};
use crate::shell::symbol_eigen;
use crate::ui::{self, Art, Lage, Schrift};
use kern::grafik::Zeichner;
use kern::sprache::t;
use kern::sys;
use kern::thema::{Farben, Grundart, misch, oldschool};

// Fenster über die ganze Breite – Arbeitsbereich 630 × 259
pub const FX: i32 = 0;
pub const FY: i32 = 0;
pub const FW: i32 = 640;
pub const FH: i32 = 312;

pub const SPALTEN: usize = 6;
pub const ZEILEN: usize = 4;
pub const KARTEN: usize = SPALTEN * ZEILEN;
/// Karten (Arbeitsbereich-Koordinaten)
pub const BX: i32 = 10;
pub const BY: i32 = 8;
pub const KW: i32 = 66;
pub const KH: i32 = 54;
pub const LUECKE: i32 = 8;
/// Alle Karten zusammen
const FELD: Lage = (BX, BY, SPALTEN as i32 * (KW + LUECKE) - LUECKE, ZEILEN as i32 * (KH + LUECKE) - LUECKE);
/// Spalte rechts: Werte in zwei Spalten, unten „Neues Spiel“
const SX: i32 = BX + FELD.2 + 14;
const SW: i32 = 160;
/// „12/12“ und „12:34“ sind in der grossen Pixelschrift genau so breit
const WERT_W: i32 = SW / 2;
const NEU: Lage = (SX, BY + FELD.3 - 44, SW, 44);
pub const K_NEU: u32 = 10;
/// Symbolgrösse auf der Karte
const BILD: u32 = 44;
/// Zwei falsche Karten bleiben so lange offen (Hundertstel)
const ZEIGEN: u32 = 90;

/// Symbole, aus denen jedes Spiel zwölf zieht (gut unterscheidbar).
const MOTIVE: [usize; 20] = [0, 4, 5, 9, 27, 31, 46, 52, 59, 65, 81, 82, 97, 101, 110, 119, 120, 125, 128, 130];
/// Z167: dafür die farbigen Formen, wenn neue Symbole gewählt sind.
const FORMEN: [usize; 20] = [0, 5, 9, 35, 43, 50, 51, 52, 53, 56, 58, 59, 65, 70, 71, 76, 82, 98, 125, 130];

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

/// Mitte von Karte `i` – für Tests.
pub fn karte_mitte(i: usize) -> (i32, i32) {
    let (x, y) = karte_lage(i);
    (x + KW / 2, y + KH / 2)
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

/// Bilder der Motive (einmal je Spiel entpackt und vergrössert).
type Bilder = Vec<kolibri::dekoder::Rgba>;

/// Karte `i` samt ihrem Schatten neu: verdeckt in der Akzentfarbe getönt,
/// offen eine helle Karte mit Ring, gefunden flach und grünlich.
fn karte_malen(z: &mut Zeichner<'_>, f: &Farben, s: &Spiel, bilder: &Bilder, i: usize) {
    seite_malen(z, f, s, bilder, i, s.sichtbar(i), KW);
}

/// Bild `b` auf `w` Punkte Breite gestaucht.
fn schmal(b: &kolibri::dekoder::Rgba, w: u32) -> kolibri::dekoder::Rgba {
    let px = (0..b.w * b.h).filter(|i| i % b.w < w).map(|i| b.px[(i / b.w * b.w + i % b.w * b.w / w) as usize]).collect();
    kolibri::dekoder::Rgba { w, h: b.h, px, delay: 0 }
}

/// Z134: Bild- (`offen`) oder Rückseite von Karte `i`, `breite` Punkte breit
/// (beim Umdrehen schmaler).
fn seite_malen(z: &mut Zeichner<'_>, f: &Farben, s: &Spiel, bilder: &Bilder, i: usize, offen: bool, breite: i32) {
    let (x, y) = karte_lage(i);
    let l = (x + (KW - breite) / 2, y, breite, KH);
    let rand = LUECKE / 2;
    kern::fenster::grund_malen(z, (x - rand, y - rand, KW + LUECKE, KH + LUECKE), Grundart::Grund);
    let akzent = kern::thema::akzent();
    if !offen {
        if oldschool() {
            ui::z_perle(z, l, 0, (misch(f.grund, akzent, 110), 256));
        } else {
            ui::z_schleier(z, l, 12, (akzent, if f.dunkel { 104 } else { 72 }));
        }
        let stern = if f.dunkel { misch(akzent, 0xFFFFFF, 70) } else { misch(akzent, f.grund, 100) };
        if breite > KW / 2 {
            ui::z_zeichen(z, x + KW / 2, y + KH / 2, 24, ui::Zeichen::SternVoll, stern);
        }
        return;
    }
    // auch im dunklen Design eine helle Karte: viele Symbole sind dunkel
    let papier = if f.dunkel { 0xE6EAF2 } else { 0xFFFFFF };
    if s.gefunden[i] {
        ui::z_schleier(z, l, 12, (misch(papier, f.gruen, 56), 256));
    } else {
        ui::z_perle(z, l, 12, (akzent, 256));
        ui::z_schleier(z, (l.0 + 2, y + 2, breite - 4, KH - 4), 10, (papier, 256));
    }
    if let Some(b) = bilder.get(s.karte[i] as usize) {
        let w = (b.w as i32 * breite / KW).max(1);
        let (bx, by) = (x + (KW - w) / 2, y + (KH - b.h as i32) / 2);
        if breite == KW {
            ui::z_symbol(z, b, bx, by);
        } else {
            ui::z_symbol(z, &schmal(b, w as u32), bx, by);
        }
    }
}

/// Z134: So lange dreht sich eine Karte um (ms).
const DREHEN: i32 = 220;

/// Die Karten drehen sich um; `s` ist der Stand danach.
fn umdrehen_zeigen(s: &Spiel, bilder: &Bilder, karten: &[usize]) {
    let f = ui::farben();
    let t0 = sys::zeit_ns();
    loop {
        let t = ((sys::zeit_ns() - t0) / 1_000_000) as i32;
        if t >= DREHEN {
            return;
        }
        let winkel = t as f32 / DREHEN as f32 * core::f32::consts::PI;
        let breite = ((winkel.cos().abs() * KW as f32) as i32).max(6) & !1;
        sys::malen(|z| {
            for &i in karten {
                // erst die alte Seite, ab der Hälfte die neue
                seite_malen(z, f, s, bilder, i, s.sichtbar(i) == (2 * t >= DREHEN), breite);
            }
        });
        sys::warten(1);
    }
}

fn zeit_text(sekunden: u32) -> String {
    format!("{}:{:02}", sekunden / 60, sekunden % 60)
}

/// Züge, Paare, Zeit und Bestwert; `nur_zeit` für die laufende Sekunde.
fn werte_zeichnen(s: &Spiel, sekunden: u32, bester: u32, nur_zeit: bool) {
    let f = ui::farben();
    let (x2, y2) = (SX + WERT_W, BY + 48);
    let zeit = zeit_text(sekunden);
    if nur_zeit {
        ui::grund((SX, y2, WERT_W, 36));
        sys::malen(|z| z_wert(z, f, (SX, y2, WERT_W), t("Time", "Zeit"), &zeit));
    } else {
        let (zuege, paare) = (s.zuege.to_string(), format!("{}/{}", s.paare(), KARTEN / 2));
        let best = if bester > 0 { bester.to_string() } else { "-".into() };
        ui::grund((SX, BY, SW, 84));
        sys::malen(|z| {
            z_wert(z, f, (SX, BY, WERT_W), t("Moves", "Züge"), &zuege);
            z_wert(z, f, (x2, BY, WERT_W), t("Pairs", "Paare"), &paare);
            z_wert(z, f, (SX, y2, WERT_W), t("Time", "Zeit"), &zeit);
            z_wert(z, f, (x2, y2, WERT_W), t("Best", "Bestwert"), &best);
        });
    }
    ZULETZT.setzen(&format!("Zuege {}, Paare {}, offen {}, Zeit {sekunden}, {:?}", s.zuege, s.paare(), s.offen.len(), s.zustand));
}

fn zeichnen(s: &Spiel, bilder: &Bilder, sekunden: u32, bester: u32, neuer_bestwert: bool) {
    sys::neuzeichnen(1);
    sys::fenster((FX as u32) << 16 | (FW - 1) as u32, (FY as u32) << 16 | (FH - 1) as u32, 0x33 << 24 | 0xE8EAEE, 0, Some(t("Pairs", "Paare")));
    ui::seite();
    let f = ui::farben();
    sys::malen(|z| {
        for i in 0..KARTEN {
            karte_malen(z, f, s, bilder, i);
        }
    });
    if s.zustand != Zustand::Gewonnen {
        let zeilen = kern::glatt::umbrechen(Schrift::Klein, t("Tap two cards. Equal pictures stay open.", "Zwei Karten antippen. Gleiche Bilder bleiben offen."), SW);
        sys::malen(|z| {
            for (i, zeile) in zeilen.iter().enumerate() {
                ui::z_text(z, SX, BY + 112 + i as i32 * 18, SW, Schrift::Klein, zeile, f.text2);
            }
        });
    }
    ui::knopf(K_NEU, NEU, Art::Normal, t("New game", "Neues Spiel"));
    if s.zustand == Zustand::Gewonnen {
        let zuege = format!("{} {}", s.zuege, t("moves", "Züge"));
        let zeile = if neuer_bestwert { format!("{zuege}, {}", t("new best", "neuer Bestwert")) } else { format!("{zuege} in {}", zeit_text(sekunden)) };
        spielkarte(K_NEU, FELD, 12, t("All pairs found", "Alle Paare gefunden"), &zeile, t("Play again", "Nochmal"));
    }
    werte_zeichnen(s, sekunden, bester, false);
    sys::neuzeichnen(2);
}

fn bilder_laden(s: &Spiel) -> Bilder {
    // eigene Kopien (nicht im gemeinsamen Zwischenspeicher des System-Heaps)
    let form = |m: usize| {
        let i = MOTIVE.iter().position(|&x| x == m).filter(|_| neue_symbole())?;
        // (die Karte ist auch im dunklen Design hell)
        crate::glassymbole::holen(FORMEN[i], BILD as i32, crate::glassymbole::Farbe::Bunt, false)
    };
    s.motive.iter().map(|&m| form(m).unwrap_or_else(|| symbol_eigen(m, BILD))).collect()
}

fn neue_symbole() -> bool {
    use crate::symbole::{ART, GLAS, GLAS_BUNT, NEU};
    !oldschool() && matches!(ART.load(core::sync::atomic::Ordering::Relaxed), NEU | GLAS..=GLAS_BUNT)
}

/// Programm „paare“.
pub fn programm() {
    let mut bester = konfig::bestwert_paare();
    let saat = SAAT.swap(0, core::sync::atomic::Ordering::Relaxed);
    let mut s = Spiel::neu(if saat != 0 { saat } else { sys::zeitzaehler() ^ 0x85EB_CA6B });
    let mut bilder = bilder_laden(&s);
    let mut neu = neue_symbole();
    let mut neuer_bestwert = false;
    let mut start: Option<u32> = None;
    let mut ende: Option<u32> = None;
    // zuletzt gezeigte Sekunde
    let mut gezeigt = 0;
    // Zeitpunkt, zu dem zwei falsche Karten umgedreht werden
    let mut zudecken_um: Option<u32> = None;
    let sekunden = |start: Option<u32>, ende: Option<u32>| start.map_or(0, |a| ende.unwrap_or_else(sys::zeitzaehler).wrapping_sub(a) / 100);
    sys::maske(0xC000_0027);
    loop {
        let warten = match zudecken_um {
            Some(z) => z.wrapping_sub(sys::zeitzaehler()).clamp(1, ZEIGEN),
            None => 50,
        };
        let vorher: [bool; KARTEN] = core::array::from_fn(|i| s.sichtbar(i));
        let geaendert: Vec<usize> = match sys::warte_ereignis_max(warten) {
            1 => {
                if core::mem::replace(&mut neu, neue_symbole()) != neue_symbole() {
                    bilder = bilder_laden(&s);
                }
                zeichnen(&s, &bilder, sekunden(start, ende), bester, neuer_bestwert);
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
                    zeichnen(&s, &bilder, 0, bester, false);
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
                None => zudecken_um = Some(sys::zeitzaehler().wrapping_add(ZEIGEN + if crate::bewegt() { DREHEN as u32 / 10 } else { 0 })),
                Some(z) if sys::zeitzaehler().wrapping_sub(z) < u32::MAX / 2 => {
                    neu.extend(s.zudecken());
                    zudecken_um = None;
                }
                Some(_) => {}
            }
        } else {
            zudecken_um = None;
        }
        if crate::bewegt() {
            let gedreht: Vec<usize> = (0..KARTEN).filter(|&i| neu.contains(&i) && vorher[i] != s.sichtbar(i)).collect();
            if !gedreht.is_empty() {
                umdrehen_zeigen(&s, &bilder, &gedreht);
            }
        }
        if s.zustand == Zustand::Gewonnen && ende.is_none() {
            ende = Some(sys::zeitzaehler());
            neuer_bestwert = bester == 0 || s.zuege < bester;
            if neuer_bestwert {
                bester = s.zuege;
                if !konfig::bestwert_paare_setzen(bester) {
                    sys::debug_text("Paare: Bestwert nicht gespeichert");
                }
            }
            zeichnen(&s, &bilder, sekunden(start, ende), bester, neuer_bestwert);
        } else if !neu.is_empty() {
            let f = ui::farben();
            sys::malen(|z| {
                for &i in &neu {
                    karte_malen(z, f, &s, &bilder, i);
                }
            });
            werte_zeichnen(&s, sekunden(start, ende), bester, false);
            gezeigt = sekunden(start, ende);
        } else if start.is_some() && ende.is_none() && gezeigt != sekunden(start, ende) {
            gezeigt = sekunden(start, ende);
            werte_zeichnen(&s, gezeigt, bester, true);
        }
        if !neu.is_empty() {
            sys::debug_text(&format!("Paare: {}", zuletzt()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Jede neue Form gibt es, keine sieht aus wie eine andere.
    #[test]
    fn formen_verschieden() {
        let form = |i| crate::glassymbole::holen(i, BILD as i32, crate::glassymbole::Farbe::Bunt, false).map(|b| b.px.to_vec());
        for (n, &i) in FORMEN.iter().enumerate() {
            let b = form(i).unwrap_or_else(|| panic!("Form {i} fehlt"));
            assert!(FORMEN[..n].iter().all(|&j| form(j).as_ref() != Some(&b)), "Form {i} doppelt");
        }
    }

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
        assert!(x + KW < SX && y + KH <= 259);
    }
}
