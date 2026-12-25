//! Dunkles Design: Farben der Programmfenster umrechnen.
//!
//! Die Programme (auch C-Programme aus KolibriOS) zeichnen mit festen
//! Farben über die Systemfunktionen. Ist das dunkle Design an, rechnet der
//! Kern die Farben normaler Fenster (Ebene 0) beim Zeichnen um: Grautöne
//! (Hintergründe, Rahmen, Text) werden in der Helligkeit umgekehrt, der
//! Farbstich bleibt; kräftige Farben (blaue Knöpfe, rote Warnungen, Bilder)
//! bleiben, wie sie sind. Text nimmt die Farbe, die sich vom Hintergrund
//! unter ihm besser abhebt – weisse Schrift auf einem blauen Knopf bleibt
//! weiss, schwarze Schrift auf (jetzt dunklem) Grau wird hell.
//! Bilder (Funktionen 7, 65, 73) werden nie umgerechnet.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// Dunkles Design an (Einstellungen → Anzeige).
pub static AN: AtomicBool = AtomicBool::new(false);

/// Ab diesem Abstand zwischen hellstem und dunkelstem Kanal gilt eine Farbe
/// als kräftig und bleibt.
const KRAEFTIG: i32 = 56;

fn kanaele(c: u32) -> (i32, i32, i32) {
    ((c >> 16 & 0xFF) as i32, (c >> 8 & 0xFF) as i32, (c & 0xFF) as i32)
}

/// Wahrgenommene Helligkeit 0–255.
pub fn helligkeit(c: u32) -> i32 {
    let (r, g, b) = kanaele(c);
    (r * 299 + g * 587 + b * 114) / 1000
}

/// Farbe für das dunkle Design (nur die unteren 24 Bit; die oberen Bits –
/// Verlauf, Invertieren – bleiben). Weiss wird zu 0x1E2024, Schwarz zu
/// 0xE4E6EA; der Farbstich (Abstand der Kanäle zum Mittel) bleibt.
pub fn farbe(c: u32) -> u32 {
    let (r, g, b) = kanaele(c);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    if max - min >= KRAEFTIG {
        return c;
    }
    let l = helligkeit(c);
    // umgekehrt und zusammengedrückt: 255 → 30, 0 → 228
    let neu = 30 + (255 - l) * 198 / 255;
    let d = neu - l;
    let k = |v: i32| (v + d).clamp(0, 255) as u32;
    // leicht bläulich wie die Taskleiste
    let blau = |v: i32| (v + d + 4).clamp(0, 255) as u32;
    c & 0xFF00_0000 | k(r) << 16 | k(g) << 8 | blau(b)
}

/// Kontrast zweier Farben (Helligkeitsabstand).
fn kontrast(a: u32, b: u32) -> i32 {
    (helligkeit(a) - helligkeit(b)).abs()
}

/// Textfarbe auf dem Hintergrund `grund` (schon umgerechnet): die
/// ursprüngliche oder die umgerechnete – je nachdem, welche sich besser
/// abhebt.
pub fn textfarbe(c: u32, grund: u32) -> u32 {
    // kräftige dunkle Schrift (z. B. dunkelblau) auf dunklem Grund:
    // aufgehellt im selben Farbton (60 % Richtung Weiss)
    let (r, g, b) = kanaele(c);
    let hell = |v: i32| (v + (255 - v) * 3 / 5) as u32;
    let aufgehellt = c & 0xFF00_0000 | hell(r) << 16 | hell(g) << 8 | hell(b);
    [farbe(c), aufgehellt].into_iter().fold(c, |beste, k| if kontrast(k, grund) > kontrast(beste, grund) { k } else { beste })
}

/// Dunkles Design ein-/ausschalten: Skin neu anwenden (Titelleisten),
/// alle Fenster neu zeichnen lassen.
pub fn setzen(an: bool) {
    if AN.swap(an, Relaxed) != an {
        crate::skin::neu_anwenden();
    }
}

/// Skin-Bild (Titelleiste) umrechnen.
pub fn bild(px: &mut [u32]) {
    for p in px {
        *p = farbe(*p) & 0xFF_FFFF;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grau_wird_umgekehrt_farbe_bleibt() {
        assert!(helligkeit(farbe(0xFFFFFF)) < 40);
        assert!(helligkeit(farbe(0x000000)) > 210);
        assert!(helligkeit(farbe(0xE8EAEE)) < 60);
        // Kräftiges Blau (Knopf) und Rot bleiben
        assert_eq!(farbe(0x3A7BD5), 0x3A7BD5);
        assert_eq!(farbe(0xC04040), 0xC04040);
        // obere Bits (Verlauf) bleiben
        assert_eq!(farbe(0x80FF_FFFF) & 0xFF00_0000, 0x8000_0000);
    }

    #[test]
    fn text_hebt_sich_ab() {
        // weiss auf blauem Knopf bleibt weiss
        assert_eq!(textfarbe(0xFFFFFF, 0x3A7BD5), 0xFFFFFF);
        // schwarz auf (dunkel gewordenem) Hellgrau wird hell
        let t = textfarbe(0x000000, farbe(0xE8EAEE));
        assert!(helligkeit(t) > 200);
        // dunkelblaue Schrift auf (jetzt dunklem) Weiss: aufgehellt, Blau bleibt
        let t = textfarbe(0x1A3D7A, farbe(0xFFFFFF));
        assert!(helligkeit(t) > 150 && (t & 0xFF) > (t >> 16 & 0xFF), "{t:06x}");
        // schwarz auf blauem Knopf bleibt (besserer Kontrast als hell)
        assert_eq!(textfarbe(0x000000, 0x9CC8FF), 0x000000);
    }
}
