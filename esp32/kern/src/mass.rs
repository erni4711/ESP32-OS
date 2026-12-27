//! Massstab eines Puffers (H4): Programme rechnen in logischen Punkten,
//! gezeichnet wird jeder Punkt des Displays. Der Massstab steht in Vierteln:
//! 4 = 1 (logisch wie Gerät), 5 = 1,25 (Guition), 8 = 2 (Waveshare).
//!
//! Regel: Eine Kante bei `x` liegt immer auf `floor(x · Mass)`, gerechnet ab
//! dem Rand des Puffers. Zwei Kästen, die logisch aneinanderstossen, tun das
//! auch auf dem Display – ohne Lücke und ohne Überdeckung.

use crate::grafik::Clip;
use core::sync::atomic::{AtomicU8, Ordering::Relaxed};

/// Massstab des Displays in Vierteln.
static DISPLAY: AtomicU8 = AtomicU8::new(4);

/// Massstab des Displays festlegen (einmal beim Start, vor dem ersten Bild).
pub fn display_setzen(m: Mass) {
    DISPLAY.store(m.0, Relaxed);
}

/// In diesem Massstab entstehen Bildschirm und Fenster.
pub fn display() -> Mass {
    Mass(DISPLAY.load(Relaxed))
}

/// Gerätepunkte der Länge `l` auf dem Display: so gross entstehen Bilder,
/// die Punkt für Punkt gezeichnet werden (Symbole, Vorschaubilder).
pub fn punkte(l: i32) -> i32 {
    display().laenge(l)
}

/// Für diesen einen Massstab ist die Firmware gebaut (`ESP32OS_MASS`, in
/// Vierteln); None = für alle (PC, Tests).
const NUR: Option<u8> = match option_env!("ESP32OS_MASS") {
    Some(s) => match s.as_bytes() {
        [z @ b'4'..=b'8'] => Some(*z - b'0'),
        _ => panic!("ESP32OS_MASS: 4, 5 oder 8"),
    },
    None => None,
};

/// Braucht diese Firmware Bilddaten im Massstab `m`? Was sie nicht braucht,
/// steht auch nicht im Flash.
pub const fn gebraucht(m: Mass) -> bool {
    match NUR {
        Some(n) => n == m.0,
        None => true,
    }
}

/// `d`, wenn diese Firmware den Massstab `m` braucht, sonst nichts.
pub const fn nur_fuer(m: Mass, d: &'static [u8]) -> &'static [u8] {
    if gebraucht(m) { d } else { &[] }
}

/// Der Massstab, für den gebaut wurde.
pub const fn gebaut() -> Option<Mass> {
    match NUR {
        Some(n) => Some(Mass(n)),
        None => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mass(u8);

impl Default for Mass {
    fn default() -> Self {
        Mass::EINS
    }
}

impl Mass {
    pub const EINS: Mass = Mass(4);
    pub const FUENF_VIERTEL: Mass = Mass(5);
    pub const ZWEI: Mass = Mass(8);

    #[inline]
    pub fn eins(self) -> bool {
        self.0 == 4
    }

    /// Aus Vierteln (1 bis 63).
    pub fn aus_vierteln(n: i32) -> Mass {
        Mass(n.clamp(1, 63) as u8)
    }

    /// `n`-fach (Schrift in Vielfachen der Zelle).
    pub fn mal(self, n: i32) -> Mass {
        Mass::aus_vierteln(self.viertel() * n)
    }

    pub fn viertel(self) -> i32 {
        i32::from(self.0)
    }

    pub fn faktor(self) -> f32 {
        f32::from(self.0) / 4.0
    }

    /// Kante `x` in Gerätepunkten (abgerundet, auch bei negativen Werten).
    #[inline]
    pub fn kante(self, x: i32) -> i32 {
        if self.eins() {
            return x;
        }
        // (Das fragt die Anzeige je Stück dutzende Male; mit 64 Bit zu rechnen
        // kostete am Waveshare jeden zwanzigsten Takt des Zeichnens. Weit
        // draussen, wo es nichts zu sehen gibt, bleibt die Kante stehen.)
        x.saturating_mul(i32::from(self.0)) >> 2
    }

    /// Gerätepunkte eines Bilds aus `w` × `h` logischen Punkten; None, wenn
    /// die Zahl nicht passt.
    pub fn anzahl(self, w: usize, h: usize) -> Option<usize> {
        if self.eins() {
            return w.checked_mul(h);
        }
        let k = |v: usize| i32::try_from(v).ok()?.checked_mul(i32::from(self.0)).map(|v| (v >> 2) as usize);
        k(w)?.checked_mul(k(h)?)
    }

    /// Länge ohne feste Lage (Radius, Schatten, Strichdicke): gerundet,
    /// aus mehr als null wird nie null.
    pub fn laenge(self, l: i32) -> i32 {
        if self.eins() || l <= 0 {
            return l;
        }
        ((l * self.viertel() + 2) >> 2).max(1)
    }

    /// Logischer Punkt, in dem der Gerätepunkt `g` liegt.
    #[inline]
    pub fn logisch(self, g: i32) -> i32 {
        if self.eins() {
            return g;
        }
        // grösstes x mit kante(x) <= g
        let q = i32::from(self.0);
        let x = (g * 4).div_euclid(q);
        if self.kante(x + 1) <= g { x + 1 } else { x }
    }

    pub fn clip(self, c: Clip) -> Clip {
        if self.eins() || c.leer() {
            return c;
        }
        Clip { x0: self.kante(c.x0), y0: self.kante(c.y0), x1: self.kante(c.x1), y1: self.kante(c.y1) }
    }

    /// Kleinstes logisches Rechteck, das die Gerätepunkte `c` enthält.
    pub fn clip_logisch(self, c: Clip) -> Clip {
        if self.eins() || c.leer() {
            return c;
        }
        Clip { x0: self.logisch(c.x0), y0: self.logisch(c.y0), x1: self.logisch(c.x1 - 1) + 1, y1: self.logisch(c.y1 - 1) + 1 }
    }
}

/// Umrechnung innerhalb eines Zeichners: Koordinaten relativ zum Ursprung.
#[derive(Clone, Copy)]
pub struct Lage {
    pub mass: Mass,
    pub ox: i32,
    pub oy: i32,
}

impl Lage {
    #[inline]
    pub fn x(&self, x: i32) -> i32 {
        self.mass.kante(x.saturating_add(self.ox)).saturating_sub(self.mass.kante(self.ox))
    }
    #[inline]
    pub fn y(&self, y: i32) -> i32 {
        self.mass.kante(y.saturating_add(self.oy)).saturating_sub(self.mass.kante(self.oy))
    }
    /// Kasten `x, y, w, h`, beide Kanten auf dem Raster.
    pub fn kasten(&self, x: i32, y: i32, w: i32, h: i32) -> (i32, i32, i32, i32) {
        let (a, b) = (self.x(x), self.y(y));
        (a, b, self.x(x.saturating_add(w.max(0))).saturating_sub(a), self.y(y.saturating_add(h.max(0))).saturating_sub(b))
    }
    pub fn l(&self, l: i32) -> i32 {
        self.mass.laenge(l)
    }
    /// Zehntelpunkte (Striche), genau.
    pub fn zehntel(&self, p: (i32, i32)) -> (i32, i32) {
        let k = |v: i32, o: i32| (((i64::from(o) * 10 + i64::from(v)) * i64::from(self.mass.viertel())) >> 2) as i32 - self.mass.kante(o) * 10;
        (k(p.0, self.ox), k(p.1, self.oy))
    }
    /// Lage mit Nachkommastellen (Bögen).
    pub fn genau(&self, p: (f32, f32)) -> (f32, f32) {
        let k = |v: f32, o: i32| (o as f32 + v) * self.mass.faktor() - self.mass.kante(o) as f32;
        (k(p.0, self.ox), k(p.1, self.oy))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kanten_lueckenlos_und_umkehrbar() {
        for m in [Mass::EINS, Mass::FUENF_VIERTEL, Mass::ZWEI] {
            for x in -50..900 {
                assert!(m.kante(x + 1) > m.kante(x));
                for g in m.kante(x)..m.kante(x + 1) {
                    assert_eq!(m.logisch(g), x, "{m:?} {g}");
                }
            }
        }
        for m in [Mass::FUENF_VIERTEL, Mass::ZWEI] {
            // ohne Ende bleibt ohne Ende
            assert!(m.kante(i32::MAX) > 1 << 28 && m.kante(i32::MIN) < -(1 << 28), "{m:?}");
            assert!(m.kante(i32::MAX / 4) <= m.kante(i32::MAX / 2) && m.kante(i32::MAX / 2) <= m.kante(i32::MAX));
        }
        assert_eq!((Mass::FUENF_VIERTEL.kante(640), Mass::FUENF_VIERTEL.kante(384)), (800, 480));
        assert_eq!((Mass::ZWEI.kante(640), Mass::ZWEI.kante(360)), (1280, 720));
    }

    #[test]
    fn kaesten_stossen_aneinander_auch_mit_ursprung() {
        for ox in 0..9 {
            let l = Lage { mass: Mass::FUENF_VIERTEL, ox, oy: ox };
            for x in -7..40 {
                let (a, _, b, _) = l.kasten(x, 0, 3, 1);
                assert_eq!(a + b, l.x(x + 3));
            }
        }
        let c = Clip { x0: 3, y0: 5, x1: 9, y1: 6 };
        let m = Mass::FUENF_VIERTEL;
        assert_eq!(m.clip_logisch(m.clip(c)), c);
    }
}
