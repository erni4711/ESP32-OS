//! Der gewölbte Rand einer Glasfläche: gebrochenes Bild, Schein, dunkle Linie
//! und Lichtkante.
//!
//! Punkt für Punkt gerechnet kostete er am Board über 400 Takte je Punkt und
//! damit 80 % der ganzen Fläche. Bis auf [`Ton::lesbar`] ist aber alles eine
//! gerade Funktion der Farben: Was sich zusammenziehen lässt, steht je
//! Viertelpunkt Abstand von der Kante in [`Stufe`] und [`Licht`]. Je Punkt
//! bleibt:
//!
//! 1. Farbe = weich · `weich` + gebrochen · `eigen` + dessen Grau + `ton`;
//! 2. reicht die Helligkeit für die Schrift nicht: zur Tönung hin (eine Tafel
//!    nach dem Quadrat der Helligkeit statt Wurzel und Teilung);
//! 3. Farbe · `mal` + `dazu`, gerastert.
//!
//! Die geraden Kanten sind Striche mit überall gleichen Zahlen: oben und unten
//! Zeilen, links und rechts Spalten ([`Glasrand::strich`]). Die Ecken gehen
//! Punkt für Punkt, vier Mal nach derselben Tafel ([`Ecke`]).
//!
//! Das Ergebnis ist das der Rechnung Punkt für Punkt (`einzeln.rs`, in den
//! Tests), höchstens eine Stufe der Rasterung daneben.

use super::*;
use crate::grafik::eckendeckung;
use std::sync::OnceLock;

/// So viel ist 1 für die Farben in [`Stufe`], wie in [`Ton`]. In den Knoten
/// der [`Reihen`] sind es 2^14.
const VOLL: i32 = 1 << 28;

/// Punkte in einem Strich
const STRICH: usize = 64;

/// [`hoch17`] für 0 bis 256 Teile, mal 4096.
static LICHT: [u16; 257] = {
    let mut t = [0; 257];
    let mut i = 0;
    while i < t.len() {
        t[i] = (hoch17(i as f32 / 256.0) * 4096.0 + 0.5) as u16;
        i += 1;
    }
    t
};

/// Farbe `c` (mal 16) mit der Sättigung `s` (256stel); voll = 2^14.
#[inline]
fn satt(c: [i32; 3], s: i32) -> [i32; 3] {
    let g = (c[0] * 77 + c[1] * 150 + c[2] * 29) * (256 - s);
    let g = g + (g >> 8);
    c.map(|c| (c * s * 257 + g) >> 14)
}

/// Je Farbe ein Bildpunkt in Sechzehnteln seiner 32 bzw. 64 Stufen, wie aus
/// [`Kulisse::drei_zeilen`].
#[inline(always)]
fn sechzehntel(r: u16, g: u16, b: u16) -> u32 {
    (u32::from(r) & 0xF800) << 4 | (u32::from(g) & 0x07E0) << 20 | (u32::from(b) & 31) << 4
}

/// Schwellen der Rasterung für [`Licht::punkt`] in der Bildschirmzeile `y`.
#[inline(always)]
fn schwellen(y: i32) -> [i32; 4] {
    BAYER[(y & 3) as usize].map(|t| (2 * i32::from(t) + 1) << 16)
}

/// [`Randstufe`] in ganzen Zahlen.
struct Stufe {
    /// Zählt das gebrochene Bild mit?
    gebrochen: bool,
    /// Anteil des weichen Bilds (2^14 = 1)
    weich: i32,
    /// vom gebrochenen je [`sechzehntel`] die Farbe (Rot und Blau, Grün) und
    /// das Grau aus Rot, Grün, Blau
    eigen: (i32, i32),
    grau: [i32; 3],
    ton: [i32; 3],
    /// so viel gilt hier von [`Ton::lesbar`] (256 = alles)
    lesbar: i32,
    /// Versatz je Farbe (2^22 = ein Punkt)
    versatz: [i32; 3],
    /// fester Teil (2^20 = ein 256stel) und Teil mal [`LICHT`] (2^8)
    schein: (i32, i32),
    linie: i32,
    kante: (i32, i32),
}

impl Stufe {
    /// Farbe aus dem weichen Untergrund (`x` = Anteil samt `ton`) und dem
    /// gebrochenen Bild `q`.
    #[inline(always)]
    fn farbe(&self, x: [i32; 3], q: u32) -> [i32; 3] {
        let [r, g, b] = [q >> 11 & 0x1FF, q >> 21, q & 0x1FF].map(|v| v as i32);
        let grau = r * self.grau[0] + g * self.grau[1] + b * self.grau[2];
        [x[0] + r * self.eigen.0 + grau, x[1] + g * self.eigen.1 + grau, x[2] + b * self.eigen.0 + grau]
    }

    #[inline(always)]
    fn untergrund(&self, x: [i32; 3]) -> [i32; 3] {
        core::array::from_fn(|n| x[n] * self.weich + self.ton[n])
    }

    /// Schein, Linie und Kante, wenn das Licht `l` (1024stel) auf den Rand
    /// fällt; von der abgewandten Seite (`l` < 0) zählt es schwächer.
    #[inline(always)]
    fn licht(&self, l: i32, glanz: i32) -> Licht {
        let l = if l > 0 { l } else { l * -184 >> 8 };
        let l = i32::from(LICHT[(l + 2 >> 2).min(256) as usize]);
        let (schein, linie) = (self.schein.0 + self.schein.1 * l >> 20, self.linie * (4096 - l) >> 20);
        Licht::neu(schein, linie, self.kante.0 + self.kante.1 * l >> 20, glanz)
    }
}

/// Glanz, Schein, dunkle Linie und Lichtkante zusammen, je für Rot und Blau
/// (eine Stufe = 2^21) und für Grün (2^20).
struct Licht {
    mal: (i32, i32),
    dazu: (i32, i32),
}

impl Licht {
    /// Alles in 256steln.
    #[inline(always)]
    fn neu(schein: i32, linie: i32, kante: i32, glanz: i32) -> Licht {
        let u = (256 - linie) * (256 - kante);
        // Farbe · p + q, beide 2^16 = 1
        let (p, q) = ((256 - schein) * u >> 8, (schein * u >> 8) + (kante << 8));
        let (p, q) = (p * (256 - glanz) >> 8, q + (p * glanz >> 8));
        Licht { mal: (p * (31 << 9), p * (63 << 8)), dazu: (q * (31 << 5), q * (63 << 4)) }
    }

    #[inline(always)]
    fn auf(&self, [r, g, b]: [i32; 3]) -> [i32; 3] {
        [hoch(r, self.mal.0) + self.dazu.0, hoch(g, self.mal.1) + self.dazu.1, hoch(b, self.mal.0) + self.dazu.0]
    }

    /// Fertiger Punkt, gerastert mit der Schwelle `t`. `raus`: `c` kann unter
    /// 0 oder über 1 sein.
    #[inline(always)]
    fn punkt(&self, (c, raus): ([i32; 3], bool), t: i32) -> u16 {
        let [r, g, b] = self.auf(c);
        let (mut r, mut g, mut b) = (r + t, g + (t >> 1), b + t);
        if raus {
            let weg = |v: i32| v.clamp(0, (1 << 26) - 1);
            (r, g, b) = (weg(r), weg(g), weg(b));
        }
        (r >> 10 & 0xF800 | g >> 15 & 0x07E0 | b >> 21) as u16
    }
}

/// Stelle in einer Ecke, oben links gesehen.
#[derive(Clone, Copy, Default)]
struct Ecke {
    /// Versatz je Farbe nach rechts und nach unten
    v: [(i8, i8); 3],
    /// Licht von links und von oben (1024stel)
    licht: (i16, i16),
    stufe: u8,
    deckung: u8,
}

/// Der weiche Untergrund einer Zeile, Punkt für Punkt.
struct Lauf<'a> {
    knoten: &'a [i16],
    x: [i32; 3],
    d: [i32; 3],
    /// Punkte bis zur nächsten Gruppe
    rest: i32,
    gruppe: i32,
}

impl<'a> Lauf<'a> {
    /// Zeile aus `r` ab dem Bildschirmpunkt `x`.
    fn zeile(r: &'a Reihen, x: i32) -> Self {
        let (ab, gruppe) = (x - Reihen::anfang(r.k, r.ab), 1 << r.k.stufe);
        let mut l = Lauf { knoten: &Acht::flach(&r.mitte)[(ab >> r.k.stufe) as usize * 6..], x: [0; 3], d: [0; 3], rest: 0, gruppe };
        for _ in 0..ab & (gruppe - 1) {
            l.punkt();
        }
        l
    }

    #[inline(always)]
    fn weiter(&mut self) {
        if let Some((k, rest)) = self.knoten.split_first_chunk::<6>() {
            (self.x, self.d) = ([k[0], k[2], k[4]].map(i32::from), [k[1], k[3], k[5]].map(i32::from));
            self.knoten = rest;
        }
        self.rest = self.gruppe;
    }

    #[inline(always)]
    fn punkt(&mut self) -> [i32; 3] {
        if self.rest == 0 {
            self.weiter();
        }
        self.rest -= 1;
        let x = self.x;
        self.x = core::array::from_fn(|n| x[n] + self.d[n]);
        x
    }
}

/// Zwischenspeicher für einen Strich
struct Platz {
    farben: [[i32; 3]; STRICH],
    q: [u32; STRICH],
}

/// Die letzten Zeilen aus [`Kulisse::drei_zeilen`]: Weil sich das gebrochene
/// Bild am Rand zusammenschiebt, braucht der Rand jede mehrmals.
struct Summen {
    /// Bildschirmpunkte, von … bis
    x: (i32, i32),
    zeilen: [Summe; 6],
    zeit: u32,
}

#[derive(Default)]
struct Summe {
    /// Bildschirmzeile, zuletzt gebraucht
    y: i32,
    zuletzt: u32,
    summen: Vec<u32>,
}

impl Summen {
    /// Platz der Bildschirmzeile `y`. (Sie bleibt da, bis fünf andere
    /// gebraucht wurden: Jede Farbe hat ihre eigene.)
    fn zeile(&mut self, k: &Kulisse, y: i32) -> usize {
        self.zeit += 1;
        let da = self.zeilen.iter().position(|z| z.y == y && z.zuletzt > 0);
        let i = da.or_else(|| (0..self.zeilen.len()).min_by_key(|i| self.zeilen[*i].zuletzt)).unwrap_or(0);
        let z = &mut self.zeilen[i];
        if da.is_none() {
            z.y = y;
            z.summen.resize((self.x.1 - self.x.0) as usize, 0);
            k.drei_zeilen(&mut z.summen, (self.x.0, y));
        }
        z.zuletzt = self.zeit;
        i
    }
}

/// Alles, was für einen gewölbten Rand aus `m` über `k` im Voraus feststeht.
pub(super) struct Glasrand<'a> {
    k: &'a Kulisse,
    m: Material,
    /// Punkte bis zum glatten Inneren
    saum: i32,
    stufen: Vec<Stufe>,
    ton: Ton,
    /// Vom gebrochenen Bild genügt ein Punkt je Farbe, und keiner liegt
    /// ausserhalb der Kulisse.
    frei: bool,
    /// Ecken samt Radius (mehr als zwei Grössen hat keine Fläche)
    ecken: [OnceLock<(i32, Vec<Ecke>)>; 2],
}

impl<'a> Glasrand<'a> {
    /// `rand` Punkte Wölbung, `saum` Punkte bis zum glatten Inneren. `l` =
    /// Fläche auf dem Bildschirm; `eckig`: Sie ist ein Kasten, gebrochen wird
    /// nur nach innen.
    #[cfg_attr(target_os = "espidf", optimize(size))]
    pub(super) fn neu(k: &'a Kulisse, m: &Material, (rand, saum): (i32, i32), (x, y, w, h): (i32, i32, i32, i32), eckig: bool) -> Self {
        // ein Sechzehntel einer Stufe des scharfen Bilds
        let (rb, g) = (VOLL as f32 / 496.0, VOLL as f32 / 1008.0);
        let ton = kanaele(m.ton).map(|t| t * 16);
        let fein = |v: f32, mal: f32| (v * mal) as i32;
        let stufen = randstufen(m, rand, saum, k.mass)
            .iter()
            .map(|s| {
                let durch = 256 - s.ton;
                let teil = (s.klar * durch) as f32 / 16_777_216.0;
                let (eigen, grau) = (teil * m.saettigung as f32, teil * (256 - m.saettigung) as f32 / 256.0);
                Stufe {
                    gebrochen: s.klar > 0,
                    weich: (256 - s.klar) * durch >> 2,
                    eigen: (fein(eigen, rb), fein(eigen, g)),
                    grau: [77.0 * rb, 150.0 * g, 29.0 * rb].map(|f| fein(grau, f)),
                    // (257 = 2^28 / 4080 / 256)
                    ton: ton.map(|t| t * s.ton * 257),
                    lesbar: s.ton.min(m.deckung) * 256 / m.deckung.max(1),
                    versatz: [256 - m.farbig, 256, 256 + m.farbig].map(|f| fein(s.versatz, f as f32 * 16_384.0)),
                    schein: (fein(s.schein.0, 268_435_456.0), fein(s.schein.1, 65_536.0)),
                    linie: fein(s.linie, 65_536.0),
                    kante: (fein(s.kante.0, 268_435_456.0), fein(s.kante.1, 65_536.0)),
                }
            })
            .collect();
        let weit = (m.brechung.max(0) * (256 + m.farbig) >> 8) + 2;
        let dazu = if eckig { 0 } else { weit };
        let (bw, bh) = (k.scharf.w as i32, k.scharf.h as i32);
        let drin = x - dazu >= k.x && y - dazu >= k.y && x + w + dazu <= k.x + bw && y + h + dazu <= k.y + bh;
        Glasrand {
            k,
            m: *m,
            saum,
            stufen,
            ton: Ton::neu(m, m.deckung),
            frei: k.stand != 0 && drin && (!eckig || 2 * weit <= w.min(h)),
            ecken: Default::default(),
        }
    }

    /// Ein Strich von höchstens [`STRICH`] Punkten in der Stufe `s`, waagrecht
    /// oder senkrecht. `knoten`: weicher Untergrund, Gruppen wie in
    /// [`Reihen`], der erste Punkt ist der Punkt `ab` der ersten Gruppe; `q` =
    /// gebrochenes Bild, `t` = Schwellen der ersten vier Punkte. (Zwei
    /// Durchgänge: Alles zusammen passt nicht in die Register.)
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn strich(&self, ziel: &mut [u16], s: &Stufe, l: &Licht, (knoten, ab): (&[i16], i32), farben: &mut [[i32; 3]; STRICH], q: &[u32], t: [i32; 4]) {
        let n = ziel.len().min(q.len()).min(STRICH);
        let (mut i, mut ab) = (0, ab);
        for k in knoten.chunks_exact(6) {
            if i >= n {
                break;
            }
            let bis = (i + (1 << self.k.stufe) - ab as usize).min(n);
            let d = [k[1], k[3], k[5]].map(|d| i32::from(d) * s.weich);
            let mut x = s.untergrund([k[0], k[2], k[4]].map(i32::from));
            x = core::array::from_fn(|n| x[n] + d[n] * ab);
            for (c, &q) in farben[i..bis].iter_mut().zip(&q[i..bis]) {
                *c = s.farbe(x, q);
                x = core::array::from_fn(|n| x[n] + d[n]);
            }
            (i, ab) = (bis, 0);
        }
        for (i, (z, &c)) in ziel.iter_mut().zip(&farben[..n]).enumerate() {
            *z = l.punkt(self.ton.lesbar(c, s.lesbar), t[i & 3]);
        }
    }

    /// Gebrochenes Bild für den Bildschirmpunkt (`x`, `y`), je Farbe um `v`
    /// versetzt.
    #[inline(always)]
    fn gebrochen(&self, (x, y): (i32, i32), v: [(i32, i32); 3]) -> u32 {
        let k = self.k;
        if !self.frei {
            return self.fast_scharf((x, y), v);
        }
        let hier = (y - k.y) * k.scharf.w as i32 + x - k.x;
        let p = |n: usize| k.scharf.px[(hier + v[n].1 * k.scharf.w as i32 + v[n].0) as usize];
        sechzehntel(p(0), p(1), p(2))
    }

    /// Ein Punkt vom Bild des Desktops (es hat keine feine Schrift), sonst das
    /// Mittel aus 3 × 3; am Rand der Kulisse gilt der nächste.
    #[inline(never)]
    #[cfg_attr(target_os = "espidf", optimize(size))]
    fn fast_scharf(&self, (x, y): (i32, i32), v: [(i32, i32); 3]) -> u32 {
        let eins = self.k.stand != 0;
        let mut s = 0;
        for i in if eins { 4..5 } else { 0..9 } {
            let (dx, dy) = (i % 3 - 1, i / 3 - 1);
            let p = |n: usize| self.k.geraetepunkt(x + v[n].0 + dx, y + v[n].1 + dy);
            // (Gewichte 1, 2, 1; durch 16, aber ohne die 16 von oben)
            let q = sechzehntel(p(0), p(1), p(2));
            s += if eins { q } else { (q >> 4) << (dx == 0) as i32 + (dy == 0) as i32 };
        }
        s
    }

    /// Stelle mit der Stufe `i`; (`nx`, `ny`) zeigt nach aussen, positiv =
    /// links oben.
    fn stelle(&self, i: usize, (nx, ny): (f32, f32), deckung: u32) -> Ecke {
        let (a, b) = ((nx * 1_073_741_824.0) as i32, (ny * 1_073_741_824.0) as i32);
        let weit = |n: i32, v: i32| ((1 << 19) + hoch(n, v) >> 20).clamp(-127, 127) as i8;
        Ecke { v: self.stufen[i].versatz.map(|v| (weit(a, v), weit(b, v))), licht: ((nx * 563.2) as i16, (ny * 855.04) as i16), stufe: i as u8, deckung: deckung as u8 }
    }

    /// Nummer der Stufe im Abstand `d` von einer geraden Kante.
    fn gerade(&self, d: i32) -> usize {
        ((d * 4 + 2) as usize).min(self.stufen.len() - 1)
    }

    /// Ecke vom Radius `r`, `n` × `n` Punkte zeilenweise. Neben der Rundung
    /// stossen die geraden Kanten auf Gehrung zusammen.
    fn ecke(&self, r: i32, n: i32) -> &[Ecke] {
        let mut da = self.ecken[0].get_or_init(|| (r, self.ecke_rechnen(r, n)));
        if da.0 != r {
            da = self.ecken[1].get_or_init(|| (r, self.ecke_rechnen(r, n)));
        }
        &da.1
    }

    #[inline(never)]
    fn ecke_rechnen(&self, r: i32, n: i32) -> Vec<Ecke> {
        let mut v = vec![Ecke::default(); (n * n) as usize];
        // (an der Diagonale gespiegelt)
        for (dy, dx) in (0..n).flat_map(|dy| (0..=dy).map(move |dx| (dy, dx))) {
            let (i, (nx, ny), deckung) = if dy < r {
                let (ax, ay) = ((r - dx) as f32 - 0.5, (r - dy) as f32 - 0.5);
                let l = (ax * ax + ay * ay).sqrt().max(0.001);
                let k = 1.0 / l;
                ((((r as f32 - l).max(0.0) * 4.0) as usize).min(self.stufen.len() - 1), (ax * k, ay * k), eckendeckung(dx, dy, r))
            } else {
                (self.gerade(dx), (1.0, 0.0), 32)
            };
            if deckung > 0 {
                v[(dy * n + dx) as usize] = self.stelle(i, (nx, ny), deckung);
                v[(dx * n + dy) as usize] = self.stelle(i, (ny, nx), deckung);
            }
        }
        v
    }

    /// Punkt am Bildschirmpunkt `p` in einer Ecke, `seite` = −1, wo sie
    /// rechts bzw. unten liegt. `x` = weicher Untergrund, `t` = Schwelle.
    #[inline(always)]
    fn gewoelbt(&self, x: [i32; 3], p: (i32, i32), e: &Ecke, seite: (i32, i32), glanz: i32, t: i32) -> u16 {
        let s = &self.stufen[usize::from(e.stufe)];
        let l = s.licht(i32::from(e.licht.0) * seite.0 + i32::from(e.licht.1) * seite.1, glanz);
        let q = if s.gebrochen { self.gebrochen(p, e.v.map(|v| (i32::from(v.0) * seite.0, i32::from(v.1) * seite.1))) } else { 0 };
        l.punkt(self.ton.lesbar(s.farbe(s.untergrund(x), q), s.lesbar), t)
    }

    /// Punkt einer Maske am Bildschirmpunkt `p`, `d` Punkte vom Rand; `n`
    /// zeigt nach aussen.
    pub(super) fn maskenpunkt(&self, p: (i32, i32), d: f32, n: impl FnOnce() -> (f32, f32), glanz: i32) -> u16 {
        let ende = self.stufen.len() - 1;
        let (i, n) = if d >= self.saum as f32 - 1.0 { (ende, (0.0, 0.0)) } else { (((d * 4.0) as usize).min(ende), n()) };
        self.gewoelbt(satt(self.k.weich(p.0, p.1), self.m.saettigung), p, &self.stelle(i, (-n.0, -n.1), 32), (1, 1), glanz, schwellen(p.1)[(p.0 & 3) as usize])
    }

    /// Zeile einer Ecke ab dem Bildschirmpunkt `p`, `tafel` = ihre Stellen
    /// von da an (`seite.0` = −1: rückwärts).
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn eckzeile(&self, ziel: &mut [u16], p: (i32, i32), r: &Reihen, tafel: &[Ecke], seite: (i32, i32), glanz: i32, nur_farbe: bool) {
        let t = schwellen(p.1);
        let mut lauf = Lauf::zeile(r, p.0);
        let n = ziel.len();
        for (i, z) in ziel.iter_mut().enumerate() {
            let x = lauf.punkt();
            let e = &tafel[if seite.0 < 0 { n - 1 - i } else { i }];
            if e.deckung != 0 {
                let sx = p.0 + i as i32;
                let c = self.gewoelbt(x, (sx, p.1), e, seite, glanz, t[(sx & 3) as usize]);
                *z = if e.deckung >= 32 || nur_farbe { c } else { mischen565(*z, c, u32::from(e.deckung)) };
            }
        }
    }

    /// Zeile an der oberen oder unteren Kante ab dem Bildschirmpunkt (`x`,
    /// `y`), `v` = Versatz je Farbe. `summen`: Das gebrochene Bild wird über
    /// 3 × 3 Punkte gemittelt.
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn zeile(&self, ziel: &mut [u16], (x, y): (i32, i32), r: &mut Reihen, s: &Stufe, l: &Licht, v: [i32; 3], summen: Option<&mut Summen>, platz: &mut Platz) {
        let stufe = self.k.stufe;
        let ab = x - Reihen::anfang(self.k, r.ab);
        if !s.gebrochen {
            // Ohne gebrochenes Bild genügt es, die Farbe an den Knoten zu
            // rechnen (vor `x` und nach dem letzten Punkt liegt noch einer)
            let (von, bis) = ((ab >> stufe) as usize, ((ab + ziel.len() as i32 - 1) >> stufe) as usize);
            let knoten = &mut Acht::flach_mut(&mut r.mitte)[von * 6..(bis + 2) * 6];
            let farbe = |k: &[i16]| {
                let x = core::array::from_fn(|n| i32::from(k[2 * n]) - (i32::from(k[2 * n + 1]) >> 1));
                let c = l.auf(self.ton.lesbar(s.untergrund(x), s.lesbar).0);
                let weg = |v: i32, voll: i32| v.clamp(0, voll) >> 11;
                [weg(c[0], 31 << 21), weg(c[1], 63 << 20), weg(c[2], 31 << 21) >> 2]
            };
            let mut links = farbe(knoten);
            for i in 0..=bis - von {
                let rechts = farbe(&knoten[(i + 1) * 6..]);
                gruppe(&mut knoten[i * 6..][..6], links, rechts, stufe);
                links = rechts;
            }
            return r.malen(y, x - r.x, ziel);
        }
        // (je Farbe eine andere Zeile, wo weit gebrochen wird)
        let da = summen.map(|s| {
            let z = v.map(|v| s.zeile(self.k, y + v));
            z.map(|z| &s.zeilen[z].summen[(x - s.x.0) as usize..])
        });
        let t = schwellen(y);
        let t = core::array::from_fn(|i| t[(x as usize + i) & 3]);
        let Platz { farben, q } = platz;
        for (i, ziel) in ziel.chunks_mut(STRICH).enumerate() {
            let i = i * STRICH;
            let q = &mut q[..ziel.len()];
            let fertig = match da {
                Some([_, g, _]) if v[0] == v[2] => &g[i..][..ziel.len()],
                Some([r, g, b]) => {
                    for (((q, r), g), b) in q.iter_mut().zip(&r[i..]).zip(&g[i..]).zip(&b[i..]) {
                        *q = r & 0x1F_F800 | g & 0xFFE0_0000 | b & 0x7FF;
                    }
                    &*q
                }
                None => {
                    q.iter_mut().zip(x + i as i32..).for_each(|(q, x)| *q = self.gebrochen((x, y), v.map(|v| (0, v))));
                    &*q
                }
            };
            let knoten = &Acht::flach(&r.mitte)[(ab as usize + i >> stufe) * 6..];
            self.strich(ziel, s, l, (knoten, ab & (1 << stufe) - 1), farben, fertig, t);
        }
    }

    /// Spalte an der linken oder rechten Kante: `ziel` ab dem Bildschirmpunkt
    /// (`x`, `y`), `v` = Versatz je Farbe.
    #[inline(never)]
    fn spalte(&self, ziel: &mut [u16], (x, y): (i32, i32), s: &Stufe, l: &Licht, v: [i32; 3], platz: &mut Platz) {
        let (k, n) = (self.k, ziel.len());
        // weicher Untergrund wie in [`Reihen::knoten`], nur senkrecht
        let halb = 1 << k.stufe >> 1;
        let (u, ab) = (x - k.x + halb, y - k.y + halb);
        let spalte = |i: i32| i.clamp(0, k.w as i32 - 1) as usize;
        let (links, rechts) = (spalte((u >> k.stufe) - 1), spalte(u >> k.stufe));
        let f = 2 * (u & (2 * halb - 1)) + 1;
        let farbe = |j: i32| {
            let j = j.clamp(0, k.h as i32 - 1) as usize;
            let (a, b) = (k.weich_bei(j, links), k.weich_bei(j, rechts));
            satt(core::array::from_fn(|n| a[n] + ((b[n] - a[n]) * f >> k.stufe + 1)), self.m.saettigung)
        };
        let mut knoten = [0; (STRICH / 4 + 1) * 6];
        let erste = ab >> k.stufe;
        let mut a = [0; 3];
        for (i, j) in (erste - 1..=(ab + n as i32 - 1) >> k.stufe).enumerate() {
            let b = farbe(j);
            if i > 0 {
                gruppe(&mut knoten[i * 6 - 6..][..6], a, b, k.stufe);
            }
            a = b;
        }
        let Platz { farben, q } = platz;
        if s.gebrochen {
            if self.frei {
                let [r, g, b] = v.map(|v| (x + v - k.x) as usize);
                for (q, z) in q[..n].iter_mut().zip(k.scharf.px[(y - k.y) as usize * k.scharf.w..].chunks_exact(k.scharf.w)) {
                    *q = sechzehntel(z[r], z[g], z[b]);
                }
            } else {
                q[..n].iter_mut().zip(y..).for_each(|(q, y)| *q = self.fast_scharf((x, y), v.map(|v| (v, 0))));
            }
        } else {
            q.fill(0);
        }
        let t = core::array::from_fn(|i| schwellen(y + i as i32)[(x & 3) as usize]);
        self.strich(ziel, s, l, (&knoten, ab & (2 * halb - 1)), farben, &q[..n], t);
    }

    /// Die Fläche (`x`, `y`, `w`, `h`) samt ihrem Inneren. `nur_farbe`: Ecken
    /// nicht weich mischen.
    #[cfg_attr(target_os = "espidf", optimize(size))]
    pub(super) fn malen(&self, z: &mut Zeichner<'_>, (x, y, w, h): (i32, i32, i32, i32), e: Ecken, lage: (i32, i32), nur_farbe: bool) {
        let sicht = z.sichtbar(x, y, w, h);
        if sicht.leer() || w < 2 || h < 2 {
            return;
        }
        z.beruehrt = z.beruehrt.vereinigung(sicht);
        let (k, m, saum) = (self.k, &self.m, self.saum);
        let (u0, u1) = (sicht.x0 - z.ox - x, sicht.x1 - z.ox - x);
        let (v0, v1) = (sicht.y0 - z.oy - y, sicht.y1 - z.oy - y);
        let (sx, sy) = (x + lage.0, y + lage.1);
        // So weit reichen die Ecken; halbe Breiten
        let e_max = e.max();
        let eck = saum.max(e_max);
        let halb = [w / 2, w - w / 2];
        let breite = z.p.w;
        let platz = |u: i32, v: i32| (y + v + z.oy) as usize * breite + (x + u + z.ox) as usize;
        let teil = |von: i32, bis: i32| (von.clamp(u0, u1), bis.clamp(u0, u1));
        // Untergrund: das Innere, getönt; über die ganze Breite und an den
        // beiden Ecken nur kräftiger
        let ton_innen = toenen(k, m, m.deckung, sy, h);
        let kraeftig = |j: usize| move |i: usize| satt(k.weich_bei(j, i), m.saettigung);
        let mut innen: Option<Reihen> = None;
        let mut ganz: Option<Reihen> = None;
        let mut an_ecke: [Option<Reihen>; 2] = [None, None];
        // Punkte, die gemittelt gebraucht werden
        let ab = if e_max >= saum { e_max } else { 0 };
        let mut summen = Summen { x: ((sx + ab.max(u0)).max(k.x + 1), (sx + (w - ab).min(u1)).min(k.x + k.scharf.w as i32 - 1)), zeilen: Default::default(), zeit: 0 };
        let mut puffer = Platz { farben: [[0; 3]; STRICH], q: [0; STRICH] };
        for v in v0..v1 {
            let (glanz, unten) = (glanz_bei(m, v, h), v >= h / 2);
            let dy = v.min(h - 1 - v);
            // so weit reicht hier das, was zu den Seiten gehört
            let ab = if dy < saum { dy } else { saum }.max(if dy < e_max { e_max } else { 0 });
            if dy < eck {
                let r = if unten { [e.ul, e.ur] } else { [e.ol, e.or] };
                for i in [0, 1] {
                    let rechts = i == 1;
                    let n = ab.min(halb[i]);
                    let (von, bis) = if rechts { teil(w - n, w) } else { teil(0, n) };
                    if von >= bis {
                        continue;
                    }
                    let (a, b) = if rechts { teil(w - eck.min(halb[1]), w) } else { teil(0, eck.min(halb[0])) };
                    let reihen = an_ecke[i].get_or_insert_with(|| Reihen::neu(k, sx + a, b - a));
                    reihen.knoten_aus(sy + v, &kraeftig);
                    let tafel = &self.ecke(r[i], eck)[(dy * eck + if rechts { w - bis } else { von }) as usize..];
                    let seite = (if rechts { -1 } else { 1 }, if unten { -1 } else { 1 });
                    let ziel = &mut z.p.px[platz(von, v)..][..(bis - von) as usize];
                    self.eckzeile(ziel, (sx + von, sy + v), reihen, tafel, seite, glanz, nur_farbe);
                }
            }
            let (von, bis) = teil(ab, w - ab);
            if von >= bis {
                continue;
            }
            let ziel = &mut z.p.px[platz(von, v)..][..(bis - von) as usize];
            if dy >= saum {
                innen.get_or_insert_with(|| Reihen::neu(k, sx + u0, u1 - u0)).zeile_je(sy + v, von - u0, &ton_innen, ziel);
                continue;
            }
            // oben und unten: die Zeile zwischen den Ecken am Stück
            let i = self.gerade(dy);
            let s = &self.stufen[i];
            let kante = self.stelle(i, (0.0, 1.0), 32);
            let seite = if unten { -1 } else { 1 };
            let versatz = kante.v.map(|v| i32::from(v.1) * seite);
            // gemittelt, wo es dafür ringsum Bild gibt
            let mittel = sx + ab > k.x && sx + w - ab < k.x + k.scharf.w as i32 && versatz.iter().all(|d| (1..k.scharf.h as i32 - 1).contains(&(sy + v + d - k.y)));
            let reihen = ganz.get_or_insert_with(|| Reihen::neu(k, sx + u0, u1 - u0 + 8));
            reihen.knoten_aus(sy + v, &kraeftig);
            self.zeile(ziel, (sx + von, sy + v), reihen, s, &s.licht(i32::from(kante.licht.1) * seite, glanz), versatz, mittel.then_some(&mut summen), &mut puffer);
        }
        // links und rechts dazwischen: Spalten, soweit der Glanz gleich bleibt
        let (mut v, bis) = (v0.max(eck), v1.min(h - eck));
        let mut spalte = [0; STRICH];
        while v < bis {
            let glanz = glanz_bei(m, v, h);
            let n = (v..bis.min(v + STRICH as i32)).take_while(|v| glanz_bei(m, *v, h) == glanz).count();
            for (rechts, d) in [false, true].into_iter().flat_map(|r| (0..saum.min(halb[usize::from(r)])).map(move |d| (r, d))) {
                let u = if rechts { w - 1 - d } else { d };
                if u < u0 || u >= u1 {
                    continue;
                }
                let i = self.gerade(d);
                let s = &self.stufen[i];
                let kante = self.stelle(i, (1.0, 0.0), 32);
                let seite = if rechts { -1 } else { 1 };
                self.spalte(&mut spalte[..n], (sx + u, sy + v), s, &s.licht(i32::from(kante.licht.0) * seite, glanz), kante.v.map(|v| i32::from(v.0) * seite), &mut puffer);
                for (zeile, c) in z.p.px[platz(u, v)..].chunks_mut(breite).zip(&spalte[..n]) {
                    zeile[0] = *c;
                }
            }
            v += n as i32;
        }
    }
}
