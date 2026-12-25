//! Guition-Hänger (PPA blieb beim Laden von Seiten stehen): Die CPU
//! skaliert und dreht den Desktop selbst ([`drehen_skaliert`]). Bei ×2 muss
//! das Ergebnis genau dem bewährten Weg des Waveshare (S3,
//! [`drehen_verdoppelt`]) gleichen; bei ×1,25 (Guition) landet jeder
//! Panelpunkt der Bildfläche bei der richtigen Stelle der Quelle (zwischen
//! den Nachbarn gemischt), die Ränder bleiben.
use pudding_core::present::{Layout, drehen_skaliert, drehen_verdoppelt};

const LEER: u16 = 0xDEAD;

fn quelle(w: usize, h: usize) -> Vec<u16> {
    (0..w * h).map(|i| ((i % w) as u16).wrapping_mul(31) ^ ((i / w) as u16).wrapping_mul(977) ^ 0x1234).collect()
}

fn alle_streifen(l: &Layout, src: &[u16], fb: &mut [u16]) {
    for k in 0..l.strips() {
        let (y0, y1) = l.strip(k);
        // SAFETY: fb hat panel_w × panel_h Pixel; Streifen innerhalb des Bildes.
        unsafe { drehen_skaliert(&src[y0 * l.w..y1 * l.w], y1 - y0, (0, l.w), fb.as_mut_ptr(), y0, l, true) };
    }
}

#[test]
fn wie_drehen_verdoppelt_bei_faktor_2() {
    for flip in [false, true] {
        let l = Layout::new(640, 360, 720, 1280, flip);
        assert_eq!(l.scale16, 32);
        let src = quelle(640, 360);
        let mut alt = vec![LEER; 720 * 1280];
        let mut neu = vec![LEER; 720 * 1280];
        for k in 0..l.strips() {
            let (y0, y1) = l.strip(k);
            // SAFETY: wie oben; alt ist 4-Byte-ausgerichtet genug (u16-Vec,
            // gerade Spalten → drehen_verdoppelt schreibt u32 an gerade Stellen).
            unsafe { drehen_verdoppelt(&src[y0 * 640..y1 * 640], 640, y1 - y0, (0, 640), alt.as_mut_ptr(), y0, 720, flip) };
        }
        alle_streifen(&l, &src, &mut neu);
        assert!(alt == neu, "×2, flip {flip}: anders als drehen_verdoppelt");
    }
}

#[test]
fn guition_faktor_1_25_mit_raendern() {
    for flip in [false, true] {
        let l = Layout::new(640, 360, 480, 800, flip);
        assert_eq!(l.scale16, 20, "×1,25");
        let (bb, bh) = (l.scaled(640), l.scaled(360));
        let (lang, kurz) = (l.margin_long(), l.margin_short());
        assert_eq!((bb, bh, lang, kurz), (800, 450, 0, 15));
        let src = quelle(640, 360);
        let mut fb = vec![LEER; 480 * 800];
        alle_streifen(&l, &src, &mut fb);
        for zeile in 0..800 {
            for spalte in 0..480 {
                let p = fb[zeile * 480 + spalte];
                let in_bild = spalte >= kurz && spalte < kurz + bh && zeile >= lang && zeile < lang + bb;
                if !in_bild {
                    assert_eq!(p, LEER, "Rand beschrieben bei ({spalte}, {zeile}), flip {flip}");
                    continue;
                }
                // zurück nach quer: 90°: (X, Y) → (kurz + Y, lang + B − 1 − X)
                let (xs, ys) = if flip { (zeile - lang, kurz + bh - 1 - spalte) } else { (lang + bb - 1 - zeile, spalte - kurz) };
                // Lage in der Vierergruppe: 0; 0,75; 1,5; 2,25; 3
                let lage = |d: usize| (d / 5 * 4 + d % 5 * 3 / 4, d % 5 * 3 % 4);
                let ((x, fx), (y, fy)) = (lage(xs), lage(ys));
                let kanal = |p: u16| [p >> 11, p >> 5 & 63, p & 31].map(i32::from);
                let q = |dx: usize, dy: usize| kanal(src[(y + dy).min(359) * 640 + (x + dx).min(639)]);
                let ist = kanal(p);
                for k in 0..3 {
                    let (fx, fy) = (fx as i32, fy as i32);
                    let s = q(0, 0)[k] * (4 - fx) * (4 - fy) + q(1, 0)[k] * fx * (4 - fy) + q(0, 1)[k] * (4 - fx) * fy + q(1, 1)[k] * fx * fy;
                    // gerundet, höchstens zwei Stufen daneben
                    assert!((ist[k] * 16 - s).abs() <= 32, "Pixel ({spalte}, {zeile}) flip {flip}, Kanal {k}: {} statt {}/16", ist[k], s);
                }
            }
        }
    }
}

/// Eine einfarbige Fläche bleibt genau so, und jede Farbe kommt durch.
#[test]
fn guition_flaechen_bleiben() {
    let l = Layout::new(640, 360, 480, 800, false);
    for farbe in (0..=u16::MAX).step_by(257) {
        let src = vec![farbe; 640 * 8];
        let mut fb = vec![LEER; 480 * 800];
        // SAFETY: fb hat panel_w × panel_h Pixel.
        unsafe { drehen_skaliert(&src, 8, (0, 640), fb.as_mut_ptr(), 16, &l, true) };
        let n = fb.iter().filter(|&&p| p == farbe).count();
        assert!(n >= 800 * 10 && fb.iter().all(|&p| p == farbe || p == LEER), "{farbe:04x}: {n}");
    }
}

/// Z95: Nur die geänderten Spalten ausgeben ergibt dasselbe Bild wie alles –
/// für beide Geräte, gedreht oder nicht, geglättet oder nicht.
#[test]
fn nur_geaenderte_spalten() {
    use pudding_core::present::Geaendert;
    let punkt = |i: usize| (i as u32).wrapping_mul(2_654_435_761).rotate_right(13) as u16;
    let alt: Vec<u16> = (0..640 * 360).map(punkt).collect();
    // zwei Stellen: ein Knopf oben links, die Uhr unten rechts
    let stellen = [(37i32, 50i32, 98i32, 83i32), (590, 330, 640, 360)];
    let mut neu = alt.clone();
    let mut g = Geaendert::nichts();
    assert_eq!(g.in_zeilen(0, 360, 640), None);
    for (x0, y0, x1, y1) in stellen {
        g.dazu(x0, y0, x1, y1);
        for y in y0..y1 {
            for x in x0..x1 {
                neu[(y * 640 + x) as usize] ^= 0x5AA5;
            }
        }
    }
    g.dazu(700, 0, 20, 10);
    g.dazu(-50, -20, 0, 400);
    assert_eq!((g.in_zeilen(0, 8, 640), g.in_zeilen(48, 56, 640), g.in_zeilen(352, 360, 640)), (None, Some((36, 100)), Some((588, 640))));
    assert_eq!(g.vereint(&Geaendert::nichts()), g);
    assert_eq!((Geaendert::nichts().flaeche(640), Geaendert::alles().flaeche(640)), (0, 640 * 360));
    assert_eq!(g.flaeche(640), 61 * 40 + 50 * 32);
    for (pw, ph) in [(720usize, 1280usize), (480, 800)] {
        for (flip, glatt) in [(false, true), (true, true), (false, false), (true, false)] {
            let l = Layout::new(640, 360, pw, ph, flip);
            let ausgeben = |fb: &mut Vec<u32>, q: &[u16], g: Option<&Geaendert>| {
                for k in 0..l.strips() {
                    let (y0, y1) = l.strip(k);
                    let Some(s) = g.map_or(Some((0, 640)), |g| g.in_zeilen(y0, y1, 640)) else { continue };
                    let q = &q[y0 * 640..y1 * 640];
                    // SAFETY: fb hat pw × ph Pixel, u32-ausgerichtet.
                    unsafe {
                        if pw == 720 {
                            drehen_verdoppelt(q, 640, y1 - y0, s, fb.as_mut_ptr().cast(), y0, pw, flip);
                        } else {
                            drehen_skaliert(q, y1 - y0, s, fb.as_mut_ptr().cast(), y0, &l, glatt);
                        }
                    }
                }
            };
            let (mut teil, mut ganz) = (vec![0u32; pw * ph / 2], vec![0u32; pw * ph / 2]);
            ausgeben(&mut teil, &alt, None);
            ausgeben(&mut ganz, &neu, None);
            assert!(teil != ganz);
            ausgeben(&mut teil, &neu, Some(&g));
            assert!(teil == ganz, "{pw}×{ph}, gedreht {flip}, glatt {glatt}");
        }
    }
}

/// Z98: Verdoppeln mit geglätteten Schrägen (Waveshare).
#[test]
fn glatt_verdoppelt() {
    use pudding_core::present::{Geaendert, drehen_verdoppelt_glatt};
    let (w, h, pw) = (640usize, 360usize, 720usize);
    // helle Fläche mit leichtem Raster, dunkler Kreis, gerader Balken
    let bild = |mx: i32| -> Vec<u16> {
        (0..w * h)
            .map(|i| {
                let (x, y) = ((i % w) as i32, (i / w) as i32);
                let kreis = (x - mx).pow(2) + (y - 120).pow(2) < 70 * 70;
                let balken = (400..520).contains(&x) && (200..260).contains(&y);
                if kreis || balken { 0x1083 } else { 0xDEFB ^ ((x + y) as u16 & 1) }
            })
            .collect()
    };
    let ausgeben = |b: &[u16], fb: &mut Vec<u32>, glatt: bool, flip: bool, g: Option<&Geaendert>| {
        for y0 in (0..h).step_by(8) {
            let Some(s) = g.map_or(Some((0, w)), |g| g.in_zeilen(y0, y0 + 8, w)) else { continue };
            // SAFETY: fb hat 720 × 1280 Pixel, u32-ausgerichtet.
            unsafe {
                if glatt {
                    drehen_verdoppelt_glatt(b, w, 8, s, fb.as_mut_ptr().cast(), y0, pw, flip);
                } else {
                    drehen_verdoppelt(&b[y0 * w..(y0 + 8) * w], w, 8, s, fb.as_mut_ptr().cast(), y0, pw, flip);
                }
            }
        }
    };
    // Panelpunkt zum Bildpunkt (X, Y) des quer liegenden, doppelt grossen Bilds
    let punkt = |fb: &[u32], x: usize, y: usize, flip: bool| {
        let (px, py) = if flip { (pw - 1 - y, x) } else { (y, 2 * w - 1 - x) };
        (fb[(py * pw + px) / 2] >> (16 * ((py * pw + px) & 1))) as u16
    };
    let b = bild(150);
    for flip in [false, true] {
        let (mut hart, mut glatt) = (vec![0u32; pw * 2 * w / 2], vec![0u32; pw * 2 * w / 2]);
        ausgeben(&b, &mut hart, false, flip, None);
        ausgeben(&b, &mut glatt, true, flip, None);
        let mut gemischt = 0;
        for y in 0..2 * h {
            for x in 0..2 * w {
                let (a, g) = (punkt(&hart, x, y, flip), punkt(&glatt, x, y, flip));
                if a != g {
                    gemischt += 1;
                    let (qx, qy) = (x as i32 / 2, y as i32 / 2);
                    let r2 = (qx - 150).pow(2) + (qy - 120).pow(2);
                    let am_kreis = (67 * 67..73 * 73).contains(&r2);
                    let ecke = [(400, 200), (519, 200), (400, 259), (519, 259)].iter().any(|e| (qx - e.0).abs() <= 1 && (qy - e.1).abs() <= 1);
                    assert!(am_kreis || ecke, "nur schräge Kanten: ({x}, {y})");
                    assert!(g & 0x07E0 > 0x1083 & 0x07E0 && g & 0x07E0 < 0xDEFB & 0x07E0, "Mischton bei ({x}, {y}): {g:04X}");
                }
            }
        }
        assert!((150..2000).contains(&gemischt), "geglättet: {gemischt} Punkte");
        // nur das Geänderte ausgeben: dasselbe wie alles – der Rand wirkt einen
        // Punkt weiter
        let neu = bild(158);
        let mut g = Geaendert::nichts();
        g.dazu(79, 49, 230, 192);
        let mut ganz = vec![0u32; pw * 2 * w / 2];
        ausgeben(&neu, &mut ganz, true, flip, None);
        ausgeben(&neu, &mut glatt, true, flip, Some(&g));
        assert!(ganz == glatt, "flip {flip}: Teilausgabe anders");
    }
    // nicht gedreht und gedreht zeigen dasselbe Bild
    let (mut a, mut c) = (vec![0u32; pw * 2 * w / 2], vec![0u32; pw * 2 * w / 2]);
    ausgeben(&b, &mut a, true, false, None);
    ausgeben(&b, &mut c, true, true, None);
    assert!((0..2 * h).step_by(3).all(|y| (0..2 * w).all(|x| punkt(&a, x, y, false) == punkt(&c, x, y, true))));
}
