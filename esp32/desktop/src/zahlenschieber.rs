//! Zahlenschieber: Schiebe-Puzzle auf 4 × 4 Feldern. Ein Wisch (oder eine
//! Pfeiltaste) schiebt alle Steine in eine Richtung; zwei gleiche Steine,
//! die aufeinandertreffen, verschmelzen zu ihrer Summe und bringen sie als
//! Punkte. Nach jedem Zug erscheint ein neuer Stein (2, selten 4). Ziel ist
//! der Stein 2048; danach geht es weiter, bis kein Zug mehr möglich ist.
//! Der Rekord bleibt in den Einstellungen gespeichert. Z43: „Zurück“ nimmt
//! den letzten Zug zurück (ein Schritt, wie üblich bei diesem Spiel), nach
//! „Neues Spiel“ das angefangene davor.

use crate::schlange::{spielkarte, z_wert};
use crate::spielstand::{Stand, Uhr};
use crate::ui::{self, Art, Lage, Schrift, Zeichen};
use kern::grafik::Zeichner;
use kern::ordnen::Ordnen;
use kern::sprache::t;
use kern::sys;
use kern::thema::{Farben, oldschool};

// Fenster (Bildschirmkoordinaten) – Arbeitsbereich 430 × 253
pub const FX: i32 = 100;
pub const FY: i32 = 4;
pub const FW: i32 = 440;
pub const FH: i32 = 306;

/// Spielfeld (Arbeitsbereich-Koordinaten)
pub const BX: i32 = 8;
pub const BY: i32 = 4;
pub const ZELLE: i32 = 54;
pub const LUECKE: i32 = 5;
pub const BRETT: i32 = 4 * ZELLE + 5 * LUECKE;
const FELD: Lage = (BX, BY, BRETT, BRETT);
/// Ecken von Spielfeld und Steinen
const ECKE: i32 = 14;
const STEIN_ECKE: i32 = 10;
/// Spalte rechts: Punkte und Rekord, Hinweis, unten die beiden Knöpfe
const SX: i32 = BX + BRETT + 16;
const SW: i32 = FW - 10 - SX - 8;
/// Knopf „Neues Spiel“
const NEU: Lage = (SX, BY + BRETT - 96, SW, 44);
pub const K_NEU: u32 = 10;
/// Z43: Knopf „Zug zurück“ darunter
const ZURUECK: Lage = (SX, BY + BRETT - 44, SW, 44);
pub const K_ZURUECK: u32 = 11;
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
    /// Z43: Stand vor dem letzten Zug (Feld, Punkte, gewonnen)
    vorher: Option<([[u32; 4]; 4], u32, bool)>,
    /// das angefangene Spiel vor „Neues Spiel“, bis zum ersten Zug
    vorige: Option<Box<Spiel>>,
}

impl Spiel {
    /// Neues Spiel mit zwei Startsteinen; `saat` ≠ 0 für den Zufall.
    pub fn neu(saat: u32) -> Spiel {
        let mut s = Spiel { feld: [[0; 4]; 4], punkte: 0, gewonnen: false, zufall: saat.max(1), vorher: None, vorige: None };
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
        let alt = (self.feld, self.punkte, self.gewonnen);
        let bewegt = self.schieben(r);
        if bewegt {
            self.vorher = Some(alt);
            self.vorige = None;
            self.stein_setzen();
        }
        bewegt
    }

    /// Neues Spiel; das angefangene holt „Zurück“ bis zum ersten Zug wieder.
    pub fn neues(&mut self, saat: u32) {
        let alt = core::mem::replace(self, Spiel::neu(saat));
        self.vorige = if alt.angefangen() { Some(Box::new(alt)) } else { alt.vorige };
    }

    fn angefangen(&self) -> bool {
        (self.punkte > 0 || self.feld.iter().flatten().filter(|&&v| v != 0).count() > 2) && !self.vorbei()
    }

    /// Für die Datei: das Spiel und der Stand vor dem letzten Zug, je 16
    /// Zweierpotenzen und die Punkte; leer, wenn nichts angefangen ist.
    pub fn packen(&self) -> Vec<u8> {
        let s = self.vorige.as_deref().unwrap_or(self);
        let mut v = Vec::new();
        for (feld, punkte, _) in [Some((s.feld, s.punkte, false)), s.vorher].into_iter().flatten().filter(|_| s.angefangen()) {
            v.extend(feld.iter().flatten().map(|&w| if w == 0 { 0 } else { w.trailing_zeros() as u8 }));
            v.extend(punkte.to_le_bytes());
        }
        v
    }

    /// Das Spiel aus der Datei, wenn eines darin liegt.
    pub fn auspacken(&mut self, d: &[u8]) {
        let mut staende = d.as_chunks::<20>().0.iter().map(|d| {
            let feld: [[u32; 4]; 4] = core::array::from_fn(|y| core::array::from_fn(|x| (1u32 << (d[y * 4 + x] & 31)) & !1));
            (feld, u32::from_le_bytes([d[16], d[17], d[18], d[19]]), feld.iter().flatten().any(|&v| v >= ZIEL))
        });
        if let Some(jetzt) = staende.next() {
            (self.feld, self.punkte, self.gewonnen) = jetzt;
            self.vorher = staende.next();
        }
    }

    /// Z43: letzten Zug zurücknehmen (nur einen Schritt).
    pub fn zurueck(&mut self) -> bool {
        if let Some(v) = self.vorige.take() {
            *self = *v;
            return true;
        }
        let Some((feld, punkte, gewonnen)) = self.vorher.take() else { return false };
        (self.feld, self.punkte, self.gewonnen) = (feld, punkte, gewonnen);
        true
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

/// Z134: Weg eines Steins bei einem Zug: von (Zeile, Spalte) nach …, Zahl.
type Weg = ((usize, usize), (usize, usize), u32);

/// Welche Steine wohin rutschen (gleiche treffen sich auf einem Feld).
fn wege(feld: &[[u32; 4]; 4], r: Richtung) -> Vec<Weg> {
    let mut v = Vec::with_capacity(16);
    for i in 0..4 {
        let pos = |j: usize| match r {
            Richtung::Links => (i, j),
            Richtung::Rechts => (i, 3 - j),
            Richtung::Hoch => (j, i),
            Richtung::Runter => (3 - j, i),
        };
        // nächster Platz und der letzte Stein, der noch keinen Partner hat
        let (mut platz, mut offen) = (0, 0);
        for j in 0..4 {
            let (y, x) = pos(j);
            let wert = feld[y][x];
            if wert == 0 {
                continue;
            }
            if wert == offen {
                offen = 0;
                v.push(((y, x), pos(platz - 1), wert));
            } else {
                offen = wert;
                v.push(((y, x), pos(platz), wert));
                platz += 1;
            }
        }
    }
    v
}

static ZULETZT: crate::Textmerker = crate::Textmerker::neu();
static ZUEGE: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// Stellung für das erste Spiel (nur Tests; 0 = gewöhnlicher Anfang): je
/// Feld 4 Bit, die Zweierpotenz des Steins, oben links zuerst.
pub static START: [core::sync::atomic::AtomicU32; 2] = [const { core::sync::atomic::AtomicU32::new(0) }; 2];

/// Anzahl Züge, die etwas bewegt haben (seit dem Start des Systems) – Tests.
pub fn zuege() -> u32 {
    ZUEGE.load(core::sync::atomic::Ordering::Relaxed)
}

/// Letzter Stand als Text („Punkte 12, grösster 8“) – für Tests/Board-Log.
pub fn zuletzt() -> String {
    ZULETZT.holen()
}

/// Farbe von Stein und Zahl: je höher, desto kräftiger – Blau, Grün,
/// Violett, über dem Ziel Gold. 2 und 4 sind helle bzw. dunkle Steine.
fn farben(v: u32, dunkel: bool) -> (u32, u32) {
    match v {
        2 if dunkel => (0x34425E, 0xF4F6FA),
        4 if dunkel => (0x445C8C, 0xF4F6FA),
        2 => (0xFFFFFF, 0x101624),
        4 => (0xD5E5FC, 0x101624),
        8 => (0x9CC8F6, 0x101624),
        16 => (0x4C8FE2, 0xFFFFFF),
        32 => (0x2A6FD6, 0xFFFFFF),
        64 => (0x2250A8, 0xFFFFFF),
        128 => (0x7FD3AF, 0x101624),
        256 => (0x279A6B, 0xFFFFFF),
        512 => (0x17744E, 0xFFFFFF),
        1024 => (0x8F6BDD, 0xFFFFFF),
        2048 => (0x6B3FCB, 0xFFFFFF),
        _ => (0xE9B540, 0x101624),
    }
}

/// Mitte des Felds (Zeile, Spalte) – für Tests.
pub fn feld_mitte(y: usize, x: usize) -> (i32, i32) {
    (BX + LUECKE + x as i32 * (ZELLE + LUECKE) + ZELLE / 2, BY + LUECKE + y as i32 * (ZELLE + LUECKE) + ZELLE / 2)
}

/// Spielfeld: vertiefte Platte, darin die leeren Felder.
fn platte_malen(z: &mut Zeichner<'_>, f: &Farben) {
    ui::z_grund(z, FELD);
    ui::z_schleier(z, FELD, ECKE, f.fuellung);
    for i in 0..16 {
        let (mx, my) = feld_mitte(i / 4, i % 4);
        let l = (mx - ZELLE / 2, my - ZELLE / 2, ZELLE, ZELLE);
        ui::z_schleier(z, l, STEIN_ECKE, if f.dunkel { (0x060B16, 72) } else { (f.text, 10) });
    }
}

/// Stein `v` mit seiner Zahl, `gr` Punkte gross, um die Mitte (mx, my).
fn stein_malen(z: &mut Zeichner<'_>, f: &Farben, (mx, my): (i32, i32), gr: i32, v: u32, zahl: &str) {
    let l = (mx - gr / 2, my - gr / 2, gr, gr);
    let (farbe, schrift) = farben(v, f.dunkel);
    ui::z_perle(z, l, STEIN_ECKE, (farbe, 256));
    // so gross, wie die Zahl hineinpasst
    let platz = ZELLE - 6;
    let gross = if oldschool() { Schrift::Riesig } else { Schrift::Gross };
    let stil = [gross, Schrift::Titel, Schrift::TextFett].into_iter().find(|&t| kern::glatt::breite(t, zahl) <= platz).unwrap_or(Schrift::KleinFett);
    if gr * 3 >= ZELLE * 2 {
        ui::z_mitte(z, l.0, my, gr, stil, zahl, schrift);
    }
}

fn brett_malen(z: &mut Zeichner<'_>, f: &Farben, platte: &mut ui::Hinten, s: &Spiel, zahlen: &[String]) {
    platte.setzen(z, |z| platte_malen(z, f));
    for (i, zahl) in zahlen.iter().enumerate() {
        let v = s.feld[i / 4][i % 4];
        if v != 0 {
            stein_malen(z, f, feld_mitte(i / 4, i % 4), ZELLE, v, zahl);
        }
    }
}

/// Z134: So lange gleiten die Steine, so lange erscheinen die neuen (ms).
const GLEITEN: f32 = 110.0;
const ERSCHEINEN: f32 = 130.0;

/// Wischen kommt als Rollen (37.7), je Wisch gilt nur der erste Schritt.
#[derive(Default)]
struct Wisch {
    nr: u32,
    /// letzter Schritt (Hundertstel)
    zeit: u32,
    fertig: bool,
}

impl Wisch {
    /// Richtung, wenn ein neuer Wisch begonnen hat: ein neu aufgesetzter
    /// Finger, bei der Fernbedienung nach 0,3 s Ruhe.
    fn neu(&mut self) -> Option<Richtung> {
        let w = sys::maus(7);
        let (sx, sy) = ((w >> 16) as i16 as i32, w as i16 as i32);
        if sx == 0 && sy == 0 {
            return None;
        }
        let (nr, jetzt) = (sys::wisch_nr(), sys::zeitzaehler());
        if nr != self.nr || jetzt.wrapping_sub(self.zeit) > 30 {
            self.fertig = false;
        }
        (self.nr, self.zeit) = (nr, jetzt);
        if core::mem::replace(&mut self.fertig, true) {
            return None;
        }
        // Rollrichtung ist der Fingerbewegung entgegengesetzt
        Some(if sx.abs() > sy.abs() {
            if sx < 0 { Richtung::Rechts } else { Richtung::Links }
        } else if sy < 0 {
            Richtung::Runter
        } else {
            Richtung::Hoch
        })
    }
}

/// Bilder zeichnen, bis `ms` um sind; `bild` bekommt den Fortschritt (0–1).
/// Ein neuer Wisch bricht ab: Er soll nicht warten.
fn abspielen(ms: f32, wisch: &mut Wisch, mut bild: impl FnMut(&mut Zeichner<'_>, f32)) -> Option<Richtung> {
    let t0 = sys::zeit_ns();
    loop {
        let t = sys::bild_zeit().saturating_sub(t0) as f32 / (ms * 1e6);
        if t >= 1.0 {
            return None;
        }
        if let Some(r) = wisch.neu() {
            return Some(r);
        }
        sys::neuzeichnen(3);
        sys::malen(|z| bild(z, t));
        sys::neuzeichnen(2);
        sys::warten_bild();
    }
}

/// Z134: Zug `r` zeigen: Die Steine gleiten, danach blähen sich verschmolzene
/// kurz auf und der neue wächst. `vorher` = Feld vor dem Zug. Liefert den
/// nächsten Wisch, wenn er schon kam.
fn zug_zeigen(vorher: &[[u32; 4]; 4], s: &Spiel, r: Richtung, platte: &mut ui::Hinten, wisch: &mut Wisch) -> Option<Richtung> {
    let f = ui::farben();
    let wege: Vec<(Weg, String)> = wege(vorher, r).into_iter().map(|w| (w, w.2.to_string())).collect();
    let mut davor = 0.0;
    let naechster = abspielen(GLEITEN, wisch, |z, t| {
        let t = 1.0 - (1.0 - t) * (1.0 - t);
        gleiten(z, f, platte, &wege, (davor, t));
        davor = t;
    });
    if naechster.is_some() {
        return naechster;
    }
    let zahlen: Vec<String> = s.feld.iter().flatten().map(u32::to_string).collect();
    // wie viele Steine auf dem Feld zusammenkamen: 0 = neu, 2 = verschmolzen
    let mut ankunft = [0u8; 16];
    for ((_, (y, x), _), _) in &wege {
        ankunft[y * 4 + x] += 1;
    }
    // die ruhenden zuerst: Ein aufgeblähter liegt über seinen Nachbarn
    let mut steine: Vec<(usize, u32)> = s.feld.iter().flatten().copied().enumerate().filter(|&(_, v)| v != 0).collect();
    steine.ordnen_je(|&(i, _)| ankunft[i] != 1);
    abspielen(ERSCHEINEN, wisch, |z, t| {
        // (die letzten Punkte des Wegs)
        if davor < 1.0 {
            gleiten(z, f, platte, &wege, (davor, 1.0));
            davor = 1.0;
        }
        for &(i, _) in steine.iter().filter(|w| ankunft[w.0] != 1) {
            let l = kasten(feld_mitte(i / 4, i % 4), ZELLE + 6);
            z.nur(l, |z| {
                platte.setzen(z, |z| platte_malen(z, f));
                for &(i, v) in &steine {
                    // (gerade Zahlen: Die Mitte bleibt die Mitte)
                    let gr = match ankunft[i] {
                        1 => ZELLE,
                        0 => ZELLE / 3 + ((ZELLE - ZELLE / 3) as f32 * t) as i32 & !1,
                        _ => ZELLE + (6.99 * (1.0 - (2.0 * t - 1.0).abs())) as i32 & !1,
                    };
                    let mitte = feld_mitte(i / 4, i % 4);
                    if trifft(l, kasten(mitte, gr)) {
                        stein_malen(z, f, mitte, gr, v, &zahlen[i]);
                    }
                }
            });
        }
    })
}

/// Stein samt seinem Schatten, `gr` Punkte gross um die Mitte (mx, my).
fn kasten((mx, my): (i32, i32), gr: i32) -> Lage {
    (mx - gr / 2 - 4, my - gr / 2 - 4, gr + 8, gr + 8)
}

fn trifft(a: Lage, b: Lage) -> bool {
    a.0 < b.0 + b.2 && b.0 < a.0 + a.2 && a.1 < b.1 + b.3 && b.1 < a.1 + a.3
}

/// Die Steine auf ihren Wegen beim Anteil `t` (0–1); gezeichnet sind sie bei
/// `davor`. Je Reihe entsteht nur neu, worüber sich darin etwas bewegt.
fn gleiten(z: &mut Zeichner<'_>, f: &Farben, platte: &mut ui::Hinten, wege: &[(Weg, String)], (davor, t): (f32, f32)) {
    let mitten = |w: &Weg| (feld_mitte(w.0.0, w.0.1), feld_mitte(w.1.0, w.1.1));
    // ganzer Punkt davor (`auf` 0) oder danach (1)
    let bei = |w: &Weg, t: f32, auf: i32| {
        let ((ax, ay), (bx, by)) = mitten(w);
        (ax + ((bx - ax) as f32 * t).floor() as i32 + auf, ay + ((by - ay) as f32 * t).floor() as i32 + auf)
    };
    for i in 0..4 {
        // (ein Weg bleibt in seiner Zeile oder in seiner Spalte)
        let bahn = wege.iter().map(|w| &w.0).filter(|w| w.0 != w.1 && if w.0.0 == w.1.0 { w.0.0 == i } else { w.0.1 == i });
        let ecken = bahn.flat_map(|w| [bei(w, davor, 0), bei(w, davor, 1), bei(w, t, 0), bei(w, t, 1)]);
        let Some((x0, y0, x1, y1)) = ecken.fold(None, |k: Option<Lage>, (x, y)| Some(k.map_or((x, y, x, y), |k| (k.0.min(x), k.1.min(y), k.2.max(x), k.3.max(y))))) else { continue };
        let l = (x0 - ZELLE / 2 - 4, y0 - ZELLE / 2 - 4, x1 - x0 + ZELLE + 8, y1 - y0 + ZELLE + 8);
        z.nur(l, |z| {
            platte.setzen(z, |z| platte_malen(z, f));
            for (w, zahl) in wege {
                if trifft(l, kasten(bei(w, t, 0), ZELLE + 2)) {
                    let (von, nach) = mitten(w);
                    z.versetzt(ui::unterwegs(von, nach, t), |z| stein_malen(z, f, nach, ZELLE, w.2, zahl));
                }
            }
        });
    }
}

/// Was sich mit jedem Zug ändert: Spielfeld, Punkte, Hinweis, „Zug zurück“.
fn stand_zeichnen(s: &Spiel, platte: &mut ui::Hinten, rekord: u32) {
    let f = ui::farben();
    let zahlen: Vec<String> = s.feld.iter().flatten().map(u32::to_string).collect();
    let (punkte, best) = (s.punkte.to_string(), rekord.max(s.punkte).to_string());
    let (hinweis, farbe) = if s.gewonnen {
        (t("2048 reached! Keep going as long as you can.", "2048 erreicht! Weiter, solange es geht."), f.gruen)
    } else {
        (t("Swipe to join equal numbers.\nGoal: 2048", "Wischen verbindet gleiche Zahlen.\nZiel: 2048"), f.text2)
    };
    let zeilen = kern::glatt::umbrechen(Schrift::Klein, hinweis, SW);
    let b = (SW - 8) / 2;
    platte.platz(FELD, kern::mass::display());
    ui::grund((SX, BY, SW, NEU.1 - BY - 4));
    ui::grund(ZURUECK);
    sys::malen(|z| {
        brett_malen(z, f, platte, s, &zahlen);
        z_wert(z, f, (SX, BY, b), t("Score", "Punkte"), &punkte);
        z_wert(z, f, (SX + b + 8, BY, b), t("Best", "Rekord"), &best);
        for (i, zeile) in zeilen.iter().enumerate() {
            ui::z_text(z, SX, BY + 64 + i as i32 * 18, SW, Schrift::Klein, zeile, farbe);
        }
        let name = if s.vorige.is_some() { t("Old game", "Altes Spiel") } else { t("Undo move", "Zug zurück") };
        ui::z_knopf(z, f, ZURUECK, if s.vorher.is_some() || s.vorige.is_some() { Art::Normal } else { Art::Aus }, Some(Zeichen::Rueckgaengig), name);
    });
    ZULETZT.setzen(&format!("Punkte {}, grösster {}{}, Feld {}", s.punkte, s.groesster(), if s.vorbei() { ", vorbei" } else { "" }, zahlen.join(".")));
}

fn zeichnen(s: &Spiel, platte: &mut ui::Hinten, rekord: u32, neuer_rekord: bool) {
    sys::neuzeichnen(1);
    sys::fenster((FX as u32) << 16 | (FW - 1) as u32, (FY as u32) << 16 | (FH - 1) as u32, 0x33 << 24 | 0xE8EAEE, 0, Some(t("Number Slide", "Zahlenschieber")));
    ui::seite();
    platte.weg();
    stand_zeichnen(s, platte, rekord);
    ui::knopf(K_NEU, NEU, Art::Normal, t("New game", "Neues Spiel"));
    // immer da: ob es einen Zug zurück gibt, zeigt nur seine Farbe
    ui::ziel(K_ZURUECK, ZURUECK);
    if s.vorbei() {
        let zeile = if neuer_rekord {
            format!("{}: {}", t("New best", "Neuer Rekord"), s.punkte)
        } else {
            format!("{} {}", s.punkte, t("points", "Punkte"))
        };
        spielkarte(K_NEU, FELD, ECKE, t("No moves left", "Kein Zug mehr"), &zeile, t("Play again", "Nochmal"));
    }
    sys::neuzeichnen(2);
}

/// Programm „zahlenschieber“.
pub fn programm() {
    let mut s = Spiel::neu(sys::zeitzaehler() ^ 0x9E37_79B9);
    let start = START.each_ref().map(|a| a.swap(0, core::sync::atomic::Ordering::Relaxed));
    let (mut stand, da) = Stand::laden("zahlenschieber");
    if start == [0; 2] {
        s.auspacken(&da);
    } else {
        for i in 0..16 {
            let potenz = start[i / 8] >> (28 - i % 8 * 4) & 15;
            s.feld[i / 4][i % 4] = if potenz == 0 { 0 } else { 1 << potenz };
        }
    }
    // Rekord: gespeichert wird er nur bei Spielende, neuem Spiel und
    // Schliessen (nicht nach jedem Zug – schont den Flash)
    let mut rekord = crate::konfig::rekord_zahlenschieber();
    // Er gilt auch, wenn der Zug dahin zurückgenommen wurde: So steht er da
    let rekord_sichern = |rekord: u32| {
        if rekord > crate::konfig::rekord_zahlenschieber() {
            crate::konfig::rekord_zahlenschieber_setzen(rekord);
        }
    };
    sys::maske(0xC000_0027);
    let mut wisch = Wisch::default();
    let mut neuer_rekord = false;
    // liefert den nächsten Wisch, wenn er während der Bewegung kam
    let mut platte = ui::Hinten::default();
    let zug = |s: &mut Spiel, r: Richtung, platte: &mut ui::Hinten, rekord: &mut u32, neuer_rekord: &mut bool, wisch: &mut Wisch| {
        let vorher = s.feld;
        let mut naechster = None;
        if s.zug(r) {
            if crate::bewegt() {
                naechster = zug_zeigen(&vorher, s, r, platte, wisch);
            }
            ZUEGE.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
            *rekord = (*rekord).max(s.punkte);
            if s.vorbei() {
                *neuer_rekord = s.punkte >= *rekord && s.punkte > crate::konfig::rekord_zahlenschieber();
                rekord_sichern(*rekord);
                zeichnen(s, platte, *rekord, *neuer_rekord);
            } else {
                stand_zeichnen(s, platte, *rekord);
            }
            sys::debug_text(&format!("Zahlenschieber: {r:?} → {}", zuletzt()));
        }
        naechster
    };
    loop {
        match sys::warte_ereignis_max(100) {
            1 => zeichnen(&s, &mut platte, rekord, neuer_rekord),
            2 => loop {
                let c = sys::taste();
                if c & 0xFF == 1 {
                    break;
                }
                let mut r = match (c >> 8) & 0xFF {
                    0xB0 => Richtung::Links,
                    0xB3 => Richtung::Rechts,
                    0xB2 => Richtung::Hoch,
                    0xB1 => Richtung::Runter,
                    _ => continue,
                };
                while let Some(n) = zug(&mut s, r, &mut platte, &mut rekord, &mut neuer_rekord, &mut wisch) {
                    r = n;
                }
            },
            3 => match sys::knopf_id() >> 8 {
                1 => {
                    rekord_sichern(rekord);
                    stand.sichern(s.packen());
                    return;
                }
                K_ZURUECK => {
                    let vorbei = s.vorbei();
                    if s.zurueck() {
                        // die Karte vom Spielende muss weg
                        if vorbei {
                            zeichnen(&s, &mut platte, rekord, false);
                        } else {
                            stand_zeichnen(&s, &mut platte, rekord);
                        }
                        sys::debug_text(&format!("Zahlenschieber: zurück → {}", zuletzt()));
                    }
                }
                K_NEU => {
                    rekord_sichern(rekord);
                    s.neues(sys::zeitzaehler() ^ s.punkte.wrapping_mul(2_654_435_761));
                    zeichnen(&s, &mut platte, rekord, false);
                }
                _ => {}
            },
            6 => {
                let mut naechster = wisch.neu();
                while let Some(r) = naechster {
                    naechster = zug(&mut s, r, &mut platte, &mut rekord, &mut neuer_rekord, &mut wisch);
                }
            }
            _ => {}
        }
        if stand.takt(&mut Uhr::default()) {
            stand.sichern(s.packen());
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn zug_zurueck() {
        use super::{Richtung, Spiel};
        let mut s = Spiel::neu(5);
        let alt = (s.feld, s.punkte);
        assert!(!s.zurueck(), "vor dem ersten Zug nichts");
        let r = [Richtung::Links, Richtung::Rechts, Richtung::Hoch, Richtung::Runter].into_iter().find(|&r| s.zug(r)).unwrap();
        assert_ne!(s.feld, alt.0, "Zug {r:?}");
        assert!(s.zurueck());
        assert_eq!((s.feld, s.punkte), alt);
        assert!(!s.zurueck(), "nur ein Schritt");
    }

    use super::*;

    /// Nach „Neues Spiel“ holt „Zurück“ das angefangene, bis ein Zug fällt;
    /// die Datei hält Spiel und letzten Zug.
    #[test]
    fn neues_spiel_und_datei() {
        let zug = |s: &mut Spiel| [Richtung::Links, Richtung::Hoch, Richtung::Rechts, Richtung::Runter].into_iter().any(|r| s.zug(r));
        let mut s = Spiel::neu(5);
        assert!(s.packen().is_empty(), "noch nichts angefangen");
        for _ in 0..20 {
            assert!(zug(&mut s));
        }
        let (alt, davor) = ((s.feld, s.punkte), s.vorher);
        s.neues(9);
        s.neues(10);
        assert_ne!(s.feld, alt.0);
        let mut n = Spiel::neu(77);
        n.auspacken(&s.packen());
        assert_eq!(((n.feld, n.punkte), n.vorher), (alt, davor), "ein Spiel ohne Zug verdrängt das alte nicht");
        assert!(s.zurueck());
        assert_eq!((s.feld, s.punkte), alt);
        s.neues(9);
        assert!(zug(&mut s) && s.zurueck());
        assert_ne!(s.feld, alt.0, "nach dem ersten Zug gilt das neue");
        n.auspacken(&[1, 2, 3]);
        assert_eq!(n.feld, alt.0, "damit ist nichts anzufangen");
    }

    fn reihe(v: [u32; 4]) -> ([u32; 4], u32) {
        let mut r = v;
        let p = Spiel::reihe_schieben(&mut r);
        (r, p)
    }

    /// Z134: Die gezeigten Wege führen genau zum Feld nach dem Zug.
    #[test]
    fn wege_wie_der_zug() {
        for saat in 1..200 {
            let mut s = Spiel::neu(saat);
            for i in 0..40 {
                let r = [Richtung::Links, Richtung::Hoch, Richtung::Rechts, Richtung::Runter][i % 4];
                let mut da = [[0; 4]; 4];
                for (von, (y, x), v) in wege(&s.feld, r) {
                    assert_eq!(s.feld[von.0][von.1], v);
                    da[y][x] += v;
                }
                s.schieben(r);
                assert_eq!(da, s.feld, "{r:?}");
                s.stein_setzen();
            }
        }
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
