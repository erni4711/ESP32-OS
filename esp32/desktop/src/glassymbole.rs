//! Z81: Glas-Symbole – eine grosse, einfache Form auf einer dünnen, klaren
//! Glaskachel. Die Formen stammen aus den Material Icons (Google, Apache
//! License 2.0; `werkzeuge/glassymbole_bauen.py`) und liegen als Masken in
//! vier Grössen vor. Drei Farben zur Wahl: schlicht (schwarz bzw. weiss),
//! Akzentfarbe in drei Tönen mit harten Kanten wie gefaltetes Papier, oder
//! eine Farbe je Programm.

use kern::glatt::Satz;
use kern::grafik::Zeichner;
use kern::mass::{Mass, display, nur_fuer};
use kern::thema;
use kolibri::dekoder::Rgba;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Farbe {
    Schlicht,
    Akzent,
    Bunt,
}

/// Je Massstab ein Satz in Gerätepunkten; am Board steht nur der eigene im
/// Abbild.
static DATEN: [&[u8]; 3] = [
    nur_fuer(Mass::EINS, include_bytes!("../daten/glassymbole.z")),
    nur_fuer(Mass::FUENF_VIERTEL, include_bytes!("../daten/glassymbole_5.z")),
    nur_fuer(Mass::ZWEI, include_bytes!("../daten/glassymbole_8.z")),
];

fn formen(m: Mass) -> Option<&'static Satz> {
    static FORMEN: [OnceLock<Option<Satz>>; 3] = [const { OnceLock::new() }; 3];
    let i = match m {
        Mass::FUENF_VIERTEL => 1,
        Mass::ZWEI => 2,
        _ => 0,
    };
    // im System-Heap: gehört allen Programmen
    FORMEN[i].get_or_init(|| kern::kern_abschnitt(|| Satz::lesen(DATEN[i]))).as_ref()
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
    let m = display();
    let q = formen(m)?.glyphe(k as u8, i as u32)?;
    let rand = if k > 16 { m.laenge(RAND) } else { 0 };
    // ab hier Gerätepunkte
    let (k, g) = (m.laenge(k), m.laenge(g));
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
    // Farbe je Schräge (Summe aus x und y): für alle Punkte darauf dieselbe
    let ton: Vec<u32> = (0..2 * n - 1)
        .map(|xy| {
            // Stelle auf der Schrägen, 0–1
            let t = (xy - 2 * versatz) as f32 / k as f32;
            match farbe {
                // harte Kanten, einen Punkt breit geglättet
                Farbe::Akzent => {
                    let stufe = |ab: f32| (t - ab) * k as f32 / 1.4 + 0.5;
                    mische(mische(toene[0], toene[1], stufe(0.98)), toene[2], stufe(1.22))
                }
                _ => mische(paar.0, paar.1, t / 2.0),
            }
        })
        .collect();
    let (schatten, voll) = schatten(&form, n as usize, rand > 0);
    let staerke = (if dunkel { 0.60 } else { 0.36 }) / voll as f32;
    let mut px = Vec::with_capacity((n * n) as usize);
    for ((form, schatten), ton) in form.chunks_exact(n as usize).zip(schatten.chunks_exact(n as usize)).zip(ton.windows(n as usize)) {
        for ((&f, &s), &ton) in form.iter().zip(schatten).zip(ton) {
            if f | (s != 0) as u8 == 0 {
                px.push(0);
                continue;
            }
            let a = f32::from(f) / 15.0;
            let s = s as f32 * staerke * (1.0 - a);
            let summe = a + s;
            px.push(if summe < 0.004 {
                0
            } else {
                // unter der Form ein sehr dunkles Blau
                (summe * 255.0 + 0.5) as u32 * 0x100_0000 | if f == 0 { 0x0C1630 } else { mische(0x0C1630, ton, a / summe) }
            });
        }
    }
    Some(Rgba { w: n as u32, h: n as u32, px, delay: 0 })
}

/// Schatten der Form (`n` × `n` Punkte, 0 bis 15): nach links unten versetzt,
/// zweimal in beiden Richtungen weichgezeichnet; dazu der Wert für „ganz im
/// Schatten“. Laufende Summen in ganzen Zahlen, geteilt wird erst am Schluss:
/// Am Board kostete jedes Symbol sonst über 30 ms.
fn schatten(form: &[u8], n: usize, an: bool) -> (Vec<u32>, u32) {
    let m = display();
    let mut s = vec![0u32; n * n];
    if !an {
        return (s, 1);
    }
    let (ab, links, weich) = (m.laenge(3) as usize, m.laenge(1) as usize, m.laenge(2) as usize);
    for (ziel, form) in s.chunks_exact_mut(n).skip(ab).zip(form.chunks_exact(n)) {
        for (z, &f) in ziel.iter_mut().zip(&form[links..]) {
            *z = u32::from(f);
        }
    }
    // (ein Rand aus Nullen an beiden Enden: ausserhalb liegt kein Schatten)
    let mut reihe = vec![0u32; n + 2 * weich + 1];
    for _ in 0..2 {
        for zeile in s.chunks_exact_mut(n) {
            reihe[weich + 1..][..n].copy_from_slice(zeile);
            let mut summe: u32 = reihe[1..=2 * weich].iter().sum();
            for (i, z) in zeile.iter_mut().enumerate() {
                summe = summe + reihe[i + 2 * weich + 1] - reihe[i];
                *z = summe;
            }
        }
        // senkrecht alle Spalten nebeneinander, Zeile für Zeile
        let mut summe = vec![0u32; n];
        let alt = s.clone();
        for y in 0..n + weich {
            if y < n {
                summe.iter_mut().zip(&alt[y * n..]).for_each(|(s, &q)| *s += q);
            }
            if y > 2 * weich {
                summe.iter_mut().zip(&alt[(y - 2 * weich - 1) * n..]).for_each(|(s, &q)| *s -= q);
            }
            if y >= weich {
                s[(y - weich) * n..][..n].copy_from_slice(&summe);
            }
        }
    }
    (s, 15 * (2 * weich as u32 + 1).pow(4))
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
        z.bild_geraet(&b.px, b.w as i32, b.h as i32, x - LUFT, y - LUFT);
    });
}

/// Eine Kachel, die im Pool der Programme liegt, nach oben rücken (true): Beim
/// Rollen der Einstellungen entstanden, lag eine mitten im freien Platz, und
/// der Browser startete daneben mit 7 statt 10,5 MB (27.12.).
pub(crate) fn kacheln_ruecken() -> bool {
    // (wer gerade eine rechnet, hält die Sperre)
    kern::kern_abschnitt(|| KACHELN.try_lock().is_ok_and(|mut v| v.iter_mut().any(|k| kern::im_pool_hoeher(&mut k.2.px))))
}

/// Gerechnete Kacheln (Grösse, dunkel, Bild mit Schatten).
static KACHELN: std::sync::Mutex<Vec<(i32, bool, Rgba)>> = std::sync::Mutex::new(Vec::new());
/// Platz für den Schatten: 6 Punkte weich, 3 nach unten.
const LUFT: i32 = 9;

/// Schatten, Schleier und Lichtkante als ein Bild mit Deckung.
fn kachel_bild(g: i32, dunkel: bool) -> Rgba {
    let m = display();
    let f = m.faktor();
    let (halb, rf) = (g as f32 / 2.0, (g * 27 / 100) as f32);
    // Gerätepunkte
    let (g, luft) = (m.laenge(g), m.laenge(LUFT));
    // Abstand der Punktmitte zur Kante, innen positiv
    let tiefe = |i: i32, j: i32| {
        let (dx, dy) = (((i as f32 + 0.5) / f - halb).abs() - halb + rf, ((j as f32 + 0.5) / f - halb).abs() - halb + rf);
        rf - (dx.max(0.0) * dx.max(0.0) + dy.max(0.0) * dy.max(0.0)).sqrt() - dx.max(dy).min(0.0)
    };
    // Anteil des Punkts zwischen den Tiefen a und b
    let streifen = |t: f32, a: f32, b: f32| (((t + 0.5 / f).min(b) - (t - 0.5 / f).max(a)) * f).clamp(0.0, 1.0);
    let b = g + 2 * luft;
    let mut px = Vec::with_capacity((b * b) as usize);
    // weiter innen als die Lichtkante ist jeder Punkt gleich
    let mut mitte = None;
    for j in -luft..g + luft {
        for i in -luft..g + luft {
            // Schichten übereinander: Farbe (mal Deckung) und Deckung
            let (mut farbe, mut deckung) = ([0f32; 3], 0f32);
            let mut auf = |c: u32, a: f32| {
                for (n, f) in farbe.iter_mut().enumerate() {
                    *f = (c >> (16 - 8 * n) & 255) as f32 * a + *f * (1.0 - a);
                }
                deckung = a + deckung * (1.0 - a);
            };
            let t = tiefe(i, j);
            if let Some(p) = mitte.filter(|_| t > 4.0) {
                px.push(p);
                continue;
            }
            let innen = streifen(t, 0.0, f32::MAX);
            // Schatten nur aussen
            if innen < 0.5 {
                let ab = tiefe(i, j - m.laenge(3));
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
            let p = ((deckung * 255.0 + 0.5) as u32) << 24 | k[0] << 16 | k[1] << 8 | k[2];
            if t > 4.0 {
                mitte = Some(p);
            }
            px.push(p);
        }
    }
    Rgba { w: b as u32, h: b as u32, px, delay: 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Der Schatten Punkt für Punkt gerechnet, wie er gemeint ist.
    fn schatten_einfach(form: &[u8], n: i32) -> Vec<f32> {
        let m = display();
        let (ab, links, weich) = (m.laenge(3), m.laenge(1), m.laenge(2));
        let mut s = vec![0f32; (n * n) as usize];
        for y in ab..n {
            for x in 0..n - links {
                s[(y * n + x) as usize] = f32::from(form[((y - ab) * n + x + links) as usize]) / 15.0;
            }
        }
        let mut zeile = vec![0f32; n as usize];
        for lauf in 0..4 {
            for a in 0..n {
                let stelle = |b: i32| if lauf % 2 == 0 { (a * n + b) as usize } else { (b * n + a) as usize };
                for b in 0..n {
                    zeile[b as usize] = (-weich..=weich).filter(|d| (0..n).contains(&(b + d))).map(|d| s[stelle(b + d)]).sum::<f32>() / (2 * weich + 1) as f32;
                }
                for b in 0..n {
                    s[stelle(b)] = zeile[b as usize];
                }
            }
        }
        s
    }

    /// Die laufenden Summen geben denselben Schatten.
    #[test]
    fn schatten_wie_gemeint() {
        for (g, n) in [(24i32, 52i32), (33, 47), (66, 94)] {
            let form: Vec<u8> = (0..n * n).map(|i: i32| if (i % n - n / 2).pow(2) + (i / n - n / 2).pow(2) < g * g / 4 { (i * 7 % 16) as u8 } else { 0 }).collect();
            let (s, voll) = schatten(&form, n as usize, true);
            for (i, (&ist, soll)) in s.iter().zip(schatten_einfach(&form, n)).enumerate() {
                assert!((ist as f32 / voll as f32 - soll).abs() < 1e-5, "{n}: Punkt {i} ist {} statt {soll}", ist as f32 / voll as f32);
            }
        }
    }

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
