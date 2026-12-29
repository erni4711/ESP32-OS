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

use crate::grafik::{Clip, Ecken, Puffer, Zeichner, eckendeckung, mischen565};
use crate::mass::{Lage, Mass};
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::Mutex;

mod form;
mod rand;
pub use form::{Form, Formglas};
use rand::Glasrand;

// H4: Alles hier rechnet in Gerätepunkten. Aufrufer mit einem Puffer in
// anderem Massstab geben logische Punkte an; die öffentlichen Funktionen
// rechnen sie um (`Zeichner::geraet`) und rufen sich selbst auf.

/// Bildschirmpunkt `lage` des Ursprungs von `z` in Gerätepunkten. Steht der
/// Puffer an [`Zeichner::schirm`], zählt seine wirkliche Lage auf dem Display.
fn lage_geraet(z: &Zeichner<'_>, m: Mass, (x, y): (i32, i32)) -> (i32, i32) {
    let k = |v: i32, schirm: i32, o: i32| if v == schirm + o { m.kante(schirm) + m.kante(o) } else { m.kante(v) };
    (k(x, z.schirm.0, z.ox), k(y, z.schirm.1, z.oy))
}

impl Material {
    fn im_mass(&self, m: Mass) -> Material {
        Material { rand: m.laenge(self.rand), brechung: m.laenge(self.brechung), ..*self }
    }
}

fn ecken_im_mass(e: Ecken, m: Mass) -> Ecken {
    Ecken { ol: m.laenge(e.ol), or: m.laenge(e.or), ur: m.laenge(e.ur), ul: m.laenge(e.ul) }
}

/// Schwellen der 4 × 4-Rasterung (0–15).
pub(crate) const BAYER: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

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

/// Rot, Grün und Blau (0–255, wie [`crate::grafik::von565`]) von höchstens 32
/// Punkten zu `s` dazuzählen: alle drei in einem Wort, denn hier läuft das
/// ganze Hintergrundbild durch (am Board 0,9 Millionen Punkte).
#[inline]
fn farbsumme(s: &mut [u32; 3], punkte: &[u16]) {
    // `von565` hängt die obersten Bits unten noch einmal an: getrennt zählen
    let (mut a, mut oben) = (0u32, 0u32);
    for &q in punkte {
        let q = u32::from(q) | u32::from(q) << 16;
        a += q & 0x07E0_F81F;
        oben += q & 0x0600_E01C;
    }
    s[0] += (a >> 11 & 0x3FF) * 8 + (oben >> 13 & 0xFFF);
    s[1] += (a >> 21) * 4 + (oben >> 25);
    s[2] += (a & 0x7FF) * 8 + (oben >> 2 & 0x7FF);
}

/// Was unter dem Glas liegt: ein Ausschnitt des Bildschirms ab (`x`, `y`),
/// in Gerätepunkten.
pub struct Kulisse {
    x: i32,
    y: i32,
    /// Massstab des Bilds, aus dem sie entstand
    mass: Mass,
    /// Verkleinerung des weichen Bilds: 2 = 1/4, 3 = 1/8
    stufe: u32,
    scharf: Puffer,
    /// weich, verkleinert (`stufe`)
    w: usize,
    h: usize,
    weich: Vec<[u8; 3]>,
    /// Stand des Desktops (0 = eine andere Kulisse)
    stand: u32,
}

impl Kulisse {
    /// Nummer des Bilds, wenn es der Hintergrund des Desktops ist: Mit einem
    /// neuen Hintergrund wechselt sie (0 = ein anderes Bild).
    pub fn stand(&self) -> u32 {
        self.stand
    }

    /// Das scharfe Bild, wenn es `gw` × `gh` Gerätepunkte hat und oben links
    /// beginnt ([`crate::gepackt`]).
    pub(crate) fn punkte(&self, gw: usize, gh: usize) -> Option<&[u16]> {
        ((self.scharf.w, self.scharf.h) == (gw, gh) && (self.x, self.y) == (0, 0)).then_some(&self.scharf.px[..])
    }

    /// Das scharfe Bild verkleinert auf `w` × `h` logische Punkte (gemittelt;
    /// Vorschauen).
    pub fn verkleinert(&self, w: usize, h: usize) -> Puffer {
        let mut aus = Puffer::im_mass(w, h, 0, self.mass);
        let (w, h) = (aus.gw(), aus.gh());
        let q = &self.scharf;
        for (y, zeile) in aus.px.chunks_exact_mut(w.max(1)).enumerate() {
            let (y0, y1) = (y * q.h / h, ((y + 1) * q.h / h).max(y * q.h / h + 1).min(q.h));
            for (x, p) in zeile.iter_mut().enumerate() {
                let (x0, x1) = (x * q.w / w, ((x + 1) * q.w / w).max(x * q.w / w + 1).min(q.w));
                let mut s = [0u32; 3];
                for yy in y0..y1 {
                    for q in q.px[yy * q.w + x0..yy * q.w + x1].chunks(32) {
                        farbsumme(&mut s, q);
                    }
                }
                let n = ((y1 - y0) * (x1 - x0)) as u32;
                let m = s.map(|v| (v / n.max(1)) as i32);
                *p = raster565(m[0], m[1], m[2], x as i32, y as i32);
            }
        }
        aus
    }

    /// Weichzeichnen: dreimal Kasten mit Radius `radius` (Bildpunkte), das
    /// kommt einer Glockenkurve sehr nahe. None, wenn der Speicher fehlt.
    pub fn neu(scharf: Puffer, x: i32, y: i32, radius: i32) -> Option<Kulisse> {
        let mass = scharf.mass;
        let (x, y, radius) = (mass.kante(x), mass.kante(y), mass.laenge(radius));
        let scharf = Puffer { w: scharf.gw(), h: scharf.gh(), mass: Mass::EINS, px: scharf.px };
        let stufe = if mass.viertel() >= 8 { 3 } else { 2 };
        // (bei 1/8 genügt jeder zweite Punkt: gemittelt werden immer 4 × 4)
        let (vk, schritt) = (1usize << stufe, 1usize << (stufe - 2));
        let (w, h) = (scharf.w.div_ceil(vk), scharf.h.div_ceil(vk));
        if w == 0 || h == 0 {
            return None;
        }
        // Rot und Blau in einem Wort (je 16 Bit), Grün daneben; Werte mal 16
        let mut a = leeres_feld(w * h)?;
        // Viertelgrösse durch Mitteln
        let feld = Geteilt(a.as_mut_ptr());
        let zeile = |j: usize| {
            let zeilen = &scharf.px[j * vk * scharf.w..((j + 1) * vk).min(scharf.h) * scharf.w];
            // SAFETY: jede Zeile einmal, sie überschneiden sich nicht, und `a`
            // fasst so lange niemand sonst an
            let ziel = unsafe { feld.stueck(j * w, w) };
            for (i, ziel) in ziel.iter_mut().enumerate() {
                let (x0, x1) = (i * vk, ((i + 1) * vk).min(scharf.w));
                // 16 Punkte lassen sich auf einmal zählen: G, R und B haben in
                // `q | q << 16` je genug Platz bis zum nächsten
                let (mut s, mut n) = (0u32, 0u32);
                for z in zeilen.chunks_exact(scharf.w).step_by(schritt) {
                    for &q in z[x0..x1].iter().step_by(schritt) {
                        s += (u32::from(q) | u32::from(q) << 16) & 0x07E0_F81F;
                        n += 1;
                    }
                }
                let (g, r, b) = (s >> 21, s >> 11 & 0x3FF, s & 0x7FF);
                // auf 0–255 gestreckt wie [`von565`], mal 16
                let (r, g, b) = if n == 16 { ((r * 527 + 368) >> 6, (g * 259 + 528) >> 6, (b * 527 + 368) >> 6) } else { ((r * 527 / n + 23) >> 2, (g * 259 / n + 33) >> 2, (b * 527 / n + 23) >> 2) };
                *ziel = (r << 16 | b, g);
            }
        };
        teilen(w * h, h, &|_, zeilen| zeilen.for_each(zeile));
        // (bis 7: die Summen müssen in 16 Bit passen)
        let r = ((radius + vk as i32 / 2) / vk as i32).clamp(1, 7) as usize;
        let lang = w.max(h);
        let mut hilf = leeres_feld(lang * TEILE)?;
        let (feld, hilf) = (Geteilt(a.as_mut_ptr()), Geteilt(hilf.as_mut_ptr()));
        for _ in 0..3 {
            for (linien, naechste, schritt, n) in [(h, w, 1, w), (w, 1, w, h)] {
                teilen(w * h, linien, &|t, reihe| {
                    // SAFETY: Jedes Teil hat seinen eigenen Hilfsstreifen und
                    // seine eigenen Linien des Felds
                    let zeile = unsafe { hilf.stueck(t * lang, lang) };
                    for j in reihe {
                        unsafe { kasten(feld.ab(j * naechste), schritt, n, r, zeile) };
                    }
                });
            }
        }
        let mut weich: Vec<[u8; 3]> = Vec::new();
        weich.try_reserve_exact(w * h).ok()?;
        weich.extend(a.iter().map(|&(rb, g)| [(rb >> 20).min(255) as u8, (g >> 4).min(255) as u8, (rb >> 4 & 0xFFF).min(255) as u8]));
        Some(Kulisse { x, y, mass, stufe, scharf, w, h, weich, stand: 0 })
    }

    /// Teilschritte von einem Punkt des weichen Bilds zum nächsten.
    #[inline]
    fn teile(&self) -> i32 {
        2 << self.stufe
    }

    /// Stelle `v` in Teilschritten: Die Mitte des weichen Punkts i liegt bei
    /// 4 i + 1,5 (bei 1/8: 8 i + 3,5).
    #[inline]
    fn lauf(&self, v: i32, max: usize) -> i32 {
        (v * 2 - (1 << self.stufe) + 1).clamp(0, (max as i32 - 1) * self.teile())
    }

    /// Weiche Farbe am Bildschirmpunkt, zwischen den vier Nachbarn gemittelt
    /// (Ergebnis mal 16).
    #[inline]
    fn weich(&self, x: i32, y: i32) -> [i32; 3] {
        let fein = |v: i32, max: usize| {
            let p = self.lauf(v, max);
            ((p >> (self.stufe + 1)) as usize, p & (self.teile() - 1))
        };
        let ((i, fx), (j, fy)) = (fein(x - self.x, self.w), fein(y - self.y, self.h));
        let voll = self.teile();
        let (i1, j1) = ((i + 1).min(self.w - 1), (j + 1).min(self.h - 1));
        let (a, b) = (&self.weich[j * self.w + i], &self.weich[j * self.w + i1]);
        let (c, d) = (&self.weich[j1 * self.w + i], &self.weich[j1 * self.w + i1]);
        core::array::from_fn(|k| {
            let o = i32::from(a[k]) * (voll - fx) + i32::from(b[k]) * fx;
            let u = i32::from(c[k]) * (voll - fx) + i32::from(d[k]) * fx;
            (o * (voll - fy) + u * fy) >> (2 * self.stufe - 2)
        })
    }

    /// Farbe (mal 16) in Zeile `j`, Spalte `i` des weichen Bilds.
    #[inline(always)]
    fn weich_bei(&self, j: usize, i: usize) -> [i32; 3] {
        self.weich[j * self.w + i].map(|v| i32::from(v) * 16)
    }

    /// Eine Zeile scharfer Punkte ab dem Bildschirmpunkt (`x`, `y`), je über
    /// 3 × 3 gemittelt: Summe mit den Gewichten 1, 2, 1, also in Sechzehnteln,
    /// Grün ab Bit 21, Rot ab 11, Blau ab 0.
    #[inline(never)]
    fn drei_zeilen(&self, ziel: &mut [u32], (x, y): (i32, i32)) {
        let n = ziel.len() + 2;
        let zeile = |y: i32| &self.scharf.px[(y - self.y) as usize * self.scharf.w + (x - self.x - 1) as usize..][..n];
        let mut spalten = zeile(y - 1).iter().zip(zeile(y)).zip(zeile(y + 1)).map(|((&a, &b), &c)| {
            let q = |p: u16| (u32::from(p) | u32::from(p) << 16) & 0x07E0_F81F;
            q(a) + 2 * q(b) + q(c)
        });
        let (Some(mut a), Some(mut b)) = (spalten.next(), spalten.next()) else { return };
        for (z, c) in ziel.iter_mut().zip(spalten) {
            *z = a + 2 * b + c;
            (a, b) = (b, c);
        }
    }

    /// Scharfer Bildpunkt bei (x, y) in logischen Punkten.
    pub fn punkt(&self, x: i32, y: i32) -> u16 {
        self.geraetepunkt(self.mass.kante(x), self.mass.kante(y))
    }

    /// Scharfer Bildpunkt (am Rand der nächste).
    #[inline]
    fn geraetepunkt(&self, x: i32, y: i32) -> u16 {
        let i = (x - self.x).clamp(0, self.scharf.w as i32 - 1) as usize;
        let j = (y - self.y).clamp(0, self.scharf.h as i32 - 1) as usize;
        self.scharf.px[j * self.scharf.w + i]
    }

    /// Untergrund unverändert in den Zeichner (Rechteck in Zeichner-
    /// Koordinaten; `lage` = Bildschirmpunkt des Ursprungs).
    pub fn einsetzen(&self, z: &mut Zeichner<'_>, (x, y, w, h): (i32, i32, i32, i32), lage: (i32, i32)) {
        if !z.p.mass.eins() {
            let lage = lage_geraet(z, z.p.mass, lage);
            return z.geraet(|g, l| self.einsetzen(g, l.kasten(x, y, w, h), lage));
        }
        let s = z.sichtbar(x, y, w, h);
        if s.leer() {
            return;
        }
        z.beruehrt = z.beruehrt.vereinigung(s);
        // Bildschirmpunkt der ersten Spalte
        let sx = s.x0 - z.ox + lage.0;
        let n = (s.x1 - s.x0) as usize;
        for yy in s.y0..s.y1 {
            self.scharfe_zeile(sx, yy - z.oy + lage.1, &mut z.p.px[yy as usize * z.p.w + s.x0 as usize..][..n]);
        }
    }

    /// Scharfe Punkte ab dem Bildschirmpunkt (`sx`, `sy`).
    fn scharfe_zeile(&self, sx: i32, sy: i32, ziel: &mut [u16]) {
        let j = (sy - self.y).clamp(0, self.scharf.h as i32 - 1) as usize;
        let quelle = &self.scharf.px[j * self.scharf.w..][..self.scharf.w];
        match usize::try_from(sx - self.x).ok().and_then(|a| quelle.get(a..a + ziel.len())) {
            Some(q) => ziel.copy_from_slice(q),
            None => ziel.iter_mut().zip(sx..).for_each(|(p, x)| *p = self.geraetepunkt(x, sy)),
        }
    }

    /// Mittlere Helligkeit (0–255) unter einem Rechteck des Bildschirms.
    pub fn helligkeit(&self, (x, y, w, h): (i32, i32, i32, i32)) -> i32 {
        let (x, y, w, h) = Lage { mass: self.mass, ox: 0, oy: 0 }.kasten(x, y, w, h);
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

/// In so viele Teile zerfällt das Weichzeichnen für zwei Kerne.
const TEILE: usize = 8;
/// Ab so vielen Punkten des weichen Bilds lohnt sich der zweite Kern.
const WEICH_AB: usize = 1500;

/// Ein Feld, an dem zwei Kerne zugleich arbeiten, jeder an anderen Stellen.
struct Geteilt<T>(*mut T);

// SAFETY: Wer es benutzt, teilt die Stellen auf ([`teilen`]).
unsafe impl<T: Send> Sync for Geteilt<T> {}

impl<T> Geteilt<T> {
    /// SAFETY: im Feld, und niemand sonst benutzt diese Stellen.
    #[allow(clippy::mut_from_ref)]
    unsafe fn stueck(&self, ab: usize, n: usize) -> &mut [T] {
        unsafe { core::slice::from_raw_parts_mut(self.0.add(ab), n) }
    }

    /// SAFETY: im Feld.
    unsafe fn ab(&self, i: usize) -> *mut T {
        unsafe { self.0.add(i) }
    }
}

fn leeres_feld(n: usize) -> Option<Vec<(u32, u32)>> {
    let mut a = Vec::new();
    a.try_reserve_exact(n).ok()?;
    a.resize(n, (0, 0));
    Some(a)
}

/// `linien` Zeilen oder Spalten in höchstens [`TEILE`] Teile, zu zweit; `f`
/// bekommt die Nummer des Teils und seine Linien.
fn teilen(punkte: usize, linien: usize, f: &(dyn Fn(usize, core::ops::Range<usize>) + Sync)) {
    if punkte < WEICH_AB {
        return f(0, 0..linien);
    }
    crate::zuzweit::verteilen(TEILE, &|t| f(t, linien * t / TEILE..linien * (t + 1) / TEILE));
}

/// Gleitendes Mittel über `2 r + 1` Punkte einer Zeile oder Spalte
/// (`schritt` = Abstand der Punkte), am Rand mit dem Randpunkt fortgesetzt.
///
/// SAFETY: `a` zeigt auf `n` Punkte mit diesem Abstand, die so lange niemand
/// sonst benutzt.
unsafe fn kasten(a: *mut (u32, u32), schritt: usize, n: usize, r: usize, zeile: &mut [(u32, u32)]) {
    for (i, z) in zeile[..n].iter_mut().enumerate() {
        *z = unsafe { *a.add(i * schritt) };
    }
    let zeile = &zeile[..n];
    let b = (2 * r + 1) as u32;
    // Teilen durch b als Malnehmen (Summen höchstens 4080 * 15 < 65536)
    let kehr = 65_536 / b + 1;
    let durch = |v: u32| (v + b / 2) * kehr >> 16;
    // Rot und Blau laufen in einem Wort: Summen passen in 16 Bit, und was
    // dazukommt und weggeht, hebt sich ohne Übertrag auf
    let p = |i: isize| zeile[i.clamp(0, n as isize - 1) as usize];
    let (mut rb, mut g) = (0u32, 0u32);
    for i in -(r as isize)..=r as isize {
        rb += p(i).0;
        g += p(i).1;
    }
    for i in 0..n {
        unsafe { *a.add(i * schritt) = (durch(rb >> 16) << 16 | durch(rb & 0xFFFF), durch(g)) };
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

/// Obere Hälfte des Produkts: am Board ein Befehl.
#[inline(always)]
fn hoch(a: i32, b: i32) -> i32 {
    (i64::from(a) * i64::from(b) >> 32) as i32
}

/// Kühler Ton in [`Ton::lesbar`] (mal 16), im Ganzen so hell wie keiner.
const KUEHL: [i32; 3] = [-8 * 16, 0, 20 * 16];

/// Die Tönung eines Materials, soweit sie im Voraus feststeht. Getönte
/// Farben: 2^28 = 1, kräftige reichen bis zum 1,6fachen.
struct Ton {
    /// getönt = Farbe · `farbe` + ihr Grau · `grau` + `ton`
    farbe: i32,
    grau: i32,
    ton: [i32; 3],
    /// so viel gilt davon, dass Schrift lesbar bleibt (256 = alles; am Rand,
    /// wo die Tönung weniger deckt, weniger)
    teil: i32,
    /// So hell muss (`hell`) oder darf (sonst) eine Farbe sein …
    grenze: i32,
    hell: bool,
    /// … und so weit geht sie sonst zu diesem Ziel hin: 1024stel danach, wie
    /// viel am Quadrat der Helligkeit fehlt (in 128 Schritten).
    quadrat: i32,
    ziel: [i32; 3],
    weg: [u16; 129],
}

impl Ton {
    #[cfg_attr(target_os = "espidf", optimize(size))]
    fn neu(m: &Material, deckung: i32) -> Ton {
        let ton = kanaele(m.ton).map(|t| t * 16);
        let (hell, g) = (helle(&ton), (m.lesbar * 16) as f32);
        // Helles Glas zu dunkel oder dunkles zu hell? Weiss über Schwarz gäbe
        // mattes Grau, darum ein Hauch Blau, gleich hell.
        let blau = if hell > g { KUEHL } else { [0; 3] };
        let weg = |i: usize| {
            let fehlt = i as f32 * (4080.0 * 4080.0 / 128.0);
            let l = (g * g + if hell > g { -fehlt } else { fehlt }).max(0.0).sqrt();
            if hell == g { 0 } else { ((g - l) * 1024.0 / (hell - l)) as u16 }
        };
        let durch = 256 - deckung;
        Ton {
            // (65793 = 2^28 / 4080)
            farbe: m.saettigung * durch * 257 >> 8,
            grau: (256 - m.saettigung) * durch * 257 >> 10,
            ton: ton.map(|t| t * deckung * 257),
            teil: deckung.min(m.deckung) * 256 / m.deckung.max(1),
            // (hell: halb so fein, siehe `lesbar`)
            grenze: if m.lesbar == 0 { i32::MIN } else { m.lesbar << if hell > g { 19 } else { 20 } },
            hell: m.lesbar == 0 || hell > g,
            quadrat: if m.lesbar == 0 { i32::MIN / 2 } else { 0 } + (g * g * (268_435_456.0 / 4080.0 / 4080.0)) as i32,
            ziel: core::array::from_fn(|n| (ton[n] + blau[n]) * 65_793),
            weg: core::array::from_fn(weg),
        }
    }

    /// Untergrund `c` (mal 16), kräftiger, getönt und hell (dunkel) genug.
    #[inline(always)]
    fn toenen(&self, c: [i32; 3]) -> [i32; 3] {
        let grau = (c[0] * 77 + c[1] * 150 + c[2] * 29 >> 6) * self.grau;
        self.lesbar(core::array::from_fn(|n| c[n] * self.farbe + grau + self.ton[n]), self.teil).0
    }

    /// Getönte Farbe `c`, wo nötig weiter zur Tönung hin
    /// ([`Material::lesbar`]). Dazu: Kann sie unter 0 oder über 1 sein?
    #[inline(always)]
    fn lesbar(&self, c: [i32; 3], teil: i32) -> ([i32; 3], bool) {
        // (unter null sind die oberen Bits gesetzt)
        let [r, g, b] = c;
        let raus = (r | g | b) as u32 >> 28 != 0;
        // Meist reicht es. Das zeigt schon das Mittel der Kanäle: So hell ist
        // eine Farbe mindestens, höchstens so hell wie ihr hellster.
        // (Anteile 54, 183 und 18 von 256)
        if !raus && if self.hell { hoch(r, 54 << 23) + hoch(g, 183 << 23) + hoch(b, 18 << 23) >= self.grenze } else { r.max(g).max(b) <= self.grenze } {
            return (c, false);
        }
        let mut u = c.map(|v| v >> 18);
        if raus {
            u = u.map(|v| v.clamp(0, 1023));
        }
        let l = u[0] * u[0] * 54 + u[1] * u[1] * 183 + u[2] * u[2] * 19 - self.quadrat;
        let fehlt = if self.hell { -l } else { l };
        if fehlt <= 0 {
            return (c, raus);
        }
        let i = (fehlt >> 21 & 127) as usize;
        let (von, bis) = (i32::from(self.weg[i]), i32::from(self.weg[i + 1]));
        let a = (von + ((bis - von) * (fehlt >> 13 & 255) >> 8)) * teil >> 8;
        // (das Ziel liegt für Blau über 1)
        (core::array::from_fn(|n| c[n] + (self.ziel[n] - c[n] >> 10) * a), true)
    }
}

/// Was über die Tönung kommt (Farbe, Deckung in 256steln), als Teil der
/// Umrechnung in die Einheiten der Gruppen von [`Reihen`].
struct Dazu {
    mal: [i32; 3],
    dazu: [i32; 3],
}

impl Dazu {
    fn neu((farbe, deckung): (u32, i32)) -> Dazu {
        let oben = kanaele(farbe);
        let mal = |n: usize| (256 - deckung) * [1984, 2016, 496][n];
        Dazu { mal: core::array::from_fn(mal), dazu: core::array::from_fn(|n| oben[n] * deckung * Self::VOLL[n] / 65_280) }
    }

    const VOLL: [i32; 3] = [31 << 10, 63 << 9, 31 << 8];

    #[inline(always)]
    fn auf(&self, c: [i32; 3]) -> [i32; 3] {
        core::array::from_fn(|n| (hoch(c[n], self.mal[n]) + self.dazu[n]).clamp(0, Self::VOLL[n]))
    }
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

/// x hoch 1,7 für 0 bis 1, auf ein Millionstel genau. In den Ecken wird es
/// je Punkt gebraucht, und `powf` kostet am Board um die 400 Takte.
const fn hoch17(x: f32) -> f32 {
    if x < 1e-6 {
        return 0.0;
    }
    // x = m · 2^e mit m um 1; ln m aus der Reihe für artanh
    let bits = x.to_bits() as i32 - 0x3F35_04F3;
    let e = bits >> 23;
    let m = f32::from_bits((x.to_bits() as i32 - (e << 23)) as u32);
    let s = (m - 1.0) / (m + 1.0);
    let q = s * s;
    let ln = 2.0 * s * (1.0 + q * (0.333_333_34 + q * (0.2 + q * (0.142_857_15 + q * 0.111_111_11))));
    let y = (e as f32 + ln * core::f32::consts::LOG2_E) * 1.7;
    // 2^y = 2^n · e^r mit r um 0
    let n = (y - 0.5) as i32;
    let r = (y - n as f32) * core::f32::consts::LN_2;
    let p = 1.0 + r * (1.0 + r * (0.5 + r * (0.166_666_67 + r * (0.041_666_668 + r * (0.008_333_334 + r * 0.001_388_889)))));
    p * f32::from_bits(((n + 127) << 23) as u32)
}

/// Rand vorrechnen: `rand` Punkte Wölbung, `saum` Punkte bis zum glatten
/// Inneren, je Punkt vier Stufen.
fn randstufen(m: &Material, rand: i32, saum: i32, mass: Mass) -> Vec<Randstufe> {
    let f = mass.faktor();
    (0..=saum * 4)
        .map(|i| {
            let t = i as f32 / 4.0;
            let u = if rand > 0 { (1.0 - t / rand as f32).clamp(0.0, 1.0) } else { 0.0 };
            let weg = (u * 1.15).min(1.0);
            // ab hier in logischen Punkten: Schein, Kante, dunkle Linie
            let t = t / f;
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

/// Acht Zahlen, ausgerichtet für die Vektorbefehle des Prozessors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C, align(16))]
pub struct Acht(pub [i16; 8]);

impl Acht {
    /// Dieselben Zahlen am Stück.
    pub fn flach(v: &[Acht]) -> &[i16] {
        // SAFETY: `Acht` ist nichts als acht Zahlen hintereinander.
        unsafe { core::slice::from_raw_parts(v.as_ptr().cast(), v.len() * 8) }
    }

    pub fn flach_mut(v: &mut [Acht]) -> &mut [i16] {
        // SAFETY: wie [`Acht::flach`].
        unsafe { core::slice::from_raw_parts_mut(v.as_mut_ptr().cast(), v.len() * 8) }
    }

    /// Zahlen einer Gruppenreihe als Punkte.
    fn punkte(v: &[Acht]) -> &[u16] {
        // SAFETY: wie [`Acht::flach`]; jede Zahl ist auch ein Punkt.
        unsafe { core::slice::from_raw_parts(v.as_ptr().cast(), v.len() * 8) }
    }

    pub(crate) fn punkte_mut(v: &mut [Acht]) -> &mut [u16] {
        // SAFETY: wie [`Acht::punkte`].
        unsafe { core::slice::from_raw_parts_mut(v.as_mut_ptr().cast(), v.len() * 8) }
    }

    /// Punkte ab einer durch 16 teilbaren Adresse als Achtergruppen.
    pub fn gruppen(p: &[u16]) -> &[Acht] {
        assert!((p.as_ptr() as usize).is_multiple_of(16));
        // SAFETY: ausgerichtet (eben geprüft), und jede Zahl ist gültig.
        unsafe { core::slice::from_raw_parts(p.as_ptr().cast(), p.len() / 8) }
    }

    /// Dasselbe zum Schreiben.
    pub fn gruppen_mut(p: &mut [u16]) -> &mut [Acht] {
        assert!((p.as_ptr() as usize).is_multiple_of(16));
        // SAFETY: ausgerichtet (eben geprüft), und jede Zahl ist gültig.
        unsafe { core::slice::from_raw_parts_mut(p.as_mut_ptr().cast(), p.len() / 8) }
    }
}

pub(crate) const NULL: Acht = Acht([0; 8]);

/// H6: Die Schleifen, in denen Glas, Schatten und Übergänge entstehen. Die
/// Firmware setzt hier ihre Fassung mit Vektorbefehlen ein (rund 4 statt 40 Takte je
/// Punkt); sie rechnet Bit für Bit dasselbe wie [`EINZELN`].
pub struct Vektor {
    /// `ziel` = `a` + (`b` − `a`) · `f` / 16
    pub mitte: fn(ziel: &mut [Acht], a: &[Acht], b: &[Acht], f: i16),
    /// Punkte zu `gruppen` Gruppen aus `knoten` (je 6 Zahlen, siehe
    /// [`Reihen`]); eine Gruppe hat 8 Punkte (`acht`) oder 4. Tafel:
    /// [`tafel`].
    pub punkte: fn(ziel: &mut [Acht], knoten: &[Acht], tafel: &[Acht; 8], gruppen: usize, acht: bool),
    /// Von jedem Farbanteil der Punkte bleiben `bleibt`/32 (0 bis 32).
    pub abdunkeln: fn(punkte: &mut [Acht], bleibt: &[Acht]),
    /// Dasselbe für viele Zeilen, jede `breit` Gruppen nach der vorigen und
    /// `gruppen` lang. `spalten`: `bleibt` nennt vier Zeilen Gruppe für
    /// Gruppe, danach beginnt es von vorn. Sonst nennt es je Zeile eine
    /// Gruppe, die in ihr überall gilt.
    pub abdunkeln_feld: fn(punkte: &mut [Acht], breit: usize, gruppen: usize, bleibt: &[Acht], spalten: bool),
    /// `achtel` (1 bis 7) von acht Teilen `oben` über die Punkte in `ziel`,
    /// aus denselben Mittelwerten wie [`crate::grafik::mischen_zeile`].
    pub mischen: fn(ziel: &mut [Acht], oben: &[Acht], feld: Feld, achtel: u32),
    /// Punkte aus `oben` nach `ziel`, ausser denen mit der Farbe `frei`.
    pub ueberlegen: fn(ziel: &mut [Acht], oben: &[Acht], feld: Feld, frei: u16),
    /// Punkte aus `oben` nach `ziel`, wo in `bits` eine Eins steht (je Gruppe
    /// ein Byte, das unterste Bit zuerst).
    pub maskiert: fn(ziel: &mut [Acht], oben: &[Acht], bits: &[u32]),
    /// `a` (0 bis 32) von 32 Teilen `oben` über die Punkte in `ziel`, je Punkt
    /// genau [`crate::grafik::mischen565`].
    pub anteil: fn(ziel: &mut [Acht], oben: &[Acht], a: u32),
}

/// Zeilen eines Bilds, in Achtergruppen: Abstand von einer zur nächsten,
/// Länge, Anzahl.
pub type Feld = (usize, usize, usize);

/// Die Zeilen eines [`Feld`]s, einzeln.
fn zeilen<'a>(ziel: &'a mut [Acht], oben: &'a [Acht], (breit, gruppen, n): Feld) -> impl Iterator<Item = (&'a mut u16, u16)> {
    let paare = ziel.chunks_mut(breit.max(1)).zip(oben.chunks(breit.max(1))).take(n);
    paare.flat_map(move |(z, o)| Acht::punkte_mut(&mut z[..gruppen]).iter_mut().zip(Acht::punkte(&o[..gruppen]).iter().copied()))
}

pub static VEKTOR: std::sync::OnceLock<Vektor> = std::sync::OnceLock::new();

/// Die Fassung, die hier gilt.
pub fn vektor() -> &'static Vektor {
    VEKTOR.get().unwrap_or(&EINZELN)
}

/// Dasselbe Zahl für Zahl (PC; am Board zum Prüfen).
pub static EINZELN: Vektor = Vektor {
    mitte: |ziel, a, b, f| {
        for ((z, a), b) in ziel.iter_mut().zip(a).zip(b) {
            for ((z, &a), &b) in z.0.iter_mut().zip(&a.0).zip(&b.0) {
                *z = a + ((i32::from(b - a) * i32::from(f)) >> 4) as i16;
            }
        }
    },
    punkte: |ziel, knoten, tafel, gruppen, acht| {
        let n = if acht { 8 } else { 4 };
        assert!(knoten.len() * 8 >= gruppen * 6 && ziel.len() * 8 >= gruppen * n);
        let zahl = |i: usize| knoten[i / 8].0[i % 8];
        for g in 0..gruppen {
            let [r, dr, gr, dg, b, db] = core::array::from_fn(|i| zahl(g * 6 + i));
            for d in 0..n {
                let wert = |a: i16, s: i16, t: usize| (i32::from(a) + i32::from(s) * d as i32 + i32::from(tafel[t].0[d])) as u32;
                let i = g * n + d;
                ziel[i / 8].0[i % 8] = (wert(r, dr, 0) << 1 & 0xF800 | wert(gr, dg, 2) >> 4 & 0x07E0 | wert(b, db, 4) >> 8 & 0x1F) as i16;
            }
        }
    },
    abdunkeln: |punkte, bleibt| {
        for (p, m) in punkte.iter_mut().zip(bleibt) {
            for (p, &m) in p.0.iter_mut().zip(&m.0) {
                *p = crate::grafik::mischen565(*p as u16, 0, 32 - m as u32) as i16;
            }
        }
    },
    abdunkeln_feld: |punkte, breit, gruppen, bleibt, spalten| {
        for (i, zeile) in punkte.chunks_mut(breit).enumerate().take(if spalten { usize::MAX } else { bleibt.len() }) {
            for (j, p) in zeile.iter_mut().enumerate().take(gruppen) {
                let m = if spalten { bleibt[(i & 3) * gruppen + j] } else { bleibt[i] };
                (EINZELN.abdunkeln)(core::slice::from_mut(p), &[m]);
            }
        }
    },
    mischen: |ziel, oben, (breit, gruppen, n), achtel| {
        for (z, o) in ziel.chunks_mut(breit.max(1)).zip(oben.chunks(breit.max(1))).take(n) {
            crate::grafik::zeile_einzeln(Acht::punkte_mut(&mut z[..gruppen]), Acht::punkte(&o[..gruppen]), achtel);
        }
    },
    ueberlegen: |ziel, oben, feld, frei| zeilen(ziel, oben, feld).filter(|(_, o)| *o != frei).for_each(|(z, o)| *z = o),
    maskiert: |ziel, oben, bits| {
        for (i, (z, o)) in ziel.iter_mut().zip(oben).enumerate().take(4 * bits.len()) {
            let b = bits[i / 4] >> (i % 4 * 8);
            z.0.iter_mut().zip(o.0).enumerate().filter(|(j, _)| b >> j & 1 != 0).for_each(|(_, (z, o))| *z = o);
        }
    },
    anteil: |ziel, oben, a| crate::grafik::zeile_anteil(Acht::punkte_mut(ziel), Acht::punkte(oben), a),
};

/// Mischt `v.anteil` jeden Anteil wie [`EINZELN`]? Dazu die Zeit für eine
/// Zeile von 1280 Punkten mit `v` und einzeln (ns).
pub fn anteil_pruefen(v: &Vektor, uhr: fn() -> u64) -> (bool, [u64; 2]) {
    let mut z = 0x2468_ACE1u32;
    let mut zahlen = || {
        let mut zahl = |i: usize| {
            z = z.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            // auch die Grenzen: alles, nichts und einzelne Farbanteile
            [(z >> 12) as i16, -1, 0, 0x07E0, 0xF81Fu16 as i16, (z >> 9) as i16][i % 6]
        };
        (0..160).map(|g| Acht(core::array::from_fn(|i| zahl(g * 11 + i * 5)))).collect::<Vec<Acht>>()
    };
    let (unten, oben) = (zahlen(), zahlen());
    let mut zeiten = [0; 2];
    let gleich = (0..=32).all(|a| {
        let mut aus = [unten.clone(), unten.clone()];
        for ((v, aus), zeit) in [v, &EINZELN].into_iter().zip(&mut aus).zip(&mut zeiten) {
            let von = uhr();
            (v.anteil)(aus, &oben[..], a);
            *zeit = uhr() - von;
        }
        aus[0] == aus[1]
    });
    (gleich, zeiten)
}

/// Rechnet `v` dasselbe wie [`EINZELN`]? Dazu die Zeit für zehn Zeilen von
/// 1280 Punkten mit `v` und einzeln (ns; `uhr` in ns). Mehr Zeilen prüften
/// nichts weiter und hielten den Start auf (hundert: 36 ms).
pub fn pruefen(v: &Vektor, uhr: fn() -> u64) -> (bool, [u64; 2]) {
    const GRUPPEN: usize = 160;
    const N: usize = GRUPPEN * 6 / 8;
    let mut z = 0x1234_5678u32;
    let mut zufall = |bis: i32| {
        z = z.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (z >> 8) as i32 % (bis + 1)
    };
    // Knoten, wie sie `Reihen::knoten` liefert, bis an die Grenzen
    let mut reihe = || {
        let mut aus = vec![NULL; N];
        let mut a = [0, 0, 0];
        for i in 0..GRUPPEN * 3 {
            let voll = [31_744, 32_256, 7_936][i % 3];
            let b = match i % 7 { 0 => 0, 1 => voll, _ => zufall(voll) };
            let d = b - a[i % 3];
            aus[i * 2 / 8].0[i * 2 % 8] = (a[i % 3] + (d >> 4)) as i16;
            aus[(i * 2 + 1) / 8].0[(i * 2 + 1) % 8] = (d >> 3) as i16;
            a[i % 3] = b;
        }
        aus
    };
    let (a, b) = (reihe(), reihe());
    let mut zeiten = [0; 2];
    let mut gleich = true;
    let mut aus = [(vec![NULL; N], vec![NULL; GRUPPEN]), (vec![NULL; N], vec![NULL; GRUPPEN])];
    for (v, (aus, zeit)) in [v, &EINZELN].into_iter().zip(aus.iter_mut().zip(&mut zeiten)) {
        let von = uhr();
        for i in 90..100 {
            (v.mitte)(&mut aus.0, &a, &b, i % 16);
            (v.punkte)(&mut aus.1, &aus.0, &tafel(i32::from(i), i32::from(i) / 4), GRUPPEN, true);
        }
        *zeit = uhr() - von;
    }
    gleich &= aus[0] == aus[1];
    for f in 0..16 {
        for (v, aus) in [v, &EINZELN].into_iter().zip(&mut aus) {
            (v.mitte)(&mut aus.0, &a, &b, f);
            let n = if f % 2 == 0 { GRUPPEN } else { GRUPPEN - f as usize };
            (v.punkte)(&mut aus.1, &aus.0, &tafel(i32::from(f), i32::from(f) / 4), n, f % 3 != 0);
        }
        gleich &= aus[0] == aus[1];
    }
    // Abdunkeln: jede Deckung, alle Farben
    let mut zahlen = |bis: i32| (0..GRUPPEN).map(|_| Acht(core::array::from_fn(|_| zufall(bis) as i16))).collect::<Vec<Acht>>();
    let (punkte, bleibt) = (zahlen(0xFFFF), zahlen(32));
    let dunkel = [v, &EINZELN].map(|v| {
        let mut p = punkte.clone();
        (v.abdunkeln)(&mut p, &bleibt);
        p
    });
    gleich &= dunkel[0] == dunkel[1];
    // … und als Feld: 10 Zeilen zu 16 Gruppen, davon 5 ab der dritten
    for spalten in [false, true] {
        let [a, b] = [v, &EINZELN].map(|v| {
            let mut p = punkte.clone();
            (v.abdunkeln_feld)(&mut p[3..], 16, 5, if spalten { &bleibt[..20] } else { &bleibt[..10] }, spalten);
            p
        });
        gleich &= a == b;
    }
    // Übergänge: alle Achtel
    let oben = zahlen(0xFFFF);
    // Seiten: jedes Muster aus acht Punkten
    let bits: Vec<u32> = (0..GRUPPEN as u32 / 4).map(|i| (i * 4 | (i * 4 + 1) << 8 | (i * 4 + 2) << 16 | (i * 4 + 3) << 24) ^ 0xA500_0000).collect();
    let [a, b] = [v, &EINZELN].map(|v| {
        let mut p = punkte.clone();
        (v.maskiert)(&mut p[1..], &oben, &bits);
        p
    });
    gleich &= a == b;
    // Rollen: vieles frei, manches nicht
    let ring: Vec<Acht> = oben.iter().map(|a| Acht(a.0.map(|c| if c & 5 == 0 { 0xF81Fu16 as i16 } else { c }))).collect();
    // (eine lange Zeile, viele kurze)
    for feld in [(GRUPPEN, GRUPPEN, 1), (16, 5, 10), (8, 8, 20)] {
        for achtel in 0..8 {
            let [a, b] = [v, &EINZELN].map(|v| {
                let mut p = punkte.clone();
                if achtel == 0 { (v.ueberlegen)(&mut p, &ring, feld, 0xF81F) } else { (v.mischen)(&mut p, &oben, feld, achtel) }
                p
            });
            gleich &= a == b;
        }
    }
    (gleich, zeiten)
}

/// Festwerte für [`Vektor::punkte`], in der Reihenfolge des Gebrauchs:
/// Schwellen und Maske für Rot, Grün, Blau, dann die Stufen 0–7 (mal 16) und
/// Eins. `x`, `y`: Bildschirmpunkt, bei dem eine Gruppe beginnt.
fn tafel(x: i32, y: i32) -> [Acht; 8] {
    let t = |mal: i16| Acht(core::array::from_fn(|i| i16::from(BAYER[(y & 3) as usize][(x + i as i32 & 3) as usize]) * mal + mal / 2));
    [t(64), Acht([0xF800u16 as i16; 8]), t(32), Acht([0x7E00; 8]), t(16), Acht([0x01F0; 8]), Acht(core::array::from_fn(|i| i as i16 * 16)), Acht([1; 8])]
}

/// [`tafel`] für vier Zeilen.
#[cfg_attr(target_os = "espidf", optimize(size))]
#[inline(never)]
fn tafeln_fuellen(ziel: &mut [[Acht; 8]; 4], x: i32) {
    for (y, z) in ziel.iter_mut().enumerate() {
        *z = tafel(x, y as i32);
    }
}

/// Getönter weicher Untergrund am Stück, Zeile für Zeile. Die Tönung ist
/// fast eine gerade Funktion der Farbe: Es genügt, sie an den Punkten des
/// weichen Bilds zu rechnen (alle 4 bzw. 8 Punkte, waagrecht wie senkrecht)
/// und dazwischen zu gehen.
///
/// Zwischen zwei weichen Punkten liegt eine Gruppe. Zu ihr gehören sechs
/// Zahlen: Rot, Grün, Blau an ihrem ersten Punkt und je der Schritt zum
/// nächsten; Rot voll = 31 · 1024, Grün = 63 · 512, Blau = 31 · 256.
struct Reihen<'a> {
    k: &'a Kulisse,
    /// erster Bildschirmpunkt und erste Gruppe
    x: i32,
    ab: i32,
    gruppen: usize,
    /// weiche Zeilen, die in `oben` und `unten` stehen
    da: Option<(usize, usize)>,
    oben: Vec<Acht>,
    unten: Vec<Acht>,
    mitte: Vec<Acht>,
    px: Vec<Acht>,
    /// [`tafel`] für vier Zeilen, dann beginnt sie von vorn
    tafeln: [[Acht; 8]; 4],
}

/// Die sechs Zahlen einer Gruppe, die von der Farbe `a` zu `b` geht.
#[inline(always)]
fn gruppe(ziel: &mut [i16], a: [i32; 3], b: [i32; 3], stufe: u32) {
    for (z, (a, b)) in ziel.chunks_exact_mut(2).zip(a.into_iter().zip(b)) {
        let d = b - a;
        (z[0], z[1]) = ((a + (d >> (stufe + 1))) as i16, (d >> stufe) as i16);
    }
}

impl<'a> Reihen<'a> {
    /// Für `n` Punkte ab dem Bildschirmpunkt `x`.
    fn neu(k: &'a Kulisse, x: i32, n: i32) -> Self {
        let ab = Self::gruppe(k, x);
        let gruppen = (Self::gruppe(k, x + n.max(1) - 1) - ab + 1) as usize;
        let leer = |n: usize| vec![NULL; n];
        let z = (gruppen * 6).div_ceil(8);
        let mut tafeln = [[NULL; 8]; 4];
        tafeln_fuellen(&mut tafeln, Self::anfang(k, ab));
        Reihen { k, x, ab, gruppen, da: None, oben: leer(z), unten: leer(z), mitte: leer(z), px: leer((gruppen << k.stufe).div_ceil(8)), tafeln }
    }

    /// Bildschirmpunkt, bei dem die Gruppe `ab` beginnt.
    fn anfang(k: &Kulisse, ab: i32) -> i32 {
        (ab << k.stufe) - (1 << k.stufe >> 1) + k.x
    }

    /// Gruppe `g` liegt zwischen den weichen Punkten g − 1 und g; vor dem
    /// ersten und nach dem letzten bleibt die Farbe stehen.
    fn gruppe(k: &Kulisse, x: i32) -> i32 {
        (x - k.x + (1 << k.stufe >> 1)) >> k.stufe
    }

    /// `farbe(i)`: Farbe am weichen Punkt `i` in den Einheiten der Gruppen.
    fn knoten(ziel: &mut [Acht], ab: i32, gruppen: usize, k: &Kulisse, mut farbe: impl FnMut(usize) -> [i32; 3]) {
        let letzter = k.w as i32 - 1;
        let mut a = farbe((ab - 1).clamp(0, letzter) as usize);
        for (ziel, g) in Acht::flach_mut(ziel).chunks_exact_mut(6).zip(ab..ab + gruppen as i32) {
            // (vor dem ersten und nach dem letzten bleibt sie)
            let b = if g >= 1 && g <= letzter { farbe(g as usize) } else { a };
            gruppe(ziel, a, b, k.stufe);
            a = b;
        }
    }

    /// Punkte ab `x + von` aus den Zahlen in `mitte`.
    fn malen(&mut self, y: i32, von: i32, ziel: &mut [u16]) {
        let k = self.k;
        let anfang = Self::anfang(k, self.ab);
        let v = VEKTOR.get().unwrap_or(&EINZELN);
        // nur die Gruppen, die es braucht (vier belegen drei `Acht`)
        let ab = (self.x + von - anfang) as usize;
        let g = ab >> k.stufe & !3;
        let gruppen = (ab + ziel.len()).div_ceil(1 << k.stufe) - g;
        (v.punkte)(&mut self.px, &self.mitte[g / 4 * 3..], &self.tafeln[(y & 3) as usize], gruppen, k.stufe == 3);
        // SAFETY: `Acht` sind acht 16-Bit-Zahlen ohne Lücke; jede ist auch
        // ein gültiger u16.
        let px = unsafe { core::slice::from_raw_parts(self.px.as_ptr().cast::<u16>(), self.px.len() * 8) };
        ziel.copy_from_slice(&px[ab - (g << k.stufe)..][..ziel.len()]);
    }

    /// Bildschirmzeile `y` ab dem Punkt `x + von`; `ton` tönt eine Farbe (mal
    /// 16, Ergebnis in den Einheiten der Gruppen) und muss für alle Zeilen
    /// dieselbe sein.
    fn zeile(&mut self, y: i32, von: i32, ton: &impl Fn([i32; 3]) -> [i32; 3], ziel: &mut [u16]) {
        let k = self.k;
        self.knoten_aus(y, &|j| move |i| ton(k.weich_bei(j, i)));
        self.malen(y, von, ziel);
    }

    /// Wie [`Reihen::zeile`] mit Glanz.
    fn zeile_je(&mut self, y: i32, von: i32, ton: &Glanzton, ziel: &mut [u16]) {
        self.knoten_je(y, ton);
        self.malen(y, von, ziel);
    }

    /// Nur die Zahlen der Gruppen in der Zeile `y`, noch keine Punkte.
    fn knoten_je(&mut self, y: i32, ton: &Glanzton) {
        self.knoten_aus(y, &|j| ton.zeile(j));
    }

    /// Dasselbe; `farbe` nennt sie zu Zeile und dann Spalte des weichen Bilds.
    fn knoten_aus<F: Fn(usize) -> [i32; 3]>(&mut self, y: i32, farbe: &impl Fn(usize) -> F) {
        let k = self.k;
        let p = k.lauf(y - k.y, k.h);
        let (j, f) = ((p >> (k.stufe + 1)) as usize, (p & (k.teile() - 1)) << (3 - k.stufe));
        let j1 = (j + 1).min(k.h - 1);
        if self.da != Some((j, j1)) {
            let rechnen = |ziel: &mut [Acht], j: usize| Self::knoten(ziel, self.ab, self.gruppen, k, farbe(j));
            // (von oben nach unten: die untere wird zur oberen)
            if self.da.is_some_and(|d| d.1 == j) {
                core::mem::swap(&mut self.oben, &mut self.unten);
            } else {
                rechnen(&mut self.oben, j);
            }
            rechnen(&mut self.unten, j1);
            self.da = Some((j, j1));
        }
        (VEKTOR.get().unwrap_or(&EINZELN).mitte)(&mut self.mitte, &self.oben, &self.unten, f as i16);
    }
}

/// Glas in Form einer Maske, z. B. einer grossen Ziffer: `form` = Deckung
/// 0–15 je Punkt, zeilenweise, `b` × `h` ab (`x`, `y`).
///
/// Bei anderem Massstab ist `form` in Gerätepunkten (so liefert sie
/// [`crate::glatt::maske`]), `b` × `h` ebenso, (`x`, `y`) logisch.
pub fn maske(z: &mut Zeichner<'_>, (x, y, b, h): (i32, i32, i32, i32), form: &[u8], m: &Material, k: &Kulisse, lage: (i32, i32)) {
    if !z.p.mass.eins() {
        let (mass, lage) = (z.p.mass, lage_geraet(z, z.p.mass, lage));
        return z.geraet(|g, l| maske(g, (l.x(x), l.y(y), b, h), form, &m.im_mass(mass), k, lage));
    }
    let sicht = z.sichtbar(x, y, b, h);
    if sicht.leer() || form.len() < (b * h) as usize {
        return;
    }
    z.beruehrt = z.beruehrt.vereinigung(sicht);
    let saum = m.rand.max(k.mass.laenge(10));
    let rand = Glasrand::neu(k, m, (m.rand, saum), (x + lage.0, y + lage.1, b, h), false);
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
            let p = rand.maskenpunkt(
                p,
                (bei(u, v) / 5.0 - 0.5).max(0.0),
                || {
                    // Richtung nach aussen: dorthin wird der Abstand kleiner
                    // (über zwei Punkte gemessen, das glättet die Stufen)
                    let gx = bei(u - 2, v) - bei(u + 2, v) + bei(u - 1, v) - bei(u + 1, v);
                    let gy = bei(u, v - 2) - bei(u, v + 2) + bei(u, v - 1) - bei(u, v + 1);
                    let l = (gx * gx + gy * gy).sqrt();
                    if l > 0.5 { (gx / l, gy / l) } else { (0.0, 0.0) }
                },
                glanz,
            );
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
    if !z.p.mass.eins() {
        let (mass, lage) = (z.p.mass, lage_geraet(z, z.p.mass, lage));
        return z.geraet(|g, u| {
            let (fl, t) = (u.kasten(l.0, l.1, l.2, l.3), u.kasten(l.0.saturating_add(teil.0), l.1.saturating_add(teil.1), teil.2, teil.3));
            flaeche_teil(g, fl, ecken_im_mass(e, mass), &m.im_mass(mass), k, lage, (t.0 - fl.0, t.1 - fl.1, t.2, t.3));
        });
    }
    let Some(teil) = teil_im_umriss(l, teil) else { return };
    if !aus_stuecken(z, l, e, m, k, lage, teil) {
        // (das glatte Innere für sich: halb so viel Arbeit)
        let loch = loch((l.2, l.3), e, m, k.mass, teil);
        for r in ring(teil, loch) {
            z.nur((l.0 + r.0, l.1 + r.1, r.2, r.3), |z| flaeche_rechnen(z, l, e, m, k, lage));
        }
        if let Some(loch) = loch {
            z.beruehrt = z.beruehrt.vereinigung(z.sichtbar(l.0 + loch.0, l.1 + loch.1, loch.2, loch.3));
            inneres_rechnen(z, l, m, k, lage, loch);
        }
    }
}

/// Z95: fertige Glasflächen über dem Hintergrund des Desktops (Taskleiste,
/// Seitenleisten, Karten, Widgets): Ihr gewölbter Rand ist teuer zu rechnen
/// (Seitenleiste der Einstellungen am Board 38 ms), sieht an derselben Stelle
/// aber immer gleich aus. Gemerkt wird nur er: Das Innere ist mit
/// [`Reihen`] so schnell gerechnet wie aus dem PSRAM kopiert und machte aus
/// 90 KB für einen Rahmen 250.
struct Stueck {
    stand: u32,
    /// Lage auf dem Schirm, und welcher Teil davon
    l: (i32, i32, i32, i32),
    teil: (i32, i32, i32, i32),
    e: Ecken,
    m: Material,
    /// Kästen (Lage in der Fläche) mit ihren Punkten
    kaesten: Vec<((i32, i32, i32, i32), Vec<u16>)>,
    zuletzt: u32,
}

impl Stueck {
    /// Teil eines Fensterrahmens (sonst eine ganze Fläche)?
    fn rahmen(&self) -> bool {
        self.teil != (0, 0, self.l.2, self.l.3)
    }

    fn punkte(&self) -> usize {
        self.kaesten.iter().map(|k| k.1.len()).sum()
    }
}

/// Breite der Wölbung und des ganzen Saums einer Fläche `w` × `h`; weiter
/// innen ist nichts mehr zu rechnen als weicher Untergrund.
fn saumbreite(m: &Material, (w, h): (i32, i32), mass: Mass) -> (i32, i32) {
    let rand = m.rand.min(w.min(h) / 2 - 1).max(0);
    (rand, rand.max(if m.licht > 0 { mass.laenge(12) } else { 0 }).min(w / 2).min(h / 2))
}

/// Das glatte Innere einer Fläche `w` × `h` innerhalb von `teil`, wenn es
/// sich lohnt, es wegzulassen.
fn loch((w, h): (i32, i32), e: Ecken, m: &Material, mass: Mass, (tx, ty, tw, th): (i32, i32, i32, i32)) -> Option<(i32, i32, i32, i32)> {
    let saum = saumbreite(m, (w, h), mass).1;
    let b = saum.max(e.max());
    let (x, y) = (b.max(tx), saum.max(ty));
    let (lw, lh) = ((w - b).min(tx + tw) - x, (h - saum).min(ty + th) - y);
    (lw >= 32 && lh > 0).then_some((x, y, lw, lh))
}

/// `teil` ohne `loch`: oben, links, rechts, unten.
fn ring((tx, ty, tw, th): (i32, i32, i32, i32), loch: Option<(i32, i32, i32, i32)>) -> impl Iterator<Item = (i32, i32, i32, i32)> {
    let (lx, ly, lw, lh) = loch.unwrap_or((tx, ty + th, tw, 0));
    [(tx, ty, tw, ly - ty), (tx, ly, lx - tx, lh), (lx + lw, ly, tx + tw - lx - lw, lh), (tx, ly + lh, tw, ty + th - ly - lh)].into_iter().filter(|k| k.2 > 0 && k.3 > 0)
}

static STUECKE: Mutex<(u32, Vec<Stueck>)> = Mutex::new((0, Vec::new()));
/// Höchstens so viele Punkte je Stück und zusammen (bei Massstab 2 viermal
/// so viele: 240 und 480 KB).
const STUECK_PUNKTE: usize = 30_000;
const STUECKE_PUNKTE: usize = 60_000;
/// Fensterrahmen für sich: zwei Grössen, je aktiv und inaktiv (in voller
/// Grösse 11 500 Punkte).
const RAHMEN_PUNKTE: usize = 50_000;
/// So viel vom System-Heap bleibt ausser dessen Reserve frei, wenn ein Stück
/// dazukommt. Für ein Fenster muss das nicht reichen: Fehlt ihm Platz, weichen
/// die Stücke ([`speicher_schaffen`]).
const STUECK_LUFT: usize = 192 * 1024;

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
    let kaesten = || ring(teil, loch((w, h), e, m, k.mass, teil));
    let groesse = |k: (i32, i32, i32, i32)| (k.2 * k.3) as usize;
    let n = if teil.2 > 0 && teil.3 > 0 && w >= 2 && h >= 2 { kaesten().map(groesse).sum() } else { 0 };
    let im_schirm = l.0 >= 0 && l.1 >= 0 && l.0 + w <= k.scharf.w as i32 && l.1 + h <= k.scharf.h as i32;
    // (mehr Punkte je Fläche bei grösserem Massstab)
    let gross = |n: usize| n * (k.mass.viertel() * k.mass.viertel()) as usize / 16;
    if k.stand == 0 || n == 0 || n > gross(STUECK_PUNKTE) || !im_schirm {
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
        let block = kaesten().map(groesse).max().unwrap_or(0);
        if !crate::sys::system_platz_fuer(2 * block + 1024, 2 * n + STUECK_LUFT) {
            return false;
        }
        // ohne Sperre rechnen: niemand wartet darauf
        let rand = Glasrand::neu(k, m, saumbreite(m, (w, h), k.mass), l, true);
        let mut fertig = Vec::with_capacity(4);
        for kasten in kaesten() {
            let Some(mut px) = crate::alloc::platz_auf_zeit(groesse(kasten)) else { return false };
            px.resize(groesse(kasten), 0);
            let (von, bis) = spalten_uebernehmen(&sperren().1, l, e, m, k, kasten, &mut px);
            let mut p = Puffer { w: kasten.2 as usize, h: kasten.3 as usize, px, mass: crate::mass::Mass::EINS };
            for (x0, x1) in [(0, von), (bis, kasten.2)].into_iter().filter(|(a, b)| b > a) {
                let mut zp = Zeichner::neu(&mut p);
                (zp.ox, zp.oy, zp.clip.x0, zp.clip.x1) = (-kasten.0, -kasten.1, x0, x1);
                zp.streifen(kasten, RAND_AB, &|z| rand.malen(z, (0, 0, w, h), e, (l.0, l.1), true));
            }
            fertig.push((kasten, p.px));
        }
        let mut g = sperren();
        // (kam jemand zuvor, gilt seines)
        if nehmen(&mut g, f) {
            return true;
        }
        let (zaehler, v) = &mut *g;
        // Platz schaffen: veraltete zuerst, dann das am längsten
        // nicht gebrauchte derselben Art
        v.retain(|s| s.stand == k.stand);
        let grenze = gross(if rahmen { RAHMEN_PUNKTE } else { STUECKE_PUNKTE });
        while v.iter().filter(|s| s.rahmen() == rahmen).map(Stueck::punkte).sum::<usize>() + n > grenze {
            let art = v.iter().enumerate().filter(|(_, s)| s.rahmen() == rahmen);
            // (der Rahmen über die ganze Breite geht zuletzt: ihn brauchen die
            // meisten Programme, und er kostet am meisten)
            let voll = |s: &Stueck| s.rahmen() && s.l.2 + 8 >= k.scharf.w as i32;
            let Some(alt) = art.max_by_key(|(_, s)| (!voll(s), zaehler.wrapping_sub(s.zuletzt))).map(|(i, _)| i) else { break };
            v.swap_remove(alt);
        }
        let neu = Stueck { stand: k.stand, l, teil, e, m: *m, kaesten: fertig, zuletzt: *zaehler };
        f(&neu);
        v.push(neu);
        true
    })
}

/// Liegt in `v` eine gleich hohe Fläche an derselben Stelle, nur anders breit
/// (die Taskleiste, als noch ein Programm weniger lief)? Bis kurz vor dem
/// rechten Ende der schmaleren sieht sie gleich aus: diese Spalten von
/// `kasten` nach `px`. Liefert, welche es sind (von, bis; gleich: keine).
fn spalten_uebernehmen(v: &[Stueck], l: (i32, i32, i32, i32), e: Ecken, m: &Material, k: &Kulisse, (kx, ky, kw, kh): (i32, i32, i32, i32), px: &mut [u16]) -> (i32, i32) {
    let saum = |w: i32| saumbreite(m, (w, l.3), k.mass);
    let ende = saum(l.2).1.max(e.max());
    let mut beste: Option<(i32, i32, &(i32, i32, i32, i32), &[u16])> = None;
    for s in v {
        let (schmal, breit) = (l.2.min(s.l.2), l.2.max(s.l.2));
        // (am Rand des Schirms mittelt [`Glasrand`] das gebrochene Bild nicht)
        if l.0 < 1 || l.0 + breit >= k.scharf.w as i32 {
            continue;
        }
        if (s.l.0, s.l.1, s.l.3) != (l.0, l.1, l.3) || s.stand != k.stand || s.e != e || s.m != *m || saum(s.l.2) != saum(l.2) || schmal < 2 * ende {
            continue;
        }
        for (o, q) in s.kaesten.iter().filter(|(o, _)| o.1 <= ky && o.1 + o.3 >= ky + kh) {
            let (von, bis) = (o.0.max(kx), (o.0 + o.2).min(kx + kw).min(schmal - ende));
            if bis - von > beste.map_or(0, |b| b.1 - b.0) {
                beste = Some((von, bis, o, q));
            }
        }
    }
    let Some((von, bis, o, q)) = beste else { return (0, 0) };
    for (zeile, y) in px.chunks_exact_mut(kw as usize).zip(ky..) {
        let q = &q[((y - o.1) * o.2) as usize..][(von - o.0) as usize..(bis - o.0) as usize];
        zeile[(von - kx) as usize..(bis - kx) as usize].copy_from_slice(q);
    }
    (von - kx, bis - kx)
}

/// Stück vorrechnen, ohne es zu zeichnen; `true`, wenn es jetzt da ist.
///
/// `l` = Fläche in einem Fenster, das bei `fenster` liegt.
pub(crate) fn stueck_bereiten(fenster: (i32, i32), l: (i32, i32, i32, i32), e: Ecken, m: &Material, k: &Kulisse, teil: (i32, i32, i32, i32)) -> bool {
    let u = Lage { mass: k.mass, ox: 0, oy: 0 };
    let t = u.kasten(l.0 + teil.0, l.1 + teil.1, teil.2, teil.3);
    let l = u.kasten(l.0, l.1, l.2, l.3);
    let (e, m, teil) = (ecken_im_mass(e, k.mass), &m.im_mass(k.mass), (t.0 - l.0, t.1 - l.1, t.2, t.3));
    let l = (l.0 + k.mass.kante(fenster.0), l.1 + k.mass.kante(fenster.1), l.2, l.3);
    teil_im_umriss(l, teil).is_none_or(|teil| mit_stueck(l, e, m, k, teil, &mut |_| ()))
}

/// Fläche aus dem Speicher setzen (beim ersten Mal hineinrechnen), ihr
/// Inneres rechnen; false: selbst rechnen.
fn aus_stuecken(z: &mut Zeichner<'_>, (x, y, w, h): (i32, i32, i32, i32), e: Ecken, m: &Material, k: &Kulisse, lage: (i32, i32), teil: (i32, i32, i32, i32)) -> bool {
    let sicht = z.sichtbar(x + teil.0, y + teil.1, teil.2, teil.3);
    if sicht.leer() {
        return false;
    }
    let da = mit_stueck((x + lage.0, y + lage.1, w, h), e, m, k, teil, &mut |s| {
        z.beruehrt = z.beruehrt.vereinigung(sicht);
        for ((kx, ky, kw, kh), px) in &s.kaesten {
            let s = z.sichtbar(x + kx, y + ky, *kw, *kh).schnitt(sicht);
            if s.leer() {
                continue;
            }
            let (u0, u1) = (s.x0 - z.ox - x, s.x1 - z.ox - x);
            for v in s.y0 - z.oy - y..s.y1 - z.oy - y {
                let q = &px[((v - ky) * kw) as usize..((v - ky + 1) * kw) as usize];
                let ab = ((y + v + z.oy) * z.p.w as i32 + x + z.ox) as usize;
                stueckzeile(&mut z.p.px[(ab as i32 + u0) as usize..(ab as i32 + u1) as usize], &q[(u0 - kx) as usize..(u1 - kx) as usize], (u0, v), (w, h), e);
            }
        }
    });
    if da && let Some(loch) = loch((w, h), e, m, k.mass, teil) {
        inneres_rechnen(z, (x, y, w, h), m, k, lage, loch);
    }
    da
}

/// Fertige Punkte `q` einer Fläche `w` × `h` ab ihrem Punkt (`u0`, `v`)
/// setzen, die Ecken weich über das, was darunter liegt.
fn stueckzeile(ziel: &mut [u16], q: &[u16], (u0, v): (i32, i32), (w, h): (i32, i32), e: Ecken) {
    let u1 = u0 + q.len() as i32;
    let dy = v.min(h - 1 - v);
    let (rl, rr) = if v < h / 2 { (e.ol, e.or) } else { (e.ul, e.ur) };
    // links und rechts: davor deckt die Ecke nichts, dahinter alles
    let ((l0, l1), (r0, r1)) = (crate::grafik::eckensaum(dy, rl), crate::grafik::eckensaum(dy, rr));
    let (l1, r1) = (l1.min(w / 2), r1.min(w - w / 2));
    let (m0, m1) = (l1.clamp(u0, u1), (w - r1).clamp(u0, u1));
    ziel[(m0 - u0) as usize..(m1 - u0) as usize].copy_from_slice(&q[(m0 - u0) as usize..(m1 - u0) as usize]);
    for (ab, bis, r) in [(l0.max(u0), m0, rl), (m1, (w - r0).min(u1), rr)] {
        for u in ab..bis {
            let deckung = eckendeckung(u.min(w - 1 - u), dy, r);
            if deckung > 0 {
                let (p, c) = (&mut ziel[(u - u0) as usize], q[(u - u0) as usize]);
                *p = if deckung >= 32 { c } else { mischen565(*p, c, deckung) };
            }
        }
    }
}

/// Glanz in der Zeile `v` einer Fläche der Höhe `h`.
fn glanz_bei(m: &Material, v: i32, h: i32) -> i32 {
    let a = (1.0 - v as f32 / (h as f32 * 0.55)).max(0.0);
    (a * a * m.glanz as f32) as i32
}

/// Tönung mit `deckung` für [`Reihen::zeile_je`] in einer Fläche, die in der
/// Bildschirmzeile `oben` beginnt und `h` hoch ist. Der Glanz gilt je Zeile
/// des weichen Bilds, dazwischen läuft er gerade: So entstehen die Farben nur
/// in jeder vierten bzw. achten Zeile neu, nicht in jeder.
fn toenen<'a>(k: &'a Kulisse, m: &Material, deckung: i32, oben: i32, h: i32) -> Glanzton<'a> {
    Glanzton { k, m: *m, ton: Ton::neu(m, deckung), oben, h }
}

struct Glanzton<'a> {
    k: &'a Kulisse,
    m: Material,
    ton: Ton,
    oben: i32,
    h: i32,
}

impl Glanzton<'_> {
    /// Farbe je Spalte in der Zeile `j` des weichen Bilds.
    #[inline(always)]
    fn zeile(&self, j: usize) -> impl Fn(usize) -> [i32; 3] {
        let (k, m) = (self.k, &self.m);
        let v = k.y + (j << k.stufe) as i32 + (1 << k.stufe >> 1) - self.oben;
        let glanz = Dazu::neu((0xFFFFFF, if m.glanz == 0 { 0 } else { glanz_bei(m, v.max(0), self.h) }));
        move |i| glanz.auf(self.ton.toenen(k.weich_bei(j, i)))
    }
}

/// Ab so vielen Punkten rechnen beide Kerne am Rand oder am Inneren.
const RAND_AB: i32 = 6_000;
const INNEN_AB: i32 = 24_000;

/// Die ganze Fläche `l`, ohne Zwischenspeicher.
fn flaeche_rechnen(z: &mut Zeichner<'_>, l: (i32, i32, i32, i32), e: Ecken, m: &Material, k: &Kulisse, lage: (i32, i32)) {
    if !z.sichtbar(l.0, l.1, l.2, l.3).leer() {
        let schirm = (l.0 + lage.0, l.1 + lage.1, l.2, l.3);
        let rand = Glasrand::neu(k, m, saumbreite(m, (l.2, l.3), k.mass), schirm, true);
        z.streifen(l, RAND_AB, &|z| rand.malen(z, l, e, lage, false));
    }
}

/// Das glatte Innere `loch` (siehe [`loch`]) einer Fläche, Punkt für Punkt
/// wie [`flaeche_rechnen`].
fn inneres_rechnen(z: &mut Zeichner<'_>, (x, y, _, h): (i32, i32, i32, i32), m: &Material, k: &Kulisse, lage: (i32, i32), loch: (i32, i32, i32, i32)) {
    z.streifen((x + loch.0, y + loch.1, loch.2, loch.3), INNEN_AB, &|z| {
        let s = z.clip;
        if s.leer() {
            return;
        }
        let (sx, n) = (s.x0 - z.ox + lage.0, s.x1 - s.x0);
        let ton = toenen(k, m, m.deckung, y + lage.1, h);
        let mut r = Reihen::neu(k, sx, n);
        for yy in s.y0..s.y1 {
            r.zeile_je(yy - z.oy + lage.1, 0, &ton, &mut z.p.px[yy as usize * z.p.w + s.x0 as usize..][..n as usize]);
        }
    });
}

/// Tönung mitten in einer Glasfläche aus `m`, darüber `dazu` (Farbe,
/// Deckung), für [`Reihen::zeile`].
fn grundton(m: &Material, dazu: (u32, i32)) -> impl Fn([i32; 3]) -> [i32; 3] + use<> {
    let (ton, dazu) = (Ton::neu(m, m.deckung), Dazu::neu(dazu));
    move |c| dazu.auf(ton.toenen(c))
}

/// H6: Das Glas der Fenster, wie [`crate::fenster::grund_malen`] es füllt, an
/// jeder Stelle des Displays. Nur hierüber kommt eine Rollfläche
/// ([`crate::rollflaeche`]) an ihren Grund.
pub(crate) struct Fensterglas {
    k: std::sync::Arc<Kulisse>,
    m: Material,
    /// [`Fensterglas::vorrechnen`]
    toene: Vec<[i16; 3]>,
}

impl PartialEq for Fensterglas {
    fn eq(&self, g: &Fensterglas) -> bool {
        std::sync::Arc::ptr_eq(&self.k, &g.k) && self.m == g.m
    }
}

impl Fensterglas {
    /// None: Fenster haben gerade eine feste Farbe.
    pub(crate) fn jetzt() -> Option<Fensterglas> {
        let m = crate::thema::klarheit(&crate::thema::farben().fenster)?;
        let k = desktop_teilen()?;
        Some(Fensterglas { k, m, toene: Vec::new() })
    }

    /// Ist es genau dieses Material vor genau dieser Kulisse?
    pub(crate) fn zeigt(&self, k: &Kulisse, m: &Material) -> bool {
        core::ptr::eq(&*self.k, k) && self.m == *m
    }

    /// Alles tönen, was sich tönen lässt: Danach kosten auch kurze Stücke
    /// kaum mehr als ihre Punkte (rund 90 KB; ohne geht es auch).
    pub(crate) fn vorrechnen(&mut self) {
        let mut v = Vec::new();
        if self.toene.is_empty() && v.try_reserve_exact(self.k.weich.len()).is_ok() {
            let ton = grundton(&self.m, (0, 0));
            v.extend(self.k.weich.iter().map(|c| ton(c.map(|v| i32::from(v) * 16)).map(|v| v as i16)));
            self.toene = v;
        }
    }

    /// Für Zeilen zu `n` Gerätepunkten ab dem Punkt `x` des Displays.
    pub(crate) fn reihen(&self, x: i32, n: usize) -> Fensterreihen<'_> {
        let ton = self.toene.is_empty().then(|| Box::new(grundton(&self.m, (0, 0))) as Box<dyn Fn([i32; 3]) -> [i32; 3]>);
        Fensterreihen { r: Reihen::neu(&self.k, x, n as i32), g: self, ton }
    }
}

pub(crate) struct Fensterreihen<'a> {
    r: Reihen<'a>,
    g: &'a Fensterglas,
    /// ohne [`Fensterglas::vorrechnen`]
    ton: Option<Box<dyn Fn([i32; 3]) -> [i32; 3]>>,
}

impl Fensterreihen<'_> {
    /// Zeile `y` des Displays, `von` Punkte weiter rechts, nach `ziel`.
    pub(crate) fn zeile(&mut self, y: i32, von: usize, ziel: &mut [u16]) {
        if let Some(ton) = &self.ton {
            return self.r.zeile(y, von as i32, ton, ziel);
        }
        let (toene, w) = (&self.g.toene, self.g.k.w);
        self.r.knoten_aus(y, &|j| move |i| toene[j * w + i].map(i32::from));
        self.r.malen(y, von as i32, ziel);
    }
}

/// Rechteck mitten in einer Glasfläche (ohne Rand): weicher Untergrund,
/// getönt mit `m`, darüber `dazu` (Farbe, Deckung). Für den Grund der Fenster.
pub fn innen(z: &mut Zeichner<'_>, (x, y, w, h): (i32, i32, i32, i32), m: &Material, dazu: (u32, i32), k: &Kulisse, lage: (i32, i32)) {
    if !z.p.mass.eins() {
        let lage = lage_geraet(z, z.p.mass, lage);
        return z.geraet(|g, l| innen(g, l.kasten(x, y, w, h), m, dazu, k, lage));
    }
    let s = z.sichtbar(x, y, w, h);
    if s.leer() {
        return;
    }
    z.beruehrt = z.beruehrt.vereinigung(s);
    // (oben steht vielleicht schon alles)
    let da = if dazu == (0, 0) { crate::glasbild::hinein(z, s, m, k, lage) } else { 0 };
    let ab = s.y0 + da as i32 - z.oy;
    if da as i32 == s.y1 - s.y0 {
        return;
    }
    let (y, h) = if da > 0 { (ab, y + h - ab) } else { (y, h) };
    z.streifen((x, y, w, h), INNEN_AB, &|z| {
        let s = z.clip;
        let (sx, n) = (s.x0 - z.ox + lage.0, s.x1 - s.x0);
        let farbe = grundton(m, dazu);
        let mut r = Reihen::neu(k, sx, n);
        for yy in s.y0..s.y1 {
            let zeile = &mut z.p.px[yy as usize * z.p.w + s.x0 as usize..][..n as usize];
            r.zeile(yy - z.oy + lage.1, 0, &farbe, zeile);
        }
    });
}

/// Wofür ein Bild vorgezeichnet wird.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Fuer {
    #[default]
    Menue,
    /// Grund der Übersicht: Er hängt nur vom Aussehen ab
    Uebersicht,
}

/// Z95: fertiges Bild eines ganzen Fensters (Startmenü).
struct Merkbild {
    zu: Merkmal,
    px: Vec<u16>,
}

/// Wozu ein gemerktes Bild passt.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Merkmal {
    pub fuer: Fuer,
    /// steht für alles, was darin zu sehen ist ([`kennung`]); 0 = halbes Bild
    pub kennung: u64,
    /// dasselbe ohne die Punkte unter dem Glas: eigener Inhalt und die Lage
    /// der Fenster darunter ([`umstand`])
    pub umstand: u64,
    /// so viel hatte sich dort bis dahin geändert ([`umstand`])
    pub stand: u32,
}

static MERKBILDER: [Mutex<Option<Merkbild>>; 2] = [const { Mutex::new(None) }; 2];

fn merkbild(fuer: Fuer) -> std::sync::MutexGuard<'static, Option<Merkbild>> {
    MERKBILDER[fuer as usize].lock().unwrap_or_else(|e| e.into_inner())
}

impl Merkmal {
    /// Für ein Bild, dem gleich ist, was unter ihm liegt.
    pub fn fest(fuer: Fuer, dazu: &str) -> Merkmal {
        let [a, b] = reihe(&mut dazu.bytes().map(u32::from));
        let kennung = (u64::from(a) << 32 | u64::from(b)).max(1);
        Merkmal { fuer, kennung, umstand: kennung, stand: 0 }
    }
}
/// Bereich, den ein gemerktes Bild oben links deckt (Breite, Höhe), und wie
/// oft sich darin etwas geändert hat.
static MERK_BEREICH: AtomicU32 = AtomicU32::new(0);
static MERK_STAND: AtomicU32 = AtomicU32::new(0);

/// Auf dem Schirm hat sich `c` geändert (None: vielleicht überall).
pub(crate) fn merk_geaendert(c: Option<Clip>) {
    let b = MERK_BEREICH.load(Relaxed);
    if b != 0 && c.is_none_or(|c| !c.schnitt(Clip { x0: 0, y0: 0, x1: (b >> 16) as i32, y1: (b & 0xFFFF) as i32 }).leer()) {
        MERK_STAND.fetch_add(1, Relaxed);
    }
}

/// Unter welchen Umständen ein Bild (`w` × `h`, oben links) mit dem Inhalt
/// `dazu` jetzt entsteht: Fingerabdruck davon und der Fenster, die dort
/// liegen, und ein Zähler für alles, was sich dort ändert. Kostet fast nichts;
/// die Punkte selbst abzuholen und durchzurechnen am Board 60 ms.
pub fn umstand(dazu: &str, (w, h): (i32, i32)) -> (u64, u32) {
    MERK_BEREICH.store((w as u32) << 16 | h as u32, Relaxed);
    let eigen = crate::prozess::eigene_tid();
    let stand = MERK_STAND.load(Relaxed);
    let bereich = Clip { x0: 0, y0: 0, x1: w, y1: h };
    let [a, b] = crate::kern_abschnitt(|| {
        crate::fenster::mit_welt(|welt| {
            let da = welt.stapel.iter().filter_map(|&s| {
                let fz = welt.slots[s].as_ref()?;
                let f = fz.fenster.as_ref()?;
                let r = Clip { x0: f.x, y0: f.y, x1: f.x + f.w, y1: f.y + f.h };
                (Some(fz.tid) != eigen && !f.minimiert && !r.schnitt(bereich).leer()).then_some([fz.tid, f.x as u32, f.y as u32, f.w as u32, f.h as u32])
            });
            reihe(&mut dazu.bytes().map(u32::from).chain(da.flatten()))
        })
    });
    ((u64::from(a) << 32 | u64::from(b)).max(1), stand)
}

/// Puffer des Zeichners unter `kennung` merken (nur mit reichlich Platz).
pub fn merkbild_setzen(z: &Zeichner<'_>, zu: Merkmal) {
    let n = z.p.px.len();
    crate::kern_abschnitt(|| {
        let mut m = merkbild(zu.fuer);
        let mut px = m.take().map(|m| m.px).filter(|v| v.len() == n).unwrap_or_default();
        if px.is_empty() {
            let Some(platz) = Some(n).filter(|&n| merkbild_platz(n)).and_then(crate::alloc::platz_auf_zeit) else { return };
            px = platz;
            px.resize(n, 0);
        }
        px.copy_from_slice(&z.p.px);
        *m = Some(Merkbild { zu, px });
    });
}

/// Das gemerkte Bild des Startmenüs in den ganzen Puffer setzen; false, wenn es ein anderes
/// ist oder fehlt.
pub fn merkbild_malen(z: &mut Zeichner<'_>, kennung: u64) -> bool {
    crate::kern_abschnitt(|| {
        let m = merkbild(Fuer::Menue);
        let Some(Merkbild { px, .. }) = m.as_ref().filter(|m| m.zu.kennung == kennung && m.px.len() == z.p.px.len()) else { return false };
        crate::kopierer::ueberschreiben(&mut z.p.px, px);
        z.beruehrt = Clip { x0: 0, y0: 0, x1: z.p.w as i32, y1: z.p.h as i32 };
        true
    })
}

/// Das gemerkte Bild als neues Fenster zeigen, wenn es unter diesen Umständen
/// entstanden ist ([`umstand`]): Es wird selbst zum Bild des Fensters, nichts
/// ist zu füllen oder zu kopieren. (Es ist danach weg.) Ergebnis: wozu es
/// passte; weicht der Zähler ab, kann sich unter dem Glas etwas geändert haben.
pub fn merkbild_zeigen(fuer: Fuer, umstand: u64, (w, h): (i32, i32), titel: &str) -> Option<Merkmal> {
    // (alles im Kern-Abschnitt: zwangsweise angehalten, bliebe das Bild liegen)
    crate::kern_abschnitt(|| {
        let n = punkte(w as usize, h as usize);
        let m = merkbild(fuer).take_if(|m| m.zu.kennung != 0 && m.zu.umstand == umstand && m.px.len() == n)?;
        crate::sys::fenster_mit_bild(titel, Puffer { w: w as usize, h: h as usize, px: m.px, mass: crate::mass::display() }).then_some(m.zu)
    })
}

/// Steht das gemerkte Bild noch genau so da: dieselben Umstände, und darunter
/// hat sich nichts gerührt?
pub fn merkbild_steht(fuer: Fuer, umstand: u64, stand: u32) -> bool {
    crate::kern_abschnitt(|| merkbild(fuer).as_ref().is_some_and(|m| m.zu.kennung != 0 && (m.zu.umstand, m.zu.stand) == (umstand, stand)))
}

/// Das gemerkte Bild `zu.kennung` passt auch zu diesen Umständen; false: Es
/// gibt keines.
pub fn merkbild_gilt(zu: Merkmal) -> bool {
    crate::kern_abschnitt(|| merkbild(zu.fuer).as_mut().filter(|m| m.zu.kennung == zu.kennung).map(|m| m.zu = zu).is_some())
}

/// Z122: Bild (`w` × `h`) für `zu` vorzeichnen, ohne Fenster: `f` malt
/// es, wie es später im Fenster stünde, und meldet, ob es fertig ist. Nur mit
/// reichlich Platz. Ergebnis: Ist das Bild da?
pub fn merkbild_zeichnen(zu: Merkmal, (w, h): (usize, usize), f: &mut dyn FnMut(&mut Zeichner<'_>) -> bool) -> bool {
    let mass = crate::mass::display();
    let n = punkte(w, h);
    // (geschützt: Ein Ende mittendrin liesse den Puffer im System-Heap zurück)
    crate::geschuetzt(|| {
        let px = crate::kern_abschnitt(|| {
            let mut px = merkbild(zu.fuer).take().map(|m| m.px).filter(|v| v.len() == n).unwrap_or_default();
            if crate::start_laeuft() {
                return None;
            }
            if px.is_empty() {
                // (ist es nur zerstückelt, rücken Bilder zusammen: Jetzt ist
                // Ruhe, beim Öffnen fehlte die Zeit)
                px = loop {
                    if let Some(px) = Some(n).filter(|&n| merkbild_platz(n)).and_then(crate::alloc::platz_auf_zeit) {
                        break px;
                    }
                    // (so viel verlangt `merkbild_platz` am Stück)
                    if !crate::ablegen::zusammenruecken(2 * n + 1025) {
                        return None;
                    }
                };
                px.resize(n, 0);
            }
            Some(px)
        });
        let Some(px) = px else { return false };
        let mut p = Puffer { w, h, px, mass };
        let fertig = f(&mut Zeichner::neu(&mut p));
        // (ein halbes Bild passt zu nichts, sein Platz bleibt fürs nächste)
        let zu = if fertig { zu } else { Merkmal { fuer: zu.fuer, ..Merkmal::default() } };
        crate::kern_abschnitt(|| *merkbild(zu.fuer) = Some(Merkbild { zu, px: p.px }));
        fertig
    })
}

/// Gerätepunkte eines Bilds aus `w` × `h` logischen Punkten.
fn punkte(w: usize, h: usize) -> usize {
    let m = crate::mass::display();
    m.kante(w as i32) as usize * m.kante(h as i32) as usize
}

/// Platz für ein gemerktes Bild (`w` × `h` logische Punkte), ohne dass es
/// eng wird?
pub fn merkbild_passt(w: usize, h: usize) -> bool {
    merkbild_platz(punkte(w, h))
}

/// Dasselbe für `n` Gerätepunkte.
fn merkbild_platz(n: usize) -> bool {
    crate::sys::system_platz_fuer(2 * n + 1024, 2 * n + 900 * 1024)
}

/// Gibt es ein Bild des Startmenüs zu dieser Kennung?
pub fn merkbild_da(kennung: u64) -> bool {
    crate::kern_abschnitt(|| merkbild(Fuer::Menue).as_ref().is_some_and(|m| m.zu.kennung == kennung))
}

/// Liegt eines der gemerkten Bilder bei `ab` im Pool (0: irgendwo), zieht es
/// weiter nach unten um (true). Passt es da nirgends hin, weicht das bei `ab`.
#[cfg_attr(target_os = "espidf", optimize(size))]
pub(crate) fn merkbild_hinab(ab: usize) -> bool {
    MERKBILDER.iter().any(|m| {
        let Ok(mut m) = m.try_lock() else { return false };
        let Some(b) = m.as_mut() else { return false };
        let da = b.px.as_ptr() as usize;
        if if ab == 0 { !crate::bereichspool::enthaelt(da) } else { da != ab } {
            return false;
        }
        let hinab = crate::alloc::im_pool_nach(&mut b.px, crate::bereichspool::Ort::Unter(da));
        if !hinab && ab != 0 {
            *m = None;
        }
        hinab || ab != 0
    })
}

/// Ein gemerktes Stück zwischen das oberste Bild im Pool und den freien Platz
/// darüber legen (für Tests).
#[cfg(not(target_os = "espidf"))]
pub fn test_stueck_dazwischen() -> bool {
    use crate::bereichspool::Ort::Um;
    crate::kern_abschnitt(|| {
        let mut g = STUECKE.lock().unwrap_or_else(|e| e.into_inner());
        let Some(px) = g.1.iter_mut().flat_map(|s| s.kaesten.iter_mut()).map(|k| &mut k.1).max_by_key(|px| px.len()) else { return false };
        let Some((ab, frei)) = crate::bereichspool::test_luecke() else { return false };
        // (ein Block liegt immer oben in der Lücke: Darum füllt sie zuerst ein
        // anderer bis auf dieses Stück)
        let rest = frei.saturating_sub((2 * px.len()).next_multiple_of(crate::bereichspool::AUSRICHTUNG)) / 2;
        let _oben = crate::alloc::im_pool::<u16>(rest, Um(ab));
        crate::alloc::im_pool_nach(px, Um(ab)) && px.as_ptr() as usize == ab
    })
}

/// Die gemerkten Stücke, die im Pool liegen, weiter nach unten ziehen, wo
/// Platz ist: Eines von 59 KB lag zwischen einem Fensterbild und dem freien
/// Platz darüber. „Notizen“ startete deshalb darunter, teilte den Pool, und der
/// Browser daneben bekam 8,1 statt 9,3 MB.
#[cfg_attr(target_os = "espidf", optimize(size))]
pub(crate) fn stuecke_hinab() {
    crate::kern_abschnitt(|| {
        let mut g = STUECKE.lock().unwrap_or_else(|e| e.into_inner());
        for (_, px) in g.1.iter_mut().flat_map(|s| s.kaesten.iter_mut()) {
            let ab = px.as_ptr() as usize;
            if crate::bereichspool::enthaelt(ab) {
                crate::alloc::im_pool_nach(px, crate::bereichspool::Ort::Unter(ab));
            }
        }
    })
}

/// Der Übersicht ihr vorgezeichnetes Bild nehmen: Das Startmenü geht vor.
/// Liefert, wie viele Bytes frei werden.
pub fn merkbild_uebersicht_weg() -> usize {
    crate::kern_abschnitt(|| merkbild(Fuer::Uebersicht).take().map_or(0, |m| 2 * m.px.len()))
}

/// Kennung des gemerkten Bilds (für Tests).
pub fn merkbild_kennung() -> Option<u64> {
    crate::kern_abschnitt(|| merkbild(Fuer::Menue).as_ref().map(|m| m.zu.kennung))
}

/// Fingerabdruck einer Folge in zwei 32-Bit-Reihen (64-Bit-Malnehmen ist auf
/// dem Board teuer).
fn reihe(worte: &mut dyn Iterator<Item = u32>) -> [u32; 2] {
    worte.fold([0x811C_9DC5, 0x9E37_79B9], |[a, b], w| [(a ^ w).wrapping_mul(0x0100_0193), (b.rotate_left(5) ^ w).wrapping_mul(0x85EB_CA6B)])
}

/// Fingerabdruck eines Bilds und weiterer Merkmale (beide Kerne rechnen).
pub fn kennung(p: &Puffer, dazu: &str) -> u64 {
    const TEILE: usize = 8;
    let summen: [[AtomicU32; 2]; TEILE] = Default::default();
    let paare = p.px.len() / 2;
    crate::zuzweit::verteilen(TEILE, &|t| {
        let r = reihe(&mut p.px[2 * (paare * t / TEILE)..2 * (paare * (t + 1) / TEILE)].chunks_exact(2).map(|q| u32::from(q[0]) << 16 | u32::from(q[1])));
        summen[t].iter().zip(r).for_each(|(s, r)| s.store(r, Relaxed));
    });
    let [a, b] = reihe(&mut summen.iter().flatten().map(|s| s.load(Relaxed)).chain(dazu.bytes().map(u32::from)));
    u64::from(a) << 32 | u64::from(b)
}

/// Räumt einen weiteren Zwischenspeicher im System-Heap (die Symbole des
/// Desktops); true, wenn etwas darin war. Gerufen, wenn für ein Fenster oder
/// einen Programmstart der Speicher fehlt ([`speicher_schaffen`]).
pub static SPEICHER_KNAPP: std::sync::OnceLock<fn() -> bool> = std::sync::OnceLock::new();

/// Verschiebt ein kleines Bild des Desktops, das im Pool der Programme liegt
/// (Symbole, Kacheln); false, wenn keines mehr im Weg ist.
pub static KLEINES_RUECKEN: std::sync::OnceLock<fn() -> bool> = std::sync::OnceLock::new();

/// Erst wenn das Hintergrundbild oben liegt: Wechselte es, nahm die Kachel der
/// Symbole (39 KB, sie bleibt immer) seinen Platz am oberen Ende. Es passte
/// dort nicht mehr hin, und der Browser bekam 9,3 statt 10,6 MB.
#[cfg_attr(target_os = "espidf", optimize(size))]
pub(crate) fn kleines_ruecken() -> bool {
    let hinauf = |k: std::sync::Arc<Kulisse>| {
        let ab = k.scharf.px.as_ptr() as usize;
        crate::bereichspool::enthaelt(ab) && (crate::bereichspool::umweg(ab) || crate::alloc::im_pool::<u16>(k.scharf.px.len(), crate::bereichspool::Ort::Ueber(ab)).is_some())
    };
    !crate::kern_abschnitt(|| desktop_teilen().is_some_and(hinauf)) && KLEINES_RUECKEN.get().is_some_and(|f| f())
}

/// Speicher knapp: den nächsten Zwischenspeicher räumen; false, wenn es
/// nichts mehr zu räumen gibt. Zuerst, was viel Platz bringt (Bild des
/// Startmenüs, Symbole, das des Schreibtischs), dann die Glasflächen, zuletzt
/// die Fensterrahmen – das nächste Fenster braucht sie gleich wieder.
pub(crate) fn speicher_schaffen() -> bool {
    crate::vorrat::weg() || crate::rollflaeche::bereite_weg() || crate::ablegen::bereite_weg() || crate::blaettern::vergessen() || crate::glasbild::weg() || merkbild_weg() || SPEICHER_KNAPP.get().is_some_and(|f| f()) || crate::ablegen::ablegen(false) || stuecke_weg(false) || stuecke_weg(true)
}

/// Alle Zwischenspeicher ([`Stueck`], Startmenü) freigeben (neuer
/// Hintergrund); true, wenn etwas darin war.
pub fn gemerktes_weg() -> bool {
    let (eins, zwei, flaechen, rahmen) = (merkbild_weg(), merkbild_weg(), stuecke_weg(false), stuecke_weg(true));
    eins || zwei || flaechen || rahmen
}

/// Eines der vorgezeichneten Bilder freigeben; false: Es gibt keines mehr.
pub(crate) fn merkbild_weg() -> bool {
    crate::kern_abschnitt(|| [Fuer::Uebersicht, Fuer::Menue].into_iter().any(|f| merkbild(f).take().is_some()))
}

/// Gemerkte Flächen oder Teile von Fensterrahmen freigeben.
fn stuecke_weg(rahmen: bool) -> bool {
    crate::kern_abschnitt(|| {
        let v = &mut STUECKE.lock().unwrap_or_else(|e| e.into_inner()).1;
        let vorher = v.len();
        v.retain(|s| s.rahmen() != rahmen);
        v.len() < vorher
    })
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
    /// (geteilt: Eine Rollfläche behält sie, solange sie rollt)
    kulisse: std::sync::Arc<Kulisse>,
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
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn desktop_setzen(k: Option<Kulisse>) {
    gemerktes_weg();
    crate::blaettern::vergessen();
    crate::glasbild::weg();
    if k.is_none() && crate::gepackt::gibt_es() {
        crate::kern_abschnitt(|| crate::fenster::mit_welt(|w| w.abgelegte_vergessen()));
    }
    mit_desktop(|v| {
        // Der Stand gilt erst, wenn die Kulisse da ist: Wer ihn sich merkt und
        // dann zeichnet (leeres Fenster auf Vorrat, Symbole der Leiste), hielte
        // sonst ein Bild über der alten für eines über der neuen
        let stand = DESKTOP_STAND.load(core::sync::atomic::Ordering::Relaxed).wrapping_add(1);
        v.iter_mut().for_each(|s| s.alt = true);
        v.extend(k.map(|k| Stand { kulisse: std::sync::Arc::new(Kulisse { stand, ..k }), alt: false, nutzer: Vec::with_capacity(8) }));
        DESKTOP_STAND.store(stand, core::sync::atomic::Ordering::Relaxed);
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

/// Dieselbe für den Kern, der sie länger behält (geteilt statt benutzt).
pub(crate) fn desktop_teilen() -> Option<std::sync::Arc<Kulisse>> {
    mit_desktop(|v| v.iter().find(|s| !s.alt).map(|s| s.kulisse.clone()))
}

/// Wo das Hintergrundbild liegt (0: Es gibt keines).
pub(crate) fn desktop_bei() -> usize {
    desktop_teilen().map_or(0, |k| k.scharf.px.as_ptr() as usize)
}

/// Das Hintergrundbild im Pool der Programme dorthin verschieben, wo weiter
/// oben Platz ist: Mitten darin teilt es den freien Bereich (Waveshare
/// 25.12.: der Browser startete mit 8704 statt 10752 KB). false: Es liegt
/// schon gut, oder jemand zeichnet gerade daraus.
#[cfg_attr(target_os = "espidf", optimize(size))]
pub(crate) fn desktop_ruecken() -> bool {
    use crate::bereichspool::Ort::{Ueber, Um, Unter};
    let Some(ab) = crate::kern_abschnitt(|| desktop_teilen().map(|k| k.scharf.px.as_ptr() as usize)) else { return false };
    if desktop_nach(Ueber(ab)) {
        return true;
    }
    // (wie `alloc::im_pool_hoeher`; bleibt es unten, rückt es das nächste Mal)
    let da = crate::bereichspool::umweg(ab) && desktop_nach(Unter(ab));
    if da {
        desktop_nach(Um(ab));
    }
    da
}

#[cfg_attr(target_os = "espidf", optimize(size))]
fn desktop_nach(ort: crate::bereichspool::Ort) -> bool {
    use std::sync::Arc;
    crate::kern_abschnitt(|| {
        let Some(k) = desktop_teilen() else { return false };
        let ab = k.scharf.px.as_ptr() as usize;
        let platz = crate::bereichspool::enthaelt(ab).then(|| crate::alloc::im_pool(k.scharf.px.len(), ort));
        let Some(mut neu) = platz.flatten() else { return false };
        // (der Kern hält es auch: das fertige Fensterglas, gemerkte Seiten.
        // Beide sind schnell wieder da)
        crate::glasbild::weg();
        crate::blaettern::vergessen();
        // (ihr Bild ändert sich nie: abschreiben geht ohne Sperre)
        neu.extend_from_slice(&k.scharf.px);
        drop(k);
        for _ in 0..40 {
            // Mit der Welt in der Hand liest die Ausgabe nicht daraus, auch
            // die DMA nicht (und vor jedem Bild schreibt sie den Cache in den
            // PSRAM). Das abgelegte Bild des Schreibtischs gibt seinen Anteil
            // so lange her
            let da = crate::fenster::mit_welt(|w| {
                let mut gepackte: Vec<_> = w.slots.iter_mut().flatten().filter_map(|f| Arc::get_mut(f.fenster.as_mut()?.gepackt.as_mut()?)).collect();
                mit_desktop(|v| {
                    let Some(s) = v.iter_mut().find(|s| s.kulisse.scharf.px.as_ptr() as usize == ab && s.nutzer.is_empty()) else { return None };
                    gepackte.retain_mut(|g| g.grund_mut().take_if(|k| Arc::ptr_eq(k, &s.kulisse)).is_some());
                    // (hält es sonst noch jemand, dann für länger)
                    let da = Some(Arc::get_mut(&mut s.kulisse).map(|k| core::mem::swap(&mut k.scharf.px, &mut neu)).is_some());
                    gepackte.iter_mut().for_each(|g| *g.grund_mut() = Some(s.kulisse.clone()));
                    da
                })
            });
            if let Some(da) = da {
                return da;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        false
    })
}

/// Was unter einem Fenster aus Glas liegt ([`crate::sys::unterlage`]).
pub enum Unterlage {
    /// das Bild genau dort, weichgezeichnet im Heap des Programms
    Eigen(Kulisse),
    /// kein Platz dafür (Kontextmenü eines Programms mit kleinem Heap): das
    /// Bild des Desktops, das ohnehin bereitliegt. Unter anderen Fenstern
    /// stimmt es nicht ganz, ein weisser Kasten hinter runden Ecken fällt
    /// aber sofort auf.
    Desktop(Griff),
}

impl core::ops::Deref for Unterlage {
    type Target = Kulisse;
    fn deref(&self) -> &Kulisse {
        match self {
            Unterlage::Eigen(k) => k,
            Unterlage::Desktop(k) => k,
        }
    }
}

/// Der Faden `tid` ist zu Ende: seine Griffe gelten nicht mehr.
pub(crate) fn faden_weg(tid: u32) {
    mit_desktop(|v| v.iter_mut().for_each(|s| s.nutzer.retain(|&t| t != tid)));
}

/// Kulissen im System-Heap, auch abgelöste (Tests).
pub fn desktop_anzahl() -> usize {
    mit_desktop(|v| v.len())
}

/// Ausschnitt `c` (logische Punkte) eines Puffers als eigenen Puffer (None
/// ohne Speicher).
pub fn ausschnitt(q: &Puffer, c: Clip) -> Option<Puffer> {
    let c = c.schnitt(Clip { x0: 0, y0: 0, x1: q.w as i32, y1: q.h as i32 });
    if c.leer() {
        return None;
    }
    let (w, h, m) = ((c.x1 - c.x0) as usize, (c.y1 - c.y0) as usize, q.mass);
    let (gw, gh, qw) = (m.kante(w as i32) as usize, m.kante(h as i32) as usize, q.gw());
    let mut px = Vec::new();
    px.try_reserve_exact(gw * gh).ok()?;
    // (das eigene Raster beginnt bei 0: Breite und Höhe sind dann höchstens
    // so gross wie dieselbe Fläche in `q`)
    let (x0, y0) = (m.kante(c.x0) as usize, m.kante(c.y0) as usize);
    for y in y0..y0 + gh {
        px.extend_from_slice(&q.px[y * qw + x0..][..gw]);
    }
    Some(Puffer { w, h, px, mass: m })
}

/// Zwei Punkte mischen (für Aufrufer ausserhalb des Kerns).
pub fn mischen(u: u16, f: u16, a: u32) -> u16 {
    mischen565(u, f, a)
}

#[cfg(test)]
mod einzeln;
#[cfg(test)]
mod messung;

#[cfg(test)]
mod tests {
    use super::einzeln::*;
    use super::*;
    use crate::grafik::von565;

    /// Verkleinerung des weichen Bilds, mindestens (bei Massstab 2: 8, damit
    /// der weiche Untergrund gleich weich aussieht und gleich viel kostet).
    const V: usize = 4;

    /// Prüfungen der gemeinsamen Zwischenspeicher: eine nach der anderen.
    static SPEICHER: Mutex<()> = Mutex::new(());

    /// Auf beiden Kernen zugleich und mit dem Inneren für sich gerechnet steht
    /// dasselbe da wie Zeile für Zeile von einem.
    #[test]
    fn zu_zweit_wie_allein() {
        let _s = SPEICHER.lock().unwrap_or_else(|e| e.into_inner());
        crate::zuzweit::test_helfer();
        let zwei = Mass::ZWEI;
        let mut bild = Puffer::im_mass(320, 200, 0, zwei);
        let gw = bild.gw();
        bild.px.iter_mut().enumerate().for_each(|(i, p)| *p = ((i % gw / 9) as u16) << 11 | ((i / gw / 5) as u16 & 63) << 5 | (i * 7 % 31) as u16);
        let f = crate::thema::farben();
        let k = Kulisse::neu(bild, 0, 0, 18).unwrap();
        for m in [&f.leiste, &f.feld, &f.fenster] {
            for (l, r) in [((-24, -24, 368, 248), 0), ((4, 6, 300, 180), 24), ((10, 10, 300, 12), 6), ((8, 0, 40, 200), 20)] {
                let malen = |streifen: i32| {
                    let mut p = Puffer::im_mass(320, 200, 0x334455, zwei);
                    for y in (0..200).step_by(streifen as usize) {
                        let mut z = Zeichner::neu(&mut p);
                        (z.clip.y0, z.clip.y1) = (y, (y + streifen).min(200));
                        flaeche(&mut z, l, Ecken::rund(r), m, &k, (0, 0));
                        innen(&mut z, (60, 40, 200, 120), m, (0xFF0000, 30), &k, (0, 0));
                    }
                    p.px
                };
                assert!(malen(200) == malen(4), "{l:?} r {r}");
            }
        }
    }

    /// Z95: Weichzeichnen mit zwei Farben je Wort wie Punkt für Punkt
    /// gerechnet (höchstens eine Stufe anders).
    #[test]
    fn weichzeichnen_wie_punkt_fuer_punkt() {
        // (das grosse Bild teilen sich zwei Fäden)
        crate::zuzweit::test_helfer();
        for (b, h, radius) in [(97, 61, 18), (64, 40, 6), (30, 9, 28), (500, 301, 18)] {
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
        assert!(!gemerktes_weg());
    }

    /// H6: Am Stück gerechnet (getönt nur an den Punkten des weichen Bilds)
    /// ist das Glas dasselbe wie Punkt für Punkt, höchstens eine Stufe der
    /// Rasterung anders, im Mittel gleich hell – und jeder Ausschnitt genau
    /// derselbe wie im Ganzen.
    #[test]
    fn reihen_wie_punkt_fuer_punkt() {
        for (mass, name) in [(Mass::EINS, "1"), (Mass::FUENF_VIERTEL, "5/4"), (Mass::ZWEI, "2")] {
            let mut p = Puffer::im_mass(200, 120, 0, mass);
            let b = p.gw();
            for (i, q) in p.px.iter_mut().enumerate() {
                let (x, y) = ((i % b) as f32 / mass.faktor(), (i / b) as f32 / mass.faktor());
                let k = |v: f32| (v.clamp(0.0, 255.0)) as u32;
                *q = crate::grafik::zu565(k(x * 1.3) << 16 | k(255.0 - y * 2.2) << 8 | k(128.0 + 120.0 * (x / 20.0).sin()));
            }
            let k = Kulisse::neu(p, 0, 0, 12).unwrap();
            for m in [KLAR, Material { ton: 0xF6F8FC, deckung: 150, saettigung: 340, lesbar: 190, ..KLAR }, Material { ton: 0x101418, deckung: 120, saettigung: 300, lesbar: 60, ..KLAR }] {
                let ton = kanaele(m.ton).map(|t| t * 16);
                let (w, h) = (k.scharf.w as i32, k.scharf.h as i32);
                let farbe = |c| getoent16(c, &ton, &m, m.deckung, 0);
                let fein = |c| Reihen::fein(farbe(c));
                let (mut ganz, mut summe) = (vec![0u16; (w * h) as usize], [0.0; 3]);
                let mut r = Reihen::neu(&k, 0, w);
                for (y, z) in ganz.chunks_exact_mut(w as usize).enumerate() {
                    r.zeile(y as i32, 0, &fein, z);
                }
                for y in 0..h {
                    for x in 0..w {
                        let f = getoent(k.weich(x, y), &ton, &m, m.deckung, 0);
                        let (a, b) = (ganz[(y * w + x) as usize], raster565(f[0], f[1], f[2], x, y));
                        let genau = farbe(k.weich(x, y));
                        for (n, (s, max)) in [(11, 31), (5, 63), (0, 31)].into_iter().enumerate() {
                            let (a, b) = (i64::from(a >> s & max), i64::from(b >> s & max));
                            assert!((a - b).abs() <= 1, "Massstab {name}, ({x}, {y}), Farbe {n}: {a} statt {b}");
                            summe[n] += a as f64 - f64::from(genau[n]) / 4080.0 * max as f64;
                        }
                    }
                }
                for (n, s) in summe.iter().enumerate() {
                    let d = s / f64::from(w * h);
                    assert!(d.abs() < 0.04, "Massstab {name}, Farbe {n}: im Mittel {d:.3} Stufen daneben");
                }
                for (x, y, b) in [(0, 0, 1), (3, 5, 17), (7, 40, 90), (w - 5, h - 1, 5), (11, 33, w - 11)] {
                    let mut teil = vec![0u16; b as usize];
                    Reihen::neu(&k, x, b).zeile(y, 0, &fein, &mut teil);
                    let soll = &ganz[(y * w + x) as usize..][..b as usize];
                    assert!(teil == soll, "Massstab {name}, Ausschnitt {b} ab ({x}, {y})");
                }
            }
        }
    }

    /// Die Prüfung der Vektorfassung merkt schon eine Stufe Unterschied.
    #[test]
    fn pruefung_merkt_fehler() {
        assert!(pruefen(&EINZELN, crate::zeit::nanos).0);
        assert!(anteil_pruefen(&EINZELN, crate::zeit::nanos).0);
        let daneben = Vektor { anteil: |z, o, a| (EINZELN.anteil)(z, o, (a + 1).min(32)), ..EINZELN };
        assert!(!anteil_pruefen(&daneben, crate::zeit::nanos).0);
        // jede Lage im Speicher, jede Länge: Punkt für Punkt `mischen565`
        let (unten, oben): (Vec<u16>, Vec<u16>) = (0..200u32).map(|i| ((i * 40_503 >> 3) as u16, (i * 27_449 >> 2) as u16)).unzip();
        for (ab, bis, a) in (0..9).flat_map(|v| [(v, 200, 5), (v, v + 7, 17), (v, 60 + 2 * v, 31), (v, 199 - v, 32), (v, 90, 0)]) {
            let mut z = unten.clone();
            crate::grafik::mischen_zeile_genau(&mut z[ab..bis], &oben[ab..bis], a);
            assert!((0..200).all(|i| z[i] == if (ab..bis).contains(&i) { crate::grafik::mischen565(unten[i], oben[i], a) } else { unten[i] }), "{ab}..{bis}, {a}");
        }
        let falsch = Vektor {
            mitte: EINZELN.mitte,
            punkte: |z, k, t, n, acht| {
                (EINZELN.punkte)(z, k, t, n, acht);
                z[n / 4].0[3] ^= 1;
            },
            ..EINZELN
        };
        assert!(!pruefen(&falsch, crate::zeit::nanos).0);
        let falsch = Vektor { abdunkeln: |p, m| (EINZELN.abdunkeln)(&mut p[1..], &m[1..]), ..EINZELN };
        assert!(!pruefen(&falsch, crate::zeit::nanos).0);
        let falsch = Vektor { mischen: |z, o, f, n| (EINZELN.mischen)(z, o, f, n.max(2)), ..EINZELN };
        assert!(!pruefen(&falsch, crate::zeit::nanos).0);
    }

    /// [`Ton`] und [`Dazu`] tönen wie Schritt für Schritt gerechnet: im Mittel
    /// auf eine Zwanzigstelstufe, höchstens (kräftiges Blau, das heller
    /// werden muss) eine gute halbe daneben.
    #[test]
    fn toenung_wie_einzeln() {
        let mut weit = [0; 3];
        for f in [&crate::thema::HELL, &crate::thema::DUNKEL] {
            for m in [f.leiste, f.feld, f.fenster, f.seite, KLAR] {
                let ton = kanaele(m.ton).map(|t| t * 16);
                for (deckung, glanz) in [(m.deckung, 0), (m.deckung, 14), (m.deckung / 3, 7), (0, 0)] {
                    let (neu, dazu) = (Ton::neu(&m, deckung), Dazu::neu((0xFFFFFF, glanz)));
                    let (mut summe, mut n) = ([0; 3], 0);
                    for i in 0..16 * 16 * 16 {
                        let c = [i & 15, i >> 4 & 15, i >> 8].map(|v| v * 17 * 16);
                        let (a, b) = (dazu.auf(neu.toenen(c)), Reihen::fein(getoent16(c, &ton, &m, deckung, glanz)));
                        for k in 0..3 {
                            let d = (a[k] - b[k]) * [4, 8, 16][k];
                            weit[k] = weit[k].max(d.abs());
                            summe[k] += d;
                        }
                        n += 1;
                    }
                    assert!(summe.iter().all(|s| (s / n).abs() < 205), "dunkel {}, {deckung}, {glanz}: im Mittel {:?} von 4096", f.dunkel, summe.map(|s| s / n));
                }
            }
        }
        assert!(weit.iter().all(|w| *w < 2300), "{weit:?} von 4096");
    }

    /// Der Rand in einem Zug ([`Glasrand`]) ist der Rand Punkt für Punkt: für
    /// jedes Material beider Entwürfe, vor dem Desktop und vor anderem, auch
    /// halb ausserhalb der Kulisse und in Ausschnitten. Höchstens eine Stufe
    /// daneben (die Rasterung), im Mittel gleich hell.
    #[test]
    fn rand_wie_punkt_fuer_punkt() {
        for (mass, farben) in [Mass::EINS, Mass::FUENF_VIERTEL, Mass::ZWEI].into_iter().flat_map(|m| [(m, &crate::thema::HELL), (m, &crate::thema::DUNKEL)]) {
            let mut p = Puffer::im_mass(240, 150, 0, mass);
            let (b, h) = (p.gw() as i32, p.gh() as i32);
            for (i, q) in p.px.iter_mut().enumerate() {
                let (x, y) = ((i as i32 % b) as f32 / mass.faktor(), (i as i32 / b) as f32 / mass.faktor());
                let f = |v: f32| (v.clamp(0.0, 1.0) * 255.0) as u32;
                // weiche Farben, bunte Streifen und Schwarz neben Weiss
                *q = crate::grafik::zu565(match x as i32 / 60 {
                    0 => f(x / 60.0) << 16 | f(1.0 - y / 150.0) << 8 | f(0.5 + 0.5 * (x / 9.0).sin()),
                    1 => [0xFF2010, 0x10C040, 0x2030F0, 0xF0E020][(x as usize + y as usize) / 7 % 4],
                    2 => f(y / 150.0) * 0x010101,
                    _ => if (x as i32 / 5 + y as i32 / 5) % 2 == 0 { 0xFFFFFF } else { 0 },
                });
            }
            for stand in [0, 1] {
                let k = Kulisse { stand, ..Kulisse::neu(Puffer { px: p.px.clone(), ..p }, 0, 0, 12).unwrap() };
                let bunt = Material { scharf: 256, farbig: 40, lesbar: 0, ..farben.leiste };
                for (n, m) in [farben.feld, farben.seite, farben.leiste, farben.fenster, Material { scharf: 0, ..farben.leiste }, bunt, KLAR].iter().enumerate() {
                    let m = m.im_mass(mass);
                    for (l, r) in [((8, 9, 220, 130), 20), ((30, 40, 60, 26), 13), ((-20, -10, 150, 70), 16), ((170, 100, 90, 80), 24), ((0, 0, 240, 150), 0), ((100, 20, 9, 60), 4)] {
                        let (l, e) = (Lage { mass, ox: 0, oy: 0 }.kasten(l.0, l.1, l.2, l.3), ecken_im_mass(Ecken::rund(r), mass));
                        let mut bilder = [0, 1].map(|_| Puffer { w: b as usize, h: h as usize, px: p.px.clone(), mass: Mass::EINS });
                        for (i, p) in bilder.iter_mut().enumerate() {
                            let mut z = Zeichner::neu(p);
                            if i == 0 { flaeche_rechnen(&mut z, l, e, &m, &k, (0, 0)) } else { flaeche_einzeln(&mut z, l, e, &m, &k, (0, 0), false) }
                        }
                        let [neu, alt] = &bilder;
                        let (mut summe, mut weit, mut wo) = ([0i64; 3], 0, 0);
                        for (i, (a, b)) in neu.px.iter().zip(&alt.px).enumerate() {
                            for (n, (s, max)) in [(11, 31), (5, 63), (0, 31)].into_iter().enumerate() {
                                let d = i64::from(a >> s & max) - i64::from(b >> s & max);
                                summe[n] += d;
                                if d.abs() > weit {
                                    (weit, wo) = (d.abs(), i as i32);
                                }
                            }
                        }
                        let punkte = Zeichner::neu(&mut bilder[0]).sichtbar(l.0, l.1, l.2, l.3).flaeche().max(1);
                        let wer = || format!("{mass:?}, dunkel {}, vor {stand}, Material {n}, {l:?}", farben.dunkel);
                        assert!(weit <= 1, "{}: {weit} Stufen bei ({}, {})", wer(), wo % b - l.0, wo / b - l.1);
                        assert!(summe.iter().zip([31, 63, 31]).all(|(s, max)| s.abs() * 31 * 6 < punkte * max), "{}: {summe:?} von {punkte}", wer());
                    }
                }
            }
        }
    }

    use crate::grafik::zu565;

    fn bild(w: usize, h: usize, f: impl Fn(i32, i32) -> u32) -> Puffer {
        Puffer { w, h, px: (0..w * h).map(|i| zu565(f((i % w) as i32, (i / w) as i32))).collect(), mass: crate::mass::Mass::EINS }
    }

    const KLAR: Material = Material { ton: 0xFFFFFF, deckung: 0, randklar: 0, saettigung: 256, rand: 0, brechung: 0, scharf: 256, farbig: 0, licht: 0, glanz: 0, lesbar: 0 };

    /// Helles Glas wird über dunklem Grund so hell, wie es die Schrift braucht,
    /// dunkles über hellem so dunkel; wo es ohnehin reicht, ändert sich
    /// nichts – auch nicht, wenn der Grund so hell ist wie die Tönung.
    #[test]
    fn glas_bleibt_lesbar() {
        let hell = |c: [i32; 3]| (helle(&c.map(|v| v / 65_793)) / 16.0) as i32;
        for f in [&crate::thema::HELL, &crate::thema::DUNKEL] {
            for m in [f.leiste, f.feld, f.fenster, f.seite] {
                let (ton, ohne) = (Ton::neu(&m, m.deckung), Ton::neu(&Material { lesbar: 0, ..m }, m.deckung));
                for v in 0..=255 {
                    for c in [[v, v, v], [v / 2, v / 3, v], [v, v / 2, v / 4]] {
                        let c = c.map(|k| k * 16);
                        let (a, b) = (hell(ton.toenen(c)), hell(ohne.toenen(c)));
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

    /// Die Abkürzung in [`Ton::lesbar`] lässt nichts durch, was es nötig
    /// hätte.
    #[test]
    fn lesbar_kurz_wie_genau() {
        for f in [&crate::thema::HELL, &crate::thema::DUNKEL] {
            let (m, g) = (f.fenster, (f.fenster.lesbar * 16) as f32);
            let ton = Ton::neu(&m, m.deckung);
            let mut noetig = 0;
            for r in (-600..5000).step_by(280) {
                for gr in (-600..5000).step_by(280) {
                    for b in (-600..5000).step_by(280) {
                        let s = [r, gr, b];
                        let fehlt = if f.dunkel { helle(&s) > g + 1.0 } else { helle(&s) < g - 1.0 };
                        let fein = s.map(|v| v * 65_793);
                        let anders = ton.lesbar(fein, 256).0 != fein;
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
        let stufen = [0, 51, 102, 153, 204, 255];
        for r in stufen {
            for g in stufen {
                for b in stufen {
                    let c = [r, g, b];
                    let bild = Kulisse::neu(Puffer::neu(32, 32, (r << 16 | g << 8 | b) as u32), 0, 0, 4).unwrap();
                    let auf_bild = crate::thema::farben_ueber(Some(&bild), (0, 0, 32, 32));
                    for (f, m) in [&crate::thema::HELL, &crate::thema::DUNKEL].iter().flat_map(|f| [f.feld, f.fenster, f.seite].map(|m| (*f, m))).chain([(auf_bild, auf_bild.leiste)]) {
                        let grund = Ton::neu(&m, m.deckung).toenen(c.map(|v| v * 16)).map(|v| (v >> 20).clamp(0, 255));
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

    /// Wer sich zuerst den Stand merkt und dann zeichnet, darf kein altes
    /// Bild für das neue halten.
    #[test]
    fn stand_nie_vor_der_kulisse() {
        let _allein = SPEICHER.lock().unwrap_or_else(|e| e.into_inner());
        let ende = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|s| {
            s.spawn(|| {
                for i in 0..400 {
                    desktop_setzen(Kulisse::neu(bild(16, 16, |_, _| i), 0, 0, 4));
                }
                ende.store(true, core::sync::atomic::Ordering::SeqCst);
            });
            while !ende.load(core::sync::atomic::Ordering::SeqCst) {
                let stand = DESKTOP_STAND.load(core::sync::atomic::Ordering::SeqCst);
                if let Some(k) = desktop() {
                    assert!(k.stand.wrapping_sub(stand) as i32 >= 0, "Stand {stand}, Kulisse noch {}", k.stand);
                }
            }
        });
        desktop_setzen(None);
        faden_weg(crate::eigene_tid().unwrap_or(0));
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

    #[test]
    fn farbsumme_wie_einzeln() {
        for n in [1usize, 7, 32] {
            for ab in (0..=0xFFFFu32).step_by(37) {
                let p: Vec<u16> = (0..n as u32).map(|i| if ab % 5 == 0 { 0xFFFF } else { (ab + i * 7919) as u16 }).collect();
                let mut s = [3, 5, 7];
                farbsumme(&mut s, &p);
                let soll: [u32; 3] = core::array::from_fn(|k| [3, 5, 7][k] + p.iter().map(|c| von565(*c) >> (16 - 8 * k) & 255).sum::<u32>());
                assert_eq!(s, soll, "{n} Punkte ab {ab:04X}");
            }
        }
    }

    #[test]
    fn hoch17_wie_powf() {
        for i in 0..=200_000 {
            let x = i as f32 / 200_000.0;
            assert!((hoch17(x) - x.powf(1.7)).abs() < 5e-7, "{x}: {} statt {}", hoch17(x), x.powf(1.7));
        }
    }

    /// Die Taskleiste wird breiter und schmaler: Was sie von der Fläche davor
    /// übernimmt, ist Punkt für Punkt dasselbe wie neu gerechnet.
    #[test]
    fn anders_breit_wie_neu() {
        let _allein = SPEICHER.lock().unwrap_or_else(|e| e.into_inner());
        let mut bild = Puffer::neu(400, 120, 0);
        bild.px.iter_mut().enumerate().for_each(|(i, p)| *p = ((i % 400 * 3 + i / 400 * 5) as u32).wrapping_mul(0x0841) as u16);
        let mut k = Kulisse::neu(bild, 0, 0, 18).unwrap();
        k.stand = 4712;
        for m in [crate::thema::farben().leiste, crate::thema::farben().fenster] {
            for (h, r) in [(40, 20), (90, 18)] {
                let da = |w: i32| STUECKE.lock().unwrap().1.iter().filter(|s| s.l == (7, 5, w, h) && s.stand == 4712).count();
                let mut uebernommen = 0;
                for w in [60, 100, 99, 180, 141, 300, 40] {
                    let malen = |merken: bool| {
                        let mut p = Puffer::neu(400, 120, 0x3A7B51);
                        let mut z = Zeichner::neu(&mut p);
                        let l = (7, 5, w, h);
                        if merken {
                            flaeche(&mut z, l, Ecken::rund(r), &m, &k, (0, 0));
                        } else {
                            flaeche_rechnen(&mut z, l, Ecken::rund(r), &m, &k, (0, 0));
                        }
                        p.px
                    };
                    let mut px = vec![0; (w * 3) as usize];
                    let (von, bis) = spalten_uebernehmen(&STUECKE.lock().unwrap().1, (7, 5, w, h), Ecken::rund(r), &m, &k, (0, 0, w, 3), &mut px);
                    uebernommen += bis - von;
                    assert!(malen(true) == malen(false) && da(w) == 1, "{w}x{h}");
                }
                assert!(uebernommen > 300, "{uebernommen} Spalten");
            }
        }
        STUECKE.lock().unwrap().1.retain(|s| s.stand != 4712);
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
            assert!(stueck_bereiten((0, 0), gross, Ecken::rund(18), &m, &k, t));
        }
        for i in 0..10 {
            let l = (20 + i, 10, 420 + 8 * i, 240);
            for t in teile(l.2, l.3) {
                assert!(stueck_bereiten((0, 0), l, Ecken::rund(18), &m, &k, t));
            }
            assert_eq!((da(gross), da(l)), (4, 4), "nach dem kleinen Fenster {i}");
        }
        assert_eq!(da((20, 10, 420, 240)), 0, "das älteste kleine ist gegangen");
    }
}
