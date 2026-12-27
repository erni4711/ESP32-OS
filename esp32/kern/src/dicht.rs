//! Entpacker für LZMA: grosse eingebaute Daten (Schriften, Symbole,
//! Hintergründe) sind damit rund ein Zehntel kleiner als mit DEFLATE. Kleines
//! bleibt bei [`crate::packen`]. Gepackt wird mit `werkzeuge/daten_packen.py`.
//!
//! Aufbau: Länge (u32, oberstes Bit gesetzt), ein Byte `(pb * 5 + lp) * 9 + lc`,
//! dann der Strom.

/// Oberstes Bit der Länge: LZMA statt DEFLATE.
const LZMA: u32 = 1 << 31;

/// Eingebaute Datei, gepackt mit LZMA oder DEFLATE.
pub fn eingebaut(d: &[u8]) -> Option<Vec<u8>> {
    let n = u32::from_le_bytes(d.get(..4)?.try_into().ok()?);
    if n & LZMA == 0 { crate::packen::eingebaut(d) } else { entpacken(&d[4..], (n & !LZMA) as usize) }
}

/// Wie wahrscheinlich ein Bit 0 ist, in 1/2048.
type Wette = u16;
const OFFEN: Wette = 1024;

struct Strom<'a> {
    d: &'a [u8],
    pos: usize,
    weite: u32,
    code: u32,
}

impl Strom<'_> {
    #[inline]
    fn nachladen(&mut self) {
        if self.weite < 1 << 24 {
            self.weite <<= 8;
            self.code = self.code << 8 | u32::from(self.d.get(self.pos).copied().unwrap_or(0));
            self.pos += 1;
        }
    }

    #[inline(never)]
    fn bit(&mut self, p: &mut Wette) -> usize {
        let grenze = (self.weite >> 11) * u32::from(*p);
        let b = self.code >= grenze;
        if b {
            self.weite -= grenze;
            self.code -= grenze;
            *p -= *p >> 5;
        } else {
            self.weite = grenze;
            *p += (2048 - *p) >> 5;
        }
        self.nachladen();
        usize::from(b)
    }

    /// Bits ohne Wette.
    fn direkt(&mut self, n: usize) -> usize {
        (0..n).fold(0, |v, _| {
            self.weite >>= 1;
            let b = self.code >= self.weite;
            if b {
                self.code -= self.weite;
            }
            self.nachladen();
            v << 1 | usize::from(b)
        })
    }

    /// Zahl aus `n` Bits, das höchste zuerst; `p` hat 2ⁿ Plätze. Hier vergeht
    /// die meiste Zeit (jedes Zeichen), darum alles in Registern.
    #[inline(never)]
    fn baum(&mut self, p: &mut [Wette], n: usize) -> usize {
        let p = &mut p[..1 << n];
        let (mut weite, mut code, mut pos) = (self.weite, self.code, self.pos);
        let mut m = 1;
        while let Some(p) = p.get_mut(m) {
            let grenze = (weite >> 11) * u32::from(*p);
            if code < grenze {
                weite = grenze;
                *p += (2048 - *p) >> 5;
                m <<= 1;
            } else {
                weite -= grenze;
                code -= grenze;
                *p -= *p >> 5;
                m = m << 1 | 1;
            }
            if weite < 1 << 24 {
                weite <<= 8;
                code = code << 8 | u32::from(self.d.get(pos).copied().unwrap_or(0));
                pos += 1;
            }
        }
        (self.weite, self.code, self.pos) = (weite, code, pos);
        m - (1 << n)
    }

    /// Dasselbe, das niedrigste Bit zuerst.
    fn baum_verkehrt(&mut self, p: &mut [Wette], n: usize) -> usize {
        let (mut m, mut v) = (1, 0);
        for i in 0..n {
            let b = self.bit(&mut p[m]);
            m = m << 1 | b;
            v |= b << i;
        }
        v
    }
}

/// Länge einer Wiederholung.
struct Laenge {
    wahl: [Wette; 2],
    kurz: [[Wette; 8]; 16],
    mittel: [[Wette; 8]; 16],
    lang: [Wette; 256],
}

impl Laenge {
    const NEU: Laenge = Laenge { wahl: [OFFEN; 2], kurz: [[OFFEN; 8]; 16], mittel: [[OFFEN; 8]; 16], lang: [OFFEN; 256] };

    fn lesen(&mut self, s: &mut Strom, ort: usize) -> usize {
        2 + if s.bit(&mut self.wahl[0]) == 0 {
            s.baum(&mut self.kurz[ort], 3)
        } else if s.bit(&mut self.wahl[1]) == 0 {
            8 + s.baum(&mut self.mittel[ort], 3)
        } else {
            16 + s.baum(&mut self.lang, 8)
        }
    }
}

/// LZMA ohne Kopf zu genau `n` Bytes; None bei fehlerhaften Daten oder zu
/// wenig Speicher.
#[cfg_attr(target_os = "espidf", optimize(size))]
fn entpacken(d: &[u8], n: usize) -> Option<Vec<u8>> {
    let art = usize::from(*d.first()?);
    let (lc, lp, pb) = (art % 9, art / 9 % 5, art / 45);
    if lc + lp > 4 || pb > 4 {
        return None;
    }
    let mut s = Strom { d, pos: 6, weite: !0, code: u32::from_be_bytes(d.get(2..6)?.try_into().ok()?) };
    let mut aus: Vec<u8> = Vec::new();
    aus.try_reserve_exact(n).ok()?;
    let mut zeichen = Vec::new();
    zeichen.try_reserve_exact(0x300 << (lc + lp)).ok()?;
    zeichen.resize(0x300 << (lc + lp), OFFEN);
    // Zustand: was zuletzt kam (unter 7: ein Zeichen)
    let mut z = 0;
    let mut ist_folge = [[OFFEN; 16]; 12];
    let mut ist_alt = [OFFEN; 12];
    let mut ist_alt0 = [OFFEN; 12];
    let mut ist_alt0_lang = [[OFFEN; 16]; 12];
    let mut ist_alt1 = [OFFEN; 12];
    let mut ist_alt2 = [OFFEN; 12];
    let mut fach = [[OFFEN; 64]; 4];
    let mut rest = [OFFEN; 128];
    let mut ende = [OFFEN; 16];
    let (mut l_neu, mut l_alt) = (Laenge::NEU, Laenge::NEU);
    // die vier letzten Abstände (0 = das Byte davor)
    let mut alt = [0usize; 4];
    while aus.len() < n {
        let ort = aus.len() & ((1 << pb) - 1);
        if s.bit(&mut ist_folge[z][ort]) == 0 {
            let davor = usize::from(aus.last().copied().unwrap_or(0));
            let satz = ((aus.len() & ((1 << lp) - 1)) << lc) + (davor >> (8 - lc));
            let p = zeichen.get_mut(0x300 * satz..)?.get_mut(..0x300)?;
            // nach einer Wiederholung: Das Zeichen, das dort weiterginge, ist
            // es gerade nicht
            let m = if z < 7 {
                s.baum(&mut p[..0x100], 8)
            } else {
                let (mut m, mut gleich) = (1, 0x100);
                let mut wie = usize::from(*aus.get(aus.len().checked_sub(alt[0] + 1)?)?);
                while m < 0x100 {
                    wie <<= 1;
                    let w = wie & gleich;
                    let b = s.bit(&mut p[gleich + w + m]);
                    m = m << 1 | b;
                    if w >> 8 != b {
                        gleich = 0;
                    }
                }
                m
            };
            aus.push(m as u8);
            z = match z {
                ..4 => 0,
                4..10 => z - 3,
                _ => z - 6,
            };
            continue;
        }
        let mut laenge = 1;
        if s.bit(&mut ist_alt[z]) == 0 {
            alt.copy_within(0..3, 1);
            laenge = l_neu.lesen(&mut s, ort);
            z = if z < 7 { 7 } else { 10 };
            let f = s.baum(&mut fach[(laenge - 2).min(3)], 6);
            alt[0] = if f < 4 {
                f
            } else {
                let bits = (f >> 1) - 1;
                let von = (2 | f & 1) << bits;
                von + if f < 14 {
                    s.baum_verkehrt(&mut rest[von - f..], bits)
                } else {
                    (s.direkt(bits - 4) << 4) + s.baum_verkehrt(&mut ende, 4)
                }
            };
        } else {
            let kurz = if s.bit(&mut ist_alt0[z]) == 0 {
                s.bit(&mut ist_alt0_lang[z][ort]) == 0
            } else {
                let i = if s.bit(&mut ist_alt1[z]) == 0 { 1 } else { 2 + s.bit(&mut ist_alt2[z]) };
                alt[..=i].rotate_right(1);
                false
            };
            if kurz {
                z = if z < 7 { 9 } else { 11 };
            } else {
                laenge = l_alt.lesen(&mut s, ort);
                z = if z < 7 { 8 } else { 11 };
            }
        }
        let von = aus.len().checked_sub(alt[0] + 1)?;
        for i in von..von + laenge.min(n - aus.len()) {
            aus.push(aus[i]);
        }
    }
    Some(aus)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Prüfsumme (Adler-32) wie in Pythons `zlib`.
    fn summe(d: &[u8]) -> u32 {
        let (a, b) = d.iter().fold((1u32, 0u32), |(a, b), &x| {
            let a = (a + u32::from(x)) % 65521;
            (a, (b + a) % 65521)
        });
        b << 16 | a
    }

    #[test]
    fn wie_python() {
        // lzma.compress(…, FORMAT_RAW) in Python: Zeichen, neue und alte
        // Abstände, lange Wiederholungen
        for (d, n, soll) in PROBEN {
            let mut v = (n | LZMA).to_le_bytes().to_vec();
            v.extend_from_slice(d);
            let r = eingebaut(&v).unwrap();
            assert_eq!((r.len(), summe(&r)), (*n as usize, *soll));
        }
    }

    #[test]
    fn eingebaute_daten() {
        let d = eingebaut(include_bytes!("../daten/schrift/glatt.z")).unwrap();
        assert_eq!(&d[..4], b"GLAT");
        for d in [&include_bytes!("../daten/schrift/umrisse.z")[..], include_bytes!("../daten/zeichen.z"), include_bytes!("../daten/zeichen_5.z"), include_bytes!("../daten/zeichen_8.z"), include_bytes!("../daten/raster.z")] {
            assert!(eingebaut(d).is_some());
        }
    }

    #[test]
    fn kaputtes() {
        let gut = include_bytes!("../daten/schrift/umrisse.z");
        assert!(eingebaut(&[]).is_none());
        assert!(eingebaut(&gut[..8]).is_none());
        // Abgeschnitten oder verfälscht: kein Absturz, nie zu lang
        for i in (5..gut.len()).step_by(gut.len() / 40) {
            let n = eingebaut(&gut[..i]).map_or(0, |v| v.len());
            let mut b = gut.to_vec();
            b[i] ^= 0x5A;
            let m = eingebaut(&b).map_or(0, |v| v.len());
            assert!(n.max(m) <= (u32::from_le_bytes(gut[..4].try_into().unwrap()) & !LZMA) as usize);
        }
        // zu wenig Speicher ist kein Absturz
        assert!(entpacken(&gut[4..], isize::MAX as usize).is_none());
    }

    #[rustfmt::skip]
    const PROBEN: &[(&[u8], u32, u32)] = &[
        (&[0, 0, 0, 0, 84, 232, 42, 96, 28, 105, 109, 110, 140, 25, 5, 217, 150, 158, 163, 14, 89, 0, 207, 179, 85, 246, 19, 173, 209, 43, 83, 237, 198, 179, 57, 76, 37, 93, 49, 254, 87, 182, 127, 200, 19, 39, 93, 191, 252, 8, 103, 174, 158, 59, 52, 146, 209, 145, 77, 66, 63, 5, 24, 237, 29, 26, 85, 114, 131, 187, 97, 138, 119, 138, 57, 1, 205, 143, 69, 192, 103, 78, 200, 36, 196, 159, 181, 16, 58, 218, 216, 118, 8, 34, 27, 100, 222, 219, 118, 41, 178, 140, 71, 146, 215, 129, 161, 39, 231, 119, 105, 236, 126, 112, 124, 59, 64, 162, 140, 240, 28, 174, 62, 37, 204, 164, 223, 71, 100, 88, 180, 74, 217, 1, 168, 133, 54, 80, 14, 194, 205, 2, 25, 68, 127, 162, 225, 119, 148, 178, 194, 127, 168, 246, 180, 155, 229, 25, 89, 248, 254, 85, 86], 582, 1528399284),
        (&[102, 0, 60, 111, 251, 191, 254, 139, 7, 209, 214, 163, 38, 160, 217, 16, 78, 47, 200, 10, 91, 229, 76, 122, 194, 234, 62, 79, 3, 221, 195, 33, 211, 227, 77, 119, 202, 81, 171, 59, 254, 88, 77, 199, 176, 172, 152, 32, 90, 106, 195, 186, 83, 251, 26, 114, 127, 222, 115, 51, 25, 224, 81, 14, 153, 102, 252, 46, 251, 162, 178, 102, 27, 202, 90, 10, 1, 55, 233, 54, 224, 96, 65, 132, 38, 178, 242, 105, 86, 122, 83, 127, 37, 224, 175, 121, 1, 49, 58, 137, 84, 70, 232, 34, 197, 147, 222, 20, 97, 108, 242, 202, 114, 1, 68, 36, 83, 101, 218, 45, 191, 44, 60, 219, 73, 100, 187, 183, 37, 22, 205, 104, 205, 160, 10, 74, 123, 21, 118, 194, 252, 56, 167, 45, 213, 60, 250, 20, 51, 57, 169, 96, 246, 242, 17, 16, 213, 58, 20, 176, 225, 81, 73, 186, 70, 99, 28, 82, 14, 18, 130, 31, 117, 238, 79, 248, 122, 226, 36, 65, 215, 216, 194, 7, 97, 49, 124, 20, 226, 142, 11, 105, 177, 167, 122, 254, 14, 106, 54, 140, 255, 29, 147, 18, 161, 220, 45, 41, 175, 157, 227, 20, 146, 125, 232, 37, 37, 207, 110, 233, 110, 55, 165, 14, 75, 64, 82, 30, 62, 253, 161, 62, 138, 211, 252, 97, 137, 97, 132, 109, 121, 229, 79, 90, 36, 100, 235, 250, 202, 33, 90, 204, 50, 232, 176, 53, 158, 45, 226, 63, 74, 97, 104, 213, 188, 44, 170, 229, 200, 22, 22, 40, 150, 218, 144, 248, 139, 75, 61, 170, 165, 201, 32, 75, 118, 58, 69, 19, 147, 111, 107, 70, 115, 3, 94, 191, 8, 5, 175, 147, 241, 72, 159, 146, 140, 2, 64, 165, 6, 176, 199, 180, 56, 20, 211, 49, 179, 255, 255, 198, 144, 95, 0], 1600, 2199906134),
        (&[49, 0, 1, 127, 252, 57, 73, 65, 142, 215, 71, 78, 108, 71, 233, 238, 31, 144, 52, 57, 89, 213, 116, 73, 20, 156, 194, 193, 243, 33, 240, 3, 47, 175, 91, 79, 207, 108, 162, 51, 240, 173, 60, 191, 224, 154, 9, 203, 99, 48, 110, 182, 116, 184, 7, 124, 252, 45, 193, 134, 219, 44, 130, 241, 243, 125, 233, 226, 84, 14, 119, 128, 223, 70, 183, 6, 117, 112, 209, 191, 215, 58, 219, 84, 68, 52, 59, 79, 51, 34, 65, 109, 114, 67, 220, 48, 201, 139, 6, 78, 64, 188, 213, 101, 204, 189, 188, 55, 224, 76, 88, 142, 51, 0, 2, 142, 50, 75, 73, 140, 174, 211, 199, 132, 78, 46, 96, 158, 76, 66, 159, 140, 40, 183, 25, 246, 82, 49, 240, 137, 109, 231, 212, 29, 88, 94, 62, 233, 211, 13, 69, 88, 210, 92, 11, 24, 13, 46, 198, 91, 166, 157, 180, 160, 176, 176, 107, 221, 29, 214, 225, 255, 255, 36, 44, 169, 67, 96, 148, 7, 218, 246, 70, 209, 225, 116, 110, 169, 169, 26, 89, 102, 115, 120, 210, 192, 21, 100, 225, 186, 155, 191, 38, 171, 186, 225, 51, 126, 36, 201, 68, 154, 37, 29, 128, 141, 102, 30, 239, 235, 64, 22, 16, 244, 114, 193, 77, 120, 15, 168, 226, 45, 66, 86, 111, 162, 166, 241, 215, 108, 83, 32, 244, 135, 106, 239, 241, 214, 171, 11, 137, 242, 5, 171, 136, 146, 141, 67, 45, 63, 141, 22, 8, 164, 38, 34, 138, 159, 170, 86, 136, 18, 155, 32, 84, 28, 194, 194, 36, 250, 38, 171, 139, 21, 127, 67, 188, 17, 188, 166, 83, 123, 35, 68, 36, 191, 62, 64, 93, 85, 59, 110, 58, 190, 220, 6, 61, 43, 127, 125, 75, 185, 230, 215, 104, 7, 1, 11, 39, 80, 27, 160, 8, 124, 109, 194, 107, 119, 47, 186, 197, 254, 134, 93, 10, 208, 178, 45, 170, 98, 15, 140, 109, 117, 40, 16, 104, 57, 231, 219, 54, 51, 102, 247, 107, 223, 117, 131, 248, 66, 124, 176, 103, 241, 40, 197, 86, 188, 97, 184, 212, 31, 89, 70, 49, 240, 71, 110, 200, 167, 212, 42, 26, 167, 68, 166, 11, 191, 125, 80, 215, 15, 219, 135, 145, 240, 104, 54, 112, 195, 185, 146, 219, 150, 157, 92, 184, 73, 97, 17, 35, 158, 171, 4, 149, 75, 116, 84, 116, 184, 99, 24, 80, 37, 246, 229, 174, 226, 118, 236, 160, 11, 198, 56, 217, 130, 156, 252, 167, 248, 83, 100, 126, 139, 213, 7, 77, 239, 137, 251, 218, 95, 48, 215, 6, 68, 36, 142, 64, 173, 19, 254, 141, 63, 255, 59, 223, 39, 145, 227, 236, 129, 195, 251, 179, 119, 206, 231, 84, 107, 26, 243, 106, 55, 13, 195, 53, 52, 145, 255, 207, 47, 115, 10], 5640, 809566836),
    ];
}
