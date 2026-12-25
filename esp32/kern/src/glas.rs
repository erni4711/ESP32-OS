//! Z81: Liquid Glass – durchscheinendes Material für alles, was über dem
//! Inhalt schwebt (Leiste, Menü, Titel, Widgets, Meldungen).
//!
//! Gerechnet wird beim Zeichnen einer Fläche, nicht in jedem Bild: Die
//! [`Kulisse`] hält, was darunter liegt, einmal scharf und einmal in
//! Viertelgrösse weichgezeichnet. [`flaeche`] setzt daraus das Glas zusammen:
//!
//! 1. weicher Untergrund, etwas kräftiger in der Farbe, dann getönt;
//! 2. am Rand Lichtbrechung: der gewölbte Glasrand zeigt den fast scharfen
//!    Untergrund von weiter innen, Kanten biegen sich dort, Rot etwas
//!    weniger als Blau;
//! 3. Lichtkante, stark oben links und unten rechts, mit innerem Schein und
//!    einer feinen dunklen Linie dahinter;
//! 4. Rasterung (Bayer) auf RGB565, damit weiche Verläufe keine Streifen
//!    zeigen.

use crate::grafik::{Clip, Ecken, Puffer, Zeichenflaeche, Zeichner, eckendeckung, mischen565};
use std::sync::Mutex;

/// Verkleinerung des weichen Bilds.
const V: usize = 4;

/// Schwellen der 4 × 4-Rasterung (0–15).
const BAYER: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

/// Farbe (0–255 je Kanal) gerastert nach RGB565; im Mittel über 4 × 4 Punkte
/// stimmt sie genau.
#[inline]
pub fn raster565(r: i32, g: i32, b: i32, x: i32, y: i32) -> u16 {
    let t = i32::from(BAYER[(y & 3) as usize][(x & 3) as usize]);
    let fuenf = |v: i32| (v.clamp(0, 255) * 31 * 16 + t * 255 + 127) / (255 * 16);
    let sechs = |v: i32| (v.clamp(0, 255) * 63 * 16 + t * 255 + 127) / (255 * 16);
    (fuenf(r).min(31) as u16) << 11 | (sechs(g).min(63) as u16) << 5 | fuenf(b).min(31) as u16
}

fn kanaele(c: u32) -> [i32; 3] {
    [(c >> 16 & 255) as i32, (c >> 8 & 255) as i32, (c & 255) as i32]
}

/// Was unter dem Glas liegt: ein Ausschnitt des Bildschirms ab (`x`, `y`).
pub struct Kulisse {
    pub x: i32,
    pub y: i32,
    scharf: Puffer,
    /// weich, in Viertelgrösse
    w: usize,
    h: usize,
    weich: Vec<[u8; 3]>,
    /// Stand des Desktops (0 = eine andere Kulisse)
    stand: u32,
}

impl Kulisse {
    /// Das scharfe Bild verkleinert auf `w` × `h` (gemittelt; Vorschauen).
    pub fn verkleinert(&self, w: usize, h: usize) -> Puffer {
        let mut aus = Puffer::neu(w, h, 0);
        let q = &self.scharf;
        for (y, zeile) in aus.px.chunks_exact_mut(w.max(1)).enumerate() {
            let (y0, y1) = (y * q.h / h, ((y + 1) * q.h / h).max(y * q.h / h + 1).min(q.h));
            for (x, p) in zeile.iter_mut().enumerate() {
                let (x0, x1) = (x * q.w / w, ((x + 1) * q.w / w).max(x * q.w / w + 1).min(q.w));
                let (mut s, mut n) = ([0u32; 3], 0);
                for yy in y0..y1 {
                    for c in &q.px[yy * q.w + x0..yy * q.w + x1] {
                        let c = crate::grafik::von565(*c);
                        s = [s[0] + (c >> 16 & 255), s[1] + (c >> 8 & 255), s[2] + (c & 255)];
                        n += 1;
                    }
                }
                let m = s.map(|v| (v / n.max(1)) as i32);
                *p = raster565(m[0], m[1], m[2], x as i32, y as i32);
            }
        }
        aus
    }

    /// Weichzeichnen: dreimal Kasten mit Radius `radius` (Bildpunkte), das
    /// kommt einer Glockenkurve sehr nahe. None, wenn der Speicher fehlt.
    pub fn neu(scharf: Puffer, x: i32, y: i32, radius: i32) -> Option<Kulisse> {
        let (w, h) = (scharf.w.div_ceil(V), scharf.h.div_ceil(V));
        if w == 0 || h == 0 {
            return None;
        }
        // Rot und Blau in einem Wort (je 16 Bit), Grün daneben; Werte mal 16
        let mut a: Vec<(u32, u32)> = Vec::new();
        a.try_reserve_exact(w * h).ok()?;
        // Viertelgrösse durch Mitteln
        for j in 0..h {
            let zeilen = &scharf.px[j * V * scharf.w..((j + 1) * V).min(scharf.h) * scharf.w];
            for i in 0..w {
                let (x0, x1) = (i * V, ((i + 1) * V).min(scharf.w));
                // 16 Punkte lassen sich auf einmal zählen: G, R und B haben in
                // `q | q << 16` je genug Platz bis zum nächsten
                let (mut s, mut n) = (0u32, 0u32);
                for z in zeilen.chunks_exact(scharf.w) {
                    for &q in &z[x0..x1] {
                        s += (u32::from(q) | u32::from(q) << 16) & 0x07E0_F81F;
                        n += 1;
                    }
                }
                let (g, r, b) = (s >> 21, s >> 11 & 0x3FF, s & 0x7FF);
                // auf 0–255 gestreckt wie [`von565`], mal 16
                let (r, g, b) = if n == 16 { ((r * 527 + 368) >> 6, (g * 259 + 528) >> 6, (b * 527 + 368) >> 6) } else { ((r * 527 / n + 23) >> 2, (g * 259 / n + 33) >> 2, (b * 527 / n + 23) >> 2) };
                a.push((r << 16 | b, g));
            }
        }
        // (bis 7: die Summen müssen in 16 Bit passen)
        let r = ((radius + V as i32 / 2) / V as i32).clamp(1, 7) as usize;
        let mut zeile = vec![(0u32, 0u32); w.max(h)];
        for _ in 0..3 {
            for j in 0..h {
                kasten(&mut a[j * w..(j + 1) * w], 1, w, r, &mut zeile);
            }
            for i in 0..w {
                kasten(&mut a[i..], w, h, r, &mut zeile);
            }
        }
        let mut weich: Vec<[u8; 3]> = Vec::new();
        weich.try_reserve_exact(w * h).ok()?;
        weich.extend(a.iter().map(|&(rb, g)| [(rb >> 20).min(255) as u8, (g >> 4).min(255) as u8, (rb >> 4 & 0xFFF).min(255) as u8]));
        Some(Kulisse { x, y, scharf, w, h, weich, stand: 0 })
    }

    /// Weiche Farbe am Bildschirmpunkt, zwischen den vier Nachbarn gemittelt
    /// (Ergebnis mal 16).
    #[inline]
    fn weich(&self, x: i32, y: i32) -> [i32; 3] {
        let fein = |v: i32, max: usize| {
            // Mitte des Viertelpunkts i liegt bei 4 i + 1,5
            let p = (v * 2 - 3).clamp(0, (max as i32 - 1) * 8);
            ((p >> 3) as usize, p & 7)
        };
        let ((i, fx), (j, fy)) = (fein(x - self.x, self.w), fein(y - self.y, self.h));
        let (i1, j1) = ((i + 1).min(self.w - 1), (j + 1).min(self.h - 1));
        let (a, b) = (&self.weich[j * self.w + i], &self.weich[j * self.w + i1]);
        let (c, d) = (&self.weich[j1 * self.w + i], &self.weich[j1 * self.w + i1]);
        core::array::from_fn(|k| {
            let o = i32::from(a[k]) * (8 - fx) + i32::from(b[k]) * fx;
            let u = i32::from(c[k]) * (8 - fx) + i32::from(d[k]) * fx;
            (o * (8 - fy) + u * fy) / 4
        })
    }

    /// Eine Bildschirmzeile ab `x`, `n` Punkte lang: weiche Farben der
    /// Viertelspalten, senkrecht schon gemittelt (mal 8).
    fn zeile(&self, x: i32, y: i32, n: i32, aus: &mut Vec<[i32; 3]>) {
        let p = ((y - self.y) * 2 - 3).clamp(0, (self.h as i32 - 1) * 8);
        let (j, fy) = ((p >> 3) as usize, p & 7);
        let j1 = (j + 1).min(self.h - 1);
        let ab = self.spalte(x);
        let bis = (self.spalte(x + n) + 1).min(self.w - 1);
        aus.clear();
        for i in ab..=bis {
            let (o, u) = (&self.weich[j * self.w + i], &self.weich[j1 * self.w + i]);
            aus.push(core::array::from_fn(|k| i32::from(o[k]) * (8 - fy) + i32::from(u[k]) * fy));
        }
    }

    fn spalte(&self, x: i32) -> usize {
        (((x - self.x) * 2 - 3).clamp(0, (self.w as i32 - 1) * 8) >> 3) as usize
    }

    /// Farbe (mal 16) bei `x` aus [`Kulisse::zeile`] ab `x0`.
    #[inline]
    fn in_zeile(&self, spalten: &[[i32; 3]], x0: i32, x: i32) -> [i32; 3] {
        let p = ((x - self.x) * 2 - 3).clamp(0, (self.w as i32 - 1) * 8);
        let i = (p >> 3) as usize - self.spalte(x0);
        let f = p & 7;
        let (a, b) = (&spalten[i], &spalten[(i + 1).min(spalten.len() - 1)]);
        core::array::from_fn(|k| (a[k] * (8 - f) + b[k] * f) / 4)
    }

    /// Fast scharfer Farbwert (Mittel aus 3 × 3), mal 16; `kanal` 0 = Rot.
    #[inline]
    fn fast_scharf(&self, x: i32, y: i32, kanal: usize) -> i32 {
        let (x, y) = (x - self.x, y - self.y);
        let (bw, bh) = (self.scharf.w as i32, self.scharf.h as i32);
        if self.stand != 0 {
            // das Bild des Desktops hat keine feine Schrift: ein Punkt genügt
            // (neun Zugriffe je Farbe machten den Rand teuer)
            let p = i32::from(self.scharf.px[y.clamp(0, bh - 1) as usize * self.scharf.w + x.clamp(0, bw - 1) as usize]);
            return match kanal {
                0 => ((p >> 11) * 527 + 23) >> 2,
                1 => ((p >> 5 & 63) * 259 + 33) >> 2,
                _ => ((p & 31) * 527 + 23) >> 2,
            };
        }
        let mut s = 0;
        for (dy, gy) in [(-1, 1), (0, 2), (1, 1)] {
            let z = (y + dy).clamp(0, bh - 1) as usize * self.scharf.w;
            for (dx, gx) in [(-1, 1), (0, 2), (1, 1)] {
                let p = i32::from(self.scharf.px[z + (x + dx).clamp(0, bw - 1) as usize]);
                s += gx * gy * match kanal {
                    0 => (p >> 11) * 527 + 23 >> 6,
                    1 => (p >> 5 & 63) * 259 + 33 >> 6,
                    _ => (p & 31) * 527 + 23 >> 6,
                };
            }
        }
        s
    }

    /// Scharfer Bildpunkt (am Rand der nächste).
    #[inline]
    pub fn punkt(&self, x: i32, y: i32) -> u16 {
        let i = (x - self.x).clamp(0, self.scharf.w as i32 - 1) as usize;
        let j = (y - self.y).clamp(0, self.scharf.h as i32 - 1) as usize;
        self.scharf.px[j * self.scharf.w + i]
    }

    /// Untergrund unverändert in den Zeichner (Rechteck in Zeichner-
    /// Koordinaten; `lage` = Bildschirmpunkt des Ursprungs).
    pub fn einsetzen(&self, z: &mut Zeichner<'_>, (x, y, w, h): (i32, i32, i32, i32), lage: (i32, i32)) {
        let s = z.sichtbar(x, y, w, h);
        if s.leer() {
            return;
        }
        z.beruehrt = z.beruehrt.vereinigung(s);
        // Bildschirmpunkt der ersten Spalte
        let sx = s.x0 - z.ox + lage.0;
        let n = (s.x1 - s.x0) as usize;
        for yy in s.y0..s.y1 {
            let sy = yy - z.oy + lage.1;
            let ziel = &mut z.p.px[yy as usize * z.p.w + s.x0 as usize..][..n];
            let j = (sy - self.y).clamp(0, self.scharf.h as i32 - 1) as usize;
            let quelle = &self.scharf.px[j * self.scharf.w..][..self.scharf.w];
            match usize::try_from(sx - self.x).ok().and_then(|a| quelle.get(a..a + n)) {
                Some(q) => ziel.copy_from_slice(q),
                None => ziel.iter_mut().zip(sx..).for_each(|(p, x)| *p = self.punkt(x, sy)),
            }
        }
    }

    /// Mittlere Helligkeit (0–255) unter einem Rechteck des Bildschirms.
    pub fn helligkeit(&self, (x, y, w, h): (i32, i32, i32, i32)) -> i32 {
        let (mut s, mut n) = (0, 0);
        for j in 0..4 {
            for i in 0..8 {
                let c = self.weich(x + w * (2 * i + 1) / 16, y + h * (2 * j + 1) / 8);
                s += (c[0] * 299 + c[1] * 587 + c[2] * 114) / 16_000;
                n += 1;
            }
        }
        s / n
    }
}

/// Gleitendes Mittel über `2 r + 1` Punkte einer Zeile oder Spalte
/// (`schritt` = Abstand der Punkte), am Rand mit dem Randpunkt fortgesetzt.
fn kasten(a: &mut [(u32, u32)], schritt: usize, n: usize, r: usize, zeile: &mut [(u32, u32)]) {
    for (z, q) in zeile[..n].iter_mut().zip(a.iter().step_by(schritt)) {
        *z = *q;
    }
    let zeile = &zeile[..n];
    let b = (2 * r + 1) as u32;
    // Teilen durch b als Malnehmen (Summen höchstens 4080 * 15 < 65536)
    let kehr = 65_536 / b + 1;
    let teilen = |v: u32| (v + b / 2) * kehr >> 16;
    // Rot und Blau laufen in einem Wort: Summen passen in 16 Bit, und was
    // dazukommt und weggeht, hebt sich ohne Übertrag auf
    let p = |i: isize| zeile[i.clamp(0, n as isize - 1) as usize];
    let (mut rb, mut g) = (0u32, 0u32);
    for i in -(r as isize)..=r as isize {
        rb += p(i).0;
        g += p(i).1;
    }
    for (i, q) in a.iter_mut().step_by(schritt).take(n).enumerate() {
        *q = (teilen(rb >> 16) << 16 | teilen(rb & 0xFFFF), teilen(g));
        let (neu, alt) = (zeile[(i + r + 1).min(n - 1)], zeile[i.saturating_sub(r)]);
        rb = rb.wrapping_add(neu.0).wrapping_sub(alt.0);
        g = g + neu.1 - alt.1;
    }
}

/// Eigenschaften einer Glasfläche. Anteile in 256steln.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Material {
    /// Tönung und wie stark sie deckt
    pub ton: u32,
    pub deckung: i32,
    /// so viel lässt die Tönung zum Rand hin nach
    pub randklar: i32,
    /// Sättigung des Untergrunds (256 = wie er ist)
    pub saettigung: i32,
    /// Breite des gewölbten Rands und grösster Versatz darin (Punkte)
    pub rand: i32,
    pub brechung: i32,
    /// Anteil des scharfen, gebrochenen Bilds am äussersten Rand
    pub scharf: i32,
    /// Farbzerlegung: Rot weniger, Blau stärker gebrochen
    pub farbig: i32,
    /// Lichtkante mit innerem Schein; Aufhellung der oberen Hälfte
    pub licht: i32,
    pub glanz: i32,
    /// Helligkeit (0–255), die der getönte Grund für die Schrift braucht:
    /// helles Glas wird mindestens, dunkles höchstens so hell. Wo es nicht
    /// reicht, deckt die Tönung mehr, sonst bleibt das Glas klar. 0 = egal
    pub lesbar: i32,
}

/// So hell wie dieses Grau (0–4080) wirkt eine Farbe: aus der Leuchtdichte,
/// nicht aus dem Mittel der Kanäle – kräftiges Rot ist heller, als es dort
/// aussieht.
#[inline]
fn helle(c: &[i32; 3]) -> f32 {
    let q = |v: i32| {
        let v = v.clamp(0, 4080) as f32;
        v * v
    };
    (q(c[0]) * 0.2126 + q(c[1]) * 0.7152 + q(c[2]) * 0.0722).sqrt()
}

/// Kühler Ton in [`lesbar`] (mal 16), im Ganzen so hell wie keiner.
const KUEHL: [i32; 3] = [-8 * 16, 0, 20 * 16];

/// Getönter Grund `s` (mal 16), wo nötig weiter zur Tönung hin
/// ([`Material::lesbar`]); am Rand, wo sie weniger deckt, auch davon weniger.
#[inline]
fn lesbar(s: [i32; 3], ton: &[i32; 3], m: &Material, deckung: i32) -> [i32; 3] {
    if m.lesbar == 0 {
        return s;
    }
    // Meist reicht es. Das zeigen schon ganze Zahlen: So hell wie das Mittel
    // der Kanäle ist eine Farbe mindestens, höchstens so hell wie ihr
    // hellster (genau gerechnet kostete jedes Fenster am Board 13 ms mehr).
    let g = m.lesbar * 16;
    let mittel = (s[0].min(4080) * 54 + s[1].min(4080) * 183 + s[2].min(4080) * 18) / 256;
    if if ton[1] > g { mittel >= g } else { s[0].max(s[1]).max(s[2]) <= g } {
        return s;
    }
    let (l, t, g) = (helle(&s), helle(ton), g as f32);
    // helles Glas (t > g) zu dunkel oder dunkles zu hell? Dann ist t != l
    if !(t > g && l < g || t < g && l > g) {
        return s;
    }
    let a = ((g - l) * 256.0 / (t - l)) as i32 * deckung.min(m.deckung) / m.deckung.max(1);
    // Weiss über Schwarz gäbe mattes Grau: ein Hauch Blau, gleich hell
    let blau = if t > g { KUEHL } else { [0; 3] };
    core::array::from_fn(|n| s[n] + (ton[n] + blau[n] - s[n]) * a / 256)
}

/// Vorgerechnet je Viertelpunkt Abstand von der Kante.
struct Randstufe {
    /// Versatz (Punkte), Anteil des gebrochenen Bilds, Tönung
    versatz: f32,
    klar: i32,
    ton: i32,
    /// Schein: fester Teil und Teil mal Licht, ebenso die Kante; dunkle Linie
    schein: (f32, f32),
    kante: (f32, f32),
    linie: f32,
}

/// Licht kommt von oben links; die Gegenseite schimmert schwächer. `n` zeigt
/// nach aussen.
fn licht_auf((nx, ny): (f32, f32)) -> f32 {
    let l = -(nx * 0.55 + ny * 0.835);
    (if l > 0.0 { l } else { -l * 0.72 }).min(1.0).powf(1.7)
}

/// Rand vorrechnen: `rand` Punkte Wölbung, `saum` Punkte bis zum glatten
/// Inneren, je Punkt vier Stufen.
fn randstufen(m: &Material, rand: i32, saum: i32) -> Vec<Randstufe> {
    (0..=saum * 4)
        .map(|i| {
            let t = i as f32 / 4.0;
            let u = if rand > 0 { (1.0 - t / rand as f32).clamp(0.0, 1.0) } else { 0.0 };
            let weg = (u * 1.15).min(1.0);
            let licht = m.licht as f32 / 256.0;
            let schein = (-t / 3.5).exp() * licht;
            let kante = (1.15 - t).clamp(0.0, 1.0) * licht;
            Randstufe {
                versatz: m.brechung as f32 * (1.0 - (1.0 - u * u).max(0.0).sqrt()),
                klar: (weg * weg * (3.0 - 2.0 * weg) * m.scharf as f32) as i32,
                ton: (m.deckung as f32 * (1.0 - m.randklar as f32 / 256.0 * u * u)) as i32,
                schein: (schein * 0.05, schein * 0.26),
                kante: (kante * 0.20, kante * 0.78),
                linie: (-((t - 2.6) / 1.3) * ((t - 2.6) / 1.3)).exp() * 0.07 * licht,
            }
        })
        .collect()
}

/// Untergrund `c` (mal 16), kräftiger, getönt und hell (dunkel) genug.
#[inline]
fn getoent_roh(c: [i32; 3], ton: &[i32; 3], m: &Material, deckung: i32) -> [i32; 3] {
    let grau = (c[0] * 77 + c[1] * 150 + c[2] * 29) / 256;
    let s = core::array::from_fn(|n| {
        let s = grau + (c[n] - grau) * m.saettigung / 256;
        s + (ton[n] - s) * deckung / 256
    });
    lesbar(s, ton, m, deckung)
}

/// Getönter Untergrund `c` (mal 16) mit Glanz, Ergebnis 0–255.
#[inline]
fn getoent(c: [i32; 3], ton: &[i32; 3], m: &Material, deckung: i32, glanz: i32) -> [i32; 3] {
    getoent_roh(c, ton, m, deckung).map(|s| (s + (4080 - s) * glanz / 256) / 16)
}

/// Knoten für [`weiche_zeile`]: Rot und Blau in einem Wort (je 16 Bit), Grün,
/// 255 = 32768.
#[derive(Clone, Copy)]
struct Knoten {
    rb: u32,
    g: u32,
}

/// `f` = Farbe mal 16 (0–4080).
#[inline]
fn knoten(f: [i32; 3]) -> Knoten {
    let k = f.map(|v| (v as u32 * 2056 + 128) >> 8);
    Knoten { rb: k[0] << 16 | k[2], g: k[1] }
}

/// Zeile aus weichem Untergrund, schon getönt: `knoten` = Farben an den
/// Viertelpunkten ab der Spalte von `x0` ([`Kulisse::zeile`]), `ziel` beginnt
/// beim Bildschirmpunkt (`x`, `y`). Die Tönung ist je Zeile eine gerade
/// Funktion der Farbe – es genügt, sie an den Viertelpunkten zu rechnen und
/// dazwischen zu gehen. Rot und Blau laufen in einem Wort mit: je Punkt rund
/// zwanzig Befehle statt über hundert (der Grund eines Fensters kostete am
/// Board sonst 44 ms).
fn weiche_zeile(ziel: &mut [u16], knoten: &[Knoten], k: &Kulisse, x0: i32, x: i32, y: i32) {
    // Schwellen 0–1023, wie in [`raster565`]
    let bayer = BAYER[(y & 3) as usize].map(|t| u32::from(t) * 64 + 32);
    let ab = k.spalte(x0);
    let ende = (k.w as i32 - 1) * 8;
    #[inline(always)]
    fn punkt(rb: u32, g: u32, t: u32) -> u16 {
        // Farbe 0–1024 mal 31 bzw. 63, plus Schwelle, oberste Bits
        let rb = (rb >> 5 & 0x07FF_07FF) * 31 + (t << 16 | t);
        let g = (g >> 5) * 63 + t;
        (rb >> 15 & 0xF800 | g >> 5 & 0x07E0 | rb >> 10 & 0x1F) as u16
    }
    let mut i = 0;
    while i < ziel.len() {
        let p = ((x + i as i32 - k.x) * 2 - 3).clamp(0, ende);
        let f = p & 7;
        let mut j = (p >> 3) as usize - ab;
        // volle Vierergruppen zwischen zwei Viertelpunkten am Stück
        if f == 1 && p < ende {
            let gruppen = ((ziel.len() - i) / 4).min(knoten.len() - 1 - j);
            let t: [u32; 4] = core::array::from_fn(|d| bayer[(x as usize).wrapping_add(i + d) & 3]);
            for q in ziel[i..i + 4 * gruppen].chunks_exact_mut(4) {
                let (a, b) = (knoten[j], knoten[j + 1]);
                // Achtel des Wegs, je Farbe mit Vorzeichen
                let d = |a: u32, b: u32| (b as i32 - a as i32) >> 3;
                let (dr, db, dg) = (d(a.rb >> 16, b.rb >> 16), d(a.rb & 0xFFFF, b.rb & 0xFFFF), d(a.g, b.g) as u32);
                let drb = ((dr << 16).wrapping_add(db)) as u32;
                let (mut rb, mut g) = (a.rb.wrapping_add(drb), a.g.wrapping_add(dg));
                for (p, t) in q.iter_mut().zip(t) {
                    *p = punkt(rb, g, t);
                    (rb, g) = (rb.wrapping_add(drb.wrapping_mul(2)), g.wrapping_add(dg.wrapping_mul(2)));
                }
                j += 1;
            }
            i += 4 * gruppen;
            if gruppen > 0 {
                continue;
            }
        }
        // Rest: einzeln, gerundet wie oben (sonst hinge ein Punkt davon ab, wo
        // die Zeile beginnt)
        let (a, b) = (knoten[j], knoten[(j + 1).min(knoten.len() - 1)]);
        let m = |a: u32, b: u32| (a as i32 + ((b as i32 - a as i32) >> 3) * f) as u32;
        let rb = m(a.rb >> 16, b.rb >> 16) << 16 | m(a.rb & 0xFFFF, b.rb & 0xFFFF);
        ziel[i] = punkt(rb, m(a.g, b.g), bayer[(x as usize).wrapping_add(i) & 3]);
        i += 1;
    }
}

/// Wie [`getoent`], Ergebnis mal 16 und im Bereich 0–4080.
#[inline]
fn getoent16(c: [i32; 3], ton: &[i32; 3], m: &Material, deckung: i32, glanz: i32) -> [i32; 3] {
    getoent_roh(c, ton, m, deckung).map(|s| (s + (4080 - s) * glanz / 256).clamp(0, 4080))
}

/// [`Randstufe`] für eine Richtung nach aussen, fertig in ganzen Zahlen: an
/// den geraden Kanten gilt sie für die ganze Reihe.
struct Saumstufe {
    /// Versatz des gebrochenen Bilds je Farbe
    v: [(i32, i32); 3],
    klar: i32,
    ton: i32,
    schein: i32,
    linie: i32,
    kante: i32,
}

/// `n` = Richtung nach aussen, `licht` = Licht darauf.
fn saumstufe(m: &Material, s: &Randstufe, n: (f32, f32), licht: f32) -> Saumstufe {
    // je Farbe etwas anders gebrochen
    let v = [256 - m.farbig, 256, 256 + m.farbig].map(|f| {
        let l = s.versatz * f as f32 / 256.0;
        ((0.5 - n.0 * l).floor() as i32, (0.5 - n.1 * l).floor() as i32)
    });
    Saumstufe {
        v,
        klar: s.klar,
        ton: s.ton,
        schein: ((s.schein.0 + s.schein.1 * licht) * 256.0) as i32,
        linie: (s.linie * (1.0 - licht) * 256.0) as i32,
        kante: ((s.kante.0 + s.kante.1 * licht) * 256.0) as i32,
    }
}

/// Punkt im Saum: Tönung, dann Schein, dunkle Linie, Lichtkante. `c` =
/// Untergrund samt gebrochenem Bild (mal 16).
#[inline]
fn saumfarbe(m: &Material, s: &Saumstufe, ton: &[i32; 3], glanz: i32, c: [i32; 3]) -> [i32; 3] {
    getoent(c, ton, m, s.ton, glanz).map(|v| {
        let v = v + (255 - v) * s.schein / 256;
        let v = v - v * s.linie / 256;
        v + (255 - v) * s.kante / 256
    })
}

/// `c` = weicher Untergrund (mal 16), `p` = Bildschirmpunkt.
#[inline]
fn saumpunkt(k: &Kulisse, m: &Material, s: &Saumstufe, ton: &[i32; 3], glanz: i32, mut c: [i32; 3], p: (i32, i32)) -> [i32; 3] {
    if s.klar > 0 {
        // gebrochenes Bild von weiter innen
        for (i, v) in s.v.iter().enumerate() {
            c[i] += (k.fast_scharf(p.0 + v.0, p.1 + v.1, i) - c[i]) * s.klar / 256;
        }
    }
    saumfarbe(m, s, ton, glanz, c)
}

/// Wie [`saumpunkt`] für eine Reihe an der oberen oder unteren Kante. Ohne
/// gebrochenes Bild sind Tönung, Schein, Linie und Lichtkante für die ganze
/// Reihe gleich und gerade Funktionen der Farbe: dann genügt es, sie an den
/// Viertelpunkten zu rechnen ([`weiche_zeile`]). Sonst: Das Mittel aus 3 × 3 Punkten wandert mit, je Punkt und
/// Farbe kommt nur eine Spalte dazu. `ziel` beginnt beim Bildschirmpunkt `p`.
#[allow(clippy::too_many_arguments)]
fn saumzeile(ziel: &mut [u16], k: &Kulisse, m: &Material, s: &Saumstufe, ton: &[i32; 3], glanz: i32, spalten: &[[i32; 3]], reihe: &mut Vec<Knoten>, x0: i32, p: (i32, i32)) {
    if s.klar <= 0 {
        reihe.clear();
        reihe.extend(spalten.iter().map(|c| {
            knoten(getoent16(c.map(|v| v * 2), ton, m, s.ton, glanz).map(|v| {
                let v = v + (4080 - v) * s.schein / 256;
                let v = v - v * s.linie / 256;
                (v + (4080 - v) * s.kante / 256).clamp(0, 4080)
            }))
        }));
        return weiche_zeile(ziel, reihe, k, x0, p.0, p.1);
    }
    let (bw, bh) = (k.scharf.w as i32, k.scharf.h as i32);
    let n = ziel.len() as i32;
    let x = p.0 - k.x;
    // drei Zeilen je Farbe; ragt etwas über das Bild hinaus: Punkt für Punkt
    let innen = s.v.iter().all(|v| v.0 == 0 && (1..bh - 1).contains(&(p.1 + v.1 - k.y))) && x >= 1 && x + n < bw;
    if !innen {
        for (i, px) in ziel.iter_mut().enumerate() {
            let sx = p.0 + i as i32;
            let f = saumpunkt(k, m, s, ton, glanz, k.in_zeile(spalten, x0, sx), (sx, p.1));
            *px = raster565(f[0], f[1], f[2], sx, p.1);
        }
        return;
    }
    let zeilen: [[&[u16]; 3]; 3] = core::array::from_fn(|i| {
        core::array::from_fn(|r| {
            let y = (p.1 + s.v[i].1 - k.y + r as i32 - 1) as usize;
            &k.scharf.px[y * k.scharf.w + x as usize - 1..][..n as usize + 2]
        })
    });
    let kanal = |i: usize, q: u16| match i {
        0 => (i32::from(q >> 11) * 527 + 23) >> 6,
        1 => (i32::from(q >> 5 & 63) * 259 + 33) >> 6,
        _ => (i32::from(q & 31) * 527 + 23) >> 6,
    };
    let spalte = |i: usize, x: usize| kanal(i, zeilen[i][0][x]) + 2 * kanal(i, zeilen[i][1][x]) + kanal(i, zeilen[i][2][x]);
    let mut a: [i32; 3] = core::array::from_fn(|i| spalte(i, 0));
    let mut b: [i32; 3] = core::array::from_fn(|i| spalte(i, 1));
    for (u, px) in ziel.iter_mut().enumerate() {
        let sx = p.0 + u as i32;
        let mut c = k.in_zeile(spalten, x0, sx);
        for i in 0..3 {
            let neu = spalte(i, u + 2);
            c[i] += (a[i] + 2 * b[i] + neu - c[i]) * s.klar / 256;
            (a[i], b[i]) = (b[i], neu);
        }
        let f = saumfarbe(m, s, ton, glanz, c);
        *px = raster565(f[0], f[1], f[2], sx, p.1);
    }
}

/// Glas in Form einer Maske, z. B. einer grossen Ziffer: `form` = Deckung
/// 0–15 je Punkt, zeilenweise, `b` × `h` ab (`x`, `y`).
pub fn maske(z: &mut Zeichner<'_>, (x, y, b, h): (i32, i32, i32, i32), form: &[u8], m: &Material, k: &Kulisse, lage: (i32, i32)) {
    let sicht = z.sichtbar(x, y, b, h);
    if sicht.leer() || form.len() < (b * h) as usize {
        return;
    }
    z.beruehrt = z.beruehrt.vereinigung(sicht);
    let ton = kanaele(m.ton).map(|t| t * 16);
    let saum = m.rand.max(10);
    let stufen = randstufen(m, m.rand, saum);
    // Abstand zum Rand (mal 5): zwei Durchgänge, schräg 7, gerade 5
    let (w, hh) = (b as usize + 2, h as usize + 2);
    let mut d = vec![0u16; w * hh];
    let fern = saum as u16 * 5 + 5;
    for v in 0..h as usize {
        for u in 0..b as usize {
            let i = (v + 1) * w + u + 1;
            if form[v * b as usize + u] > 7 {
                let n = d[i - 1].min(d[i - w]) + 5;
                let s = d[i - w - 1].min(d[i - w + 1]) + 7;
                d[i] = n.min(s).min(fern);
            }
        }
    }
    for v in (0..h as usize).rev() {
        for u in (0..b as usize).rev() {
            let i = (v + 1) * w + u + 1;
            if d[i] > 0 {
                let n = d[i + 1].min(d[i + w]) + 5;
                let s = d[i + w + 1].min(d[i + w - 1]) + 7;
                d[i] = d[i].min(n).min(s);
            }
        }
    }
    let bei = |u: i32, v: i32| f32::from(d[((v + 1).clamp(0, h + 1) * (b + 2) + (u + 1).clamp(0, b + 1)) as usize]);
    for sy in sicht.y0..sicht.y1 {
        let v = sy - z.oy - y;
        let a = (1.0 - v as f32 / (h as f32 * 0.6)).max(0.0);
        let glanz = (a * a * m.glanz as f32) as i32;
        for sx in sicht.x0..sicht.x1 {
            let u = sx - z.ox - x;
            let deckung = u32::from(form[(v * b + u) as usize]);
            if deckung == 0 {
                continue;
            }
            let p = (sx - z.ox + lage.0, sy - z.oy + lage.1);
            let c = k.weich(p.0, p.1);
            let t = (bei(u, v) / 5.0 - 0.5).max(0.0);
            let f = if t >= saum as f32 - 1.0 {
                getoent(c, &ton, m, m.deckung, glanz)
            } else {
                // Richtung nach aussen: dorthin wird der Abstand kleiner
                // (über zwei Punkte gemessen, das glättet die Stufen)
                let gx = bei(u - 2, v) - bei(u + 2, v) + bei(u - 1, v) - bei(u + 1, v);
                let gy = bei(u, v - 2) - bei(u, v + 2) + bei(u, v - 1) - bei(u, v + 1);
                let l = (gx * gx + gy * gy).sqrt();
                let n = if l > 0.5 { (gx / l, gy / l) } else { (0.0, 0.0) };
                let s = &stufen[((t * 4.0) as usize).min(stufen.len() - 1)];
                saumpunkt(k, m, &saumstufe(m, s, n, licht_auf(n)), &ton, glanz, c, p)
            };
            let p = raster565(f[0], f[1], f[2], p.0, p.1);
            let q = &mut z.p.px[sy as usize * z.p.w + sx as usize];
            *q = if deckung >= 15 { p } else { mischen565(*q, p, deckung * 32 / 15) };
        }
    }
}

/// Glas in Form eines Kastens mit runden Ecken. `lage` = Bildschirmpunkt des
/// Zeichner-Ursprungs. Ausserhalb der Ecken bleibt, was da ist.
pub fn flaeche(z: &mut Zeichner<'_>, l: (i32, i32, i32, i32), e: Ecken, m: &Material, k: &Kulisse, lage: (i32, i32)) {
    flaeche_teil(z, l, e, m, k, lage, (0, 0, l.2, l.3));
}

/// Nur den Teil `teil` (Lage in der Fläche) einer Glasfläche – etwa die
/// Titelleiste eines Fensters. Gemerkt wird auch nur er, an eigenem Platz:
/// Karten und Leisten der Programme verdrängen die Fensterrahmen nicht (am
/// Board kostet ein Rahmen 60 ms, gemerkt 4).
pub fn flaeche_teil(z: &mut Zeichner<'_>, l: (i32, i32, i32, i32), e: Ecken, m: &Material, k: &Kulisse, lage: (i32, i32), teil: (i32, i32, i32, i32)) {
    let Some(teil) = teil_im_umriss(l, teil) else { return };
    if !aus_stuecken(z, l, e, m, k, lage, teil) {
        let clip = z.clip;
        z.clip = z.sichtbar(l.0 + teil.0, l.1 + teil.1, teil.2, teil.3);
        flaeche_rechnen(z, l, e, m, k, lage, false);
        z.clip = clip;
    }
}

/// Z95: fertige Glasflächen über dem Hintergrund des Desktops (Taskleiste,
/// Seitenleisten, Karten, Widgets): Ihr gewölbter Rand ist teuer zu rechnen
/// (Seitenleiste der Einstellungen am Board 38 ms), sieht an derselben Stelle
/// aber immer gleich aus.
struct Stueck {
    stand: u32,
    /// Lage auf dem Schirm, und welcher Teil davon
    l: (i32, i32, i32, i32),
    teil: (i32, i32, i32, i32),
    e: Ecken,
    m: Material,
    px: Vec<u16>,
    zuletzt: u32,
}

impl Stueck {
    /// Teil eines Fensterrahmens (sonst eine ganze Fläche)?
    fn rahmen(&self) -> bool {
        self.teil != (0, 0, self.l.2, self.l.3)
    }
}

static STUECKE: Mutex<(u32, Vec<Stueck>)> = Mutex::new((0, Vec::new()));
/// Höchstens so viele Punkte je Stück und zusammen.
const STUECK_PUNKTE: usize = 100_000;
const STUECKE_PUNKTE: usize = 220_000;
/// Fensterrahmen für sich: zwei Grössen, je aktiv und inaktiv (640 × 48 und
/// drei schmale Ränder: 37 000 Punkte).
const RAHMEN_PUNKTE: usize = 150_000;

/// Teile eines Rahmens reichen über den Umriss hinaus: nur, was darin liegt.
fn teil_im_umriss(l: (i32, i32, i32, i32), t: (i32, i32, i32, i32)) -> Option<(i32, i32, i32, i32)> {
    let (x0, y0) = (t.0.max(0), t.1.max(0));
    let teil = (x0, y0, (t.0 + t.2).min(l.2) - x0, (t.1 + t.3).min(l.3) - y0);
    (teil.2 > 0 && teil.3 > 0).then_some(teil)
}

/// Das gemerkte Stück der Fläche `l` (Lage auf dem Schirm), beim ersten Mal
/// gerechnet; `f` bekommt es unter der Sperre. false: geht nicht (kein Platz,
/// nicht ganz auf dem Schirm, anderer Untergrund).
fn mit_stueck(l: (i32, i32, i32, i32), e: Ecken, m: &Material, k: &Kulisse, teil: (i32, i32, i32, i32), f: &mut dyn FnMut(&Stueck)) -> bool {
    let (_, _, w, h) = l;
    let (tx, ty, tw, th) = teil;
    let n = tw.max(0) as usize * th.max(0) as usize;
    let im_schirm = l.0 >= 0 && l.1 >= 0 && l.0 + w <= k.scharf.w as i32 && l.1 + h <= k.scharf.h as i32;
    if k.stand == 0 || w < 2 || h < 2 || n == 0 || n > STUECK_PUNKTE || !im_schirm {
        return false;
    }
    let rahmen = teil != (0, 0, w, h);
    // (gibt `true` zurück, wenn es da war; das jüngste ist das neueste)
    let nehmen = |g: &mut (u32, Vec<Stueck>), f: &mut dyn FnMut(&Stueck)| {
        g.0 = g.0.wrapping_add(1);
        let da = g.1.iter_mut().find(|s| s.l == l && s.teil == teil && s.stand == k.stand && s.e == e && s.m == *m);
        da.map(|s| {
            s.zuletzt = g.0;
            f(s);
        }).is_some()
    };
    let sperren = || STUECKE.lock().unwrap_or_else(|e| e.into_inner());
    crate::kern_abschnitt(|| {
        if nehmen(&mut sperren(), f) {
            return true;
        }
        if !crate::sys::system_platz_fuer(2 * n + 1024, 2 * n + 700 * 1024) {
            return false;
        }
        let mut px = Vec::new();
        if px.try_reserve_exact(n).is_err() {
            return false;
        }
        px.resize(n, 0);
        let mut p = Puffer { w: tw as usize, h: th as usize, px };
        let mut zp = Zeichner::neu(&mut p);
        (zp.ox, zp.oy) = (-tx, -ty);
        // ohne Sperre rechnen: niemand wartet darauf
        flaeche_rechnen(&mut zp, (0, 0, w, h), e, m, k, (l.0, l.1), true);
        let mut g = sperren();
        // (kam jemand zuvor, gilt seines)
        if nehmen(&mut g, f) {
            return true;
        }
        let (zaehler, v) = &mut *g;
        // Platz schaffen: veraltete zuerst, dann das am längsten
        // nicht gebrauchte derselben Art
        v.retain(|s| s.stand == k.stand);
        let grenze = if rahmen { RAHMEN_PUNKTE } else { STUECKE_PUNKTE };
        while v.iter().filter(|s| s.rahmen() == rahmen).map(|s| s.px.len()).sum::<usize>() + n > grenze {
            let art = v.iter().enumerate().filter(|(_, s)| s.rahmen() == rahmen);
            // (der Rahmen über die ganze Breite geht zuletzt: ihn brauchen die
            // meisten Programme, und er kostet am meisten)
            let voll = |s: &Stueck| s.rahmen() && s.l.2 + 8 >= k.scharf.w as i32;
            let Some(alt) = art.max_by_key(|(_, s)| (!voll(s), zaehler.wrapping_sub(s.zuletzt))).map(|(i, _)| i) else { break };
            v.swap_remove(alt);
        }
        let neu = Stueck { stand: k.stand, l, teil, e, m: *m, px: p.px, zuletzt: *zaehler };
        f(&neu);
        v.push(neu);
        true
    })
}

/// Stück vorrechnen, ohne es zu zeichnen; `true`, wenn es jetzt da ist.
pub(crate) fn stueck_bereiten(l: (i32, i32, i32, i32), e: Ecken, m: &Material, k: &Kulisse, teil: (i32, i32, i32, i32)) -> bool {
    teil_im_umriss(l, teil).is_none_or(|teil| mit_stueck(l, e, m, k, teil, &mut |_| ()))
}

/// Fläche aus dem Speicher setzen (beim ersten Mal hineinrechnen); false:
/// selbst rechnen.
fn aus_stuecken(z: &mut Zeichner<'_>, (x, y, w, h): (i32, i32, i32, i32), e: Ecken, m: &Material, k: &Kulisse, lage: (i32, i32), teil: (i32, i32, i32, i32)) -> bool {
    let (tx, ty, tw, th) = teil;
    let sicht = z.sichtbar(x + tx, y + ty, tw, th);
    if sicht.leer() {
        return false;
    }
    mit_stueck((x + lage.0, y + lage.1, w, h), e, m, k, teil, &mut |s| {
        z.beruehrt = z.beruehrt.vereinigung(sicht);
        let (u0, u1) = (sicht.x0 - z.ox - x, sicht.x1 - z.ox - x);
        let e_max = e.max();
        for v in sicht.y0 - z.oy - y..sicht.y1 - z.oy - y {
            let q = &s.px[((v - ty) * tw) as usize..((v - ty + 1) * tw) as usize];
            let ziel = (y + v + z.oy) as usize * z.p.w;
            let ab = |u: i32| (ziel as i32 + x + z.ox + u) as usize;
            let dy = v.min(h - 1 - v);
            // Ecken weich über das, was darunter liegt; dazwischen am Stück
            let rund = if dy < e_max { e_max.min(w / 2) } else { 0 };
            let (m0, m1) = (rund.max(u0).min(u1), (w - rund).min(u1).max(rund.max(u0).min(u1)));
            z.p.px[ab(m0)..ab(m1)].copy_from_slice(&q[(m0 - tx) as usize..(m1 - tx) as usize]);
            for u in (u0..m0).chain(m1..u1) {
                let r = match (u < w / 2, v < h / 2) {
                    (true, true) => e.ol,
                    (false, true) => e.or,
                    (false, false) => e.ur,
                    (true, false) => e.ul,
                };
                let dx = u.min(w - 1 - u);
                let deckung = if dx < r && dy < r { eckendeckung(dx, dy, r) } else { 32 };
                if deckung > 0 {
                    let (p, c) = (&mut z.p.px[ab(u)], q[(u - tx) as usize]);
                    *p = if deckung >= 32 { c } else { mischen565(*p, c, deckung) };
                }
            }
        }
    })
}

/// `nur_farbe`: Ecken nicht weich mischen (für [`Stueck`], das mischt selbst).
fn flaeche_rechnen(z: &mut Zeichner<'_>, (x, y, w, h): (i32, i32, i32, i32), e: Ecken, m: &Material, k: &Kulisse, lage: (i32, i32), nur_farbe: bool) {
    let sicht = z.sichtbar(x, y, w, h);
    if sicht.leer() || w < 2 || h < 2 {
        return;
    }
    z.beruehrt = z.beruehrt.vereinigung(sicht);
    let ton = kanaele(m.ton).map(|t| t * 16);
    let rand = m.rand.min(w.min(h) / 2 - 1).max(0);
    // weiter innen ist nichts mehr zu rechnen als weicher Untergrund
    let saum = rand.max(if m.licht > 0 { 12 } else { 0 }).min(w / 2).min(h / 2);
    let stufen = randstufen(m, rand, saum);
    // gerade Kanten: links, rechts, oben, unten
    let gerade = [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)].map(|n| (n, licht_auf(n)));
    // Stufe im Abstand `d` von der geraden Kante `i`; weiter innen als der
    // Saum gilt die letzte (nur Untergrund)
    let stufe_bei = |i: usize, d: i32| saumstufe(m, &stufen[(d * 4 + 2).min(stufen.len() as i32 - 1) as usize], gerade[i].0, gerade[i].1);
    let seiten: [Vec<Saumstufe>; 2] = [0, 1].map(|i| (0..saum.max(e.max())).map(|d| stufe_bei(i, d)).collect());
    let glanz_bei = |v: i32| {
        let a = (1.0 - v as f32 / (h as f32 * 0.55)).max(0.0);
        (a * a * m.glanz as f32) as i32
    };
    let (u0, u1) = (sicht.x0 - z.ox - x, sicht.x1 - z.ox - x);
    let mut spalten: Vec<[i32; 3]> = Vec::with_capacity(w as usize / V + 3);
    let mut reihe: Vec<Knoten> = Vec::with_capacity(w as usize / V + 3);
    let e_max = e.max();
    // Ein Punkt am Rand oder in einer Ecke: `c` = weicher Untergrund dort,
    // `ziel` = Index der Spalte 0 (bei einem Teilstück links vom Puffer)
    let rand = |z: &mut Zeichner<'_>, u: i32, v: i32, ziel: i32, c: [i32; 3], (sx0, sy): (i32, i32), glanz: i32| {
        let (dx, dy) = (u.min(w - 1 - u), v.min(h - 1 - v));
        let ecke = dx < e_max && dy < e_max;
        // Abstand zur Kante, Richtung nach aussen, Licht darauf
        let r = if !ecke {
            0
        } else {
            match (u < w / 2, v < h / 2) {
                (true, true) => e.ol,
                (false, true) => e.or,
                (false, false) => e.ur,
                (true, false) => e.ul,
            }
        };
        let mut deckung = 32;
        let ecke_hier;
        let s = if dx < r && dy < r {
            deckung = eckendeckung(dx, dy, r);
            if deckung == 0 {
                return;
            }
            let (ax, ay) = ((r - dx) as f32 - 0.5, (r - dy) as f32 - 0.5);
            let l = (ax * ax + ay * ay).sqrt().max(0.001);
            let n = (if u < w / 2 { -ax } else { ax } / l, if v < h / 2 { -ay } else { ay } / l);
            let abstand = (r as f32 - l).max(0.0);
            ecke_hier = saumstufe(m, &stufen[((abstand * 4.0) as usize).min(stufen.len() - 1)], n, licht_auf(n));
            &ecke_hier
        } else if dx < dy {
            match seiten[usize::from(u >= w / 2)].get(dx as usize) {
                Some(s) => s,
                None => {
                    ecke_hier = stufe_bei(usize::from(u >= w / 2), dx);
                    &ecke_hier
                }
            }
        } else {
            ecke_hier = stufe_bei(2 + usize::from(v >= h / 2), dy);
            &ecke_hier
        };
        let f = saumpunkt(k, m, s, &ton, glanz, c, (sx0 + u, sy));
        let p = raster565(f[0], f[1], f[2], sx0 + u, sy);
        let q = &mut z.p.px[(ziel + u) as usize];
        *q = if deckung >= 32 || nur_farbe { p } else { mischen565(*q, p, deckung) };
    };
    // Das Innere der Fenster liegt fertig da (Z95)
    let tief = saum.max(e_max);
    let kern = Clip { x0: x + z.ox + tief, y0: y + z.oy + saum, x1: x + z.ox + w - tief, y1: y + z.oy + h - saum }.schnitt(sicht);
    let fertig = !kern.leer() && aus_grundbild(&mut z.p, kern, (lage.0 - z.ox, lage.1 - z.oy), m, k);
    for v in sicht.y0 - z.oy - y..sicht.y1 - z.oy - y {
        let glanz = glanz_bei(v);
        let sy = y + v + lage.1;
        let sx0 = x + lage.0;
        if fertig && v >= saum && v < h - saum {
            // nur die Seiten bis zum fertigen Teil
            for (a, b) in [(u0, tief.min(u1)), ((w - tief).max(u0).max(tief.min(u1)), u1)] {
                if b > a {
                    k.zeile(sx0 + a, sy, b - a, &mut spalten);
                    let ziel = (y + v + z.oy) * z.p.w as i32 + x + z.ox;
                    for u in a..b {
                        let c = k.in_zeile(&spalten, sx0 + a, sx0 + u);
                        rand(z, u, v, ziel, c, (sx0, sy), glanz);
                    }
                }
            }
            continue;
        }
        k.zeile(sx0 + u0, sy, u1 - u0, &mut spalten);
        let ziel = (y + v + z.oy) * z.p.w as i32 + x + z.ox;
        let mitte = v >= saum && v < h - saum;
        // innen: nur getönter Untergrund, am Stück
        let innen_ab = saum.max(if v.min(h - 1 - v) < e_max { e_max } else { 0 });
        let (m0, m1) = if mitte { (innen_ab.max(u0), (w - innen_ab).min(u1)) } else { (u1, u1) };
        if m1 > m0 {
            reihe.clear();
            reihe.extend(spalten.iter().map(|c| knoten(getoent16(c.map(|v| v * 2), &ton, m, m.deckung, glanz))));
            let a = (ziel + m0) as usize;
            weiche_zeile(&mut z.p.px[a..a + (m1 - m0) as usize], &reihe, k, sx0 + u0, sx0 + m0, sy);
        }
        // oben und unten: die Reihe zwischen den Ecken am Stück
        let (m0, m1) = if mitte {
            (m0, m1)
        } else {
            let dy = v.min(h - 1 - v);
            let ab = dy.max(if dy < e_max { e_max } else { 0 });
            let (m0, m1) = (ab.max(u0), (w - ab).min(u1));
            if m1 > m0 {
                let a = (ziel + m0) as usize;
                let s = stufe_bei(2 + usize::from(v >= h / 2), dy);
                saumzeile(&mut z.p.px[a..a + (m1 - m0) as usize], k, m, &s, &ton, glanz, &spalten, &mut reihe, sx0 + u0, (sx0 + m0, sy));
            }
            (m0, m1)
        };
        for u in (u0..m0.min(u1)).chain(m1.max(u0).max(m0.min(u1))..u1) {
            let c = k.in_zeile(&spalten, sx0 + u0, sx0 + u);
            rand(z, u, v, ziel, c, (sx0, sy), glanz);
        }
    }
}

/// Rechteck mitten in einer Glasfläche (ohne Rand): weicher Untergrund,
/// getönt mit `m`, darüber `dazu` (Farbe, Deckung). Für den Grund der Fenster.
pub fn innen(z: &mut Zeichner<'_>, (x, y, w, h): (i32, i32, i32, i32), m: &Material, dazu: (u32, i32), k: &Kulisse, lage: (i32, i32)) {
    let s = z.sichtbar(x, y, w, h);
    if s.leer() {
        return;
    }
    z.beruehrt = z.beruehrt.vereinigung(s);
    if dazu.1 == 0 && aus_grundbild(&mut z.p, s, (lage.0 - z.ox, lage.1 - z.oy), m, k) {
        return;
    }
    let (sx, n) = (s.x0 - z.ox + lage.0, s.x1 - s.x0);
    let mut reihe: Vec<Knoten> = Vec::with_capacity(n as usize / V + 3);
    let mut spalten: Vec<[i32; 3]> = Vec::with_capacity(n as usize / V + 3);
    for yy in s.y0..s.y1 {
        let sy = yy - z.oy + lage.1;
        k.zeile(sx, sy, n, &mut spalten);
        grundreihe(&spalten, m, dazu, &mut reihe);
        let zeile = &mut z.p.px[yy as usize * z.p.w + s.x0 as usize..][..n as usize];
        weiche_zeile(zeile, &reihe, k, sx, sx, sy);
    }
}

/// Z95: Das Glas der Fenster (ohne Rand) hängt nur von der Stelle auf dem
/// Schirm ab, nicht vom Fenster. Hier liegt es fertig gerechnet für den ganzen
/// Schirm; Zeilen entstehen beim ersten Gebrauch. Ein Fenster neu zu füllen
/// heisst dann kopieren: am Board rund 5 statt 47 ms.
struct Grundbild {
    stand: u32,
    m: Material,
    b: usize,
    px: Vec<u16>,
    /// Zeile schon gerechnet?
    da: Vec<bool>,
}

static GRUNDBILD: Mutex<Option<Grundbild>> = Mutex::new(None);

impl Grundbild {
    fn neu(k: &Kulisse, m: &Material) -> Option<Grundbild> {
        let (b, h) = (k.scharf.w, k.scharf.h);
        let n = b * h;
        // nur mit reichlich Platz (es ist ein Zwischenspeicher)
        if !crate::sys::system_platz_fuer(2 * n + 1024, 2 * n + 900 * 1024) {
            return None;
        }
        let mut px = Vec::new();
        px.try_reserve_exact(n).ok()?;
        px.resize(n, 0);
        Some(Grundbild { stand: k.stand, m: *m, b, px, da: vec![false; h] })
    }

    fn zeile(&mut self, k: &Kulisse, sy: usize) -> &[u16] {
        let von = sy * self.b;
        if !core::mem::replace(&mut self.da[sy], true) {
            let (mut reihe, mut spalten) = (Vec::with_capacity(self.b / V + 3), Vec::with_capacity(self.b / V + 3));
            k.zeile(0, sy as i32, self.b as i32, &mut spalten);
            grundreihe(&spalten, &self.m, (0, 0), &mut reihe);
            weiche_zeile(&mut self.px[von..von + self.b], &reihe, k, 0, 0, sy as i32);
        }
        &self.px[von..von + self.b]
    }
}

/// Z95: fertiges Bild eines ganzen Fensters (Startmenü) mit einer Kennung,
/// die für alles steht, was darin zu sehen ist.
static MERKBILD: Mutex<Option<(u64, Vec<u16>)>> = Mutex::new(None);

/// Puffer des Zeichners unter `kennung` merken (nur mit reichlich Platz).
pub fn merkbild_setzen(z: &Zeichner<'_>, kennung: u64) {
    let n = z.p.px.len();
    crate::kern_abschnitt(|| {
        let mut m = MERKBILD.lock().unwrap_or_else(|e| e.into_inner());
        let mut px = m.take().map(|m| m.1).filter(|v| v.len() == n).unwrap_or_default();
        if px.is_empty() {
            if !merkbild_platz(n) || px.try_reserve_exact(n).is_err() {
                return;
            }
            px.resize(n, 0);
        }
        px.copy_from_slice(&z.p.px);
        *m = Some((kennung, px));
    });
}

/// Das gemerkte Bild in den ganzen Puffer setzen; false, wenn es ein anderes
/// ist oder fehlt.
pub fn merkbild_malen(z: &mut Zeichner<'_>, kennung: u64) -> bool {
    crate::kern_abschnitt(|| {
        let m = MERKBILD.lock().unwrap_or_else(|e| e.into_inner());
        let Some((_, px)) = m.as_ref().filter(|m| m.0 == kennung && m.1.len() == z.p.px.len()) else { return false };
        z.p.px.copy_from_slice(px);
        z.beruehrt = Clip { x0: 0, y0: 0, x1: z.p.w as i32, y1: z.p.h as i32 };
        true
    })
}

/// Z122: Bild (`w` × `h`) unter `kennung` vorzeichnen, ohne Fenster: `f` malt
/// es, wie es später im Fenster stünde, und meldet, ob es fertig ist. Nur mit
/// reichlich Platz. Ergebnis: Ist das Bild da?
pub fn merkbild_zeichnen(kennung: u64, (w, h): (usize, usize), f: &mut dyn FnMut(&mut Zeichner<'_>) -> bool) -> bool {
    let n = w * h;
    // (geschützt: Ein Ende mittendrin liesse den Puffer im System-Heap zurück)
    crate::geschuetzt(|| {
        let px = crate::kern_abschnitt(|| {
            let mut px = MERKBILD.lock().unwrap_or_else(|e| e.into_inner()).take().map(|m| m.1).filter(|v| v.len() == n).unwrap_or_default();
            if px.is_empty() {
                if !merkbild_platz(n) || px.try_reserve_exact(n).is_err() {
                    return None;
                }
                px.resize(n, 0);
            }
            Some(px)
        });
        let Some(px) = px else { return false };
        let mut p = Puffer { w, h, px };
        let fertig = f(&mut Zeichner::neu(&mut p));
        // (ein halbes Bild passt zu nichts, sein Platz bleibt fürs nächste)
        let kennung = if fertig { kennung } else { 0 };
        crate::kern_abschnitt(|| *MERKBILD.lock().unwrap_or_else(|e| e.into_inner()) = Some((kennung, p.px)));
        fertig
    })
}

/// Platz für ein gemerktes Bild mit `n` Punkten, ohne dass es eng wird?
pub fn merkbild_platz(n: usize) -> bool {
    crate::sys::system_platz_fuer(2 * n + 1024, 2 * n + 900 * 1024)
}

/// Gibt es ein Bild zu dieser Kennung?
pub fn merkbild_da(kennung: u64) -> bool {
    crate::kern_abschnitt(|| MERKBILD.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|m| m.0 == kennung))
}

/// Kennung des gemerkten Bilds (für Tests).
pub fn merkbild_kennung() -> Option<u64> {
    crate::kern_abschnitt(|| MERKBILD.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|m| m.0))
}

/// Fingerabdruck eines Bilds und weiterer Merkmale.
pub fn kennung(p: &Puffer, dazu: &str) -> u64 {
    // zwei 32-Bit-Reihen: 64-Bit-Malnehmen ist auf dem Board teuer
    let (mut a, mut b) = (0x811C_9DC5u32, 0x9E37_79B9u32);
    let mut wort = |w: u32| {
        a = (a ^ w).wrapping_mul(0x0100_0193);
        b = (b.rotate_left(5) ^ w).wrapping_mul(0x85EB_CA6B);
    };
    p.px.chunks_exact(2).for_each(|q| wort(u32::from(q[0]) << 16 | u32::from(q[1])));
    dazu.bytes().for_each(|c| wort(u32::from(c)));
    u64::from(a) << 32 | u64::from(b)
}

/// Glas der Fenster in Ruhe vorrechnen (Taskleiste, solange nichts los ist):
/// `n` Zeilen weiter; true, wenn noch welche fehlen.
pub fn vorrechnen(n: usize) -> bool {
    let (Some(k), Some(m)) = (desktop(), crate::thema::klarheit(&crate::thema::farben().fenster)) else { return false };
    let (b, h) = (k.scharf.w as i32, k.scharf.h);
    let offen = crate::kern_abschnitt(|| {
        let g = GRUNDBILD.lock().unwrap_or_else(|e| e.into_inner());
        match g.as_ref().filter(|g| g.stand == k.stand && g.m == m) {
            Some(g) => g.da.iter().enumerate().filter(|(_, d)| !**d).map(|(i, _)| i).take(n + 1).collect::<Vec<_>>(),
            None => (0..h.min(n + 1)).collect(),
        }
    });
    // (jede Zeile einzeln unter der Sperre: niemand wartet lange)
    let mut punkt = Puffer::neu(1, 1, 0);
    let mut zeichner = Zeichner::neu(&mut punkt);
    for &y in offen.iter().take(n) {
        if !aus_grundbild(&mut zeichner.p, Clip { x0: 0, y0: 0, x1: 1.min(b), y1: 1 }, (0, y as i32), &m, &k) {
            return false;
        }
    }
    offen.len() > n
}

/// Räumt einen weiteren Zwischenspeicher im System-Heap (die Symbole des
/// Desktops); true, wenn etwas darin war. Gerufen, wenn für ein Fenster oder
/// einen Programmstart der Speicher fehlt und das Glas schon weg ist.
pub static SPEICHER_KNAPP: std::sync::OnceLock<fn() -> bool> = std::sync::OnceLock::new();

/// Speicher knapp: Zwischenspeicher räumen, zuerst das Glas; false, wenn es
/// nichts mehr zu räumen gibt.
pub(crate) fn speicher_schaffen() -> bool {
    grundbild_weg() || SPEICHER_KNAPP.get().is_some_and(|f| f())
}

/// Alle Zwischenspeicher (Fensterglas, [`Stueck`], Startmenü) freigeben: neuer
/// Hintergrund oder Speicher knapp; true, wenn etwas darin war.
pub(crate) fn grundbild_weg() -> bool {
    crate::kern_abschnitt(|| {
        let stuecke = core::mem::take(&mut STUECKE.lock().unwrap_or_else(|e| e.into_inner()).1);
        let menue = MERKBILD.lock().unwrap_or_else(|e| e.into_inner()).take().is_some();
        GRUNDBILD.lock().unwrap_or_else(|e| e.into_inner()).take().is_some() || !stuecke.is_empty() || menue
    })
}

/// Bereich `s` des Zeichners (Puffer) aus dem fertigen Glas kopieren; `lage` =
/// Bildschirmpunkt des Puffers. false: selbst rechnen (anderes Glas, kein
/// Platz, ausserhalb des Schirms).
fn aus_grundbild(p: &mut Zeichenflaeche<'_>, s: Clip, lage: (i32, i32), m: &Material, k: &Kulisse) -> bool {
    let (sx, sy) = (s.x0 + lage.0, s.y0 + lage.1);
    let (n, h) = (s.x1 - s.x0, s.y1 - s.y0);
    if k.stand == 0 || m.glanz != 0 || sx < 0 || sy < 0 || sx + n > k.scharf.w as i32 || sy + h > k.scharf.h as i32 {
        return false;
    }
    let f = crate::thema::farben();
    if crate::thema::klarheit(&f.fenster) != Some(*m) {
        return false;
    }
    crate::kern_abschnitt(|| {
        let mut g = GRUNDBILD.lock().unwrap_or_else(|e| e.into_inner());
        if g.as_ref().is_none_or(|g| g.stand != k.stand || g.m != *m) {
            *g = None;
            *g = Grundbild::neu(k, m);
        }
        let Some(g) = g.as_mut() else { return false };
        for y in 0..h {
            let q = &g.zeile(k, (sy + y) as usize)[sx as usize..(sx + n) as usize];
            p.zeile_uebernehmen(s.x0 as usize, (s.y0 + y) as usize, q);
        }
        true
    })
}

/// Knoten einer Zeile im Innern: weicher Untergrund, getönt mit `m`, darüber
/// `dazu`.
fn grundreihe(spalten: &[[i32; 3]], m: &Material, dazu: (u32, i32), reihe: &mut Vec<Knoten>) {
    let (ton, oben) = (kanaele(m.ton).map(|v| v * 16), kanaele(dazu.0).map(|v| v * 16));
    reihe.clear();
    reihe.extend(spalten.iter().map(|c| {
        // Viertelpunkte (mal 8) → getönt (mal 16)
        let s = getoent_roh(c.map(|v| v * 2), &ton, m, m.deckung);
        knoten(core::array::from_fn(|n| (s[n] + (oben[n] - s[n]) * dazu.1 / 256).clamp(0, 4080)))
    }));
}

// ------------------------------------------------- Hintergrund des Desktops

/// Hintergrundbild als Kulisse für alles, was direkt darauf liegt (Leiste,
/// Titelleisten, Widgets): das jetzige zuletzt, davor frühere, die noch
/// jemand benutzt.
///
/// Kein `Arc`: Am Board endet ein Programm, ohne aufzuräumen (Taskmanager,
/// Speicher voll) – mitten im Zeichnen beendet, bliebe sein Zähler für immer
/// stehen und die alte Kulisse (rund 500 KB) nach dem nächsten Wechsel des
/// Bilds im System-Heap liegen. Hier steht je Benutzer sein Faden;
/// [`faden_weg`] trägt ihn aus.
static DESKTOP: Mutex<Vec<Stand>> = Mutex::new(Vec::new());

struct Stand {
    kulisse: Box<Kulisse>,
    /// abgelöst: weg, sobald sie niemand mehr benutzt
    alt: bool,
    nutzer: Vec<u32>,
}

/// Benutzte Kulisse des Desktops ([`desktop`]).
pub struct Griff {
    kulisse: *const Kulisse,
    faden: u32,
}

impl core::ops::Deref for Griff {
    type Target = Kulisse;
    fn deref(&self) -> &Kulisse {
        // SAFETY: Solange `faden` als Benutzer eingetragen ist, bleibt die
        // Kulisse stehen; ausgetragen wird er erst hier in `drop` oder wenn
        // er zu Ende ist. Verändert wird sie nie.
        unsafe { &*self.kulisse }
    }
}

impl Drop for Griff {
    fn drop(&mut self) {
        mit_desktop(|v| {
            if let Some(s) = v.iter_mut().find(|s| core::ptr::eq(&*s.kulisse, self.kulisse))
                && let Some(i) = s.nutzer.iter().position(|&t| t == self.faden)
            {
                s.nutzer.swap_remove(i);
            }
        });
    }
}

/// Im Kern-Abschnitt (Sperrobjekt und Liste im System-Heap); danach fällt
/// weg, was abgelöst ist und niemand mehr benutzt.
fn mit_desktop<R>(f: impl FnOnce(&mut Vec<Stand>) -> R) -> R {
    crate::kern_abschnitt(|| {
        let mut v = DESKTOP.lock().unwrap_or_else(|e| e.into_inner());
        let r = f(&mut v);
        v.retain(|s| !s.alt || !s.nutzer.is_empty());
        r
    })
}

/// Zählt die Wechsel der Kulisse (wer Glas im eigenen Puffer hält, zeichnet
/// danach neu).
pub static DESKTOP_STAND: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// Vom Desktop gesetzt, wenn sich sein Bild ändert (im System-Heap).
pub fn desktop_setzen(mut k: Option<Kulisse>) {
    let stand = DESKTOP_STAND.fetch_add(1, core::sync::atomic::Ordering::Relaxed).wrapping_add(1);
    if let Some(k) = &mut k {
        k.stand = stand;
    }
    grundbild_weg();
    mit_desktop(|v| {
        v.iter_mut().for_each(|s| s.alt = true);
        v.extend(k.map(|k| Stand { kulisse: Box::new(k), alt: false, nutzer: Vec::with_capacity(8) }));
    });
}

/// Kulisse des Desktops; None, solange er noch nicht gezeichnet hat.
pub fn desktop() -> Option<Griff> {
    let faden = crate::eigene_tid().unwrap_or(0);
    mit_desktop(|v| {
        let s = v.iter_mut().find(|s| !s.alt)?;
        s.nutzer.push(faden);
        Some(Griff { kulisse: &*s.kulisse, faden })
    })
}

/// Der Faden `tid` ist zu Ende: seine Griffe gelten nicht mehr.
pub(crate) fn faden_weg(tid: u32) {
    mit_desktop(|v| v.iter_mut().for_each(|s| s.nutzer.retain(|&t| t != tid)));
}

/// Kulissen im System-Heap, auch abgelöste (Tests).
pub fn desktop_anzahl() -> usize {
    mit_desktop(|v| v.len())
}

/// Ausschnitt eines Puffers als eigenen Puffer (None ohne Speicher).
pub fn ausschnitt(q: &Puffer, c: Clip) -> Option<Puffer> {
    let c = c.schnitt(Clip { x0: 0, y0: 0, x1: q.w as i32, y1: q.h as i32 });
    if c.leer() {
        return None;
    }
    let (w, h) = ((c.x1 - c.x0) as usize, (c.y1 - c.y0) as usize);
    let mut px = Vec::new();
    px.try_reserve_exact(w * h).ok()?;
    for y in c.y0..c.y1 {
        px.extend_from_slice(&q.px[y as usize * q.w + c.x0 as usize..][..w]);
    }
    Some(Puffer { w, h, px })
}

/// Zwei Punkte mischen (für Aufrufer ausserhalb des Kerns).
pub fn mischen(u: u16, f: u16, a: u32) -> u16 {
    mischen565(u, f, a)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grafik::von565;

    /// Prüfungen der gemeinsamen Zwischenspeicher: eine nach der anderen.
    static SPEICHER: Mutex<()> = Mutex::new(());

    /// Z95: Weichzeichnen mit zwei Farben je Wort wie Punkt für Punkt
    /// gerechnet (höchstens eine Stufe anders).
    #[test]
    fn weichzeichnen_wie_punkt_fuer_punkt() {
        for (b, h, radius) in [(97, 61, 18), (64, 40, 6), (30, 9, 28)] {
            let mut p = Puffer::neu(b, h, 0);
            let mut z = 12_345u32;
            for q in &mut p.px {
                z = z.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                *q = (z >> 12) as u16;
            }
            let (w, hh) = (b.div_ceil(V), h.div_ceil(V));
            let mut a: Vec<[f64; 3]> = (0..w * hh)
                .map(|i| {
                    let (x0, y0) = (i % w * V, i / w * V);
                    let (mut s, mut n) = ([0.0; 3], 0.0);
                    for y in y0..(y0 + V).min(h) {
                        for x in x0..(x0 + V).min(b) {
                            let c = crate::grafik::von565(p.px[y * b + x]);
                            for k in 0..3 {
                                s[k] += f64::from(c >> (16 - 8 * k) & 255);
                            }
                            n += 1.0;
                        }
                    }
                    s.map(|v| v / n)
                })
                .collect();
            let r = ((radius + V as i32 / 2) / V as i32).clamp(1, 7) as isize;
            for _ in 0..3 {
                for (dx, dy) in [(1, 0), (0, 1)] {
                    let q = a.clone();
                    for (i, z) in a.iter_mut().enumerate() {
                        let (x, y) = ((i % w) as isize, (i / w) as isize);
                        *z = core::array::from_fn(|k| (-r..=r).map(|d| q[(y + d * dy).clamp(0, hh as isize - 1) as usize * w + (x + d * dx).clamp(0, w as isize - 1) as usize][k]).sum::<f64>() / (2 * r + 1) as f64);
                    }
                }
            }
            let k = Kulisse::neu(p, 0, 0, radius).unwrap();
            for (i, (ist, soll)) in k.weich.iter().zip(&a).enumerate() {
                for n in 0..3 {
                    assert!((f64::from(ist[n]) - soll[n]).abs() <= 1.6, "{b}x{h}, Punkt {i}, Farbe {n}: {} statt {:.2}", ist[n], soll[n]);
                }
            }
        }
    }

    /// Z95: Fensterglas aus dem Zwischenspeicher ist Punkt für Punkt dasselbe
    /// wie frisch gerechnetes – an jeder Stelle, auch nach einem Wechsel des
    /// Hintergrunds und halb ausserhalb des Schirms.
    #[test]
    fn grundbild_wie_gerechnet() {
        let _allein = SPEICHER.lock().unwrap_or_else(|e| e.into_inner());
        let bild = |f: usize| {
            let mut p = Puffer::neu(200, 120, 0);
            for (i, q) in p.px.iter_mut().enumerate() {
                let (x, y) = (i % 200, i / 200);
                *q = crate::grafik::zu565(((x * f) as u32 & 255) << 16 | ((y * 2) as u32) << 8 | (255 - x as u32));
            }
            Kulisse::neu(p, 0, 0, 8).unwrap()
        };
        let m = crate::thema::klarheit(&crate::thema::farben().fenster).unwrap();
        for f in [1, 3] {
            // dieselbe Kulisse einmal als Desktop (mit Zwischenspeicher)
            desktop_setzen(Some(bild(f)));
            let (mit, ohne) = (desktop().unwrap(), bild(f));
            for (lage, l) in [((0, 0), (0, 0, 200, 120)), ((13, 7), (5, 3, 90, 60)), ((101, 55), (0, 0, 99, 65)), ((-20, -9), (0, 0, 120, 80)), ((150, 100), (0, 0, 120, 80))] {
                let malen = |k: &Kulisse| {
                    let mut p = Puffer::neu(130, 90, 0);
                    let mut z = Zeichner::neu(&mut p);
                    innen(&mut z, l, &m, (0, 0), k, lage);
                    p.px
                };
                assert!(malen(&mit) == malen(&ohne), "Bild {f}, Lage {lage:?}, Fläche {l:?}");
            }
            assert!(GRUNDBILD.lock().unwrap().as_ref().is_some_and(|g| g.stand == mit.stand && g.da.iter().any(|&d| d)), "benutzt");
        }
        // Fläche mit Rand: aussen wie bisher, innen aus dem Speicher
        let (mit, ohne) = (desktop().unwrap(), bild(3));
        let malen = |k: &Kulisse| {
            let mut p = Puffer::neu(200, 120, 0);
            let mut z = Zeichner::neu(&mut p);
            flaeche(&mut z, (10, 8, 150, 100), Ecken::rund(18), &m, k, (0, 0));
            p.px
        };
        let (a, b, noch_einmal) = (malen(&mit), malen(&ohne), malen(&mit));
        assert!(a == noch_einmal && !STUECKE.lock().unwrap().1.is_empty(), "aus dem Speicher dasselbe");
        let ab = |a: u16, b: u16| (i32::from(a) - i32::from(b)).abs();
        let anders = a.iter().zip(&b).filter(|(q, r)| ab(*q >> 11, *r >> 11) > 1 || ab(*q >> 5 & 63, *r >> 5 & 63) > 2 || ab(*q & 31, *r & 31) > 1).count();
        assert_eq!(anders, 0, "höchstens eine Stufe anders");
        // in Teilen gemalt (Fensterrahmen): zusammen dasselbe wie am Stück
        let l = (10, 8, 150, 100);
        for runde in ["frisch", "gemerkt"] {
            let mut p = Puffer::neu(200, 120, 0);
            let mut z = Zeichner::neu(&mut p);
            for teil in [(-4, -3, 160, 33), (-4, 30, 9, 80), (145, 30, 20, 80), (5, 30, 140, 80)] {
                flaeche_teil(&mut z, l, Ecken::rund(18), &m, &mit, (0, 0), teil);
            }
            let verschieden = p.px.iter().zip(&a).filter(|(q, r)| ab(**q >> 11, **r >> 11) > 1 || ab(**q >> 5 & 63, **r >> 5 & 63) > 2 || ab(**q & 31, **r & 31) > 1).count();
            assert_eq!(verschieden, 0, "{runde}: Teile ergeben das Ganze");
        }
        desktop_setzen(None);
        assert!(!grundbild_weg());
    }

    /// Reihe ohne gebrochenes Bild: am Stück gerechnet wie Punkt für Punkt
    /// (höchstens eine Stufe anders, das macht die Rasterung).
    #[test]
    fn saumzeile_ohne_brechung_wie_punkt_fuer_punkt() {
        let mut p = Puffer::neu(120, 60, 0);
        for (i, q) in p.px.iter_mut().enumerate() {
            let (x, y) = (i % 120, i / 120);
            *q = crate::grafik::zu565(((x * 2) as u32) << 16 | ((y * 4) as u32) << 8 | (255 - x as u32));
        }
        let k = Kulisse::neu(p, 10, 20, 6).unwrap();
        let m = Material { ton: 0xF0F4FF, deckung: 90, randklar: 60, saettigung: 300, rand: 10, brechung: 12, scharf: 0, farbig: 10, licht: 256, glanz: 50, lesbar: 0 };
        let ton = kanaele(m.ton).map(|t| t * 16);
        let stufen = randstufen(&m, 10, 12);
        let n = (0.0, -1.0);
        for d in 0..12 {
            let s = saumstufe(&m, &stufen[d * 4 + 2], n, licht_auf(n));
            let y = 25 + d as i32;
            let (mut spalten, mut reihe) = (Vec::new(), Vec::new());
            k.zeile(12, y, 100, &mut spalten);
            let mut ziel = [0u16; 90];
            saumzeile(&mut ziel, &k, &m, &s, &ton, 30, &spalten, &mut reihe, 12, (17, y));
            for (i, q) in ziel.iter().enumerate() {
                let sx = 17 + i as i32;
                let f = saumpunkt(&k, &m, &s, &ton, 30, k.in_zeile(&spalten, 12, sx), (sx, y));
                let r = raster565(f[0], f[1], f[2], sx, y);
                let ab = |a: u16, b: u16| (i32::from(a) - i32::from(b)).abs();
                assert!(ab(q >> 11, r >> 11) <= 1 && ab(q >> 5 & 63, r >> 5 & 63) <= 2 && ab(q & 31, r & 31) <= 1, "d {d}, x {i}: {q:04X} {r:04X}");
            }
        }
    }
    use crate::grafik::zu565;

    fn bild(w: usize, h: usize, f: impl Fn(i32, i32) -> u32) -> Puffer {
        Puffer { w, h, px: (0..w * h).map(|i| zu565(f((i % w) as i32, (i / w) as i32))).collect() }
    }

    const KLAR: Material = Material { ton: 0xFFFFFF, deckung: 0, randklar: 0, saettigung: 256, rand: 0, brechung: 0, scharf: 256, farbig: 0, licht: 0, glanz: 0, lesbar: 0 };

    /// Helles Glas wird über dunklem Grund so hell, wie es die Schrift braucht,
    /// dunkles über hellem so dunkel; wo es ohnehin reicht, ändert sich
    /// nichts – auch nicht, wenn der Grund so hell ist wie die Tönung.
    #[test]
    fn glas_bleibt_lesbar() {
        let hell = |c: [i32; 3]| (helle(&c.map(|v| v * 16)) / 16.0) as i32;
        for f in [&crate::thema::HELL, &crate::thema::DUNKEL] {
            for m in [f.leiste, f.feld, f.fenster, f.seite] {
                let ohne = Material { lesbar: 0, ..m };
                let ton = kanaele(m.ton).map(|t| t * 16);
                for v in 0..=255 {
                    for c in [[v, v, v], [v / 2, v / 3, v], [v, v / 2, v / 4]] {
                        let c = c.map(|k| k * 16);
                        let (a, b) = (hell(getoent(c, &ton, &m, m.deckung, 0)), hell(getoent(c, &ton, &ohne, m.deckung, 0)));
                        let gut = if f.dunkel { b <= m.lesbar } else { b >= m.lesbar };
                        if gut {
                            assert!((a - b).abs() <= 1, "{c:?}: {b} -> {a}");
                        } else {
                            assert!((a - m.lesbar).abs() <= 14, "{c:?}: {b} -> {a}, soll {}", m.lesbar);
                        }
                    }
                }
            }
        }
    }

    /// Die Abkürzung in [`lesbar`] lässt nichts durch, was es nötig hätte.
    #[test]
    fn lesbar_kurz_wie_genau() {
        for f in [&crate::thema::HELL, &crate::thema::DUNKEL] {
            let (m, g) = (f.fenster, (f.fenster.lesbar * 16) as f32);
            let ton = kanaele(m.ton).map(|t| t * 16);
            let mut noetig = 0;
            for r in (-600..5000).step_by(280) {
                for gr in (-600..5000).step_by(280) {
                    for b in (-600..5000).step_by(280) {
                        let s = [r, gr, b];
                        let fehlt = if f.dunkel { helle(&s) > g + 1.0 } else { helle(&s) < g - 1.0 };
                        let anders = lesbar(s, &ton, &m, m.deckung) != s;
                        assert!(anders || !fehlt || (helle(&s) - g).abs() < 24.0, "{s:?}: {} gegen {g}", helle(&s));
                        noetig += i32::from(fehlt);
                    }
                }
            }
            assert!(noetig > 500);
        }
    }

    /// Text und Nebentext auf Glas über jeder Farbe: Fenster, Menü und
    /// Seitenleiste in beiden Designs, Leiste und Widgets mit den Farben, die
    /// [`crate::thema::farben_ueber`] dort wählt.
    #[test]
    fn schrift_auf_glas_hat_kontrast() {
        let leuchtdichte = |c: [i32; 3]| {
            let l = |v: i32| {
                let v = f64::from(v) / 255.0;
                if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * l(c[0]) + 0.7152 * l(c[1]) + 0.0722 * l(c[2])
        };
        let kontrast = |a: [i32; 3], b: [i32; 3]| {
            let (a, b) = (leuchtdichte(a), leuchtdichte(b));
            (a.max(b) + 0.05) / (a.min(b) + 0.05)
        };
        let _stil = crate::thema::STIL_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let stufen = [0, 51, 102, 153, 204, 255];
        for r in stufen {
            for g in stufen {
                for b in stufen {
                    let c = [r, g, b];
                    let bild = Kulisse::neu(Puffer::neu(32, 32, (r << 16 | g << 8 | b) as u32), 0, 0, 4).unwrap();
                    let auf_bild = crate::thema::farben_ueber(Some(&bild), (0, 0, 32, 32));
                    for (f, m) in [&crate::thema::HELL, &crate::thema::DUNKEL].iter().flat_map(|f| [f.feld, f.fenster, f.seite].map(|m| (*f, m))).chain([(auf_bild, auf_bild.leiste)]) {
                        let grund = getoent(c.map(|v| v * 16), &kanaele(m.ton).map(|t| t * 16), &m, m.deckung, 0).map(|v| v.clamp(0, 255));
                        for (was, farbe, soll) in [("Text", f.text, 6.5), ("Nebentext", f.text2, 3.7)] {
                            let k = kontrast(kanaele(farbe), grund);
                            // über Grau genauer als über reinen Farben
                            let soll = if r == g && g == b && soll < 4.0 { 4.3 } else { soll };
                            assert!(k >= soll, "{was} auf {c:?} ({}): {k:.2}, Grund {grund:?}", if f.dunkel { "dunkel" } else { "hell" });
                        }
                    }
                }
            }
        }
    }

    /// Die alte Kulisse bleibt, solange sie jemand benutzt, und fällt weg,
    /// wenn er fertig ist – oder zu Ende, ohne aufzuräumen (Board).
    #[test]
    fn desktop_griffe() {
        let _allein = SPEICHER.lock().unwrap_or_else(|e| e.into_inner());
        let neu = |c: u32| Kulisse::neu(bild(16, 16, |_, _| c), 0, 0, 4);
        desktop_setzen(neu(0xFF0000));
        let a = desktop().unwrap();
        let b = desktop().unwrap();
        desktop_setzen(neu(0x00FF00));
        assert_eq!(desktop_anzahl(), 2);
        assert_eq!(a.scharf.px[0], zu565(0xFF0000), "noch das alte Bild");
        drop(a);
        assert_eq!(desktop_anzahl(), 2, "b braucht es noch");
        drop(b);
        assert_eq!(desktop_anzahl(), 1);
        core::mem::forget(desktop());
        desktop_setzen(None);
        assert_eq!(desktop_anzahl(), 1, "Benutzer endete, ohne aufzuräumen");
        faden_weg(crate::eigene_tid().unwrap_or(0));
        assert_eq!(desktop_anzahl(), 0);
        assert!(desktop().is_none());
    }

    #[test]
    fn rasterung_im_mittel_genau() {
        for v in (0..=255).step_by(5) {
            let (mut r, mut g) = (0, 0);
            for y in 0..4 {
                for x in 0..4 {
                    let c = raster565(v, v, v, x, y);
                    r += i32::from(c >> 11) * 255;
                    g += i32::from(c >> 5 & 63) * 255;
                }
            }
            assert!((r / (31 * 16) - v).abs() <= 1 && (g / (63 * 16) - v).abs() <= 1, "{v}: {} {}", r / 496, g / 1008);
        }
        assert_eq!(raster565(255, 255, 255, 3, 3), 0xFFFF);
        assert_eq!(raster565(0, 0, 0, 0, 3), 0);
    }

    #[test]
    fn weich_und_gleichmaessig() {
        // einfarbig bleibt einfarbig, auch am Rand
        let k = Kulisse::neu(bild(100, 60, |_, _| 0x808080), 0, 0, 16).unwrap();
        for (x, y) in [(0, 0), (99, 59), (50, 30), (-5, 200)] {
            let c = k.weich(x, y);
            assert!(c.iter().all(|v| (v / 16 - 0x80).abs() <= 5), "{x},{y}: {c:?}");
        }
        // eine Kante wird zu einem gleichmässigen Übergang
        let k = Kulisse::neu(bild(160, 40, |x, _| if x < 80 { 0 } else { 0xFFFFFF }), 0, 0, 12).unwrap();
        let l: Vec<i32> = (0..160).map(|x| k.weich(x, 20)[0] / 16).collect();
        assert!(l[20] < 4 && l[140] > 250 && (100..156).contains(&l[80]), "{l:?}");
        assert!(l.windows(2).all(|w| w[1] >= w[0] && w[1] - w[0] <= 12), "{l:?}");
    }

    #[test]
    fn glas_auf_dem_untergrund() {
        let grund = bild(120, 80, |x, y| if (x / 10 + y / 10) % 2 == 0 { 0x2050C0 } else { 0xE0B060 });
        let k = Kulisse::neu(ausschnitt(&grund, Clip { x0: 0, y0: 0, x1: 120, y1: 80 }).unwrap(), 0, 0, 14).unwrap();
        let mut p = ausschnitt(&grund, Clip { x0: 0, y0: 0, x1: 120, y1: 80 }).unwrap();
        // ganz getönt, ohne Rand und Licht: eine Farbe
        flaeche(&mut Zeichner::neu(&mut p), (20, 20, 80, 40), Ecken::rund(12), &Material { deckung: 256, ..KLAR }, &k, (0, 0));
        assert_eq!(p.px[40 * 120 + 60], 0xFFFF);
        // die Ecke bleibt Untergrund, daneben auch
        assert_eq!(p.px[20 * 120 + 20], grund.px[20 * 120 + 20]);
        assert_eq!(p.px[10 * 120 + 60], grund.px[10 * 120 + 60]);
        // Licht: oben links heller als oben rechts in der Ecke
        let mut p = ausschnitt(&grund, Clip { x0: 0, y0: 0, x1: 120, y1: 80 }).unwrap();
        let m = Material { ton: 0x000000, deckung: 200, licht: 256, ..KLAR };
        flaeche(&mut Zeichner::neu(&mut p), (10, 10, 100, 60), Ecken::rund(16), &m, &k, (0, 0));
        let hell = |x: usize, y: usize| crate::dunkel::helligkeit(von565(p.px[y * 120 + x]));
        assert!(hell(15, 15) > hell(104, 15) + 30, "{} {}", hell(15, 15), hell(104, 15));
        assert!(hell(60, 10) > hell(60, 24) + 60, "{} {}", hell(60, 10), hell(60, 24));
        // Zeichner mit Versatz und Beschnitt: nichts ausserhalb
        let mut q = Puffer::neu(30, 30, 0);
        let mut z = Zeichner::neu(&mut q);
        z.clip = Clip { x0: 5, y0: 5, x1: 25, y1: 25 };
        flaeche(&mut z, (-10, -10, 100, 100), Ecken::rund(8), &m, &k, (40, 40));
        assert!(q.px[0] == 0 && q.px[29 * 30 + 29] == 0 && q.px[10 * 30 + 10] != 0);
    }

    /// Der schnelle Weg in der Mitte rechnet dasselbe wie der am Rand.
    #[test]
    fn mitte_wie_rand() {
        let grund = || bild(160, 100, |x, y| ((x * 3 / 2) as u32) << 16 | ((y * 2) as u32) << 8 | ((x ^ y) as u32 & 255));
        let k = Kulisse::neu(grund(), 0, 0, 12).unwrap();
        let m = Material { ton: 0x203040, deckung: 90, saettigung: 300, glanz: 20, ..KLAR };
        let mut p = grund();
        flaeche(&mut Zeichner::neu(&mut p), (10, 10, 140, 80), Ecken::rund(6), &m, &k, (0, 0));
        // dieselbe Fläche mit so breitem Saum, dass alles den langsamen Weg geht
        let mut q = grund();
        flaeche(&mut Zeichner::neu(&mut q), (10, 10, 140, 80), Ecken::rund(6), &Material { rand: 40, brechung: 0, ..m }, &k, (0, 0));
        // im Inneren (Abstand > 40 gibt es senkrecht nicht): nur Zeilen mit
        // gleichem Untergrund vergleichen – hier genügt die Mitte
        let i = 50 * 160 + 80;
        let d = |a: u16, b: u16| (crate::dunkel::helligkeit(von565(a)) - crate::dunkel::helligkeit(von565(b))).abs();
        assert!(d(p.px[i], q.px[i]) <= 6, "{:06x} {:06x}", von565(p.px[i]), von565(q.px[i]));
        // und am Übergang vom Saum zur Mitte gibt es keine Stufe
        for x in 14..146 {
            let (a, b) = (p.px[50 * 160 + x], p.px[50 * 160 + x + 1]);
            assert!(d(a, b) <= 14, "Stufe bei {x}: {:06x} {:06x}", von565(a), von565(b));
        }
    }

    /// Der Grund eines Fensters passt nahtlos an den Rand derselben Fläche.
    #[test]
    fn innen_wie_flaeche() {
        let k = Kulisse::neu(bild(200, 120, |x, y| (x as u32) << 16 | ((y * 2) as u32) << 8 | 0x60), 0, 0, 16).unwrap();
        let m = Material { ton: 0xFBFCFE, deckung: 184, saettigung: 384, ..KLAR };
        let (mut p, mut q) = (Puffer::neu(200, 120, 0), Puffer::neu(200, 120, 0));
        flaeche(&mut Zeichner::neu(&mut p), (0, 0, 200, 120), Ecken::default(), &m, &k, (0, 0));
        innen(&mut Zeichner::neu(&mut q), (0, 0, 200, 120), &m, (0, 0), &k, (0, 0));
        for (i, (a, b)) in p.px.iter().zip(&q.px).enumerate() {
            let (a, b) = (kanaele(von565(*a)), kanaele(von565(*b)));
            assert!((0..3).all(|n| (a[n] - b[n]).abs() <= 9), "Punkt {i}: {a:?} {b:?}");
        }
        // Auflage deckt
        innen(&mut Zeichner::neu(&mut q), (0, 0, 200, 120), &m, (0x000000, 256), &k, (0, 0));
        assert!(q.px.iter().all(|&p| p == 0));
    }

    /// Eine Maske in Kastenform sieht innen aus wie die Fläche und lässt
    /// alles ausserhalb stehen.
    #[test]
    fn maske_wie_flaeche() {
        let k = Kulisse::neu(bild(120, 90, |x, y| (x as u32 * 2) << 16 | (y as u32 * 2) << 8 | 0x40), 0, 0, 8).unwrap();
        let m = Material { ton: 0xFFFFFF, deckung: 150, rand: 8, brechung: 14, scharf: 200, licht: 256, glanz: 20, ..KLAR };
        let mut p = Puffer::neu(120, 90, 0x123456);
        let form: Vec<u8> = (0..80 * 60).map(|i| if (10..70).contains(&(i % 80)) && (5..55).contains(&(i / 80)) { 15 } else { 0 }).collect();
        maske(&mut Zeichner::neu(&mut p), (20, 15, 80, 60), &form, &m, &k, (0, 0));
        let bei = |x: usize, y: usize| p.px[y * 120 + x];
        assert_eq!((bei(25, 40), bei(60, 16), bei(5, 5)), (zu565(0x123456), zu565(0x123456), zu565(0x123456)));
        // innen getönt: hell; oben links die Lichtkante heller als die Mitte
        let h = |x, y| crate::dunkel::helligkeit(von565(bei(x, y)));
        assert!(h(60, 45) > 150, "{}", h(60, 45));
        assert!(h(60, 20) > h(60, 45) + 10, "Kante {} Mitte {}", h(60, 20), h(60, 45));
    }

    #[test]
    fn brechung_verschiebt_kanten() {
        // senkrechte Kante innen: Durch die Brechung rückt sie an den linken
        // Glasrand
        let grund = || bild(100, 60, |x, _| if x >= 26 { 0xFFFFFF } else { 0x000000 });
        let k = Kulisse::neu(grund(), 0, 0, 4).unwrap();
        let mitte = |brechung: i32| {
            let mut p = grund();
            flaeche(&mut Zeichner::neu(&mut p), (20, 10, 60, 40), Ecken::rund(4), &Material { rand: 12, brechung, ..KLAR }, &k, (0, 0));
            crate::dunkel::helligkeit(von565(p.px[30 * 100 + 20]))
        };
        assert!(mitte(14) > mitte(0) + 60, "{} {}", mitte(14), mitte(0));
    }

    /// Kleine Fenster verdrängen einander, nicht den Rahmen über die ganze
    /// Breite (vorher rechnete das nächste grosse Fenster ihn neu).
    #[test]
    fn grosser_rahmen_bleibt() {
        let _allein = SPEICHER.lock().unwrap_or_else(|e| e.into_inner());
        let mut k = Kulisse::neu(Puffer::neu(640, 360, 0x07E0), 0, 0, 18).unwrap();
        k.stand = 4711;
        let m = crate::thema::farben().fenster;
        let teile = |w: i32, h: i32| [(0, 0, w, 45), (0, 45, 3, h - 45), (w - 3, 45, 3, h - 45), (0, h - 3, w, 3)];
        let da = |l: (i32, i32, i32, i32)| STUECKE.lock().unwrap().1.iter().filter(|s| s.l == l && s.stand == 4711).count();
        let gross = (3, 3, 634, 306);
        for t in teile(634, 306) {
            assert!(stueck_bereiten(gross, Ecken::rund(18), &m, &k, t));
        }
        for i in 0..10 {
            let l = (20 + i, 10, 420 + 8 * i, 240);
            for t in teile(l.2, l.3) {
                assert!(stueck_bereiten(l, Ecken::rund(18), &m, &k, t));
            }
            assert_eq!((da(gross), da(l)), (4, 4), "nach dem kleinen Fenster {i}");
        }
        assert_eq!(da((20, 10, 420, 240)), 0, "das älteste kleine ist gegangen");
    }
}
