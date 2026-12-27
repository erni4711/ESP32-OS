//! H4: Zeichnen in Gerätepunkten. In jedem Massstab gilt für jede
//! Zeichenfunktion: nichts ausserhalb von Beschnitt und gemeldeter Fläche,
//! kein Absturz am Rand; gerade Kästen liegen lückenlos auf dem Raster.
use kern::KernAlloc;
use kern::grafik::{Clip, Ecken, Puffer, Zeichner, zu565};
use kern::mass::Mass;

#[test]
fn geraeteansicht_nutzt_die_tatsaechliche_zeilenbreite() {
    let mut p = Puffer::im_mass(3, 2, 0, Mass::FUENF_VIERTEL);
    assert_eq!((p.gw(), p.gh()), (3, 2));
    let mut z = Zeichner::neu(&mut p);
    z.fuellen565(0, 0, 3, 1, 0x1234);
    z.fuellen565(0, 1, 3, 1, 0x5678);
    assert_eq!(p.px, [0x1234, 0x1234, 0x1234, 0x5678, 0x5678, 0x5678]);
}

#[global_allocator]
static A: KernAlloc = KernAlloc;

const MASSE: [Mass; 3] = [Mass::EINS, Mass::FUENF_VIERTEL, Mass::ZWEI];
const GRUND: u32 = 0x20_4060;

fn zufall(s: &mut u32, von: i32, bis: i32) -> i32 {
    *s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    von + ((*s >> 8) % (bis - von) as u32) as i32
}

#[test]
fn nichts_ausserhalb_und_alles_gemeldet() {
    let mut s = 7u32;
    let bild24 = vec![200u8; 60 * 60 * 3];
    let alpha = vec![0x80FF_8040u32; 60 * 60];
    let reihe = vec![0x1234u16; 60];
    let maske = vec![0xA5u8; 30 * 60];
    let bytes = vec![0x90u8; 60 * 60 * 4];
    for runde in 0..6000 {
        let m = MASSE[runde % 3];
        let (w, h) = (zufall(&mut s, 1, 50) as usize, zufall(&mut s, 1, 50) as usize);
        let mut p = Puffer::im_mass(w, h, GRUND, m);
        assert_eq!(p.px.len(), p.gw() * p.gh());
        let vorher = p.px.clone();
        let gw = p.gw();
        let mut z = Zeichner::neu(&mut p);
        (z.ox, z.oy) = (zufall(&mut s, -9, 20), zufall(&mut s, -9, 20));
        let c = Clip { x0: zufall(&mut s, 0, 30), y0: zufall(&mut s, 0, 30), x1: zufall(&mut s, 0, 50), y1: zufall(&mut s, 0, 50) };
        z.clip = z.clip.schnitt(c);
        let clip = z.clip;
        let (x, y) = (zufall(&mut s, -30, 50), zufall(&mut s, -30, 50));
        let (b, l) = (zufall(&mut s, 0, 60), zufall(&mut s, 0, 60));
        let r = zufall(&mut s, 0, 20);
        let art = runde / 3 % 23;
        match art {
            0 => z.pixel(x, y, 0xFF0000),
            1 => z.rechteck(x, y, b, l, 0xFF0000),
            2 => z.rechteck(x, y, b, l, 0x80FF_0000),
            3 => z.linie(x, y, x + b, y - l, 0xFF0000),
            4 => z.linie(x, y, x + b, y, 0x0100_0000),
            5 => z.bild(&bild24, b, l, x, y, 24, &[], 0),
            6 => z.bild(&bild24, b.min(30), l, x, y, 16, &[], 0),
            7 => z.deckung(x, y, b, l, &maske, 0xFFFF),
            8 => z.schleier(x, y, b, l, 0xFFFFFF, 9),
            9 => z.rund(x, y, b, l, Ecken::rund(r), 0xFF0000),
            10 => z.rund_rand(x, y, b, l, Ecken::rund(r), 0xFF0000, 0x00FF00),
            11 => z.zeile565(x, y, &reihe),
            12 => z.zeile_mischen(x, y, &reihe, 13),
            13 => z.bild_alpha(&alpha, b.max(1), l, x, y),
            14 => z.strich((x * 10, y * 10), (x * 10 + b, y * 10 + 7 * l), 1 + r * 3, 0xFF0000),
            15 => z.bogen((x as f32, y as f32), r as f32, 3.0, (0.1, 0.7), 0xFF0000, 256),
            16 => z.schatten(x, y, b, l, r, 1 + r / 2, 2, 20),
            17 => z.blit32((x, y, b, l), (0, 0, 60, 60), &bytes, 240, r % 2 == 0),
            18 => z.form(x, y, (b, l), 0xFF0000, &|i, j| (i + j) % 3 == 0),
            19 => z.haarlinie(x, y, b, 1, 0xFF0000),
            20 => z.kasten(x, y, b, l, 1 + r / 8, 0xFF0000, (r % 2 == 0).then_some(0x00FF00)),
            21 => z.haarschleier(x, y, 1 + r / 8, l, 0xFF0000, 9),
            _ => z.bild_rund(x, y, 20, &[0x1234; 400], r.min(9)),
        }
        let gemeldet = z.beruehrt.schnitt(clip);
        let g = m.clip(gemeldet);
        for (i, (a, n)) in vorher.iter().zip(&p.px).enumerate() {
            if a != n {
                let (gx, gy) = ((i % gw) as i32, (i / gw) as i32);
                assert!(gx >= g.x0 && gx < g.x1 && gy >= g.y0 && gy < g.y1, "Funktion {art}, {m:?}: ({gx}, {gy}) nicht in {g:?}");
            }
        }
    }
}

/// Bilder in logischen Punkten (C-Programme, alte Symbole): bei Massstab 2
/// genau verdoppelt, bei 5/4 nach Fläche gewichtet und ohne Naht zwischen
/// Bildern, die aneinander liegen.
#[test]
fn logische_bilder_sauber_vergroessert() {
    use kern::grafik::von565;
    let mut s = 3u32;
    let (b, h) = (23, 17);
    let daten: Vec<u8> = (0..b * h * 3).map(|_| zufall(&mut s, 0, 256) as u8).collect();
    let farbe = |x: i32, y: i32| {
        let q = &daten[((y * b + x) * 3) as usize..];
        zu565(u32::from(q[2]) << 16 | u32::from(q[1]) << 8 | u32::from(q[0]))
    };
    let malen = |m: Mass, x: i32, y: i32| {
        let mut p = Puffer::im_mass(40, 40, GRUND, m);
        Zeichner::neu(&mut p).bild(&daten, b, h, x, y, 24, &[], 0);
        p
    };
    let p = malen(Mass::ZWEI, 5, 6);
    for y in 0..80 {
        for x in 0..80 {
            let (l, o) = (x / 2 - 5, y / 2 - 6);
            let soll = if (0..b).contains(&l) && (0..h).contains(&o) { farbe(l, o) } else { zu565(GRUND) };
            assert_eq!(p.px[(y * 80 + x) as usize], soll, "({x}, {y})");
        }
    }
    let m = Mass::FUENF_VIERTEL;
    for (x0, y0) in [(4, 8), (5, 6), (7, 3)] {
        let p = malen(m, x0, y0);
        for gy in 0..p.gh() as i32 {
            for gx in 0..p.gw() as i32 {
                let ist = von565(p.px[gy as usize * p.gw() + gx as usize]);
                let innen = gx >= m.kante(x0) && gx < m.kante(x0 + b) && gy >= m.kante(y0) && gy < m.kante(y0 + h);
                if !innen {
                    assert_eq!(ist, von565(zu565(GRUND)), "daneben ({gx}, {gy})");
                    continue;
                }
                // Mittel der logischen Punkte unter dem Gerätepunkt (4 von 5
                // Einheiten breit), am Rand nur die des Bilds
                let (mut summe, mut n) = ([0i32; 3], 0);
                for v in 4 * gy..4 * gy + 4 {
                    for u in 4 * gx..4 * gx + 4 {
                        let c = von565(farbe((u.div_euclid(5) - x0).clamp(0, b - 1), (v.div_euclid(5) - y0).clamp(0, h - 1)));
                        (0..3).for_each(|k| summe[k] += (c >> (16 - 8 * k) & 255) as i32);
                        n += 1;
                    }
                }
                for (k, s) in summe.iter().enumerate() {
                    let d = (s / n - (ist >> (16 - 8 * k) & 255) as i32).abs();
                    assert!(d <= 9, "({gx}, {gy}) Kanal {k}: {d}");
                }
            }
        }
        // in zwei Teilen nebeneinander: nirgends Grund dazwischen
        let mut p = Puffer::im_mass(40, 40, 0x00FF00, m);
        let mut z = Zeichner::neu(&mut p);
        let weiss = [255u8; 60 * 3];
        for i in 0..9 {
            z.bild(&weiss, 3, 20, 2 + 3 * i, y0, 24, &[], 0);
        }
        let zeile = &p.px[m.kante(y0 + 9) as usize * p.gw()..][m.kante(2) as usize..m.kante(29) as usize];
        assert!(zeile.iter().all(|&c| c == 0xFFFF), "Naht: {zeile:04X?}");
    }
}

/// Einfache Linien und Rahmen sind an jeder Stelle gleich dick.
#[test]
fn linien_ueberall_gleich_dick() {
    for (m, dick) in [(Mass::EINS, 1), (Mass::FUENF_VIERTEL, 1), (Mass::ZWEI, 2)] {
        for x in 0..12 {
            let mut p = Puffer::im_mass(60, 60, 0, m);
            let mut z = Zeichner::neu(&mut p);
            z.haarlinie(x, 0, 1, 20, 0xFFFFFF);
            z.kasten(x, 25, 30, 20, 1, 0xFFFFFF, None);
            let an = |y: i32| p.px[y as usize * p.gw()..][..p.gw()].iter().filter(|&&c| c == 0xFFFF).count();
            assert_eq!((an(m.kante(5)), an(m.kante(35))), (dick, 2 * dick), "{m:?} bei {x}");
        }
    }
}

/// Trennlinien mit Deckung (Listen, Raster): gleich dick, gleich kräftig und
/// nie ausserhalb ihres Kastens; Flächen aus Reihen bleiben ohne Lücke.
#[test]
fn trennlinien_gleich_dick_flaechen_ohne_luecke() {
    for (m, dick) in [(Mass::EINS, [1, 2]), (Mass::FUENF_VIERTEL, [1, 2]), (Mass::ZWEI, [2, 4])] {
        for y in 0..20 {
            for b in [1, 2] {
                let mut p = Puffer::im_mass(20, 40, 0, m);
                let mut z = Zeichner::neu(&mut p);
                z.oy = y % 3;
                z.haarschleier(2, y, 10, b, 0xFFFFFF, 6);
                let spalte: Vec<u16> = (0..p.gh()).map(|g| p.px[g * p.gw() + m.kante(6) as usize]).collect();
                let an: Vec<usize> = (0..p.gh()).filter(|&g| spalte[g] != 0).collect();
                assert_eq!(an.len(), dick[b as usize - 1], "{m:?} bei {y}");
                assert!(an.iter().all(|&g| spalte[g] == spalte[an[0]]));
                let y = y + y % 3;
                assert!(an[0] as i32 >= m.kante(y) && (an[an.len() - 1] as i32) < m.kante(y + b));
            }
        }
        let mut p = Puffer::im_mass(20, 40, 0, m);
        let mut z = Zeichner::neu(&mut p);
        (0..40).for_each(|y| z.schleier(0, y, 20, 1, 0xFFFFFF, 6));
        assert!(p.px.iter().all(|&c| c == p.px[0] && c != 0));
    }
}


#[test]
fn kaesten_sitzen_auf_dem_raster() {
    // Schachbrett aus 7 × 5 Punkten: im Gerät dieselben Farben an den Kanten
    for m in MASSE {
        let mut p = Puffer::im_mass(70, 50, 0, m);
        let mut z = Zeichner::neu(&mut p);
        for j in 0..10 {
            for i in 0..10 {
                z.rechteck(i * 7, j * 5, 7, 5, if (i + j) % 2 == 0 { 0xFF0000 } else { 0x0000FF });
            }
        }
        let gw = p.gw();
        for (k, &c) in p.px.iter().enumerate() {
            let (x, y) = (m.logisch((k % gw) as i32), m.logisch((k / gw) as i32));
            assert_eq!(c, zu565(if (x / 7 + y / 5) % 2 == 0 { 0xFF0000 } else { 0x0000FF }));
        }
        let z = Zeichner::neu(&mut p);
        assert_eq!((z.lesen(0, 0), z.lesen(7, 0)), (0xFF0000, 0x0000FF));
    }
}

#[test]
fn rundung_ist_im_geraet_feiner() {
    // Der Rand eines Kreises hat bei Massstab 2 mehr Zwischenstufen als ein
    // verdoppeltes Bild: Nachbarpunkte einer Zweiergruppe unterscheiden sich
    let mut p = Puffer::im_mass(40, 40, 0, Mass::ZWEI);
    Zeichner::neu(&mut p).rund(2, 2, 36, 36, Ecken::rund(18), 0xFFFFFF);
    let anders = (0..40 * 40).filter(|i| {
        let (x, y) = (2 * (i % 40), 2 * (i / 40));
        let q = p.px[y * 80 + x];
        [p.px[y * 80 + x + 1], p.px[(y + 1) * 80 + x], p.px[(y + 1) * 80 + x + 1]].iter().any(|&o| o != q)
    });
    assert!(anders.count() > 60);
}

#[test]
fn compositor_kopiert_geraetepunkte() {
    for m in MASSE {
        let mut q = Puffer::im_mass(20, 10, 0, m);
        for (i, p) in q.px.iter_mut().enumerate() {
            *p = i as u16;
        }

        let mut ziel = Puffer::im_mass(60, 40, 0xFFFFFF, m);
        Zeichner::neu(&mut ziel).puffer(&q, 7, 9);
        let (x, y, gw) = (m.kante(7) as usize, m.kante(9) as usize, ziel.gw());
        for j in 0..q.gh() {
            assert_eq!(ziel.px[(y + j) * gw + x..][..q.gw()], q.px[j * q.gw()..][..q.gw()]);
        }
    }
}

#[test]
fn compositor_verwendet_mass_des_zielpuffers() {
    use kern::fenster::{Fenster, Welt};

    let m = Mass::FUENF_VIERTEL;
    let mut welt = Welt::neu(11, 10);
    welt.faden_neu(1, 1, "test");
    let slot = welt.slot_von(1).unwrap();
    let mut fenster = Fenster::neu(0, 0, 11, 10, 0xff0000);
    assert_eq!(fenster.bild().mass, Mass::EINS);
    fenster.buf = kern::fenster::bild_aus(Puffer::im_mass(11, 10, 0xff0000, m));
    Zeichner::neu(&mut fenster.bild()).rechteck(0, 4, 11, 6, 0x0000ff);
    welt.slots[slot].as_mut().unwrap().fenster = Some(fenster);
    welt.stapel.push(slot);

    let mut voll = Puffer::im_mass(11, 10, 0, m);
    let mut streifen = Puffer::im_mass(11, 6, 0, m);
    welt.komponieren(&mut voll);
    welt.komponieren_streifen(&mut streifen, 4);
    assert_eq!(voll.px.len(), 13 * 12);
    let ab = m.kante(4) as usize * voll.gw();
    assert!(voll.px[..ab].iter().all(|&p| p == zu565(0xff0000)));
    assert!(streifen.px.iter().all(|&p| p == zu565(0x0000ff)));
    assert!(streifen.px == voll.px[ab..]);
}

/// Glas in Gerätepunkten: gleiche Farben wie bei Massstab 1 (im Mittel je
/// logischem Punkt), aber mit feinem Rand; auch mit Ursprung und Lage.
#[test]
fn glas_sieht_in_jedem_massstab_gleich_aus() {
    use kern::glas::{Kulisse, Material, flaeche, innen};
    use kern::grafik::von565;
    let m0 = Material { ton: 0xFFFFFF, deckung: 90, randklar: 60, saettigung: 300, rand: 10, brechung: 14, scharf: 200, farbig: 20, licht: 200, glanz: 40, lesbar: 0 };
    let bild = |m: Mass, nur_innen: bool| {
        let mut p = Puffer::im_mass(160, 120, 0, m);
        let mut z = Zeichner::neu(&mut p);
        for i in 0..160 {
            z.rechteck(i, 0, 1, 120, (i as u32) << 16 | 0x4000 | (160 - i as u32));
        }
        z.rechteck(40, 30, 30, 60, 0xF0F0F0);
        let k = Kulisse::neu(p.clone(), 0, 0, 18).unwrap();
        let mut z = Zeichner::neu(&mut p);
        (z.ox, z.oy) = (7, 5);
        if nur_innen {
            innen(&mut z, (13, 15, 101, 83), &m0, (0, 0), &k, (7, 5));
        } else {
            flaeche(&mut z, (13, 15, 101, 83), Ecken::rund(16), &m0, &k, (7, 5));
        }
        p
    };
    for nur_innen in [true, false] {
        let eins = bild(Mass::EINS, nur_innen);
        for m in [Mass::FUENF_VIERTEL, Mass::ZWEI] {
            let p = bild(m, nur_innen);
            let gw = p.gw();
            let (mut summe, mut n) = (0i64, 0i64);
            for y in 0..120 {
                for x in 0..160 {
                    let (gx, gy, wx, wy) = (m.kante(x), m.kante(y), m.kante(x + 1) - m.kante(x), m.kante(y + 1) - m.kante(y));
                    let mut s = [0i32; 3];
                    for v in 0..wy {
                        for u in 0..wx {
                            let c = von565(p.px[(gy + v) as usize * gw + (gx + u) as usize]);
                            (0..3).for_each(|k| s[k] += (c >> (16 - 8 * k) & 255) as i32);
                        }
                    }
                    let c = von565(eins.px[y as usize * 160 + x as usize]);
                    for (k, s) in s.iter().enumerate() {
                        let d = (s / (wx * wy) - (c >> (16 - 8 * k) & 255) as i32).abs();
                        // im Rand wandern Kanten um Bruchteile eines Punkts; der
                        // Radius rundet je Massstab (20 oder 19,2 Punkte)
                        if nur_innen {
                            assert!(d <= 20, "{m:?} ({x}, {y}): {d}");
                        }
                        summe += i64::from(d);
                        n += 1;
                    }
                }
            }
            assert!(summe * 10 < n * 65, "{m:?} innen {nur_innen}: im Mittel {:.2}", summe as f32 / n as f32);
        }
    }
}
