//! Z163: Temperatur und Luftfeuchte im Raum, von einem SHT3x am I²C-Bus
//! (GPIO 7/8, Adresse 0x44). Die Firmware misst, das Wetter zeigt es. Idee,
//! Prüfsumme und Umrechnung: erni4711.

use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// Zuletzt gemessen: Zehntelgrad + 1000 in den oberen, Prozent in den unteren
/// 16 Bit; 0 = kein Fühler.
static WERT: AtomicU32 = AtomicU32::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Messung {
    pub zehntelgrad: i32,
    pub prozent: u32,
}

impl Messung {
    /// „21,4°“
    pub fn grad(&self) -> String {
        let z = self.zehntelgrad;
        format!("{}{}{}{}°", if z < 0 { "−" } else { "" }, z.abs() / 10, kern::sprache::t(".", ","), z.abs() % 10)
    }
}

pub fn setzen(m: Option<Messung>) {
    WERT.store(m.map_or(0, |m| ((m.zehntelgrad.clamp(-999, 9999) + 1000) as u32) << 16 | m.prozent.min(100)), Relaxed);
}

pub fn messung() -> Option<Messung> {
    let w = WERT.load(Relaxed);
    (w != 0).then(|| Messung { zehntelgrad: (w >> 16) as i32 - 1000, prozent: w & 0xFFFF })
}

/// CRC-8 von Sensirion (Polynom 0x31, Anfang 0xFF).
fn pruefsumme(b: &[u8]) -> u8 {
    b.iter().fold(0xFF, |s, x| (0..8).fold(s ^ x, |s, _| if s & 0x80 != 0 { s << 1 ^ 0x31 } else { s << 1 }))
}

/// Antwort des Fühlers: zwei Wörter (Temperatur, Feuchte), je mit Prüfsumme.
pub fn entschluesseln(d: [u8; 6]) -> Option<Messung> {
    if pruefsumme(&d[..2]) != d[2] || pruefsumme(&d[3..5]) != d[5] {
        return None;
    }
    let wort = |a: u8, b: u8| i32::from(u16::from_be_bytes([a, b]));
    Some(Messung { zehntelgrad: (1750 * wort(d[0], d[1]) + 32767) / 65535 - 450, prozent: ((100 * wort(d[3], d[4]) + 32767) / 65535) as u32 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn antwort_des_fuehlers() {
        // Beispiel aus dem Datenblatt
        assert_eq!(pruefsumme(&[0xBE, 0xEF]), 0x92);
        assert_eq!(entschluesseln([0, 0, 0x81, 0xFF, 0xFF, 0xAC]), Some(Messung { zehntelgrad: -450, prozent: 100 }));
        assert_eq!(entschluesseln([0xFF, 0xFF, 0xAC, 0, 0, 0x81]), Some(Messung { zehntelgrad: 1300, prozent: 0 }));
        assert_eq!(entschluesseln([1, 0, 0x81, 0xFF, 0xFF, 0xAC]), None);
        assert_eq!(entschluesseln([0, 0, 0x81, 0xFF, 0xFE, 0xAC]), None);
    }

    #[test]
    fn gemerkt_und_geschrieben() {
        assert_eq!(messung(), None);
        for (z, p, s) in [(214, 48, "21.4°"), (-5, 100, "−0.5°"), (0, 0, "0.0°"), (-450, 1, "−45.0°")] {
            let m = Messung { zehntelgrad: z, prozent: p };
            setzen(Some(m));
            assert_eq!((messung(), m.grad()), (Some(m), s.to_string()));
        }
        setzen(None);
        assert_eq!(messung(), None);
    }
}
