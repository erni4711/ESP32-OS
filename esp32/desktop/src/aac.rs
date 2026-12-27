//! AAC-LC (MPEG-2 und MPEG-4) für das Internetradio und die Musik, eigener
//! Dekoder nach ISO/IEC 14496-3: ADTS-Ströme ([`Dekoder::dekodieren`], mit
//! Einstieg mitten im Strom) und einzelne Rahmen aus MP4
//! ([`Dekoder::rohrahmen`]).
//!
//! Dabei sind ein und zwei Kanäle, alle Fenster (Sinus und KBD), M/S- und
//! Intensity-Stereo, Rauschersatz (PNS), TNS und Pulse. HE-AAC spielt mit
//! seinem AAC-LC-Kern: Die Angaben für die hohen Töne (SBR) und für Stereo aus
//! Mono (PS) stehen in Fülldaten, die übersprungen werden. Die Rate ist die aus
//! dem Kopf (die halbe), darum stimmt das Tempo.
//!
//! Kaputte Rahmen klingen leise aus und zählen als Stille
//! ([`Rahmen::gut`]); kein Wert aus dem Strom kann einen Absturz auslösen.
//! Alles rechnet mit f32 (der ESP32-P4 hat nur dafür ein Rechenwerk), die
//! Tabellen entstehen beim Anlegen im Heap des Programms (Dekoder rund 38 KB).

/// Werte je Kanal und Rahmen.
pub const WERTE_JE_RAHMEN: usize = 1024;
/// So viele Werte braucht der Ausgabepuffer.
pub const PCM_MIN: usize = 2 * WERTE_JE_RAHMEN;
/// Längster ADTS-Rahmen (13 Bit).
pub const RAHMEN_MAX: usize = 8191;

pub const RATEN: [u32; 13] = [96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025, 8_000, 7_350];

/// Kaputter oder nicht spielbarer Rahmen.
struct Kaputt;
type Geht<T = ()> = Result<T, Kaputt>;

fn sonst_kaputt(gut: bool) -> Geht {
    if gut { Ok(()) } else { Err(Kaputt) }
}

// ------------------------------------------------------------------ Bits

struct Bits<'a> {
    d: &'a [u8],
    pos: usize,
}

impl Bits<'_> {
    /// Die nächsten 32 Bit (hinter dem Ende Nullen).
    #[inline(always)]
    fn schau(&self) -> u32 {
        let (i, s) = (self.pos >> 3, self.pos & 7);
        let b = match self.d.get(i..i + 5) {
            Some(b) => [b[0], b[1], b[2], b[3], b[4]],
            None => std::array::from_fn(|k| self.d.get(i + k).copied().unwrap_or(0)),
        };
        u32::from_be_bytes([b[0], b[1], b[2], b[3]]) << s | u32::from(b[4]) >> (8 - s)
    }

    /// `n` Bit lesen (0–31).
    fn nimm(&mut self, n: usize) -> usize {
        let w = (self.schau() >> 1) >> (31 - n);
        self.pos += n;
        w as usize
    }

    fn ja(&mut self) -> bool {
        self.nimm(1) == 1
    }

    /// Mehr gelesen, als da ist?
    fn pruefen(&self) -> Geht {
        sonst_kaputt(self.pos <= self.d.len() * 8)
    }
}

// --------------------------------------------------------------- Huffman

/// Codebuch: Die Codes jeder Länge folgen aufeinander, darum genügen die
/// Grenzen je Länge und die Werte in der Reihenfolge der Codes.
#[derive(Clone, Copy)]
struct Buch {
    /// erster Code, der länger ist (linksbündig, 31 Bit)
    grenze: [u32; 20],
    /// Stelle des ersten Werts dieser Länge
    ab: [u16; 20],
}

fn buecher() -> Box<[Buch; 12]> {
    let mut alle = Box::new([Buch { grenze: [0; 20], ab: [0; 20] }; 12]);
    let mut stelle = 0;
    for (k, (b, anzahl)) in alle.iter_mut().zip(ANZAHL).enumerate() {
        if k == 11 {
            stelle = 0; // eigene Tabelle
        }
        let mut grenze = 0;
        for (n, &z) in (1..).zip(anzahl) {
            grenze += u32::from(z) << (31 - n);
            (b.grenze[n], b.ab[n]) = (grenze, stelle);
            stelle += u16::from(z);
        }
    }
    alle
}

impl Buch {
    /// Nächster Code: (Stelle seines Werts, die Bits danach linksbündig).
    #[inline(always)]
    fn lesen(&self, bits: &mut Bits<'_>) -> (usize, u32) {
        let roh = bits.schau();
        let p = roh >> 1;
        let mut n = 1;
        // (die letzte Grenze ist 1 << 31, grösser als jedes `p`)
        while n < 19 && p >= self.grenze[n] {
            n += 1;
        }
        bits.pos += n;
        (usize::from(self.ab[n]) + (p.wrapping_sub(self.grenze[n - 1]) >> (31 - n)) as usize, roh << n)
    }
}

/// Unterschied zweier Skalenfaktoren.
fn schritt(b: &[Buch; 12], bits: &mut Bits<'_>) -> i32 {
    i32::from(WERTE.get(b[0].lesen(bits).0).copied().unwrap_or(60)) - 60
}

/// Vorzeichen (oberstes Bit von `rest`) für `v`, wenn es nicht 0 ist.
#[inline(always)]
fn vorzeichen(v: i16, rest: &mut u32, bits: &mut Bits<'_>) -> i16 {
    if v == 0 {
        return 0;
    }
    let minus = *rest >> 31 != 0;
    *rest <<= 1;
    bits.pos += 1;
    if minus { -v } else { v }
}

/// Die Werte eines Bandes (Codebuch 1–11), immer ein Vielfaches von 4.
#[cfg_attr(target_os = "espidf", optimize(speed))]
fn spektrum(nr: u8, buecher: &[Buch; 12], bits: &mut Bits<'_>, q: &mut [i16]) -> Geht {
    let b = &buecher[usize::from(nr)];
    if nr <= 4 {
        for v in q.chunks_exact_mut(4) {
            let (i, mut rest) = b.lesen(bits);
            let w = i16::from(*WERTE.get(i).ok_or(Kaputt)?);
            for (v, w) in v.iter_mut().zip([w >> 6, w >> 4 & 3, w >> 2 & 3, w & 3]) {
                *v = if nr <= 2 { w - 1 } else { vorzeichen(w, &mut rest, bits) };
            }
        }
        return Ok(());
    }
    for v in q.chunks_exact_mut(2) {
        let (i, mut rest) = b.lesen(bits);
        if nr == 11 {
            let w = *WERTE_11.get(i).ok_or(Kaputt)? as i16;
            let paar = [w >> 5, w & 31];
            let minus = paar.map(|w| vorzeichen(w, &mut rest, bits) < 0);
            for ((v, w), minus) in v.iter_mut().zip(paar).zip(minus) {
                let mut w = w;
                if w == 16 {
                    // zu gross für die Tabelle: Länge aus Einsen, dann der Wert
                    let n = bits.schau().leading_ones() as usize + 4;
                    sonst_kaputt(n <= 12)?;
                    bits.pos += n - 3;
                    w = (1 << n | bits.nimm(n)) as i16;
                }
                *v = if minus { -w } else { w };
            }
        } else {
            let w = i16::from(*WERTE.get(i).ok_or(Kaputt)?);
            for (v, w) in v.iter_mut().zip([w >> 4, w & 15]) {
                *v = if nr <= 6 { w - 4 } else { vorzeichen(w, &mut rest, bits) };
            }
        }
    }
    Ok(())
}

// --------------------------------------------------------------- Rechnen

/// 2^(e/4)
fn hoch_viertel(e: i32) -> f32 {
    const VIERTEL: [f32; 4] = [1.0, 1.189_207_1, core::f32::consts::SQRT_2, 1.681_792_9];
    let e = e.clamp(-400, 400);
    VIERTEL[(e & 3) as usize] * f32::from_bits((((e >> 2) + 127) as u32) << 23)
}

/// Fenster und Drehfaktoren.
struct Tabellen {
    /// [Sinus, KBD], je die steigende Hälfte
    lang: [Box<[f32]>; 2],
    kurz: [Box<[f32]>; 2],
    /// exp(-2πik/512)
    dreh: Box<[[f32; 2]]>,
    /// n^(4/3)
    potenz: Box<[f32]>,
}

fn sinus(n: usize) -> Box<[f32]> {
    (0..n).map(|i| ((2 * i + 1) as f32 * core::f32::consts::PI / (4 * n) as f32).sin()).collect()
}

/// Kaiser-Bessel-Fenster (`alpha` 4 für lange, 6 für kurze Blöcke): Wurzel
/// aus der laufenden Summe des Kaiser-Fensters.
fn kbd(n: usize, alpha: f32) -> Box<[f32]> {
    let a = (alpha * core::f32::consts::PI / n as f32).powi(2);
    let mut summe = 0.0;
    let mut v: Box<[f32]> = (0..n)
        .map(|j| {
            // I0 als Reihe Σ (x²/4)^k / k!², von hinten ausgeklammert
            let t = a * (j * (n - j)) as f32;
            summe += (1..40).rev().fold(1.0, |s, k| 1.0 + s * t / (k * k) as f32);
            summe
        })
        .collect();
    // (das Fenster ist symmetrisch, der letzte Wert I0(0) = 1)
    summe += 1.0;
    v.iter_mut().for_each(|w| *w = (*w / summe).sqrt());
    v
}

impl Tabellen {
    fn neu() -> Tabellen {
        let w = |k: usize| k as f32 * core::f32::consts::TAU / 512.0;
        Tabellen {
            lang: [sinus(1024), kbd(1024, 4.0)],
            kurz: [sinus(128), kbd(128, 6.0)],
            dreh: (0..384).map(|k| [w(k).cos(), -w(k).sin()]).collect(),
            potenz: (0..=256).map(|n| n as f32 * (n as f32).cbrt()).collect(),
        }
    }

    /// Steigendes Fenster über 1024 Werte: So viele sind am Anfang 0 und am
    /// Ende 1, dazwischen die untere und die obere Hälfte des Fensters.
    fn fenster(&self, kurz: bool, form: usize) -> (usize, &[f32], &[f32]) {
        let (frei, w) = if kurz { (448, &self.kurz[form]) } else { (0, &self.lang[form]) };
        let (unten, oben) = w.split_at(512 - frei);
        (frei, unten, oben)
    }
}

type Komplex = [f32; 2];

#[inline(always)]
fn mal(a: Komplex, w: Komplex) -> Komplex {
    [a[0] * w[0] - a[1] * w[1], a[0] * w[1] + a[1] * w[0]]
}

/// Eine Stufe der FFT (Stockham, Basis 4, Länge `n` in `s` Zügen).
#[cfg_attr(target_os = "espidf", optimize(speed))]
fn stufe4(x: &[Komplex], y: &mut [Komplex], s: usize, dreh: &[Komplex]) {
    let viertel = x.len() / 4;
    let (x0, x) = x.split_at(viertel);
    let (x1, x) = x.split_at(viertel);
    let (x2, x3) = x.split_at(viertel);
    // Schritt in der Tabelle für 512
    let weite = 128 / viertel * s;
    for (p, y) in y.chunks_exact_mut(4 * s).enumerate() {
        let von = p * s..p * s + s;
        let (x0, x1, x2, x3) = (&x0[von.clone()], &x1[von.clone()], &x2[von.clone()], &x3[von]);
        let (y0, y) = y.split_at_mut(s);
        let (y1, y) = y.split_at_mut(s);
        let (y2, y3) = y.split_at_mut(s);
        let (w1, w2, w3) = (dreh[p * weite], dreh[2 * p * weite], dreh[3 * p * weite]);
        for q in 0..s {
            let (a, b, c, d) = (x0[q], x1[q], x2[q], x3[q]);
            let (ac, a_c) = ([a[0] + c[0], a[1] + c[1]], [a[0] - c[0], a[1] - c[1]]);
            // i·(b − d)
            let (bd, ib_d) = ([b[0] + d[0], b[1] + d[1]], [d[1] - b[1], b[0] - d[0]]);
            y0[q] = [ac[0] + bd[0], ac[1] + bd[1]];
            y1[q] = mal([a_c[0] - ib_d[0], a_c[1] - ib_d[1]], w1);
            y2[q] = mal([ac[0] - bd[0], ac[1] - bd[1]], w2);
            y3[q] = mal([a_c[0] + ib_d[0], a_c[1] + ib_d[1]], w3);
        }
    }
}

/// DCT-IV von `x` (1024 oder 128 Werte) nach `a`; `x` ist danach verbraucht.
/// `sinus`: das Sinusfenster gleicher Länge, es enthält alle Drehfaktoren.
#[cfg_attr(target_os = "espidf", optimize(speed))]
fn dct4(x: &mut [Komplex], a: &mut [Komplex], sinus: &[f32], dreh: &[Komplex]) {
    let m = x.len(); // Hälfte der Werte
    let a = &mut a[..m];
    let drehung = || sinus.chunks_exact(2).zip(sinus.chunks_exact(2).rev()).map(|(v, h)| [h[1], -v[0]]);
    for ((a, (v, h)), w) in a.iter_mut().zip(x.iter().zip(x.iter().rev())).zip(drehung()) {
        *a = mal([v[0], h[1]], w);
    }
    // 512 = 4·4·4·4·2, 64 = 4·4·4: beide Male ungerade viele Stufen
    stufe4(a, x, 1, dreh);
    stufe4(x, a, 4, dreh);
    stufe4(a, x, 16, dreh);
    if m == 512 {
        stufe4(x, a, 64, dreh);
        let (a0, a1) = a.split_at(256);
        let (x0, x1) = x.split_at_mut(256);
        for (((x0, x1), a0), a1) in x0.iter_mut().zip(x1).zip(a0).zip(a1) {
            *x0 = [a0[0] + a1[0], a0[1] + a1[1]];
            *x1 = [a0[0] - a1[0], a0[1] - a1[1]];
        }
    }
    // Vorher und nachher um (4n + 1)·π/8m gedreht ist um π/8m zu viel.
    let (s, c) = (core::f32::consts::PI / (8 * m) as f32).sin_cos();
    for (k, (x, w)) in x.iter().zip(drehung()).enumerate() {
        let c = mal(mal(*x, w), [c, s]);
        a[k][0] = c[0];
        a[m - 1 - k][1] = -c[1];
    }
}

// ---------------------------------------------------------------- Bänder

/// Breiten der Bänder (Anzahl, Breite), lange Blöcke.
const LANG: [&[(u8, u8)]; 7] = [
    &[(14, 4), (5, 8), (5, 12), (2, 16), (1, 24), (1, 28), (1, 36), (1, 44), (11, 64)],
    &[(14, 4), (4, 8), (3, 12), (3, 16), (1, 20), (2, 24), (1, 28), (1, 36), (18, 40)],
    &[(10, 4), (7, 8), (4, 12), (2, 16), (2, 20), (2, 24), (2, 28), (19, 32), (1, 96)],
    &[(10, 4), (7, 8), (4, 12), (2, 16), (2, 20), (2, 24), (2, 28), (22, 32)],
    &[(11, 4), (10, 8), (4, 12), (3, 16), (2, 20), (2, 24), (2, 28), (1, 32), (2, 36), (1, 40), (1, 44), (1, 48), (2, 52), (5, 64)],
    &[(11, 8), (9, 12), (4, 16), (3, 20), (2, 24), (2, 28), (1, 32), (1, 36), (2, 40), (1, 44), (1, 48), (1, 52), (1, 56), (1, 60), (3, 64)],
    &[(13, 12), (7, 16), (4, 20), (3, 24), (2, 28), (1, 32), (2, 36), (1, 40), (1, 44), (1, 48), (1, 52), (1, 56), (1, 60), (1, 64), (1, 80)],
];
/// Kurze Blöcke.
const KURZ: [&[(u8, u8)]; 5] = [
    &[(6, 4), (3, 8), (1, 16), (1, 28), (1, 36)],
    &[(5, 4), (3, 8), (3, 12), (3, 16)],
    &[(7, 4), (3, 8), (2, 12), (2, 16), (1, 20)],
    &[(8, 4), (2, 8), (2, 12), (1, 16), (2, 20)],
    &[(7, 4), (4, 8), (1, 12), (1, 16), (2, 20)],
];
/// Je Rate: Bänder lang und kurz, höchstes Band für TNS lang und kurz.
const JE_RATE: [[u8; 4]; 13] = [
    [0, 0, 31, 9],
    [0, 0, 31, 9],
    [1, 0, 34, 10],
    [2, 1, 40, 14],
    [2, 1, 42, 14],
    [3, 1, 51, 14],
    [4, 2, 46, 14],
    [4, 2, 46, 14],
    [5, 3, 42, 14],
    [5, 3, 42, 14],
    [5, 3, 42, 14],
    [6, 4, 39, 14],
    [6, 4, 39, 14],
];

/// Grenzen der Bänder, `n` davon.
#[derive(Clone, Copy)]
struct Grenzen {
    ab: [u16; 52],
    n: usize,
    /// höchstes Band für TNS
    tns: usize,
}

impl Grenzen {
    fn neu(breiten: &[(u8, u8)], tns: u8) -> Grenzen {
        let mut g = Grenzen { ab: [0; 52], n: 0, tns: usize::from(tns) };
        for &(anzahl, breite) in breiten {
            for _ in 0..anzahl {
                g.ab[g.n + 1] = g.ab[g.n] + u16::from(breite);
                g.n += 1;
            }
        }
        g
    }

    fn stelle(&self, band: usize) -> usize {
        usize::from(self.ab[band])
    }
}

const START: u8 = 1;
const ACHT_KURZE: u8 = 2;
const STOPP: u8 = 3;

/// Codebücher ohne Huffman-Werte.
const RAUSCHEN: u8 = 13;
const INTENSITAET_MINUS: u8 = 14;

/// Aufteilung eines Rahmens.
#[derive(Clone, Copy, Default)]
struct Teilung {
    folge: u8,
    /// 0 Sinus, 1 KBD
    form: u8,
    baender: usize,
    /// so viele der kurzen Blöcke teilen sich Skalenfaktoren
    gruppen: [u8; 8],
}

impl Teilung {
    fn lesen(bits: &mut Bits<'_>, grenzen: &[Grenzen; 2]) -> Geht<Teilung> {
        bits.nimm(1);
        let mut t = Teilung { folge: bits.nimm(2) as u8, form: bits.nimm(1) as u8, ..Default::default() };
        t.gruppen[0] = 1;
        if t.folge == ACHT_KURZE {
            t.baender = bits.nimm(4);
            let mut g = 0;
            for _ in 0..7 {
                if !bits.ja() {
                    g += 1;
                }
                t.gruppen[g] += 1;
            }
        } else {
            t.baender = bits.nimm(6);
            // Vorhersage gibt es nur in anderen Profilen
            sonst_kaputt(!bits.ja())?;
        }
        sonst_kaputt(t.baender <= grenzen[t.kurz()].n)?;
        Ok(t)
    }

    fn kurz(&self) -> usize {
        usize::from(self.folge == ACHT_KURZE)
    }

    /// Jedes Band jedes Blocks in der Reihenfolge des Stroms: `f` bekommt
    /// die Nummer (Gruppe · 16 + Band) und seine Werte im Spektrum.
    fn je_band(&self, grenzen: &[Grenzen; 2], f: &mut dyn FnMut(usize, core::ops::Range<usize>) -> Geht) -> Geht {
        let gr = &grenzen[self.kurz()];
        let mut block = 0;
        for (g, &bloecke) in self.gruppen.iter().enumerate().take_while(|g| *g.1 > 0) {
            for b in 0..self.baender {
                for w in block..block + usize::from(bloecke) {
                    f(g * 16 + b, w * 128 + gr.stelle(b)..w * 128 + gr.stelle(b + 1))?;
                }
            }
            block += usize::from(bloecke);
        }
        Ok(())
    }
}

/// Ein Filter der zeitlichen Rauschformung (TNS).
#[derive(Clone, Copy, Default)]
struct Formung {
    von: usize,
    bis: usize,
    rueckwaerts: bool,
    ordnung: usize,
    k: [f32; 12],
}

impl Formung {
    #[cfg_attr(target_os = "espidf", optimize(speed))]
    fn anwenden(&self, x: &mut [f32]) {
        let Some(x) = x.get_mut(self.von..self.bis) else { return };
        let k = &self.k[..self.ordnung];
        let mal = |y: f32, (k, a): (&f32, &f32)| y - k * a;
        // (die letzten Ausgaben stehen schon in `x`)
        for i in 0..x.len() {
            if self.rueckwaerts {
                let i = x.len() - 1 - i;
                x[i] = k.iter().zip(&x[i + 1..]).fold(x[i], mal);
            } else {
                x[i] = k.iter().zip(x[..i].iter().rev()).fold(x[i], mal);
            }
        }
    }
}

struct Kanal {
    /// Spektrum, danach Arbeitsplatz der Rücktransformation
    spektrum: Box<[Komplex]>,
    /// zweite Hälfte des letzten Rahmens, schon ausgeblendet
    nachklang: Box<[f32]>,
    form_alt: u8,
    teilung: Teilung,
    buch: [u8; 128],
    /// Skalenfaktor, Rauschpegel oder Lage im Raum
    faktor: [i16; 128],
    formung: [Formung; 8],
    formungen: usize,
}

impl Kanal {
    fn neu() -> Kanal {
        Kanal {
            spektrum: vec![[0.0; 2]; 512].into(),
            nachklang: vec![0.0; 1024].into(),
            form_alt: 0,
            teilung: Teilung::default(),
            buch: [0; 128],
            faktor: [0; 128],
            formung: [Formung::default(); 8],
            formungen: 0,
        }
    }

    /// Welche Bänder welches Codebuch benutzen.
    fn abschnitte(&mut self, bits: &mut Bits<'_>) -> Geht {
        let t = &self.teilung;
        let breite = if t.kurz() == 1 { 3 } else { 5 };
        for g in 0..t.gruppen.iter().take_while(|g| **g > 0).count() {
            let mut b = 0;
            while b < t.baender {
                let buch = bits.nimm(4) as u8;
                sonst_kaputt(buch != 12)?;
                let mut bis = b;
                loop {
                    let n = bits.nimm(breite);
                    bis += n;
                    bits.pruefen()?;
                    if n != (1 << breite) - 1 {
                        break;
                    }
                }
                sonst_kaputt(bis <= t.baender)?;
                self.buch[g * 16 + b..g * 16 + bis].fill(buch);
                b = bis;
            }
        }
        Ok(())
    }

    fn faktoren(&mut self, bits: &mut Bits<'_>, buecher: &[Buch; 12], gesamt: i32) -> Geht {
        let (mut laut, mut rauschen, mut lage) = (gesamt, gesamt - 90, 0);
        let mut erstes = true;
        for g in 0..self.teilung.gruppen.iter().take_while(|g| **g > 0).count() {
            for i in g * 16..g * 16 + self.teilung.baender {
                self.faktor[i] = match self.buch[i] {
                    0 => 0,
                    RAUSCHEN => {
                        rauschen += if erstes { bits.nimm(9) as i32 - 256 } else { schritt(buecher, bits) };
                        erstes = false;
                        rauschen
                    }
                    INTENSITAET_MINUS.. => {
                        lage += schritt(buecher, bits);
                        lage
                    }
                    _ => {
                        laut += schritt(buecher, bits);
                        sonst_kaputt((0..256).contains(&laut))?;
                        laut
                    }
                } as i16;
            }
        }
        bits.pruefen()
    }

    fn formungen(&mut self, bits: &mut Bits<'_>, grenzen: &[Grenzen; 2]) -> Geht {
        let kurz = self.teilung.kurz();
        let gr = &grenzen[kurz];
        let hoechstens = gr.tns.min(self.teilung.baender);
        for w in 0..[1, 8][kurz] {
            let filter = bits.nimm([2, 1][kurz]);
            if filter == 0 {
                continue;
            }
            let fein = bits.nimm(1);
            let mut oben = gr.n;
            for _ in 0..filter {
                let unten = oben.saturating_sub(bits.nimm([6, 4][kurz]));
                let ordnung = bits.nimm([5, 3][kurz]);
                sonst_kaputt(ordnung <= 12)?;
                if ordnung > 0 {
                    let mut f = Formung {
                        von: w * 128 + gr.stelle(unten.min(hoechstens)),
                        bis: w * 128 + gr.stelle(oben.min(hoechstens)),
                        rueckwaerts: bits.ja(),
                        ordnung,
                        k: [0.0; 12],
                    };
                    let breite = 3 + fein - bits.nimm(1);
                    for m in 0..ordnung {
                        // Vorzeichen, dann Winkel → Reflexion → Filter
                        let c = bits.nimm(breite) as i32;
                        let c = if c >> (breite - 1) != 0 { c - (1 << breite) } else { c } as f32;
                        let teiler = (4 << fein) as f32 + if c < 0.0 { 0.5 } else { -0.5 };
                        let r = (c * core::f32::consts::FRAC_PI_2 / teiler).sin();
                        let alt = f.k;
                        for i in 0..m {
                            f.k[i] += r * alt[m - 1 - i];
                        }
                        f.k[m] = r;
                    }
                    self.formung[self.formungen] = f;
                    self.formungen += 1;
                }
                oben = unten;
            }
        }
        Ok(())
    }
}

// --------------------------------------------------------------- Dekoder

/// Kopf eines ADTS-Rahmens.
struct Kopf {
    /// ganzer Rahmen und sein Kopf in Bytes
    laenge: usize,
    kopf: usize,
    rate: usize,
    kanaele: usize,
    /// weitere Blöcke nach dem ersten
    weitere: usize,
    pruefsumme: bool,
}

impl Kopf {
    fn lesen(d: &[u8]) -> Option<Kopf> {
        let d: &[u8; 7] = d.get(..7)?.try_into().ok()?;
        let w = |i: usize| usize::from(d[i]);
        let (weitere, pruefsumme) = (w(6) & 3, w(1) & 1 == 0);
        let k = Kopf {
            laenge: (w(3) & 3) << 11 | w(4) << 3 | w(5) >> 5,
            kopf: if pruefsumme { 9 + 2 * weitere } else { 7 },
            rate: w(2) >> 2 & 15,
            kanaele: (w(2) & 1) << 2 | w(3) >> 6,
            weitere,
            pruefsumme,
        };
        // (nur AAC-LC in Mono oder Stereo; 0: Der Strom nennt es selbst)
        let kann = w(2) >> 6 == 1 && k.kanaele <= 2;
        (d[0] == 0xFF && d[1] & 0xF6 == 0xF0 && kann && k.rate < RATEN.len() && k.laenge > k.kopf).then_some(k)
    }
}

/// Was in allen Rahmen eines Stroms gleich bleibt.
fn fest(d: &[u8]) -> [u8; 4] {
    [d[0], d[1], d[2] & 0xFD, d[3] & 0xC0]
}

/// Folgen ab `i` noch `n` gleichartige Rahmen? `None`: zu wenig Daten.
fn kette(d: &[u8], mut i: usize, n: usize) -> Option<bool> {
    let anfang = d.get(i..i + 7)?;
    for _ in 0..n {
        let Some(k) = Kopf::lesen(&d[i..]) else { return Some(false) };
        i += k.laenge;
        if fest(d.get(i..i + 7)?) != fest(anfang) {
            return Some(false);
        }
    }
    Some(Kopf::lesen(&d[i..]).is_some())
}

/// Ist das ein ADTS-Strom (auch mitten darin angefangen)? Liefert Rate,
/// Rahmen und Bytes, soweit er in `d` zu sehen ist.
pub fn erkennen(d: &[u8]) -> Option<(u32, usize, usize)> {
    let ab = (0..d.len()).find(|&i| d[i] == 0xFF && kette(d, i, 2) == Some(true))?;
    let (mut i, mut rahmen, mut rate) = (ab, 0, 0);
    while let Some(k) = d.get(i..).and_then(Kopf::lesen).filter(|k| i + k.laenge <= d.len()) {
        i += k.laenge;
        rahmen += k.weitere + 1;
        rate = RATEN[k.rate];
    }
    Some((rate, rahmen, i - ab))
}

/// Nummer der Rate ([`Dekoder::rohrahmen`]) aus der Beschreibung einer
/// MP4-Tonspur (Inhalt von „esds“ nach der Version). `None`: kein AAC-LC.
pub fn aus_esds(b: &[u8]) -> Option<usize> {
    let mut i = 0;
    // Kennung und Länge (1 bis 4 Byte) überspringen
    let mut teil = |kennung: u8, dahinter: usize| {
        (*b.get(i)? == kennung).then_some(())?;
        while *b.get(i + 1)? & 0x80 != 0 {
            i += 1;
        }
        i += 2 + dahinter;
        Some(i)
    };
    teil(3, 3)?;
    let art = teil(4, 13)? - 13;
    matches!(b.get(art)?, 0x40 | 0x66..=0x68).then_some(())?;
    let mut bits = Bits { d: b.get(teil(5, 0)?..)?, pos: 0 };
    let mut art = bits.nimm(5);
    let rate = |bits: &mut Bits<'_>| match bits.nimm(4) {
        15 => rate_nummer(bits.nimm(24) as u32),
        n => Some(n).filter(|&n| n < RATEN.len()),
    };
    let kern = rate(&mut bits)?;
    let kanaele = bits.nimm(4);
    // SBR (5) und PS (29) nennen zuerst die Rate des Kerns, dann die
    // doppelte und danach, was der Kern ist
    if art == 5 || art == 29 {
        if bits.nimm(4) == 15 {
            bits.nimm(24);
        }
        art = bits.nimm(5);
    }
    // (mehr als Stereo spielt hier nicht)
    (art == 2 && kanaele <= 2 && !bits.ja()).then_some(kern)
}

/// Ein dekodierter Rahmen: [`WERTE_JE_RAHMEN`] Werte je Kanal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rahmen {
    pub rate: u32,
    pub kanaele: usize,
    /// mittlere Bitrate (kbit/s)
    pub kbit: u32,
    /// false: Der Rahmen war kaputt, hier klingt nur der letzte aus.
    pub gut: bool,
}

pub struct Dekoder {
    t: Tabellen,
    buecher: Box<[Buch; 12]>,
    kanal: [Kanal; 2],
    /// ganze Zahlen aus dem Strom
    q: Box<[i16]>,
    arbeit: Box<[Komplex]>,
    /// [lang, kurz]
    grenzen: [Grenzen; 2],
    rate: usize,
    kanaele: usize,
    zufall: u32,
    /// Bits je Rahmen, gemittelt
    bits: usize,
    /// Kopf des letzten Rahmens, wenn der Strom seither stimmt
    gleichlauf: Option<[u8; 4]>,
    /// noch im selben ADTS-Rahmen: Blöcke, Bytes, mit Prüfsumme
    offen: (usize, usize, bool),
}

impl Dekoder {
    pub fn neu() -> Box<Dekoder> {
        Box::new(Dekoder {
            t: Tabellen::neu(),
            buecher: buecher(),
            kanal: [Kanal::neu(), Kanal::neu()],
            q: vec![0; 1024].into(),
            arbeit: vec![[0.0; 2]; 512].into(),
            grenzen: [Grenzen::neu(&[], 0); 2],
            rate: usize::MAX,
            kanaele: 0,
            zufall: 0x1F2E_3D4C,
            bits: 0,
            gleichlauf: None,
            offen: (0, 0, false),
        })
    }

    /// Nächsten Rahmen aus einem ADTS-Strom nach `pcm` (mindestens
    /// [`PCM_MIN`], verschachtelt). Liefert, wie viele Bytes von `ein`
    /// erledigt sind; ohne Rahmen fehlt der Rest, um weiterzukommen.
    pub fn dekodieren(&mut self, ein: &[u8], pcm: &mut [i16]) -> (usize, Option<Rahmen>) {
        let mut ab = 0;
        if self.offen.0 == 0 {
            // im Gleichlauf direkt weiter, sonst zwei passende Köpfe suchen
            let gleich = ein.len() >= 7 && Kopf::lesen(ein).is_some() && self.gleichlauf == Some(fest(ein));
            if !gleich {
                self.gleichlauf = None;
                loop {
                    let Some(rest) = ein.get(ab..).filter(|r| r.len() >= 7) else { return (ab, None) };
                    let ganz = |k: &Kopf| ab + k.laenge == ein.len();
                    match if rest[0] == 0xFF { kette(ein, ab, 1) } else { Some(false) } {
                        Some(true) => break,
                        // (der letzte Rahmen vor dem Ende)
                        None if Kopf::lesen(rest).as_ref().is_some_and(ganz) => break,
                        None if Kopf::lesen(rest).is_some() => return (ab, None),
                        _ => ab += 1,
                    }
                }
            }
            let Some(k) = Kopf::lesen(&ein[ab..]) else { return (ab, None) };
            if ab + k.laenge > ein.len() {
                return (ab, None);
            }
            self.gleichlauf = Some(fest(&ein[ab..]));
            self.rate_setzen(k.rate);
            if self.kanaele == 0 {
                self.kanaele = k.kanaele.clamp(1, 2);
            }
            let bits = k.laenge * 8 / (k.weitere + 1);
            self.bits = if self.bits == 0 { bits * 32 } else { self.bits - self.bits / 32 + bits };
            self.offen = (k.weitere + 1, k.laenge - k.kopf, k.pruefsumme && k.weitere > 0);
            ab += k.kopf;
        }
        let (bloecke, bytes, pruefsumme) = self.offen;
        let Some(d) = ein.get(ab..ab + bytes) else {
            // (kann nur sein, wenn der Aufrufer weniger bringt als vorher)
            self.offen.0 = 0;
            return (ein.len(), None);
        };
        let gelesen = self.block(d, pcm);
        let gut = gelesen.is_ok();
        // nach dem letzten Block und nach einem kaputten zum nächsten Rahmen
        let weg = match gelesen {
            Ok(n) if bloecke > 1 => (n + if pruefsumme { 2 } else { 0 }).min(bytes),
            _ => bytes,
        };
        self.offen = if weg < bytes { (bloecke - 1, bytes - weg, pruefsumme) } else { (0, 0, false) };
        (ab + weg, Some(self.rahmen(gut)))
    }

    /// Rahmen ohne Kopf (aus MP4) dekodieren; `rate` ist die Nummer der Rate
    /// ([`aus_esds`]).
    pub fn rohrahmen(&mut self, d: &[u8], rate: usize, pcm: &mut [i16]) -> Rahmen {
        self.rate_setzen(rate.min(RATEN.len() - 1));
        self.kanaele = self.kanaele.max(1);
        self.offen.0 = 0;
        let gut = self.block(d, pcm).is_ok();
        self.rahmen(gut)
    }

    fn rahmen(&self, gut: bool) -> Rahmen {
        let rate = RATEN[self.rate];
        Rahmen { rate, kanaele: self.kanaele, kbit: (self.bits as u32 / 32 * (rate / 25) / 1024 + 20) / 40, gut }
    }

    /// Nach einem Sprung in der Datei: nichts vom Alten nachklingen lassen.
    pub fn neu_ansetzen(&mut self) {
        self.gleichlauf = None;
        self.offen = (0, 0, false);
        self.kanal.iter_mut().for_each(|k| k.nachklang.fill(0.0));
    }

    fn rate_setzen(&mut self, rate: usize) {
        if self.rate != rate {
            self.rate = rate;
            let [lang, kurz, tns_lang, tns_kurz] = JE_RATE[rate];
            self.grenzen = [Grenzen::neu(LANG[usize::from(lang)], tns_lang), Grenzen::neu(KURZ[usize::from(kurz)], tns_kurz)];
        }
    }

    /// Ein Block (raw_data_block) nach `pcm`; liefert seine Länge in Bytes.
    fn block(&mut self, d: &[u8], pcm: &mut [i16]) -> Geht<usize> {
        let mut bits = Bits { d, pos: 0 };
        let r = self.elemente(&mut bits);
        match r {
            Ok(n) => {
                if n != self.kanaele {
                    self.kanaele = n;
                    self.kanal.iter_mut().for_each(|k| k.nachklang.fill(0.0));
                }
                for k in 0..n {
                    self.klang(k, pcm);
                }
                Ok(bits.pos.div_ceil(8))
            }
            Err(e) => {
                for (c, k) in self.kanal[..self.kanaele].iter_mut().enumerate() {
                    ausgeben(&k.nachklang, pcm, c, self.kanaele);
                    k.nachklang.fill(0.0);
                }
                Err(e)
            }
        }
    }

    /// Alle Elemente bis zum Ende des Blocks lesen; liefert die Kanäle.
    fn elemente(&mut self, bits: &mut Bits<'_>) -> Geht<usize> {
        let mut kanaele = 0;
        loop {
            bits.pruefen()?;
            match bits.nimm(3) {
                // einzelner Kanal
                0 => {
                    sonst_kaputt(kanaele < 2)?;
                    bits.nimm(4);
                    self.kanalstrom(bits, kanaele, false)?;
                    self.formen(kanaele);
                    kanaele += 1;
                }
                1 => {
                    sonst_kaputt(kanaele == 0)?;
                    bits.nimm(4);
                    self.paar(bits)?;
                    kanaele = 2;
                }
                // Daten: nicht für uns
                4 => {
                    bits.nimm(4);
                    let gerade = bits.ja();
                    let mut n = bits.nimm(8);
                    if n == 255 {
                        n += bits.nimm(8);
                    }
                    if gerade {
                        bits.pos = bits.pos.next_multiple_of(8);
                    }
                    bits.pos += 8 * n;
                }
                // Kanalbelegung: nur überspringen
                5 => {
                    bits.nimm(10);
                    let [vorn, seite, hinten] = std::array::from_fn(|_| bits.nimm(4));
                    let tief = bits.nimm(2);
                    let daten = bits.nimm(3);
                    let kopplung = bits.nimm(4);
                    for n in [4, 4, 3] {
                        if bits.ja() {
                            bits.nimm(n);
                        }
                    }
                    bits.pos += 5 * (vorn + seite + hinten + kopplung) + 4 * (tief + daten);
                    bits.pos = bits.pos.next_multiple_of(8);
                    let n = bits.nimm(8);
                    bits.pos += 8 * n;
                }
                // Fülldaten, darin SBR und PS
                6 => {
                    let mut n = bits.nimm(4);
                    if n == 15 {
                        n = n + bits.nimm(8) - 1;
                    }
                    bits.pos += 8 * n;
                }
                7 => {
                    bits.pruefen()?;
                    sonst_kaputt(kanaele > 0)?;
                    return Ok(kanaele);
                }
                // Kopplung und Tiefton: mehr als Stereo
                _ => return Err(Kaputt),
            }
        }
    }

    /// Kanalpaar mit Stereo-Verfahren.
    fn paar(&mut self, bits: &mut Bits<'_>) -> Geht {
        let gemeinsam = bits.ja();
        // 0 nie, 1 je Band, 2 immer Mitte und Seite
        let mut art = 0;
        let mut ms = [0u8; 128];
        if gemeinsam {
            let t = Teilung::lesen(bits, &self.grenzen)?;
            self.kanal.iter_mut().for_each(|k| k.teilung = t);
            art = bits.nimm(2);
            sonst_kaputt(art != 3)?;
            for g in 0..t.gruppen.iter().take_while(|g| **g > 0).count() {
                for m in &mut ms[g * 16..g * 16 + t.baender] {
                    *m = if art == 1 { bits.nimm(1) as u8 } else { art as u8 / 2 };
                }
            }
        }
        for k in 0..2 {
            self.kanalstrom(bits, k, gemeinsam)?;
        }
        if gemeinsam {
            let [l, r] = &mut self.kanal;
            let (links, rechts) = (l.spektrum.as_flattened_mut(), r.spektrum.as_flattened_mut());
            l.teilung.je_band(&self.grenzen, &mut |i, wo| {
                let (a, b) = (&mut links[wo.clone()], &mut rechts[wo]);
                let kopie = match r.buch[i] {
                    // beide Kanäle rauschen gleich
                    RAUSCHEN if ms[i] == 1 && l.buch[i] == RAUSCHEN => hoch_viertel(i32::from(r.faktor[i]) - i32::from(l.faktor[i])),
                    buch @ INTENSITAET_MINUS.. => {
                        let minus = (buch == INTENSITAET_MINUS) != (art == 1 && ms[i] == 1);
                        hoch_viertel(-i32::from(r.faktor[i])) * if minus { -1.0 } else { 1.0 }
                    }
                    buch => {
                        if ms[i] == 1 && buch != RAUSCHEN && l.buch[i] < RAUSCHEN {
                            for (a, b) in a.iter_mut().zip(b) {
                                (*a, *b) = (*a + *b, *a - *b);
                            }
                        }
                        return Ok(());
                    }
                };
                for (a, b) in a.iter().zip(b) {
                    *b = a * kopie;
                }
                Ok(())
            })?;
        }
        self.formen(0);
        self.formen(1);
        Ok(())
    }

    fn formen(&mut self, k: usize) {
        let k = &mut self.kanal[k];
        for f in &k.formung[..k.formungen] {
            f.anwenden(k.spektrum.as_flattened_mut());
        }
    }

    /// Einen Kanal lesen und sein Spektrum ausrechnen.
    fn kanalstrom(&mut self, bits: &mut Bits<'_>, kanal: usize, gemeinsam: bool) -> Geht {
        let k = &mut self.kanal[kanal];
        let gesamt = bits.nimm(8) as i32;
        if !gemeinsam {
            k.teilung = Teilung::lesen(bits, &self.grenzen)?;
        }
        k.abschnitte(bits)?;
        k.faktoren(bits, &self.buecher, gesamt)?;
        // einzelne hohe Werte (nur lange Blöcke): (Stelle, Zuschlag)
        let mut pulse = [(0, 0); 4];
        let kurz = k.teilung.kurz();
        if bits.ja() {
            sonst_kaputt(kurz == 0)?;
            let n = bits.nimm(2) + 1;
            let band = bits.nimm(6);
            sonst_kaputt(band < self.grenzen[0].n)?;
            let mut i = self.grenzen[0].stelle(band);
            for p in &mut pulse[..n] {
                i += bits.nimm(5);
                *p = (i, bits.nimm(4) as i16);
            }
            sonst_kaputt(i < 1024)?;
        }
        k.formungen = 0;
        if bits.ja() {
            k.formungen(bits, &self.grenzen)?;
        }
        // Verstärkungssteuerung gehört zu einem anderen Profil
        sonst_kaputt(!bits.ja())?;

        let spektrum_f = k.spektrum.as_flattened_mut();
        spektrum_f.fill(0.0);
        // die Rücktransformation teilt durch ihre Länge (1024 oder 128)
        let teiler = [40, 28][kurz];
        let (q, potenz, zufall) = (&mut self.q, &self.t.potenz, &mut self.zufall);
        let (buch, faktor) = (&k.buch, &k.faktor);
        k.teilung.je_band(&self.grenzen, &mut |i, wo| {
            let ziel = &mut spektrum_f[wo.clone()];
            match buch[i] {
                0 | INTENSITAET_MINUS.. => {}
                RAUSCHEN => {
                    let mut summe = 0.0;
                    for x in ziel.iter_mut() {
                        *zufall = zufall.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                        *x = *zufall as i32 as f32 / (1u32 << 31) as f32;
                        summe += *x * *x;
                    }
                    let g = hoch_viertel(i32::from(faktor[i]) - teiler) / f32::max(summe, 1e-9).sqrt();
                    ziel.iter_mut().for_each(|x| *x *= g);
                }
                nr => {
                    let q = &mut q[wo.clone()];
                    spektrum(nr, &self.buecher, bits, q)?;
                    bits.pruefen()?;
                    if kurz == 0 {
                        for &(i, plus) in pulse.iter().filter(|p| p.1 != 0 && wo.contains(&p.0)) {
                            let v = &mut q[i - wo.start];
                            *v += if *v > 0 { plus } else { -plus };
                        }
                    }
                    entpacken(ziel, q, potenz, hoch_viertel(i32::from(faktor[i]) - 100 - teiler));
                }
            }
            Ok(())
        })
    }

    /// Spektrum → Töne: Rücktransformation, Fenster, Überlappen, ausgeben.
    #[cfg_attr(target_os = "espidf", optimize(speed))]
    fn klang(&mut self, kanal: usize, pcm: &mut [i16]) {
        let (t, kanaele) = (&self.t, self.kanaele);
        let k = &mut self.kanal[kanal];
        let Ok(alt): Result<&mut [f32; 1024], _> = (&mut *k.nachklang).try_into() else { return };
        let (folge, davor, form) = (k.teilung.folge, usize::from(k.form_alt), usize::from(k.teilung.form));
        k.form_alt = k.teilung.form;
        if folge != ACHT_KURZE {
            dct4(&mut k.spektrum, &mut self.arbeit, &t.lang[0], &t.dreh);
            let u = self.arbeit.as_flattened();
            let (u0, u1) = u.split_at(512);
            // Paare von beiden Enden zur Mitte
            let (frei, unten, oben) = t.fenster(folge == STOPP, davor);
            let (vorn, hinten) = alt.split_at_mut(512);
            hinten.iter_mut().rev().zip(&u1[..frei]).for_each(|(h, u)| *h -= u);
            let paare = vorn[frei..].iter_mut().zip(hinten[..512 - frei].iter_mut().rev());
            for (((v, h), u), (unten, oben)) in paare.zip(&u1[frei..]).zip(unten.iter().zip(oben.iter().rev())) {
                *v += u * unten;
                *h -= u * oben;
            }
            ausgeben(alt, pcm, kanal, kanaele);
            let (frei, unten, oben) = t.fenster(folge == START, form);
            let (vorn, hinten) = alt.split_at_mut(512);
            vorn.iter_mut().zip(u0.iter().rev()).take(frei).for_each(|(v, u)| *v = -u);
            hinten[512 - frei..].fill(0.0);
            let paare = vorn[frei..].iter_mut().zip(hinten[..512 - frei].iter_mut().rev());
            for (((v, h), u), (unten, oben)) in paare.zip(u0[..512 - frei].iter().rev()).zip(unten.iter().zip(oben.iter().rev())) {
                *v = -u * oben;
                *h = -u * unten;
            }
            return;
        }
        // Acht kurze Blöcke in der Mitte. Was in den nächsten Rahmen reicht
        // (576 Werte, ab dem vierten Block), wartet vorn im Spektrum, wo die
        // Blöcke bis dahin schon verarbeitet sind.
        for w in 0..8 {
            dct4(&mut k.spektrum[w * 64..w * 64 + 64], &mut self.arbeit[..64], &t.kurz[0], &t.dreh);
            let spaeter = k.spektrum.as_flattened_mut();
            match w {
                3 => spaeter[..512].fill(0.0),
                4 => spaeter[512..576].fill(0.0),
                _ => {}
            }
            let u = &self.arbeit.as_flattened()[..128];
            let (steigend, fallend) = (&t.kurz[if w == 0 { davor } else { form }][..128], &t.kurz[form][..128]);
            let mut dazu = |n: usize, v: f32| {
                let n = 448 + 128 * w + n;
                match alt.get_mut(n) {
                    Some(a) => *a += v,
                    None => spaeter[n - 1024] += v,
                }
            };
            for n in 0..64 {
                let (a, b) = (u[64 + n], u[63 - n]);
                dazu(n, a * steigend[n]);
                dazu(127 - n, -a * steigend[127 - n]);
                dazu(128 + n, -b * fallend[127 - n]);
                dazu(255 - n, -b * fallend[n]);
            }
        }
        ausgeben(alt, pcm, kanal, kanaele);
        alt[..576].copy_from_slice(&k.spektrum.as_flattened()[..576]);
        alt[576..].fill(0.0);
    }
}

/// Ganze Zahlen des Stroms in Werte des Spektrums: ±|q|^(4/3) · `g`.
#[cfg_attr(target_os = "espidf", optimize(speed))]
fn entpacken(ziel: &mut [f32], q: &[i16], potenz: &[f32], g: f32) {
    for (x, &q) in ziel.iter_mut().zip(q) {
        if q != 0 {
            let n = usize::from(q.unsigned_abs());
            let v = g * potenz.get(n).copied().unwrap_or_else(|| n as f32 * (n as f32).cbrt());
            *x = if q < 0 { -v } else { v };
        }
    }
}

/// Einen Kanal runden, begrenzen und in `pcm` einreihen.
#[cfg_attr(target_os = "espidf", optimize(speed))]
fn ausgeben(x: &[f32], pcm: &mut [i16], kanal: usize, kanaele: usize) {
    for (z, x) in pcm.chunks_exact_mut(kanaele.max(1)).zip(x) {
        if let Some(z) = z.get_mut(kanal) {
            // Bei 1,5 · 2^23 steht die gerundete Zahl in den untersten Bits.
            *z = (x.max(-32768.0).min(32767.0) + 12_582_912.0).to_bits() as i16;
        }
    }
}

fn rate_nummer(rate: u32) -> Option<usize> {
    RATEN.iter().position(|&r| r == rate)
}

// --------------------------------------------------------------- Tabellen

/// Codes je Länge (ab 1 Bit): Skalenfaktoren, dann die Codebücher 1–11 der
/// Norm.
const ANZAHL: [&[u8]; 12] = [
    &[1, 0, 1, 3, 2, 4, 3, 5, 4, 6, 6, 6, 5, 8, 4, 7, 3, 7, 46],
    &[1, 0, 0, 0, 8, 0, 24, 0, 24, 8, 16],
    &[0, 0, 1, 1, 7, 24, 15, 19, 14],
    &[1, 0, 0, 4, 2, 6, 3, 5, 15, 15, 8, 9, 3, 3, 5, 2],
    &[0, 0, 0, 10, 6, 0, 9, 21, 8, 14, 11, 2],
    &[1, 0, 0, 4, 4, 0, 4, 12, 12, 12, 18, 10, 4],
    &[0, 0, 0, 9, 0, 16, 13, 8, 23, 8, 4],
    &[1, 0, 2, 1, 0, 4, 5, 10, 14, 15, 8, 4],
    &[0, 0, 1, 5, 7, 10, 14, 15, 8, 4],
    &[1, 0, 2, 1, 0, 4, 3, 8, 11, 20, 31, 38, 32, 14, 4],
    &[0, 0, 0, 3, 8, 14, 17, 25, 31, 41, 22, 8],
    &[0, 0, 0, 2, 6, 7, 16, 59, 55, 95, 43, 6],
];

/// Ihre Werte in der Reihenfolge der Codes: 1–4 vier zu 2 Bit, 5–10 zwei zu
/// 4 Bit.
static WERTE: [u8; 1073] = [
    60, 59, 61, 58, 62, 57, 63, 56, 64, 55, 65, 66, 54, 67, 53, 68, 52, 69, 51, 70, 50, 49, 71, 72, 48, 73, 47, 74, 46, 76, 75, 77, 78, 45, 43, 44,
    79, 42, 41, 80, 40, 81, 39, 82, 38, 83, 37, 35, 85, 33, 36, 34, 84, 32, 87, 89, 30, 31, 86, 29, 26, 27, 28, 24, 88, 25, 22, 23, 90, 21, 19, 3, 1,
    2, 0, 98, 99, 100, 101, 102, 117, 97, 91, 92, 93, 94, 95, 96, 104, 111, 112, 113, 114, 115, 116, 110, 105, 106, 107, 108, 109, 118, 6, 8, 9, 10,
    5, 103, 120, 119, 4, 7, 15, 16, 18, 20, 17, 11, 12, 14, 13, 85, 149, 21, 84, 101, 86, 81, 89, 69, 133, 37, 82, 97, 73, 88, 165, 80, 5, 65, 145,
    100, 25, 90, 153, 70, 105, 102, 17, 150, 20, 148, 22, 68, 161, 33, 137, 104, 98, 74, 72, 129, 146, 96, 41, 24, 9, 66, 134, 132, 36, 1, 64, 106,
    152, 166, 38, 169, 6, 16, 164, 144, 18, 4, 26, 154, 136, 34, 40, 130, 170, 10, 160, 8, 0, 162, 138, 42, 32, 2, 128, 168, 85, 149, 21, 86, 81, 84,
    69, 89, 101, 73, 37, 97, 88, 100, 82, 20, 133, 145, 5, 80, 153, 150, 70, 25, 102, 65, 22, 68, 17, 165, 105, 90, 148, 98, 146, 33, 72, 137, 164,
    154, 41, 66, 169, 24, 1, 18, 129, 161, 134, 36, 9, 26, 6, 4, 64, 152, 144, 96, 106, 38, 16, 104, 132, 74, 166, 136, 34, 130, 0, 40, 42, 170, 8,
    138, 32, 10, 160, 128, 2, 162, 168, 0, 64, 1, 16, 4, 80, 5, 20, 17, 68, 21, 65, 84, 85, 69, 81, 128, 2, 6, 144, 100, 9, 25, 96, 22, 148, 8, 36,
    24, 32, 18, 132, 101, 37, 88, 89, 97, 72, 73, 33, 149, 86, 145, 70, 10, 26, 164, 104, 66, 129, 41, 160, 105, 82, 133, 90, 165, 40, 38, 74, 161,
    152, 168, 42, 169, 153, 102, 106, 34, 136, 98, 137, 150, 146, 170, 166, 154, 134, 130, 162, 138, 85, 21, 81, 84, 69, 64, 80, 0, 5, 68, 65, 20, 1,
    17, 4, 16, 149, 89, 101, 86, 148, 145, 100, 133, 25, 22, 88, 37, 70, 97, 82, 73, 144, 132, 96, 129, 18, 36, 6, 24, 33, 66, 9, 72, 128, 2, 32, 8,
    105, 165, 153, 90, 102, 150, 104, 164, 152, 41, 26, 161, 38, 137, 74, 169, 98, 134, 146, 106, 154, 166, 40, 160, 10, 136, 34, 130, 170, 42, 168,
    162, 138, 68, 52, 84, 69, 67, 83, 53, 51, 85, 36, 70, 100, 66, 35, 101, 50, 86, 37, 99, 54, 82, 20, 116, 65, 71, 19, 87, 117, 49, 21, 115, 81,
    55, 38, 102, 34, 98, 18, 114, 39, 97, 118, 103, 22, 33, 64, 4, 133, 132, 3, 72, 131, 48, 88, 56, 5, 80, 113, 17, 23, 40, 2, 134, 96, 104, 119, 6,
    32, 130, 112, 1, 7, 120, 24, 135, 129, 16, 128, 8, 136, 0, 68, 84, 67, 69, 52, 85, 53, 83, 51, 99, 101, 37, 35, 36, 54, 100, 82, 86, 66, 50, 70,
    98, 38, 34, 102, 21, 117, 115, 55, 19, 87, 81, 49, 116, 20, 65, 71, 118, 18, 39, 103, 114, 97, 33, 22, 119, 113, 17, 23, 80, 48, 133, 5, 3, 88,
    131, 56, 64, 6, 2, 104, 32, 4, 134, 130, 40, 132, 96, 72, 16, 24, 112, 129, 120, 135, 7, 1, 136, 8, 0, 128, 0, 16, 1, 17, 33, 18, 32, 2, 49, 19,
    34, 48, 3, 35, 50, 20, 65, 21, 81, 51, 36, 4, 64, 66, 37, 82, 5, 97, 80, 22, 67, 53, 52, 83, 38, 98, 23, 54, 6, 96, 68, 113, 69, 114, 84, 99, 39,
    115, 100, 85, 70, 55, 112, 7, 101, 86, 116, 71, 87, 117, 118, 102, 103, 119, 17, 33, 16, 18, 1, 34, 0, 32, 2, 49, 19, 50, 35, 51, 65, 20, 66, 36,
    48, 3, 67, 52, 82, 81, 37, 21, 83, 53, 68, 84, 4, 69, 64, 38, 98, 97, 22, 54, 99, 85, 80, 100, 5, 70, 113, 114, 39, 101, 115, 23, 86, 55, 102,
    116, 96, 71, 6, 117, 118, 103, 87, 112, 7, 119, 0, 16, 1, 17, 33, 18, 32, 2, 49, 34, 19, 48, 3, 35, 50, 20, 65, 36, 21, 66, 51, 4, 64, 81, 37,
    22, 52, 82, 97, 67, 5, 38, 80, 23, 53, 24, 129, 68, 83, 98, 113, 6, 130, 40, 54, 39, 69, 145, 25, 114, 96, 84, 99, 131, 7, 146, 56, 70, 55, 8,
    161, 100, 41, 85, 128, 112, 115, 162, 147, 132, 26, 116, 101, 86, 72, 71, 57, 177, 88, 144, 133, 163, 42, 9, 178, 148, 102, 193, 73, 134, 27,
    149, 164, 87, 117, 43, 28, 194, 179, 58, 89, 103, 135, 180, 10, 118, 195, 160, 165, 74, 104, 44, 150, 151, 75, 176, 105, 59, 90, 136, 120, 197,
    60, 181, 119, 196, 182, 166, 76, 121, 91, 11, 198, 106, 192, 167, 92, 122, 152, 12, 183, 137, 153, 168, 123, 199, 107, 139, 184, 124, 108, 138,
    169, 140, 154, 155, 156, 171, 201, 170, 185, 200, 186, 202, 203, 172, 187, 188, 204, 17, 18, 33, 34, 16, 1, 19, 50, 49, 35, 51, 32, 2, 36, 66,
    20, 65, 0, 67, 52, 48, 3, 68, 37, 82, 21, 81, 83, 53, 84, 69, 98, 38, 99, 64, 97, 4, 22, 54, 85, 100, 70, 101, 114, 55, 39, 86, 130, 115, 80,
    113, 5, 129, 23, 131, 116, 71, 40, 102, 117, 24, 56, 132, 72, 87, 133, 88, 118, 103, 146, 96, 104, 147, 57, 145, 41, 6, 134, 148, 73, 162, 25,
    119, 135, 149, 120, 163, 89, 164, 42, 161, 58, 150, 105, 128, 74, 112, 178, 121, 179, 166, 26, 177, 151, 7, 136, 165, 59, 90, 137, 181, 8, 180,
    43, 122, 106, 167, 75, 27, 194, 152, 195, 182, 91, 196, 183, 197, 60, 107, 144, 168, 160, 193, 9, 76, 153, 198, 44, 138, 154, 28, 184, 199, 123,
    92, 108, 169, 139, 200, 10, 124, 176, 170, 185, 186, 11, 187, 155, 171, 192, 140, 201, 172, 156, 188, 203, 12, 202, 204,
];

/// Zwei zu 5 Bit, 16 = folgt einzeln.
static WERTE_11: [u16; 289] = [
    0, 33, 528, 32, 1, 65, 34, 66, 35, 97, 98, 64, 67, 2, 99, 129, 36, 130, 68, 131, 100, 96, 3, 161, 162, 69, 132, 37, 163, 101, 164, 133, 194, 70,
    193, 195, 102, 38, 144, 112, 517, 515, 516, 196, 518, 128, 134, 4, 80, 165, 176, 519, 514, 520, 71, 226, 103, 197, 166, 208, 522, 227, 225, 521,
    240, 48, 39, 135, 523, 228, 524, 272, 513, 198, 304, 72, 167, 336, 525, 259, 258, 104, 160, 526, 368, 229, 136, 199, 230, 5, 260, 527, 400, 40,
    257, 464, 168, 432, 105, 261, 231, 73, 262, 290, 291, 496, 137, 200, 192, 292, 169, 263, 232, 41, 323, 6, 322, 289, 293, 138, 74, 294, 106, 201,
    324, 264, 325, 295, 355, 42, 224, 326, 233, 107, 170, 321, 139, 354, 418, 202, 419, 75, 512, 171, 357, 356, 296, 234, 265, 16, 141, 7, 109, 358,
    417, 420, 387, 77, 421, 266, 203, 328, 327, 450, 388, 43, 140, 353, 108, 45, 386, 235, 110, 172, 173, 452, 142, 359, 451, 389, 422, 390, 256,
    360, 76, 297, 453, 205, 330, 482, 267, 298, 454, 329, 174, 361, 449, 78, 204, 44, 424, 8, 423, 236, 391, 237, 483, 385, 206, 79, 485, 484, 46,
    299, 143, 455, 269, 425, 268, 175, 111, 331, 362, 392, 486, 487, 270, 481, 238, 288, 9, 301, 300, 393, 456, 333, 457, 394, 207, 239, 302, 488,
    363, 366, 47, 332, 334, 427, 426, 365, 364, 271, 459, 428, 397, 489, 458, 320, 395, 303, 10, 396, 352, 398, 335, 429, 13, 460, 490, 491, 367,
    461, 416, 11, 430, 492, 493, 399, 448, 462, 431, 384, 463, 14, 12, 494, 480, 15, 495,
];

#[cfg(test)]
mod tests {
    use super::*;

    /// Schnelle Rücktransformation gegen die Formel der Norm, lang und kurz.
    #[test]
    fn dct4_wie_die_formel() {
        let t = Tabellen::neu();
        for (n, sinus) in [(1024usize, &t.lang[0]), (128, &t.kurz[0])] {
            let mut zufall = 7u32;
            let x: Vec<f32> = (0..n)
                .map(|_| {
                    zufall = zufall.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    zufall as i32 as f32 / 2f32.powi(31)
                })
                .collect();
            let mut spektrum: Vec<Komplex> = x.chunks(2).map(|p| [p[0], p[1]]).collect();
            let mut a = vec![[0.0; 2]; n / 2];
            dct4(&mut spektrum, &mut a, sinus, &t.dreh);
            for (m, &ist) in a.as_flattened().iter().enumerate() {
                let soll: f64 = x.iter().enumerate().map(|(k, x)| f64::from(*x) * (core::f64::consts::PI / n as f64 * (m as f64 + 0.5) * (k as f64 + 0.5)).cos()).sum();
                assert!((soll - f64::from(ist)).abs() < 1e-3, "{n}: Wert {m} ist {ist}, soll {soll}");
            }
        }
    }

    /// Beide Fenster: Quadrate der steigenden und fallenden Hälfte ergeben 1,
    /// der erste Wert des KBD-Fensters steht in der Norm.
    #[test]
    fn fenster_ergaenzen_sich() {
        let t = Tabellen::neu();
        for f in t.lang.iter().chain(&t.kurz) {
            assert!((0..f.len()).all(|i| (f[i].powi(2) + f[f.len() - 1 - i].powi(2) - 1.0).abs() < 2e-6));
        }
        assert!((t.lang[1][0] - 0.000_292_561_54).abs() < 1e-8 && (t.kurz[1][0] - 0.000_043_795_704).abs() < 1e-8, "{} {}", t.lang[1][0], t.kurz[1][0]);
    }
}
