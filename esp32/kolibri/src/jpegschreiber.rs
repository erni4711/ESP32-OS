//! Kleiner JPEG-Schreiber (Baseline, Farbe in halber Auflösung) – für das
//! eigene Hintergrundbild: in voller Schärfe kleiner als vorher das halb so
//! grosse Rohbild. Gelesen wird es mit [`crate::dekoder`].

/// Reihenfolge der Koeffizienten eines Blocks.
const ZICKZACK: [u8; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];
/// Quantisierung aus dem Standard (Anhang K), Helligkeit und Farbe.
const HELL: [u8; 64] = [
    16, 11, 10, 16, 24, 40, 51, 61, 12, 12, 14, 19, 26, 58, 60, 55, 14, 13, 16, 24, 40, 57, 69, 56, 14, 17, 22, 29, 51, 87, 80, 62, 18, 22, 37, 56, 68, 109, 103, 77, 24, 35, 55, 64, 81, 104, 113, 92, 49, 64, 78, 87, 103, 121, 120, 101, 72, 92, 95, 98, 112, 100, 103, 99,
];
const FARBE: [u8; 64] = [
    17, 18, 24, 47, 99, 99, 99, 99, 18, 21, 26, 66, 99, 99, 99, 99, 24, 26, 56, 99, 99, 99, 99, 99, 47, 66, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
];
/// Huffman-Tafeln (Anhang K, Helligkeit) – sie enthalten alle Werte und
/// gelten hier auch für die Farbe.
const DC_ZAHL: [u8; 16] = [0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0];
const DC_WERTE: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
const AC_ZAHL: [u8; 16] = [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 0x7D];
const AC_WERTE: [u8; 162] = [
    0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61, 0x07, 0x22, 0x71, 0x14, 0x32, 0x81, 0x91, 0xA1, 0x08, 0x23, 0x42, 0xB1, 0xC1, 0x15, 0x52, 0xD1, 0xF0, 0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0A, 0x16, 0x17, 0x18, 0x19, 0x1A, 0x25, 0x26, 0x27, 0x28, 0x29, 0x2A, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3A, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4A, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5A, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x6A, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7A, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8A, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9A, 0xA2, 0xA3, 0xA4, 0xA5, 0xA6, 0xA7, 0xA8, 0xA9, 0xAA, 0xB2, 0xB3, 0xB4, 0xB5, 0xB6, 0xB7, 0xB8, 0xB9, 0xBA, 0xC2, 0xC3, 0xC4,
    0xC5, 0xC6, 0xC7, 0xC8, 0xC9, 0xCA, 0xD2, 0xD3, 0xD4, 0xD5, 0xD6, 0xD7, 0xD8, 0xD9, 0xDA, 0xE1, 0xE2, 0xE3, 0xE4, 0xE5, 0xE6, 0xE7, 0xE8, 0xE9, 0xEA, 0xF1, 0xF2, 0xF3, 0xF4, 0xF5, 0xF6, 0xF7, 0xF8, 0xF9, 0xFA,
];

/// Wert → (Code, Länge).
fn codes(zahl: &[u8; 16], werte: &[u8]) -> [(u16, u8); 256] {
    let mut t = [(0, 0); 256];
    let (mut code, mut k) = (0u16, 0);
    for (l, &n) in zahl.iter().enumerate() {
        for _ in 0..n {
            t[werte[k] as usize] = (code, l as u8 + 1);
            code += 1;
            k += 1;
        }
        code <<= 1;
    }
    t
}

struct Schreiber {
    aus: Vec<u8>,
    puffer: u32,
    n: u32,
    dc: [(u16, u8); 256],
    ac: [(u16, u8); 256],
}

impl Schreiber {
    /// Die unteren `l` Bits von `v` (höchstens 16).
    #[cfg_attr(target_os = "espidf", optimize(speed))]
    fn bits(&mut self, v: u32, l: u8) {
        self.puffer = self.puffer << l | (v & ((1 << l) - 1));
        self.n += u32::from(l);
        while self.n >= 8 {
            self.n -= 8;
            let b = (self.puffer >> self.n) as u8;
            self.aus.push(b);
            if b == 0xFF {
                self.aus.push(0);
            }
        }
    }

    /// Koeffizient hinter seinem Code: `l` Bits, negative um eins vermindert.
    #[cfg_attr(target_os = "espidf", optimize(speed))]
    fn wert(&mut self, v: i32, l: u8) {
        if l > 0 {
            self.bits(if v < 0 { v - 1 } else { v } as u32, l);
        }
    }

    fn abschnitt(&mut self, art: u8, inhalt: &[u8]) {
        self.aus.extend_from_slice(&[0xFF, art]);
        self.aus.extend_from_slice(&(inhalt.len() as u16 + 2).to_be_bytes());
        self.aus.extend_from_slice(inhalt);
    }

    /// Ein Block aus `ebene` ab (x, y): Kosinustransformation, Quantisierung,
    /// Huffman. `vorher` ist der letzte Gleichanteil dieser Ebene.
    #[cfg_attr(target_os = "espidf", optimize(speed))]
    fn block(&mut self, ebene: &[u8], breite: usize, (x, y): (usize, usize), q: &[f32; 64], cos: &[f32; 64], vorher: &mut i32) {
        let mut a = [0f32; 64];
        for v in 0..8 {
            let zeile = &ebene[(y + v) * breite + x..][..8];
            for u in 0..8 {
                a[v * 8 + u] = (0..8).map(|i| (f32::from(zeile[i]) - 128.0) * cos[u * 8 + i]).sum();
            }
        }
        let mut k = [0i32; 64];
        for (i, k) in k.iter_mut().enumerate() {
            let z = ZICKZACK[i] as usize;
            let (v, u) = (z / 8, z % 8);
            let s: f32 = (0..8).map(|j| a[j * 8 + u] * cos[v * 8 + j]).sum();
            *k = (s * q[z]).round() as i32;
        }
        let laenge = |v: i32| (32 - v.unsigned_abs().leading_zeros()) as u8;
        let d = k[0] - *vorher;
        *vorher = k[0];
        let l = laenge(d);
        let (c, n) = self.dc[l as usize];
        self.bits(u32::from(c), n);
        self.wert(d, l);
        let mut nullen = 0;
        for &v in &k[1..] {
            if v == 0 {
                nullen += 1;
                continue;
            }
            while nullen > 15 {
                let (c, n) = self.ac[0xF0];
                self.bits(u32::from(c), n);
                nullen -= 16;
            }
            let l = laenge(v);
            let (c, n) = self.ac[(nullen << 4 | u32::from(l)) as usize];
            self.bits(u32::from(c), n);
            self.wert(v, l);
            nullen = 0;
        }
        if nullen > 0 {
            let (c, n) = self.ac[0];
            self.bits(u32::from(c), n);
        }
    }
}

/// Bild `w` × `h` als JPEG der Güte 1 bis 100. `zeile(y, puffer)` füllt eine
/// Zeile (0xRRGGBB); gerechnet wird in Streifen von 16 Zeilen, das ganze
/// Bild liegt nie im Speicher.
#[cfg_attr(target_os = "espidf", optimize(speed))]
pub fn schreiben(w: u16, h: u16, guete: u8, zeile: &mut dyn FnMut(u32, &mut [u32])) -> Vec<u8> {
    let (bw, bh) = (usize::from(w.max(1)), usize::from(h.max(1)));
    let g = i32::from(guete.clamp(1, 100));
    let mal = if g < 50 { 5000 / g } else { 200 - 2 * g };
    let tafel = |t: &[u8; 64]| t.map(|v| ((i32::from(v) * mal + 50) / 100).clamp(1, 255) as u8);
    let q = [tafel(&HELL), tafel(&FARBE)];
    let mut s = Schreiber { aus: Vec::with_capacity(bw * bh / 3), puffer: 0, n: 0, dc: codes(&DC_ZAHL, &DC_WERTE), ac: codes(&AC_ZAHL, &AC_WERTE) };
    s.aus.extend_from_slice(&[0xFF, 0xD8]);
    s.abschnitt(0xE0, b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0");
    for (i, t) in q.iter().enumerate() {
        let mut d = vec![i as u8];
        d.extend(ZICKZACK.iter().map(|&z| t[z as usize]));
        s.abschnitt(0xDB, &d);
    }
    let (hb, wb) = ((bh as u16).to_be_bytes(), (bw as u16).to_be_bytes());
    s.abschnitt(0xC0, &[8, hb[0], hb[1], wb[0], wb[1], 3, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1]);
    for (art, zahl, werte) in [(0x00, &DC_ZAHL, &DC_WERTE[..]), (0x10, &AC_ZAHL, &AC_WERTE[..])] {
        s.abschnitt(0xC4, &[&[art], &zahl[..], werte].concat());
    }
    s.abschnitt(0xDA, &[3, 1, 0, 2, 0, 3, 0, 0, 63, 0]);

    // cos[u][i] samt Gewicht der Transformation
    let mut cos = [0f32; 64];
    for (n, c) in cos.iter_mut().enumerate() {
        let (u, i) = (n / 8, n % 8);
        let g = if u == 0 { core::f32::consts::FRAC_1_SQRT_2 } else { 1.0 };
        *c = 0.5 * g * ((2 * i + 1) as f32 * u as f32 * core::f32::consts::PI / 16.0).cos();
    }
    let q = q.map(|t| t.map(|v| 1.0 / f32::from(v)));
    // ganze Blöcke: Rand rechts und unten wiederholt
    let (gw, fw) = (bw.next_multiple_of(16), bw.next_multiple_of(16) / 2);
    let mut hell = vec![0u8; gw * 16];
    let mut farbe = [vec![0u8; fw * 8], vec![0u8; fw * 8]];
    let mut summe = vec![[0i32; 2]; fw];
    let mut rgb = vec![0u32; bw];
    let mut dc = [0i32; 3];
    for oben in (0..bh).step_by(16) {
        for v in 0..16 {
            if oben + v < bh {
                zeile((oben + v) as u32, &mut rgb);
            }
            for x in 0..gw {
                let p = rgb[x.min(bw - 1)];
                let (r, g, b) = ((p >> 16 & 255) as i32, (p >> 8 & 255) as i32, (p & 255) as i32);
                hell[v * gw + x] = ((19595 * r + 38470 * g + 7471 * b + 32768) >> 16) as u8;
                let z = &mut summe[x / 2];
                z[0] += -11059 * r - 21709 * g + 32768 * b;
                z[1] += 32768 * r - 27439 * g - 5329 * b;
            }
            if v % 2 == 1 {
                for (x, z) in summe.iter_mut().enumerate() {
                    for (e, z) in farbe.iter_mut().zip(core::mem::take(z)) {
                        e[v / 2 * fw + x] = (((z + (1 << 17)) >> 18) + 128).clamp(0, 255) as u8;
                    }
                }
            }
        }
        for x in (0..gw).step_by(16) {
            for (bx, by) in [(0, 0), (8, 0), (0, 8), (8, 8)] {
                s.block(&hell, gw, (x + bx, by), &q[0], &cos, &mut dc[0]);
            }
            for (i, e) in farbe.iter().enumerate() {
                s.block(e, fw, (x / 2, 0), &q[1], &cos, &mut dc[i + 1]);
            }
        }
    }
    // letzte Bits mit Einsen auffüllen
    if s.n > 0 {
        s.bits(0xFF, (8 - s.n % 8) as u8);
    }
    s.aus.extend_from_slice(&[0xFF, 0xD9]);
    s.aus
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dekoder;

    /// Weicher Verlauf mit Kanten und Farbflecken.
    fn punkt(x: u32, y: u32) -> u32 {
        let (r, g, b) = (x * 255 / 700, y * 255 / 400, (x + y) * 255 / 1100);
        if (x / 40 + y / 40) % 7 == 0 { 0xE0_5020 } else { r << 16 | g << 8 | b }
    }

    fn hin_und_zurueck(w: u16, h: u16, guete: u8) -> (usize, f64) {
        let d = schreiben(w, h, guete, &mut |y, z| z.iter_mut().enumerate().for_each(|(x, p)| *p = punkt(x as u32, y)));
        let (_, v) = dekoder::dekodieren(&d).expect("lesbar");
        let b = &v[0];
        assert_eq!((b.w, b.h), (u32::from(w), u32::from(h)));
        let mut fehler = 0f64;
        for (i, &p) in b.px.iter().enumerate() {
            let s = punkt(i as u32 % b.w, i as u32 / b.w);
            // Helligkeit: die Farbe liegt nur in halber Auflösung vor
            let y = |c: u32| 0.299 * f64::from(c >> 16 & 255) + 0.587 * f64::from(c >> 8 & 255) + 0.114 * f64::from(c & 255);
            fehler += (y(p) - y(s)).powi(2);
        }
        (d.len(), 10.0 * (255.0f64.powi(2) / (fehler / b.px.len() as f64)).log10())
    }

    #[test]
    fn liest_sich_wieder() {
        let (n, db) = hin_und_zurueck(640, 360, 90);
        assert!(db > 34.0 && n < 80_000, "{db:.1} dB, {n} Bytes");
        // krumme Masse: der Rand gehört noch zum Bild
        for (w, h) in [(1, 1), (17, 9), (33, 50), (320, 181)] {
            let (_, db) = hin_und_zurueck(w, h, 90);
            assert!(db > 28.0, "{w} × {h}: {db:.1} dB");
        }
        // mehr Güte, mehr Bytes, weniger Fehler
        let (n2, db2) = hin_und_zurueck(640, 360, 40);
        assert!(n2 < n && db2 < db);
    }

    /// Rauschen gibt lange Codes und viele 0xFF im Datenstrom.
    #[test]
    fn rauschen_bleibt_gueltig() {
        let mut z = 12345u32;
        let d = schreiben(128, 96, 98, &mut |_, zeile| {
            for p in zeile {
                z = z.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                *p = z >> 8;
            }
        });
        assert_eq!(dekoder::dekodieren(&d).unwrap().1[0].px.len(), 128 * 96);
    }
}
