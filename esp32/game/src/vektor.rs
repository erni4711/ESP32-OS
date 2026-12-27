//! Zeilenstücke füllen und mischen: am Board acht Punkte auf einmal
//! (firmware/komponenten/esp32os/glas.c), sonst einzeln – Punkt für Punkt
//! dasselbe. Die Vektorbefehle brauchen 16-Byte-Grenzen; was davor und
//! dahinter übrig bleibt, geht überall den einfachen Weg.

use crate::gfx::mix;

/// Acht Punkte, ausgerichtet für die Vektorbefehle.
#[derive(Clone, Copy)]
#[repr(C, align(16))]
struct Acht([u16; 8]);

#[cfg(target_os = "espidf")]
unsafe extern "C" {
    fn esp32os_fuellen(z: *mut u16, gruppen: i32, c: u16);
    fn esp32os_faerben(z: *mut u16, gruppen: i32, c: u16, t: i32);
}

#[inline]
fn teilen(s: &mut [u16]) -> (&mut [u16], &mut [Acht], &mut [u16]) {
    // SAFETY: `Acht` sind acht u16 hintereinander, jeder Inhalt ist gültig.
    unsafe { s.align_to_mut() }
}

/// Alle Punkte auf `c`.
#[inline(never)]
pub fn fuellen(s: &mut [u16], c: u16) {
    let (vorn, mitte, hinten) = teilen(s);
    vorn.fill(c);
    #[cfg(target_os = "espidf")]
    // SAFETY: so viele ausgerichtete Gruppen stehen in `mitte`.
    unsafe {
        esp32os_fuellen(mitte.as_mut_ptr().cast(), mitte.len() as i32, c);
    }
    #[cfg(not(target_os = "espidf"))]
    mitte.fill(Acht([c; 8]));
    hinten.fill(c);
}

/// Jeden Punkt mit Anteil `t` (0..=32) von `c` mischen, genau wie [`mix`].
#[inline(never)]
pub fn faerben(s: &mut [u16], c: u16, t: u32) {
    let t = t.min(32);
    let (vorn, mitte, hinten) = teilen(s);
    #[cfg(target_os = "espidf")]
    // SAFETY: so viele ausgerichtete Gruppen stehen in `mitte`.
    unsafe {
        esp32os_faerben(mitte.as_mut_ptr().cast(), mitte.len() as i32, c, t as i32);
    }
    #[cfg(not(target_os = "espidf"))]
    mitte.iter_mut().flat_map(|a| &mut a.0).for_each(|p| *p = mix(*p, c, t));
    vorn.iter_mut().chain(hinten).for_each(|p| *p = mix(*p, c, t));
}

/// Rechnet das eingebaute [`fuellen`] und [`faerben`] wie Punkt für Punkt –
/// bei jedem Anteil, jeder Lage und Länge? Auch der Punkt davor und dahinter
/// wird verglichen. Die Firmware fragt beim Start.
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn pruefen() -> bool {
    let mut z = 0x2468_ACE1u32;
    let mut zahl = || {
        z = z.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (z >> 12) as u16
    };
    let mut gleich = true;
    for t in 0..=32 {
        // (Farben mit allen Grenzfällen, Anfang 0 bis 7, Länge 0 bis 69)
        let c = [0, 0xFFFF, 0x07E0, 0xF81F, zahl(), zahl()][t % 6];
        let mut alt = [0u16; 80];
        for p in &mut alt {
            *p = zahl();
        }
        (alt[20], alt[21], alt[22]) = (0, 0xFFFF, 0x07E0);
        let ab = 1 + t % 8;
        let bis = ab + t * 23 % 70;
        let (mut gemischt, mut voll) = (alt, alt);
        faerben(&mut gemischt[ab..bis], c, t as u32);
        fuellen(&mut voll[ab..bis], c);
        for i in 0..80 {
            let (m, v) = if i >= ab && i < bis { (mix(alt[i], c, t as u32), c) } else { (alt[i], alt[i]) };
            gleich &= gemischt[i] == m && voll[i] == v;
        }
    }
    gleich
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stuecke_wie_punkt_fuer_punkt() {
        assert!(pruefen());
        let mut feld = [0x1234u16; 64];
        for ab in 0..20 {
            for bis in ab..64 {
                for t in [0, 1, 13, 31, 32, 40] {
                    let (mut a, mut b) = (feld, feld);
                    faerben(&mut a[ab..bis], 0xC71C, t);
                    b[ab..bis].iter_mut().for_each(|p| *p = mix(*p, 0xC71C, t));
                    assert_eq!(a, b, "{ab}..{bis}, Anteil {t}");
                }
                let mut a = feld;
                fuellen(&mut a[ab..bis], 7);
                assert!(a.iter().enumerate().all(|(i, &p)| p == if (ab..bis).contains(&i) { 7 } else { feld[i] }));
            }
            feld[ab] = 0xFFFF - ab as u16 * 771;
        }
    }
}
