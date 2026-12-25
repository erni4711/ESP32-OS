//! Z94: Akzentfarbe „Automatisch“ – die Farbe aus `thema::AKZENTE`, die am
//! besten zum Hintergrundbild passt (auch zum eigenen Bild). Eine der festen
//! Farben, keine freie: Weisse Schrift darauf bleibt so immer lesbar.

use core::sync::atomic::{AtomicU8, Ordering::Relaxed};
use kern::thema::AKZENTE;

/// Wahl des Nutzers: eine feste Farbe, automatisch (ini `accent=auto`) oder
/// noch keine – dann automatisch, im Stil „KolibriOS“ das alte Blau.
pub static WAHL: AtomicU8 = AtomicU8::new(OFFEN);
pub const FEST: u8 = 0;
pub const AUTO: u8 = 1;
pub const OFFEN: u8 = 2;

/// Richtet sich die Farbe jetzt nach dem Hintergrund?
pub fn automatisch() -> bool {
    match WAHL.load(Relaxed) {
        FEST => false,
        AUTO => true,
        _ => !kern::thema::oldschool(),
    }
}

/// Stelle von Graphit in [`AKZENTE`] – für Bilder fast ohne Farbe.
const GRAPHIT: u8 = 8;

/// Farbton in Grad, Sättigung und Helligkeit (0 bis 255).
fn ton(c: u32) -> (i32, i32, i32) {
    let (r, g, b) = ((c >> 16 & 255) as i32, (c >> 8 & 255) as i32, (c & 255) as i32);
    let (hell, dunkel) = (r.max(g).max(b), r.min(g).min(b));
    let d = hell - dunkel;
    if d == 0 {
        return (0, 0, hell);
    }
    let h = match hell {
        _ if hell == r => 60 * (g - b) / d,
        _ if hell == g => 120 + 60 * (b - r) / d,
        _ => 240 + 60 * (r - g) / d,
    };
    (h.rem_euclid(360), 255 * d / hell, hell)
}

/// Passende Akzentfarbe (Stelle in [`AKZENTE`]) zu den Bildpunkten: der
/// Farbton, der am meisten Fläche mal Buntheit hat.
pub fn passend(px: impl Iterator<Item = u32>) -> u8 {
    // Buntheit je 10 Grad
    let mut tone = [0i64; 36];
    let mut n = 0i64;
    for c in px {
        let (h, s, v) = ton(c);
        n += 1;
        // Fläche mal Buntheit; fast graue Punkte zählen nicht
        tone[(h / 10) as usize % 36] += i64::from((s * v / 255 - 14).max(0));
    }
    let summe: i64 = tone.iter().sum();
    // im Mittel kaum Farbe: grau
    if n == 0 || summe / n < 5 {
        return GRAPHIT;
    }
    // Nachbarn mitzählen, sonst zerfällt ein Verlauf in viele Stufen
    let glatt = |i: usize| tone[(i + 35) % 36] + 2 * tone[i] + tone[(i + 1) % 36];
    let i = (0..36).max_by_key(|&i| glatt(i)).unwrap_or(0);
    let h = i as i32 * 10 + 5;
    let fern = |a: i32| {
        let d = (a - h).rem_euclid(360);
        d.min(360 - d)
    };
    (0..GRAPHIT).min_by_key(|&k| fern(ton(AKZENTE[usize::from(k)].2).0)).unwrap_or(0)
}

/// Passend zum jetzigen Hintergrund; None, solange keiner da ist.
pub fn zum_hintergrund() -> Option<u8> {
    let k = kern::glas::desktop()?;
    let p = k.verkleinert(64, 36);
    Some(passend(p.px.iter().map(|&c| kern::grafik::von565(c))))
}

/// Nach einem Wechsel von Hintergrund, Design oder Stil: Farbe nachführen.
pub fn nachfuehren() {
    let neu = if automatisch() {
        zum_hintergrund()
    } else {
        (WAHL.load(Relaxed) == OFFEN).then_some(0)
    };
    if let Some(i) = neu {
        kern::thema::AKZENT.store(i, Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn farbe_zum_bild() {
        let name = |i: u8| AKZENTE[usize::from(i)].0;
        for (c, soll) in [
            (0x3A7AC0, "Blue"),
            (0x1E8A3C, "Green"),
            (0xE08020, "Orange"),
            (0xC02020, "Red"),
            (0xE040A0, "Pink"),
            (0x9030D0, "Purple"),
            (0x10A0B0, "Turquoise"),
            (0x808488, "Graphite"),
            (0xFFFFFF, "Graphite"),
            (0x000000, "Graphite"),
        ] {
            assert_eq!(name(passend(core::iter::repeat_n(c, 100))), soll, "{c:06x}");
        }
        // die grössere Fläche zählt; ein grauer Rest ändert nichts
        let bild = core::iter::repeat_n(0x1E8A3C, 60).chain(core::iter::repeat_n(0xC02020, 30)).chain(core::iter::repeat_n(0x707070, 300));
        assert_eq!(name(passend(bild)), "Green");
        assert_eq!(passend(core::iter::empty()), GRAPHIT);
        // jede feste Farbe findet sich selbst
        for (i, a) in AKZENTE.iter().enumerate().take(usize::from(GRAPHIT)) {
            assert_eq!(name(passend(core::iter::repeat_n(a.2, 10))), AKZENTE[i].0);
        }
    }

    /// Mitgelieferte Motive: stabil in hell und dunkel, nicht alle gleich.
    #[test]
    fn motive() {
        let farben: Vec<_> = (0..crate::shell::MOTIVE.len())
            .map(|i| {
                [false, true].map(|dunkel| {
                    let p = crate::shell::hintergrund_puffer(&crate::konfig::Hintergrund::Motiv(i), dunkel, 64, 36);
                    AKZENTE[usize::from(passend(p.px.iter().map(|&c| kern::grafik::von565(c))))].0
                })
            })
            .collect();
        println!("{farben:?}");
        assert!(farben.iter().any(|f| f[0] != farben[0][0]), "{farben:?}");
    }
}
