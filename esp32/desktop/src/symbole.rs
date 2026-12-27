//! Z81: Programmsymbole. Die Originale aus KolibriOS (`daten/icons32.png`,
//! 32 px) werden kubisch vergrössert, damit Kanten klar bleiben. Sieben
//! Darstellungen stehen zur Wahl (Einstellungen → Personalisieren):
//! klassisch (frei stehend), neu (farbige Platte mit weisser Zeichnung, auf
//! dem Gerät gezeichnet), auf Glas (das alte Symbol auf einer kleinen
//! Glasplatte), einfarbig (nur die Zeichnung, in der Schriftfarbe) und Glas
//! (einfache Formen auf einer klaren Kachel, `glassymbole`) in drei Farben.

use core::sync::atomic::{AtomicU8, Ordering::Relaxed};
use crate::ui::Zeichen;
use kern::glas::{Kulisse, Material};
use kern::grafik::Zeichner;
use kern::thema::Farben;
use kolibri::dekoder::Rgba;

pub const KLASSISCH: u8 = 0;
pub const NEU: u8 = 1;
pub const AUF_GLAS: u8 = 2;
pub const EINFARBIG: u8 = 3;
/// Glas: schlicht, in der Akzentfarbe, bunt
pub const GLAS: u8 = 4;
pub const GLAS_AKZENT: u8 = 5;
pub const GLAS_BUNT: u8 = 6;

/// Eingestellte Darstellung.
pub static ART: AtomicU8 = AtomicU8::new(KLASSISCH);

/// Namen der Darstellungen (englisch, deutsch).
pub const NAMEN: [(&str, &str); 7] = [("Classic", "Klassisch"), ("New", "Neu"), ("On glass", "Auf Glas"), ("One colour", "Einfarbig"), ("Glass, plain", "Glas, schlicht"), ("Glass, accent", "Glas, Akzent"), ("Glass, colourful", "Glas, bunt")];

/// Plattenfarben des neuen Satzes: oben, unten.
const BLAU: (u32, u32) = (0x5AA2F6, 0x1F63D8);
const TIEF: (u32, u32) = (0x5B7BE0, 0x2C3FA8);
const TUERKIS: (u32, u32) = (0x4CC3D9, 0x147F9E);
const GRUEN: (u32, u32) = (0x62C97C, 0x1F8A4C);
const GELB: (u32, u32) = (0xF8C14E, 0xDE8A12);
const ORANGE: (u32, u32) = (0xF99C5B, 0xDB5A1E);
const ROT: (u32, u32) = (0xF47C73, 0xC93430);
const ROSA: (u32, u32) = (0xF283AE, 0xC63A78);
const VIOLETT: (u32, u32) = (0xA887EE, 0x6A3FC0);
const GRAU: (u32, u32) = (0x8E99AA, 0x4C5669);
const NACHT: (u32, u32) = (0x4A5468, 0x1C2230);

/// Neuer Satz: (Stelle in icons32.png, Zeichen, Farbe). Fehlt eine Stelle
/// (Doom, Quake: ihr Schriftzug ist das Symbol), gilt das alte Symbol.
pub(crate) const SATZ: [(usize, Zeichen, (u32, u32)); 48] = [
    (0, Zeichen::Ordner, BLAU),
    (1, Zeichen::Konsole, NACHT),
    (2, Zeichen::Monitor, GRAU),
    (4, Zeichen::Rechner, GRAU),
    (5, Zeichen::Zahnrad, GRAU),
    (6, Zeichen::Menue, TIEF),
    (7, Zeichen::Monitor, BLAU),
    (9, Zeichen::Stift, GELB),
    (12, Zeichen::Neustart, ROT),
    (13, Zeichen::Viererreihe, ROT),
    (14, Zeichen::Mine, NACHT),
    (25, Zeichen::Gitter, TIEF),
    (32, Zeichen::Schlange, GRUEN),
    (33, Zeichen::Link, TUERKIS),
    (35, Zeichen::Spiel, VIOLETT),
    (38, Zeichen::Aus, TUERKIS),
    (50, Zeichen::Laden, BLAU),
    (51, Zeichen::Wlan3, TUERKIS),
    (52, Zeichen::Kalender, ROT),
    (53, Zeichen::Zahlen, ORANGE),
    (54, Zeichen::Maus, GRAU),
    (57, Zeichen::Puls, GRUEN),
    (58, Zeichen::Haken, GRUEN),
    (59, Zeichen::Palette, ORANGE),
    (65, Zeichen::Note, ROSA),
    (68, Zeichen::Karten, GRUEN),
    (69, Zeichen::Schluessel, GELB),
    (70, Zeichen::Bild, TUERKIS),
    (71, Zeichen::Funk, GRUEN),
    (73, Zeichen::Datei, ROT),
    (76, Zeichen::Mond, TIEF),
    (82, Zeichen::Figur, NACHT),
    (88, Zeichen::Zeitung, ORANGE),
    (98, Zeichen::Pudding, ROSA),
    (104, Zeichen::Chip, NACHT),
    (107, Zeichen::Puls, TUERKIS),
    (108, Zeichen::Telefon, TIEF),
    (113, Zeichen::Info, BLAU),
    (116, Zeichen::Karten, VIOLETT),
    (118, Zeichen::Tastatur, GRAU),
    (119, Zeichen::Uhr, NACHT),
    (121, Zeichen::Lineal, GELB),
    (125, Zeichen::Welt, TIEF),
    (128, Zeichen::Wolke, BLAU),
    (130, Zeichen::Wuerfel, GRUEN),
    (131, Zeichen::Suche, GRAU),
    (132, Zeichen::Schloss, GELB),
    (133, Zeichen::Funk, VIOLETT),
];

/// Nummern der Symbole, für die der neue Satz eine Zeichnung hat.
#[cfg(test)]
pub(crate) fn nummern() -> impl Iterator<Item = usize> {
    SATZ.iter().map(|s| s.0)
}

/// Symbol des neuen Satzes, `g` Punkte gross: Platte mit runden Ecken,
/// Verlauf und Lichtkante oben, darauf die weisse Zeichnung.
fn neu(was: Zeichen, (oben, unten): (u32, u32), g: i32) -> Rgba {
    // Zeichnung auf Schwarz: der Rotkanal ist ihre Deckung
    let zg = match g {
        ..30 => 16,
        30..36 => 20,
        36..46 => 24,
        _ => 30,
    };
    let mut maske = kern::grafik::Puffer::fuer_display(g as usize, g as usize, 0);
    kern::glatt::zeichen(&mut Zeichner::neu(&mut maske), was, zg, (g - zg) / 2, (g - zg) / 2, 0xFFFFFF);
    // ab hier Gerätepunkte
    let (r, kante) = (maske.mass.laenge(g * 27 / 100), maske.mass.laenge(1));
    let g = maske.gw() as i32;
    let mut px = Vec::with_capacity((g * g) as usize);
    for y in 0..g {
        let grund = kern::thema::misch(oben, unten, y * 256 / g);
        for x in 0..g {
            let (dx, dy) = (x.min(g - 1 - x), y.min(g - 1 - y));
            let d = if dx < r && dy < r { kern::grafik::eckendeckung(dx, dy, r) } else { 32 };
            // Lichtkante: oben hell, unten ein Hauch
            let rand = if dy < kante || (dx < r && dy < r && d < 32) { if y < g / 2 { 90 } else { 20 } } else { 0 };
            let f = kern::thema::misch(grund, 0xFFFFFF, rand);
            let z = kern::grafik::von565(maske.px[(y * g + x) as usize]) & 255;
            px.push((d * 255 / 32) << 24 | kern::thema::misch(f, 0xFFFFFF, z as i32 * 256 / 255));
        }
    }
    Rgba { w: g as u32, h: g as u32, px, delay: 0 }
}

/// Kalender: Auf seinem Blatt steht der heutige Tag (Klassisch, Auf Glas,
/// Einfarbig; die übrigen Darstellungen zeigen keine Zahl).
pub(crate) const KALENDER: usize = 52;

/// Ziffern auf dem Kalenderblatt: 6 × 10 Punkte, Zeile für Zeile.
const ZIFFERN: [u64; 10] = [
    0x7A186186186185E, 0x10C50410410411F, 0x7A184108421083F, 0x7A104138104185E, 0x862928A2FC2082,
    0xFE0820F8104185E, 0x7A1820FA186185E, 0xFC1042084108208, 0x7A18617A186185E, 0x7A186185F04185E,
];

/// Heutiger Tag im Monat; 0, solange die Uhr nicht gestellt ist.
pub(crate) fn tag() -> u32 {
    crate::kalender::heute().map_or(0, |h| h.2)
}

/// Den Tag `tag` auf das Kalenderblatt schreiben (32 × 32 Punkte): Im Bild
/// aus KolibriOS steht fest „23“. 0: Kästchen statt einer falschen Zahl.
#[cfg_attr(target_os = "espidf", optimize(size))]
pub(crate) fn tag_eintragen(px: &mut [u32], tag: u32) {
    let (a, b) = if tag < 10 { ((13, tag), (13, tag)) } else { ((9, tag / 10), (17, tag % 10)) };
    let voll = |x: u32, y: u32| {
        if tag == 0 {
            return (9..23).contains(&x) && (14..22).contains(&y) && x % 3 < 2 && y % 3 != 1;
        }
        [a, b].iter().any(|&(s, z)| (s..s + 6).contains(&x) && (13..23).contains(&y) && ZIFFERN[z as usize] >> (59 - (y - 13) * 6 - (x - s)) & 1 != 0)
    };
    for y in 13..23 {
        for x in 9..23 {
            px[(y * 32 + x) as usize] = if voll(x, y) {
                0xFFF3_0C7E
            } else if (voll(x - 1, y) || voll(x + 1, y)) && (voll(x, y - 1) || voll(x, y + 1)) {
                // im Winkel zweier Striche ein halber Punkt, wie im Original
                0xFFFF_C4D9
            } else {
                0xFFFC_FCEC
            };
        }
    }
}

/// Kubisches Gewicht (Catmull-Rom) im Abstand `t`.
fn gewicht(t: f32) -> f32 {
    let t = t.abs();
    if t < 1.0 {
        1.5 * t * t * t - 2.5 * t * t + 1.0
    } else if t < 2.0 {
        -0.5 * t * t * t + 2.5 * t * t - 4.0 * t + 2.0
    } else {
        0.0
    }
}

/// Ein Punktbild vergrössern, ohne es weich zu machen: Jeder Punkt wird ein
/// Kästchen; wo eine Kante zwischen zwei Gerätepunkten liegt, zählt der
/// Anteil.
pub fn punktbild(b: &Rgba, g: u32) -> Rgba {
    auf_groesse(b, g, true)
}

/// Auf `g` × `g` bringen: grösser kubisch, kleiner durch Mitteln. Farbe mit
/// Alpha gewichtet (kein dunkler Saum an den Kanten).
pub fn skalieren(b: &Rgba, g: u32) -> Rgba {
    let mut s = auf_groesse(b, g, false);
    if !kern::mass::display().eins() && g > b.w {
        schaerfen(b, &mut s);
    }
    s
}

/// Stark vergrössert wird kubisch weich. Hier werden die Übergänge wieder so
/// steil, wie sie im Original sind (rund einen Gerätepunkt breit): Jeder
/// Kanal rückt zum helleren oder dunkleren seiner vier nächsten Punkte.
fn schaerfen(b: &Rgba, s: &mut Rgba) {
    let k = b.w as f32 / s.w as f32;
    let steil = 1.0 / k;
    let (bw, bh) = (b.w as i32, b.h as i32);
    // Farbe mal Deckung wie beim Skalieren
    let kanal = |p: u32, n: u32| if n == 3 { (p >> 24) as f32 } else { (p >> (16 - 8 * n) & 255) as f32 * (p >> 24) as f32 / 255.0 };
    for y in 0..s.h {
        for x in 0..s.w {
            let (fx, fy) = ((x as f32 + 0.5) * k - 0.5, (y as f32 + 0.5) * k - 0.5);
            let (ix, iy) = (fx.floor() as i32, fy.floor() as i32);
            let q = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(i, j)| b.px[((iy + j).clamp(0, bh - 1) * bw + (ix + i).clamp(0, bw - 1)) as usize]);
            let p = &mut s.px[(y * s.w + x) as usize];
            let mut c = [0f32; 4];
            for (n, c) in (0u32..).zip(&mut c) {
                let v = kanal(*p, n);
                let (lo, hi) = q.iter().fold((f32::MAX, 0f32), |(a, z), q| (a.min(kanal(*q, n)), z.max(kanal(*q, n))));
                let spanne = hi - lo;
                *c = if spanne < 2.0 { v.clamp(lo, hi) } else { lo + spanne * ((((v - lo) / spanne) - 0.5) * steil + 0.5).clamp(0.0, 1.0) };
            }
            let a = c[3];
            let f = |n: usize| if a > 0.5 { (c[n] * 255.0 / a + 0.5).min(255.0) as u32 } else { 0 };
            *p = ((a + 0.5) as u32).min(255) << 24 | f(0) << 16 | f(1) << 8 | f(2);
        }
    }
}

fn auf_groesse(b: &Rgba, g: u32, punkte: bool) -> Rgba {
    if g == b.w && g == b.h {
        return b.clone();
    }
    let k = b.w as f32 / g as f32;
    // Stützstellen und Gewichte je Zielpunkt (für beide Richtungen gleich)
    let stufen: Vec<(i32, Vec<f32>)> = (0..g)
        .map(|i| {
            if k > 1.0 || punkte {
                let (von, bis) = (i as f32 * k, (i + 1) as f32 * k);
                let a = von as i32;
                let v: Vec<f32> = (a..(bis - 1e-4).ceil() as i32).map(|j| (((j + 1) as f32).min(bis) - (j as f32).max(von)).max(0.0) / k).collect();
                (a, v)
            } else {
                let p = (i as f32 + 0.5) * k - 0.5;
                let a = p.floor() as i32 - 1;
                (a, (0..4).map(|j| gewicht(p - (a + j) as f32)).collect())
            }
        })
        .collect();
    let (bw, bh) = (b.w as i32, b.h as i32);
    let punkt = |x: i32, y: i32| {
        let p = b.px[(y.clamp(0, bh - 1) * bw + x.clamp(0, bw - 1)) as usize];
        let a = (p >> 24) as f32;
        [(p >> 16 & 255) as f32 * a, (p >> 8 & 255) as f32 * a, (p & 255) as f32 * a, a]
    };
    // erst waagrecht (alle Quellzeilen), dann senkrecht
    let mut quer: Vec<[f32; 4]> = Vec::with_capacity((g * b.h) as usize);
    for y in 0..bh {
        for (a, v) in &stufen {
            let mut s = [0f32; 4];
            for (j, w) in v.iter().enumerate() {
                let p = punkt(a + j as i32, y);
                for n in 0..4 {
                    s[n] += p[n] * w;
                }
            }
            quer.push(s);
        }
    }
    let mut px = Vec::with_capacity((g * g) as usize);
    for (a, v) in &stufen {
        for x in 0..g as usize {
            let mut s = [0f32; 4];
            for (j, w) in v.iter().enumerate() {
                let y = (a + j as i32).clamp(0, bh - 1) as usize;
                for n in 0..4 {
                    s[n] += quer[y * g as usize + x][n] * w;
                }
            }
            let al = s[3].clamp(0.0, 255.0);
            let c = |n: usize| if al > 0.5 { (s[n] / s[3] + 0.5).clamp(0.0, 255.0) as u32 } else { 0 };
            px.push(((al + 0.5) as u32).min(255) << 24 | c(0) << 16 | c(1) << 8 | c(2));
        }
    }
    Rgba { w: g, h: g, px, delay: 0 }
}

/// Nur die Zeichnung in der Farbe `farbe`: Deckung aus der Helligkeit –
/// `hell` (helle Schrift auf dunklem Glas) nimmt helle Stellen kräftiger,
/// sonst dunkle.
pub fn einfarbig(b: &mut Rgba, farbe: u32, hell: bool) {
    for p in &mut b.px {
        let a = *p >> 24;
        let l = ((*p >> 16 & 255) * 77 + (*p >> 8 & 255) * 150 + (*p & 255) * 29) >> 8;
        let staerke = 72 + if hell { l } else { 255 - l } * 183 / 255;
        *p = (a * staerke / 255) << 24 | farbe & 0xFF_FFFF;
    }
}

/// Symbol fertig für [`zeichnen`]: in der Grösse und Farbe, die die
/// eingestellte Darstellung bei `g` Punkten Kantenlänge braucht. Belegt im
/// Heap des Aufrufers – vor dem Zeichnen aufrufen.
pub fn holen(i: usize, g: i32) -> Rgba {
    holen_als(ART.load(Relaxed), i, g)
}

/// Wie [`holen`] in der Darstellung `art` (Vorschau beim Personalisieren).
pub fn holen_als(art: u8, i: usize, g: i32) -> Rgba {
    holen_auf(kern::thema::farben(), art, i, g)
}

/// Wie [`holen_als`] für Glas mit den Farben `f`
/// ([`kern::thema::farben_ueber`]).
fn holen_auf(f: &Farben, art: u8, i: usize, g: i32) -> Rgba {
    match art {
        NEU => match SATZ.iter().find(|s| s.0 == i) {
            Some(s) => neu(s.1, s.2, g),
            None => crate::shell::symbol(i, g as u32),
        },
        AUF_GLAS | EINFARBIG if g >= 26 => {
            let mut b = crate::shell::symbol_eigen(i, (g * 2 / 3) as u32);
            if art == EINFARBIG {
                einfarbig(&mut b, f.text, f.dunkel);
            }
            b
        }
        GLAS..=GLAS_BUNT => glas(f, art, i, g),
        _ => crate::shell::symbol(i, g as u32),
    }
}

/// Symbol zum Zeichnen, ohne Kopie: es liegt im gemeinsamen
/// Zwischenspeicher (18 Kopien zu 15 KB kosteten das Startmenü am Board
/// 60 bis 120 ms).
pub enum Merkbild {
    Gemerkt(usize, u32),
    /// nicht zu merken (Darstellung ohne Zwischenspeicher, kein Platz)
    Eigen(Rgba),
}

impl Merkbild {
    /// Bild ansehen (auch in `sys::malen`); fehlt es inzwischen, geschieht
    /// nichts.
    pub fn mit(&self, f: impl FnOnce(&Rgba)) {
        match self {
            Merkbild::Gemerkt(i, g) => {
                crate::shell::gemerktes(*i, *g, f);
            }
            Merkbild::Eigen(b) => f(b),
        }
    }

    fn neu(schluessel: Option<usize>, g: i32, holen: impl FnOnce() -> Rgba) -> Merkbild {
        let g = g as u32;
        let Some(i) = schluessel else { return Merkbild::Eigen(holen()) };
        if crate::shell::gemerktes(i, g, |_| ()).is_none() {
            let b = holen();
            if crate::shell::gemerktes(i, g, |_| ()).is_none() {
                return Merkbild::Eigen(b);
            }
        }
        Merkbild::Gemerkt(i, g)
    }
}

/// Wie [`holen`], ohne Kopie – vor dem Zeichnen aufrufen.
pub fn bereit(i: usize, g: i32) -> Merkbild {
    bereit_als(ART.load(Relaxed), i, g)
}

/// Wie [`holen_als`], ohne Kopie.
pub fn bereit_als(art: u8, i: usize, g: i32) -> Merkbild {
    bereit_auf(kern::thema::farben(), art, i, g)
}

/// Wie [`bereit_als`] für Glas mit den Farben `f`.
pub fn bereit_auf(f: &Farben, art: u8, i: usize, g: i32) -> Merkbild {
    let schluessel = match art {
        NEU if SATZ.iter().any(|s| s.0 == i) => None,
        AUF_GLAS | EINFARBIG if g >= 26 => None,
        GLAS..=GLAS_BUNT => Some(glas_schluessel(f, art, i)),
        _ => Some(crate::shell::symbol_schluessel(i)),
    };
    Merkbild::neu(schluessel, g, || holen_auf(f, art, i, g))
}

/// Wie [`ohne_platte`], ohne Kopie.
pub fn bereit_ohne_platte(i: usize, g: i32) -> Merkbild {
    let schluessel = match ART.load(Relaxed) {
        a @ GLAS..=GLAS_BUNT => Some(glas_schluessel(kern::thema::farben(), a, i)),
        _ => None,
    };
    Merkbild::neu(schluessel, g, || ohne_platte(kern::thema::farben(), i, g))
}

/// Je Farbe, Design und Akzentfarbe ein eigenes Bild.
fn glas_schluessel(f: &Farben, art: u8, i: usize) -> usize {
    let akzent = if art == GLAS_AKZENT { usize::from(kern::thema::AKZENT.load(Relaxed)) } else { 0 };
    i + 1000 * (1 + usize::from(art - GLAS) + 3 * usize::from(f.dunkel) + 6 * akzent)
}

/// Form der Glas-Symbole, aus dem gemeinsamen Zwischenspeicher.
fn glas(f: &Farben, art: u8, i: usize, g: i32) -> Rgba {
    use crate::glassymbole::Farbe;
    let farbe = match art {
        GLAS => Farbe::Schlicht,
        GLAS_AKZENT => Farbe::Akzent,
        _ => Farbe::Bunt,
    };
    crate::shell::gemerkt(glas_schluessel(f, art, i), g as u32, || crate::glassymbole::holen(i, g, farbe, f.dunkel).unwrap_or_else(|| crate::shell::symbol_eigen(i, g as u32)))
}

/// Symbol für eine Stelle, die schon Glas ist (Taskleiste, Ordner): ohne
/// eigene Platte aus Glas. `f` = Farben dieses Glases.
pub fn ohne_platte(f: &Farben, i: usize, g: i32) -> Rgba {
    match ART.load(Relaxed) {
        NEU => holen_als(NEU, i, g),
        a @ GLAS..=GLAS_BUNT => glas(f, a, i, g),
        EINFARBIG => {
            let mut b = crate::shell::symbol_eigen(i, g as u32);
            einfarbig(&mut b, f.text, f.dunkel);
            b
        }
        _ => crate::shell::symbol_eigen(i, g as u32),
    }
}

/// Glas der Platte unter einem Symbol.
fn platte(f: &Farben) -> Material {
    Material { deckung: if f.dunkel { 70 } else { 90 }, rand: 9, brechung: 16, lesbar: 0, ..f.leiste }
}

/// Symbol aus [`holen`] mittig um (`cx`, `cy`), `g` Punkte gross. `k` =
/// Kulisse für die Glasplatte (`schirm` = Bildschirmpunkt des Ursprungs).
/// `auf_glas`: die Stelle liegt schon auf Glas – dann ist dahinter alles
/// weich, auch im gebrochenen Rand.
#[allow(clippy::too_many_arguments)]
pub fn zeichnen(z: &mut Zeichner<'_>, b: &Rgba, cx: i32, cy: i32, g: i32, k: Option<&Kulisse>, schirm: (i32, i32), auf_glas: bool) {
    zeichnen_als(ART.load(Relaxed), z, b, cx, cy, g, k, schirm, auf_glas);
}

/// Symbol aus [`bereit_auf`] direkt auf dem Hintergrundbild.
pub fn zeichnen_auf(f: &Farben, z: &mut Zeichner<'_>, b: &Rgba, (cx, cy): (i32, i32), g: i32, k: Option<&Kulisse>) {
    kachel_und_bild(f, ART.load(Relaxed), z, b, (cx, cy), g, k, (0, 0), false);
}

/// Wie [`zeichnen`] in der Darstellung `art`.
#[allow(clippy::too_many_arguments)]
pub fn zeichnen_als(art: u8, z: &mut Zeichner<'_>, b: &Rgba, cx: i32, cy: i32, g: i32, k: Option<&Kulisse>, schirm: (i32, i32), auf_glas: bool) {
    kachel_und_bild(kern::thema::farben(), art, z, b, (cx, cy), g, k, schirm, auf_glas);
}

#[allow(clippy::too_many_arguments)]
fn kachel_und_bild(f: &Farben, art: u8, z: &mut Zeichner<'_>, b: &Rgba, (cx, cy): (i32, i32), g: i32, k: Option<&Kulisse>, schirm: (i32, i32), auf_glas: bool) {
    let glas = |m: Material| if auf_glas { Material { scharf: 0, ..m } } else { m };
    if matches!(art, AUF_GLAS | EINFARBIG) && g >= 26 {
        crate::ui::z_glas(z, (cx - g / 2, cy - g / 2, g, g), g * 27 / 100, &glas(platte(f)), k, schirm, g >= 40);
    }
    if art >= GLAS && g >= 26 {
        crate::glassymbole::kachel(z, f, (cx, cy), g);
    }
    z.bild_mitte(&b.px, b.w as i32, b.h as i32, cx, cy);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skalieren_mittelt_und_vergroessert() {
        // halb rot deckend, halb durchsichtig (mit schwarzen Farbwerten)
        let b = Rgba { w: 4, h: 4, px: (0..16).map(|i| if i % 4 < 2 { 0xFFFF_0000 } else { 0 }).collect(), delay: 0 };
        assert_eq!(skalieren(&b, 2).px, [0xFFFF_0000, 0, 0xFFFF_0000, 0]);
        // ein Punkt über die Kante: halbe Deckung, volles Rot
        assert_eq!(skalieren(&b, 1).px, [0x80FF_0000]);
        // eine Fläche bleibt sie selbst, auch beim Vergrössern
        let b = Rgba { w: 32, h: 32, px: vec![0xFF12_3456; 1024], delay: 0 };
        assert!(skalieren(&b, 48).px.iter().all(|&p| p == 0xFF12_3456));
        assert!(skalieren(&b, 20).px.iter().all(|&p| p == 0xFF12_3456));
    }

    /// Der neue Satz deckt alle Programme ausser Doom und Quake ab; Ecken
    /// durchsichtig, Zeichnung weiss.
    #[test]
    fn neuer_satz() {
        for a in crate::anwendungen() {
            assert!(SATZ.iter().any(|s| s.0 == a.symbol) || matches!(a.symbol, 43 | 56), "{}: Symbol {}", a.programm, a.symbol);
        }
        for g in [28, 40, 48] {
            let b = neu(Zeichen::Ordner, BLAU, g);
            assert_eq!(b.px.len(), (g * g) as usize);
            assert_eq!(b.px[0] >> 24, 0, "Ecke");
            assert!(b.px[(g * g / 2 + g / 2) as usize] >> 24 == 255, "Mitte deckt");
            assert!(b.px.iter().filter(|p| **p == 0xFFFF_FFFF).count() > 20, "weisse Zeichnung");
        }
    }

    /// Der 23. sieht aus wie im Original, jeder Tag anders; ohne Uhr keine Zahl.
    #[test]
    fn tag_auf_dem_kalenderblatt() {
        let blatt = |tag: u32| {
            let mut px = vec![0xFFFC_FCEC; 1024];
            tag_eintragen(&mut px, tag);
            px
        };
        let zeile = |px: &[u32], y: usize| (8..24).map(|x| match px[y * 32 + x] { 0xFFF3_0C7E => '#', 0xFFFC_FCEC => '.', _ => 'l' }).collect::<String>();
        let b = blatt(23);
        assert_eq!([13, 14, 17, 22].map(|y| zeile(&b, y)), [".l####l..l####l.", ".#l..l#..#l..l#.", "....l#l....###l.", ".######..l####l."]);
        // eine Ziffer steht in der Mitte
        assert_eq!(zeile(&blatt(7), 13), ".....######.....");
        let alle: Vec<_> = (0..=31).map(blatt).collect();
        for (i, a) in alle.iter().enumerate() {
            assert!(!alle[..i].contains(a), "Tag {i} sieht aus wie ein anderer");
        }
        assert_eq!(zeile(&alle[0], 14), ".##.##.##.##.##.");
    }

    #[test]
    fn einfarbig_nach_helligkeit() {
        let mut b = Rgba { w: 3, h: 1, px: vec![0xFF00_0000, 0xFFFF_FFFF, 0x00FF_FFFF], delay: 0 };
        einfarbig(&mut b, 0x101624, false);
        assert!(b.px[0] >> 24 == 255 && b.px[1] >> 24 < 90 && b.px[2] >> 24 == 0);
        assert!(b.px.iter().all(|p| p & 0xFF_FFFF == 0x101624));
    }
}
