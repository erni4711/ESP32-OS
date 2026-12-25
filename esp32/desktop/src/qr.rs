//! QR-Code (Z70) nach ISO/IEC 18004: Byte-Modus, Fehlerkorrektur L,
//! Versionen 1–5 (ein Block, bis 106 Byte). Das reicht für die Adresse von
//! „Dateien über WLAN“ (`http://192.168.178.123:8080/abcdefgh/`, 37 Zeichen
//! → Version 3). Die Maske wird wie in der Norm nach der kleinsten
//! Strafpunktzahl gewählt.

/// Datenbytes je Version 1–5 bei Fehlerkorrektur L.
const DATEN: [usize; 5] = [19, 34, 55, 80, 108];
/// Korrekturbytes je Version 1–5 bei Fehlerkorrektur L (ein Block).
const KORREKTUR: [usize; 5] = [7, 10, 15, 20, 26];

/// Fertiger Code: Kantenlänge in Modulen und Module zeilenweise
/// (`true` = dunkel), ohne Ruhezone.
pub struct Qr {
    pub groesse: usize,
    pub module: Vec<bool>,
}

impl Qr {
    pub fn dunkel(&self, x: usize, y: usize) -> bool {
        self.module[y * self.groesse + x]
    }

    /// Code samt 4 Modulen Ruhezone als Bild (3 Byte je Pixel, `s` Pixel je
    /// Modul; Kante `(groesse + 8) * s`). Als Bild, weil das dunkle Design
    /// Rechtecke umfärbt und viele Handys einen hellen Code auf dunklem
    /// Grund nicht lesen.
    pub fn bild(&self, s: usize) -> Vec<u8> {
        let seite = (self.groesse + 8) * s;
        let mut b = vec![0xFFu8; seite * seite * 3];
        for y in 0..self.groesse * s {
            for x in (0..self.groesse).filter(|&x| self.dunkel(x, y / s)) {
                let i = ((y + 4 * s) * seite + (x + 4) * s) * 3;
                b[i..i + 3 * s].fill(0);
            }
        }
        b
    }
}

/// Multiplikation in GF(256) mit dem QR-Polynom x⁸+x⁴+x³+x²+1.
fn gf_mal(a: u8, b: u8) -> u8 {
    let (mut a, mut b, mut r) = (u16::from(a), b, 0u16);
    while b != 0 {
        if b & 1 != 0 {
            r ^= a;
        }
        a <<= 1;
        if a & 0x100 != 0 {
            a ^= 0x11D;
        }
        b >>= 1;
    }
    r as u8
}

/// Generatorpolynom (ohne führende 1, höchste Potenz zuerst).
fn generator(grad: usize) -> Vec<u8> {
    let mut g = vec![0u8; grad];
    g[grad - 1] = 1;
    let mut wurzel = 1u8;
    for _ in 0..grad {
        for j in 0..grad {
            g[j] = gf_mal(g[j], wurzel);
            if j + 1 < grad {
                g[j] ^= g[j + 1];
            }
        }
        wurzel = gf_mal(wurzel, 2);
    }
    g
}

/// Reed-Solomon-Korrekturbytes (Rest der Polynomdivision).
fn korrektur(daten: &[u8], grad: usize) -> Vec<u8> {
    let g = generator(grad);
    let mut r = vec![0u8; grad];
    for &b in daten {
        let f = b ^ r[0];
        r.rotate_left(1);
        r[grad - 1] = 0;
        for (x, &k) in r.iter_mut().zip(&g) {
            *x ^= gf_mal(k, f);
        }
    }
    r
}

/// 15 Formatbits (Fehlerkorrektur L, Maske 0–7) mit BCH-Prüfteil.
fn formatbits(maske: u8) -> u16 {
    // L = 01
    let daten = 1u16 << 3 | u16::from(maske);
    let mut rest = daten;
    for _ in 0..10 {
        rest = (rest << 1) ^ ((rest >> 9) * 0x537);
    }
    (daten << 10 | rest) ^ 0x5412
}

fn maskiert(maske: u8, x: usize, y: usize) -> bool {
    match maske {
        0 => (x + y) % 2 == 0,
        1 => y % 2 == 0,
        2 => x % 3 == 0,
        3 => (x + y) % 3 == 0,
        4 => (x / 3 + y / 2) % 2 == 0,
        5 => x * y % 2 + x * y % 3 == 0,
        6 => (x * y % 2 + x * y % 3) % 2 == 0,
        _ => ((x + y) % 2 + x * y % 3) % 2 == 0,
    }
}

struct Matrix {
    n: usize,
    m: Vec<bool>,
    funktion: Vec<bool>,
}

impl Matrix {
    fn setzen(&mut self, x: usize, y: usize, dunkel: bool) {
        self.m[y * self.n + x] = dunkel;
        self.funktion[y * self.n + x] = true;
    }

    fn suchmuster(&mut self, cx: i32, cy: i32) {
        for dy in -4..=4i32 {
            for dx in -4..=4i32 {
                let (x, y) = (cx + dx, cy + dy);
                if (0..self.n as i32).contains(&x) && (0..self.n as i32).contains(&y) {
                    let d = dx.abs().max(dy.abs());
                    self.setzen(x as usize, y as usize, d != 2 && d != 4);
                }
            }
        }
    }

    fn format(&mut self, maske: u8) {
        let bits = formatbits(maske);
        let bit = |i: u32| bits >> i & 1 != 0;
        let n = self.n;
        for i in 0..=5 {
            self.setzen(8, i, bit(i as u32));
        }
        self.setzen(8, 7, bit(6));
        self.setzen(8, 8, bit(7));
        self.setzen(7, 8, bit(8));
        for i in 9..15 {
            self.setzen(14 - i, 8, bit(i as u32));
        }
        for i in 0..8 {
            self.setzen(n - 1 - i, 8, bit(i as u32));
        }
        for i in 8..15 {
            self.setzen(8, n - 15 + i, bit(i as u32));
        }
        // immer dunkles Modul
        self.setzen(8, n - 8, true);
    }
}

/// Strafpunkte nach der Norm (Regeln 1–4) für die Maskenwahl.
fn strafe(n: usize, m: &[bool]) -> u32 {
    let mut s = 0u32;
    let at = |x: usize, y: usize| m[y * n + x];
    // Regel 1: Läufe ≥ 5 gleicher Farbe in Zeilen und Spalten
    for quer in [true, false] {
        for a in 0..n {
            let mut lauf = 1;
            for b in 1..n {
                let (p, q) = if quer { (at(b, a), at(b - 1, a)) } else { (at(a, b), at(a, b - 1)) };
                if p == q {
                    lauf += 1;
                } else {
                    if lauf >= 5 {
                        s += 3 + (lauf - 5);
                    }
                    lauf = 1;
                }
            }
            if lauf >= 5 {
                s += 3 + (lauf - 5);
            }
        }
    }
    // Regel 2: 2×2-Blöcke gleicher Farbe
    for y in 0..n - 1 {
        for x in 0..n - 1 {
            let c = at(x, y);
            if at(x + 1, y) == c && at(x, y + 1) == c && at(x + 1, y + 1) == c {
                s += 3;
            }
        }
    }
    // Regel 3: Muster wie ein Suchmuster (1:1:3:1:1 mit 4 hellen daneben)
    const MUSTER: [bool; 11] = [true, false, true, true, true, false, true, false, false, false, false];
    for quer in [true, false] {
        for a in 0..n {
            for b in 0..=n.saturating_sub(11) {
                let wert = |i: usize| if quer { at(b + i, a) } else { at(a, b + i) };
                if (0..11).all(|i| wert(i) == MUSTER[i]) || (0..11).all(|i| wert(i) == MUSTER[10 - i]) {
                    s += 40;
                }
            }
        }
    }
    // Regel 4: Anteil dunkler Module nahe 50 %
    let dunkel = m.iter().filter(|&&d| d).count();
    let prozent = dunkel * 100 / (n * n);
    s += (prozent.abs_diff(50) / 5) as u32 * 10;
    s
}

/// Text als QR-Code (None: länger als 106 Byte).
pub fn kodieren(text: &str) -> Option<Qr> {
    let b = text.as_bytes();
    // 4 Bit Modus + 8 Bit Länge + Daten
    let v = (0..DATEN.len()).find(|&v| 12 + 8 * b.len() <= DATEN[v] * 8)?;
    let kap = DATEN[v] * 8;
    let mut bits: Vec<bool> = Vec::with_capacity(kap);
    let schieben = |wert: u32, anzahl: u32, bits: &mut Vec<bool>| {
        for i in (0..anzahl).rev() {
            bits.push(wert >> i & 1 != 0);
        }
    };
    schieben(0b0100, 4, &mut bits);
    schieben(b.len() as u32, 8, &mut bits);
    for &x in b {
        schieben(u32::from(x), 8, &mut bits);
    }
    let ende = (kap - bits.len()).min(4);
    schieben(0, ende as u32, &mut bits);
    while bits.len() % 8 != 0 {
        bits.push(false);
    }
    let mut bytes: Vec<u8> = bits.chunks(8).map(|c| c.iter().fold(0u8, |a, &x| a << 1 | u8::from(x))).collect();
    for f in [0xECu8, 0x11].into_iter().cycle() {
        if bytes.len() >= DATEN[v] {
            break;
        }
        bytes.push(f);
    }
    let ec = korrektur(&bytes, KORREKTUR[v]);
    bytes.extend(ec);

    let version = v + 1;
    let n = 4 * version + 17;
    let mut mx = Matrix { n, m: vec![false; n * n], funktion: vec![false; n * n] };
    // Taktlinien, Suchmuster, Ausrichtungsmuster, Formatbereich
    for i in 0..n {
        mx.setzen(6, i, i % 2 == 0);
        mx.setzen(i, 6, i % 2 == 0);
    }
    mx.suchmuster(3, 3);
    mx.suchmuster(n as i32 - 4, 3);
    mx.suchmuster(3, n as i32 - 4);
    if version >= 2 {
        let c = n as i32 - 7;
        for dy in -2..=2i32 {
            for dx in -2..=2i32 {
                mx.setzen((c + dx) as usize, (c + dy) as usize, dx.abs().max(dy.abs()) != 1);
            }
        }
    }
    mx.format(0);
    // Daten im Zickzack von unten rechts, Spalte 6 (Taktlinie) übersprungen
    let mut i = 0usize;
    let mut rechts = n as i32 - 1;
    while rechts >= 1 {
        if rechts == 6 {
            rechts = 5;
        }
        for senk in 0..n {
            for j in 0..2 {
                let x = (rechts - j) as usize;
                let hoch = (rechts + 1) & 2 == 0;
                let y = if hoch { n - 1 - senk } else { senk };
                if !mx.funktion[y * n + x] && i < bytes.len() * 8 {
                    mx.m[y * n + x] = bytes[i >> 3] >> (7 - (i & 7)) & 1 != 0;
                    i += 1;
                }
            }
        }
        rechts -= 2;
    }
    // beste Maske
    let mit_maske = |mx: &Matrix, maske: u8| {
        let mut neu = Matrix { n, m: mx.m.clone(), funktion: mx.funktion.clone() };
        for y in 0..n {
            for x in 0..n {
                if !neu.funktion[y * n + x] && maskiert(maske, x, y) {
                    neu.m[y * n + x] ^= true;
                }
            }
        }
        neu.format(maske);
        neu.m
    };
    let module = (0..8u8).map(|k| mit_maske(&mx, k)).min_by_key(|m| strafe(n, m))?;
    Some(Qr { groesse: n, module })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formatbits_wie_in_der_norm() {
        // Tabelle der Formatinformation (Fehlerkorrektur L)
        assert_eq!(formatbits(0), 0b111011111000100);
        assert_eq!(formatbits(1), 0b111001011110011);
        assert_eq!(formatbits(4), 0b110011000101111);
        assert_eq!(formatbits(6), 0b110110001000001);
        assert_eq!(formatbits(7), 0b110100101110110);
    }

    #[test]
    fn reed_solomon_beispiel() {
        // Bekanntes Beispiel „HELLO WORLD“, Version 1-M (16 Daten-, 10 Korrekturbytes)
        let daten = [32, 91, 11, 120, 209, 114, 220, 77, 67, 64, 236, 17, 236, 17, 236, 17];
        assert_eq!(korrektur(&daten, 10), [196, 35, 39, 119, 235, 215, 231, 226, 93, 23]);
    }

    #[test]
    fn aufbau_und_grenzen() {
        let q = kodieren("http://192.168.178.123:8080/abcdefgh/").unwrap();
        assert_eq!(q.groesse, 29, "Version 3");
        // Suchmuster: dunkler Rand, heller Ring, dunkler Kern
        for (ox, oy) in [(0, 0), (22, 0), (0, 22)] {
            assert!(q.dunkel(ox, oy) && q.dunkel(ox + 6, oy + 6) && !q.dunkel(ox + 1, oy + 1) && q.dunkel(ox + 3, oy + 3));
        }
        // Taktlinie und dunkles Modul
        assert!((8..21).all(|i| q.dunkel(i, 6) == (i % 2 == 0)));
        assert!(q.dunkel(8, 29 - 8));
        // Formatbits stehen doppelt und passen zu einer Maske
        let oben: u16 = (0..15).fold(0, |a, i| {
            let (x, y) = match i {
                0..=5 => (8, i),
                6 => (8, 7),
                7 => (8, 8),
                8 => (7, 8),
                _ => (14 - i, 8),
            };
            a | u16::from(q.dunkel(x, y)) << i
        });
        let unten: u16 = (0..15).fold(0, |a, i| {
            let (x, y) = if i < 8 { (28 - i, 8) } else { (8, 29 - 15 + i) };
            a | u16::from(q.dunkel(x, y)) << i
        });
        assert_eq!(oben, unten);
        assert!((0..8).any(|m| formatbits(m) == oben));
        assert_eq!(kodieren("").unwrap().groesse, 21);
        assert_eq!(kodieren(&"x".repeat(17)).unwrap().groesse, 21);
        assert_eq!(kodieren(&"x".repeat(18)).unwrap().groesse, 25);
        assert_eq!(kodieren(&"x".repeat(106)).unwrap().groesse, 37);
        assert!(kodieren(&"x".repeat(107)).is_none());
    }
}
