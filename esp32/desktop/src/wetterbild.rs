//! Z128: Das grosse Wettersymbol der Wetter-App bewegt sich: Regen fällt,
//! Schnee rieselt, die Sonne dreht ihre Strahlen, Wolken und Nebel ziehen, es
//! blitzt. Nachts steht bei klarem Himmel der Mond mit Sternen da, auch in der
//! Kachel auf dem Desktop (dort ohne Bewegung).
//!
//! Ein Bild kostet nur die Fläche, in der sich etwas bewegt ([`Weiter`]), und
//! läuft nur, solange man es sieht ([`Klangbild::an`](crate::klangbild::Klangbild::an)). Ohne
//! „Animationen“ steht das gewohnte Symbol da, im Stil „KolibriOS“ das alte.

use crate::ui::{Hinten, Lage};
use crate::wetter::{Art, Farbsatz, art, z_symbol_mit};
use kern::grafik::{Zeichner, zu565};
use kern::mass::Mass;

const SONNE: (u32, u32) = (0xF6B73C, 0xFFCB57);

/// Zeichnen im 64er Raster des Symbols, auf Zehntel eines Gerätepunkts genau:
/// ganze Punkte ruckelten bei langsamen Bewegungen (in einem
/// [`Zeichner::geraet`]).
struct Blatt<'a, 'b> {
    z: &'a mut Zeichner<'b>,
    /// linke obere Ecke in Zehntelpunkten
    ecke: (i32, i32),
    /// Punkte je Schritt im Raster
    e: f32,
    /// Massstab des Displays
    mass: f32,
    f: &'a Farbsatz,
}

impl Blatt<'_, '_> {
    fn zehntel(&self, v: f32) -> i32 {
        (v * self.e * 10.0).round() as i32
    }
    fn strich(&mut self, a: (f32, f32), b: (f32, f32), dicke: f32, farbe: u32) {
        let p = |(px, py): (f32, f32)| (self.ecke.0 + self.zehntel(px), self.ecke.1 + self.zehntel(py));
        let (a, b, d) = (p(a), p(b), self.zehntel(dicke).max((12.0 * self.mass) as i32));
        self.z.strich(a, b, d, farbe);
    }
    fn kreis(&mut self, cx: f32, cy: f32, r: f32, farbe: u32) {
        self.strich((cx, cy), (cx, cy), 2.0 * r, farbe);
    }

    /// Strahlen der Sonne ab dem Winkel `dreh`, `lang` Punkte länger.
    fn strahlen(&mut self, (cx, cy, r): (f32, f32, f32), dreh: f32, lang: f32) {
        for i in 0..8 {
            let (s, c) = (dreh + i as f32 * core::f32::consts::FRAC_PI_4).sin_cos();
            let bei = |k: f32| (cx + c * k, cy + s * k);
            self.strich(bei(r + 5.0), bei(r + 10.0 + lang), 4.0, SONNE.0);
        }
    }

    fn sonne(&mut self, (cx, cy, r): (f32, f32, f32)) {
        self.kreis(cx, cy, r, SONNE.0);
        self.kreis(cx - 1.0, cy - 1.0, r - 2.0, SONNE.1);
    }

    /// Mondsichel: Scheibe um (`cx`, `cy`) ohne eine zweite, die um `weg`
    /// Radien verschoben ist.
    fn mond(&mut self, (cx, cy, r): (f32, f32, f32), weg: (f32, f32)) {
        let farbe = zu565(self.f.mond);
        let (x, y, m) = (self.ecke.0.div_euclid(10), self.ecke.1.div_euclid(10), self.e);
        let (cx, cy, r) = (cx * m, cy * m, r * m);
        let (bx, by, br) = (cx + r * weg.0, cy + r * weg.1, r * 0.86);
        let innen = |x: f32, y: f32, r: f32| (r + 0.5 - (x * x + y * y).sqrt()).clamp(0.0, 1.0);
        for py in (cy - r) as i32 - 1..=(cy + r) as i32 + 1 {
            for px in (cx - r) as i32 - 1..=(cx + r) as i32 + 1 {
                let (fx, fy) = (px as f32 + 0.5, py as f32 + 0.5);
                let a = innen(fx - cx, fy - cy, r) * (1.0 - innen(fx - bx, fy - by, br));
                if a > 0.02 {
                    self.z.mischen565_bei(x + px, y + py, farbe, (a * 32.0 + 0.5) as u32);
                }
            }
        }
    }

    /// Dieselbe Wolke wie im stehenden Symbol, um (`dx`, `dy`) verschoben.
    fn wolke(&mut self, dx: f32, dy: f32, trueb: bool) {
        let (unten, oben) = self.f.wolke(trueb);
        for (c, h) in [(unten, 2.0), (oben, 0.0)] {
            let y = dy + h;
            self.kreis(20.0 + dx, 34.0 + y, 10.0, c);
            self.kreis(33.0 + dx, 28.0 + y, 13.0, c);
            self.kreis(45.0 + dx, 35.0 + y, 9.0, c);
            self.strich((17.5 + dx, 38.5 + y), (47.5 + dx, 38.5 + y), 11.0, c);
        }
    }
}

/// Lauf von 0 bis 1 in `dauer` Sekunden, um `versatz` verschoben. (Die Zeit
/// ist genau genug für Tage: Als f32 ruckelte es nach ein paar Stunden.)
fn lauf(t: f64, dauer: f32, versatz: f32) -> f32 {
    ((t / f64::from(dauer)).fract() as f32 + versatz).rem_euclid(1.0)
}

/// Winkel nach `t` Sekunden bei `tempo` (Bogenmass je Sekunde).
fn winkel(t: f64, tempo: f32) -> f32 {
    lauf(t, core::f32::consts::TAU / tempo, 0.0) * core::f32::consts::TAU
}

/// Was von einem Symbol zu zeichnen ist.
#[derive(Clone, Copy, PartialEq)]
enum Teil {
    Alles,
    /// was stillsteht und hinter dem Bewegten liegt
    Hinten,
    /// was sich bewegt, und was davor liegt
    Vorn,
}

/// Wo sich etwas bewegt: links, oben, rechts, unten im 64er Raster.
fn bewegtes(art: Art, mond: bool) -> (f32, f32, f32, f32) {
    match art {
        Art::Klar if mond => (42.0, 12.0, 60.5, 38.0),
        // (die Strahlen reichen bis 26 um die Mitte, dazu ihre halbe Dicke)
        Art::Klar => (3.0, 3.0, 61.0, 61.0),
        Art::Wolkig => (6.0, 8.0, 58.0, 51.0),
        Art::Bedeckt => (5.5, 14.0, 58.5, 47.5),
        Art::Nebel => (4.0, 41.5, 62.0, 58.5),
        Art::Niesel | Art::Regen | Art::Gewitter | Art::Schnee => (8.0, 30.0, 52.0, 63.0),
    }
}

/// Das Symbol Bild für Bild weiterbewegen: Wo sich nichts bewegt, bleibt
/// stehen, was [`malen`] gezeichnet hat.
#[derive(Default)]
pub struct Weiter(Hinten);

impl Weiter {
    /// Das Fenster hat sich ganz neu gezeichnet.
    pub fn neu(&mut self) {
        self.0.weg();
    }
    /// Platz für [`Weiter::malen`] (vor `sys::malen` rufen).
    pub fn platz(&mut self, lage: (i32, i32, i32), code: u32, nacht: bool, mass: Mass) {
        self.0.platz(Self::flaeche(lage, art(code), nacht), mass);
    }
    /// Wo sich im Symbol etwas bewegt.
    fn flaeche(lage: (i32, i32, i32), art: Art, nacht: bool) -> Lage {
        let (x0, y0, x1, y1) = bewegtes(art, mond_da(art, nacht));
        let (von, bis) = (|v: f32| (v * lage.2 as f32 / 64.0).floor() as i32, |v: f32| (v * lage.2 as f32 / 64.0).ceil() as i32);
        (lage.0 + von(x0), lage.1 + von(y0), bis(x1) - von(x0), bis(y1) - von(y0))
    }
    /// Das Bild bei `t`, Grund `grund` (malt in eine Fläche); Lage und Code
    /// wie bei [`malen`].
    pub fn malen(&mut self, z: &mut Zeichner<'_>, lage: (i32, i32, i32), code: u32, nacht: bool, t: f64, grund: impl FnOnce(&mut Zeichner<'_>, Lage)) {
        let f = Farbsatz::jetzt();
        let art = art(code);
        let l = Self::flaeche(lage, art, nacht);
        self.0.setzen(z, |z| {
            grund(z, l);
            teil_malen(z, lage, art, nacht, t, f, Teil::Hinten);
        });
        z.nur(l, |z| teil_malen(z, lage, art, nacht, t, f, Teil::Vorn));
    }
}

/// Steht nachts der Mond da?
fn mond_da(art: Art, nacht: bool) -> bool {
    nacht && matches!(art, Art::Klar | Art::Wolkig)
}

/// Wettersymbol `g` gross mit der linken oberen Ecke (`x`, `y`). `t`:
/// Sekunden seit dem Anfang der Bewegung; `None` = es steht still.
pub fn malen(z: &mut Zeichner<'_>, lage: (i32, i32, i32), code: u32, nacht: bool, t: Option<f64>) {
    malen_mit(z, lage, code, nacht, t, Farbsatz::jetzt());
}

/// Dasselbe mit den Farben `f`.
pub(crate) fn malen_mit(z: &mut Zeichner<'_>, (x, y, g): (i32, i32, i32), code: u32, nacht: bool, t: Option<f64>, f: &Farbsatz) {
    let art = art(code);
    if kern::thema::oldschool() || t.is_none() && !mond_da(art, nacht) {
        return z_symbol_mit(z, (x, y, g), code, f);
    }
    teil_malen(z, (x, y, g), art, nacht, t.unwrap_or(0.0), f, Teil::Alles);
}

fn teil_malen(z: &mut Zeichner<'_>, (x, y, g): (i32, i32, i32), art: Art, nacht: bool, t: f64, f: &Farbsatz, teil: Teil) {
    z.geraet(|z, l| {
        let mass = l.mass.faktor();
        blatt_malen(Blatt { z, ecke: l.zehntel((x * 10, y * 10)), e: g as f32 * mass / 64.0, mass, f }, art, nacht, t, teil);
    });
}

fn blatt_malen(mut b: Blatt<'_, '_>, art: Art, nacht: bool, t: f64, teil: Teil) {
    let mond = mond_da(art, nacht);
    let (hinten, vorn) = (teil != Teil::Vorn, teil != Teil::Hinten);
    let f = b.f;
    let welle = |dauer: f32| (lauf(t, dauer, 0.0) * core::f32::consts::TAU).sin();
    let blau = f.nass;
    if hinten {
        match art {
            Art::Klar if mond => b.mond((30.0, 33.0, 18.0), (0.52, -0.34)),
            // die Wolke steht unten links davor: dort ist die Sichel offen
            Art::Wolkig if mond => b.mond((41.0, 21.0, 15.0), (-0.52, 0.3)),
            Art::Klar => b.sonne((32.0, 32.0, 14.0)),
            Art::Nebel => b.wolke(0.0, -8.0, false),
            _ => {}
        }
    }
    if !vorn {
        return;
    }
    match art {
        Art::Klar if mond => {
            // die Sterne funkeln, jeder für sich
            for (i, (sx, sy, r)) in [(49.0, 16.0, 2.7), (57.0, 32.0, 2.0), (45.0, 35.0, 1.8)].into_iter().enumerate() {
                let hell = 0.72 + 0.28 * (winkel(t, 1.9) + i as f32 * 2.1).cos();
                b.kreis(sx, sy, r * hell, f.mond);
            }
        }
        // (die Strahlen berühren die Scheibe nicht)
        Art::Klar => b.strahlen((32.0, 32.0, 14.0), winkel(t, 0.22), 1.0 - winkel(t, 1.4).cos()),
        Art::Wolkig => {
            if !mond {
                b.sonne((42.0, 21.0 - 0.8 * welle(9.0), 11.0));
            }
            b.wolke(2.5 * welle(7.0), 4.0, false);
        }
        Art::Bedeckt => {
            b.wolke(3.0 * welle(8.0), 0.0, false);
        }
        Art::Nebel => {
            for (i, (a, e)) in [(12.0, 52.0), (18.0, 56.0), (10.0, 46.0)].into_iter().enumerate() {
                let (dx, y) = (3.5 * (winkel(t, 0.9) + i as f32 * 2.0).sin(), 44.0 + i as f32 * 6.0);
                b.strich((a + dx, y), (e + dx, y), 3.0, f.nebel);
            }
        }
        Art::Niesel | Art::Regen | Art::Gewitter => {
            // Tropfen hinter der Wolke hervor; unten werden sie kürzer
            let (dauer, lang) = if art == Art::Niesel { (1.5, 4.0) } else { (0.85, 8.0) };
            let spalten: &[(f32, f32)] = if art == Art::Niesel { &[(25.0, 0.0), (41.0, 0.55), (33.0, 0.3)] } else { &[(19.0, 0.0), (32.0, 0.42), (45.0, 0.16), (25.0, 0.6), (38.0, 0.84)] };
            for &(px, versatz) in spalten {
                let oben = 34.0 + 27.0 * lauf(t, dauer, versatz);
                let unten = (oben + lang).min(61.0);
                let x_bei = |y: f32| px + 2.0 - (y - 38.0) / 3.0;
                b.strich((x_bei(oben), oben), (x_bei(unten), unten), 2.6, blau);
            }
            // zwei kurze Blitze, dann Pause
            let nah = art == Art::Gewitter && matches!((lauf(t, 3.2, 0.0) * 32.0) as i32, 0..2 | 4..11);
            b.wolke(0.0, -6.0, art != Art::Niesel);
            if nah {
                for (a, e) in [((35.0, 35.0), (28.0, 47.0)), ((28.0, 47.0), (37.0, 46.0)), ((37.0, 46.0), (30.0, 59.0))] {
                    b.strich(a, e, 4.0, SONNE.0);
                }
            }
        }
        Art::Schnee => {
            for (px, versatz) in [(19.0, 0.0), (32.0, 0.38), (45.0, 0.7), (26.0, 0.55), (39.0, 0.12)] {
                let l = lauf(t, 3.4, versatz);
                let (sx, sy) = (px + 2.2 * (l * core::f32::consts::TAU + px).sin(), 34.0 + 26.0 * l);
                // zuletzt schmelzen sie
                b.kreis(sx, sy, 2.4 * ((1.0 - l) * 6.0).min(1.0), blau);
            }
            b.wolke(0.0, -6.0, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kern::grafik::Puffer;

    /// Weiterbewegt sieht jedes Symbol genauso aus wie ganz neu gezeichnet:
    /// Nichts Bewegtes ragt aus seiner Fläche.
    #[test]
    fn weiter_wie_ganz_neu() {
        let grund = |z: &mut Zeichner<'_>, (x, y, w, h): Lage| (y..y + h).for_each(|j| z.fuellen565(x, j, w, 1, (j * 37) as u16));
        let lage = (9, 7, 84);
        for mass in [Mass::EINS, Mass::FUENF_VIERTEL, Mass::ZWEI] {
            for (code, nacht) in [(0, false), (2, false), (3, false), (45, false), (51, false), (61, false), (71, false), (95, false), (0, true), (2, true)] {
                let neu = |t: f64| {
                    let mut p = Puffer::im_mass(102, 100, 0, mass);
                    let mut z = Zeichner::neu(&mut p);
                    grund(&mut z, (0, 0, 102, 100));
                    malen(&mut z, lage, code, nacht, Some(t));
                    p
                };
                let (mut p, mut w) = (neu(0.0), Weiter::default());
                w.platz(lage, code, nacht, mass);
                for i in 0..160 {
                    let t = f64::from(i) * 0.217;
                    w.malen(&mut Zeichner::neu(&mut p), lage, code, nacht, t, grund);
                    let anders = p.px.iter().zip(&neu(t).px).filter(|(a, b)| a != b).count();
                    assert_eq!(anders, 0, "{code} {nacht} bei {t} s, {mass:?}");
                }
            }
        }
    }
}
