//! Kommazahlen lesen, ohne die 15 KB Tabellen und Code, die
//! `str::parse::<f64>` ins Abbild bringt. Auch das Spiel (`pudding-core`, ohne
//! std) bindet diese Datei ein.

/// Bis hier ist eine Zehnerpotenz als f64 genau.
const ZEHN: [f64; 23] = [
    1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16, 1e17, 1e18, 1e19, 1e20, 1e21, 1e22,
];

/// Liest „-12.5“, „.5“, „5.“ oder „1e-3“ wie `str::parse`, richtig gerundet.
/// „inf“ und „nan“ gelten nicht als Zahl.
pub fn lesen(s: &str) -> Option<f64> {
    let (minus, b) = match s.as_bytes() {
        [b'-', rest @ ..] => (true, rest),
        [b'+', rest @ ..] => (false, rest),
        b => (false, b),
    };
    // Wert = m · 10^e; `genau`: keine Ziffer ging verloren
    let (mut m, mut e, mut genau) = (0u64, 0i32, true);
    let (mut i, mut ziffern, mut komma) = (0, 0u32, false);
    while let Some(&z) = b.get(i) {
        match z {
            b'0'..=b'9' => {
                ziffern += 1;
                if m < 1_000_000_000_000_000_000 {
                    m = m * 10 + u64::from(z - b'0');
                    e -= i32::from(komma);
                } else {
                    genau &= z == b'0';
                    e += i32::from(!komma);
                }
            }
            b'.' if !komma => komma = true,
            _ => break,
        }
        i += 1;
    }
    if ziffern == 0 {
        return None;
    }
    if let Some(b'e' | b'E') = b.get(i) {
        let (weniger, h) = match &b[i + 1..] {
            [b'-', rest @ ..] => (true, rest),
            [b'+', rest @ ..] => (false, rest),
            h => (false, h),
        };
        if h.is_empty() || !h.iter().all(u8::is_ascii_digit) {
            return None;
        }
        let h = h.iter().fold(0i32, |a, z| (a * 10 + i32::from(z - b'0')).min(100_000));
        e += if weniger { -h } else { h };
    } else if i < b.len() {
        return None;
    }
    // Zahl und Zehnerpotenz sind genau, also rundet nur die eine Rechnung
    if genau && m <= 1 << 53 && e.unsigned_abs() <= 22 {
        let p = ZEHN[e.unsigned_abs() as usize];
        let w = if e < 0 { m as f64 / p } else { m as f64 * p };
        return Some(if minus { -w } else { w });
    }
    schwierig(s)
}

/// Viele Stellen oder grosse Exponenten: am Board rechnet `strtod`, das die
/// C-Teile ohnehin mitbringen.
#[cfg(target_os = "espidf")]
fn schwierig(s: &str) -> Option<f64> {
    extern crate alloc;
    unsafe extern "C" {
        fn strtod(s: *const core::ffi::c_char, ende: *mut *mut core::ffi::c_char) -> f64;
    }
    let mut z = alloc::vec::Vec::with_capacity(s.len() + 1);
    z.extend_from_slice(s.as_bytes());
    z.push(0);
    // SAFETY: `z` endet mit 0 und enthält nur, was `lesen` als Zahl erkannt hat
    Some(unsafe { strtod(z.as_ptr().cast(), core::ptr::null_mut()) })
}

#[cfg(not(target_os = "espidf"))]
fn schwierig(s: &str) -> Option<f64> {
    s.parse().ok()
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::lesen;
    use std::format;

    #[test]
    fn wie_die_standardbibliothek() {
        for s in ["0", "-0", "1", "-12.5", "+3.25", ".5", "5.", "0.1", "1e3", "1E-7", "2.5e+10", "9007199254740993", "123456789012345678901234567890", "0.30000000000000004", "1e22", "1e23", "1e-400", "1e400", "1.7976931348623157e308", "4.9e-324", "00012.500"] {
            let soll: f64 = s.parse().unwrap();
            assert_eq!(lesen(s).unwrap().to_bits(), soll.to_bits(), "{s}");
        }
        for s in ["", "-", "+", ".", "-.", "e5", "1e", "1e+", "1.2.3", "1,5", " 1", "1 ", "0x10", "inf", "nan", "--5", "1e5x"] {
            assert_eq!(lesen(s), None, "{s:?}");
        }
        // viele zufällige Werte in beiden Schreibweisen
        let mut z = 0x1234_5678_9abc_def1u64;
        for _ in 0..200_000 {
            z ^= z << 13;
            z ^= z >> 7;
            z ^= z << 17;
            let w = f64::from_bits(z);
            if w.is_finite() {
                for s in [format!("{w:e}"), format!("{}", (z as i64 >> 20) as f64 / 1000.0)] {
                    assert_eq!(lesen(&s).unwrap().to_bits(), s.parse::<f64>().unwrap().to_bits(), "{s}");
                }
            }
        }
    }
}
