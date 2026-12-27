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
    let rb = ((a & 0xFF_00FF) * (256 - f) + (b & 0xFF_00FF) * f + 0x80_0080) >> 8 & 0xFF_00FF;
    let ag = ((a >> 8 & 0xFF_00FF) * (256 - f) + (b >> 8 & 0xFF_00FF) * f + 0x80_0080) & 0xFF00_FF00;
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
