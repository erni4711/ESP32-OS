//! Systemschriften aus den KolibriOS-Originaldaten (GPL-2.0, siehe
//! `kern/daten/LIESMICH.md`): `char.mt` 6×9 cp866 (256 Zeichen à 9 Byte) und
//! `charUni.mt` 8×16 Unicode (1419 Zeichen à 16 Byte, Index = Codepunkt).
//! Bit 0 eines Zeilenbytes ist das linke Pixel (wie `drawChar` im Kern).
//!
//! Funktion 4 (Text) und 47 (Zahl) zeichnen über einen Rechteck-Rückruf, damit
//! dieselbe Logik ins Fenster und in Nutzerpuffer (32 bpp) schreiben kann.

/// Beide hintereinander (`werkzeuge/packen.py`): gepackt 7 statt 25 KB.
static GEPACKT: &[u8] = include_bytes!("../daten/raster.z");
/// So viele Bytes hat die kleine Schrift, dahinter liegt die grosse.
const KLEIN: usize = 256 * 9;
const UNI_ANZ: u32 = 1419;

/// `n` Zeilen ab `ab`; leer, wenn beim ersten Mal der Speicher fehlte.
fn zeilen(ab: usize, n: usize) -> &'static [u8] {
    static DATEN: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    static LEER: [u8; 16] = [0; 16];
    let da = DATEN.get().or_else(|| {
        let d = crate::prozess::kern_abschnitt(|| crate::dicht::eingebaut(GEPACKT))?;
        Some(DATEN.get_or_init(|| d))
    });
    da.and_then(|d| d.get(ab..ab + n)).unwrap_or(&LEER[..n])
}

pub(crate) static CP866: [u16; 128] = [
    0x0410, 0x0411, 0x0412, 0x0413, 0x0414, 0x0415, 0x0416, 0x0417, 0x0418, 0x0419, 0x041A, 0x041B, 0x041C, 0x041D, 0x041E, 0x041F,
    0x0420, 0x0421, 0x0422, 0x0423, 0x0424, 0x0425, 0x0426, 0x0427, 0x0428, 0x0429, 0x042A, 0x042B, 0x042C, 0x042D, 0x042E, 0x042F,
    0x0430, 0x0431, 0x0432, 0x0433, 0x0434, 0x0435, 0x0436, 0x0437, 0x0438, 0x0439, 0x043A, 0x043B, 0x043C, 0x043D, 0x043E, 0x043F,
    0x2591, 0x2592, 0x2593, 0x2502, 0x2524, 0x2561, 0x2562, 0x2556, 0x2555, 0x2563, 0x2551, 0x2557, 0x255D, 0x255C, 0x255B, 0x2510,
    0x2514, 0x2534, 0x252C, 0x251C, 0x2500, 0x253C, 0x255E, 0x255F, 0x255A, 0x2554, 0x2569, 0x2566, 0x2560, 0x2550, 0x256C, 0x2567,
    0x2568, 0x2564, 0x2565, 0x2559, 0x2558, 0x2552, 0x2553, 0x256B, 0x256A, 0x2518, 0x250C, 0x2588, 0x2584, 0x258C, 0x2590, 0x2580,
    0x0440, 0x0441, 0x0442, 0x0443, 0x0444, 0x0445, 0x0446, 0x0447, 0x0448, 0x0449, 0x044A, 0x044B, 0x044C, 0x044D, 0x044E, 0x044F,
    0x0401, 0x0451, 0x0404, 0x0454, 0x0407, 0x0457, 0x040E, 0x045E, 0x00B0, 0x2219, 0x00B7, 0x221A, 0x2116, 0x00A4, 0x25A0, 0x00A0,
];

pub(crate) static CP1251: [u16; 128] = [
    0x0402, 0x0403, 0x201A, 0x0453, 0x201E, 0x2026, 0x2020, 0x2021, 0x20AC, 0x2030, 0x0409, 0x2039, 0x040A, 0x040C, 0x040B, 0x040F,
    0x0452, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0xFFFD, 0x2122, 0x0459, 0x203A, 0x045A, 0x045C, 0x045B, 0x045F,
    0x00A0, 0x040E, 0x045E, 0x0408, 0x00A4, 0x0490, 0x00A6, 0x00A7, 0x0401, 0x00A9, 0x0404, 0x00AB, 0x00AC, 0x00AD, 0x00AE, 0x0407,
    0x00B0, 0x00B1, 0x0406, 0x0456, 0x0491, 0x00B5, 0x00B6, 0x00B7, 0x0451, 0x2116, 0x0454, 0x00BB, 0x0458, 0x0405, 0x0455, 0x0457,
    0x0410, 0x0411, 0x0412, 0x0413, 0x0414, 0x0415, 0x0416, 0x0417, 0x0418, 0x0419, 0x041A, 0x041B, 0x041C, 0x041D, 0x041E, 0x041F,
    0x0420, 0x0421, 0x0422, 0x0423, 0x0424, 0x0425, 0x0426, 0x0427, 0x0428, 0x0429, 0x042A, 0x042B, 0x042C, 0x042D, 0x042E, 0x042F,
    0x0430, 0x0431, 0x0432, 0x0433, 0x0434, 0x0435, 0x0436, 0x0437, 0x0438, 0x0439, 0x043A, 0x043B, 0x043C, 0x043D, 0x043E, 0x043F,
    0x0440, 0x0441, 0x0442, 0x0443, 0x0444, 0x0445, 0x0446, 0x0447, 0x0448, 0x0449, 0x044A, 0x044B, 0x044C, 0x044D, 0x044E, 0x044F,
];

/// cp1251-Byte → Unicode (Zwischenablage, Kodierung 2).
pub fn cp1251_zu_uni(b: u8) -> u32 {
    if b < 0x80 { u32::from(b) } else { u32::from(CP1251[usize::from(b - 0x80)]) }
}

/// cp866-Byte → Unicode.
pub fn cp866_zu_uni(b: u8) -> u32 {
    if b < 0x80 { u32::from(b) } else { u32::from(CP866[usize::from(b - 0x80)]) }
}

/// Unicode → cp866-Byte (für Texte aus Rust-Programmen in Schrift 0/1).
pub fn uni_zu_cp866(c: char) -> u8 {
    let u = c as u32;
    if u < 0x80 {
        return u as u8;
    }
    CP866.iter().position(|&x| u32::from(x) == u).map_or(b'?', |i| 0x80 + i as u8)
}

/// Schriftart aus den FF-Bits von Funktion 4.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kodierung {
    Cp866Klein,
    Cp866,
    Utf16,
    Utf8,
}

impl Kodierung {
    pub fn aus_bits(ff: u32) -> Kodierung {
        match ff & 3 {
            0 => Kodierung::Cp866Klein,
            1 => Kodierung::Cp866,
            2 => Kodierung::Utf16,
            _ => Kodierung::Utf8,
        }
    }
    /// Zeichenzelle (Breite, Höhe) bei Faktor 1.
    pub fn zelle(self) -> (i32, i32) {
        if self == Kodierung::Cp866Klein { (6, 9) } else { (8, 16) }
    }
}

/// Zerlegt Bytes in Zeichen (Glyph-Daten, Breite). `null_ende`: an 0 stoppen;
/// `max`: höchstens so viele Zeichen.
pub fn zeichen(bytes: &[u8], k: Kodierung, null_ende: bool, max: usize) -> Vec<u32> {
    let mut v = Vec::new();
    let mut i = 0;
    while v.len() < max && i < bytes.len() {
        let c = match k {
            Kodierung::Cp866Klein | Kodierung::Cp866 => {
                i += 1;
                u32::from(bytes[i - 1])
            }
            Kodierung::Utf16 => {
                if i + 1 >= bytes.len() {
                    break;
                }
                i += 2;
                u32::from(u16::from_le_bytes([bytes[i - 2], bytes[i - 1]]))
            }
            Kodierung::Utf8 => {
                let b = bytes[i];
                let (n, mut c) = match b {
                    0..0x80 => (1, u32::from(b)),
                    0xC0..0xE0 => (2, u32::from(b & 0x1F)),
                    0xE0..0xF0 => (3, u32::from(b & 0x0F)),
                    0xF0..0xF8 => (4, u32::from(b & 0x07)),
                    _ => (1, 0),
                };
                for k in 1..n {
                    c = c << 6 | u32::from(bytes.get(i + k).copied().unwrap_or(0x80) & 0x3F);
                }
                i += n;
                c
            }
        };
        if null_ende && c == 0 {
            break;
        }
        v.push(c);
    }
    v
}

/// Glyphe der Systemschrift 8×16 (Unicode) – Zeile 0 oben, Bit 0 links;
/// unbekannte Zeichen wie beim Textzeichnen (PDF-Betrachter).
pub fn glyphe(c: char) -> [u8; 16] {
    let mut g = [0u8; 16];
    g.copy_from_slice(&glyph(c as u32, Kodierung::Utf8)[..16]);
    g
}

/// Glyphe der kleinen Systemschrift 6×9 (cp866) – Zeile 0 oben, Bit 0
/// links (Konsole, C1).
pub fn glyphe_klein(c: u32) -> [u8; 9] {
    let mut g = [0u8; 9];
    g.copy_from_slice(glyph(c, Kodierung::Cp866Klein));
    g
}

/// „€“ (steht auf der Bildschirmtastatur) und „…“ fehlen der Schrift.
static EURO: [u8; 16] = [0, 0, 0, 0x38, 0x44, 0x02, 0x1F, 0x02, 0x0F, 0x02, 0x44, 0x38, 0, 0, 0, 0];
static AUSLASSUNG: [u8; 16] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x49, 0x49, 0, 0, 0, 0];

/// Deutsche Buchstaben fehlen der kleinen Schrift (cp866), hier im selben
/// Strich. Die Konsole gibt sie ab [`UNI_KLEIN`] als Unicode an.
static UMLAUTE: [(u8, [u8; 9]); 7] = [
    (0xC4, [0x0A, 0x04, 0x0A, 0x11, 0x1F, 0x11, 0x11, 0, 0]),
    (0xD6, [0x0A, 0x0E, 0x11, 0x11, 0x11, 0x11, 0x0E, 0, 0]),
    (0xDC, [0x0A, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E, 0, 0]),
    (0xDF, [0x06, 0x09, 0x09, 0x05, 0x09, 0x11, 0x0D, 0, 0]),
    (0xE4, [0x0A, 0, 0x0E, 0x10, 0x1E, 0x11, 0x1E, 0, 0]),
    (0xF6, [0x0A, 0, 0x0E, 0x11, 0x11, 0x11, 0x0E, 0, 0]),
    (0xFC, [0x0A, 0, 0x11, 0x11, 0x11, 0x19, 0x16, 0, 0]),
];

/// Kleine Schrift: Zeichen ab hier sind Unicode + `UNI_KLEIN`, darunter cp866.
pub const UNI_KLEIN: u32 = 0x4000;

/// Was die kleine Schrift statt des Zeichens `u` zeigt, wenn es ihr fehlt.
fn klein_ersatz(u: u32) -> u8 {
    match u {
        0xC0..=0xC5 => b'A',
        0xC7 => b'C',
        0xC8..=0xCB => b'E',
        0xCC..=0xCF => b'I',
        0xD1 => b'N',
        0xD2..=0xD6 => b'O',
        0xD9..=0xDC => b'U',
        0xE0..=0xE5 => b'a',
        0xE7 => b'c',
        0xE8..=0xEB => b'e',
        0xEC..=0xEF => b'i',
        0xF1 => b'n',
        0xF2..=0xF6 => b'o',
        0xF9..=0xFC => b'u',
        0x2010..=0x2015 => b'-',
        0x2018..=0x201A => b'\'',
        0x201C..=0x201E | 0xAB | 0xBB => b'"',
        0x2026 => b'.',
        _ => match char::from_u32(u).map(uni_zu_cp866) {
            Some(b) => b,
            None => b'?',
        },
    }
}

/// Glyph-Zeilen eines Zeichens (nach `zeichen`).
fn glyph(c: u32, k: Kodierung) -> &'static [u8] {
    match k {
        Kodierung::Cp866Klein if c >= UNI_KLEIN => {
            let u = c - UNI_KLEIN;
            match UMLAUTE.iter().find(|(z, _)| u32::from(*z) == u) {
                Some((_, g)) => g,
                None => zeilen(usize::from(klein_ersatz(u)) * 9, 9),
            }
        }
        Kodierung::Cp866Klein => {
            zeilen((c as usize & 0xFF) * 9, 9)
        }
        _ => {
            let u = match if k == Kodierung::Cp866 { cp866_zu_uni(c as u8) } else { c } {
                // Gedankenstriche und Minus fehlen der Schrift: Bindestrich
                // statt Kästchen (Fenstertitel mit fremdem Skin)
                0x2010..=0x2015 | 0x2212 => u32::from('-'),
                // ebenso die Zeichen, die Handy und PC von selbst setzen
                0x2018..=0x201A => u32::from('\''),
                0x201C..=0x201E => u32::from('"'),
                0x2022 => u32::from('·'),
                0x2026 => return &AUSLASSUNG,
                0x20AC => return &EURO,
                u => u,
            };
            let u = if u < UNI_ANZ { u } else { 0 } as usize;
            zeilen(KLEIN + u * 16, 16)
        }
    }
}

/// Zeichnet Zeichen ab (x, y) mit Faktor `mult` über `rect(x, y, w, h)`
/// (Vordergrund) und optional `hg(x, y, w, h)` (Hintergrund je Zelle).
/// Liefert die Breite in Pixeln.
pub fn zeichnen(
    zeichen: &[u32],
    k: Kodierung,
    mult: i32,
    x: i32,
    y: i32,
    rect: &mut dyn FnMut(i32, i32, i32, i32),
    mut hg: Option<&mut dyn FnMut(i32, i32, i32, i32)>,
) -> i32 {
    let (zw, zh) = k.zelle();
    let mut px = x;
    for &c in zeichen {
        if let Some(h) = hg.as_mut() {
            h(px, y, zw * mult, zh * mult);
        }
        for (r, &bits) in glyph(c, k).iter().enumerate() {
            let mut b = bits;
            while b != 0 {
                let bit = b.trailing_zeros() as i32;
                // zusammenhängende Bits als ein Rechteck
                let lauf = (b >> bit).trailing_ones() as i32;
                rect(px + bit * mult, y + r as i32 * mult, lauf * mult, mult);
                b &= !(((1u16 << lauf) - 1) << bit) as u8;
            }
        }
        px += zw * mult;
    }
    px - x
}

/// Punktschrift ab (x, y) in Gerätepunkten. Geht ein Punkt der Vorlage im
/// Gerät auf (Massstab 1 und 2), wird er genau vervielfacht; sonst (5/4) zählt
/// jeder Gerätepunkt mit dem Anteil, den die Vorlage von ihm bedeckt: So sind
/// alle Striche gleich kräftig. Liefert die logische Breite; belegt nichts.
pub fn punkte_zeichnen(z: &mut crate::grafik::Zeichner<'_>, zeichen: &[u32], k: Kodierung, mult: i32, x: i32, y: i32, farbe: u16) -> i32 {
    let (zw, zh) = k.zelle();
    // Viertel-Gerätepunkte je Punkt der Vorlage
    let n = z.p.mass.viertel() * mult;
    if n % 4 == 0 {
        z.geraet(|g, l| zeichnen(zeichen, k, n / 4, l.x(x), l.y(y), &mut |x, y, w, h| g.fuellen565(x, y, w, h, farbe), None));
        return zw * mult * zeichen.len() as i32;
    }
    // Gerätepunkt `g` einer Zelle, die `r` Viertel nach der Kante beginnt:
    // Punkt der Vorlage (−1: davor), sein Anteil von 4 und der des nächsten
    let anteil = |g: i32, r: i32| {
        let u = 4 * g - r;
        let i = u.div_euclid(n);
        let a = (n * (i + 1) - u).min(4);
        (i, a as u32, 4 - a as u32)
    };
    z.geraet(|g, l| {
        let (x0, y0) = (l.x(x), l.y(y));
        for (c, i) in zeichen.iter().zip(0..) {
            let bits = glyph(*c, k);
            let ab = i * zw * n;
            let (x0, r) = (x0 + ab / 4, ab % 4);
            let zeile = |j: i32| usize::try_from(j).ok().and_then(|j| bits.get(j)).map_or(0, |&b| u32::from(b));
            for v in 0..(zh * n + 3) / 4 {
                let (j, a0, a1) = anteil(v, 0);
                let (b0, b1) = (zeile(j), if a1 > 0 { zeile(j + 1) } else { 0 });
                if b0 | b1 == 0 {
                    continue;
                }
                for u in 0..(zw * n + r + 3) / 4 {
                    let (i, c0, c1) = anteil(u, r);
                    let bit = |b: u32, i: i32| if (0..zw).contains(&i) { b >> i & 1 } else { 0 };
                    let paar = |b: u32| bit(b, i) * c0 + bit(b, i + 1) * c1;
                    let d = paar(b0) * a0 + paar(b1) * a1;
                    if d > 0 {
                        g.mischen565_bei(x0 + u, y0 + v, farbe, 2 * d);
                    }
                }
            }
        }
    });
    zw * mult * zeichen.len() as i32
}

/// Z81: wie [`zeichnen`], aber geglättet in einen [`Zeichner`]: JetBrains Mono im
/// selben Raster. Zeichen, die sie nicht hat (Rahmen, Pfeile, Kyrillisch in
/// gross), kommen aus der alten Bitmap-Schrift, im Massstab 1 auch die
/// kleine Schrift 6×9.
pub fn glatt_zeichnen(z: &mut crate::grafik::Zeichner<'_>, zeichen: &[u32], k: Kodierung, mult: i32, x: i32, y: i32, farbe: u16) -> i32 {
    let (zw, _) = k.zelle();
    let mut px = x;
    let umriss = crate::umriss::an() && !crate::thema::oldschool();
    let klein = k == Kodierung::Cp866Klein;
    if klein && !umriss {
        // am Stück: 6 Punkte gehen im Gerät nicht immer auf
        return punkte_zeichnen(z, zeichen, k, mult, x, y, farbe);
    }
    let zelle = if klein { crate::umriss::ZELLE_KLEIN } else { crate::umriss::ZELLE };
    for c in zeichen {
        let uni = match k {
            Kodierung::Cp866Klein if *c >= UNI_KLEIN => *c - UNI_KLEIN,
            Kodierung::Cp866 | Kodierung::Cp866Klein => cp866_zu_uni(*c as u8),
            _ => *c,
        };
        // H4: in der Grösse des Displays gerastert
        if umriss && z.geraet(|g, l| crate::umriss::zelle(g, zelle, l.mass, mult, l.x(px), l.y(y), uni, farbe)) {
            px += zw * mult;
            continue;
        }
        // 5- bis 8-fach kommt nicht vor, ausser bei C-Programmen: Bitmap
        // (Stil „KolibriOS“: immer Bitmap)
        let g = (!klein && (1..=4).contains(&mult) && !crate::thema::oldschool()).then(|| crate::glatt::glyphe(mult as u8, uni)).flatten();
        match g {
            Some(g) => z.deckung(px + g.dx, y + g.dy, g.b, g.h, g.px, farbe),
            None => {
                punkte_zeichnen(z, core::slice::from_ref(c), k, mult, px, y, farbe);
            }
        }
        px += zw * mult;
    }
    px - x
}

/// Funktion 47: Zahl in Text umsetzen. `ebx` wie im Systemaufruf (Basis in
/// bh, Stellen in Bits 16–21, Bit 31 = führende Nullen weglassen).
pub fn zahl_text(wert: u64, ebx: u32) -> Vec<u8> {
    let basis = match ebx >> 8 & 0xFF {
        1 => 16,
        2 => 2,
        _ => 10,
    };
    let stellen = (ebx >> 16 & 0x3F) as usize;
    let mut z = Vec::new();
    let mut w = wert;
    for _ in 0..stellen {
        let d = (w % basis) as u8;
        z.push(if d < 10 { b'0' + d } else { b'A' + d - 10 });
        w /= basis;
    }
    z.reverse();
    if ebx & 0x8000_0000 != 0 {
        let erste = z.iter().position(|&c| c != b'0').unwrap_or(z.len().saturating_sub(1));
        z.drain(..erste);
    }
    z
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf8_und_umlaute() {
        let z = zeichen("Grüezi".as_bytes(), Kodierung::Utf8, false, 100);
        assert_eq!(z, ['G', 'r', 'ü', 'e', 'z', 'i'].map(|c| c as u32));
        assert_eq!(uni_zu_cp866('Ж'), 0x86);
        assert_eq!(cp866_zu_uni(0x86), 'Ж' as u32);
    }

    #[test]
    fn zahl() {
        assert_eq!(zahl_text(42, 5 << 16), b"00042");
        assert_eq!(zahl_text(42, 5 << 16 | 0x8000_0000), b"42");
        assert_eq!(zahl_text(255, 2 << 16 | 1 << 8), b"FF");
        assert_eq!(zahl_text(0, 3 << 16 | 0x8000_0000), b"0");
    }

    #[test]
    fn gedankenstrich_als_bindestrich() {
        assert_eq!(glyphe('–'), glyphe('-'));
        assert_eq!(glyphe('−'), glyphe('-'));
        assert_ne!(glyphe('☃'), glyphe('-'));
    }

    /// Kein Kästchen auf der Taste „€“ und in Texten vom Handy.
    #[test]
    fn euro_und_satzzeichen() {
        for c in "€…•’‘‚“”„".chars() {
            assert_ne!(glyphe(c), glyphe('☃'), "{c}");
        }
        assert_eq!(glyphe('’'), glyphe('\''));
        assert_eq!(glyphe('„'), glyphe('"'));
    }

    #[test]
    fn glyph_a_hat_pixel() {
        let mut n = 0;
        zeichnen(&[u32::from(b'A')], Kodierung::Cp866Klein, 1, 0, 0, &mut |_, _, w, h| n += w * h, None);
        assert!(n > 10);
    }
}
