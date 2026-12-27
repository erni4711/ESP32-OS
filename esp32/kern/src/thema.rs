//! Z81: Aussehen der Oberfläche („Liquid Glass“), hell und dunkel, und was
//! man daran einstellen kann (Einstellungen → Personalisieren).
//!
//! Neu gestaltete Programme nehmen Farben und Glas direkt ([`farben`]).
//! Ältere und die C-Programme aus KolibriOS zeichnen mit eigenen festen
//! Farben; für sie rechnet der Kern um: ihr Fenstergrund wird Glas
//! ([`grund_art`]), Grautöne folgen den Stützstellen des Designs, die Blau-
//! und Rottöne der alten Knöpfe werden Akzent- und Warnfarbe
//! ([`umrechnen`]). Bilder und Spielfarben bleiben.

use crate::dunkel::helligkeit;
use crate::glas::Material;
use crate::grafik::Farbwelt;
use std::sync::atomic::{AtomicU8, Ordering::Relaxed};

/// Farbe mit Deckung (0–256), über den Grund gelegt.
pub type Schleier = (u32, i32);

pub struct Farben {
    pub dunkel: bool,
    pub text: u32,
    /// Nebentext, Hinweise (auf Glas mindestens 4,5 : 1)
    pub text2: u32,
    /// Gesperrtes, Platzhalter
    pub text3: u32,
    /// Haarlinie, gefüllte Felder (Suche, Tasten), gedrückt oder gewählt
    pub linie: Schleier,
    pub fuellung: Schleier,
    pub druck: Schleier,
    /// Schwebende runde Knöpfe und helle Tasten
    pub perle: Schleier,
    /// Griff von Schalter und Regler; Bahn dahinter
    pub knauf: u32,
    pub bahn: Schleier,
    pub rot: u32,
    pub orange: u32,
    pub gruen: u32,
    /// Fester Grund, wo es kein Glas gibt (Klarheit „Deckend“, Speicher knapp)
    pub grund: u32,
    pub flaeche: u32,
    /// Glas der Leiste und Widgets, der Menüs, der Fenster, der Seitenleiste
    pub leiste: Material,
    pub feld: Material,
    pub fenster: Material,
    pub seite: Material,
    /// Schatten unter Glas (0–32)
    pub schatten: u32,
}

const fn glas(ton: u32, deckung: i32, saettigung: i32, rand: i32, brechung: i32, scharf: i32, randklar: i32, licht: i32, glanz: i32, lesbar: i32) -> Material {
    Material { ton, deckung, randklar, saettigung, rand, brechung, scharf, farbig: 12, licht, glanz, lesbar }
}

/// So hell (0–255) ist helles Glas mindestens, so hell dunkles höchstens:
/// Darauf hat `text2` 4,5 : 1, auch über einem Bild, das nicht zum Design
/// passt (dunkles Foto im hellen Design und umgekehrt).
const HELL_AB: i32 = 182;
const DUNKEL_BIS: i32 = 70;

const HELL_VORLAGE: Farben = Farben {
    dunkel: false,
    text: 0x101624,
    text2: 0x414959,
    text3: 0x6A7282,
    linie: (0x0A1120, 28),
    fuellung: (0x0A1120, 19),
    druck: (0x0A1120, 28),
    perle: (0xFFFFFF, 159),
    knauf: 0xFFFFFF,
    bahn: (0x0A1120, 41),
    rot: 0xC8322C,
    orange: 0x9C5004,
    gruen: 0x1E7F46,
    grund: 0xF1F4F9,
    flaeche: 0xFFFFFF,
    leiste: glas(0xFFFFFF, 46, 300, 15, 28, 243, 141, 256, 8, HELL_AB),
    feld: glas(0xFFFFFF, 100, 340, 14, 24, 96, 90, 256, 8, HELL_AB),
    // (ohne Glanz: so genügt es, das Innere an jeder vierten bzw. achten
    // Zeile zu tönen, siehe `glas::Reihen`)
    fenster: glas(0xFBFCFE, 112, 340, 12, 22, 218, 115, 256, 0, 192),
    seite: glas(0xFFFFFF, 44, 340, 8, 14, 205, 51, 200, 5, HELL_AB),
    schatten: 6,
};

/// Das helle Design mit der ersten Akzentfarbe.
pub static HELL: Farben = HELL_VORLAGE;

pub static DUNKEL: Farben = Farben {
    dunkel: true,
    text: 0xF4F6FA,
    text2: 0xB4BCCB,
    text3: 0x7C8699,
    linie: (0xFFFFFF, 28),
    fuellung: (0xFFFFFF, 26),
    druck: (0xFFFFFF, 38),
    perle: (0xFFFFFF, 33),
    knauf: 0xF4F7FB,
    bahn: (0xFFFFFF, 51),
    rot: 0xD43F38,
    orange: 0xFFB254,
    gruen: 0x55C98A,
    grund: 0x121A2A,
    flaeche: 0x1C2638,
    leiste: glas(0x0B1324, 102, 333, 15, 28, 243, 128, 141, 13, DUNKEL_BIS),
    feld: glas(0x0E172A, 158, 358, 14, 24, 96, 84, 128, 10, DUNKEL_BIS),
    fenster: glas(0x111A2C, 195, 384, 12, 22, 218, 102, 128, 0, DUNKEL_BIS),
    seite: glas(0x1A2540, 102, 410, 8, 14, 205, 51, 128, 10, DUNKEL_BIS),
    schatten: 12,
};

/// Farben im Stil „KolibriOS“: die grauen Fenster aus KolibriOS.
pub static ALT_HELL: Farben = Farben {
    dunkel: false,
    text: 0x202020,
    text2: 0x505050,
    text3: 0x909090,
    linie: (0x000000, 40),
    fuellung: (0x000000, 26),
    druck: (0x000000, 44),
    perle: (0xD8D8D8, 256),
    knauf: 0xF4F4F4,
    bahn: (0x000000, 60),
    rot: 0xB03030,
    orange: 0x8A5200,
    gruen: 0x2A7A3A,
    grund: 0xF0F0F0,
    flaeche: 0xFFFFFF,
    schatten: 0,
    ..HELL_VORLAGE
};

pub static ALT_DUNKEL: Farben = Farben {
    dunkel: true,
    text: 0xDCDEE4,
    text2: 0xA5A5AB,
    text3: 0x747478,
    linie: (0xFFFFFF, 34),
    fuellung: (0xFFFFFF, 24),
    druck: (0xFFFFFF, 44),
    perle: (0x3C3C40, 256),
    knauf: 0xD8DCE2,
    bahn: (0xFFFFFF, 50),
    rot: 0xB83838,
    orange: 0xFFB254,
    gruen: 0x55C98A,
    grund: 0x29292D,
    flaeche: 0x1E1E22,
    schatten: 0,
    ..DUNKEL
};

// ------------------------------------------------------- was man einstellt

/// Stil der Oberfläche: Glas, dieselben Formen deckend, oder die eckigen
/// Fenster und die Pixelschrift aus KolibriOS.
pub const GLAS: u8 = 0;
pub const SCHLICHT: u8 = 1;
pub const OLDSCHOOL: u8 = 2;
pub static STIL: AtomicU8 = AtomicU8::new(STANDARD);
/// Namen der Stile (englisch, deutsch).
pub const STILE: [(&str, &str); 3] = [("Liquid Glass", "Liquid Glass"), ("Plain", "Schlicht"), ("KolibriOS", "KolibriOS")];
/// Reihenfolge in Auswahlen: das Aussehen von KolibriOS ist die Hauptsache.
pub const REIHE: [u8; 3] = [OLDSCHOOL, GLAS, SCHLICHT];
/// Stil, solange nichts gespeichert ist (am PC Glas: so laufen die Tests).
const STANDARD: u8 = if cfg!(target_os = "espidf") { OLDSCHOOL } else { GLAS };
static VORGABE: AtomicU8 = AtomicU8::new(STANDARD);

pub fn vorgabe() -> u8 {
    VORGABE.load(Relaxed)
}

/// PC-Tests, die wie am Gerät ablaufen sollen (Stil „KolibriOS“): vor
/// `kern::init` rufen.
pub fn vorgabe_setzen(stil: u8) {
    VORGABE.store(stil, Relaxed);
    STIL.store(stil, Relaxed);
}

pub fn oldschool() -> bool {
    STIL.load(Relaxed) == OLDSCHOOL
}

/// Klarheit des Glases: 0 klar, 1 mittel, 2 matt, 3 deckend (kein Glas).
pub static KLARHEIT: AtomicU8 = AtomicU8::new(0);
/// Akzentfarbe, Index in [`AKZENTE`].
pub static AKZENT: AtomicU8 = AtomicU8::new(0);

/// Akzentfarben: (englisch, deutsch, hell, dunkel) – mit weisser Schrift
/// darauf mindestens 4,5 : 1.
pub const AKZENTE: [(&str, &str, u32, u32); 9] = [
    ("Blue", "Blau", 0x1364E0, 0x2B71E6),
    ("Turquoise", "Türkis", 0x0A7C8A, 0x13808E),
    ("Indigo", "Indigo", 0x5146C8, 0x6A60DC),
    ("Purple", "Violett", 0x8A3CB8, 0x9A50C6),
    ("Pink", "Rosa", 0xC2306E, 0xCC427C),
    ("Red", "Rot", 0xC4342E, 0xCE4640),
    ("Orange", "Orange", 0xB4540A, 0xB85C14),
    ("Green", "Grün", 0x1E7A44, 0x25804C),
    ("Graphite", "Graphit", 0x4E5868, 0x66718A),
];

/// Das helle Design je Akzentfarbe: Knöpfe und Felder tragen einen Hauch
/// davon. Reines Grau sah über warmen Stellen des Hintergrunds bräunlich aus.
static HELL_JE: [Farben; AKZENTE.len()] = {
    let mut aus = [HELL_VORLAGE; AKZENTE.len()];
    let mut i = 0;
    while i < aus.len() {
        let a = AKZENTE[i].2;
        // Mittel aus Akzentfarbe und Schiefergrau, je Kanal
        const GRAU: u32 = 0x5E6680;
        let ton = (a >> 1 & 0x7F_7F7F) + (GRAU >> 1 & 0x7F_7F7F);
        aus[i].fuellung = (ton, 34);
        i += 1;
    }
    aus
};

/// Farben des eingestellten Designs. (292 Aufrufe: ausgeschrieben kosteten
/// sie über 20 KB)
#[inline(never)]
pub fn farben() -> &'static Farben {
    match (crate::dunkel::AN.load(Relaxed), oldschool()) {
        (false, false) => &HELL_JE[usize::from(AKZENT.load(Relaxed)).min(AKZENTE.len() - 1)],
        (true, false) => &DUNKEL,
        (false, true) => &ALT_HELL,
        (true, true) => &ALT_DUNKEL,
    }
}

/// Farben für Glas, das direkt auf dem Hintergrundbild liegt (Leiste,
/// Widgets, Insel): Über einer dunklen Stelle nimmt das helle Design dort
/// dunkles Glas mit heller Schrift. Weisses Glas müsste so stark decken, dass
/// es milchig würde. `l` = Rechteck auf dem Bildschirm.
pub fn farben_ueber(k: Option<&crate::glas::Kulisse>, l: (i32, i32, i32, i32)) -> &'static Farben {
    let f = farben();
    let (Some(k), false, Some(m)) = (k, f.dunkel, klarheit(&f.leiste)) else { return f };
    let h = k.helligkeit(l);
    if h + (255 - h) * m.deckung / 256 < UMSCHLAG { &DUNKEL } else { f }
}

/// Helligkeit des getönten Glases, unter der es dunkel wird: Dort bräuchten
/// helles und dunkles Glas etwa gleich viel Deckung.
const UMSCHLAG: i32 = 142;

/// Feste Farbe der alten Programme im Stil „KolibriOS“ (im dunklen Design
/// umgerechnet wie damals) – für [`crate::sys::malen`], das selbst nichts
/// umrechnet.
pub fn alt(c: u32) -> u32 {
    if crate::dunkel::AN.load(Relaxed) { crate::dunkel::farbe(c) & 0xFF_FFFF } else { c }
}

/// KolibriOS mit der vorgegebenen Akzentfarbe: das alte Blau.
const ALT_BLAU: u32 = 0x3A7AC0;

fn alt_blau() -> bool {
    oldschool() && AKZENT.load(Relaxed) == 0
}

/// Akzentfarbe `i` im jetzigen Stil und Design (für die Auswahl).
pub fn akzent_von(i: usize) -> u32 {
    let a = AKZENTE[i.min(AKZENTE.len() - 1)];
    match (i, oldschool(), crate::dunkel::AN.load(Relaxed)) {
        (0, true, _) => ALT_BLAU,
        (.., true) => a.3,
        _ => a.2,
    }
}

/// Eingestellte Akzentfarbe (Flächen mit weisser Schrift).
pub fn akzent() -> u32 {
    akzent_von(usize::from(AKZENT.load(Relaxed)))
}

/// Akzentfarbe als Schrift- und Zeichenfarbe auf Glas (im dunklen Design
/// heller).
pub fn akzent_text() -> u32 {
    akzent_text_auf(farben())
}

/// Grün als Fläche (Akku, „läuft“): `Farben::gruen` ist eine Schriftfarbe und
/// im hellen Design dafür so dunkel, dass der volle Akku trüb aussah.
pub const GRUEN_FLAECHE: u32 = 0x34C759;

/// Nebentext in einer dunkleren Schiene (nicht gewählter Reiter): kräftiger
/// als `text2`, das ist für das blanke Glas gerechnet.
pub fn text_schiene(f: &Farben) -> u32 {
    if oldschool() { f.text2 } else { misch(f.text2, f.text, 110) }
}

/// Dasselbe auf Glas mit den Farben `f` ([`farben_ueber`]).
pub fn akzent_text_auf(f: &Farben) -> u32 {
    if alt_blau() && !f.dunkel {
        return 0x1A4A8A;
    }
    if f.dunkel { misch(akzent(), 0xFFFFFF, 110) } else { akzent() }
}

/// Rot als Schrift- und Zeichenfarbe (im dunklen Design heller; `Farben::rot`
/// ist eine Fläche für weisse Schrift).
pub fn rot_text() -> u32 {
    rot_text_auf(farben())
}

/// Dasselbe auf Glas mit den Farben `f` ([`farben_ueber`]).
pub fn rot_text_auf(f: &Farben) -> u32 {
    if f.dunkel { misch(f.rot, 0xFFFFFF, 90) } else { f.rot }
}

/// Material in der eingestellten Klarheit; None = deckend zeichnen.
pub fn klarheit(m: &Material) -> Option<Material> {
    if STIL.load(Relaxed) != GLAS {
        return None;
    }
    let dazu = match KLARHEIT.load(Relaxed) {
        0 => return Some(*m),
        1 => 96,
        2 => 176,
        _ => return None,
    };
    Some(Material { deckung: m.deckung + (256 - m.deckung) * dazu / 256, randklar: m.randklar * (256 - dazu) / 256, ..*m })
}

/// Farbe `t`/256 des Wegs von `a` nach `b`.
pub fn misch(a: u32, b: u32, t: i32) -> u32 {
    let k = |s: u32| {
        let (x, y) = ((a >> s & 255) as i32, (b >> s & 255) as i32);
        ((x + (y - x) * t / 256) as u32 & 255) << s
    };
    k(16) | k(8) | k(0)
}

// --------------------------------------------------- Farben alter Programme

/// Was eine Fläche in der Farbe `c` in einem älteren Programm bedeutet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grundart {
    /// Fenstergrund: Glas
    Grund,
    /// Weisse Fläche (Liste, Textfeld): Glas, heller hinterlegt
    Flaeche,
    /// gewöhnliche Farbe
    Farbe,
}

fn spanne(c: u32) -> u32 {
    let k = [c >> 16 & 255, c >> 8 & 255, c & 255];
    k.iter().max().unwrap_or(&0) - k.iter().min().unwrap_or(&0)
}

pub fn grund_art(c: u32, w: Farbwelt) -> Grundart {
    let c = c & 0xFF_FFFF;
    if !matches!(w, Farbwelt::Hell | Farbwelt::Dunkel) || spanne(c) > 14 {
        return Grundart::Farbe;
    }
    match helligkeit(c) {
        253.. => Grundart::Flaeche,
        230..253 => Grundart::Grund,
        _ => Grundart::Farbe,
    }
}

/// Grautöne: (Helligkeit der alten Farbe, neue Farbe), dazwischen gemischt.
const GRAU_HELL: [(i32, u32); 8] =
    [(0, 0x0A1120), (32, 0x101624), (92, 0x414959), (136, 0x757D8C), (176, 0xABB2BF), (216, 0xDCE1E9), (241, 0xF1F4F9), (255, 0xFFFFFF)];
const GRAU_DUNKEL: [(i32, u32); 8] =
    [(0, 0xFFFFFF), (32, 0xF4F6FA), (92, 0xB4BCCB), (136, 0x8C96A8), (176, 0x4C576C), (216, 0x2B364A), (241, 0x121A2A), (255, 0x1C2638)];

fn reihe(t: &[(i32, u32)], l: i32) -> u32 {
    let i = t.iter().position(|s| s.0 >= l).unwrap_or(t.len() - 1).max(1);
    let ((l0, a), (l1, b)) = (t[i - 1], t[i]);
    misch(a, b, ((l - l0) * 256 / (l1 - l0)).clamp(0, 256))
}

/// Farbe eines älteren Programms in der Farbwelt `w` (untere 24 Bit; die
/// oberen – Verlauf, Invertieren – bleiben).
pub fn umrechnen(c: u32, w: Farbwelt) -> u32 {
    let (f, grau) = match w {
        Farbwelt::Echt => return c,
        Farbwelt::AltDunkel => return crate::dunkel::farbe(c),
        Farbwelt::Hell => (&HELL, &GRAU_HELL),
        Farbwelt::Dunkel => (&DUNKEL, &GRAU_DUNKEL),
    };
    let rgb = c & 0xFF_FFFF;
    let neu = match rgb {
        // Knöpfe, Auswahl, Balken in den bisherigen Blautönen
        0x3A7BD5 | 0x3A7AC0 | 0x1E66D0 | 0x2E6FB8 | 0x3A6EA5 | 0x2E5A8A => akzent(),
        0x1A3A6A | 0x1A4A8A | 0x1A5FB4 | 0x23364A => akzent_text(),
        0xC9D6EA | 0xCFE0F5 | 0xC8D4E8 | 0xB8C8E0 | 0xB7C7D8 => misch(f.grund, akzent(), 56),
        0xB03020 | 0xB03030 | 0xC62828 | 0xC03030 | 0xD32F2F | 0xC04040 | 0xD04030 => f.rot,
        0x2E9E6F | 0x3A9D5A | 0x2A7A3A | 0x206030 | 0x207020 | 0x1E7B45 | 0x1A6A1A => f.gruen,
        _ if spanne(rgb) >= 56 => rgb,
        _ => reihe(grau, helligkeit(rgb)),
    };
    c & 0xFF00_0000 | neu
}

/// Textfarbe eines älteren Programms auf dem Grund, der schon da ist: die
/// umgerechnete, wenn sie sich genug abhebt, sonst Weiss oder Dunkel.
pub fn textfarbe(c: u32, grund: u32, w: Farbwelt) -> u32 {
    match w {
        Farbwelt::Echt => return c,
        Farbwelt::AltDunkel => return crate::dunkel::textfarbe(c, grund),
        _ => {}
    }
    let abstand = |f: u32| (helligkeit(f) - helligkeit(grund)).abs();
    let auf = |f: u32| c & 0xFF00_0000 | f & 0xFF_FFFF;
    // Weiss auf einem Knopf bleibt weiss, solange es lesbar ist
    let roh = c & 0xFF_FFFF;
    let kandidat = if roh == 0xFFFFFF && abstand(0xFFFFFF) >= 110 { 0xFFFFFF } else { umrechnen(roh, w) };
    if abstand(kandidat) >= 70 {
        return auf(kandidat);
    }
    // kräftige Farbe auf dunklem Grund: im selben Ton aufhellen
    let heller = misch(kandidat, 0xFFFFFF, 154);
    let beste = [heller, 0xFFFFFF, 0x101624].into_iter().max_by_key(|&f| if f == heller && abstand(f) >= 70 { 1000 } else { abstand(f) });
    auf(beste.unwrap_or(kandidat))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grau_und_akzent() {
        assert_eq!(umrechnen(0xFFFFFF, Farbwelt::Hell), 0xFFFFFF);
        assert_eq!(umrechnen(0x3A7BD5, Farbwelt::Hell), akzent());
        assert_eq!(umrechnen(0x123456, Farbwelt::Echt), 0x123456);
        // Spielfarben und Verlaufs-Bit bleiben
        assert_eq!(umrechnen(0xFDD835, Farbwelt::Dunkel), 0xFDD835);
        assert_eq!(umrechnen(0x80FF_FFFF, Farbwelt::Hell), 0x80FF_FFFF);
        assert!(helligkeit(umrechnen(0x202020, Farbwelt::Hell)) < 50);
        assert!(helligkeit(umrechnen(0x202020, Farbwelt::Dunkel)) > 200);
        assert!(helligkeit(umrechnen(0xF0F0F0, Farbwelt::Dunkel)) < 40);
        // die Reihenfolge der Grautöne bleibt im hellen Design
        let mut vorher = -1;
        for g in 0..=255u32 {
            let l = helligkeit(umrechnen(g << 16 | g << 8 | g, Farbwelt::Hell));
            assert!(l >= vorher, "{g:x}");
            vorher = l;
        }
    }

    #[test]
    fn grund_alter_programme() {
        for c in [0xF0F0F0, 0xE8EAEE, 0xF4F4F4, 0xF4F5F7, 0xECEEF1] {
            assert_eq!(grund_art(c, Farbwelt::Hell), Grundart::Grund, "{c:06x}");
        }
        assert_eq!(grund_art(0xFFFFFF, Farbwelt::Dunkel), Grundart::Flaeche);
        for c in [0xD8D8D8, 0xC9D6EA, 0x3A7BD5, 0x202020, 0xFFE082] {
            assert_eq!(grund_art(c, Farbwelt::Hell), Grundart::Farbe, "{c:06x}");
        }
        assert_eq!(grund_art(0xF0F0F0, Farbwelt::Echt), Grundart::Farbe);
    }

    #[test]
    fn text_immer_lesbar() {
        for w in [Farbwelt::Hell, Farbwelt::Dunkel] {
            for grund in [0xFFFFFF, 0xF0F0F0, 0xD8D8D8, 0x3A7BD5, 0xB03030, 0xC9D6EA, 0x202020, 0x2E9E6F] {
                let g = umrechnen(grund, w);
                for text in [0x000000, 0x202020, 0xFFFFFF, 0x1A3A6A, 0xB03030, 0x3A7BD5] {
                    let t = textfarbe(text, g, w);
                    let d = (helligkeit(t) - helligkeit(g)).abs();
                    assert!(d >= 70, "{w:?}: Text {text:06x} auf {grund:06x} -> {t:06x} auf {g:06x}, Abstand {d}");
                }
            }
        }
    }

    fn kontrast(a: u32, b: u32) -> f32 {
        let l = |c: u32| {
            let k = |s: u32| {
                let v = (c >> s & 255) as f32 / 255.0;
                if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * k(16) + 0.7152 * k(8) + 0.0722 * k(0)
        };
        let (x, y) = (l(a).max(l(b)), l(a).min(l(b)));
        (x + 0.05) / (y + 0.05)
    }

    /// Text hat genug Kontrast (WCAG 4,5 : 1): auf dem festen Grund, auf jedem
    /// Akzent, und auf Fensterglas über dem ungünstigsten Hintergrund.
    #[test]
    fn kontraste() {
        for (n, f) in [("alt hell", &ALT_HELL), ("alt dunkel", &ALT_DUNKEL)] {
            for (was, t, g) in [("text", f.text, f.grund), ("text2", f.text2, f.grund), ("text2/flaeche", f.text2, f.flaeche), ("orange", f.orange, f.grund), ("gruen", f.gruen, f.grund)] {
                assert!(kontrast(t, g) >= 4.5, "{n} {was}: {:.2}", kontrast(t, g));
            }
        }
        for (n, f) in [("hell", &HELL), ("dunkel", &DUNKEL)] {
            for (was, t, g) in [("text", f.text, f.grund), ("text2", f.text2, f.grund), ("text2/flaeche", f.text2, f.flaeche), ("orange", f.orange, f.grund), ("gruen", f.gruen, f.grund)] {
                assert!(kontrast(t, g) >= 4.5, "{n} {was}: {:.2}", kontrast(t, g));
            }
            assert!(kontrast(0xFFFFFF, f.rot) >= 4.5, "{n} rot");
            let rot = if f.dunkel { misch(f.rot, 0xFFFFFF, 90) } else { f.rot };
            assert!(kontrast(rot, f.grund) >= 4.5, "{n} rote Schrift");
            // Fensterglas: schlimmster Untergrund ist die Gegenfarbe
            let gegen = if f.dunkel { 0xB0A090 } else { 0x203A78 };
            let g = misch(gegen, f.fenster.ton, f.fenster.deckung);
            assert!(kontrast(f.text, g) >= 4.5, "{n} Text auf Glas: {:.2}", kontrast(f.text, g));
        }
        for (n, _, h, d) in AKZENTE {
            assert!(kontrast(0xFFFFFF, h) >= 4.5 && kontrast(0xFFFFFF, d) >= 4.5, "{n}: {:.2} {:.2}", kontrast(0xFFFFFF, h), kontrast(0xFFFFFF, d));
        }
    }
}
