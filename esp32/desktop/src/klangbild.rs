//! Z96: Klangbild in Musik und Radio – was gleich zu hören ist, als Wellen,
//! die vom Startknopf nach aussen laufen: innen die Bässe, aussen die Höhen.
//!
//! Gerechnet wird aus dem Ringpuffer der Tonausgabe ([`kern::ton::lauschen`]):
//! 1024 Werte, schnelle Fourier-Transformation, 12 Bänder von 60 Hz bis 9 kHz.
//! Ein Schritt kostet am Board unter 1 ms und läuft höchstens 25-mal in der
//! Sekunde, nur solange man das Fenster sieht. Ohne „Animationen“ und im Stil
//! „KolibriOS“ gibt es kein Klangbild.

use crate::ui::{self, Lage};
use core::sync::atomic::Ordering::Relaxed;
use kern::grafik::Zeichner;
use kern::sys;

/// (nach aussen bleibt Platz für „Zufall“ und „Wiederholen“)
const BAENDER: usize = 12;
const N: usize = 1024;
/// Zeit zwischen zwei Bildern (1/100 s).
const TAKT: u32 = 4;
/// Leiser als so (dB) wird nichts mehr angehoben.
const LEISE: f32 = -58.0;
/// Balken je Seite nebeneinander: Abstand und Breite.
const SCHRITT: i32 = 11;
const BREIT: i32 = 5;

#[derive(Default)]
pub struct Klangbild {
    /// Höhe je Band (0–1), wie gezeigt
    stufen: [f32; BAENDER],
    /// Wie weit eingeblendet (0–1): beim Anhalten verschwindet es weich
    da: f32,
    zuletzt: u32,
    /// Lautestes Band der letzten Sekunden (dB unter Vollaussteuerung): daran
    /// misst sich die Höhe – im Ring liegt der Ton schon so leise, wie der
    /// Regler steht
    pegel: f32,
    /// Arbeitsspeicher: Realteil, Imaginärteil, Drehfaktoren, Fenster
    re: Vec<f32>,
    im: Vec<f32>,
    dreh: Vec<(f32, f32)>,
    fenster: Vec<f32>,
}

impl Klangbild {
    /// Soll es überhaupt laufen? (Sperre und dunkler Schirm: niemand sieht es)
    pub fn an() -> bool {
        kern::fenster::BEWEGUNG.load(Relaxed) && !kern::thema::oldschool() && !crate::sperre::GESPERRT.load(Relaxed) && !crate::sperre::SCHLAEFT.load(Relaxed) && sys::sichtbar()
    }

    /// Weiterrechnen; true: neu zeichnen. `spielt`: es kommt Ton.
    pub fn schritt(&mut self, spielt: bool) -> bool {
        if !spielt && self.da == 0.0 {
            return false;
        }
        let jetzt = sys::zeitzaehler();
        if jetzt.wrapping_sub(self.zuletzt) < TAKT {
            return false;
        }
        self.zuletzt = jetzt;
        if !Self::an() {
            // stehen lassen, was da ist; beim nächsten ganzen Zeichnen ist es weg
            (self.da, self.stufen) = (0.0, [0.0; BAENDER]);
            return false;
        }
        self.da = if spielt { (self.da + 0.2).min(1.0) } else { (self.da - 0.2).max(0.0) };
        let ziel = if spielt { self.rechnen().map(|db| huegel(self.hoehen(db))) } else { None };
        for (i, s) in self.stufen.iter_mut().enumerate() {
            // schnell hinauf, langsam zurück
            *s = ziel.map_or(0.0, |z| z[i]).max(*s * 0.84 - 0.008).clamp(0.0, 1.0);
        }
        true
    }

    /// Höhen 0–1 aus den Pegeln: das lauteste Band reicht fast ganz hinauf,
    /// 42 dB darunter ist nichts mehr zu sehen. Stille bleibt Stille.
    fn hoehen(&mut self, db: [f32; BAENDER]) -> [f32; BAENDER] {
        let laut = db.into_iter().fold(f32::MIN, f32::max);
        // sofort hinauf, mit 2,5 dB je Sekunde zurück
        self.pegel = laut.max(if self.pegel == 0.0 { LEISE } else { self.pegel - 0.1 }).clamp(LEISE, -0.1);
        db.map(|d| ((d - self.pegel) / 42.0 + 0.96).clamp(0.0, 1.0))
    }

    /// Pegel der Bänder (dB) für die nächsten 46 ms Ton; None: zu wenig im
    /// Puffer.
    fn rechnen(&mut self) -> Option<[f32; BAENDER]> {
        if self.fenster.is_empty() {
            let winkel = |i: usize, n: usize| core::f32::consts::TAU * i as f32 / n as f32;
            self.fenster = (0..N).map(|i| 0.5 - 0.5 * winkel(i, N).cos()).collect();
            self.dreh = (0..N / 2).map(|i| (winkel(i, N).cos(), -winkel(i, N).sin())).collect();
            (self.re, self.im) = (vec![0.0; N], vec![0.0; N]);
        }
        if !kern::ton::lauschen(&mut self.re) {
            return None;
        }
        self.re.iter_mut().zip(&self.fenster).for_each(|(r, f)| *r *= f);
        self.im.fill(0.0);
        fourier(&mut self.re, &mut self.im, &self.dreh);
        let staerke = |k: usize| self.re[k] * self.re[k] + self.im[k] * self.im[k];
        Some(core::array::from_fn(|b| {
            let (von, bis) = (grenze(b), grenze(b + 1));
            // stärkste Stelle des Bands; schmale Bänder unten haben oft nur eine
            let (i0, i1) = (von.round().max(1.0) as usize, (bis.round() as usize).max(von.round() as usize + 1).min(N / 2));
            let p = (i0..i1).map(staerke).fold(0.0f32, f32::max);
            // volle Aussteuerung = N/4 nach dem Fenster; Höhen sind leiser
            let db = 10.0 * (p / (N * N / 16) as f32 + 1e-12).log10();
            // (Rauschen der letzten Stellen nicht anheben)
            if db < -80.0 { -120.0 } else { db + 1.4 * b as f32 }
        }))
    }

    pub fn sichtbar(&self) -> bool {
        self.da > 0.0
    }

    /// Nächstes Bild der [`Klangbild::balken`] in der schon gemalten Scheibe:
    /// nur ihr Inneres. (Die Scheibe noch einmal darüber machte ihren weichen
    /// Rand mit jedem Bild härter.)
    pub fn balken_weiter(&self, m: &mut Zeichner<'_>, cx: i32, cy: i32, d: i32) {
        let (b, h) = (d * 32 / 100, d * 36 / 100);
        m.fuellen565(cx - b, cy - h, 2 * b + 1, 2 * h, kern::grafik::zu565(kern::thema::akzent()));
        self.balken(m, cx, cy, d);
    }

    /// Fünf weisse Balken in eine Scheibe mit Durchmesser `d` um (`cx`, `cy`):
    /// die Marke von Musik und Radio in der Glas-Insel.
    pub fn balken(&self, m: &mut Zeichner<'_>, cx: i32, cy: i32, d: i32) {
        let (breit, schritt) = ((d / 14).max(2), (d / 7).max(4));
        // hohe Bänder aussen, der Bass in der Mitte
        for (i, b) in [7, 3, 0, 4, 9].into_iter().enumerate() {
            let s = self.stufen[b] * self.da;
            let hh = ((d / 12) as f32 + s * d as f32 * 0.24) as i32;
            let x = cx + (i as i32 - 2) * schritt - breit / 2;
            ui::z_schleier(m, (x, cy - hh, breit, 2 * hh), breit / 2, (0xFFFFFF, 256));
        }
    }

    /// In die Fläche `l`, gespiegelt um ihre Mitte.
    pub fn malen(&self, m: &mut Zeichner<'_>, (x, y, w, h): Lage) {
        if !self.sichtbar() {
            return;
        }
        let (mx, my) = (x + w / 2, y + h / 2);
        let hoechstens = (h / 2 - 1) as f32;
        for (i, s) in self.stufen.iter().enumerate() {
            let i = i as i32;
            // nach aussen blasser; in Ruhe ist es weg (lauter Punkte in einer
            // Reihe sahen hinter den Tasten wie eine gestrichelte Linie aus)
            let hh = (BREIT as f32 / 2.0 + s * s.sqrt() * hoechstens * self.da) as i32;
            let hh = hh.clamp(2, h / 2 - 1);
            let a = ((150 - i * 8) as f32 * self.da * (s * 5.0).min(1.0)) as i32;
            if a < 6 {
                continue;
            }
            let abstand = SCHRITT / 2 + i * SCHRITT;
            for bx in [mx + abstand - BREIT / 2, mx - abstand - BREIT / 2] {
                if bx >= x && bx + BREIT <= x + w {
                    ui::z_schleier(m, (bx, my - hh, BREIT, 2 * hh), BREIT / 2, (kern::thema::akzent(), a));
                }
            }
        }
    }
}

/// Nachbarn eines lauten Bands gehen mit hinauf: Ein einzelner Ton (Flöte,
/// Stimme) ist ein Hügel und nicht ein Pfahl hinter den Tasten.
fn huegel(mut h: [f32; BAENDER]) -> [f32; BAENDER] {
    for i in 1..BAENDER {
        h[i] = h[i].max(h[i - 1] * 0.7);
    }
    for i in (1..BAENDER).rev() {
        h[i - 1] = h[i - 1].max(h[i] * 0.7);
    }
    h
}

/// Untere Grenze des Bands `b` in Stellen der Transformation: gleichmässig in
/// Tonhöhen von 60 Hz bis 9 kHz.
fn grenze(b: usize) -> f32 {
    let hz = 60.0 * 150.0f32.powf(b as f32 / BAENDER as f32);
    hz * N as f32 / kern::ton::RATE as f32
}

/// Schnelle Fourier-Transformation an Ort und Stelle (Länge = Zweierpotenz).
fn fourier(re: &mut [f32], im: &mut [f32], dreh: &[(f32, f32)]) {
    let n = re.len();
    let bits = n.trailing_zeros();
    for i in 0..n {
        let j = i.reverse_bits() >> (usize::BITS - bits);
        if j > i {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut halb = 1;
    while halb < n {
        let weit = n / (2 * halb);
        for anfang in (0..n).step_by(2 * halb) {
            for k in 0..halb {
                let (c, s) = dreh[k * weit];
                let (a, b) = (anfang + k, anfang + k + halb);
                let (tr, ti) = (re[b] * c - im[b] * s, re[b] * s + im[b] * c);
                (re[b], im[b]) = (re[a] - tr, im[a] - ti);
                (re[a], im[a]) = (re[a] + tr, im[a] + ti);
            }
        }
        halb *= 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ein_ton_ist_ein_huegel() {
        let mut h = [0.0; BAENDER];
        (h[5], h[6]) = (1.0, 0.9);
        let h = huegel(h);
        assert_eq!((h[5], h[6]), (1.0, 0.9), "was klingt, bleibt");
        assert!(h[..6].windows(2).all(|w| w[0] < w[1]) && h[6..].windows(2).all(|w| w[0] > w[1]), "{h:?}");
        assert_eq!(huegel([0.0; BAENDER]), [0.0; BAENDER], "Stille bleibt flach");
    }

    /// Ein Ton landet in seinem Band und nur dort hoch; Stille bleibt unten.
    #[test]
    fn ton_im_richtigen_band() {
        let mut k = Klangbild::default();
        let baender = |k: &mut Klangbild, hz: f32, laut: f32| {
            let w: Vec<f32> = (0..N).map(|i| laut * (core::f32::consts::TAU * hz * i as f32 / kern::ton::RATE as f32).sin()).collect();
            kern::ton::VORSPIELEN.lock().unwrap().replace(w);
            let db = k.rechnen().expect("Ton da");
            k.pegel = 0.0;
            k.hoehen(db)
        };
        for (hz, soll) in [(100.0, 1), (440.0, 4), (1000.0, 6), (4000.0, 10)] {
            let b = baender(&mut k, hz, 0.5);
            let hoch = (0..BAENDER).max_by(|&i, &j| b[i].total_cmp(&b[j])).unwrap();
            assert!((grenze(hoch) - 1.0..=grenze(hoch + 1) + 1.0).contains(&(hz * N as f32 / kern::ton::RATE as f32)), "{hz} Hz im Band {hoch} (erwartet um {soll}): {b:?}");
            assert!(b[hoch] > 0.85, "{hz} Hz: {b:?}");
            assert!(b.iter().enumerate().filter(|&(i, _)| i.abs_diff(hoch) > 2).all(|(_, v)| *v < 0.4), "{hz} Hz nur dort: {b:?}");
        }
        assert!(baender(&mut k, 1000.0, 0.0).iter().all(|v| *v < 0.05), "Stille");
        // Regler auf 10 % oder 100 %: dasselbe Bild
        let (laut, leise) = (baender(&mut k, 440.0, 0.8), baender(&mut k, 440.0, 0.02));
        assert!(laut.iter().zip(&leise).all(|(a, b)| (a - b).abs() < 0.12), "{laut:?} {leise:?}");
        kern::ton::VORSPIELEN.lock().unwrap().take();
    }
}
