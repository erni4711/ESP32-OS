//! Z81: Glas-Symbole – eine grosse, einfache Form auf einer dünnen, klaren
//! Glaskachel. Die Formen stammen aus den Material Icons (Google, Apache
//! License 2.0; `werkzeuge/glassymbole_bauen.py`) und liegen als Masken in
//! vier Grössen vor. Drei Farben zur Wahl: schlicht (schwarz bzw. weiss),
//! Akzentfarbe in drei Tönen mit harten Kanten wie gefaltetes Papier, oder
//! eine Farbe je Programm.

use kern::glatt::Satz;
use kern::grafik::Zeichner;
use kern::thema;
use kolibri::dekoder::Rgba;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Farbe {
    Schlicht,
    Akzent,
    Bunt,
}

static FORMEN: OnceLock<Option<Satz>> = OnceLock::new();

fn formen() -> Option<&'static Satz> {
    // im System-Heap: gehört allen Programmen
    FORMEN.get_or_init(|| kern::kern_abschnitt(|| Satz::lesen(include_bytes!("../daten/glassymbole.z")))).as_ref()
}

/// Farbpaare je Programm (oben links, unten rechts); die übrigen schlicht.
const BUNT: &[(&[usize], u32, u32)] = &[
    (&[0, 7, 50, 51, 107, 125, 128], 0x3CC8FF, 0x0070E0),
    (&[9, 59, 43, 121], 0xFFBE2E, 0xFF6224),
    (&[12, 52, 73, 88], 0xFF6854, 0xD61E3C),
    (&[65, 98, 116], 0xFF4696, 0xBE14C8),
    (&[35, 82, 133, 53], 0xB26EFF, 0x6032DC),
    (&[25, 13, 76, 6, 108], 0x7C8CFF, 0x3A48D8),
    (&[32, 57, 58, 71, 130, 104], 0x4ADE60, 0x18A03E),
    (&[33, 38, 70, 56], 0x2EDCCB, 0x0A8C96),
];

/// Kantenlänge der Form auf einer Kachel der Grösse `g`.
fn formgroesse(g: i32) -> i32 {
    match g {
        ..24 => 16,
        24..38 => 24,
        38..44 => 27,
        _ => 33,
    }
}

/// Rand um die Form für ihren Schatten.
const RAND: i32 = 7;

fn mische(a: u32, b: u32, t: f32) -> u32 {
    thema::misch(a, b, (t.clamp(0.0, 1.0) * 256.0) as i32)
}

/// Symbol `i` für die Kachel `g`; None, wenn es keine Form hat. Ab 24
/// Punkten mit Schatten (das Bild ist dann grösser als die Form). `dunkel` =
/// für dunkles Glas.
pub fn holen(i: usize, g: i32, farbe: Farbe, dunkel: bool) -> Option<Rgba> {
    let k = formgroesse(g);
    let q = formen()?.glyphe(k as u8, i as u32)?;
    let rand = if k > 16 { RAND } else { 0 };
    let n = (k + 2 * rand).max(if rand == 0 { g } else { 0 });
    let versatz = (n - k) / 2;
    let mut form = vec![0u8; (n * n) as usize];
    for y in 0..q.h {
        for x in 0..q.b {
            let b = q.px[(y * ((q.b + 1) / 2) + x / 2) as usize];
            form[((y + q.dy + versatz) * n + x + q.dx + versatz) as usize] = if x & 1 == 0 { b & 15 } else { b >> 4 };
        }
    }
    let schlicht = if dunkel { (0xFFFFFF, 0xDDE5F2) } else { (0x323C48, 0x161C24) };
    let paar = match farbe {
        Farbe::Bunt => BUNT.iter().find(|b| b.0.contains(&i)).map_or(schlicht, |b| (b.1, b.2)),
        _ => schlicht,
    };
    // drei Töne der Akzentfarbe; Blau und Türkis leuchtender
    let akzent = thema::akzent();
    let toene = match thema::AKZENT.load(core::sync::atomic::Ordering::Relaxed) {
        0 => [0x2BD0FF, 0x0A96F0, 0x005CB0],
        1 => [0x38DCD2, 0x10A5AE, 0x0A6480],
        // auf dunklem Glas heller: Violett auf Violett verschwände sonst
        _ if dunkel => [thema::misch(akzent, 0xFFFFFF, 160), thema::misch(akzent, 0xFFFFFF, 80), akzent],
        _ => [thema::misch(akzent, 0xFFFFFF, 110), akzent, thema::misch(akzent, 0x000000, 84)],
    };
    let ton = |x: i32, y: i32| {
        // Stelle auf der Schrägen, 0–1
        let t = (x + y - 2 * versatz) as f32 / k as f32;
        match farbe {
            // harte Kanten, einen Punkt breit geglättet
            Farbe::Akzent => {
                let stufe = |ab: f32| (t - ab) * k as f32 / 1.4 + 0.5;
                mische(mische(toene[0], toene[1], stufe(0.98)), toene[2], stufe(1.22))
            }
            _ => mische(paar.0, paar.1, t / 2.0),
        }
    };
    // Schatten: Form nach links unten versetzt, zweimal weichgezeichnet
    let mut schatten = vec![0f32; (n * n) as usize];
    if rand > 0 {
        for y in 3..n {
            for x in 0..n - 1 {
                schatten[(y * n + x) as usize] = f32::from(form[((y - 3) * n + x + 1) as usize]) / 15.0;
            }
        }
        let mut zeile = vec![0f32; n as usize];
        for lauf in 0..4 {
            for a in 0..n {
                let stelle = |b: i32| if lauf % 2 == 0 { (a * n + b) as usize } else { (b * n + a) as usize };
                for b in 0..n {
                    zeile[b as usize] = (-2..=2).filter(|d| (0..n).contains(&(b + d))).map(|d| schatten[stelle(b + d)]).sum::<f32>() / 5.0;
                }
                for b in 0..n {
                    schatten[stelle(b)] = zeile[b as usize];
                }
            }
        }
    }
    let staerke = if dunkel { 0.60 } else { 0.36 };
    let mut px = Vec::with_capacity((n * n) as usize);
    for y in 0..n {
        for x in 0..n {
            let j = (y * n + x) as usize;
            let a = f32::from(form[j]) / 15.0;
            let s = schatten[j] * staerke * (1.0 - a);
            let summe = a + s;
            px.push(if summe < 0.004 {
                0
            } else {
                // unter der Form ein sehr dunkles Blau
                (summe * 255.0 + 0.5) as u32 * 0x100_0000 | mische(0x0C1630, ton(x, y), a / summe)
            });
        }
    }
    Some(Rgba { w: n as u32, h: n as u32, px, delay: 0 })
}

/// Klare Kachel `g` × `g` mittig um (`cx`, `cy`): fast kein Weiss, dafür ein
/// feiner heller Rand mit Licht in zwei Ecken und ein weicher Schatten
/// aussen.
pub fn kachel(z: &mut Zeichner<'_>, f: &thema::Farben, (cx, cy): (i32, i32), g: i32) {
    let (x, y) = (cx - g / 2, cy - g / 2);
    let r = g * 27 / 100;
    if thema::oldschool() {
        return crate::ui::z_glas(z, (x, y, g, g), 0, &f.leiste, None, (0, 0), false);
    }
    if thema::STIL.load(core::sync::atomic::Ordering::Relaxed) != thema::GLAS {
        // „Schlicht“: deckende Kachel
        z.schatten(x, y, g, g, r, 6, 3, if f.dunkel { 9 } else { 5 });
        return z.rund_rand(x, y, g, g, kern::grafik::Ecken::rund(r), if f.dunkel { f.flaeche } else { 0xFFFFFF }, thema::misch(f.grund, f.text, 40));
    }
    // Z95: das Bild der Kachel einmal rechnen, dann nur noch auftragen (15
    // Symbole auf dem Desktop, 18 im Startmenü)
    kern::kern_abschnitt(|| {
        let mut v = KACHELN.lock().unwrap_or_else(|e| e.into_inner());
        let i = v.iter().position(|k| (k.0, k.1) == (g, f.dunkel)).unwrap_or_else(|| {
            if v.len() >= 8 {
                v.remove(0);
            }
            v.push((g, f.dunkel, kachel_bild(g, f.dunkel)));
            v.len() - 1
        });
        let b = &v[i].2;
        z.bild_alpha(&b.px, b.w as i32, b.h as i32, x - LUFT, y - LUFT);
    });
}

/// Gerechnete Kacheln (Grösse, dunkel, Bild mit Schatten).
static KACHELN: std::sync::Mutex<Vec<(i32, bool, Rgba)>> = std::sync::Mutex::new(Vec::new());
/// Platz für den Schatten: 6 Punkte weich, 3 nach unten.
const LUFT: i32 = 9;

/// Schatten, Schleier und Lichtkante als ein Bild mit Deckung.
fn kachel_bild(g: i32, dunkel: bool) -> Rgba {
    let r = g * 27 / 100;
    let (halb, rf) = (g as f32 / 2.0, r as f32);
    // Abstand der Punktmitte zur Kante, innen positiv
    let tiefe = |i: i32, j: i32| {
        let (dx, dy) = ((i as f32 + 0.5 - halb).abs() - halb + rf, (j as f32 + 0.5 - halb).abs() - halb + rf);
        rf - (dx.max(0.0) * dx.max(0.0) + dy.max(0.0) * dy.max(0.0)).sqrt() - dx.max(dy).min(0.0)
    };
    // Anteil des Punkts zwischen den Tiefen a und b
    let streifen = |t: f32, a: f32, b: f32| ((t + 0.5).min(b) - (t - 0.5).max(a)).clamp(0.0, 1.0);
    let b = g + 2 * LUFT;
    let mut px = Vec::with_capacity((b * b) as usize);
    for j in -LUFT..g + LUFT {
        for i in -LUFT..g + LUFT {
            // Schichten übereinander: Farbe (mal Deckung) und Deckung
            let (mut farbe, mut deckung) = ([0f32; 3], 0f32);
            let mut auf = |c: u32, a: f32| {
                for (n, f) in farbe.iter_mut().enumerate() {
                    *f = (c >> (16 - 8 * n) & 255) as f32 * a + *f * (1.0 - a);
                }
                deckung = a + deckung * (1.0 - a);
            };
            let t = tiefe(i, j);
            let innen = streifen(t, 0.0, f32::MAX);
            // Schatten nur aussen
            if innen < 0.5 {
                let ab = tiefe(i, j - 3);
                let s = 1.0 - (-ab).max(0.0) / 6.0;
                if s > 0.0 {
                    auf(0, if dunkel { 9.0 } else { 5.0 } / 32.0 * s * s);
                }
            }
            auf(0xFFFFFF, if dunkel { 14.0 } else { 34.0 } / 256.0 * innen);
            if t > -0.5 && t < 3.0 {
                let licht = ((i + j) as f32 / (g - 1) as f32 - 1.0).abs();
                let stufen: [(f32, f32, f32, u32); 2] = if dunkel {
                    [(0.0, 1.0, 0.24 + 0.46 * licht, 0xE4EEFF), (1.0, 2.0, 0.05, 0xE4EEFF)]
                } else {
                    [(0.0, 0.8, 0.30, 0x5A7096), (0.8, 2.0, 0.62 + 0.38 * licht, 0xFFFFFF)]
                };
                for (a, b, d, c) in stufen {
                    auf(c, streifen(t, a, b) * d);
                }
            }
            let k = farbe.map(|f| (f / deckung.max(0.001) + 0.5).min(255.0) as u32);
            px.push(((deckung * 255.0 + 0.5) as u32) << 24 | k[0] << 16 | k[1] << 8 | k[2]);
        }
    }
    Rgba { w: b as u32, h: b as u32, px, delay: 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Jedes Programm hat eine Form in jeder Grösse; die Ecken bleiben frei.
    #[test]
    fn formen_vollstaendig() {
        for a in crate::anwendungen() {
            for g in [17, 28, 36, 40, 48] {
                for farbe in [Farbe::Schlicht, Farbe::Akzent, Farbe::Bunt] {
                    let b = holen(a.symbol, g, farbe, false).unwrap_or_else(|| panic!("{}: Symbol {} bei {g}", a.programm, a.symbol));
                    assert_eq!(b.px.len(), (b.w * b.h) as usize);
                    // (ab halber Deckung: schmale Formen wie „<>“ haben klein fast
                    // nur weiche Ränder)
                    let deckend = b.px.iter().filter(|p| *p >> 24 > 127).count() as i32;
                    let k = formgroesse(g);
                    assert!(deckend * 100 / (k * k) >= 8, "{} bei {g}: {deckend} Punkte", a.programm);
                }
            }
        }
        // drei Töne beim Akzent
        let b = holen(0, 48, Farbe::Akzent, false).unwrap();
        for ton in [0x2BD0FF, 0x0A96F0, 0x005CB0u32] {
            assert!(b.px.iter().filter(|p| (**p & 0xFF_FFFF) == ton).count() > 40, "{ton:06x}");
        }
    }
}
