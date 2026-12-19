//! Schlange: Die Schlange läuft über ein Feld 24 × 12 und frisst Äpfel;
//! jeder Apfel macht sie länger und schneller. Gegen den Rand oder den
//! eigenen Körper ist das Spiel vorbei. Steuerung: Wischen in die neue
//! Richtung, Tippen neben den Kopf (die Schlange biegt dorthin ab) oder
//! Pfeiltasten; Leertaste oder Knopf „Pause“ hält an. Rekord in den
//! Einstellungen (`best_snake`).

use crate::konfig;
use kern::sprache::t;
use kern::sys;
use std::collections::VecDeque;

// Fenster (Bildschirmkoordinaten) – Arbeitsbereich 610 × 253
pub const FX: i32 = 10;
pub const FY: i32 = 4;
pub const FW: i32 = 620;
pub const FH: i32 = 306;

pub const SPALTEN: i32 = 24;
pub const ZEILEN: i32 = 12;
/// Spielfeld (Arbeitsbereich-Koordinaten)
pub const BX: i32 = 6;
pub const BY: i32 = 6;
pub const ZELLE: i32 = 20;
const SX: i32 = BX + SPALTEN * ZELLE + 14;
const SW: i32 = FW - 10 - SX - 6;
const KH: i32 = 44;
const PAUSE_Y: i32 = 140;
const NEU_Y: i32 = 192;
pub const K_PAUSE: u32 = 10;
pub const K_NEU: u32 = 11;

/// Schrittdauer am Anfang und kürzeste (Millisekunden)
const SCHRITT_MS: u64 = 170;
const SCHRITT_MIN_MS: u64 = 75;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Richtung {
    Hoch,
    Runter,
    Links,
    Rechts,
}

impl Richtung {
    fn d(self) -> (i32, i32) {
        match self {
            Richtung::Hoch => (0, -1),
            Richtung::Runter => (0, 1),
            Richtung::Links => (-1, 0),
            Richtung::Rechts => (1, 0),
        }
    }

    fn waagrecht(self) -> bool {
        matches!(self, Richtung::Links | Richtung::Rechts)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Zustand {
    Bereit,
    Laeuft,
    Pause,
    Vorbei,
}

/// Was ein Schritt geändert hat (zum Neuzeichnen einzelner Felder).
#[derive(Debug, Default, PartialEq)]
pub struct Schritt {
    pub kopf: (i32, i32),
    pub alter_kopf: (i32, i32),
    pub weg: Option<(i32, i32)>,
    pub apfel: Option<(i32, i32)>,
}

/// Spielstand (ohne Oberfläche – auch für Tests).
pub struct Spiel {
    /// Kopf vorne
    pub koerper: VecDeque<(i32, i32)>,
    pub richtung: Richtung,
    /// gewünschte Abbiegungen (höchstens zwei, für schnelle Wische)
    wunsch: VecDeque<Richtung>,
    pub apfel: (i32, i32),
    pub punkte: u32,
    pub zustand: Zustand,
    zufall: u32,
}

impl Spiel {
    pub fn neu(saat: u32) -> Spiel {
        let y = ZEILEN / 2;
        let mut s = Spiel {
            koerper: (0..3).map(|i| (SPALTEN / 2 - 4 - i, y)).collect(),
            richtung: Richtung::Rechts,
            wunsch: VecDeque::new(),
            apfel: (0, 0),
            punkte: 0,
            zustand: Zustand::Bereit,
            zufall: saat.max(1),
        };
        s.apfel_legen();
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

    fn apfel_legen(&mut self) {
        let frei: Vec<(i32, i32)> = (0..SPALTEN * ZEILEN).map(|i| (i % SPALTEN, i / SPALTEN)).filter(|p| !self.koerper.contains(p)).collect();
        if !frei.is_empty() {
            self.apfel = frei[self.zufall() as usize % frei.len()];
        }
    }

    pub fn kopf(&self) -> (i32, i32) {
        self.koerper[0]
    }

    /// Abbiegen wünschen (nur quer zur letzten Richtung); startet das Spiel.
    pub fn lenken(&mut self, r: Richtung) -> bool {
        if matches!(self.zustand, Zustand::Vorbei | Zustand::Pause) {
            return false;
        }
        let letzte = *self.wunsch.back().unwrap_or(&self.richtung);
        // am Anfang darf es auch geradeaus losgehen, nur nicht rückwärts
        let ok = r.waagrecht() != letzte.waagrecht() || (self.zustand == Zustand::Bereit && r == letzte);
        if !ok || self.wunsch.len() >= 2 {
            return false;
        }
        if !(self.zustand == Zustand::Bereit && r == letzte) {
            self.wunsch.push_back(r);
        }
        self.zustand = Zustand::Laeuft;
        true
    }

    /// Tipp auf Feld (x, y): zur Seite des Kopfs abbiegen, auf der getippt wurde.
    pub fn tippen(&mut self, x: i32, y: i32) -> bool {
        let letzte = *self.wunsch.back().unwrap_or(&self.richtung);
        let (kx, ky) = self.kopf();
        let r = if letzte.waagrecht() {
            if y < ky {
                Richtung::Hoch
            } else if y > ky {
                Richtung::Runter
            } else {
                return self.zustand == Zustand::Bereit && self.lenken(letzte);
            }
        } else if x < kx {
            Richtung::Links
        } else if x > kx {
            Richtung::Rechts
        } else {
            return false;
        };
        self.lenken(r)
    }

    /// Ein Schritt; `None`, wenn das Spiel nicht läuft.
    pub fn schritt(&mut self) -> Option<Schritt> {
        if self.zustand != Zustand::Laeuft {
            return None;
        }
        if let Some(r) = self.wunsch.pop_front() {
            self.richtung = r;
        }
        let (dx, dy) = self.richtung.d();
        let alter_kopf = self.kopf();
        let kopf = (alter_kopf.0 + dx, alter_kopf.1 + dy);
        let frisst = kopf == self.apfel;
        // Schwanz rückt weiter, wenn nicht gefressen wird – dann darf der Kopf auf sein Feld
        let schwanz = *self.koerper.back().unwrap_or(&kopf);
        let in_sich = self.koerper.iter().any(|&p| p == kopf && (frisst || p != schwanz));
        if kopf.0 < 0 || kopf.1 < 0 || kopf.0 >= SPALTEN || kopf.1 >= ZEILEN || in_sich {
            self.zustand = Zustand::Vorbei;
            return Some(Schritt { kopf: alter_kopf, alter_kopf, weg: None, apfel: None });
        }
        self.koerper.push_front(kopf);
        let mut s = Schritt { kopf, alter_kopf, weg: None, apfel: None };
        if frisst {
            self.punkte += 1;
            self.apfel_legen();
            s.apfel = Some(self.apfel);
        } else {
            s.weg = self.koerper.pop_back();
        }
        Some(s)
    }

    /// Dauer eines Schritts: mit jedem Apfel etwas schneller.
    pub fn schritt_ms(&self) -> u64 {
        SCHRITT_MS.saturating_sub(u64::from(self.punkte) * 4).max(SCHRITT_MIN_MS)
    }
}

static ZULETZT: crate::Textmerker = crate::Textmerker::neu();

/// Feste Saat für das erste Spiel (nur Tests; 0 = nach der Uhr).
pub static SAAT: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// Letzter Stand als Text („Laenge 3, Punkte 0, Rekord 0, Kopf 8/6, Bereit“).
pub fn zuletzt() -> String {
    ZULETZT.holen()
}

/// Mitte des Felds (Spalte, Zeile) bzw. eines Knopfs – für Tests.
pub fn feld_mitte(x: i32, y: i32) -> (i32, i32) {
    (BX + x * ZELLE + ZELLE / 2, BY + y * ZELLE + ZELLE / 2)
}

pub fn knopf_mitte(id: u32) -> (i32, i32) {
    (SX + SW / 2, if id == K_PAUSE { PAUSE_Y } else { NEU_Y } + KH / 2)
}

fn feld_bei(x: i32, y: i32) -> Option<(i32, i32)> {
    let (fx, fy) = ((x - BX).div_euclid(ZELLE), (y - BY).div_euclid(ZELLE));
    (x >= BX && y >= BY && fx < SPALTEN && fy < ZEILEN).then_some((fx, fy))
}

fn text(x: i32, y: i32, s: &str, farbe: u32) {
    sys::text((x as u32) << 16 | y as u32 & 0xFFFF, 0x3000_0000 | farbe & 0xFF_FFFF, s.as_bytes(), s.chars().count() as u32, 0);
}

fn rechteck(x: i32, y: i32, w: i32, h: i32, farbe: u32) {
    sys::rechteck((x as u32) << 16 | w as u32, (y as u32) << 16 | h as u32, farbe);
}

const RASEN: u32 = 0xDCEDC8;
const RASEN2: u32 = 0xD0E6B8;

fn feld_zeichnen(s: &Spiel, p: (i32, i32)) {
    let (x0, y0) = (BX + p.0 * ZELLE, BY + p.1 * ZELLE);
    rechteck(x0, y0, ZELLE, ZELLE, if (p.0 + p.1) % 2 == 0 { RASEN } else { RASEN2 });
    if p == s.apfel {
        rechteck(x0 + 4, y0 + 6, 12, 11, 0xE53935);
        rechteck(x0 + 6, y0 + 4, 8, 15, 0xE53935);
        rechteck(x0 + 9, y0 + 1, 2, 5, 0x6D4C41);
        rechteck(x0 + 11, y0 + 2, 4, 3, 0x43A047);
        rechteck(x0 + 7, y0 + 7, 3, 3, 0xFF8A80);
        return;
    }
    let Some(i) = s.koerper.iter().position(|&k| k == p) else { return };
    let farbe = if s.zustand == Zustand::Vorbei { 0x8D6E63 } else if i == 0 { 0x1B5E20 } else { 0x43A047 };
    rechteck(x0 + 1, y0 + 1, ZELLE - 2, ZELLE - 2, farbe);
    if i == 0 {
        // Augen in Blickrichtung
        let (dx, dy) = s.richtung.d();
        let (mx, my) = (x0 + ZELLE / 2 + dx * 4, y0 + ZELLE / 2 + dy * 4);
        let (ox, oy) = (dy.abs() * 4, dx.abs() * 4);
        for (ax, ay) in [(mx - ox, my - oy), (mx + ox, my + oy)] {
            rechteck(ax - 2, ay - 2, 4, 4, 0xFFFFFF);
            rechteck(ax - 1 + dx, ay - 1 + dy, 2, 2, 0x000000);
        }
    }
}

fn brett_zeichnen(s: &Spiel) {
    rechteck(BX - 2, BY - 2, SPALTEN * ZELLE + 4, ZEILEN * ZELLE + 4, 0x33691E);
    for y in 0..ZEILEN {
        for x in 0..SPALTEN {
            feld_zeichnen(s, (x, y));
        }
    }
}

fn leiste_zeichnen(s: &Spiel, rekord: u32) {
    rechteck(SX, BY, SW, 126, 0xE8EAEE);
    text(SX, BY + 2, &format!("{} {}", t("Score", "Punkte"), s.punkte), 0x10202F);
    text(SX, BY + 24, &format!("{} {}", t("Best", "Rekord"), rekord.max(s.punkte)), 0x10202F);
    let zeilen: &[&str] = match s.zustand {
        Zustand::Bereit => &[t("Swipe or", "Wischen oder"), t("tap to start", "tippen: Start")],
        Zustand::Laeuft => &[],
        Zustand::Pause => &["Pause"],
        Zustand::Vorbei => &[t("Game over", "Vorbei!")],
    };
    for (i, z) in zeilen.iter().enumerate() {
        text(SX, BY + 56 + i as i32 * 20, z, if s.zustand == Zustand::Vorbei { 0xC62828 } else { 0x50606F });
    }
    merken(s, rekord);
}

/// Stand für Tests und das Board-Log.
fn merken(s: &Spiel, rekord: u32) {
    let (kx, ky) = s.kopf();
    ZULETZT.setzen(&format!("Laenge {}, Punkte {}, Rekord {}, Kopf {kx}/{ky}, {:?}", s.koerper.len(), s.punkte, rekord.max(s.punkte), s.zustand));
}

fn knoepfe_zeichnen(s: &Spiel) {
    let pause = if s.zustand == Zustand::Pause { t("Resume", "Weiter") } else { "Pause" };
    for (id, y, name) in [(K_PAUSE, PAUSE_Y, pause), (K_NEU, NEU_Y, t("New game", "Neues Spiel"))] {
        let neu = id == K_NEU;
        sys::knopf((SX as u32) << 16 | (SW - 1) as u32, (y as u32) << 16 | (KH - 1) as u32, id, if neu { 0x3A7BD5 } else { 0xFFFFFF });
        text(SX + (SW - name.chars().count() as i32 * 8) / 2, y + (KH - 16) / 2, name, if neu { 0xFFFFFF } else { 0x202020 });
    }
}

fn zeichnen(s: &Spiel, rekord: u32) {
    sys::neuzeichnen(1);
    sys::fenster((FX as u32) << 16 | (FW - 1) as u32, (FY as u32) << 16 | (FH - 1) as u32, 0x33 << 24 | 0xE8EAEE, 0, Some(t("Snake", "Schlange")));
    knoepfe_zeichnen(s);
    brett_zeichnen(s);
    leiste_zeichnen(s, rekord);
    sys::neuzeichnen(2);
}

/// Spielende: Rekord speichern (nur wenn verbessert – schont den Flash).
fn rekord_merken(s: &Spiel, rekord: &mut u32) {
    if s.punkte > *rekord {
        *rekord = s.punkte;
        if !konfig::rekord_schlange_setzen(s.punkte) {
            sys::debug_text("Schlange: Rekord nicht gespeichert");
        }
    }
}

/// Programm „schlange“.
pub fn programm() {
    let mut rekord = konfig::rekord_schlange();
    let saat = SAAT.swap(0, core::sync::atomic::Ordering::Relaxed);
    let mut s = Spiel::neu(if saat != 0 { saat } else { sys::zeitzaehler() ^ 0x9E37_79B9 });
    let mut naechster = sys::zeit_ns();
    // ein Wisch lenkt einmal: weitere Bildlauf-Ereignisse derselben Bewegung
    // (bis 0,15 s Pause) zählen nicht – sonst könnte ein schräger Wisch
    // eine zweite, ungewollte Abbiegung vormerken (Review 18.12.)
    let mut wisch_t = 0u32;
    sys::maske(0xC000_0027);
    loop {
        let jetzt = sys::zeit_ns();
        let warten = if s.zustand == Zustand::Laeuft { (naechster.saturating_sub(jetzt) / 10_000_000).clamp(1, 20) as u32 } else { 100 };
        let vorher = s.zustand;
        let _ = match sys::warte_ereignis_max(warten) {
            1 => {
                zeichnen(&s, rekord);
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
                        0xB0 => s.lenken(Richtung::Links),
                        0xB3 => s.lenken(Richtung::Rechts),
                        0xB2 => s.lenken(Richtung::Hoch),
                        0xB1 => s.lenken(Richtung::Runter),
                        0x20 => pause_umschalten(&mut s),
                        _ => false,
                    };
                }
                g
            }
            3 => match sys::knopf_id() >> 8 {
                1 => {
                    rekord_merken(&s, &mut rekord);
                    return;
                }
                K_PAUSE => pause_umschalten(&mut s),
                K_NEU => {
                    rekord_merken(&s, &mut rekord);
                    s = Spiel::neu(sys::zeitzaehler() ^ s.zufall);
                    zeichnen(&s, rekord);
                    false
                }
                _ => false,
            },
            6 => {
                // Wischen (Bildlauf entgegen der Fingerbewegung) oder Tippen
                let w = sys::maus(7);
                let (sx, sy) = ((w >> 16) as i16 as i32, w as i16 as i32);
                let m = sys::maus(3);
                if sx != 0 || sy != 0 {
                    let jetzt = sys::zeitzaehler();
                    let neu = jetzt.wrapping_sub(wisch_t) > 15;
                    wisch_t = jetzt;
                    let r = if sx.abs() > sy.abs() {
                        if sx < 0 { Richtung::Rechts } else { Richtung::Links }
                    } else if sy < 0 {
                        Richtung::Runter
                    } else {
                        Richtung::Hoch
                    };
                    neu && s.lenken(r)
                } else if m & 3 << 8 != 0 {
                    // Tippen oder Halten
                    match sys::druck_lage_holen().and_then(|(px, py)| feld_bei(px, py)) {
                        Some((x, y)) => s.tippen(x, y),
                        None => false,
                    }
                } else {
                    false
                }
            }
            _ => false,
        };
        if vorher != s.zustand {
            if s.zustand == Zustand::Laeuft {
                naechster = sys::zeit_ns() + s.schritt_ms() * 1_000_000;
            }
            knoepfe_zeichnen(&s);
            leiste_zeichnen(&s, rekord);
            sys::debug_text(&format!("Schlange: {}", zuletzt()));
        }
        if s.zustand == Zustand::Laeuft && sys::zeit_ns() >= naechster {
            naechster = naechster.max(sys::zeit_ns().saturating_sub(s.schritt_ms() * 1_000_000)) + s.schritt_ms() * 1_000_000;
            let alte_punkte = s.punkte;
            if let Some(sch) = s.schritt() {
                if s.zustand == Zustand::Vorbei {
                    rekord_merken(&s, &mut rekord);
                    brett_zeichnen(&s);
                    leiste_zeichnen(&s, rekord);
                    sys::debug_text(&format!("Schlange: vorbei → {}", zuletzt()));
                } else {
                    feld_zeichnen(&s, sch.alter_kopf);
                    feld_zeichnen(&s, sch.kopf);
                    if let Some(p) = sch.weg {
                        feld_zeichnen(&s, p);
                    }
                    if let Some(p) = sch.apfel {
                        feld_zeichnen(&s, p);
                    }
                    if s.punkte != alte_punkte {
                        leiste_zeichnen(&s, rekord);
                    } else {
                        merken(&s, rekord);
                    }
                }
            }
        }
    }
}

fn pause_umschalten(s: &mut Spiel) -> bool {
    s.zustand = match s.zustand {
        Zustand::Laeuft => Zustand::Pause,
        Zustand::Pause => Zustand::Laeuft,
        z => z,
    };
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn laufen_fressen_wachsen() {
        let mut s = Spiel::neu(7);
        assert_eq!(s.schritt(), None, "steht bis zur ersten Eingabe");
        assert!(!s.lenken(Richtung::Links), "nicht rückwärts");
        assert!(s.lenken(Richtung::Rechts));
        let k = s.kopf();
        s.apfel = (k.0 + 1, k.1);
        let sch = s.schritt().unwrap();
        assert_eq!((sch.kopf, sch.weg, s.punkte, s.koerper.len()), ((k.0 + 1, k.1), None, 1, 4));
        assert!(!s.koerper.contains(&s.apfel), "neuer Apfel nicht auf der Schlange");
        assert!(s.schritt_ms() < SCHRITT_MS);
        let sch = s.schritt().unwrap();
        assert!(sch.weg.is_some(), "ohne Apfel rückt der Schwanz nach");
        assert_eq!(s.koerper.len(), 4);
    }

    #[test]
    fn wand_und_eigener_koerper() {
        let mut s = Spiel::neu(3);
        s.lenken(Richtung::Hoch);
        s.apfel = (0, ZEILEN - 1);
        for _ in 0..ZEILEN {
            s.schritt();
        }
        assert_eq!(s.zustand, Zustand::Vorbei, "Rand");
        assert!(!s.lenken(Richtung::Links));
        // Schlange der Länge 5 im Kreis: Kopf auf den eigenen Körper
        let mut s = Spiel::neu(3);
        s.koerper = [(5, 5), (4, 5), (4, 6), (5, 6), (6, 6)].into_iter().collect();
        s.apfel = (0, 0);
        s.richtung = Richtung::Rechts;
        s.zustand = Zustand::Laeuft;
        assert!(s.lenken(Richtung::Runter));
        s.schritt();
        assert_eq!(s.zustand, Zustand::Vorbei, "eigener Körper");
        // auf das Feld des Schwanzes darf der Kopf (er rückt im selben Schritt weiter)
        let mut s = Spiel::neu(3);
        s.koerper = [(5, 5), (4, 5), (4, 6), (5, 6)].into_iter().collect();
        s.apfel = (0, 0);
        s.zustand = Zustand::Laeuft;
        s.lenken(Richtung::Runter);
        s.schritt();
        assert_eq!(s.zustand, Zustand::Laeuft);
    }

    #[test]
    fn tippen_und_wuensche() {
        let mut s = Spiel::neu(5);
        let (kx, ky) = s.kopf();
        assert!(s.tippen(kx + 3, ky), "Tipp vor den Kopf startet geradeaus");
        assert!(s.tippen(kx, ky - 3), "Tipp über dem Kopf: hoch");
        assert!(s.lenken(Richtung::Links), "zweiter Wunsch quer zum ersten");
        assert!(!s.lenken(Richtung::Hoch), "höchstens zwei Wünsche");
        s.schritt();
        s.schritt();
        assert_eq!(s.richtung, Richtung::Links);
        assert_eq!(s.kopf(), (kx - 1, ky - 1));
        assert_eq!(feld_bei(feld_mitte(3, 4).0, feld_mitte(3, 4).1), Some((3, 4)));
        assert_eq!(feld_bei(BX + SPALTEN * ZELLE, BY), None);
    }
}
