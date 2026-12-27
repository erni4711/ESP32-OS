//! Logo von ESP32-OS: ein „E“ aus einem gefalteten Band in drei Blautönen.
//! Es steht in allen Stilen ausser „KolibriOS“ – dort bleibt der Kolibri.
//! Auf dem Gerät gerechnet, scharf in jeder Grösse.

use kolibri::dekoder::Rgba;

type P = (f32, f32);

/// Flächen des Bands im Feld 64 × 64 (konvexe Vielecke) mit ihrem Ton.
const BAND: [(&[P], usize); 4] = [
    (&[(26.0, 8.0), (56.0, 8.0), (43.0, 21.0), (13.0, 21.0)], 0),
    (&[(13.0, 21.0), (26.0, 21.0), (26.0, 43.0), (13.0, 43.0)], 1),
    (&[(13.0, 25.5), (47.0, 25.5), (34.0, 38.5), (13.0, 38.5)], 1),
    (&[(13.0, 43.0), (43.0, 43.0), (56.0, 56.0), (26.0, 56.0)], 2),
];

/// Unterteilung je Punkt und Richtung für glatte Kanten.
const FEIN: i32 = 6;

fn darin(v: &[P], p: P) -> bool {
    // im Uhrzeigersinn: der Punkt liegt rechts von jeder Kante
    (0..v.len()).all(|i| {
        let (a, b) = (v[i], v[(i + 1) % v.len()]);
        (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0) >= 0.0
    })
}

/// Fläche, in der das Quadrat von `von` bis `bis` ganz liegt. `Err(())`: Eine
/// Kante läuft hindurch, dann entscheiden die Unterpunkte; `Ok(None)`: leer.
/// Spart am Gerät für die meisten Punkte die 36 Unterpunkte.
fn ganz(von: P, bis: P) -> Result<Option<usize>, ()> {
    let ecken = [von, (bis.0, von.1), (von.0, bis.1), bis];
    for (v, ton) in &BAND {
        let mut drin = true;
        let mut draussen = false;
        for i in 0..v.len() {
            let (a, b) = (v[i], v[(i + 1) % v.len()]);
            let n = ecken.iter().filter(|p| (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0) >= 0.0).count();
            drin &= n == 4;
            draussen |= n == 0;
        }
        if drin {
            return Ok(Some(*ton));
        }
        if !draussen {
            return Err(());
        }
    }
    Ok(None)
}

/// Logo mit `g` × `g` Punkten in den Tönen des Designs.
pub fn logo(g: i32) -> Rgba {
    in_toenen(g, kern::thema::farben().dunkel)
}

/// Logo für hellen oder dunklen Grund.
pub fn in_toenen(g: i32, dunkel: bool) -> Rgba {
    let toene = if dunkel { [0x35D4FF, 0x179CF4, 0x0F6CC6] } else { [0x2BD0FF, 0x0A96F0, 0x005CB0] };
    let mut px = vec![0; (g * g) as usize];
    feld_fuellen(&mut px, g, &toene, (0, 0), (g.max(1) as u32).next_power_of_two() as i32);
    Rgba { w: g as u32, h: g as u32, px, delay: 0 }
}

/// Das Quadrat der Kantenlänge `kante` ab (`x`, `y`): Liegt es ganz in einer
/// Fläche oder ganz daneben, auf einmal, sonst in vier Vierteln (am Board
/// dauerte das grosse Logo des Startbilds Punkt für Punkt über 100 ms).
fn feld_fuellen(px: &mut [u32], g: i32, toene: &[u32; 3], (x, y): (i32, i32), kante: i32) {
    if x >= g || y >= g {
        return;
    }
    let k = 64.0 / g as f32;
    let feld = |v: i32| v as f32 * k;
    if let Ok(ton) = ganz((feld(x), feld(y)), (feld(x + kante), feld(y + kante))) {
        if let Some(t) = ton {
            for zeile in px.chunks_exact_mut(g as usize).skip(y as usize).take(kante as usize) {
                zeile[x as usize..(x + kante).min(g) as usize].fill(0xFF00_0000 | toene[t]);
            }
        }
        return;
    }
    if kante > 1 {
        let h = kante / 2;
        for (i, j) in [(0, 0), (h, 0), (0, h), (h, h)] {
            feld_fuellen(px, g, toene, (x + i, y + j), h);
        }
        return;
    }
    let (mut n, mut s) = (0u32, [0u32; 3]);
    for j in 0..FEIN * FEIN {
        let fein = |v: i32, i: i32| (v as f32 + (i as f32 + 0.5) / FEIN as f32) * k;
        let p = (fein(x, j % FEIN), fein(y, j / FEIN));
        if let Some((_, ton)) = BAND.iter().find(|b| darin(b.0, p)) {
            let c = toene[*ton];
            n += 1;
            for (m, v) in s.iter_mut().enumerate() {
                *v += c >> (16 - 8 * m) & 255;
            }
        }
    }
    if n > 0 {
        px[(y * g + x) as usize] = (n * 255 / (FEIN * FEIN) as u32) << 24 | s[0] / n << 16 | s[1] / n << 8 | s[2] / n;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Die Abkürzung ändert keinen Punkt.
    #[test]
    fn ganz_wie_unterpunkte() {
        for g in [28, 48, 72, 96] {
            let k = 64.0 / g as f32;
            let mut gespart = 0;
            for i in 0..g * g {
                let (x, y) = (i % g, i / g);
                let Ok(ton) = ganz((x as f32 * k, y as f32 * k), ((x + 1) as f32 * k, (y + 1) as f32 * k)) else { continue };
                gespart += 1;
                for j in 0..FEIN * FEIN {
                    let fein = |v: i32, i: i32| (v as f32 + (i as f32 + 0.5) / FEIN as f32) * k;
                    let p = (fein(x, j % FEIN), fein(y, j / FEIN));
                    assert_eq!(BAND.iter().find(|b| darin(b.0, p)).map(|b| b.1), ton, "{g}: {x},{y}");
                }
            }
            assert!(gespart * 4 > g * g * 3, "{g}: {gespart}");
        }
    }

    /// Drei Töne, freie Ecken, oben und unten gleich viel (gespiegelt).
    #[test]
    fn band() {
        for g in [28, 48, 64] {
            let b = logo(g);
            let zeile = |y: i32| b.px[(y * g) as usize..((y + 1) * g) as usize].iter().map(|p| p >> 24).sum::<u32>();
            assert_eq!(b.px[0], 0);
            // die äusseren Arme (der mittlere ist kürzer)
            for y in 0..g * 20 / 64 {
                assert!(zeile(y).abs_diff(zeile(g - 1 - y)) <= 400, "{g}: Zeile {y}");
            }
            for ton in [0x2BD0FFu32, 0x0A96F0, 0x005CB0] {
                assert!(b.px.iter().any(|p| *p == 0xFF00_0000 | ton), "{g}: {ton:06x}");
            }
        }
    }
}
