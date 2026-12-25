//! Z109: Vorschaubild aus dem EXIF-Kopf eines Handyfotos – gefunden,
//! dekodiert, gedreht; beschädigte Köpfe liefern nichts und brechen nie ab.

use kern::KernAlloc;
use kolibri::dekoder::{self, Rgba};

#[global_allocator]
static A: KernAlloc = KernAlloc;

const FOTO: &[u8] = include_bytes!("bilder/jpg_444.jpg");
const KLEIN: &[u8] = include_bytes!("bilder/jpg_420.jpg");

/// `FOTO` mit EXIF: Ausrichtung `o`, `KLEIN` als Vorschau.
fn mit_exif(o: u16, le: bool) -> Vec<u8> {
    let z16 = |v: u16| if le { v.to_le_bytes() } else { v.to_be_bytes() };
    let z32 = |v: u32| if le { v.to_le_bytes() } else { v.to_be_bytes() };
    let mut t: Vec<u8> = if le { b"II*\0".to_vec() } else { b"MM\0*".to_vec() };
    t.extend(z32(8));
    // erstes Verzeichnis: Ausrichtung
    t.extend(z16(1));
    t.extend([z16(0x0112), z16(3)].concat());
    t.extend(z32(1));
    t.extend([z16(o), z16(0)].concat());
    t.extend(z32(26));
    // zweites: Lage und Länge der Vorschau
    t.extend(z16(2));
    for (was, wert) in [(0x0201, 26 + 30), (0x0202, KLEIN.len() as u32)] {
        t.extend([z16(was), z16(4)].concat());
        t.extend([z32(1), z32(wert)].concat());
    }
    t.extend(z32(0));
    t.extend(KLEIN);
    let mut d = vec![0xFF, 0xD8, 0xFF, 0xE1];
    d.extend(((t.len() + 8) as u16).to_be_bytes());
    d.extend(b"Exif\0\0");
    d.extend(t);
    d.extend(&FOTO[2..]);
    d
}

#[test]
fn vorschau_gefunden() {
    for le in [true, false] {
        let d = mit_exif(6, le);
        assert_eq!(dekoder::exif_vorschau(&d), Some(KLEIN));
        assert_eq!(dekoder::jpeg_ausrichtung(&d), 6);
        assert!(dekoder::jpeg_software(KLEIN).is_ok());
    }
    assert_eq!(dekoder::exif_vorschau(FOTO), None);
    assert_eq!(dekoder::exif_vorschau(&[]), None);
}

/// Jeder Anfang und jedes einzelne verdrehte Byte des Kopfs.
#[test]
fn beschaedigte_koepfe() {
    let d = mit_exif(1, true);
    for n in 0..120 {
        assert_eq!(dekoder::exif_vorschau(&d[..n]), None, "Anfang {n}");
    }
    for i in 2..80 {
        for w in [0u8, 1, 0x7F, 0xFF] {
            let mut k = d.clone();
            k[i] = w;
            if let Some(v) = dekoder::exif_vorschau(&k) {
                assert!(v.starts_with(&[0xFF, 0xD8]));
            }
            let _ = dekoder::jpeg_ausrichtung(&k);
        }
    }
}

/// Alle acht Lagen: wie beim ganzen Foto (Punkte 1..6 in 3 × 2).
#[test]
fn drehen_wie_exif() {
    let b = || Rgba { w: 3, h: 2, px: vec![1, 2, 3, 4, 5, 6], delay: 0 };
    let erwartet: [(u32, u32, [u32; 6]); 8] = [
        (3, 2, [1, 2, 3, 4, 5, 6]),
        (3, 2, [3, 2, 1, 6, 5, 4]),
        (3, 2, [6, 5, 4, 3, 2, 1]),
        (3, 2, [4, 5, 6, 1, 2, 3]),
        (2, 3, [1, 4, 2, 5, 3, 6]),
        (2, 3, [4, 1, 5, 2, 6, 3]),
        (2, 3, [6, 3, 5, 2, 4, 1]),
        (2, 3, [3, 6, 2, 5, 1, 4]),
    ];
    for (o, (w, h, px)) in (1u16..).zip(erwartet) {
        let g = dekoder::drehen(b(), o);
        assert_eq!((g.w, g.h, &g.px[..]), (w, h, &px[..]), "Ausrichtung {o}");
    }
}
