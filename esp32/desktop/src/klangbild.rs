//! Z96: Klangbild in Musik und Radio – was gleich zu hören ist, als Wellen,
//! die vom Startknopf nach aussen laufen: innen die Bässe, aussen die Höhen.
//!
//! Gerechnet wird aus dem Ringpuffer der Tonausgabe ([`kern::ton::lauschen`]):
//! 1024 Werte, schnelle Fourier-Transformation, 12 Bänder von 60 Hz bis 9 kHz.
//! Das kostet am Board unter 1 ms und läuft höchstens 30-mal in der Sekunde;
//! die Wellen selbst bewegen sich mit jedem Bild des Displays dorthin, und
//! gezeichnet wird nur, wo sich eine verändert hat. Alles nur, solange man das
//! Fenster sieht. Ohne „Animationen“ und im Stil „KolibriOS“ gibt es kein
//! Klangbild.

use crate::ui::{self, Hinten, Lage};
use core::sync::atomic::Ordering::Relaxed;
use kern::grafik::Zeichner;
use kern::mass::Mass;
use kern::sys;

/// (nach aussen bleibt Platz für „Zufall“ und „Wiederholen“)
const BAENDER: usize = 12;
const N: usize = 1024;
/// So lange (ns) gilt, was aus dem Ton gerechnet ist.
const GILT: u64 = 30_000_000;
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
    /// Zeiten des letzten Bilds und der letzten Rechnung (ns)
    zuletzt: u64,
    gerechnet: u64,
    /// dahin wollen die Stufen gerade
    ziel: [f32; BAENDER],
    /// was hinter den Wellen steht, und wie hoch und kräftig sie gemalt sind
    hinten: Hinten,
    gemalt: [(i32, i32); BAENDER],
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
    /// Soll es überhaupt laufen? (Sperre und dunkler Schirm: niemand sieht es;
    /// das gilt für alles, was sich von selbst bewegt)
    pub fn an() -> bool {
        kern::fenster::BEWEGUNG.load(Relaxed) && !kern::thema::oldschool() && !crate::sperre::GESPERRT.load(Relaxed) && !crate::sperre::SCHLAEFT.load(Relaxed) && !crate::sperre::SCHONER.load(Relaxed) && sys::sichtbar()
    }

    /// Weiterrechnen; true: neu zeichnen. `spielt`: es kommt Ton.
    pub fn schritt(&mut self, spielt: bool) -> bool {
        if !spielt && self.da == 0.0 {
            return false;
        }
        if !Self::an() {
            // stehen lassen, was da ist; beim nächsten ganzen Zeichnen ist es weg
            (self.da, self.stufen) = (0.0, [0.0; BAENDER]);
            return false;
        }
        let jetzt = sys::bild_zeit();
        // (nach einer Pause nicht springen)
        let vergangen = |seit: u64| (jetzt.saturating_sub(seit) as f32 / 1e9).min(0.1);
        let dt = vergangen(self.zuletzt);
        if dt == 0.0 {
            return false;
        }
        self.zuletzt = jetzt;
        self.da = if spielt { (self.da + 5.0 * dt).min(1.0) } else { (self.da - 5.0 * dt).max(0.0) };
        if !spielt {
            self.ziel = [0.0; BAENDER];
        } else if jetzt.saturating_sub(self.gerechnet) >= GILT {
            let seit = vergangen(self.gerechnet);
            self.gerechnet = jetzt;
            self.ziel = self.rechnen().map_or([0.0; BAENDER], |db| huegel(self.hoehen(db, seit)));
        }
        // schnell hinauf, langsam zurück
        let (hinauf, hinab) = (1.0 - 0.5f32.powf(dt / 0.012), 0.84f32.powf(dt / 0.04));
        for (s, z) in self.stufen.iter_mut().zip(self.ziel) {
            *s = if z > *s { *s + (z - *s) * hinauf } else { z.max(*s * hinab - 0.2 * dt) };
        }
        true
    }

    /// Platz für [`Klangbild::weiter`] in `l` (vor [`sys::malen`] rufen).
    pub fn platz(&mut self, l: Lage, mass: Mass) {
        self.hinten.platz(Self::flaeche(l), mass);
    }

    /// Das Fenster zeichnet sich ganz neu.
    pub fn neu(&mut self) {
        self.hinten.weg();
    }

    /// Höhen 0–1 aus den Pegeln: das lauteste Band reicht fast ganz hinauf,
    /// 42 dB darunter ist nichts mehr zu sehen. Stille bleibt Stille.
    /// `seit`: Sekunden seit dem letzten Mal.
    fn hoehen(&mut self, db: [f32; BAENDER], seit: f32) -> [f32; BAENDER] {
        let laut = db.into_iter().fold(f32::MIN, f32::max);
        // sofort hinauf, mit 2,5 dB je Sekunde zurück
        self.pegel = laut.max(if self.pegel == 0.0 { LEISE } else { self.pegel - 2.5 * seit }).clamp(LEISE, -0.1);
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

    /// Höhen der [`Klangbild::balken`] (halbe, in Gerätepunkten).
    pub fn balken_hoehen(&self, d: i32) -> [i32; 5] {
        // hohe Bänder aussen, der Bass in der Mitte
        let f = kern::mass::display().faktor();
        [7, 3, 0, 4, 9].map(|b| (((d / 12) as f32 + self.stufen[b] * self.da * d as f32 * 0.24) * f) as i32)
    }

    /// Fünf weisse Balken in eine Scheibe mit Durchmesser `d` um (`cx`, `cy`):
    /// die Marke von Musik und Radio in der Glas-Insel.
    pub fn balken(&self, m: &mut Zeichner<'_>, cx: i32, cy: i32, d: i32) {
        let (breit, schritt) = ((d / 14).max(2), (d / 7).max(4));
        let hoehen = self.balken_hoehen(d);
        m.geraet(|g, l| {
            for (i, hh) in (0..).zip(hoehen) {
                let (x, y, b, _) = l.kasten(cx + (i - 2) * schritt - breit / 2, cy, breit, 0);
                ui::z_schleier(g, (x, y - hh, b, 2 * hh), b / 2, (0xFFFFFF, 256));
            }
        });
    }

    /// Halbe Höhe (Gerätepunkte) und Deckung (von 32) der Welle `i` in einer
    /// Fläche mit Höhe `h`; (0, 0) = nichts zu sehen.
    fn welle(&self, i: usize, h: i32, mass: Mass) -> (i32, i32) {
        let (s, f) = (self.stufen[i], mass.faktor());
        // nach aussen blasser; in Ruhe ist es weg (lauter Punkte in einer
        // Reihe sahen hinter den Tasten wie eine gestrichelte Linie aus)
        let a = ((150 - i as i32 * 8) as f32 * self.da * (s * 5.0).min(1.0)) as i32;
        if a < 6 {
            return (0, 0);
        }
        let hoechstens = (h / 2 - 1) as f32;
        let hh = (BREIT as f32 / 2.0 + s * s.sqrt() * hoechstens * self.da).clamp(2.0, hoechstens);
        ((hh * f) as i32, (a + 4) / 8)
    }

    /// Linke Kanten der Welle `i`, gespiegelt um die Mitte `mx`.
    fn seiten(i: usize, mx: i32) -> [i32; 2] {
        let abstand = SCHRITT / 2 + i as i32 * SCHRITT;
        [mx + abstand - BREIT / 2, mx - abstand - BREIT / 2]
    }

    /// In die Fläche `l`, gespiegelt um ihre Mitte.
    pub fn malen(&self, m: &mut Zeichner<'_>, l: Lage) {
        if self.sichtbar() {
            let mass = m.p.mass();
            (0..BAENDER).for_each(|i| Self::welle_malen(m, l, i, self.welle(i, l.3, mass)));
        }
    }

    fn welle_malen(m: &mut Zeichner<'_>, (x, y, w, h): Lage, i: usize, (hh, a): (i32, i32)) {
        if a == 0 {
            return;
        }
        for bx in Self::seiten(i, x + w / 2) {
            m.geraet(|g, l| {
                let (bx, my, b, _) = l.kasten(bx, y + h / 2, BREIT, 0);
                ui::z_schleier(g, (bx, my - hh, b, 2 * hh), b / 2, (kern::thema::akzent(), a * 8));
            });
        }
    }

    /// Was die Wellen in `l` höchstens einnehmen.
    fn flaeche((x, y, w, h): Lage) -> Lage {
        let halb = SCHRITT / 2 + (BAENDER as i32 - 1) * SCHRITT + BREIT / 2 + 1;
        (x + w / 2 - halb, y, 2 * halb, h)
    }

    /// Nächstes Bild in `l`, wo [`Klangbild::malen`] schon gemalt hat; `davor`
    /// malt in einem Teil der Fläche, was vor den Wellen steht.
    pub fn weiter(&mut self, m: &mut Zeichner<'_>, l: Lage, davor: &dyn Fn(&mut Zeichner<'_>, Lage)) {
        let alles = !self.hinten.da();
        let ganz = Self::flaeche(l);
        let mass = m.p.mass();
        let f = mass.faktor();
        let (mx, my) = (l.0 + l.2 / 2, l.1 + l.3 / 2);
        let mut stueck = |hinten: &mut Hinten, teil: Lage, i: core::ops::Range<usize>, wellen: &[(i32, i32)]| {
            m.nur(teil, |m| {
                hinten.setzen(m, |m| kern::fenster::grund_malen(m, ganz, kern::thema::Grundart::Grund));
                i.for_each(|i| Self::welle_malen(m, l, i, wellen[i]));
                davor(m, teil);
            });
        };
        let neu: [(i32, i32); BAENDER] = core::array::from_fn(|i| self.welle(i, l.3, mass));
        let alt = core::mem::replace(&mut self.gemalt, neu);
        if alles {
            return stueck(&mut self.hinten, ganz, 0..BAENDER, &neu);
        }
        for (i, ((ha, aa), (hn, an))) in alt.into_iter().zip(neu).enumerate() {
            if (ha, aa) == (hn, an) {
                continue;
            }
            // Gleich kräftig: Es ändern sich nur die beiden Enden (samt ihrer
            // Rundung); sonst die ganze Welle
            let aussen = (ha.max(hn) as f32 / f).ceil() as i32;
            let innen = if aa == an { ((ha.min(hn) as f32 / f) as i32 - BREIT / 2 - 1).max(0) } else { 0 };
            for x in Self::seiten(i, mx) {
                stueck(&mut self.hinten, (x, my - aussen, BREIT, aussen - innen), i..i + 1, &neu);
                stueck(&mut self.hinten, (x, my + innen, BREIT, aussen - innen), i..i + 1, &neu);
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

    /// Nur dort neu gezeichnet, wo sich eine Welle ändert, sieht es aus wie
    /// im Ganzen – auch hinter einer Taste.
    #[test]
    fn weiter_wie_ganz_neu() {
        use kern::grafik::Puffer;
        let (l, taste) = ((6, 4, 300, 76), (60, 20, 50, 40));
        let davor = |z: &mut Zeichner<'_>, _: Lage| ui::z_schleier(z, taste, 12, (0xFF8040, 150));
        for mass in [Mass::EINS, Mass::FUENF_VIERTEL, Mass::ZWEI] {
            let neu = |k: &Klangbild| {
                let mut p = Puffer::im_mass(312, 84, 0, mass);
                let mut z = Zeichner::neu(&mut p);
                kern::fenster::grund_malen(&mut z, l, kern::thema::Grundart::Grund);
                k.malen(&mut z, l);
                davor(&mut z, l);
                p
            };
            let mut k = Klangbild { da: 1.0, ..Default::default() };
            k.platz(l, mass);
            let mut p = neu(&k);
            for n in 0..200u32 {
                let t = n as f32 * 0.09;
                k.stufen = core::array::from_fn(|i| (0.5 + 0.55 * (t * (1.0 + i as f32 * 0.21)).sin()).clamp(0.0, 1.0));
                k.da = (1.2 + (t * 0.7).sin()).clamp(0.0, 1.0);
                k.weiter(&mut Zeichner::neu(&mut p), l, &davor);
                let anders = p.px.iter().zip(&neu(&k).px).filter(|(a, b)| a != b).count();
                assert_eq!(anders, 0, "Schritt {n}, {mass:?}");
            }
        }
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
            k.hoehen(db, 0.04)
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
