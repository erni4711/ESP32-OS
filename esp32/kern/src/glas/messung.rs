//! Messung am PC: Was kostet eine Glasfläche beim ersten Zeichnen, getrennt
//! nach Innerem, geraden Kanten und Ecken? `GLAS_BILDER` = Ordner mit rohen
//! Bildern (RGB565, `<Name>_1280.565` und `<Name>_800.565`).
//!
//! cargo test --profile sim --lib glas::messung -- --ignored --nocapture

use super::*;
use crate::mass::Mass;

type Kasten = (i32, i32, i32, i32);

/// Die Flächen aus der Messung am Board, in logischen Punkten.
fn faelle(hell: bool) -> [(&'static str, Kasten, i32, Material); 4] {
    let f = if hell { &crate::thema::HELL } else { &crate::thema::DUNKEL };
    [("Menüplatte", (4, 4, 552, 300), 24, f.feld), ("Notizen links", (6, 40, 176, 250), 16, f.seite), ("Leiste", (4, 4, 140, 40), 20, f.leiste), ("Fenster", (3, 3, 634, 306), 20, f.fenster)]
}

/// Kleinste Zeit aus vielen Läufen, in µs.
fn zeit(mut f: impl FnMut()) -> f64 {
    let mut beste = f64::MAX;
    let ganz = std::time::Instant::now();
    let mut n = 0;
    while n < 5 || ganz.elapsed().as_millis() < 60 {
        let t = std::time::Instant::now();
        f();
        beste = beste.min(t.elapsed().as_secs_f64() * 1e6);
        n += 1;
    }
    beste
}

/// Ein Bild und die Kulisse daraus.
fn kulisse(ordner: &str, name: &str, mass: Mass, (w, h): (usize, usize)) -> Kulisse {
    let roh = std::fs::read(format!("{ordner}/{name}_{w}.565")).unwrap();
    let px: Vec<u16> = roh.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    let bild = Puffer { w: w * 4 / mass.viertel() as usize, h: h * 4 / mass.viertel() as usize, px, mass };
    // (jede mit eigenem Stand, sonst käme der Rand von der vorigen)
    static STAND: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(1);
    Kulisse { stand: STAND.fetch_add(1, core::sync::atomic::Ordering::Relaxed), ..Kulisse::neu(bild, 0, 0, 18).unwrap() }
}

/// Alle Flächen auf jedem Bild als `<Name>_<Breite>_<GLAS_ZIEL>.565`, zum
/// Ansehen und Vergleichen.
#[test]
#[ignore = "Bilder, kein Test"]
fn glas_malen() {
    let (Ok(ordner), Ok(ziel)) = (std::env::var("GLAS_BILDER"), std::env::var("GLAS_ZIEL")) else { return };
    let bilder = std::env::var("GLAS_NAMEN").unwrap_or("schalen_hell wald_dunkel".into());
    for (mass, w, h) in [(Mass::ZWEI, 1280, 720), (Mass::FUENF_VIERTEL, 800, 480)] {
        for name in bilder.split_whitespace() {
            let k = kulisse(&ordner, name, mass, (w, h));
            let mut p = Puffer { w, h, px: k.scharf.px.clone(), mass: Mass::EINS };
            let u = Lage { mass, ox: 0, oy: 0 };
            let f = faelle(name.ends_with("hell"));
            for ((x, y, b, t), n) in [((8, 8, 250, 220), 0), ((270, 8, 120, 160), 1), ((400, 8, 230, 40), 2), ((400, 60, 230, 170), 3), ((270, 180, 120, 48), 2)] {
                let (_, _, r, m) = f[n];
                flaeche(&mut Zeichner::neu(&mut p), u.kasten(x, y, b, t), ecken_im_mass(Ecken::rund(r), mass), &m.im_mass(mass), &k, (0, 0));
            }
            let roh: Vec<u8> = p.px.iter().flat_map(|p| p.to_le_bytes()).collect();
            std::fs::write(format!("{ordner}/{name}_{w}_{ziel}.565"), roh).unwrap();
        }
    }
}

#[test]
#[ignore = "Messung, kein Test"]
fn glas_messen() {
    let Ok(ordner) = std::env::var("GLAS_BILDER") else { return };
    let bilder = std::env::var("GLAS_NAMEN").unwrap_or("schalen_hell wald_dunkel".into());
    for (mass, w, h) in [(Mass::ZWEI, 1280, 720), (Mass::FUENF_VIERTEL, 800, 480)] {
        for name in bilder.split_whitespace() {
            let k = kulisse(&ordner, name, mass, (w, h));
            for (was, l, r, m) in faelle(name.ends_with("hell")) {
                let u = Lage { mass, ox: 0, oy: 0 };
                let l = u.kasten(l.0, l.1, l.2, l.3);
                let (e, m) = (ecken_im_mass(Ecken::rund(r), mass), m.im_mass(mass));
                let (_, _, b, t) = l;
                let mut p = Puffer { w, h, px: vec![0; w * h], mass: Mass::EINS };
                let mut teil = |(x0, y0, x1, y1): Kasten| {
                    let us = zeit(|| {
                        let mut z = Zeichner::neu(&mut p);
                        z.clip = Clip { x0: l.0 + x0, y0: l.1 + y0, x1: l.0 + x1, y1: l.1 + y1 };
                        flaeche_rechnen(&mut z, l, e, &m, &k, (0, 0));
                    });
                    (us, f64::from((x1 - x0) * (y1 - y0)))
                };
                let (rand, saum) = saumbreite(&m, (b, t), mass);
                let (q, s) = (e.max().max(saum), saum);
                let summe = |v: &[(f64, f64)]| v.iter().fold((0.0, 0.0), |a, b| (a.0 + b.0, a.1 + b.1));
                let innen = teil((q.min(b / 2 - 1), s.min(t / 2 - 1), b - q, t - s));
                let oben = summe(&[teil((q, 0, b - q, s)), teil((q, t - s, b - q, t))]);
                let seiten = if t > 2 * q { summe(&[teil((0, q, s, t - q)), teil((b - s, q, b, t - q))]) } else { (0.0, 1.0) };
                let ecken = summe(&[teil((0, 0, q, q)), teil((b - q, 0, b, q)), teil((0, t - q, q, t)), teil((b - q, t - q, b, t))]);
                let ganz = teil((0, 0, b, t));
                let ns = |v: (f64, f64)| format!("{:6.0} µs ({:6.0} P, {:5.1} ns/P)", v.0, v.1, v.0 * 1000.0 / v.1);
                println!("{w:4} {name:13} {was:13} {b}x{t} Rand {rand} Saum {saum} r {}: ganz {} | innen {} | oben/unten {} | seiten {} | ecken {}", e.max(), ns(ganz), ns(innen), ns(oben), ns(seiten), ns(ecken));
            }
        }
    }
}
