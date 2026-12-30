//! Grosse Bilder verkleinert dekodieren (Bildbetrachter, Handyfotos):
//! JPEG mit 1/2, 1/4, 1/8 in der IDCT, PNG zeilenweise; Datei stückweise.
//! Vergleich mit dem vollen Bild, gemittelt über Faktor×Faktor-Blöcke.

use kolibri::dekoder::{Fehler, Format, Gif, Rgba, Strom, dekodieren, verkleinert};
use std::path::Path;

fn datei(name: &str) -> Vec<u8> {
    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join(name)).unwrap()
}

/// Wie eine Datei über Funktion 70: krumme Stücke zu höchstens 997 Byte.
fn stueckweise(d: &[u8]) -> impl FnMut(u64, &mut [u8]) -> usize + '_ {
    move |ab, puf| {
        let ab = ab as usize;
        if ab >= d.len() {
            return 0;
        }
        let n = puf.len().min(997).min(d.len() - ab);
        puf[..n].copy_from_slice(&d[ab..ab + n]);
        n
    }
}

/// Mittelwert je f×f-Block (abgerundet, wie der PNG-Weg).
fn mitteln(b: &Rgba, f: u32) -> Vec<u32> {
    let (ow, oh) = (b.w.div_ceil(f), b.h.div_ceil(f));
    let mut aus = Vec::new();
    for oy in 0..oh {
        for ox in 0..ow {
            let mut s = [0u32; 5];
            for y in oy * f..((oy + 1) * f).min(b.h) {
                for x in ox * f..((ox + 1) * f).min(b.w) {
                    let c = b.px[(y * b.w + x) as usize];
                    s[0] += c >> 24;
                    s[1] += c >> 16 & 255;
                    s[2] += c >> 8 & 255;
                    s[3] += c & 255;
                    s[4] += 1;
                }
            }
            aus.push(s[0] / s[4] << 24 | s[1] / s[4] << 16 | s[2] / s[4] << 8 | s[3] / s[4]);
        }
    }
    aus
}

/// EXIF 6: 90° im Uhrzeigersinn.
fn drehen6(px: &[u32], w: u32, h: u32) -> Vec<u32> {
    let mut aus = vec![0; px.len()];
    for y in 0..h {
        for x in 0..w {
            aus[(x * h + (h - 1 - y)) as usize] = px[(y * w + x) as usize];
        }
    }
    aus
}

/// Mittlere Abweichung der RGB-Kanäle und Anteil der Werte, die um mehr
/// als `grenze` abweichen. Die verkleinerte IDCT ist ein Tiefpass: an
/// scharfen Kanten innerhalb eines Blocks weicht sie vom Mittelwert ab
/// (libjpeg ebenso), bei 4:2:0 und 1/8 bleibt je 16×16 Punkte eine
/// Farbe; daher kein Höchstwert, sondern Mittel und Anteil.
fn abweichung(a: &[u32], b: &[u32], grenze: i32) -> (f64, f64) {
    assert_eq!(a.len(), b.len());
    let (mut summe, mut drueber) = (0u64, 0usize);
    for (p, q) in a.iter().zip(b) {
        for s in [0, 8, 16] {
            let d = ((p >> s & 255) as i32 - (q >> s & 255) as i32).abs();
            summe += d as u64;
            drueber += usize::from(d > grenze);
        }
    }
    let n = (a.len() * 3) as f64;
    (summe as f64 / n, drueber as f64 / n)
}

#[test]
fn jpeg_verkleinert_und_gedreht() {
    let d = datei("tests/gross/foto.jpg");
    let voll = dekodieren(&d).unwrap().1.remove(0);
    assert_eq!((voll.w, voll.h), (1600, 1200), "libimg: Rohbild, ungedreht");
    for (max_px, f) in [(600_000, 2), (200_000, 4), (40_000, 8)] {
        let v = verkleinert(stueckweise(&d), max_px, 64 << 20).unwrap();
        assert_eq!((v.format, v.original, v.teiler), (Format::Jpeg, (1600, 1200), f), "Faktor bei {max_px}");
        // EXIF 6: hochkant
        let (ow, oh) = (1600 / f, 1200 / f);
        assert_eq!((v.bild.w, v.bild.h), (oh, ow), "1/{f} gedreht");
        let soll = drehen6(&mitteln(&voll, f), ow, oh);
        let (mittel, anteil) = abweichung(&v.bild.px, &soll, 24);
        eprintln!("JPEG 1/{f}: mittlere Abweichung {mittel:.2}, Anteil > 24: {anteil:.4}");
        assert!(mittel < 2.0 && anteil < 0.02, "1/{f}: {mittel:.2} / {anteil:.4}");
    }
}

#[test]
fn progressives_jpeg_verkleinert() {
    let d = datei("tests/gross/foto_prog.jpg");
    let voll = dekodieren(&d).unwrap().1.remove(0);
    for (max_px, f) in [(2_000_000, 1), (200_000, 4), (40_000, 8)] {
        let v = verkleinert(stueckweise(&d), max_px, 64 << 20).unwrap();
        assert_eq!(v.teiler, f);
        assert_eq!((v.bild.w, v.bild.h), (1600 / f, 1200 / f));
        let (mittel, anteil) = abweichung(&v.bild.px, &mitteln(&voll, f), 24);
        eprintln!("progressiv 1/{f}: mittlere Abweichung {mittel:.2}, Anteil > 24: {anteil:.4}");
        if f == 1 {
            assert_eq!(v.bild.px, voll.px, "Faktor 1: gleich wie das volle Bild");
        } else {
            assert!(mittel < 2.0 && anteil < 0.02, "1/{f}: {mittel:.2} / {anteil:.4}");
        }
    }
    // die kleinen progressiven Testbilder (Pillow-Referenz) über den Strom
    for name in ["jpg_prog_420", "jpg_prog_444", "jpg_prog_grau", "jpg_prog_gross"] {
        let d = datei(&format!("tests/bilder/{name}.jpg"));
        let v = verkleinert(stueckweise(&d), 1 << 30, 64 << 20).unwrap();
        assert_eq!(v.bild.px, dekodieren(&d).unwrap().1[0].px, "{name}");
    }
}

#[test]
fn png_zeilenweise() {
    let d = datei("tests/gross/bild.png");
    let voll = dekodieren(&d).unwrap().1.remove(0);
    let v = verkleinert(stueckweise(&d), 200_000, 64 << 20).unwrap();
    assert_eq!((v.format, v.original, v.teiler), (Format::Png, (1600, 1200), 4));
    assert_eq!(v.bild.px, mitteln(&voll, 4), "Mittelwert genau");
    // ungerader Faktor mit Rand: 37×23 → Faktor 3
    let d = datei("tests/bilder/png_rgba8.png");
    let voll = dekodieren(&d).unwrap().1.remove(0);
    let v = verkleinert(stueckweise(&d), 120, 64 << 20).unwrap();
    assert_eq!((v.teiler, v.bild.w, v.bild.h), (3, 13, 8));
    assert_eq!(v.bild.px, mitteln(&voll, 3));
    // Interlace (Adam7): nächster Bildpunkt
    let d = datei("tests/bilder/png_adam7.png");
    let voll = dekodieren(&d).unwrap().1.remove(0);
    let v = verkleinert(stueckweise(&d), 100, 64 << 20).unwrap();
    assert_eq!((v.teiler, v.bild.w, v.bild.h), (4, 10, 6));
    for y in 0..6 {
        for x in 0..10 {
            assert_eq!(v.bild.px[(y * 10 + x) as usize], voll.px[(y * 4 * 37 + x * 4) as usize], "({x}, {y})");
        }
    }
}

#[test]
fn speichergrenze_und_kaputte_dateien() {
    let d = datei("tests/gross/foto.jpg");
    // selbst 1/8 braucht mehr als 100 KB → abgelehnt statt Speicher voll
    assert_eq!(verkleinert(stueckweise(&d), 1 << 30, 100_000).unwrap_err(), Fehler::ZuGross);
    // abgeschnitten: Fehler, kein Absturz
    let _ = verkleinert(stueckweise(&d[..d.len() / 2]), 200_000, 64 << 20);
    let p = datei("tests/gross/bild.png");
    assert!(verkleinert(stueckweise(&p[..p.len() / 2]), 200_000, 64 << 20).is_err());
    assert_eq!(verkleinert(stueckweise(b"\0\0\0....."), 1000, 1 << 20).unwrap_err(), Fehler::NichtUnterstuetzt);
    assert_eq!(verkleinert(stueckweise(b"GIF89a......."), 1000, 1 << 20).unwrap_err(), Fehler::ZuGross);
    assert_eq!(verkleinert(stueckweise(b"BM"), 1000, 1 << 20).unwrap_err(), Fehler::Format);
    // IHDR mit falscher Länge (15 MB): abgelehnt, ohne sie anzulegen
    let mut kaputt = p.clone();
    kaputt[8..12].copy_from_slice(&0x00F0_0000u32.to_be_bytes());
    assert_eq!(verkleinert(stueckweise(&kaputt), 200_000, 64 << 20).unwrap_err(), Fehler::Format);
    assert!(dekodieren(&kaputt).is_err());
    // DC-Tabelle mit Klasse 17 (> 16 Bit): Format-Fehler statt Überlauf
    let mut kaputt = d.clone();
    let dht = (0..kaputt.len() - 4).find(|&i| kaputt[i] == 0xFF && kaputt[i + 1] == 0xC4 && kaputt[i + 4] >> 4 == 0).unwrap();
    let anzahl: usize = kaputt[dht + 5..dht + 21].iter().map(|&n| usize::from(n)).sum();
    kaputt[dht + 21..dht + 21 + anzahl].fill(17);
    assert_eq!(verkleinert(stueckweise(&kaputt), 200_000, 64 << 20).unwrap_err(), Fehler::Format);
}

/// Graubild (nur Helligkeit, keine Farbunterabtastung): verkleinerte IDCT
/// gegen libjpeg (Pillow `draft`, `tests/gross/grau_libjpeg_*.png`). 1/8
/// (nur DC) ist gleich; bei 1/2 und 1/4 rechnet libjpeg die verkleinerte
/// IDCT etwas anders, beide sind Tiefpässe derselben Frequenzen.
#[test]
fn graues_jpeg_wie_libjpeg() {
    let d = datei("tests/gross/grau.jpg");
    for (max_px, f) in [(600_000, 2), (200_000, 4), (40_000, 8)] {
        let v = verkleinert(stueckweise(&d), max_px, 64 << 20).unwrap();
        assert_eq!(v.teiler, f);
        let r = datei(&format!("tests/gross/grau_libjpeg_{f}.png"));
        let soll = dekodieren(&r).unwrap().1.remove(0);
        assert_eq!((v.bild.w, v.bild.h), (soll.w, soll.h));
        let (mittel, anteil) = abweichung(&v.bild.px, &soll.px, 2);
        eprintln!("grau 1/{f} gegen libjpeg: mittlere Abweichung {mittel:.3}, Anteil > 2: {anteil:.4}");
        if f == 8 {
            assert_eq!(v.bild.px, soll.px, "1/8 wie libjpeg");
        } else {
            assert!(mittel < 0.5 && anteil < 0.03, "1/{f}: {mittel:.3} / {anteil:.4}");
        }
    }
}

/// K356: BMP zeilenweise, je Faktor genau der Mittelwert des vollen Bilds –
/// jede Farbtiefe, von oben und von unten gespeichert, RLE.
#[test]
fn bmp_zeilenweise() {
    let mut anzahl = 0;
    for e in std::fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/bilder")).unwrap() {
        let name = e.unwrap().file_name().into_string().unwrap();
        if !name.ends_with(".bmp") {
            continue;
        }
        let d = datei(&format!("tests/bilder/{name}"));
        let voll = dekodieren(&d).unwrap().1.remove(0);
        for f in [2u32, 3, 5, 64] {
            let ziel = u64::from(voll.w.div_ceil(f)) * u64::from(voll.h.div_ceil(f));
            let v = verkleinert(stueckweise(&d), ziel, 64 << 20).unwrap();
            assert_eq!((v.format, v.original), (Format::Bmp, (voll.w, voll.h)), "{name}");
            assert_eq!(v.bild.px, mitteln(&voll, v.teiler), "{name} 1/{f}");
            anzahl += 1;
        }
    }
    assert!(anzahl >= 12, "{anzahl}");
    // 24 Bit von Hand, von oben gespeichert (negative Höhe)
    let (w, h) = (37u32, 23u32);
    let mut d = b"BM".to_vec();
    for v in [0u32, 0, 54, 40, w, (-(h as i32)) as u32, 1 | 24 << 16, 0, 0, 0, 0, 0, 0] {
        d.extend(v.to_le_bytes());
    }
    for y in 0..h {
        let mut z: Vec<u8> = (0..w).flat_map(|x| [(x * 6) as u8, (y * 11) as u8, (x * y) as u8]).collect();
        z.resize(z.len().next_multiple_of(4), 0);
        d.extend(z);
    }
    let voll = dekodieren(&d).unwrap().1.remove(0);
    assert_eq!(voll.px[37 + 2], 0xFF02_0B0C);
    for f in [2, 4, 7] {
        let v = verkleinert(stueckweise(&d), u64::from(w.div_ceil(f) * h.div_ceil(f)), 64 << 20).unwrap();
        assert_eq!((v.teiler, v.bild.px), (f, mitteln(&voll, f)));
    }
    // abgeschnitten: Fehler wie beim vollen Bild
    assert_eq!(verkleinert(stueckweise(&d[..900]), 200, 64 << 20).unwrap_err(), Fehler::Format);
}

/// GIF von Hand: jeder Code einzeln (9 Bit, Löschcode alle 250 Punkte).
fn gif_bild(aus: &mut Vec<u8>, (x, y, w, h): (u16, u16, u16, u16), schichten: bool, steuerung: Option<[u8; 4]>, idx: &[u8]) {
    if let Some(s) = steuerung {
        aus.extend([0x21, 0xF9, 4]);
        aus.extend(s);
        aus.push(0);
    }
    aus.push(0x2C);
    [x, y, w, h].iter().for_each(|v| aus.extend(v.to_le_bytes()));
    aus.extend([if schichten { 0x40 } else { 0 }, 8]);
    let (mut p, mut n, mut d) = (0u32, 0, Vec::new());
    let mut code = |c: u32, ende: bool| {
        p |= c << n;
        n += 9;
        while n >= 8 || ende && n > 0 {
            d.push(p as u8);
            p >>= 8;
            n = if n > 8 { n - 8 } else { 0 };
        }
    };
    for (i, &v) in idx.iter().enumerate() {
        if i % 250 == 0 {
            code(256, false);
        }
        code(u32::from(v), false);
    }
    code(257, true);
    for s in d.chunks(255) {
        aus.push(s.len() as u8);
        aus.extend(s);
    }
    aus.push(0);
}

fn gif_kopf(w: u16, h: u16) -> Vec<u8> {
    let mut d = b"GIF89a".to_vec();
    d.extend(w.to_le_bytes());
    d.extend(h.to_le_bytes());
    d.extend([0xF7, 0, 0]);
    (0..256u32).for_each(|i| d.extend([i as u8, (i * 7) as u8, (255 - i) as u8]));
    d
}

/// K356: GIF als Strom: deckende Bilder genau gemittelt, auch wenn das
/// Einzelbild nur einen Teil der Leinwand deckt; Schichten aus der mittleren
/// Zeile; Durchsichtiges behält, was darunter liegt.
#[test]
fn gif_zeilenweise() {
    let (w, h) = (61u16, 43u16);
    let muster = |w: u16, h: u16, k: u32| -> Vec<u8> { (0..u32::from(w) * u32::from(h)).map(|i| (i * 13 / 7 + k) as u8).collect() };
    let mut d = gif_kopf(w, h);
    gif_bild(&mut d, (0, 0, w, h), false, Some([0, 5, 0, 0]), &muster(w, h, 0));
    let grund = d.len();
    d.push(0x3B);
    let voll = dekodieren(&d).unwrap().1.remove(0);
    assert_eq!(voll.px[1], 0xFF01_07FE);
    for f in [2u32, 3, 8] {
        let v = verkleinert(stueckweise(&d), u64::from(voll.w.div_ceil(f) * voll.h.div_ceil(f)), 64 << 20).unwrap();
        assert_eq!((v.format, v.original, v.teiler), (Format::Gif, (61, 43), f));
        assert_eq!(v.bild.px, mitteln(&voll, f), "1/{f}");
    }
    // zweites Einzelbild: Ausschnitt an krummer Stelle, Farbe 9 durchsichtig
    d.truncate(grund);
    let mut klein = muster(20, 11, 90);
    klein[..100].fill(9);
    gif_bild(&mut d, (7, 5, 20, 11), false, Some([1, 6, 0, 9]), &klein);
    d.push(0x3B);
    let zwei = dekodieren(&d).unwrap().1;
    let mut g = Gif::neu(Strom::datei(stueckweise(&d)), 31 * 22, 64 << 20).unwrap();
    let mut bild = g.leinwand();
    assert!(g.naechstes().unwrap());
    g.zeichnen(&mut bild).unwrap();
    assert_eq!((g.teiler, bild.delay), (2, 5));
    assert_eq!(bild.px, mitteln(&zwei[0], 2));
    assert!(g.naechstes().unwrap());
    g.zeichnen(&mut bild).unwrap();
    assert_eq!(bild.delay, 6);
    // wo nichts Durchsichtiges und kein Rand im Block liegt, genau der
    // Mittelwert; daneben das erste Einzelbild
    let soll = mitteln(&zwei[1], 2);
    for (x, y) in [(4, 5), (12, 7), (20, 5), (2, 2), (30, 21), (10, 1)] {
        assert_eq!(bild.px[y * 31 + x], soll[y * 31 + x], "{x},{y}");
    }
    // dieselben Bilder in Schichten: Zeile 1 von je 2, 4, 8 …
    let mut d = gif_kopf(w, h);
    let m = muster(w, h, 3);
    let reihen = (0..43).step_by(8).chain((4..43).step_by(8)).chain((2..43).step_by(4)).chain((1..43).step_by(2));
    gif_bild(&mut d, (0, 0, w, h), true, None, &reihen.flat_map(|y| m[y * 61..][..61].to_vec()).collect::<Vec<_>>());
    d.push(0x3B);
    let voll = dekodieren(&d).unwrap().1.remove(0);
    assert_eq!(voll.px[61], 0xFF00_0000 | u32::from(m[61]) << 16 | u32::from((u32::from(m[61]) * 7) as u8) << 8 | u32::from(255 - m[61]));
    let v = verkleinert(stueckweise(&d), 21 * 15, 64 << 20).unwrap();
    assert_eq!(v.teiler, 3);
    for y in 0..14 {
        let zeile = Rgba { w: 61, h: 1, px: voll.px[(y * 3 + 1) * 61..][..61].to_vec(), delay: 0 };
        assert_eq!(v.bild.px[y * 21..][..21], mitteln(&zeile, 3), "Schichten, Zeile {y}");
    }
}

/// K358: Ein GIF Bild für Bild: jedes wie beim Dekodieren am Stück, mit
/// allen Arten von Entsorgung, auch beim zweiten Durchlauf.
#[test]
fn gif_bild_fuer_bild() {
    let (w, h) = (61u16, 43u16);
    let mut d = gif_kopf(w, h);
    let mut zufall = 7u32;
    for k in 0..14u8 {
        let (x, y) = (u16::from(k) * 3, u16::from(k) * 2);
        let (b, h) = if k == 0 { (61, 43) } else { (61 - x, 17) };
        let idx: Vec<u8> = (0..b * h)
            .map(|_| {
                zufall = zufall.wrapping_mul(1_103_515_245).wrapping_add(12345);
                (zufall >> 20) as u8 & 7
            })
            .collect();
        gif_bild(&mut d, (x, y, b, h), k % 5 == 4, Some([(k % 4) << 2 | 1, k, 0, 3]), &idx);
    }
    d.push(0x3B);
    let alle = dekodieren(&d).unwrap().1;
    assert_eq!(alle.len(), 14);
    assert!(alle.windows(2).all(|p| p[0].px != p[1].px));
    // Was sich ändert, liegt im gemeldeten Teil, und der ist nicht immer alles
    let zeichnen = |g: &mut Gif, bild: &mut Rgba| {
        let davor = bild.px.clone();
        let [x0, y0, x1, y1] = g.zeichnen(bild).unwrap();
        assert!(x1 <= bild.w && y1 <= bild.h);
        for (i, _) in davor.iter().zip(&bild.px).enumerate().filter(|(_, (a, b))| a != b) {
            let (x, y) = (i as u32 % bild.w, i as u32 / bild.w);
            assert!((x0..x1).contains(&x) && (y0..y1).contains(&y), "{x},{y} neben {x0},{y0}..{x1},{y1}");
        }
        (x1 - x0) * (y1 - y0) < bild.w * bild.h
    };
    let mut g = Gif::neu(Strom::datei(stueckweise(&d)), u64::MAX, 64 << 20).unwrap();
    assert_eq!((g.masse, g.teiler), ((61, 43), 1));
    let mut bild = g.leinwand();
    for lauf in 0..3 {
        for (i, soll) in alle.iter().enumerate() {
            assert!(g.naechstes().unwrap(), "Lauf {lauf}, Bild {i}");
            assert_eq!(zeichnen(&mut g, &mut bild), i > 0, "Lauf {lauf}, Bild {i}");
            assert!(bild == *soll, "Lauf {lauf}, Bild {i}");
        }
        // das letzte bleibt stehen
        assert!(!g.naechstes().unwrap());
        assert!(bild == alle[13]);
        g.von_vorn().unwrap();
    }
    // verkleinert: erstes Bild (deckend bis auf Farbe 3), dann Teile davon
    let mut g = Gif::neu(Strom::datei(stueckweise(&d)), 21 * 15, 64 << 20).unwrap();
    let mut bild = g.leinwand();
    assert_eq!((g.teiler, bild.w, bild.h), (3, 21, 15));
    let mut zahl = 0;
    while g.naechstes().unwrap() {
        zeichnen(&mut g, &mut bild);
        zahl += 1;
    }
    assert_eq!(zahl, 14);
}

/// K356: Ein progressives JPEG um 1/8 braucht nur noch den ersten
/// Koeffizienten je Block; darüber hinaus wird gemittelt (1/16, 1/32).
#[test]
fn jpeg_sehr_klein() {
    for name in ["tests/gross/foto.jpg", "tests/gross/foto_prog.jpg"] {
        let d = datei(name);
        let achtel = verkleinert(stueckweise(&d), 30_000, 64 << 20).unwrap();
        assert_eq!(achtel.teiler, 8, "{name}");
        // (gedreht liegt der angeschnittene Block bei 1/32 am anderen Rand)
        for f in [16u32, 32].into_iter().take(if name.contains("prog") { 2 } else { 1 }) {
            let (w, h) = achtel.original;
            let v = verkleinert(stueckweise(&d), u64::from(w.div_ceil(f) * h.div_ceil(f)), 64 << 20).unwrap();
            assert_eq!((v.teiler, v.bild.px == mitteln(&achtel.bild, f / 8)), (f, true), "{name} 1/{f}");
        }
    }
}
