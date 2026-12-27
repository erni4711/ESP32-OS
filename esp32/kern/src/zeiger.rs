//! Mauszeiger (Funktion 37.4–37.8) und Touchpad-Modus (Auftrag 4: Finger
//! bewegt den Zeiger relativ). Zeigerbilder im Windows-`.cur`-Format wie bei
//! KolibriOS; Standard ist der Original-Pfeil `kernel/trunk/video/arrow.cur`
//! (GPL-2.0, `daten/arrow.cur`).

/// Zeigerbild 32×32 (0xAARRGGBB) mit Hotspot.
#[derive(Clone, Debug)]
pub struct Zeigerbild {
    pub px: Vec<u32>,
    pub hot: (i32, i32),
}

pub static PFEIL: &[u8] = include_bytes!("../daten/arrow.cur");

fn u16le(d: &[u8], o: usize) -> Option<u32> {
    d.get(o..o + 2).map(|b| u32::from(u16::from_le_bytes([b[0], b[1]])))
}
fn u32le(d: &[u8], o: usize) -> Option<u32> {
    d.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// Länge einer `.cur`-Datei aus ihrem Kopf (für 37.4 aus dem Speicher).
pub fn cur_laenge(d: &[u8]) -> Option<usize> {
    let off = u32le(d, 18)? as usize;
    let n = u32le(d, 14)? as usize;
    Some(off + n)
}

/// `.cur` lesen (erstes Bild, 1/4/8/24/32 bpp, AND-Maske), auf 32×32.
pub fn cur_lesen(d: &[u8]) -> Option<Zeigerbild> {
    if u16le(d, 0)? != 0 || u16le(d, 2)? != 2 || u16le(d, 4)? == 0 {
        return None;
    }
    let hot = (u16le(d, 10)? as i32, u16le(d, 12)? as i32);
    let off = u32le(d, 18)? as usize;
    let dib = d.get(off..)?;
    let kopf = u32le(dib, 0)? as usize;
    let w = u32le(dib, 4)? as usize;
    let h = (u32le(dib, 8)? as usize) / 2;
    let bpp = u16le(dib, 14)? as usize;
    if w == 0 || h == 0 || w > 256 || h > 256 {
        return None;
    }
    let pal_n = if bpp <= 8 { 1usize << bpp } else { 0 };
    let pal: Vec<u32> = (0..pal_n).map(|i| u32le(dib, kopf + 4 * i).unwrap_or(0) & 0xFF_FFFF).collect();
    let xor_off = kopf + 4 * pal_n;
    let xor_zeile = (w * bpp).div_ceil(32) * 4;
    let and_off = xor_off + xor_zeile * h;
    let and_zeile = w.div_ceil(32) * 4;
    let mut px = vec![0u32; 32 * 32];
    for y in 0..h.min(32) {
        let zy = h - 1 - y; // Zeilen von unten
        let z = dib.get(xor_off + zy * xor_zeile..xor_off + (zy + 1) * xor_zeile)?;
        let m = dib.get(and_off + zy * and_zeile..and_off + (zy + 1) * and_zeile);
        for x in 0..w.min(32) {
            let c = match bpp {
                1 => pal[usize::from(z[x / 8] >> (7 - x % 8) & 1)],
                4 => pal[usize::from(z[x / 2] >> (4 - 4 * (x % 2)) & 15)],
                8 => pal[usize::from(z[x])],
                24 => u32::from(z[3 * x + 2]) << 16 | u32::from(z[3 * x + 1]) << 8 | u32::from(z[3 * x]),
                32 => u32::from_le_bytes([z[4 * x], z[4 * x + 1], z[4 * x + 2], z[4 * x + 3]]),
                _ => return None,
            };
            let maske = m.is_some_and(|m| m[x / 8] >> (7 - x % 8) & 1 == 1);
            px[y * 32 + x] = if bpp == 32 {
                c
            } else if maske {
                0
            } else {
                0xFF00_0000 | c
            };
        }
    }
    Some(Zeigerbild { px, hot })
}

/// ARGB 32×32 aus dem Speicher (37.4, dx = 2).
pub fn argb(d: &[u8], hot: (i32, i32)) -> Option<Zeigerbild> {
    let b = d.get(..4096)?;
    Some(Zeigerbild { px: b.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect(), hot })
}

pub fn pfeil() -> Zeigerbild {
    cur_lesen(PFEIL).unwrap_or(Zeigerbild { px: vec![0xFF00_0000; 1024], hot: (0, 0) })
}

/// Umriss des Standard-Pfeils in logischen Punkten: aussen schwarz, innen
/// weiss.
const PFEIL_AUSSEN: [(f32, f32); 7] = [(0.0, 0.0), (11.8, 11.3), (7.4, 11.3), (9.7, 16.3), (6.9, 17.4), (4.6, 12.2), (0.0, 15.9)];
const PFEIL_INNEN: [(f32, f32); 7] = [(1.0, 2.4), (9.3, 10.3), (5.9, 10.3), (8.4, 15.7), (7.4, 16.1), (4.95, 10.6), (1.0, 13.8)];

/// Standard-Pfeil mit der Spitze bei (x, y), in voller Auflösung gezeichnet.
pub(crate) fn pfeil_zeichnen(z: &mut crate::grafik::Zeichner<'_>, x: i32, y: i32) {
    z.geraet(|g, l| {
        let f = l.mass.faktor();
        for (umriss, farbe) in [(PFEIL_AUSSEN, 0), (PFEIL_INNEN, 0xFFFF)] {
            vieleck(g, (l.x(x), l.y(y)), &umriss.map(|(a, b)| (a * f, b * f)), farbe);
        }
    });
}

/// Vieleck, geglättet; alle Ecken höchstens 32 Punkte rechts von `x`.
fn vieleck(z: &mut crate::grafik::Zeichner<'_>, (x, y): (i32, i32), ecken: &[(f32, f32); 7], farbe: u16) {
    /// So viele Schnitte je Bildzeile
    const SCHNITTE: i32 = 4;
    let hoch = ecken.iter().fold(0f32, |h, e| h.max(e.1)).ceil() as i32;
    for j in 0..hoch {
        let mut deckung = [0f32; 32];
        for s in 0..SCHNITTE {
            let v = j as f32 + (s as f32 + 0.5) / SCHNITTE as f32;
            // Kanten, die diesen Schnitt kreuzen
            let mut xs = [0f32; 7];
            let mut n = 0;
            for (i, a) in ecken.iter().enumerate() {
                let b = ecken[(i + 1) % ecken.len()];
                if (a.1 <= v) != (b.1 <= v) {
                    xs[n] = a.0 + (v - a.1) * (b.0 - a.0) / (b.1 - a.1);
                    n += 1;
                }
            }
            xs[..n].sort_unstable_by(f32::total_cmp);
            for p in xs[..n].chunks_exact(2) {
                for (i, d) in deckung.iter_mut().enumerate() {
                    *d += (p[1].min(i as f32 + 1.0) - p[0].max(i as f32)).max(0.0) / SCHNITTE as f32;
                }
            }
        }
        for (i, d) in (0..).zip(deckung) {
            let a = (d * 32.0 + 0.5) as u32;
            if a > 0 {
                z.mischen565_bei(x + i, y + j, farbe, a);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kolibri_pfeil() {
        let z = cur_lesen(PFEIL).unwrap();
        assert_eq!(z.hot, (0, 0));
        // Spitze oben links deckend, rechts unten durchsichtig
        assert_eq!(z.px[0] >> 24, 255);
        assert_eq!(z.px[31 * 32 + 31] >> 24, 0);
        assert!(z.px.iter().filter(|&&p| p >> 24 == 255).count() > 50);
        assert_eq!(cur_laenge(PFEIL), Some(PFEIL.len()));
    }

    /// Der gezeichnete Pfeil deckt dieselbe Fläche wie das Bild aus der Datei.
    #[test]
    fn pfeil_in_voller_aufloesung() {
        use crate::grafik::{Puffer, Zeichner};
        let bild = cur_lesen(PFEIL).unwrap();
        for m in [crate::mass::Mass::FUENF_VIERTEL, crate::mass::Mass::ZWEI] {
            let mut p = Puffer::im_mass(40, 40, 0xFF0000, m);
            pfeil_zeichnen(&mut Zeichner::neu(&mut p), 3, 5);
            let ab = |x: i32, y: i32| p.punkt(3 + x, 5 + y) != crate::grafik::zu565(0xFF0000);
            let mut falsch = 0;
            for (i, c) in (0..).zip(&bild.px) {
                falsch += i32::from(ab(i % 32, i / 32) != (c >> 24 == 255));
            }
            assert!(falsch < 30, "{m:?}: {falsch} Punkte anders");
            assert_eq!(p.punkt(6, 14), 0xFFFF, "innen weiss");
            assert_eq!(p.punkt(3, 12), 0, "Rand schwarz");
        }
    }
}
