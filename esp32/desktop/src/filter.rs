//! Bilder in anderer Grösse zeigen (H4), Zeile für Zeile und ohne
//! Zwischenbild: vergrössert wird zwischen den Punkten gemittelt, verkleinert
//! über das ganze Feld, das ein Punkt des Ziels bedeckt. Jede Zeile der
//! Quelle wird nur einmal waagrecht gerechnet; die Kosten wachsen mit den
//! gelesenen Punkten, nicht mit dem Massstab. Ganzzahlig, weil der P4 bei
//! jedem Wisch rund eine halbe Million Punkte rechnet.
//!
//! Farben sind 0xAARRGGBB, mit der Deckkraft malgenommen: So färben
//! durchsichtige Punkte die Kante nicht.

/// Punkte der Quelle, zeilenweise.
#[derive(Clone, Copy)]
pub enum Quelle<'a> {
    Rgba(&'a [u32]),
    Rgb565(&'a [u16]),
}

/// Eine Richtung: Punkt `x` des Ziels zeigt die Quelle von `von + x · schritt`
/// an, einen `schritt` breit.
#[derive(Clone, Copy)]
struct Achse {
    von: f64,
    schritt: f64,
    /// Punkte der Quelle
    n: u32,
    /// Breite des gemittelten Felds in 1/256; 0 = zwischen zwei Punkten
    feld: u32,
    /// 2^32 / feld
    kehrwert: u32,
    /// nur der nächste Punkt
    grob: bool,
}

impl Achse {
    fn neu(n: usize, schritt: f64, von: f64, grob: bool) -> Achse {
        let n = n.max(1) as u32;
        let feld = if schritt > 1.0 && !grob { ((schritt * 256.0).round() as u32).clamp(1, (n * 256).min(1 << 24)) } else { 0 };
        let kehrwert = if feld > 256 { (1u64 << 32).div_ceil(u64::from(feld)) as u32 } else { 0 };
        Achse { von, schritt, n, feld: if feld > 256 { feld } else { 0 }, kehrwert, grob: grob && schritt > 1.0 }
    }

    /// Stelle in der Quelle in 1/256: Anfang des Felds, sonst der Punkt davor
    /// und wie weit es zum nächsten ist.
    fn stelle(&self, x: i32) -> u32 {
        let v = |x: f64| self.von + x * self.schritt;
        let x = f64::from(x);
        let max = |b: u32| f64::from(self.n * 256 - b);
        if self.feld > 0 {
            (v(x) * 256.0).round().clamp(0.0, max(self.feld)) as u32
        } else if self.grob {
            v(x + 0.5).clamp(0.0, f64::from(self.n - 1)) as u32 * 256
        } else {
            ((v(x + 0.5) - 0.5) * 256.0).round().clamp(0.0, max(256)) as u32
        }
    }
}

/// Mittel aus `a` und `b`, `f` von 256 Teilen `b`.
#[inline]
fn zwischen(a: u32, b: u32, f: u32) -> u32 {
    // a · (256 − f) + b · f = 256 · a + (b − a) · f, auch zu zweit in einem Wort
    let summe = |a: u32, b: u32| (a << 8).wrapping_add(b.wrapping_sub(a).wrapping_mul(f)).wrapping_add(0x80_0080);
    let rb = summe(a & 0xFF_00FF, b & 0xFF_00FF) >> 8 & 0xFF_00FF;
    let ag = summe(a >> 8 & 0xFF_00FF, b >> 8 & 0xFF_00FF) & 0xFF00_FF00;
    ag | rb
}

/// Gewichtete Summe je Kanal.
type Summe = [u32; 4];

#[inline]
fn dazu(s: &mut Summe, p: u32, g: u32) {
    s[0] += (p & 255) * g;
    s[1] += (p >> 8 & 255) * g;
    s[2] += (p >> 16 & 255) * g;
    s[3] += (p >> 24) * g;
}

#[inline]
fn mittel(s: &Summe, a: &Achse) -> u32 {
    let k = |v: u32| (u64::from(v + a.feld / 2) * u64::from(a.kehrwert) >> 32) as u32;
    k(s[3]) << 24 | k(s[2]) << 16 | k(s[1]) << 8 | k(s[0])
}

/// Eine Zeile der Quelle (`punkt`) auf die Breite des Ziels bringen.
fn waagrecht(punkt: impl Fn(usize) -> u32, a: &Achse, spalten: &[u32], aus: &mut [u32]) {
    if a.feld == 0 {
        for (z, &s) in aus.iter_mut().zip(spalten) {
            let (i, f) = ((s >> 8) as usize, s & 255);
            *z = if f == 0 { punkt(i) } else { zwischen(punkt(i), punkt(i + 1), f) };
        }
        return;
    }
    for (z, &s) in aus.iter_mut().zip(spalten) {
        let ende = s + a.feld - 1;
        let (i, j) = ((s >> 8) as usize, (ende >> 8) as usize);
        let mut summe = [0; 4];
        dazu(&mut summe, punkt(i), 256 - (s & 255));
        (i + 1..j).for_each(|k| dazu(&mut summe, punkt(k), 256));
        if j > i {
            dazu(&mut summe, punkt(j), (ende & 255) + 1);
        }
        *z = mittel(&summe, a);
    }
}

pub struct Filter<'a> {
    q: Quelle<'a>,
    x: Achse,
    y: Achse,
    spalten: Vec<u32>,
    /// zwei fertige Zeilen der Quelle: Nummer + 1 (0 = keine) und Punkte
    zeilen: [(u32, Vec<u32>); 2],
    summen: Vec<Summe>,
}

impl<'a> Filter<'a> {
    /// Quelle `q` aus `w` × `h` Punkten; je Richtung `(von, schritt)`: Der Punkt
    /// `x` des Ziels zeigt sie ab `von + x · schritt`. Gerechnet werden die
    /// `breite` Punkte ab `x0`. `grob`: verkleinert nur der nächste Punkt
    /// (schnell, solange sich das Bild bewegt).
    pub fn neu(q: Quelle<'a>, (w, h): (usize, usize), x: (f64, f64), y: (f64, f64), (x0, breite): (i32, usize), grob: bool) -> Filter<'a> {
        let (x, y) = (Achse::neu(w, x.1, x.0, grob), Achse::neu(h, y.1, y.0, grob));
        let leer = || (0, vec![0; breite]);
        Filter {
            q,
            x,
            y,
            spalten: (x0..).take(breite).map(|i| x.stelle(i)).collect(),
            zeilen: [leer(), leer()],
            summen: if y.feld > 0 { vec![[0; 4]; breite] } else { Vec::new() },
        }
    }

    /// Zeile `j` der Quelle rechnen, wenn sie noch nicht da ist.
    fn bereit(&mut self, j: u32) -> usize {
        let platz = (j & 1) as usize;
        let (nr, aus) = &mut self.zeilen[platz];
        if *nr != j + 1 {
            *nr = j + 1;
            let ab = j as usize * self.x.n as usize;
            match self.q {
                Quelle::Rgba(px) => {
                    let z = &px[ab..][..self.x.n as usize];
                    let punkt = |i: usize| match z[i] {
                        p if p >> 24 == 255 => p,
                        p => {
                            let k = |s: u32| ((p >> s & 255) * (p >> 24) + 127) / 255 << s;
                            p & 0xFF00_0000 | k(16) | k(8) | k(0)
                        }
                    };
                    waagrecht(punkt, &self.x, &self.spalten, aus);
                }
                Quelle::Rgb565(px) => {
                    let z = &px[ab..][..self.x.n as usize];
                    waagrecht(|i| 0xFF00_0000 | kern::grafik::von565(z[i]), &self.x, &self.spalten, aus);
                }
            }
        }
        platz
    }

    /// Zeile `y` des Ziels.
    pub fn zeile(&mut self, y: i32, aus: &mut [u32]) {
        let s = self.y.stelle(y);
        let j = s >> 8;
        if self.y.feld == 0 {
            let a = self.bereit(j);
            let f = s & 255;
            if f == 0 {
                aus.copy_from_slice(&self.zeilen[a].1);
                return;
            }
            let b = self.bereit(j + 1);
            for ((z, &p), &q) in aus.iter_mut().zip(&self.zeilen[a].1).zip(&self.zeilen[b].1) {
                *z = zwischen(p, q, f);
            }
            return;
        }
        let ende = s + self.y.feld - 1;
        self.summen.fill([0; 4]);
        for k in j..=ende >> 8 {
            let g = if k == j { 256 - (s & 255) } else if k == ende >> 8 { (ende & 255) + 1 } else { 256 };
            let a = self.bereit(k);
            self.summen.iter_mut().zip(&self.zeilen[a].1).for_each(|(s, &p)| dazu(s, p, g));
        }
        for (z, s) in aus.iter_mut().zip(&self.summen) {
            *z = mittel(s, &self.y);
        }
    }
}

/// Ein deckendes Bild nur vergrössert, gleich in RGB565 – für Animationen
/// (K358): Alle drei Farben rechnen zusammen in einem Wort, höchstens zwei
/// Stufen neben [`Filter`]. Masse wie bei [`Filter::neu`], ab Zeile `y0`.
pub fn vergroessern(q: &[u32], (w, h): (usize, usize), x: (f64, f64), y: (f64, f64), (x0, y0, breite): (i32, i32, usize), aus: &mut [u16]) {
    // Grün oben, dazwischen je fünf Bits Platz
    const FARBEN: u32 = 0x07E0_F81F;
    let misch = |a: u32, b: u32, f: u32| (a << 5).wrapping_add(b.wrapping_sub(a).wrapping_mul(f)).wrapping_add(0x0200_8010) >> 5 & FARBEN;
    let (x, y) = (Achse::neu(w, x.1, x.0, false), Achse::neu(h, y.1, y.0, false));
    let anteil = |s: u32| (s & 255) + 4 >> 3;
    let spalten: Vec<(usize, u32)> = (x0..).take(breite).map(|i| x.stelle(i)).map(|s| ((s >> 8) as usize, anteil(s))).collect();
    let (Some(&(von, _)), Some(&(bis, _))) = (spalten.first(), spalten.last()) else { return };
    let mut roh = vec![0u32; w + 1];
    let mut zeilen = [(0, vec![0u32; breite]), (0, vec![0u32; breite])];
    for (z, i) in aus.chunks_exact_mut(breite).zip(y0..) {
        let s = y.stelle(i);
        let (j, f) = ((s >> 8) as usize, anteil(s));
        for j in j..=(j + 1).min(h - 1) {
            let (nr, ziel) = &mut zeilen[j & 1];
            if *nr != j + 1 {
                *nr = j + 1;
                for (r, &p) in roh[von..].iter_mut().zip(&q[j * w..][von..(bis + 2).min(w)]) {
                    *r = p << 11 & 0x07E0_0000 | p >> 8 & 0xF800 | p >> 3 & 0x1F;
                }
                for (z, &(i, f)) in ziel.iter_mut().zip(&spalten) {
                    *z = misch(roh[i], roh[i + 1], f);
                }
            }
        }
        for ((z, &a), &b) in z.iter_mut().zip(&zeilen[j & 1].1).zip(&zeilen[!j & 1].1) {
            let p = misch(a, b, f);
            *z = (p | p >> 16) as u16;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bild(px: &[u32], (w, h): (usize, usize), (zw, zh): (usize, usize), grob: bool) -> Vec<u32> {
        let k = |n: usize, z: usize| (0.0, n as f64 / z as f64);
        let mut f = Filter::neu(Quelle::Rgba(px), (w, h), k(w, zw), k(h, zh), (0, zw), grob);
        let mut aus = vec![0; zw * zh];
        aus.chunks_exact_mut(zw).enumerate().for_each(|(y, z)| f.zeile(y as i32, z));
        aus
    }

    #[test]
    fn eine_farbe_bleibt_in_jeder_groesse() {
        for c in [0xFFFF_FFFFu32, 0xFF00_0000, 0xFF12_C8FE] {
            let q = vec![c; 97 * 61];
            for ziel in [(97, 61), (13, 7), (96, 60), (300, 200), (1, 1), (50, 200)] {
                assert!(bild(&q, (97, 61), ziel, false).iter().all(|&p| p == c), "{c:08X} auf {ziel:?}");
            }
        }
    }

    #[test]
    fn gleiche_groesse_ist_dasselbe_bild() {
        let q: Vec<u32> = (0..40 * 30).map(|i| 0xFF00_0000 | (i as u32).wrapping_mul(0x9E37_79B1) >> 8).collect();
        assert!(bild(&q, (40, 30), (40, 30), false) == q);
        assert!(bild(&q, (40, 30), (40, 30), true) == q);
    }

    /// Verkleinert zählt jeder Punkt der Quelle gleich viel: das Schachbrett
    /// wird mittelgrau statt fleckig.
    #[test]
    fn verkleinern_mittelt_das_ganze_feld() {
        let q: Vec<u32> = (0..90 * 90).map(|i| if (i % 90 + i / 90) % 2 == 0 { 0xFFFF_FFFF } else { 0xFF00_0000 }).collect();
        for ziel in [(45, 45), (30, 30), (22, 22)] {
            assert!(bild(&q, (90, 90), ziel, false).iter().all(|p| (p & 255).abs_diff(128) <= 16), "{ziel:?}");
        }
        // gröber gerechnet bleibt es schwarz und weiss
        assert!(bild(&q, (90, 90), (45, 45), true).iter().all(|p| matches!(p & 255, 0 | 255)));
    }

    #[test]
    fn vergroessern_ergibt_einen_weichen_verlauf() {
        let z = bild(&[0xFF00_0000, 0xFFFF_FFFF], (2, 1), (16, 1), false);
        assert!(z.windows(2).all(|p| p[1] & 255 >= p[0] & 255 && (p[1] & 255) - (p[0] & 255) <= 40), "{z:08X?}");
        assert_eq!((z[0], z[15]), (0xFF00_0000, 0xFFFF_FFFF));
        // durchsichtiges Rot färbt den Rand nicht
        let z = bild(&[0x00FF_0000, 0xFF00_FF00], (2, 1), (8, 1), false);
        assert!(z.iter().all(|p| p >> 16 & 255 == 0), "{z:08X?}");
    }

    /// Der schnelle Weg für Animationen: ganzes Bild und Ausschnitt fast wie
    /// der genaue, einfarbige Flächen genau gleich.
    #[test]
    fn schnell_vergroessert_wie_genau() {
        let (w, h) = (64usize, 48usize);
        let bunt: Vec<u32> = (0..w * h).map(|i| 0xFF00_0000 | (i as u32).wrapping_mul(0x9E37_79B1) >> 8).collect();
        let verlauf: Vec<u32> = (0..w * h).map(|i| 0xFF00_0000 | (i % w * 4) as u32 * 0x01_0001 | ((i / w * 5) as u32) << 8).collect();
        for (q, name, erlaubt) in [(&bunt, "bunt", 2), (&verlauf, "Verlauf", 1), (&vec![0xFF12_C8FE; w * h], "eine Farbe", 0)] {
            for s in [1.0, 0.76, 0.4, 0.11] {
                let (zw, zh) = ((w as f64 / s) as usize, (h as f64 / s) as usize);
                let mut genau = Filter::neu(Quelle::Rgba(q), (w, h), (0.0, s), (0.0, s), (0, zw), false);
                let mut soll = vec![0u32; zw * zh];
                soll.chunks_exact_mut(zw).zip(0..).for_each(|(z, y)| genau.zeile(y, z));
                for (l, o, b, n) in [(0, 0, zw, zh), (7, 9, zw - 12, zh - 11), (zw - 1, zh - 1, 1, 1)] {
                    let mut ist = vec![0u16; b * n];
                    vergroessern(q, (w, h), (0.0, s), (0.0, s), (l as i32, o as i32, b), &mut ist);
                    for (i, &p) in ist.iter().enumerate() {
                        let g = kern::grafik::zu565(soll[(o + i / b) * zw + l + i % b]);
                        let weg = [(11, 31), (5, 63), (0, 31)].map(|(v, m)| (p >> v & m).abs_diff(g >> v & m) / if m == 63 { 2 } else { 1 });
                        assert!(weg.iter().all(|&d| d <= erlaubt), "{name} bei {s}, Punkt {i}: {p:04X} statt {g:04X}");
                    }
                }
            }
        }
    }

    /// Ein Ausschnitt zeigt dasselbe wie das ganze Bild an dieser Stelle.
    #[test]
    fn ausschnitt_wie_das_ganze() {
        let q: Vec<u32> = (0..64 * 48).map(|i| 0xFF00_0000 | (i as u32).wrapping_mul(0x9E37_79B1) >> 8).collect();
        for s in [0.4, 1.0, 1.7] {
            let zw = (64.0 / s) as usize;
            let mut ganz = Filter::neu(Quelle::Rgba(&q), (64, 48), (0.0, s), (0.0, s), (0, zw), false);
            let mut teil = Filter::neu(Quelle::Rgba(&q), (64, 48), (0.0, s), (0.0, s), (5, zw - 9), false);
            let (mut a, mut b) = (vec![0; zw], vec![0; zw - 9]);
            for y in [20, 3, 4] {
                ganz.zeile(y, &mut a);
                teil.zeile(y, &mut b);
                assert!(a[5..zw - 4] == b, "Zeile {y} bei {s}");
            }
        }
    }
}
