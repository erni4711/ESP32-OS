//! Glas, das seine Form ändert: Die Pille der Insel wächst zur Karte.
//!
//! [`super::flaeche`] rechnet den gewölbten Rand Punkt für Punkt aus dem
//! weichen Untergrund, für jede Form neu (am Board 60 bis 90 ms, die ganze
//! Bewegung dauert 190). Hier kommen zwei Fassungen des Untergrunds am Stück
//! aus den schnellen Schleifen: getönt wie das Innere und getönt wie der
//! äusserste Rand. Jeder Punkt des Rands liegt dazwischen, dazu Schein,
//! dunkle Linie und Lichtkante – das ist eine einzige Mischung, die an den
//! geraden Kanten für die ganze Reihe gilt. Nur Glas ohne gebrochenes Bild
//! ([`Material::scharf`] 0).

use super::*;
use crate::grafik::{eckensaum, mischen565};

/// Je Viertelpunkt Abstand von der Kante.
struct Stufe {
    /// so weit ist die Tönung die des Rands (0 = innen, 1 = Rand)
    rand: f32,
    schein: (f32, f32),
    kante: (f32, f32),
    linie: f32,
}

/// Anteile der beiden Fassungen und was dazukommt (256 = voll; für Rot und
/// Blau, für Grün).
#[derive(Clone, Copy, Default)]
struct Mischung {
    innen: u16,
    rand: u16,
    dazu: (u16, u16),
}

impl Mischung {
    #[inline]
    fn punkt(&self, t: u16, r: u16) -> u16 {
        let rb = |p: u16| u32::from(p & 0xF800) << 5 | u32::from(p & 0x1F);
        let g = |p: u16| u32::from(p >> 5 & 63);
        let (i, k) = (u32::from(self.innen), u32::from(self.rand));
        let a = rb(t) * i + rb(r) * k + u32::from(self.dazu.0) * 0x1_0001;
        let b = g(t) * i + g(r) * k + u32::from(self.dazu.1);
        ((a >> 24 & 31) << 11 | (b >> 8 & 63) << 5 | a >> 8 & 31) as u16
    }

    /// Dasselbe mit den Zahlen der Gruppen, für eine ganze Reihe.
    fn knoten(&self, t: &mut [Acht], r: &[Acht]) {
        let (i, k) = (i32::from(self.innen), i32::from(self.rand));
        // (voll ist hier Rot 31 · 1024, Grün 63 · 512, Blau 31 · 256)
        let [rb, g] = [self.dazu.0, self.dazu.1].map(|d| i32::from(d) - 128);
        let dazu = [rb * 1024, 0, g * 512, 0, rb * 256, 0];
        for ((t, r), d) in Acht::flach_mut(t).iter_mut().zip(Acht::flach(r)).zip(dazu.into_iter().cycle()) {
            *t = ((i32::from(*t) * i + i32::from(*r) * k + d) >> 8) as i16;
        }
    }
}

/// Eine Form in Gerätepunkten: Kasten mit Ecken vom Radius `r`, darum ein
/// Schatten (Breite, nach unten versetzt um, Stärke; wie
/// [`Zeichner::schatten`]).
#[derive(Clone, Copy, Debug)]
pub struct Form {
    pub l: (i32, i32, i32, i32),
    pub r: i32,
    pub schatten: (i32, i32, u32),
}

/// In [`Formglas::deckung`]: nichts als Inneres.
const INNEN: u8 = 33;

pub struct Formglas {
    m: Material,
    aussen: i32,
    stufen: Vec<Stufe>,
    /// [`hoch17`] für 0 bis 256 Teile
    licht: Vec<f32>,
    /// Die obere Hälfte ist heller. Das gilt überall wie in der Form am Ende:
    /// Bildschirmzeile und Höhe.
    ziel: (i32, i32),
    /// Für diesen Radius gelten die Tafeln der Ecken (Zeile · Radius +
    /// Spalte, von der Kante gezählt): Deckung bis 32 und Mischung, diese für
    /// oben links, oben rechts, unten links, unten rechts
    radius: i32,
    deckung: Vec<u8>,
    ecken: [Vec<Mischung>; 4],
    /// Schatten (Radius, Breite, Stärke) und was er in einer Ecke wegnimmt
    /// (Zeile · Weite + Spalte, vom geraden Teil gezählt)
    schatten: (i32, i32, u32),
    dunkel: Vec<u16>,
}

impl Formglas {
    /// Für Glas aus `m`, das am Ende bei `ziel` (Bildschirm, logisch) liegt.
    /// Ecken und Schatten sind höchstens `r` und `n` Punkte gross. Belegt
    /// Tafeln: nicht in [`crate::sys::malen`] rufen. `None` = kein Platz.
    pub fn neu(m: &Material, ziel: (i32, i32, i32, i32), (r, n): (i32, i32), mass: Mass) -> Option<Formglas> {
        let m = Material { scharf: 0, ..m.im_mass(mass) };
        let (y, h) = (mass.kante(ziel.1), mass.kante(ziel.1 + ziel.3) - mass.kante(ziel.1));
        let (rand, saum) = saumbreite(&m, (h, h), mass);
        let roh = randstufen(&m, rand, saum, mass);
        let aussen = roh[0].ton;
        let stufen = (0..)
            .zip(roh)
            .map(|(i, s)| {
                let u = (1.0 - i as f32 / 4.0 / rand.max(1) as f32).max(0.0);
                Stufe { rand: u * u, schein: s.schein, kante: s.kante, linie: s.linie }
            })
            .collect();
        let (r, n) = (mass.laenge(r) as usize, mass.laenge(n) as usize);
        fn platz<T: Clone + Default>(n: usize) -> Option<Vec<T>> {
            let mut v = Vec::new();
            v.try_reserve_exact(n).ok()?;
            v.resize(n, T::default());
            Some(v)
        }
        let ecke = || platz(r * r);
        Some(Formglas {
            m,
            aussen,
            stufen,
            licht: (0..=256).map(|i| hoch17(i as f32 / 256.0)).collect(),
            ziel: (y, h),
            radius: -1,
            deckung: platz(r * r)?,
            ecken: [ecke()?, ecke()?, ecke()?, ecke()?],
            schatten: (-1, 0, 0),
            dunkel: platz((r + n) * (r + n))?,
        })
    }

    fn saum(&self) -> i32 {
        self.stufen.len() as i32 / 4
    }

    /// Mischung im Abstand `d` (Punkte) von der Kante, `n` zeigt nach aussen.
    fn mischung(&self, d: f32, n: (f32, f32)) -> Mischung {
        let s = &self.stufen[((d * 4.0) as usize).min(self.stufen.len() - 1)];
        let l = -(n.0 * 0.55 + n.1 * 0.835);
        let l = if l > 0.0 { l } else { -l * 0.72 };
        let l = self.licht[((l * 256.0 + 0.5) as usize).min(256)];
        let (schein, linie, kante) = (s.schein.0 + s.schein.1 * l, s.linie * (1.0 - l), s.kante.0 + s.kante.1 * l);
        let dunkler = (1.0 - linie) * (1.0 - kante);
        let (a, dazu) = ((1.0 - schein) * dunkler * 256.0, schein * dunkler + kante);
        let rand = (a * s.rand + 0.5) as u16;
        let voll = |v: f32| (dazu * v * 256.0) as u16 + 128;
        Mischung { innen: (a + 0.5) as u16 - rand, rand, dazu: (voll(31.0), voll(63.0)) }
    }

    /// Tafeln für die Ecken und den Schatten von `f`, wenn es andere sind.
    fn tafeln(&mut self, f: &Form) {
        let (r, (n, _, staerke)) = (f.r, f.schatten);
        if self.radius != r {
            self.radius = r;
            let innen = (r - self.saum()).max(0) as f32;
            for (i, (dy, dx)) in (0..r).flat_map(|dy| (0..r).map(move |dx| (dy, dx))).enumerate() {
                let (ax, ay) = ((r - dx) as f32 - 0.5, (r - dy) as f32 - 0.5);
                let l = (ax * ax + ay * ay).sqrt();
                self.deckung[i] = if l <= innen { INNEN } else { ((r as f32 + 0.5 - l).clamp(0.0, 1.0) * 32.0 + 0.5) as u8 };
                if (1..=32).contains(&self.deckung[i]) {
                    for (e, (sx, sy)) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)].into_iter().enumerate() {
                        self.ecken[e][i] = self.mischung((r as f32 - l).max(0.0), (sx * ax / l, sy * ay / l));
                    }
                }
            }
        }
        if self.schatten != (r, n, staerke) {
            self.schatten = (r, n, staerke);
            for (i, (ey, ex)) in (0..r + n).flat_map(|ey| (0..r + n).map(move |ex| (ey, ex))).enumerate() {
                let d = if ey == 0 || ex == 0 { ex.max(ey) as f32 } else { ((ex * ex + ey * ey) as f32).sqrt() };
                let t = 1.0 - (d - r as f32).max(0.0) / n as f32;
                let a = if t <= 0.0 { 0 } else { (staerke as f32 * 16.0 * t * t) as u16 };
                self.dunkel[i] = if a < 8 { 0 } else { a };
            }
        }
    }

    /// `form` (ab dem Ursprung von `z`) über der Kulisse `k`; `lage` =
    /// Bildschirmpunkt des Ursprungs (logisch). Steht dort schon die Form
    /// `davor`, entsteht nur, was anders ist.
    pub fn malen(&mut self, z: &mut Zeichner<'_>, form: &Form, davor: Option<&Form>, k: &Kulisse, lage: (i32, i32)) {
        self.tafeln(form);
        let lage = lage_geraet(z, z.p.mass, lage);
        z.geraet(|g, _| self.zeichnen(g, form, davor, k, lage));
    }

    /// Von wo bis wo ist die Zeile `y` der Form nichts als Inneres?
    fn innen(&self, &Form { l: (x, y0, w, h), r, .. }: &Form, y: i32) -> (i32, i32) {
        let dy = (y - y0).min(y0 + h - 1 - y);
        let saum = self.saum();
        if dy < saum {
            return (0, 0);
        }
        let ab = if dy < r { r.max(saum) } else { saum };
        if w > 2 * ab { (x + ab, x + w - ab) } else { (0, 0) }
    }

    fn zeichnen(&self, z: &mut Zeichner<'_>, form: &Form, davor: Option<&Form>, k: &Kulisse, lage: (i32, i32)) {
        let &Form { l: (x, y, w, h), r, .. } = form;
        let saum = self.saum();
        let mit_schatten = |&Form { l: (x, y, w, h), schatten: (n, versatz, _), .. }: &Form| z.sichtbar(x - n, y - n, w + 2 * n, h + 2 * n + versatz);
        let s = davor.map_or(crate::grafik::LEER, mit_schatten).vereinigung(mit_schatten(form));
        if s.leer() || w < 2 * saum.max(r) || h < 2 {
            return;
        }
        z.beruehrt = z.beruehrt.vereinigung(s);
        // ab hier in Punkten ab dem Ursprung
        let (sx0, sx1) = (s.x0 - z.ox, s.x1 - z.ox);
        let (ziel_y, ziel_h) = self.ziel;
        let m = &self.m;
        let (ton_innen, ton_rand) = (toenen(k, m, m.deckung, ziel_y, ziel_h), toenen(k, m, self.aussen, ziel_y, ziel_h));
        // innen und Rand, für die ganze Breite und für die beiden Seiten
        let e = r.max(saum);
        let reihen = |von: i32, n: i32| [0; 2].map(|_| Reihen::neu(k, lage.0 + x + von, n));
        let [mut ganz, mut ganz_rand] = reihen(0, w);
        let mut seiten = [0, w - e].map(|von| (von, reihen(von, e)));
        let mut px = [0; 2].map(|_| vec![0u16; e as usize]);
        let gerade: [Vec<Mischung>; 2] = [-1.0, 1.0].map(|n| (0..saum).map(|d| self.mischung(d as f32 + 0.5, (n, 0.0))).collect());
        for yy in s.y0..s.y1 {
            let py = yy - z.oy;
            let sy = py + lage.1;
            let anfang = yy as usize * z.p.w;
            let zeile = &mut z.p.px[anfang + s.x0 as usize..anfang + s.x1 as usize];
            // sichtbarer Teil von `von` bis `bis`
            let teil = |von: i32, bis: i32| {
                let (von, bis) = (von.clamp(sx0, sx1), bis.clamp(sx0, sx1));
                (bis > von).then(|| (von, (von - sx0) as usize..(bis - sx0) as usize))
            };
            let v = py - y;
            let drin = (0..h).contains(&v);
            let dy = v.min(h - 1 - v);
            // aussen: Untergrund mit Schatten, auch unter den weichen Ecken
            let ecke = if drin { eckensaum(dy, r).1 } else { w };
            for (von, bis) in if drin { [(sx0, x + ecke), (x + w - ecke, sx1)] } else { [(sx0, sx1), (0, 0)] } {
                if let Some((von, i)) = teil(von, bis) {
                    let px = &mut zeile[i];
                    k.scharfe_zeile(lage.0 + von, sy, px);
                    self.schattenzeile(form, px, von, py);
                }
            }
            if !drin {
                continue;
            }
            // die beiden Seiten samt Ecken
            let unten = v >= h / 2;
            let oben_unten = dy < saum;
            let kante = if oben_unten { self.mischung(dy as f32 + 0.5, (0.0, if unten { 1.0 } else { -1.0 })) } else { Mischung::default() };
            // (in den Zeilen ohne Ecke ist nur der Saum mehr als Inneres)
            let breit = if dy < r { e } else { saum };
            for (rechts, (ab, reihen)) in seiten.iter_mut().enumerate() {
                let von = if rechts == 0 { 0 } else { e - breit };
                let px = px.each_mut().map(|p| &mut p[..breit as usize]);
                let [t, a] = px;
                reihen[0].zeile_je(sy, von, &ton_innen, t);
                reihen[1].zeile_je(sy, von, &ton_rand, a);
                let Some((von, i)) = teil(x + *ab + von, x + *ab + von + breit) else { continue };
                let erster = (von - x - *ab - if rechts == 0 { 0 } else { e - breit }) as usize;
                for (((u, q), &t), &a) in (von - x..).zip(&mut zeile[i]).zip(&t[erster..]).zip(&a[erster..]) {
                    let dx = if rechts == 0 { u } else { w - 1 - u };
                    if dx < r && dy < r {
                        let i = (dy * r + dx) as usize;
                        match self.deckung[i] {
                            0 => {}
                            INNEN => *q = t,
                            32 => *q = self.ecken[usize::from(unten) * 2 + rechts][i].punkt(t, a),
                            d => *q = mischen565(*q, self.ecken[usize::from(unten) * 2 + rechts][i].punkt(t, a), u32::from(d)),
                        }
                    } else if dx < dy {
                        *q = gerade[rechts].get(dx as usize).map_or(t, |m| m.punkt(t, a));
                    } else {
                        *q = kante.punkt(t, a);
                    }
                }
            }
            // dazwischen: oben und unten der Rand am Stück, sonst Inneres,
            // soweit es nicht schon da ist
            let (a, b) = (x + breit, x + w - breit);
            if oben_unten {
                if let Some((von, i)) = teil(a, b) {
                    ganz.knoten_je(sy, &ton_innen);
                    ganz_rand.knoten_je(sy, &ton_rand);
                    kante.knoten(&mut ganz.mitte, &ganz_rand.mitte);
                    ganz.malen(sy, von - x, &mut zeile[i]);
                }
                continue;
            }
            let (da0, da1) = davor.map_or((0, 0), |d| self.innen(d, py));
            let stuecke = if da1 > da0 { [teil(a, b.min(da0)), teil(a.max(da1), b)] } else { [teil(a, b), None] };
            if stuecke.iter().any(Option::is_some) {
                ganz.knoten_je(sy, &ton_innen);
            }
            for (von, i) in stuecke.into_iter().flatten() {
                ganz.malen(sy, von - x, &mut zeile[i]);
            }
        }
    }

    /// Die Punkte ab (`von`, `y`) im Schatten von `f` abdunkeln.
    fn schattenzeile(&self, f: &Form, px: &mut [u16], von: i32, y: i32) {
        let &Form { l: (x, y0, w, h), r, schatten: (n, versatz, _) } = f;
        let v = y - y0 - versatz;
        let ey = (r - v).max(v - (h - 1 - r)).max(0);
        if n <= 0 || ey >= r + n {
            return;
        }
        let weg = &self.dunkel[(ey * (r + n)) as usize..][..(r + n) as usize];
        // gerastert wie [`Zeichner::schatten`]
        let schwellen = BAYER[((y - y0) & 3) as usize].map(u16::from);
        let gerade = schwellen.map(|t| if weg[0] == 0 { 0 } else { u32::from((weg[0] + t) >> 4).min(32) });
        let bis = von + px.len() as i32;
        let (a, b) = (von.max(x - n + 1), bis.min(x + w + n - 1));
        let (m0, m1) = ((x + r).clamp(a.min(b), b), (x + w - r).clamp(a.min(b), b));
        let mut ecke = |a: i32, b: i32| {
            for i in a..b {
                let u = i - x;
                let g = weg[(r - u).max(u - (w - 1 - r)).max(0) as usize];
                if g != 0 {
                    let p = &mut px[(i - von) as usize];
                    *p = mischen565(*p, 0, u32::from((g + schwellen[(u & 3) as usize]) >> 4).min(32));
                }
            }
        };
        ecke(a, m0);
        ecke(m1.max(m0), b);
        if weg[0] != 0 && m1 > m0 {
            for (u, p) in (m0 - x..).zip(&mut px[(m0 - von) as usize..(m1 - von) as usize]) {
                *p = mischen565(*p, 0, gerade[(u & 3) as usize]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grafik::Puffer;

    /// Buntes, weiches Bild von hell nach dunkel.
    fn bild(mass: Mass) -> Puffer {
        let mut p = Puffer::im_mass(200, 140, 0, mass);
        let (w, h) = (p.gw(), p.gh());
        for (i, q) in p.px.iter_mut().enumerate() {
            let (x, y) = ((i % w) as f32 / w as f32, (i / w) as f32 / h as f32);
            let f = |v: f32| (v.clamp(0.0, 1.0) * 255.0) as i32;
            *q = raster565(f(0.3 + 0.7 * x), f(0.2 + 0.7 * (x * 5.0).sin().abs()), f(1.0 - 0.8 * y), (i % w) as i32, (i / w) as i32);
        }
        p
    }

    fn anteile(p: u16) -> [i32; 3] {
        [i32::from(p >> 11) * 2, i32::from(p >> 5 & 63), i32::from(p & 31) * 2]
    }

    /// Jede Form sieht aus wie [`flaeche`] mit [`Zeichner::schatten`], und
    /// aus der vorigen weitergezeichnet genau wie ganz neu.
    #[test]
    fn formen_wie_die_flaeche() {
        for mass in [Mass::EINS, Mass::FUENF_VIERTEL, Mass::ZWEI] {
            for farben in [&crate::thema::HELL, &crate::thema::DUNKEL] {
                let m = Material { scharf: 0, ..farben.leiste };
                let k = Kulisse::neu(bild(mass), 0, 0, 12).unwrap();
                let (pille, karte) = ((60, 90, 90, 40), (14, 12, 170, 100));
                let mut glas = Formglas::neu(&m, karte, (26, 9), mass).unwrap();
                let mut davor: Option<(Puffer, Form)> = None;
                for s in [0, 10, 40, 80, 100, 60, 100] {
                    let bei = |a: i32, b: i32| mass.kante(a) + (mass.kante(b) - mass.kante(a)) * s / 100;
                    let (x, y) = (bei(pille.0, karte.0), bei(pille.1, karte.1));
                    let l = (x, y, bei(pille.0 + pille.2, karte.0 + karte.2) - x, bei(pille.1 + pille.3, karte.1 + karte.3) - y);
                    let r = mass.laenge(26).min(l.3 / 2);
                    let form = Form { l, r, schatten: (mass.laenge(4 + s / 20), mass.laenge(2), farben.schatten) };
                    let mut neu = bild(mass);
                    glas.malen(&mut Zeichner::neu(&mut neu), &form, None, &k, (0, 0));
                    if let Some((mut p, d)) = davor.take() {
                        glas.malen(&mut Zeichner::neu(&mut p), &form, Some(&d), &k, (0, 0));
                        assert!(p.px == neu.px, "{mass:?} {s}: weitergezeichnet anders");
                    }
                    let mut soll = bild(mass);
                    let mut z = Zeichner::neu(&mut soll);
                    z.geraet(|z, _| {
                        z.schatten(l.0, l.1, l.2, l.3, r, form.schatten.0, form.schatten.1, form.schatten.2);
                        // (Glanz wie am Ende: hier zählt nur der Rest)
                        let m = Material { scharf: 0, ..m.im_mass(mass) };
                        flaeche_rechnen(z, l, Ecken::rund(r), &m, &k, (0, 0));
                    });
                    let (mut summe, mut weit) = (0i64, 0);
                    for (a, b) in neu.px.iter().zip(&soll.px) {
                        let d: i32 = anteile(*a).iter().zip(anteile(*b)).map(|(a, b)| (a - b).abs()).max().unwrap();
                        summe += i64::from(d);
                        weit = weit.max(d);
                    }
                    let mittel = summe as f64 / f64::from(l.2 * l.3);
                    // (ein Schritt von Rot oder Blau zählt hier 2)
                    assert!(mittel < 1.4 && weit <= 14, "{mass:?}, dunkel {}, {s}: im Mittel {mittel:.2}, höchstens {weit} von 63 daneben", farben.dunkel);
                    davor = Some((neu, form));
                }
            }
        }
    }
}
