//! Zufall für Passwörter und Schlüssel.
//!
//! Der Zufallsgenerator des Chips bekommt ohne Funkteil nur im Bootloader
//! echtes Rauschen, danach rechnet er bloss weiter. Darum holt die Firmware
//! gleich beim Start einmal 256 Bit Rauschen des Wandlers ([`saeen`]), und jede
//! Zahl entsteht aus dieser Saat, einem Zähler, dem Augenblick auf die
//! Nanosekunde und dem Generator des Chips zusammen.

use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::hash::{BuildHasher, Hasher, RandomState};

static SAAT: [AtomicU32; 8] = [const { AtomicU32::new(0) }; 8];
static NUMMER: AtomicU32 = AtomicU32::new(0);

/// Rauschen dazugeben (vom Start der Firmware).
pub fn saeen(rauschen: [u32; 8]) {
    for (s, r) in SAAT.iter().zip(rauschen) {
        s.fetch_xor(r, Relaxed);
    }
}

/// Die nächste Zufallszahl.
pub fn zahl() -> u64 {
    let mut h = RandomState::new().build_hasher();
    for s in &SAAT {
        h.write_u32(s.load(Relaxed));
    }
    h.write_u32(NUMMER.fetch_add(1, Relaxed));
    h.write_u64(crate::zeit::nanos());
    h.finish()
}

/// Gleichverteilte Zahl unter `n`.
pub fn unter(n: u32) -> u32 {
    // was über dem letzten Vielfachen von n liegt, bevorzugte die ersten
    let grenze = u32::MAX - u32::MAX % n;
    loop {
        let z = zahl() as u32;
        if z < grenze {
            return z % n;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gleichmaessig() {
        saeen([7; 8]);
        let mut n = [0; 10];
        for _ in 0..20_000 {
            n[unter(10) as usize] += 1;
        }
        assert!(n.iter().all(|n| (1_800..2_200).contains(n)), "{n:?}");
        let mut z: Vec<u64> = (0..1000).map(|_| zahl()).collect();
        z.sort_unstable();
        z.dedup();
        assert_eq!(z.len(), 1000);
    }
}
