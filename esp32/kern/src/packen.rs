//! Z81: kleiner Entpacker für DEFLATE (RFC 1951) – nur für eingebaute Daten
//! (Schriften, Symbole). Bilder aus dem Netz entpackt `kolibri::dekoder`.
//! Auch das Spiel (`pudding-core`, ohne std) bindet diese Datei ein (Levels).

extern crate alloc;
use alloc::vec::Vec;

struct Bits<'a> {
    d: &'a [u8],
    pos: usize,
    puffer: u32,
    n: u32,
}

impl Bits<'_> {
    fn lesen(&mut self, n: u32) -> Option<u32> {
        while self.n < n {
            self.puffer |= u32::from(*self.d.get(self.pos)?) << self.n;
            self.pos += 1;
            self.n += 8;
        }
        let v = self.puffer & ((1u32 << n) - 1);
        self.puffer >>= n;
        self.n -= n;
        Some(v)
    }
}

/// Kanonischer Huffman-Baum: Anzahl je Länge und Zeichen in Reihenfolge.
struct Baum {
    anzahl: [u16; 16],
    zeichen: [u16; 288],
}

impl Baum {
    fn neu(laengen: &[u8]) -> Baum {
        let mut b = Baum { anzahl: [0; 16], zeichen: [0; 288] };
        for &l in laengen {
            b.anzahl[usize::from(l)] += 1;
        }
        let mut ab = [0u16; 16];
        for l in 1..15 {
            ab[l + 1] = ab[l] + b.anzahl[l];
        }
        for (i, &l) in laengen.iter().enumerate() {
            if l != 0 {
                b.zeichen[usize::from(ab[usize::from(l)])] = i as u16;
                ab[usize::from(l)] += 1;
            }
        }
        b.anzahl[0] = 0;
        b
    }
    fn lesen(&self, b: &mut Bits) -> Option<usize> {
        let (mut code, mut erst, mut index) = (0i32, 0i32, 0i32);
        for l in 1..16 {
            code |= b.lesen(1)? as i32;
            let n = i32::from(self.anzahl[l]);
            if code - n < erst {
                return Some(usize::from(self.zeichen[(index + code - erst) as usize]));
            }
            index += n;
            erst = (erst + n) << 1;
            code <<= 1;
        }
        None
    }
}

const LAENGE: [(u16, u8); 29] = [
    (3, 0), (4, 0), (5, 0), (6, 0), (7, 0), (8, 0), (9, 0), (10, 0), (11, 1), (13, 1), (15, 1), (17, 1), (19, 2), (23, 2), (27, 2), (31, 2), (35, 3), (43, 3), (51, 3), (59, 3), (67, 4), (83, 4), (99, 4), (115, 4), (131, 5),
    (163, 5), (195, 5), (227, 5), (258, 0),
];
const ABSTAND: [(u16, u8); 30] = [
    (1, 0), (2, 0), (3, 0), (4, 0), (5, 1), (7, 1), (9, 2), (13, 2), (17, 3), (25, 3), (33, 4), (49, 4), (65, 5), (97, 5), (129, 6), (193, 6), (257, 7), (385, 7), (513, 8), (769, 8), (1025, 9), (1537, 9), (2049, 10), (3073, 10),
    (4097, 11), (6145, 11), (8193, 12), (12289, 12), (16385, 13), (24577, 13),
];

/// Entpackt `d`; `n` = Grösse des Ergebnisses. None bei Schäden, wenn die
/// Grösse nicht stimmt oder der Speicher dafür fehlt.
pub fn entpacken(d: &[u8], n: usize) -> Option<Vec<u8>> {
    let mut b = Bits { d, pos: 0, puffer: 0, n: 0 };
    let mut aus: Vec<u8> = Vec::new();
    aus.try_reserve_exact(n).ok()?;
    loop {
        let letzter = b.lesen(1)? == 1;
        match b.lesen(2)? {
            0 => {
                (b.puffer, b.n) = (0, 0);
                let k = usize::from(u16::from_le_bytes([*d.get(b.pos)?, *d.get(b.pos + 1)?]));
                aus.extend_from_slice(d.get(b.pos + 4..b.pos + 4 + k)?);
                b.pos += 4 + k;
            }
            art @ (1 | 2) => {
                let (lit, abst) = if art == 1 {
                    let mut l = [8u8; 288];
                    l[144..256].fill(9);
                    l[256..280].fill(7);
                    (Baum::neu(&l), Baum::neu(&[5; 30]))
                } else {
                    let (nl, na, nc) = (b.lesen(5)? as usize + 257, b.lesen(5)? as usize + 1, b.lesen(4)? as usize + 4);
                    let mut c = [0u8; 19];
                    for &i in &[16usize, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15][..nc] {
                        c[i] = b.lesen(3)? as u8;
                    }
                    let c = Baum::neu(&c);
                    let mut l = [0u8; 320];
                    let mut i = 0;
                    while i < nl + na {
                        let (wert, mal) = match c.lesen(&mut b)? {
                            z @ 0..=15 => (z as u8, 1),
                            16 => (l[i.checked_sub(1)?], 3 + b.lesen(2)? as usize),
                            17 => (0, 3 + b.lesen(3)? as usize),
                            _ => (0, 11 + b.lesen(7)? as usize),
                        };
                        l.get_mut(i..i + mal)?.fill(wert);
                        i += mal;
                    }
                    (Baum::neu(&l[..nl.min(288)]), Baum::neu(&l[nl..nl + na]))
                };
                loop {
                    match lit.lesen(&mut b)? {
                        z @ 0..=255 => aus.push(z as u8),
                        256 => break,
                        z => {
                            let (g, e) = *LAENGE.get(z - 257)?;
                            let k = usize::from(g) + b.lesen(u32::from(e))? as usize;
                            let (g, e) = *ABSTAND.get(abst.lesen(&mut b)?)?;
                            let a = usize::from(g) + b.lesen(u32::from(e))? as usize;
                            let von = aus.len().checked_sub(a)?;
                            for i in 0..k {
                                aus.push(aus[von + i]);
                            }
                        }
                    }
                    if aus.len() > n {
                        return None;
                    }
                }
            }
            _ => return None,
        }
        if letzter {
            return (aus.len() == n).then_some(aus);
        }
    }
}

/// Eingebaute Datei: 4 Byte Grösse, dahinter DEFLATE.
pub fn eingebaut(d: &[u8]) -> Option<Vec<u8>> {
    entpacken(d.get(4..)?, u32::from_le_bytes([d[0], d[1], d[2], d[3]]) as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ablagen() {
        // unverpackt, fester Baum (zlib, Python)
        assert_eq!(entpacken(&[1, 3, 0, 0xFC, 0xFF, b'a', b'b', b'c'], 3).as_deref(), Some(&b"abc"[..]));
        assert_eq!(entpacken(&[0x4B, 0x4C, 0x4A, 0x4E, 0x04, 0x23, 0x00], 9).as_deref(), Some(&b"abcabcabc"[..]));
        assert!(entpacken(&[0x4B, 0x4C], 9).is_none());
        assert!(entpacken(&[], 0).is_none());
        // Z172: zu wenig Speicher ist kein Absturz
        assert!(entpacken(&[0x4B, 0x4C, 0x4A, 0x4E, 0x04, 0x23, 0x00], isize::MAX as usize).is_none());
        // dynamischer Baum: die Schriftdatei
        let d = eingebaut(include_bytes!("../daten/schrift/glatt.z")).unwrap();
        assert_eq!(&d[..4], b"GLAT");
    }
}
