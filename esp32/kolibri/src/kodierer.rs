//! Bildkodierer (libimg `img_encode`, nativ): PNG (RGB, 8 Bit) mit zlib/
//! Deflate – LZ77 über eine Hash-Kette und feste Huffman-Codes (RFC 1951,
//! 3.2.6). Für Bildschirmfotos (P6): Bedienoberflächen komprimieren mit
//! Zeilenfilter „Sub“ und LZ77 sehr gut. Alles läuft stückweise: Ein Foto
//! des Waveshare hat roh 2,8 MB, zum Kodieren reichen 450 KB.

use crate::dekoder::Rgba;

/// Bits LSB-zuerst sammeln (Deflate-Bitreihenfolge).
struct Bits {
    out: Vec<u8>,
    acc: u64,
    n: u32,
}

impl Bits {
    fn neu(kap: usize) -> Bits {
        Bits { out: Vec::with_capacity(kap), acc: 0, n: 0 }
    }
    fn schreiben(&mut self, wert: u32, bits: u32) {
        self.acc |= u64::from(wert) << self.n;
        self.n += bits;
        while self.n >= 8 {
            self.out.push(self.acc as u8);
            self.acc >>= 8;
            self.n -= 8;
        }
    }
    /// Huffman-Code (MSB zuerst definiert) umgedreht schreiben.
    fn code(&mut self, code: u32, laenge: u32) {
        let mut r = 0;
        for i in 0..laenge {
            r |= (code >> i & 1) << (laenge - 1 - i);
        }
        self.schreiben(r, laenge);
    }
    fn ende(mut self) -> Vec<u8> {
        if self.n > 0 {
            self.out.push(self.acc as u8);
        }
        self.out
    }
}

/// Fester Literal/Längen-Code (RFC 1951, 3.2.6).
#[cfg_attr(target_os = "espidf", optimize(speed))]
fn literal(b: &mut Bits, sym: u32) {
    match sym {
        0..=143 => b.code(0x30 + sym, 8),
        144..=255 => b.code(0x190 + sym - 144, 9),
        256..=279 => b.code(sym - 256, 7),
        _ => b.code(0xC0 + sym - 280, 8),
    }
}

const LAENGE_BASIS: [u16; 29] = [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
const LAENGE_EXTRA: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const ABSTAND_BASIS: [u16; 30] = [1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577];
const ABSTAND_EXTRA: [u8; 30] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];

#[cfg_attr(target_os = "espidf", optimize(speed))]
fn treffer(b: &mut Bits, laenge: usize, abstand: usize) {
    let li = LAENGE_BASIS.iter().rposition(|&x| usize::from(x) <= laenge).unwrap_or(0);
    literal(b, 257 + li as u32);
    if LAENGE_EXTRA[li] > 0 {
        b.schreiben((laenge - usize::from(LAENGE_BASIS[li])) as u32, u32::from(LAENGE_EXTRA[li]));
    }
    let di = ABSTAND_BASIS.iter().rposition(|&x| usize::from(x) <= abstand).unwrap_or(0);
    b.code(di as u32, 5);
    if ABSTAND_EXTRA[di] > 0 {
        b.schreiben((abstand - usize::from(ABSTAND_BASIS[di])) as u32, u32::from(ABSTAND_EXTRA[di]));
    }
}

const FENSTER: usize = 32 * 1024;
const HASH: usize = 1 << 15;
const KETTE: usize = 48;
/// Längste Wiederholung.
const TREFFER_MAX: usize = 258;

/// Rohes Deflate (ein Block, feste Codes, LZ77 mit Hash-Kette); die Daten
/// kommen in beliebigen Stücken, davon bleibt nur das Fenster stehen.
struct Deflate {
    b: Bits,
    kopf: Vec<u32>,
    vorher: Vec<u32>,
    /// Daten ab Stelle `ab`
    d: Vec<u8>,
    ab: usize,
    /// so weit ist kodiert (Stelle im Ganzen)
    i: usize,
}

impl Deflate {
    /// `kap`: Platz für das Ergebnis.
    fn neu(kap: usize) -> Deflate {
        let mut b = Bits::neu(kap);
        b.schreiben(1, 1); // letzter Block
        b.schreiben(1, 2); // feste Huffman-Codes
        Deflate { b, kopf: vec![u32::MAX; HASH], vorher: vec![u32::MAX; FENSTER], d: Vec::new(), ab: 0, i: 0 }
    }

    /// Stelle `i` merken (`p` = dieselbe in `d`).
    #[cfg_attr(target_os = "espidf", optimize(speed))]
    fn einfuegen(&mut self, i: usize) {
        let p = i - self.ab;
        if p + 2 < self.d.len() {
            let h = Self::hash(&self.d[p..p + 3]);
            self.vorher[i % FENSTER] = self.kopf[h];
            self.kopf[h] = i as u32;
        }
    }

    fn hash(d: &[u8]) -> usize {
        ((u32::from(d[0]) << 10 ^ u32::from(d[1]) << 5 ^ u32::from(d[2])).wrapping_mul(2_654_435_761) >> 17) as usize & (HASH - 1)
    }

    #[cfg_attr(target_os = "espidf", optimize(speed))]
    fn daten(&mut self, mut d: &[u8]) {
        // in Stücken, damit `d` nicht über drei Fenster wächst
        while !d.is_empty() {
            let alt = self.i - self.ab;
            if alt >= 2 * FENSTER {
                self.d.drain(..alt - FENSTER);
                self.ab = self.i - FENSTER;
            }
            let (stueck, rest) = d.split_at(d.len().min(FENSTER / 2));
            self.d.extend_from_slice(stueck);
            d = rest;
            self.kodieren(false);
        }
    }

    /// Kodieren, was da ist; ohne `ende` nur, solange auch die längste
    /// Wiederholung (und die Stellen dahinter) noch in `d` liegt.
    #[cfg_attr(target_os = "espidf", optimize(speed))]
    fn kodieren(&mut self, ende: bool) {
        let bis = self.ab + self.d.len();
        while if ende { self.i < bis } else { self.i + TREFFER_MAX + 2 < bis } {
            let i = self.i;
            let hier = &self.d[i - self.ab..];
            let (mut beste_l, mut beste_a) = (0usize, 0usize);
            if hier.len() > 2 {
                let mut k = self.kopf[Self::hash(hier)];
                let mut n = 0;
                let max = hier.len().min(TREFFER_MAX);
                while k != u32::MAX && n < KETTE {
                    let j = k as usize;
                    if i - j > FENSTER - 1 {
                        break;
                    }
                    let l = self.d[j - self.ab..].iter().zip(&hier[..max]).take_while(|(a, b)| a == b).count();
                    if l > beste_l {
                        beste_l = l;
                        beste_a = i - j;
                        if l == max {
                            break;
                        }
                    }
                    let v = self.vorher[j % FENSTER];
                    if v == u32::MAX || v as usize >= j {
                        break;
                    }
                    k = v;
                    n += 1;
                }
            }
            if beste_l >= 3 {
                treffer(&mut self.b, beste_l, beste_a);
            } else {
                literal(&mut self.b, u32::from(hier[0]));
                beste_l = 1;
            }
            for k in i..i + beste_l {
                self.einfuegen(k);
            }
            self.i += beste_l;
        }
    }

    fn ende(mut self) -> Vec<u8> {
        self.kodieren(true);
        literal(&mut self.b, 256);
        self.b.ende()
    }
}

/// Rohes Deflate.
pub fn deflate(d: &[u8]) -> Vec<u8> {
    let mut f = Deflate::neu(d.len() / 4 + 64);
    f.daten(d);
    f.ende()
}

/// Prüfsumme von zlib, stückweise.
struct Adler(u32, u32);

impl Adler {
    #[cfg_attr(target_os = "espidf", optimize(speed))]
    fn dazu(&mut self, d: &[u8]) {
        for c in d.chunks(5552) {
            for &x in c {
                self.0 += u32::from(x);
                self.1 += self.0;
            }
            self.0 %= 65_521;
            self.1 %= 65_521;
        }
    }

    fn wert(&self) -> [u8; 4] {
        (self.1 << 16 | self.0).to_be_bytes()
    }
}

/// zlib-Strom (RFC 1950) um Deflate.
pub fn zlib(d: &[u8]) -> Vec<u8> {
    let mut v = vec![0x78, 0x01];
    v.extend(deflate(d));
    let mut a = Adler(1, 0);
    a.dazu(d);
    v.extend_from_slice(&a.wert());
    v
}

/// CRC-32 used by PNG chunks.
pub fn crc32(d: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &x in d {
        c ^= u32::from(x);
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    !c
}

fn block(png: &mut Vec<u8>, art: &[u8; 4], daten: &[u8]) {
    png.extend_from_slice(&(daten.len() as u32).to_be_bytes());
    let start = png.len();
    png.extend_from_slice(art);
    png.extend_from_slice(daten);
    let c = crc32(&png[start..]);
    png.extend_from_slice(&c.to_be_bytes());
}

/// Bild als PNG (RGB, 8 Bit je Kanal, Zeilenfilter „Sub“).
pub fn png(b: &Rgba) -> Vec<u8> {
    let mut png = Vec::new();
    let w = b.w as usize;
    png_strom(w, b.h as usize, &mut |y, i| b.px[y * w + i], &mut |stueck| {
        png.extend_from_slice(stueck);
        true
    });
    png
}

/// Kennung und IHDR eines PNG (`tiefe` Bit je Kanal, Farbart `art`).
fn kopf(w: u32, h: u32, tiefe: u8, art: u8) -> Vec<u8> {
    let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[tiefe, art, 0, 0, 0]);
    block(&mut png, b"IHDR", &ihdr);
    png
}

/// Ab so vielen fertigen Bytes geht ein Stück der Datei hinaus.
const STUECK: usize = 64 * 1024;

/// Wie [`png`], ohne Bild und Datei im Speicher: `punkt(y, x)` liefert die
/// Farben (0xRRGGBB) Zeile für Zeile, `senke` bekommt die Datei der Reihe
/// nach in Stücken. false = `senke` hat abgebrochen.
#[cfg_attr(target_os = "espidf", optimize(speed))]
pub fn png_strom(w: usize, h: usize, punkt: &mut dyn FnMut(usize, usize) -> u32, senke: &mut dyn FnMut(&[u8]) -> bool) -> bool {
    let mut aus = kopf(w as u32, h as u32, 8, 2);
    let mut f = Deflate::neu(STUECK + 1024);
    // Kopf von zlib vor den ersten Bits (die sind noch nicht voll)
    f.b.out.extend_from_slice(&[0x78, 0x01]);
    let mut summe = Adler(1, 0);
    let mut roh = vec![0u8; 1 + w * 3];
    for y in 0..h {
        roh[0] = 1; // Filter Sub
        let mut links = [0u8; 3];
        for (x, ziel) in roh[1..].chunks_exact_mut(3).enumerate() {
            let [_, rgb @ ..] = punkt(y, x).to_be_bytes();
            ziel.iter_mut().zip(rgb.iter().zip(links)).for_each(|(z, (a, b))| *z = a.wrapping_sub(b));
            links = rgb;
        }
        summe.dazu(&roh);
        f.daten(&roh);
        if f.b.out.len() >= STUECK {
            block(&mut aus, b"IDAT", &f.b.out);
            f.b.out.clear();
            if !senke(&aus) {
                return false;
            }
            aus.clear();
        }
    }
    let mut letztes = f.ende();
    letztes.extend_from_slice(&summe.wert());
    block(&mut aus, b"IDAT", &letztes);
    block(&mut aus, b"IEND", &[]);
    senke(&aus)
}

/// Bild mit höchstens 16 Farben (`palette`, 0xRRGGBB) als PNG: `px` hat 4 Bit
/// je Punkt, der linke im oberen Halbbyte, jede Zeile auf Byte gerundet. Braucht
/// ein Achtel des Speichers von [`png`].
pub fn png_palette(w: u32, h: u32, palette: &[u32], px: &[u8]) -> Vec<u8> {
    let zb = (w as usize).div_ceil(2);
    let mut roh = Vec::with_capacity(h as usize * (1 + zb));
    for zeile in px.chunks_exact(zb.max(1)).take(h as usize) {
        roh.push(0); // kein Filter: Nummern der Palette
        roh.extend_from_slice(zeile);
    }
    let farben: Vec<u8> = palette.iter().take(16).flat_map(|&c| [(c >> 16) as u8, (c >> 8) as u8, c as u8]).collect();
    let mut png = kopf(w, h, 4, 3);
    block(&mut png, b"PLTE", &farben);
    block(&mut png, b"IDAT", &zlib(&roh));
    block(&mut png, b"IEND", &[]);
    png
}
