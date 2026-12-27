//! H5: Bild der JPEG-Einheit (YUV444, drei Byte je Punkt) in einem Zug
//! umrechnen und rastern. Dasselbe Ergebnis wie [`ycbcr`] und danach
//! `kern::glas::raster565`, aber nur mit Tafeln und Zusammenzählen: Für ein
//! Hintergrundbild am Waveshare sind das 0,9 Millionen Punkte.

use kern::glas::raster565;

/// Lage von Y, Cb, Cr im gepackten YUV444-Punkt der JPEG-Einheit (am Board
/// gemessen, siehe `testbilder`: beste Übereinstimmung mit der Software).
pub const YUV_LAGE: [usize; 3] = [2, 1, 0];

/// YCbCr (JFIF, voller Bereich) → 0xFFRRGGBB.
pub fn ycbcr(y: u8, cb: u8, cr: u8) -> u32 {
    let (y, cb, cr) = (i32::from(y) << 16, i32::from(cb) - 128, i32::from(cr) - 128);
    let k = |v: i32| ((v + (1 << 15)) >> 16).clamp(0, 255) as u32;
    let r = k(y + 91_881 * cr);
    let g = k(y - 22_554 * cb - 46_802 * cr);
    let b = k(y + 116_130 * cb);
    0xFF00_0000 | r << 16 | g << 8 | b
}

/// So weit reichen die Farbanteile vor dem Begrenzen: −227 bis 480.
const NULL: i32 = 256;
const WERTE: usize = 768;

/// Tafeln zum Umrechnen, 28 KB im Heap (für den Stapel eines Programms wären
/// sie zu gross).
pub struct Raster {
    /// 256 je Cr: was zu Rot kommt und (in 1/65536) zu Grün
    cr: Vec<(i32, i32)>,
    /// 256 je Cb: was zu Blau kommt und zu Grün
    cb: Vec<(i32, i32)>,
    /// je Schwelle der Rasterung (vier Zeilen zu vier) [`WERTE`] Anteile ab
    /// [`NULL`] → 5 bzw. 6 Bit
    fuenf: Vec<u8>,
    sechs: Vec<u8>,
}

impl Raster {
    /// Tafeln rechnen; None, wenn der Speicher fehlt.
    #[cfg_attr(target_os = "espidf", optimize(speed))]
    pub fn neu() -> Option<Raster> {
        let mut t = Raster { cr: Vec::new(), cb: Vec::new(), fuenf: Vec::new(), sechs: Vec::new() };
        t.cr.try_reserve_exact(256).ok()?;
        t.cb.try_reserve_exact(256).ok()?;
        t.fuenf.try_reserve_exact(16 * WERTE).ok()?;
        t.sechs.try_reserve_exact(16 * WERTE).ok()?;
        let rund = 1 << 15;
        t.cr.extend((-128..128).map(|c| ((91_881 * c + rund) >> 16, rund - 46_802 * c)));
        t.cb.extend((-128..128).map(|c| ((116_130 * c + rund) >> 16, -22_554 * c)));
        for i in 0..16 {
            for v in 0..WERTE as i32 {
                let c = v - NULL;
                let p = raster565(c, c, c, i % 4, i / 4);
                t.fuenf.push((p & 31) as u8);
                t.sechs.push((p >> 5 & 63) as u8);
            }
        }
        Some(t)
    }

    /// Zeile `y` des Bilds: `q` hat drei Byte je Punkt von `ziel`.
    #[cfg_attr(target_os = "espidf", optimize(speed))]
    pub fn zeile(&self, q: &[u8], y: usize, ziel: &mut [u16]) {
        let reihe = |t: &'_ [u8]| -> [*const u8; 4] { core::array::from_fn(|x| t[((y & 3) * 4 + x) * WERTE..][..WERTE].as_ptr()) };
        let (fuenf, sechs) = (reihe(&self.fuenf), reihe(&self.sechs));
        let (cr, cb) = (&self.cr[..256], &self.cb[..256]);
        let punkt = |q: &[u8], x: usize| -> u16 {
            let (r, gr) = cr[usize::from(q[YUV_LAGE[2]])];
            let (b, gb) = cb[usize::from(q[YUV_LAGE[1]])];
            let y = i32::from(q[YUV_LAGE[0]]) + NULL;
            let g = y + ((gr + gb) >> 16);
            debug_assert!([y + r, g, y + b].iter().all(|v| (0..WERTE as i32).contains(v)));
            // SAFETY: Mit den Tafeln aus `neu` liegen alle drei Anteile
            // zwischen −227 und 480, die Stellen also in 0..WERTE (der Test
            // geht alle Farben durch); jede Reihe hat WERTE Einträge.
            unsafe { u16::from(*fuenf[x].add((y + r) as usize)) << 11 | u16::from(*sechs[x].add(g as usize)) << 5 | u16::from(*fuenf[x].add((y + b) as usize)) }
        };
        let vier = ziel.len() & !3;
        let ((z, z_rest), (q, q_rest)) = (ziel.split_at_mut(vier), q.split_at(3 * vier));
        for (z, q) in z.chunks_exact_mut(4).zip(q.chunks_exact(12)) {
            z[0] = punkt(&q[..3], 0);
            z[1] = punkt(&q[3..6], 1);
            z[2] = punkt(&q[6..9], 2);
            z[3] = punkt(&q[9..], 3);
        }
        for (x, (z, q)) in z_rest.iter_mut().zip(q_rest.chunks_exact(3)).enumerate() {
            *z = punkt(q, x);
        }
    }

    /// Das ganze Bild: `breit` Punkte je Zeile der Quelle, `ziel` in Zeilen zu
    /// `w`. `bpp` = 1: Graustufen.
    #[cfg_attr(target_os = "espidf", optimize(speed))]
    pub fn bild(&self, q: &[u8], breit: usize, bpp: usize, w: usize, ziel: &mut [u16]) {
        for (y, (z, q)) in ziel.chunks_exact_mut(w.max(1)).zip(q.chunks_exact((breit * bpp).max(1))).enumerate() {
            if bpp == 3 {
                self.zeile(q, y, z);
            } else {
                for (x, (z, &g)) in z.iter_mut().zip(q).enumerate() {
                    *z = raster565(g.into(), g.into(), g.into(), x as i32, y as i32);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn soll(q: &[u8], x: usize, y: usize) -> u16 {
        let c = ycbcr(q[YUV_LAGE[0]], q[YUV_LAGE[1]], q[YUV_LAGE[2]]);
        raster565((c >> 16 & 255) as i32, (c >> 8 & 255) as i32, (c & 255) as i32, x as i32, y as i32)
    }

    /// Alle 16,7 Millionen Farben, jede an einer anderen Stelle des Rasters,
    /// und jede Schwelle mit allen Farben eines groben Rasters.
    #[test]
    fn jede_farbe_wie_bisher() {
        let t = Raster::neu().unwrap();
        let (mut q, mut z) = (vec![0u8; 256 * 3], vec![0u16; 256]);
        for u in 0..=255u8 {
            for v in 0..=255u8 {
                for (i, p) in q.chunks_exact_mut(3).enumerate() {
                    p[YUV_LAGE[0]] = i as u8;
                    p[YUV_LAGE[1]] = u;
                    p[YUV_LAGE[2]] = v;
                }
                let y = usize::from(u ^ v);
                t.zeile(&q, y, &mut z);
                for (x, (z, p)) in z.iter().zip(q.chunks_exact(3)).enumerate() {
                    assert_eq!(*z, soll(p, x, y), "Farbe {p:?} bei {x}, {y}");
                }
            }
        }
        for i in 0..52 * 52 * 52 {
            let p = [i % 52, i / 52 % 52, i / 2704].map(|v| (v * 5) as u8);
            let q = [p; 4].concat();
            for y in 0..4 {
                let mut z = [0u16; 4];
                t.zeile(&q, y, &mut z);
                for (x, z) in z.iter().enumerate() {
                    assert_eq!(*z, soll(&p, x, y), "Farbe {p:?} bei {x}, {y}");
                }
            }
        }
    }

    /// Breiten, die nicht durch vier gehen, Zeilen mit Rand und Graustufen.
    #[test]
    fn ganze_bilder() {
        let t = Raster::neu().unwrap();
        for (w, breit, h) in [(13usize, 16usize, 7usize), (16, 16, 5), (3, 8, 2), (1, 8, 9)] {
            for bpp in [1, 3] {
                let q: Vec<u8> = (0..breit * h * bpp).map(|i| (i * 89 % 251) as u8).collect();
                let mut z = vec![0u16; w * h];
                t.bild(&q, breit, bpp, w, &mut z);
                for (i, &z) in z.iter().enumerate() {
                    let (x, y) = (i % w, i / w);
                    let p = &q[(y * breit + x) * bpp..][..bpp];
                    let g = i32::from(p[0]);
                    assert_eq!(z, if bpp == 3 { soll(p, x, y) } else { raster565(g, g, g, x as i32, y as i32) }, "{w}/{breit} {bpp}: {x}, {y}");
                }
            }
        }
    }

    #[test]
    #[ignore = "Messung, kein Test"]
    fn tempo() {
        let (w, h) = (1280, 720);
        let q: Vec<u8> = (0..w * h * 3).map(|i| (i * 89 % 251) as u8).collect();
        let mut z = vec![0u16; w * h];
        for _ in 0..3 {
            let ab = std::time::Instant::now();
            let t = Raster::neu().unwrap();
            let tafeln = ab.elapsed();
            t.bild(&q, w, 3, w, &mut z);
            let neu = ab.elapsed();
            let mut alt = z.clone();
            let ab = std::time::Instant::now();
            for (y, (z, q)) in alt.chunks_exact_mut(w).zip(q.chunks_exact(w * 3)).enumerate() {
                let zeile: Vec<u32> = q.chunks_exact(3).map(|p| ycbcr(p[2], p[1], p[0])).collect();
                for (x, (z, c)) in z.iter_mut().zip(&zeile).enumerate() {
                    *z = raster565((c >> 16 & 255) as i32, (c >> 8 & 255) as i32, (c & 255) as i32, x as i32, y as i32);
                }
            }
            println!("Tafeln {tafeln:?}, zusammen {neu:?}, bisher {:?}, gleich {}", ab.elapsed(), alt == z);
        }
    }
}
