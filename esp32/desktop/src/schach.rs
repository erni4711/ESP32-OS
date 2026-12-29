//! Z63: Schach gegen den Computer.
//!
//! Figur antippen (die Zielfelder erscheinen als Punkte), Zielfeld antippen.
//! Alle Regeln: Rochade, en passant, Umwandlung (Auswahl neben dem Brett), Schach,
//! Matt, Patt, 50-Züge-Regel, dreifache Wiederholung, zu wenig Material.
//! Drei Stufen (Suchtiefe 1, 2, 3 Halbzüge mit Alpha-Beta und Schlagzug-
//! Suche), Farbe wählbar (das Brett dreht sich), „Zurück“ nimmt den eigenen
//! Zug samt Antwort zurück. Die Partie wird nach jedem Zug gespeichert
//! (Schlüssel `schach`: Stufe;Farbe;FEN) und beim nächsten Start
//! fortgesetzt. Der Zuggenerator ist mit Perft gegen die bekannten Zahlen
//! geprüft (Startstellung, „Kiwipete“, Stellungen 3 und 5).

use crate::ui::{self, Art, Schrift};
use kern::grafik::{Ecken, Zeichner, zu565};
use kern::sprache::t;
use kern::sys;

pub const FX: i32 = 10;
pub const FY: i32 = 2;
pub const FW: i32 = 620;
pub const FH: i32 = 308;
/// Brett (Arbeitsbereich): links die Reihenzahlen, unten die Linien.
pub const BX: i32 = 22;
pub const BY: i32 = 1;
const KH: i32 = 40;

/// Kantenlänge eines Felds: 30, auf dem höheren Schirm 32 (dort genau 40
/// Displaypunkte).
pub fn zelle() -> i32 {
    30 + crate::hoeher(16) / 8
}

/// Tafel rechts: linke Kante und Breite.
fn tafel() -> (i32, i32) {
    let x = BX + 8 * zelle() + 18;
    (x, FW - 10 - x - 8)
}

/// Zugliste und wie viele Züge sie zeigt; darunter die Knöpfe, unten bündig
/// mit dem Brett.
fn liste() -> (ui::Lage, usize) {
    let (x, b) = tafel();
    let mehr = crate::hoeher(16);
    ((x, 44, b, 100 + mehr), 4 + mehr as usize / 16)
}
pub const K_NEU: u32 = 10;
pub const K_STUFE: u32 = 11;
pub const K_FARBE: u32 = 12;
pub const K_ZURUECK: u32 = 13;
/// Umwandlung: Dame, Turm, Läufer, Springer (nur, solange gewählt wird).
pub const K_UMWANDLUNG: u32 = 20;
const UMWANDLUNGEN: [i8; 4] = [DAME, TURM, LAEUFER, SPRINGER];
const K_UMWANDLUNG_ENDE: u32 = K_UMWANDLUNG + 3;

pub const BAUER: i8 = 1;
pub const SPRINGER: i8 = 2;
pub const LAEUFER: i8 = 3;
pub const TURM: i8 = 4;
pub const DAME: i8 = 5;
pub const KOENIG: i8 = 6;

const WK: u8 = 1;
const WD: u8 = 2;
const SK: u8 = 4;
const SD: u8 = 8;

pub const START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
const MATT: i32 = 100_000;

/// Ein Zug: von, nach (0 = a1 … 63 = h8), Umwandlung (Figurtyp oder 0).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Zug {
    pub von: u8,
    pub nach: u8,
    pub umw: i8,
}

/// Stellung. Felder: positiv = Weiss, negativ = Schwarz.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stellung {
    pub f: [i8; 64],
    pub weiss: bool,
    pub rochade: u8,
    /// En-passant-Zielfeld.
    pub ep: Option<u8>,
    pub halbzuege: u16,
    pub zug_nr: u16,
}

pub fn feld_name(s: u8) -> String {
    format!("{}{}", (b'a' + s % 8) as char, s / 8 + 1)
}

fn feld_lesen(s: &str) -> Option<u8> {
    let b = s.as_bytes();
    (b.len() == 2 && (b'a'..=b'h').contains(&b[0]) && (b'1'..=b'8').contains(&b[1])).then(|| (b[1] - b'1') * 8 + (b[0] - b'a'))
}

const FIGUR_ZEICHEN: &[u8] = b".pnbrqk";

impl Stellung {
    pub fn start() -> Stellung {
        Stellung::aus_fen(START).expect("Startstellung")
    }

    pub fn aus_fen(fen: &str) -> Option<Stellung> {
        let mut t = fen.split_whitespace();
        let mut f = [0i8; 64];
        let (mut r, mut c) = (7i32, 0i32);
        for ch in t.next()?.chars() {
            match ch {
                '/' => {
                    if c != 8 {
                        return None;
                    }
                    r -= 1;
                    c = 0;
                }
                '1'..='8' => c += ch as i32 - '0' as i32,
                _ if !ch.is_ascii() => return None,
                _ => {
                    let typ = FIGUR_ZEICHEN.iter().position(|&z| z == ch.to_ascii_lowercase() as u8).filter(|&p| p > 0)? as i8;
                    if !(0..8).contains(&c) || r < 0 {
                        return None;
                    }
                    f[(r * 8 + c) as usize] = if ch.is_ascii_uppercase() { typ } else { -typ };
                    c += 1;
                }
            }
            if c > 8 {
                return None;
            }
        }
        if r != 0 || c != 8 || f.iter().filter(|&&p| p == KOENIG).count() != 1 || f.iter().filter(|&&p| p == -KOENIG).count() != 1 {
            return None;
        }
        let weiss = t.next()? == "w";
        let mut rochade = 0;
        for ch in t.next().unwrap_or("-").chars() {
            rochade |= match ch {
                'K' => WK,
                'Q' => WD,
                'k' => SK,
                'q' => SD,
                _ => 0,
            };
        }
        // Rochaderechte nur mit König und Turm auf den Ausgangsfeldern
        for (recht, koenig, turm) in [(WK, 4, 7), (WD, 4, 0), (SK, 60, 63), (SD, 60, 56)] {
            let vz = if recht & (WK | WD) != 0 { 1 } else { -1 };
            if f[koenig] != KOENIG * vz || f[turm] != TURM * vz {
                rochade &= !recht;
            }
        }
        // e.p. nur hinter einem eben doppelt gezogenen Bauern auf leerem Feld
        let ep = t.next().and_then(feld_lesen).filter(|&e| {
            let (reihe, vor, bauer) = if weiss { (5, e as i32 - 8, -BAUER) } else { (2, e as i32 + 8, BAUER) };
            e / 8 == reihe && f[e as usize] == 0 && f[vor as usize] == bauer
        });
        let halbzuege = t.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        let zug_nr = t.next().and_then(|s| s.parse().ok()).unwrap_or(1).max(1);
        // keine Bauern auf Reihe 1 oder 8
        if (0..8).chain(56..64).any(|i| f[i].abs() == BAUER) {
            return None;
        }
        let s = Stellung { f, weiss, rochade, ep, halbzuege, zug_nr };
        // die Seite, die nicht am Zug ist, darf nicht im Schach stehen
        if s.angegriffen(s.koenig(!weiss), weiss) {
            return None;
        }
        Some(s)
    }

    pub fn fen(&self) -> String {
        let mut s = String::new();
        for r in (0..8).rev() {
            let mut leer = 0;
            for c in 0..8 {
                let p = self.f[r * 8 + c];
                if p == 0 {
                    leer += 1;
                    continue;
                }
                if leer > 0 {
                    s.push((b'0' + leer) as char);
                    leer = 0;
                }
                let z = FIGUR_ZEICHEN[p.unsigned_abs() as usize] as char;
                s.push(if p > 0 { z.to_ascii_uppercase() } else { z });
            }
            if leer > 0 {
                s.push((b'0' + leer) as char);
            }
            if r > 0 {
                s.push('/');
            }
        }
        s.push_str(if self.weiss { " w " } else { " b " });
        let mut r = String::new();
        for (b, z) in [(WK, 'K'), (WD, 'Q'), (SK, 'k'), (SD, 'q')] {
            if self.rochade & b != 0 {
                r.push(z);
            }
        }
        s.push_str(if r.is_empty() { "-" } else { &r });
        s.push(' ');
        s.push_str(&self.ep.map_or("-".to_string(), feld_name));
        s.push_str(&format!(" {} {}", self.halbzuege, self.zug_nr));
        s
    }

    /// Wird `s` von der Seite `weiss` angegriffen?
    pub fn angegriffen(&self, s: u8, weiss: bool) -> bool {
        let (r, c) = ((s / 8) as i32, (s % 8) as i32);
        let vz: i8 = if weiss { 1 } else { -1 };
        let at = |r: i32, c: i32| -> i8 { if (0..8).contains(&r) && (0..8).contains(&c) { self.f[(r * 8 + c) as usize] } else { 0 } };
        // Bauern greifen schräg nach vorn an
        let br = if weiss { r - 1 } else { r + 1 };
        if at(br, c - 1) == BAUER * vz || at(br, c + 1) == BAUER * vz {
            return true;
        }
        for (dr, dc) in [(1, 2), (2, 1), (-1, 2), (-2, 1), (1, -2), (2, -1), (-1, -2), (-2, -1)] {
            if at(r + dr, c + dc) == SPRINGER * vz {
                return true;
            }
        }
        for dr in -1..=1 {
            for dc in -1..=1 {
                if (dr, dc) != (0, 0) && at(r + dr, c + dc) == KOENIG * vz {
                    return true;
                }
            }
        }
        for (dr, dc, lang) in [(1, 0, TURM), (-1, 0, TURM), (0, 1, TURM), (0, -1, TURM), (1, 1, LAEUFER), (1, -1, LAEUFER), (-1, 1, LAEUFER), (-1, -1, LAEUFER)] {
            let (mut rr, mut cc) = (r + dr, c + dc);
            while (0..8).contains(&rr) && (0..8).contains(&cc) {
                let p = self.f[(rr * 8 + cc) as usize];
                if p != 0 {
                    if p == lang * vz || p == DAME * vz {
                        return true;
                    }
                    break;
                }
                rr += dr;
                cc += dc;
            }
        }
        false
    }

    pub fn koenig(&self, weiss: bool) -> u8 {
        let k = if weiss { KOENIG } else { -KOENIG };
        self.f.iter().position(|&p| p == k).unwrap_or(0) as u8
    }

    pub fn im_schach(&self) -> bool {
        self.angegriffen(self.koenig(self.weiss), !self.weiss)
    }

    /// Züge ohne Rücksicht auf das eigene Schach.
    fn pseudo(&self, nur_schlaege: bool) -> Vec<Zug> {
        let mut v = Vec::with_capacity(48);
        let vz: i8 = if self.weiss { 1 } else { -1 };
        let eigen = |p: i8| p * vz > 0;
        let feind = |p: i8| p * vz < 0;
        for s in 0..64u8 {
            let p = self.f[s as usize] * vz;
            if p <= 0 {
                continue;
            }
            let (r, c) = ((s / 8) as i32, (s % 8) as i32);
            let hin = |nach: i32, v: &mut Vec<Zug>| v.push(Zug { von: s, nach: nach as u8, umw: 0 });
            match p {
                BAUER => {
                    let vor = if self.weiss { 1 } else { -1 };
                    let r1 = r + vor;
                    let letzte = if self.weiss { 7 } else { 0 };
                    let start = if self.weiss { 1 } else { 6 };
                    let bauer = |nach: i32, v: &mut Vec<Zug>| {
                        if r1 == letzte {
                            for u in [DAME, SPRINGER, TURM, LAEUFER] {
                                v.push(Zug { von: s, nach: nach as u8, umw: u });
                            }
                        } else {
                            v.push(Zug { von: s, nach: nach as u8, umw: 0 });
                        }
                    };
                    if !(0..8).contains(&r1) {
                        continue;
                    }
                    if (!nur_schlaege || r1 == letzte) && self.f[(r1 * 8 + c) as usize] == 0 {
                        bauer(r1 * 8 + c, &mut v);
                        let r2 = r + 2 * vor;
                        if !nur_schlaege && r == start && self.f[(r2 * 8 + c) as usize] == 0 {
                            bauer(r2 * 8 + c, &mut v);
                        }
                    }
                    for dc in [-1, 1] {
                        let cc = c + dc;
                        if !(0..8).contains(&cc) {
                            continue;
                        }
                        let n = r1 * 8 + cc;
                        if feind(self.f[n as usize]) || self.ep == Some(n as u8) {
                            bauer(n, &mut v);
                        }
                    }
                }
                SPRINGER | KOENIG => {
                    let schritte: &[(i32, i32)] = if p == SPRINGER {
                        &[(1, 2), (2, 1), (-1, 2), (-2, 1), (1, -2), (2, -1), (-1, -2), (-2, -1)]
                    } else {
                        &[(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)]
                    };
                    for &(dr, dc) in schritte {
                        let (rr, cc) = (r + dr, c + dc);
                        if (0..8).contains(&rr) && (0..8).contains(&cc) {
                            let q = self.f[(rr * 8 + cc) as usize];
                            if feind(q) || (!nur_schlaege && q == 0) {
                                hin(rr * 8 + cc, &mut v);
                            }
                        }
                    }
                    if p == KOENIG && !nur_schlaege {
                        self.rochaden(s, &mut v);
                    }
                }
                _ => {
                    let richtungen: &[(i32, i32)] = match p {
                        LAEUFER => &[(1, 1), (1, -1), (-1, 1), (-1, -1)],
                        TURM => &[(1, 0), (-1, 0), (0, 1), (0, -1)],
                        _ => &[(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)],
                    };
                    for &(dr, dc) in richtungen {
                        let (mut rr, mut cc) = (r + dr, c + dc);
                        while (0..8).contains(&rr) && (0..8).contains(&cc) {
                            let q = self.f[(rr * 8 + cc) as usize];
                            if eigen(q) {
                                break;
                            }
                            if q != 0 || !nur_schlaege {
                                hin(rr * 8 + cc, &mut v);
                            }
                            if q != 0 {
                                break;
                            }
                            rr += dr;
                            cc += dc;
                        }
                    }
                }
            }
        }
        v
    }

    fn rochaden(&self, s: u8, v: &mut Vec<Zug>) {
        let (grund, kurz, lang) = if self.weiss { (0u8, WK, WD) } else { (56u8, SK, SD) };
        if s != grund + 4 || self.angegriffen(s, !self.weiss) {
            return;
        }
        let leer = |a: u8| self.f[a as usize] == 0;
        let sicher = |a: u8| !self.angegriffen(a, !self.weiss);
        let turm = if self.weiss { TURM } else { -TURM };
        if self.rochade & kurz != 0 && self.f[(grund + 7) as usize] == turm && leer(grund + 5) && leer(grund + 6) && sicher(grund + 5) && sicher(grund + 6) {
            v.push(Zug { von: s, nach: grund + 6, umw: 0 });
        }
        if self.rochade & lang != 0 && self.f[grund as usize] == turm && leer(grund + 1) && leer(grund + 2) && leer(grund + 3) && sicher(grund + 3) && sicher(grund + 2) {
            v.push(Zug { von: s, nach: grund + 2, umw: 0 });
        }
    }

    /// Zug ausführen (ohne Prüfung).
    pub fn ziehen(&self, z: Zug) -> Stellung {
        let mut n = *self;
        let p = n.f[z.von as usize];
        let geschlagen = n.f[z.nach as usize];
        let typ = p.abs();
        n.f[z.von as usize] = 0;
        n.f[z.nach as usize] = if z.umw != 0 { z.umw * p.signum() } else { p };
        if typ == BAUER && Some(z.nach) == self.ep {
            // en passant: geschlagener Bauer steht neben dem Ziel
            let opfer = if self.weiss { z.nach - 8 } else { z.nach + 8 };
            n.f[opfer as usize] = 0;
        }
        n.ep = None;
        if typ == BAUER && (i32::from(z.nach) - i32::from(z.von)).abs() == 16 {
            n.ep = Some((z.von + z.nach) / 2);
        }
        if typ == KOENIG && (i32::from(z.nach) - i32::from(z.von)).abs() == 2 {
            let (t_von, t_nach) = if z.nach > z.von { (z.von + 3, z.von + 1) } else { (z.von - 4, z.von - 1) };
            n.f[t_nach as usize] = n.f[t_von as usize];
            n.f[t_von as usize] = 0;
        }
        // Rochaderechte: König oder Turm gezogen bzw. geschlagen
        for (feld, recht) in [(4u8, WK | WD), (0, WD), (7, WK), (60, SK | SD), (56, SD), (63, SK)] {
            if z.von == feld || z.nach == feld {
                n.rochade &= !recht;
            }
        }
        n.halbzuege = if typ == BAUER || geschlagen != 0 { 0 } else { self.halbzuege.saturating_add(1) };
        if !self.weiss {
            n.zug_nr = n.zug_nr.saturating_add(1);
        }
        n.weiss = !self.weiss;
        n
    }

    /// Alle erlaubten Züge.
    pub fn zuege(&self) -> Vec<Zug> {
        self.pseudo(false)
            .into_iter()
            .filter(|&z| {
                let n = self.ziehen(z);
                !n.angegriffen(n.koenig(self.weiss), !self.weiss)
            })
            .collect()
    }

    fn schlaege(&self) -> Vec<Zug> {
        self.pseudo(true).into_iter().filter(|&z| {
            let n = self.ziehen(z);
            !n.angegriffen(n.koenig(self.weiss), !self.weiss)
        }).collect()
    }

    /// Kein Matt mehr möglich: nur Könige, König und eine Leichtfigur gegen
    /// König, oder nur Läufer (beliebig viele) alle auf Feldern einer Farbe.
    pub fn zu_wenig_material(&self) -> bool {
        let rest: Vec<(usize, i8)> = self.f.iter().enumerate().map(|(i, p)| (i, p.abs())).filter(|&(_, p)| p != 0 && p != KOENIG).collect();
        if rest.is_empty() || (rest.len() == 1 && (rest[0].1 == SPRINGER || rest[0].1 == LAEUFER)) {
            return true;
        }
        let farbe = |i: usize| (i / 8 + i % 8) % 2;
        rest.iter().all(|&(_, p)| p == LAEUFER) && rest.iter().all(|&(i, _)| farbe(i) == farbe(rest[0].0))
    }

    /// Kennwert für die Wiederholung (Figuren, am Zug, Rochade, e.p.).
    pub fn kennung(&self) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        // e.p. zählt nur, wenn der Schlag wirklich möglich ist (FIDE)
        let ep = self.ep.filter(|&e| self.zuege().iter().any(|z| z.nach == e && self.f[z.von as usize].abs() == BAUER));
        for b in self.f.iter().map(|p| *p as u8).chain([u8::from(self.weiss), self.rochade, ep.unwrap_or(99)]) {
            h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
        h
    }
}

/// Anzahl der Blätter nach `tiefe` Halbzügen (Prüfung des Zuggenerators).
pub fn perft(s: &Stellung, tiefe: u32) -> u64 {
    if tiefe == 0 {
        return 1;
    }
    let z = s.zuege();
    if tiefe == 1 {
        return z.len() as u64;
    }
    z.iter().map(|&z| perft(&s.ziehen(z), tiefe - 1)).sum()
}

// --- Bewertung und Suche ---

const WERT: [i32; 7] = [0, 100, 320, 330, 500, 900, 0];

/// Lagewerte aus Sicht von Weiss, Zeile 0 = Reihe 8 (wie man das Brett liest).
#[rustfmt::skip]
const LAGE: [[i8; 64]; 6] = [
    // Bauer
    [ 0,  0,  0,  0,  0,  0,  0,  0,
     50, 50, 50, 50, 50, 50, 50, 50,
     10, 10, 20, 30, 30, 20, 10, 10,
      5,  5, 10, 25, 25, 10,  5,  5,
      0,  0,  0, 20, 20,  0,  0,  0,
      5, -5,-10,  0,  0,-10, -5,  5,
      5, 10, 10,-20,-20, 10, 10,  5,
      0,  0,  0,  0,  0,  0,  0,  0],
    // Springer
    [-50,-40,-30,-30,-30,-30,-40,-50,
     -40,-20,  0,  0,  0,  0,-20,-40,
     -30,  0, 10, 15, 15, 10,  0,-30,
     -30,  5, 15, 20, 20, 15,  5,-30,
     -30,  0, 15, 20, 20, 15,  0,-30,
     -30,  5, 10, 15, 15, 10,  5,-30,
     -40,-20,  0,  5,  5,  0,-20,-40,
     -50,-40,-30,-30,-30,-30,-40,-50],
    // Läufer
    [-20,-10,-10,-10,-10,-10,-10,-20,
     -10,  0,  0,  0,  0,  0,  0,-10,
     -10,  0,  5, 10, 10,  5,  0,-10,
     -10,  5,  5, 10, 10,  5,  5,-10,
     -10,  0, 10, 10, 10, 10,  0,-10,
     -10, 10, 10, 10, 10, 10, 10,-10,
     -10,  5,  0,  0,  0,  0,  5,-10,
     -20,-10,-10,-10,-10,-10,-10,-20],
    // Turm
    [ 0,  0,  0,  0,  0,  0,  0,  0,
      5, 10, 10, 10, 10, 10, 10,  5,
     -5,  0,  0,  0,  0,  0,  0, -5,
     -5,  0,  0,  0,  0,  0,  0, -5,
     -5,  0,  0,  0,  0,  0,  0, -5,
     -5,  0,  0,  0,  0,  0,  0, -5,
     -5,  0,  0,  0,  0,  0,  0, -5,
      0,  0,  0,  5,  5,  0,  0,  0],
    // Dame
    [-20,-10,-10, -5, -5,-10,-10,-20,
     -10,  0,  0,  0,  0,  0,  0,-10,
     -10,  0,  5,  5,  5,  5,  0,-10,
      -5,  0,  5,  5,  5,  5,  0, -5,
       0,  0,  5,  5,  5,  5,  0, -5,
     -10,  5,  5,  5,  5,  5,  0,-10,
     -10,  0,  5,  0,  0,  0,  0,-10,
     -20,-10,-10, -5, -5,-10,-10,-20],
    // König (Mittelspiel: hinten bleiben)
    [-30,-40,-40,-50,-50,-40,-40,-30,
     -30,-40,-40,-50,-50,-40,-40,-30,
     -30,-40,-40,-50,-50,-40,-40,-30,
     -30,-40,-40,-50,-50,-40,-40,-30,
     -20,-30,-30,-40,-40,-30,-30,-20,
     -10,-20,-20,-20,-20,-20,-20,-10,
      20, 20,  0,  0,  0,  0, 20, 20,
      20, 30, 10,  0,  0, 10, 30, 20],
];

/// Bewertung aus Sicht der Seite am Zug.
pub fn bewerten(s: &Stellung) -> i32 {
    let mut w = 0;
    for (i, &p) in s.f.iter().enumerate() {
        if p == 0 {
            continue;
        }
        let typ = p.unsigned_abs() as usize;
        let (r, c) = (i / 8, i % 8);
        // Tabelle: Zeile 0 = Reihe 8 aus Sicht des Besitzers
        let zeile = if p > 0 { 7 - r } else { r };
        let v = WERT[typ] + i32::from(LAGE[typ - 1][zeile * 8 + c]);
        w += if p > 0 { v } else { -v };
    }
    if s.weiss { w } else { -w }
}

fn ordnen(s: &Stellung, z: &mut [Zug]) {
    // MVV-LVA: wertvolles Opfer mit billigem Täter zuerst, dann Umwandlungen
    let rang = |z: &Zug| {
        let opfer = WERT[s.f[z.nach as usize].unsigned_abs() as usize];
        let taeter = WERT[s.f[z.von as usize].unsigned_abs() as usize];
        -(opfer * 10 - taeter / 10 + if z.umw != 0 { WERT[z.umw as usize] } else { 0 })
    };
    // einfügen, ohne Speicher zu holen: das läuft je Knoten einmal
    for i in 1..z.len() {
        let (zug, r) = (z[i], rang(&z[i]));
        let mut j = i;
        while j > 0 && r < rang(&z[j - 1]) {
            z[j] = z[j - 1];
            j -= 1;
        }
        z[j] = zug;
    }
}

/// Höchstens so viele Knoten je Tiefe (am Board einige Sekunden); wird es
/// mehr, gilt das Ergebnis der Tiefe davor.
const MAX_KNOTEN: u32 = 300_000;

fn ruhe(s: &Stellung, mut alpha: i32, beta: i32, abstand: i32, knoten: &mut u32) -> i32 {
    *knoten += 1;
    if *knoten > MAX_KNOTEN {
        return alpha;
    }
    // im Schach: alle Ausweichzüge (kein Stehenbleiben), ohne Zug ist es Matt
    // – sonst sieht die Suche am Horizont kein Matt (Review Z63)
    let mut z = if s.im_schach() {
        let z = s.zuege();
        if z.is_empty() {
            return (-MATT + abstand).max(alpha).min(beta);
        }
        z
    } else {
        let steht = bewerten(s);
        if steht >= beta {
            return beta;
        }
        alpha = alpha.max(steht);
        s.schlaege()
    };
    ordnen(s, &mut z);
    for zug in z {
        let w = -ruhe(&s.ziehen(zug), -beta, -alpha, abstand + 1, knoten);
        if w >= beta {
            return beta;
        }
        alpha = alpha.max(w);
    }
    alpha
}

fn suchen(s: &Stellung, tiefe: u32, mut alpha: i32, beta: i32, abstand: i32, knoten: &mut u32) -> i32 {
    if tiefe == 0 {
        return ruhe(s, alpha, beta, abstand, knoten);
    }
    *knoten += 1;
    if *knoten > MAX_KNOTEN {
        return alpha;
    }
    let mut z = s.zuege();
    if z.is_empty() {
        return if s.im_schach() { -MATT + abstand } else { 0 };
    }
    if s.halbzuege >= 100 || s.zu_wenig_material() {
        return 0;
    }
    ordnen(s, &mut z);
    for zug in z {
        let w = -suchen(&s.ziehen(zug), tiefe - 1, -beta, -alpha, abstand + 1, knoten);
        if w >= beta {
            return beta;
        }
        alpha = alpha.max(w);
    }
    alpha
}

/// Bester Zug für die Seite am Zug (feste Reihenfolge: gleiche Stellung →
/// gleicher Zug).
pub fn bester_zug(s: &Stellung, tiefe: u32) -> Option<Zug> {
    let mut z = s.zuege();
    ordnen(s, &mut z);
    let mut ergebnis = None;
    // Tiefe für Tiefe: reicht die Knotengrenze nicht, gilt die Tiefe davor
    for t in 1..=tiefe.max(1) {
        let mut knoten = 0;
        let mut bester = (i32::MIN, None);
        let mut alpha = -MATT - 1;
        let mut abgebrochen = false;
        for &zug in &z {
            let n = s.ziehen(zug);
            // Matt oder Patt gleich erkennen (auch auf Stufe „Leicht“)
            let w = if n.zuege().is_empty() {
                if n.im_schach() { MATT } else { 0 }
            } else {
                -suchen(&n, t - 1, -MATT - 1, -alpha, 1, &mut knoten)
            };
            // Knotengrenze mitten in diesem Zug: sein Wert taugt nichts
            if knoten > MAX_KNOTEN {
                abgebrochen = true;
                break;
            }
            if w > bester.0 {
                bester = (w, Some(zug));
                alpha = alpha.max(w);
            }
        }
        if abgebrochen {
            // Tiefe davor gilt; schon in Tiefe 1: bester fertig gesuchter
            // Zug, sonst der erste nach der Ordnung (Schläge zuerst)
            if ergebnis.is_none() {
                ergebnis = bester.1.or(z.first().copied());
            }
            break;
        }
        ergebnis = bester.1;
        // bester Zug zuerst: die nächste Tiefe schneidet früher
        if let Some(b) = ergebnis {
            if let Some(i) = z.iter().position(|&m| m == b) {
                z[..=i].rotate_right(1);
            }
        }
    }
    ergebnis
}

// --- Partie ---

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ende {
    Matt,
    Patt,
    Fuenfzig,
    Wiederholung,
    Material,
}

pub struct Partie {
    pub s: Stellung,
    /// Stellungen vor jedem Zug (für „Zurück“ und Wiederholungen).
    pub verlauf: Vec<(Stellung, Zug)>,
    pub ende: Option<Ende>,
}

impl Partie {
    pub fn neu(s: Stellung) -> Partie {
        let mut p = Partie { s, verlauf: Vec::new(), ende: None };
        p.ende = p.ende_pruefen();
        p
    }

    fn ende_pruefen(&self) -> Option<Ende> {
        if self.s.zuege().is_empty() {
            return Some(if self.s.im_schach() { Ende::Matt } else { Ende::Patt });
        }
        if self.s.halbzuege >= 100 {
            return Some(Ende::Fuenfzig);
        }
        if self.s.zu_wenig_material() {
            return Some(Ende::Material);
        }
        let k = self.s.kennung();
        if self.verlauf.iter().filter(|(v, _)| v.kennung() == k).count() >= 2 {
            return Some(Ende::Wiederholung);
        }
        None
    }

    pub fn ziehen(&mut self, z: Zug) -> bool {
        if self.ende.is_some() || !self.s.zuege().contains(&z) {
            return false;
        }
        self.verlauf.push((self.s, z));
        self.s = self.s.ziehen(z);
        self.ende = self.ende_pruefen();
        true
    }

    pub fn zurueck(&mut self) -> bool {
        match self.verlauf.pop() {
            Some((s, _)) => {
                self.s = s;
                self.ende = None;
                true
            }
            None => false,
        }
    }

    pub fn letzter(&self) -> Option<Zug> {
        self.verlauf.last().map(|(_, z)| *z)
    }

    /// Stellung zu Beginn der Partie.
    pub fn anfang(&self) -> Stellung {
        self.verlauf.first().map_or(self.s, |v| v.0)
    }

    /// Züge in Koordinatenschreibweise („e2e4 a7a8n“) zum Speichern.
    pub fn zuege_text(&self) -> String {
        let mut t = String::new();
        for (_, z) in &self.verlauf {
            if !t.is_empty() {
                t.push(' ');
            }
            t.push_str(&feld_name(z.von));
            t.push_str(&feld_name(z.nach));
            if z.umw != 0 {
                t.push(FIGUR_ZEICHEN[z.umw as usize] as char);
            }
        }
        t
    }

    /// Partie aus Anfangsstellung und Zügen nachspielen; `None` bei einem
    /// unerlaubten Zug.
    pub fn nachspielen(anfang: Stellung, zuege: &str) -> Option<Partie> {
        let mut p = Partie::neu(anfang);
        for w in zuege.split_whitespace() {
            let von = feld_lesen(w.get(0..2)?)?;
            let nach = feld_lesen(w.get(2..4)?)?;
            let umw = match w.get(4..) {
                Some("") | None => 0,
                Some(u) => FIGUR_ZEICHEN.iter().position(|&c| u.as_bytes() == [c]).filter(|&i| (2..=5).contains(&i))? as i8,
            };
            if !p.ziehen(Zug { von, nach, umw }) {
                return None;
            }
        }
        Some(p)
    }
}

/// Zug in kurzer Schreibweise („e2-e4“, „Sg1xf3“, „O-O“, „e7-e8D“).
pub fn zug_text(s: &Stellung, z: Zug) -> String {
    let p = s.f[z.von as usize].abs();
    if p == KOENIG && (i32::from(z.nach) - i32::from(z.von)).abs() == 2 {
        return if z.nach > z.von { "O-O".into() } else { "O-O-O".into() };
    }
    let buchstabe = |t: i8| -> &str {
        match t {
            SPRINGER => t_kurz("N", "S"),
            LAEUFER => t_kurz("B", "L"),
            TURM => t_kurz("R", "T"),
            DAME => t_kurz("Q", "D"),
            KOENIG => t_kurz("K", "K"),
            _ => "",
        }
    };
    let schlag = s.f[z.nach as usize] != 0 || (p == BAUER && Some(z.nach) == s.ep);
    let mut t = format!("{}{}{}{}", buchstabe(p), feld_name(z.von), if schlag { "x" } else { "-" }, feld_name(z.nach));
    if z.umw != 0 {
        t.push_str(buchstabe(z.umw));
    }
    let n = s.ziehen(z);
    if n.im_schach() {
        t.push(if n.zuege().is_empty() { '#' } else { '+' });
    }
    t
}

fn t_kurz(en: &'static str, de: &'static str) -> &'static str {
    t(en, de)
}

// --- Oberfläche ---

/// Form einer Figur in einem Feld von 30 × 30: Kreis (x, y, Radius), Strich
/// mit runden Enden (von, nach, halbe Dicke), Vieleck mit runden Ecken.
enum Form {
    Kreis(f32, f32, f32),
    Strich(f32, f32, f32, f32, f32),
    Vieleck(f32, &'static [(f32, f32)]),
}

/// Umriss und Innenlinien.
struct Figurform {
    umriss: &'static [Form],
    linien: &'static [Form],
}

const FUSS: Form = Form::Vieleck(1.0, &[(8.6, 23.4), (21.4, 23.4), (21.4, 25.0), (8.6, 25.0)]);
const FUSS_BREIT: Form = Form::Vieleck(1.0, &[(7.6, 23.4), (22.4, 23.4), (22.4, 25.0), (7.6, 25.0)]);

/// Bauer, Springer, Läufer, Turm, Dame, König.
#[rustfmt::skip]
const FORMEN: [Figurform; 6] = [
    Figurform {
        umriss: &[
            Form::Kreis(15.0, 9.6, 3.7),
            Form::Strich(12.0, 14.2, 18.0, 14.2, 1.0),
            Form::Vieleck(0.6, &[(13.6, 14.0), (16.4, 14.0), (18.6, 22.0), (11.4, 22.0)]),
            Form::Vieleck(1.0, &[(9.4, 23.4), (20.6, 23.4), (20.6, 25.0), (9.4, 25.0)]),
        ],
        linien: &[Form::Strich(11.6, 22.4, 18.4, 22.4, 0.35)],
    },
    Figurform {
        umriss: &[
            Form::Vieleck(0.7, &[
                (10.8, 22.4), (11.2, 19.8), (13.6, 17.0), (14.8, 14.6), (12.4, 15.2), (10.4, 17.2), (8.2, 16.8), (7.4, 14.6), (9.6, 11.2),
                (10.9, 8.2), (11.6, 4.8), (13.8, 6.6), (17.4, 7.2), (20.4, 10.2), (21.6, 14.6), (21.2, 22.4),
            ]),
            FUSS,
        ],
        linien: &[Form::Kreis(12.6, 10.6, 0.95), Form::Strich(17.0, 10.0, 18.7, 13.6, 0.45), Form::Strich(18.7, 13.6, 18.8, 18.2, 0.45), Form::Strich(10.6, 22.4, 21.2, 22.4, 0.35)],
    },
    Figurform {
        umriss: &[
            Form::Kreis(15.0, 5.0, 1.5),
            Form::Vieleck(1.0, &[(15.0, 7.4), (18.0, 10.2), (18.9, 13.2), (17.4, 16.0), (12.6, 16.0), (11.1, 13.2), (12.0, 10.2)]),
            Form::Strich(11.6, 18.2, 18.4, 18.2, 1.0),
            Form::Vieleck(0.6, &[(13.2, 18.0), (16.8, 18.0), (18.8, 22.0), (11.2, 22.0)]),
            FUSS,
        ],
        linien: &[Form::Strich(15.4, 12.6, 17.6, 9.8, 0.5), Form::Strich(10.8, 22.4, 19.2, 22.4, 0.35)],
    },
    Figurform {
        umriss: &[
            Form::Vieleck(0.5, &[
                (8.8, 5.6), (11.2, 5.6), (11.2, 7.8), (13.7, 7.8), (13.7, 5.6), (16.3, 5.6), (16.3, 7.8), (18.8, 7.8), (18.8, 5.6), (21.2, 5.6),
                (21.2, 10.0), (19.4, 11.6), (20.2, 22.0), (9.8, 22.0), (10.6, 11.6), (8.8, 10.0),
            ]),
            FUSS_BREIT,
        ],
        linien: &[Form::Strich(10.8, 11.4, 19.2, 11.4, 0.4), Form::Strich(9.8, 22.4, 20.2, 22.4, 0.35)],
    },
    Figurform {
        umriss: &[
            Form::Kreis(5.8, 8.6, 1.4), Form::Kreis(10.4, 6.0, 1.4), Form::Kreis(15.0, 5.0, 1.5), Form::Kreis(19.6, 6.0, 1.4), Form::Kreis(24.2, 8.6, 1.4),
            Form::Vieleck(0.4, &[
                (6.0, 9.4), (9.8, 14.6), (10.5, 7.4), (13.0, 13.6), (15.0, 6.4), (17.0, 13.6), (19.5, 7.4), (20.2, 14.6), (24.0, 9.4),
                (21.4, 19.0), (20.6, 22.0), (9.4, 22.0), (8.6, 19.0),
            ]),
            FUSS_BREIT,
        ],
        linien: &[Form::Strich(9.2, 19.0, 20.8, 19.0, 0.4), Form::Strich(9.8, 22.4, 20.2, 22.4, 0.35)],
    },
    Figurform {
        umriss: &[
            Form::Strich(15.0, 3.4, 15.0, 8.6, 0.95), Form::Strich(12.9, 5.3, 17.1, 5.3, 0.95),
            Form::Kreis(10.9, 13.6, 4.2), Form::Kreis(19.1, 13.6, 4.2),
            Form::Vieleck(0.6, &[(15.0, 9.2), (17.4, 12.0), (22.6, 15.4), (20.6, 19.0), (20.4, 22.0), (9.6, 22.0), (9.4, 19.0), (7.4, 15.4), (12.6, 12.0)]),
            FUSS_BREIT,
        ],
        linien: &[Form::Strich(9.8, 19.0, 20.2, 19.0, 0.4), Form::Strich(15.0, 12.6, 15.0, 18.4, 0.4), Form::Strich(9.8, 22.4, 20.2, 22.4, 0.35)],
    },
];

/// Abstand von (x, y) zum Rand der Form, innen negativ.
fn abstand(f: &Form, x: f32, y: f32) -> f32 {
    match *f {
        Form::Kreis(cx, cy, r) => ((x - cx) * (x - cx) + (y - cy) * (y - cy)).sqrt() - r,
        Form::Strich(x0, y0, x1, y1, r) => {
            let (dx, dy) = (x1 - x0, y1 - y0);
            let s = (((x - x0) * dx + (y - y0) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
            let (ex, ey) = (x - x0 - s * dx, y - y0 - s * dy);
            (ex * ex + ey * ey).sqrt() - r
        }
        Form::Vieleck(r, p) => {
            let mut naechste = f32::MAX;
            let mut innen = false;
            let (mut bx, mut by) = p[p.len() - 1];
            for &(ax, ay) in p {
                let (ex, ey) = (bx - ax, by - ay);
                let (wx, wy) = (x - ax, y - ay);
                let s = ((wx * ex + wy * ey) / (ex * ex + ey * ey)).clamp(0.0, 1.0);
                let (qx, qy) = (wx - s * ex, wy - s * ey);
                naechste = naechste.min(qx * qx + qy * qy);
                if (ay > y) != (by > y) && x < ax + (y - ay) * ex / ey {
                    innen = !innen;
                }
                (bx, by) = (ax, ay);
            }
            if innen { -naechste.sqrt() - r } else { naechste.sqrt() - r }
        }
    }
}

fn abstand_aller(f: &[Form], x: f32, y: f32) -> f32 {
    f.iter().map(|f| abstand(f, x, y)).fold(f32::MAX, f32::min)
}

/// Figur als vier Lagen Deckung (4 Bit je Gerätepunkt, siehe
/// [`Zeichner::deckung`]): Rand, Füllung, Schatten rechts, Innenlinien. Einmal
/// gerechnet, danach kostet eine Figur nur vier kleine Bilder.
struct Figurbild {
    /// Kantenlänge in Gerätepunkten
    g: i32,
    lagen: [Vec<u8>; 4],
}

/// `g`: Kantenlänge in logischen Punkten.
fn figurbild(typ: i8, g: i32) -> Figurbild {
    figurbild_genau(typ, kern::mass::punkte(g))
}

/// Alle Figuren in Feldgrösse, in der Reihenfolge von [`FORMEN`]; der andere
/// Kern hilft beim Rechnen (Platz belegt nur das Programm selbst).
fn figuren() -> Vec<Figurbild> {
    let alle: Vec<_> = FORMEN.iter().map(|_| kern::schloss::Mutex::new(Figurbild::leer(kern::mass::punkte(zelle())))).collect();
    kern::zuzweit::verteilen(alle.len(), &|i| figur_rechnen(&FORMEN[i], &mut alle[i].lock().unwrap_or_else(|e| e.into_inner())));
    alle.into_iter().map(|b| b.into_inner().unwrap_or_else(|e| e.into_inner())).collect()
}

/// `g`: Kantenlänge in Gerätepunkten.
fn figurbild_genau(typ: i8, g: i32) -> Figurbild {
    let mut b = Figurbild::leer(g);
    figur_rechnen(&FORMEN[typ as usize - 1], &mut b);
    b
}

impl Figurbild {
    fn leer(g: i32) -> Figurbild {
        Figurbild { g, lagen: std::array::from_fn(|_| vec![0; (g as usize).div_ceil(2) * g as usize]) }
    }
}

fn figur_rechnen(form: &Figurform, b: &mut Figurbild) {
    let g = b.g;
    let zb = (g as usize).div_ceil(2);
    let mass = 30.0 / g as f32;
    // Randstärke in Bildpunkten
    let rand = (1.05 / mass).max(1.0);
    // Von einem Punkt zum nächsten ändert sich ein Abstand höchstens um 1: Wo
    // er weit über `hoch` oder unter -0,5 liegt, ist für die nächsten Punkte
    // schon klar, dass sie ganz draussen oder ganz drinnen sind. Den Abstand
    // zu rechnen ist hier fast die ganze Arbeit
    struct Reihe<'a> {
        form: &'a [Form],
        hoch: f32,
        d: f32,
        bis: i32,
    }
    impl Reihe<'_> {
        fn bei(&mut self, x: i32, p: (f32, f32), mass: f32) -> f32 {
            if x >= self.bis {
                self.d = abstand_aller(self.form, p.0, p.1) / mass;
                // (ein Hundertstel Luft für Rundungen)
                self.bis = x + 1 + ((self.d - self.hoch).max(-0.5 - self.d) - 0.01).clamp(0.0, 1000.0) as i32;
            }
            self.d
        }
    }
    let voll = |v: f32| v.clamp(0.0, 1.0);
    for y in 0..g {
        let reihe = |form, hoch| Reihe { form, hoch, d: 0.0, bis: 0 };
        let (mut umriss, mut daneben, mut linien) = (reihe(form.umriss, rand + 0.5), reihe(form.umriss, 0.5), reihe(form.linien, 0.5));
        for x in 0..g {
            let (fx, fy) = ((x as f32 + 0.5) * mass, (y as f32 + 0.5) * mass);
            let d = umriss.bei(x, (fx, fy), mass);
            if d >= rand + 0.5 {
                continue;
            }
            let innen = voll(0.5 - d);
            let (mut schatten, mut linie) = (0.0, 0.0);
            if innen > 0.0 {
                schatten = innen * voll(0.5 + daneben.bei(x, (fx + 2.6, fy), mass));
                linie = innen * voll(0.5 - linien.bei(x, (fx, fy), mass));
            }
            for (l, a) in b.lagen.iter_mut().zip([voll(0.5 - d + rand), innen, schatten, linie]) {
                l[y as usize * zb + x as usize / 2] |= ((a * 15.0 + 0.5) as u8) << (4 * (x & 1));
            }
        }
    }
}

/// Farben der vier Lagen (Elfenbein und Anthrazit – auf hellen und dunklen
/// Feldern gleich gut zu sehen).
const WEISSE: [u32; 4] = [0x4A3B30, 0xFFFDF8, 0xDDD3C4, 0x6A5848];
const SCHWARZE: [u32; 4] = [0x15161A, 0x3C3F48, 0x26282F, 0xB9BCC6];

fn figur_zeichnen(z: &mut Zeichner<'_>, b: &Figurbild, x: i32, y: i32, weiss: bool) {
    figur_in(z, b, x, y, if weiss { WEISSE } else { SCHWARZE });
}

/// Figur neben dem Brett: auf dunklem Glas bekommt Schwarz einen hellen Rand.
fn figur_auf_glas(z: &mut Zeichner<'_>, b: &Figurbild, x: i32, y: i32, weiss: bool) {
    let mut farben = if weiss { WEISSE } else { SCHWARZE };
    if !weiss && ui::farben().dunkel {
        farben[0] = 0xA6AEBE;
    }
    figur_in(z, b, x, y, farben);
}

fn figur_in(z: &mut Zeichner<'_>, b: &Figurbild, x: i32, y: i32, farben: [u32; 4]) {
    z.geraet(|z, l| {
        for (lage, c) in b.lagen.iter().zip(farben) {
            z.deckung(l.x(x), l.y(y), b.g, b.g, lage, zu565(c));
        }
    });
}

/// Holz: helle und dunkle Felder, im dunklen Design gedämpft.
const FELDER: (u32, u32) = (0xE7DBC4, 0xAC8868);
const FELDER_DUNKEL: (u32, u32) = (0xD6C7AD, 0x957457);
/// Gewähltes Feld, Zielpunkte (Tests).
pub const WAHL: u32 = 0x9CC47C;
pub const ZIEL: u32 = 0x4F7A3C;
/// Ton über den Feldern des letzten Zugs, König im Schach.
const LETZTER: u32 = 0xE8C444;
const SCHACH: u32 = 0xD64A42;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lage {
    DuDran,
    ComputerDran,
    Vorbei,
}

struct Zustand {
    p: Partie,
    stufe: usize,
    /// Du spielst Weiss.
    du_weiss: bool,
    /// Die angefangene Partie (und deine Farbe) vor „Neues Spiel“: Sie bleibt
    /// auch gespeichert, bis du in der neuen gezogen hast.
    vorige: Option<(Partie, bool)>,
    wahl: Option<u8>,
    /// Umwandlung: dieser Zug wartet auf die Wahl der Figur.
    umwandlung: Option<Zug>,
    meldung: Option<String>,
    /// Figuren in Feldgrösse, in der Reihenfolge von [`FORMEN`].
    figuren: Vec<Figurbild>,
}

impl Zustand {
    /// Hat der Mensch in dieser Partie schon gezogen?
    fn eigener_zug(&self) -> bool {
        self.p.verlauf.iter().any(|(s, _)| s.weiss == self.du_weiss)
    }

    /// „Zug zurück“ erst mit einem eigenen Zug („KolibriOS“: immer).
    fn zurueck_an(&self) -> bool {
        self.eigener_zug() || self.vorige.is_some() || kern::thema::oldschool()
    }

    fn neue_partie(&mut self, du_weiss: bool) {
        let schade = self.eigener_zug() && self.p.ende.is_none();
        let alt = core::mem::replace(&mut self.p, Partie::neu(Stellung::start()));
        if schade {
            self.vorige = Some((alt, self.du_weiss));
        }
        (self.du_weiss, self.wahl) = (du_weiss, None);
    }

    fn lage(&self) -> Lage {
        if self.p.ende.is_some() {
            Lage::Vorbei
        } else if self.p.s.weiss == self.du_weiss {
            Lage::DuDran
        } else {
            Lage::ComputerDran
        }
    }
}

const TIEFE: [u32; 3] = [1, 2, 3];

fn stufe_name(stufe: usize) -> &'static str {
    match stufe {
        0 => t("Easy", "Leicht"),
        1 => t("Medium", "Mittel"),
        _ => t("Hard", "Schwer"),
    }
}

static ZULETZT: crate::Textmerker = crate::Textmerker::neu();

/// Für Tests: „Zug <n>, <Lage>, <Ende>, <letzter Zug>“.
pub fn zuletzt() -> String {
    ZULETZT.holen()
}

/// Bildschirmlage (Arbeitsbereich) eines Felds; das Brett dreht sich, wenn
/// du Schwarz spielst.
fn feld_lage(s: u8, du_weiss: bool) -> (i32, i32) {
    let (r, c) = ((s / 8) as i32, (s % 8) as i32);
    let (zeile, spalte) = if du_weiss { (7 - r, c) } else { (r, 7 - c) };
    (BX + spalte * zelle(), BY + zeile * zelle())
}

/// Mitte eines Felds im Arbeitsbereich (für Tests), z. B. „e2“.
pub fn feld_mitte(name: &str, du_weiss: bool) -> (i32, i32) {
    let (x, y) = feld_lage(feld_lesen(name).expect("Feld"), du_weiss);
    (x + zelle() / 2, y + zelle() / 2)
}

fn feld_bei(x: i32, y: i32, du_weiss: bool) -> Option<u8> {
    let (spalte, zeile) = ((x - BX).div_euclid(zelle()), (y - BY).div_euclid(zelle()));
    if !(0..8).contains(&spalte) || !(0..8).contains(&zeile) {
        return None;
    }
    let (r, c) = if du_weiss { (7 - zeile, spalte) } else { (zeile, 7 - spalte) };
    Some((r * 8 + c) as u8)
}

fn knopf_lage(id: u32) -> ui::Lage {
    let i = (id - K_NEU) as i32;
    let (x, b) = tafel();
    let w = (b - 8) / 2;
    (x + (i % 2) * (w + 8), BY + 8 * zelle() - (2 - i / 2) * (KH + 8) + 8, w, KH)
}

/// Alle 64 Felder in einem Zug: Grund, Markierung, Zielpunkt, Figur.
fn brett_zeichnen(z: &Zustand) {
    let mut ziele = 0;
    if let Some(w) = z.wahl {
        for m in z.p.s.zuege().iter().filter(|m| m.von == w) {
            ziele |= 1 << m.nach;
        }
    }
    let marken = Marken { letzter: z.p.letzter(), wahl: z.wahl, ziele, schach: z.p.s.im_schach().then(|| z.p.s.koenig(z.p.s.weiss)) };
    let r = brettecke();
    let ende = 8 * zelle() - r;
    sys::malen(|m| {
        // runde Ecken des Bretts: dahinter das Glas
        for (x, y) in [(BX, BY), (BX + ende, BY), (BX, BY + ende), (BX + ende, BY + ende)] {
            ui::z_grund(m, (x, y, r, r));
        }
        for s in 0..64u8 {
            feld_malen(m, z, &marken, s, z.p.s.f[s as usize]);
        }
    });
}

/// Was auf dem Brett hervorgehoben ist.
struct Marken {
    letzter: Option<Zug>,
    wahl: Option<u8>,
    ziele: u64,
    schach: Option<u8>,
}

/// Radius der Brettecken.
fn brettecke() -> i32 {
    if kern::thema::oldschool() { 0 } else { 8 }
}

/// Ein Feld: Grund, Markierung, Zielpunkt, Figur.
fn feld_malen(m: &mut Zeichner<'_>, z: &Zustand, marken: &Marken, s: u8, figur: i8) {
    let (hell, dunkel) = if ui::farben().dunkel { FELDER_DUNKEL } else { FELDER };
    let r = brettecke();
    let g = zelle();
    let (x, y) = feld_lage(s, z.du_weiss);
    let mut grund = if (s / 8 + s % 8) % 2 == 1 { hell } else { dunkel };
    if marken.letzter.is_some_and(|l| l.von == s || l.nach == s) {
        grund = kern::thema::misch(grund, LETZTER, 140);
    }
    if marken.wahl == Some(s) {
        grund = WAHL;
    }
    if marken.schach == Some(s) {
        grund = SCHACH;
    }
    let (links, oben) = (x == BX, y == BY);
    let (rechts, unten) = (x == BX + 7 * g, y == BY + 7 * g);
    let ecke = |an: bool| if an { r } else { 0 };
    m.rund(x, y, g, g, Ecken { ol: ecke(links && oben), or: ecke(rechts && oben), ur: ecke(rechts && unten), ul: ecke(links && unten) }, grund);
    if marken.ziele >> s & 1 != 0 {
        // Zielfeld: Punkt (leer) bzw. Ring um die Figur (Schlag)
        let (cx, cy) = (x + g / 2, y + g / 2);
        if figur == 0 {
            m.scheibe(cx, cy, 10, ZIEL);
        } else {
            m.scheibe(cx, cy, g, ZIEL);
            m.scheibe(cx, cy, g - 6, grund);
        }
    }
    if figur != 0 {
        figur_zeichnen(m, &z.figuren[figur.unsigned_abs() as usize - 1], x, y, figur > 0);
    }
}

/// Z134: Welche Figuren bewegt der Zug `zug` in `s` (von, nach)? Bei der
/// Rochade auch der Turm.
fn bewegte(s: &Stellung, zug: Zug) -> Vec<(u8, u8)> {
    let mut v = vec![(zug.von, zug.nach)];
    if s.f[zug.von as usize].abs() == KOENIG && zug.von.abs_diff(zug.nach) == 2 {
        let reihe = zug.von / 8 * 8;
        v.push(if zug.nach > zug.von { (reihe + 7, zug.nach - 1) } else { (reihe, zug.nach + 1) });
    }
    v
}

/// Z134: Der letzte Zug gleitet an seinen Platz; eine geschlagene Figur
/// bleibt stehen, bis die andere da ist.
fn zug_zeigen(z: &Zustand) {
    let Some(&(alt, zug)) = z.p.verlauf.last() else { return };
    if !crate::bewegt() {
        return;
    }
    let marken = Marken { letzter: Some(zug), wahl: None, ziele: 0, schach: None };
    let wege: Vec<(i8, (i32, i32), (i32, i32))> =
        bewegte(&alt, zug).into_iter().map(|(a, b)| (alt.f[a as usize], feld_lage(a, z.du_weiss), feld_lage(b, z.du_weiss))).collect();
    let mut liegt = alt.f;
    for (a, _) in bewegte(&alt, zug) {
        liegt[a as usize] = 0;
    }
    let (_, a, b) = wege[0];
    let felder = (a.0 - b.0).abs().max((a.1 - b.1).abs()) / zelle();
    let ms = 140 + 20 * felder;
    let g = zelle();
    let mut darunter = ui::Darunter::neu(wege.len(), (g, g), kern::mass::display());
    let mut gleiten = |m: &mut Zeichner<'_>, t: f32| {
        darunter.zurueck(m);
        for &(figur, von, (x, y)) in &wege {
            darunter.malen(m, (x, y, g, g), ui::unterwegs(von, (x, y), t), |m| figur_zeichnen(m, &z.figuren[figur.unsigned_abs() as usize - 1], x, y, figur > 0));
        }
    };
    // zuerst das ganze Brett (Zielpunkte weg), die Figuren noch am alten Platz
    sys::neuzeichnen(3);
    sys::malen(|m| {
        for s in 0..64u8 {
            feld_malen(m, z, &marken, s, liegt[s as usize]);
        }
        gleiten(m, 0.0);
    });
    sys::neuzeichnen(2);
    let t0 = sys::zeit_ns();
    loop {
        sys::warten_bild();
        let t = sys::bild_zeit().saturating_sub(t0) as f32 / (ms as f32 * 1e6);
        if t >= 1.0 {
            return;
        }
        sys::neuzeichnen(3);
        sys::malen(|m| gleiten(m, t * t * (3.0 - 2.0 * t)));
        sys::neuzeichnen(2);
    }
}

/// Reihen und Linien am Rand des Bretts.
fn rand_zeichnen(z: &Zustand) {
    let f = ui::farben();
    let g = zelle();
    sys::malen(|m| {
        for i in 0..8 {
            let reihe = if z.du_weiss { b'8' - i } else { b'1' + i };
            let linie = if z.du_weiss { b'a' + i } else { b'h' - i };
            let i = i32::from(i);
            for (x, y, w, c) in [(2, BY + i * g + g / 2, BX - 4, reihe), (BX + i * g, BY + 8 * g + 7, g, linie)] {
                ui::z_mitte(m, x, y, w, Schrift::Klein, core::str::from_utf8(&[c]).unwrap_or(""), f.text2);
            }
        }
    });
}

/// Stand als Überschrift und Zusatz: (Titel, Zusatz, Farbe des Titels).
fn stand(z: &Zustand) -> (&'static str, &'static str, u32) {
    let f = ui::farben();
    // Rot als Schrift: im dunklen Design heller, sonst schlecht zu lesen
    let rot = if f.dunkel { kern::thema::misch(f.rot, 0xFFFFFF, 80) } else { f.rot };
    let du = if z.du_weiss { t("You play white.", "Du spielst Weiss.") } else { t("You play black.", "Du spielst Schwarz.") };
    if z.umwandlung.is_some() {
        return (t("Promote to", "Umwandeln in"), t("Choose a piece.", "Figur wählen."), f.text);
    }
    match (z.lage(), z.p.ende) {
        (Lage::Vorbei, Some(Ende::Matt)) if z.p.s.weiss != z.du_weiss => (t("You won!", "Du hast gewonnen!"), t("Checkmate.", "Schachmatt."), f.gruen),
        (Lage::Vorbei, Some(Ende::Matt)) => (t("The computer won", "Der Computer gewinnt"), t("Checkmate.", "Schachmatt."), rot),
        (Lage::Vorbei, Some(Ende::Patt)) => (t("Draw", "Remis"), t("Stalemate: no legal move.", "Patt: kein Zug mehr möglich."), f.text),
        (Lage::Vorbei, Some(Ende::Fuenfzig)) => (t("Draw", "Remis"), t("50-move rule.", "50-Züge-Regel."), f.text),
        (Lage::Vorbei, Some(Ende::Wiederholung)) => (t("Draw", "Remis"), t("Position repeated three times.", "Stellung dreimal wiederholt."), f.text),
        (Lage::Vorbei, _) => (t("Draw", "Remis"), t("Not enough material.", "Zu wenig Material."), f.text),
        (Lage::ComputerDran, _) => (t("Computer is thinking …", "Computer denkt nach …"), du, f.text),
        (Lage::DuDran, _) if z.p.s.im_schach() => (t("Check! Your move", "Schach! Du bist dran"), du, rot),
        (Lage::DuDran, _) if z.p.verlauf.is_empty() => (t("Your move", "Du bist dran"), t("Tap a piece.", "Figur antippen."), f.text),
        (Lage::DuDran, _) => (t("Your move", "Du bist dran"), du, f.text),
    }
}

/// Zeilen der Zugliste: Nummer, Zug von Weiss, Zug von Schwarz.
fn zugliste(p: &Partie, zeilen: usize) -> Vec<(String, String, String)> {
    let mut v: Vec<(String, String, String)> = Vec::new();
    let ab = p.verlauf.len().saturating_sub(2 * zeilen);
    for (st, zug) in &p.verlauf[ab..] {
        let text = zug_text(st, *zug);
        if st.weiss {
            v.push((format!("{}.", st.zug_nr), text, String::new()));
        } else if let Some(l) = v.last_mut() {
            l.2 = text;
        } else {
            // Weiss' Zug davor ist abgeschnitten oder nie gespielt
            let davor = p.verlauf[..ab].last().map_or("…".to_string(), |(s, m)| zug_text(s, *m));
            v.push((format!("{}.", st.zug_nr), davor, text));
        }
    }
    let n = v.len().saturating_sub(zeilen);
    v.split_off(n)
}

fn leiste_zeichnen(z: &Zustand) {
    let f = ui::farben();
    let (titel, zusatz, farbe) = stand(z);
    let (liste, zeilen) = liste();
    let (sx, sw) = tafel();
    let zuege = zugliste(&z.p, zeilen);
    let weiss_zuletzt = z.p.verlauf.last().is_some_and(|(s, _)| s.weiss);
    // König der Seite am Zug, am Ende der des Siegers
    let koenig = if z.p.ende == Some(Ende::Matt) { !z.p.s.weiss } else { z.p.s.weiss };
    ui::grund((sx, 0, sw, liste.1 + liste.3));
    sys::malen(|m| {
        figur_auf_glas(m, &z.figuren[KOENIG as usize - 1], sx, 5, koenig);
        ui::z_text(m, sx + 40, 12, sw - 40, Schrift::Titel, titel, farbe);
        match &z.meldung {
            Some(s) => ui::z_text(m, sx + 40, 31, sw - 40, Schrift::Klein, s, f.orange),
            None => ui::z_text(m, sx + 40, 31, sw - 40, Schrift::Klein, zusatz, f.text2),
        };
        if z.umwandlung.is_some() {
            return;
        }
        ui::z_karte(m, f, liste);
        let (x, y, w, h) = liste;
        let zh = (h - 8) / zeilen as i32;
        if zuege.is_empty() {
            ui::z_mitte(m, x + 10, y + h / 2, w - 20, Schrift::Text, t("No moves yet", "Noch keine Züge"), f.text2);
        }
        for (i, (nr, weiss, schwarz)) in zuege.iter().enumerate() {
            let cy = y + 4 + i as i32 * zh + zh / 2 + 1;
            let letzte = i + 1 == zuege.len();
            ui::z_text(m, x + 16, cy, 36, Schrift::Klein, nr, f.text2);
            for (x, s, neu) in [(x + 56, weiss, letzte && weiss_zuletzt), (x + 186, schwarz, letzte && !weiss_zuletzt)] {
                ui::z_text(m, x, cy, 120, if neu { Schrift::TextFett } else { Schrift::Text }, s, if neu { f.text } else { f.text2 });
            }
        }
    });
    ZULETZT.setzen(&format!(
        "Zug {}, {:?}, {:?}, {}",
        z.p.verlauf.len(),
        z.lage(),
        z.p.ende,
        z.p.verlauf.last().map(|(st, zug)| zug_text(st, *zug)).unwrap_or_default()
    ));
}

fn knoepfe_zeichnen(z: &Zustand) {
    let stufe = format!("{}: {}", t("Level", "Stufe"), stufe_name(z.stufe));
    let farbe = if z.du_weiss { t("Play black", "Schwarz spielen") } else { t("Play white", "Weiss spielen") };
    // „Neues Spiel“ erst am Ende hervorheben
    let neu = if z.p.ende.is_some() { Art::Haupt } else { Art::Normal };
    let zurueck = if z.zurueck_an() { Art::Normal } else { Art::Aus };
    for (id, name, art) in [(K_NEU, t("New game", "Neues Spiel"), neu), (K_STUFE, stufe.as_str(), Art::Normal), (K_FARBE, farbe, Art::Normal), (K_ZURUECK, if z.vorige.is_some() { t("Old game", "Altes Spiel") } else { t("Take back", "Zug zurück") }, zurueck)] {
        ui::knopf(id, knopf_lage(id), art, name);
    }
}

/// Kantenlänge der Figuren bei der Umwandlung.
const UMWANDLUNG_G: i32 = 60;

/// Umwandlung: vier Figuren zur Auswahl an der Stelle der Zugliste.
fn umwandlung_zeichnen(z: &Zustand) {
    let f = ui::farben();
    let namen = [t("Queen", "Dame"), t("Rook", "Turm"), t("Bishop", "Läufer"), t("Knight", "Springer")];
    let bilder = UMWANDLUNGEN.map(|u| figurbild(u, UMWANDLUNG_G));
    let ((x, y, b, h), _) = liste();
    let b = (b - 24) / 4;
    let lage = |i: usize| (x + i as i32 * (b + 8), y, b, h);
    sys::malen(|m| {
        for (i, (bild, name)) in bilder.iter().zip(namen).enumerate() {
            let (x, y, w, h) = lage(i);
            ui::z_flaeche(m, f, (x, y, w, h), Art::Normal);
            figur_auf_glas(m, bild, x + (w - UMWANDLUNG_G) / 2, y + 6, z.du_weiss);
            ui::z_mitte(m, x + 4, y + h - 17, w - 8, Schrift::Klein, name, f.text);
        }
    });
    for i in 0..4 {
        ui::ziel(K_UMWANDLUNG + i as u32, lage(i));
    }
}

fn fenster() {
    sys::fenster_fuellend((FX, FY, FW, FH + crate::hoeher(24)), 0xF0F0F0, t("Chess", "Schach"));
}

fn zeichnen(z: &mut Zustand) {
    // der Stil hat gewechselt: andere Feldgrösse
    if z.figuren[0].g != kern::mass::punkte(zelle()) {
        z.figuren = figuren();
    }
    sys::neuzeichnen(1);
    fenster();
    let g = zelle();
    sys::tippfelder(&[kern::fenster::Tippfeld { lage: (BX, BY, g, g), schritt: (g, g), anzahl: (8, 8), rund: 0 }]);
    ui::seite();
    rand_zeichnen(z);
    brett_zeichnen(z);
    leiste_zeichnen(z);
    if z.umwandlung.is_some() {
        umwandlung_zeichnen(z);
    }
    knoepfe_zeichnen(z);
    sys::neuzeichnen(2);
}

/// Nur Brett und Stand neu, die Knöpfe bleiben.
fn stand_zeichnen(z: &Zustand) {
    sys::neuzeichnen(3);
    brett_zeichnen(z);
    leiste_zeichnen(z);
    sys::neuzeichnen(2);
}

/// Board-Testbuild: weder laden noch speichern (die Einstellungen am Board
/// bleiben unberührt).
pub static OHNE_SPEICHERN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn speichern(z: &Zustand) {
    if OHNE_SPEICHERN.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    // (nach „Neues Spiel“ zählt das alte bis zum ersten eigenen Zug, die
    // neue Stufe aber sofort)
    let (p, weiss) = z.vorige.as_ref().map_or((&z.p, z.du_weiss), |(p, w)| (p, *w));
    // Stufe;Farbe;aktuelle Stellung;Anfangsstellung;Züge (Verlauf bleibt
    // für „Zurück“ und Wiederholungen auch nach einem Neustart)
    crate::konfig::schach_setzen(&format!("{};{};{};{};{}", z.stufe, if weiss { "w" } else { "b" }, p.s.fen(), p.anfang().fen(), p.zuege_text()));
}

fn laden() -> Zustand {
    let mut z = Zustand { p: Partie::neu(Stellung::start()), stufe: 1, du_weiss: true, vorige: None, wahl: None, umwandlung: None, meldung: None, figuren: figuren() };
    if let Some(s) = crate::konfig::schach().filter(|_| !OHNE_SPEICHERN.load(std::sync::atomic::Ordering::Relaxed)) {
        let mut t = s.splitn(5, ';');
        if let (Some(st), Some(fa), Some(fen)) = (t.next(), t.next(), t.next()) {
            if let (Ok(st), Some(pos)) = (st.parse::<usize>(), Stellung::aus_fen(fen)) {
                z.stufe = st.min(2);
                z.du_weiss = fa != "b";
                // mit Verlauf, wenn er genau zur gespeicherten Stellung führt
                let mit_verlauf = t
                    .next()
                    .and_then(Stellung::aus_fen)
                    .and_then(|a| Partie::nachspielen(a, t.next().unwrap_or("")))
                    .filter(|p| p.s.fen() == pos.fen());
                z.p = mit_verlauf.unwrap_or_else(|| Partie::neu(pos));
            }
        }
    }
    z
}

/// Feld angetippt; true = ein Zug wurde gemacht.
fn tippen(z: &mut Zustand, feld: u8) -> bool {
    if z.lage() != Lage::DuDran {
        return false;
    }
    if z.umwandlung.take().is_some() {
        // neben die Auswahl getippt: abbrechen
        z.wahl = None;
        return false;
    }
    let p = z.p.s.f[feld as usize];
    let eigen = p != 0 && (p > 0) == z.du_weiss;
    if let Some(von) = z.wahl {
        let passend: Vec<Zug> = z.p.s.zuege().into_iter().filter(|m| m.von == von && m.nach == feld).collect();
        if let Some(&erster) = passend.first() {
            if erster.umw != 0 {
                z.umwandlung = Some(erster);
                return false;
            }
            z.wahl = None;
            return z.p.ziehen(erster);
        }
    }
    z.wahl = if eigen && z.wahl != Some(feld) && z.p.s.zuege().iter().any(|m| m.von == feld) { Some(feld) } else { None };
    false
}

/// Programm „schach“.
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn programm() {
    sys::fenster_voraus(&fenster);
    let mut z = laden();
    sys::maske(0xC000_0027);
    zeichnen(&mut z);
    loop {
        let warten = if z.lage() == Lage::ComputerDran { 10 } else { 100 };
        let mut gezogen = false;
        let konnte_zurueck = (z.zurueck_an(), z.vorige.is_some());
        // schon ganz gezeichnet
        let mut fertig = false;
        match sys::warte_ereignis_max(warten) {
            0 if z.lage() == Lage::ComputerDran => {
                let t0 = sys::zeitzaehler();
                if let Some(zug) = bester_zug(&z.p.s, TIEFE[z.stufe]) {
                    sys::debug_text(&format!("Schach: Computer {} ({} ms)", zug_text(&z.p.s, zug), (sys::zeitzaehler() - t0) * 10));
                    gezogen = z.p.ziehen(zug);
                    zug_zeigen(&z);
                }
            }
            1 => zeichnen(&mut z),
            2 => while sys::taste() & 0xFF != 1 {},
            3 => {
                z.meldung = None;
                let umwandlung = z.umwandlung.take();
                match sys::knopf_id() >> 8 {
                    1 => return,
                    id @ K_UMWANDLUNG..=K_UMWANDLUNG_ENDE => {
                        if let Some(zug) = umwandlung {
                            z.wahl = None;
                            gezogen = z.p.ziehen(Zug { umw: UMWANDLUNGEN[(id - K_UMWANDLUNG) as usize], ..zug });
                        }
                    }
                    K_NEU => {
                        z.neue_partie(z.du_weiss);
                        gezogen = true;
                    }
                    K_STUFE => {
                        z.stufe = (z.stufe + 1) % 3;
                        gezogen = true;
                    }
                    K_FARBE => {
                        // Seite wechseln: neue Partie, der Computer beginnt mit Weiss
                        z.neue_partie(!z.du_weiss);
                        gezogen = true;
                    }
                    K_ZURUECK => {
                        // eigenen Zug samt Antwort zurücknehmen
                        // nur, wenn es einen eigenen Zug gibt (sonst spielte der
                        // Computer seinen ersten Zug gleich wieder)
                        if z.eigener_zug() {
                            while z.p.zurueck() {
                                if z.p.s.weiss == z.du_weiss {
                                    break;
                                }
                            }
                        } else if let Some(v) = z.vorige.take() {
                            (z.p, z.du_weiss) = v;
                        } else {
                            z.meldung = Some(t("Nothing to take back", "Nichts zurückzunehmen").into());
                        }
                        z.wahl = None;
                        gezogen = true;
                    }
                    _ => {}
                }
                if gezogen || umwandlung.is_some() {
                    zeichnen(&mut z);
                    fertig = true;
                }
            }
            6 => {
                let m = sys::maus(3);
                if m & 3 << 8 != 0 {
                    if let Some(f) = sys::druck_lage_holen().and_then(|(px, py)| feld_bei(px, py, z.du_weiss)) {
                        z.meldung = None;
                        let vorher = z.umwandlung;
                        gezogen = tippen(&mut z, f);
                        if gezogen {
                            zug_zeigen(&z);
                        }
                        if z.umwandlung != vorher {
                            zeichnen(&mut z);
                        } else {
                            stand_zeichnen(&z);
                        }
                    }
                }
            }
            _ => {}
        }
        if gezogen {
            if z.eigener_zug() {
                z.vorige = None;
            }
            speichern(&z);
            if (z.p.ende.is_some() || konnte_zurueck != (z.zurueck_an(), z.vorige.is_some())) && !fertig {
                // „Neues Spiel“ wird zum Hauptknopf, „Zug zurück“ geht jetzt
                zeichnen(&mut z);
            } else if !fertig {
                stand_zeichnen(&z);
            }
            sys::debug_text(&format!("Schach: {}", zuletzt()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Übersprungene Abstände ändern nichts: jede Figur bei jedem Massstab wie
    /// Punkt für Punkt gerechnet.
    #[test]
    fn figuren_wie_punkt_fuer_punkt() {
        for g in [30, UMWANDLUNG_G].into_iter().flat_map(|g| [g, (g * 5 + 2) / 4, g * 2]) {
            let mass = 30.0 / g as f32;
            let rand = (1.05 / mass).max(1.0);
            for typ in BAUER..=KOENIG {
                let (form, b) = (&FORMEN[typ as usize - 1], figurbild_genau(typ, g));
                for (y, x) in (0..g).flat_map(|y| (0..g).map(move |x| (y, x))) {
                    let (fx, fy) = ((x as f32 + 0.5) * mass, (y as f32 + 0.5) * mass);
                    let voll = |v: f32| v.clamp(0.0, 1.0);
                    let d = abstand_aller(form.umriss, fx, fy) / mass;
                    let innen = voll(0.5 - d);
                    let soll = [voll(0.5 - d + rand), innen, innen * voll(0.5 + abstand_aller(form.umriss, fx + 2.6, fy) / mass), innen * voll(0.5 - abstand_aller(form.linien, fx, fy) / mass)];
                    let ist = b.lagen.each_ref().map(|l| l[y as usize * (g as usize).div_ceil(2) + x as usize / 2] >> (4 * (x & 1)) & 15);
                    assert_eq!(ist, soll.map(|a| (a * 15.0 + 0.5) as u8), "Figur {typ}, {g} Punkte, ({x}, {y})");
                }
            }
        }
    }

    #[test]
    fn fen_hin_und_zurueck() {
        let s = Stellung::start();
        assert_eq!(s.fen(), START);
        let k = "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1";
        assert_eq!(Stellung::aus_fen(k).unwrap().fen(), k);
        assert!(Stellung::aus_fen("8/8/8 w - - 0 1").is_none());
        assert!(Stellung::aus_fen("rnbqkbnr/pppppppp/9/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1").is_none());
        assert!(Stellung::aus_fen("8/8/8/8/8/8/8/8 w - - 0 1").is_none(), "ohne Könige");
    }

    /// Bekannte Perft-Zahlen (chessprogramming.org/Perft_Results).
    #[test]
    fn perft_zahlen() {
        let s = Stellung::start();
        assert_eq!([1, 2, 3, 4].map(|t| perft(&s, t)), [20, 400, 8_902, 197_281]);
        let kiwi = Stellung::aus_fen("r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1").unwrap();
        assert_eq!([1, 2, 3].map(|t| perft(&kiwi, t)), [48, 2_039, 97_862]);
        let p3 = Stellung::aus_fen("8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1").unwrap();
        assert_eq!([1, 2, 3, 4].map(|t| perft(&p3, t)), [14, 191, 2_812, 43_238]);
        let p5 = Stellung::aus_fen("rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ - 1 8").unwrap();
        assert_eq!([1, 2, 3].map(|t| perft(&p5, t)), [44, 1_486, 62_379]);
    }

    #[test]
    fn matt_patt_remis() {
        // Schäfermatt: Dh5xf7#
        let s = Stellung::aus_fen("r1bqkbnr/pppp1ppp/2n5/4p2Q/2B1P3/8/PPPP1PPP/RNB1K1NR w KQkq - 2 4").unwrap();
        let mut p = Partie::neu(s);
        let zug = Zug { von: feld_lesen("h5").unwrap(), nach: feld_lesen("f7").unwrap(), umw: 0 };
        assert_eq!(zug_text(&p.s, zug), "Qh5xf7#");
        // der Computer findet das Matt auf jeder Stufe
        for t in TIEFE {
            assert_eq!(bester_zug(&p.s, t), Some(zug), "Tiefe {t}");
        }
        assert!(p.ziehen(zug));
        assert_eq!(p.ende, Some(Ende::Matt));
        assert!(!p.ziehen(Zug { von: 52, nach: 44, umw: 0 }), "nach dem Ende kein Zug");
        // Patt
        let patt = Partie::neu(Stellung::aus_fen("7k/5Q2/6K1/8/8/8/8/8 b - - 0 1").unwrap());
        assert_eq!(patt.ende, Some(Ende::Patt));
        assert_eq!(Partie::neu(Stellung::aus_fen("8/8/4k3/8/8/3NK3/8/8 w - - 0 1").unwrap()).ende, Some(Ende::Material));
        assert_eq!(Partie::neu(Stellung::aus_fen("8/8/4k3/8/8/3RK3/8/8 w - - 100 80").unwrap()).ende, Some(Ende::Fuenfzig));
        // Wiederholung: Springer hin und her
        let mut w = Partie::neu(Stellung::start());
        let zuege = ["g1f3", "g8f6", "f3g1", "f6g8"];
        'aussen: for _ in 0..3 {
            for z in zuege {
                let zug = Zug { von: feld_lesen(&z[..2]).unwrap(), nach: feld_lesen(&z[2..]).unwrap(), umw: 0 };
                assert!(w.ziehen(zug), "{z}");
                if w.ende.is_some() {
                    break 'aussen;
                }
            }
        }
        assert_eq!(w.ende, Some(Ende::Wiederholung));
        assert_eq!(w.verlauf.len(), 8);
    }

    fn zug(z: &str) -> Zug {
        Zug { von: feld_lesen(&z[..2]).unwrap(), nach: feld_lesen(&z[2..4]).unwrap(), umw: 0 }
    }

    /// Review Z63: Matt am Horizont, FEN-Prüfung, e.p. in der Wiederholung,
    /// gleichfarbige Läufer, Speichern mit Verlauf.
    /// Z134: Die gezeigten Wege: Danach stehen alle Figuren dort, wo sie
    /// nach dem Zug stehen (Schlag, Rochade beider Seiten).
    #[test]
    fn bewegte_figuren() {
        for (fen, zuege) in [
            ("r3k2r/pppq1ppp/8/3pP3/8/8/PPPQ1PPP/R3K2R w KQkq d6 0 1", ["e1g1", "e1c1", "d2d5", "e5d6"]),
            ("r3k2r/8/8/8/8/8/8/R3K2R b KQkq - 0 1", ["e8g8", "e8c8", "a8a1", "h8h2"]),
        ] {
            let s = Stellung::aus_fen(fen).unwrap();
            for z in zuege {
                let z = zug(z);
                assert!(s.zuege().contains(&z), "{z:?}");
                let (vor, nach) = (s.f, s.ziehen(z).f);
                let w = bewegte(&s, z);
                let mut f = vor;
                for &(a, _) in &w {
                    f[a as usize] = 0;
                }
                for &(a, b) in &w {
                    f[b as usize] = vor[a as usize];
                }
                // en passant: Der geschlagene Bauer steht daneben
                if z == zug("e5d6") {
                    f[feld_lesen("d5").unwrap() as usize] = 0;
                }
                assert_eq!(f, nach, "{z:?}");
            }
        }
    }

    #[test]
    fn regeln_aus_dem_review() {
        // …Txa4 verliert durch Te8#: Stufe Mittel (Tiefe 2) sieht das jetzt
        let s = Stellung::aus_fen("r5k1/5ppp/8/8/Q7/8/5PPP/4R1K1 b - - 0 1").unwrap();
        for t in [2, 3] {
            assert_ne!(bester_zug(&s, t), Some(zug("a8a4")), "Tiefe {t}");
        }
        // kaputte Stellungen werden abgelehnt
        assert!(Stellung::aus_fen("4k3/8/8/8/8/8/8/4R1K1 w - - 0 1").is_none(), "Schwarz im Schach, Weiss am Zug");
        assert!(Stellung::aus_fen("4k2P/8/8/8/8/8/8/4K3 w - - 0 1").is_none(), "Bauer auf Reihe 8");
        assert!(Stellung::aus_fen("4k3/8/8/8/8/8/8/4K3 w - - 0 1\u{170}").is_some());
        assert!(Stellung::aus_fen("4k3/8/8/8/8/8/8/4\u{170}K2 w - - 0 1").is_none(), "kein ASCII");
        // e.p.-Feld ohne passenden Bauern fällt weg, Rochade ohne Turm auch
        let s = Stellung::aus_fen("4k3/8/8/8/8/8/8/4K3 w Kq e6 0 1").unwrap();
        assert_eq!((s.ep, s.rochade), (None, 0));
        assert_eq!(Stellung::aus_fen("4k3/8/8/4p3/8/8/8/4K3 w - e6 0 1").unwrap().ep, Some(feld_lesen("e6").unwrap()));
        // Wiederholung: Stellung nach 1.e4 zählt auch ohne möglichen e.p.-Schlag
        let mut w = Partie::neu(Stellung::start());
        for z in ["e2e4", "b8c6", "g1f3", "c6b8", "f3g1", "b8c6", "g1f3", "c6b8", "f3g1"] {
            assert!(w.ziehen(zug(z)), "{z}");
        }
        assert_eq!(w.ende, Some(Ende::Wiederholung));
        // gleichfarbige Läufer: Remis, verschiedenfarbige nicht
        assert!(Stellung::aus_fen("4k3/8/8/2b5/8/8/3B4/4K3 w - - 0 1").unwrap().zu_wenig_material());
        assert!(!Stellung::aus_fen("4k3/8/8/2b5/8/8/2B5/4K3 w - - 0 1").unwrap().zu_wenig_material());
        // Speichern mit Verlauf: nachspielen, auch Umwandlung
        let mut p = Partie::neu(Stellung::aus_fen("4k3/P7/8/8/8/8/8/4K3 w - - 0 1").unwrap());
        assert!(p.ziehen(Zug { umw: DAME, ..zug("a7a8") }));
        assert!(p.ziehen(zug("e8d7")));
        assert_eq!(p.zuege_text(), "a7a8q e8d7");
        let q = Partie::nachspielen(p.anfang(), &p.zuege_text()).unwrap();
        assert_eq!((q.s.fen(), q.verlauf.len()), (p.s.fen(), 2));
        assert!(Partie::nachspielen(p.anfang(), "a7a8x").is_none());
        assert!(Partie::nachspielen(p.anfang(), "e1e3").is_none());
        assert!(Partie::nachspielen(p.anfang(), "ä").is_none());
    }

    #[test]
    fn sonderzuege() {
        // en passant
        let s = Stellung::aus_fen("4k3/8/8/3pP3/8/8/8/4K3 w - d6 0 1").unwrap();
        let ep = Zug { von: feld_lesen("e5").unwrap(), nach: feld_lesen("d6").unwrap(), umw: 0 };
        assert!(s.zuege().contains(&ep));
        let n = s.ziehen(ep);
        assert_eq!(n.f[feld_lesen("d5").unwrap() as usize], 0, "Bauer geschlagen");
        assert_eq!(zug_text(&s, ep), "e5xd6");
        // Rochade, nicht durch angegriffene Felder
        let r = Stellung::aus_fen("r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1").unwrap();
        let oo = Zug { von: 4, nach: 6, umw: 0 };
        assert!(r.zuege().contains(&oo));
        let n = r.ziehen(oo);
        assert_eq!((n.f[5], n.f[7], n.rochade & (WK | WD)), (TURM, 0, 0));
        assert_eq!(zug_text(&r, oo), "O-O");
        let r2 = Stellung::aus_fen("r3k2r/8/8/8/8/8/5r2/R3K2R w KQkq - 0 1").unwrap();
        assert!(!r2.zuege().contains(&oo), "f1 angegriffen");
        // Umwandlung in alle vier Figuren
        let u = Stellung::aus_fen("8/P3k3/8/8/8/8/8/4K3 w - - 0 1").unwrap();
        let umw: Vec<i8> = u.zuege().iter().filter(|z| z.von == 48).map(|z| z.umw).collect();
        assert_eq!(umw, vec![DAME, SPRINGER, TURM, LAEUFER]);
        assert_eq!(u.ziehen(Zug { von: 48, nach: 56, umw: SPRINGER }).f[56], SPRINGER);
        // Bewertung: Mehrfigur zählt
        assert!(bewerten(&Stellung::aus_fen("4k3/8/8/8/8/8/8/3QK3 w - - 0 1").unwrap()) > 800);
        assert!(bewerten(&Stellung::aus_fen("4k3/8/8/8/8/8/8/3QK3 b - - 0 1").unwrap()) < -800);
    }

    /// Figuren füllen ihr Feld, bleiben darin (der Rand ist leer) und sehen
    /// verschieden aus; in beiden Grössen.
    #[test]
    fn figuren_im_feld() {
        for g in [30, 32, UMWANDLUNG_G] {
            let alle: Vec<Figurbild> = (BAUER..=KOENIG).map(|t| figurbild(t, g)).collect();
            let zb = (g as usize).div_ceil(2);
            for (i, b) in alle.iter().enumerate() {
                let an = |l: usize, x: i32, y: i32| b.lagen[l][y as usize * zb + x as usize / 2] >> (4 * (x & 1)) & 15;
                let n = (0..g * g).filter(|p| an(1, p % g, p / g) > 7).count() as i32;
                assert!((g * g / 8..g * g / 2).contains(&n), "Figur {i} in {g}: {n} Punkte");
                for k in 0..g {
                    assert_eq!(an(0, k, 0) | an(0, k, g - 1) | an(0, 0, k) | an(0, g - 1, k), 0, "Figur {i} stösst an den Rand");
                }
                for l in 1..4 {
                    assert!((0..g * g).all(|p| an(l, p % g, p / g) <= an(0, p % g, p / g)), "Lage {l} ragt über den Rand von Figur {i}");
                }
            }
            assert!((0..6).all(|a| (0..a).all(|b| alle[a].lagen[1] != alle[b].lagen[1])));
            // beim Überspringen leerer Punkte ging keiner verloren
            let mass = 30.0 / g as f32;
            for (form, b) in FORMEN.iter().zip(&alle) {
                for p in 0..g * g {
                    let d = abstand_aller(form.umriss, ((p % g) as f32 + 0.5) * mass, ((p / g) as f32 + 0.5) * mass) / mass;
                    let soll = ((0.5 - d + (1.05 / mass).max(1.0)).clamp(0.0, 1.0) * 15.0 + 0.5) as u8;
                    assert_eq!(b.lagen[0][(p / g) as usize * zb + (p % g) as usize / 2] >> (4 * (p % g & 1)) & 15, soll);
                }
            }
        }
    }

    #[test]
    fn zugliste_in_zeilen() {
        let zuege = "e2e4 e7e5 g1f3 b8c6 f1c4 g8f6 e1g1 f6e4 d2d3";
        let p = Partie::nachspielen(Stellung::start(), zuege).unwrap();
        let l = zugliste(&p, 4);
        assert_eq!(l.iter().map(|z| z.0.as_str()).collect::<Vec<_>>(), ["2.", "3.", "4.", "5."]);
        assert_eq!((l[0].1.as_str(), l[0].2.as_str()), ("Ng1-f3", "Nb8-c6"));
        assert_eq!((l[3].1.as_str(), l[3].2.as_str()), ("d2-d3", ""), "Schwarz ist dran");
        // Partie, die mit Schwarz beginnt
        let s = Stellung::aus_fen("4k3/4p3/8/8/8/8/4P3/4K3 b - - 0 7").unwrap();
        let l = zugliste(&Partie::nachspielen(s, "e7e5 e2e4").unwrap(), 4);
        assert_eq!(l, [("7.".to_string(), "…".to_string(), "e7-e5".to_string()), ("8.".into(), "e2-e4".into(), String::new())]);
        assert!(zugliste(&Partie::neu(Stellung::start()), 4).is_empty());
    }

    #[test]
    fn computer_schlaegt_haengende_dame() {
        // schwarze Dame auf d5 ungedeckt, weisser Springer kann schlagen
        let s = Stellung::aus_fen("4k3/8/8/3q4/8/4N3/8/4K3 w - - 0 1").unwrap();
        let schlag = Zug { von: feld_lesen("e3").unwrap(), nach: feld_lesen("d5").unwrap(), umw: 0 };
        for t in TIEFE {
            assert_eq!(bester_zug(&s, t), Some(schlag), "Tiefe {t}");
        }
    }
}

