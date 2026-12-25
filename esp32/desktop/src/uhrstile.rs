//! Z91: Uhren zur Wahl für den Sperrbildschirm und die Always-on-Anzeige
//! (nicht im Stil „KolibriOS“, der hat seine eigene). Jede zeichnet um einen
//! Mittelpunkt mit der halben Höhe `r`; das Sperrbild gibt die
//! Flächen aus Glas dazu, die Always-on-Anzeige zeichnet Grau auf Schwarz.

use crate::ui::{self, Schrift};
use core::sync::atomic::{AtomicU8, Ordering::Relaxed};
use kern::grafik::{Ecken, Zeichner};
use kern::sprache::{Sprache, aktuell};

/// Gewählte Uhr (ini `lock_clock`), Stelle in [`NAMEN`].
pub static UHR: AtomicU8 = AtomicU8::new(KRAEFTIG);
pub const KRAEFTIG: u8 = 0;
pub const SCHLANK: u8 = 1;
pub const ZEIGER: u8 = 2;
pub const RING: u8 = 3;
pub const GESTAPELT: u8 = 4;
pub const WORTE: u8 = 5;
/// Name englisch und deutsch.
pub const NAMEN: [(&str, &str); 6] = [("Bold", "Kräftig"), ("Light", "Schlank"), ("Hands", "Zeiger"), ("Ring", "Ring"), ("Stacked", "Gestapelt"), ("In words", "In Worten")];
/// Halbe Höhe auf dem Sperrbild und in der Always-on-Anzeige (wandert dort,
/// darum kleiner).
pub const R_SPERRE: i32 = 104;
pub const R_IMMER: i32 = 88;

pub fn gewaehlt() -> u8 {
    UHR.load(Relaxed).min(NAMEN.len() as u8 - 1)
}

/// Die runden und gestapelten Uhren stehen gross links, der Rest des
/// Sperrbilds rechts daneben; die Ziffern in einer Zeile oben in der Mitte.
pub fn links(welche: u8) -> bool {
    welche >= ZEIGER
}

/// Farben einer Uhr: Schrift, blasser Teil (Ring, Striche) und Betonung.
#[derive(Clone, Copy)]
pub struct Farben {
    pub text: u32,
    pub blass: u32,
    pub akzent: u32,
}

/// Uhr `welche` um (`cx`, `cy`), `r` = halbe Höhe (auf dem Sperrbild über 40,
/// darunter die Vorschau in den Einstellungen). `zeit` = Minute des Tages, None = Uhr nicht gestellt.
/// [`KRAEFTIG`] und [`GESTAPELT`] zeichnet das Sperrbild selbst (Ziffern aus
/// Glas).
pub fn zeichnen(z: &mut Zeichner<'_>, welche: u8, (cx, cy): (i32, i32), zeit: Option<u32>, r: i32, f: Farben) {
    let gross = r > 40;
    let ziffern = zeit.map_or("--:--".to_string(), |m| format!("{:02}:{:02}", m / 60 % 24, m % 60));
    match welche {
        ZEIGER => zeiger(z, (cx, cy), zeit, r, f),
        RING => {
            for i in 0..60 {
                let an = zeit.is_some_and(|m| i <= m % 60);
                // jede fünfte Minute länger
                let lang = if i % 5 == 0 { r / 7 } else { r / 11 };
                let farbe = if zeit.is_some_and(|m| i == m % 60) { f.akzent } else if an { f.text } else { f.blass };
                if gross || i % 5 == 0 {
                    strahl(z, (cx, cy), i as f32 / 60.0, (r - lang, r), if gross { 26 } else { 16 }, farbe);
                }
            }
            let stil = match r {
                ..=40 => Schrift::KleinFett,
                ..=95 => Schrift::Mittel,
                _ => Schrift::Uhr,
            };
            mitte(z, cx, cy, stil, &ziffern, f.text);
        }
        GESTAPELT => {
            let (stil, luft) = if gross { (Schrift::UhrGross, 42) } else { (Schrift::Gross, 13) };
            let (h, m) = ziffern.split_once(':').unwrap_or((&ziffern, ""));
            mitte(z, cx, cy - luft, stil, h, f.text);
            // (auf Schwarz etwas dunkler, sonst wirkt sie wie eine Zahl)
            mitte(z, cx, cy + luft, stil, m, if gross { f.akzent } else { f.text });
        }
        WORTE => {
            let (oben, unten) = zeit.map_or((String::new(), ziffern), |m| in_worten(m, aktuell() == Sprache::Deutsch));
            let (mut a, b, luft) = if gross { (Schrift::Riesig, Schrift::Riesig, 24) } else { (Schrift::Klein, Schrift::TextFett, 9) };
            if gross && kern::glatt::breite(a, &oben) > 236 {
                a = Schrift::Gross;
            }
            mitte(z, cx, cy - luft, a, &oben, f.text);
            mitte(z, cx, cy + luft, b, &unten, f.text);
            // die Minuten dazwischen als Punkte, wie bei einer Wortuhr
            if gross {
                for i in 0..4 {
                    let an = zeit.is_some_and(|m| i < m as i32 % 5);
                    z.scheibe(cx - 30 + i * 20, cy + 68, 7, if an { f.akzent } else { f.blass });
                }
            }
        }
        _ => mitte(z, cx, cy, match (welche, gross) {
            (SCHLANK, true) => Schrift::UhrGross,
            (SCHLANK, false) => Schrift::Riesig,
            (_, true) => Schrift::UhrGross,
            (_, false) => Schrift::Gross,
        }, &ziffern, f.text),
    }
}

fn mitte(z: &mut Zeichner<'_>, cx: i32, cy: i32, stil: Schrift, s: &str, farbe: u32) {
    let b = kern::glatt::breite(stil, s).min(600);
    ui::z_text(z, cx - b / 2, cy, 600, stil, s, farbe);
}

/// Strich vom Mittelpunkt nach aussen: `teil` = Anteil der Umdrehung ab oben,
/// von `ab` bis `bis` Punkte vom Mittelpunkt, `dicke` in Zehntelpunkten.
fn strahl(z: &mut Zeichner<'_>, (cx, cy): (i32, i32), teil: f32, (ab, bis): (i32, i32), dicke: i32, farbe: u32) {
    let (s, c) = (teil * core::f32::consts::TAU).sin_cos();
    let p = |r: i32| (cx * 10 + (s * r as f32 * 10.0).round() as i32, cy * 10 - (c * r as f32 * 10.0).round() as i32);
    z.strich(p(ab), p(bis), dicke, farbe);
}

/// Zifferblatt mit Stunden- und Minutenzeiger.
fn zeiger(z: &mut Zeichner<'_>, mitte: (i32, i32), zeit: Option<u32>, r: i32, f: Farben) {
    for i in 0..12 {
        let viertel = i % 3 == 0;
        strahl(z, mitte, i as f32 / 12.0, (r * if viertel { 76 } else { 82 } / 100, r * 90 / 100), if viertel { r * 10 / 18 } else { r * 10 / 34 }, f.text);
    }
    if let Some(m) = zeit {
        strahl(z, mitte, (m % 720) as f32 / 720.0, (0, r * 48 / 100), r * 10 / 9, f.text);
        strahl(z, mitte, (m % 60) as f32 / 60.0, (0, r * 70 / 100), r * 10 / 13, f.text);
    }
    z.rund(mitte.0 - r / 9, mitte.1 - r / 9, r / 9 * 2, r / 9 * 2, Ecken::rund(r / 9), f.akzent);
}

/// Uhrzeit in Worten auf fünf Minuten (abgerundet), zwei Zeilen.
pub fn in_worten(minute: u32, deutsch: bool) -> (String, String) {
    let (h, m) = (minute / 60 % 24, minute % 60 / 5);
    if deutsch {
        const STUNDE: [&str; 12] = ["zwölf", "eins", "zwei", "drei", "vier", "fünf", "sechs", "sieben", "acht", "neun", "zehn", "elf"];
        // ab „fünf vor halb“ zählt die nächste Stunde
        let stunde = STUNDE[((h + u32::from(m >= 5)) % 12) as usize];
        let vor = ["", "fünf nach", "zehn nach", "Viertel nach", "zwanzig nach", "fünf vor halb", "halb", "fünf nach halb", "zwanzig vor", "Viertel vor", "zehn vor", "fünf vor"][m as usize];
        return match (h, m) {
            (0, 0) => ("es ist".into(), "Mitternacht".into()),
            (_, 0) => ("es ist".into(), format!("{} Uhr", if h % 12 == 1 { "ein" } else { stunde })),
            _ => (vor.into(), stunde.into()),
        };
    }
    const HOUR: [&str; 12] = ["twelve", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven"];
    let stunde = HOUR[((h + u32::from(m >= 7)) % 12) as usize];
    let vor = ["", "five past", "ten past", "quarter past", "twenty past", "twenty-five past", "half past", "twenty-five to", "twenty to", "quarter to", "ten to", "five to"][m as usize];
    match (h, m) {
        (0, 0) => ("it is".into(), "midnight".into()),
        (12, 0) => ("it is".into(), "noon".into()),
        (_, 0) => ("it is".into(), format!("{stunde} o'clock")),
        _ => (vor.into(), stunde.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uhrzeit_in_worten() {
        let w = |h: u32, m: u32, deutsch: bool| {
            let (a, b) = in_worten(h * 60 + m, deutsch);
            format!("{a} {b}")
        };
        for (h, m, soll) in [
            (0, 0, "es ist Mitternacht"),
            (0, 4, "es ist Mitternacht"),
            (0, 5, "fünf nach zwölf"),
            (1, 0, "es ist ein Uhr"),
            (1, 15, "Viertel nach eins"),
            (12, 0, "es ist zwölf Uhr"),
            (12, 30, "halb eins"),
            (16, 24, "zwanzig nach vier"),
            (16, 25, "fünf vor halb fünf"),
            (16, 35, "fünf nach halb fünf"),
            (16, 41, "zwanzig vor fünf"),
            (23, 59, "fünf vor zwölf"),
        ] {
            assert_eq!(w(h, m, true), soll, "{h}:{m:02}");
        }
        for (h, m, soll) in [
            (0, 0, "it is midnight"),
            (12, 3, "it is noon"),
            (13, 0, "it is one o'clock"),
            (16, 30, "half past four"),
            (16, 34, "half past four"),
            (16, 35, "twenty-five to five"),
            (23, 45, "quarter to twelve"),
        ] {
            assert_eq!(w(h, m, false), soll, "{h}:{m:02}");
        }
    }
}
