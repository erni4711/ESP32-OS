//! Z128: Das grosse Wettersymbol der Wetter-App bewegt sich: Regen fällt,
//! Schnee rieselt, die Sonne dreht ihre Strahlen, Wolken und Nebel ziehen, es
//! blitzt. Nachts steht bei klarem Himmel der Mond mit Sternen da, auch in der
//! Kachel auf dem Desktop (dort ohne Bewegung).
//!
//! Ein Bild kostet nur die Fläche des Symbols und läuft nur, solange man es
//! sieht ([`Klangbild::an`](crate::klangbild::Klangbild::an)). Ohne
//! „Animationen“ steht das gewohnte Symbol da, im Stil „KolibriOS“ das alte.

use crate::wetter::{Art, Farbsatz, art, z_symbol_mit};
use kern::grafik::{Zeichner, zu565};

const SONNE: (u32, u32) = (0xF6B73C, 0xFFCB57);

/// Zeichnen im 64er Raster des Symbols, auf Zehntelpunkte genau: ganze Punkte
/// ruckelten bei langsamen Bewegungen.
struct Blatt<'a, 'b> {
    z: &'a mut Zeichner<'b>,
    x: i32,
    y: i32,
    g: i32,
    f: &'a Farbsatz,
}

impl Blatt<'_, '_> {
    fn zehntel(&self, v: f32) -> i32 {
        (v * self.g as f32 * 10.0 / 64.0).round() as i32
    }
    fn strich(&mut self, a: (f32, f32), b: (f32, f32), dicke: f32, farbe: u32) {
        let p = |(px, py): (f32, f32)| (self.x * 10 + self.zehntel(px), self.y * 10 + self.zehntel(py));
        let (a, b, d) = (p(a), p(b), self.zehntel(dicke).max(12));
        self.z.strich(a, b, d, farbe);
    }
    fn kreis(&mut self, cx: f32, cy: f32, r: f32, farbe: u32) {
        self.strich((cx, cy), (cx, cy), 2.0 * r, farbe);
    }

    /// Sonne; Strahlen ab dem Winkel `dreh`, `lang` Punkte länger.
    fn sonne(&mut self, (cx, cy, r): (f32, f32, f32), strahlen: Option<(f32, f32)>) {
        if let Some((dreh, lang)) = strahlen {
            for i in 0..8 {
                let (s, c) = (dreh + i as f32 * core::f32::consts::FRAC_PI_4).sin_cos();
                let bei = |k: f32| (cx + c * k, cy + s * k);
                self.strich(bei(r + 5.0), bei(r + 10.0 + lang), 4.0, SONNE.0);
            }
        }
        self.kreis(cx, cy, r, SONNE.0);
        self.kreis(cx - 1.0, cy - 1.0, r - 2.0, SONNE.1);
    }

    /// Mondsichel: Scheibe um (`cx`, `cy`) ohne eine zweite, die um `weg`
    /// Radien verschoben ist.
    fn mond(&mut self, (cx, cy, r): (f32, f32, f32), weg: (f32, f32)) {
        let m = self.g as f32 / 64.0;
        let (cx, cy, r) = (cx * m, cy * m, r * m);
        let (bx, by, br) = (cx + r * weg.0, cy + r * weg.1, r * 0.86);
        let farbe = zu565(self.f.mond);
        let innen = |x: f32, y: f32, r: f32| (r + 0.5 - (x * x + y * y).sqrt()).clamp(0.0, 1.0);
        for py in (cy - r) as i32 - 1..=(cy + r) as i32 + 1 {
            for px in (cx - r) as i32 - 1..=(cx + r) as i32 + 1 {
                let (fx, fy) = (px as f32 + 0.5, py as f32 + 0.5);
                let a = innen(fx - cx, fy - cy, r) * (1.0 - innen(fx - bx, fy - by, br));
                if a > 0.02 {
                    self.z.mischen565_bei(self.x + px, self.y + py, farbe, (a * 32.0 + 0.5) as u32);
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

/// Lauf von 0 bis 1 in `dauer` Sekunden, um `versatz` verschoben.
fn lauf(t: f32, dauer: f32, versatz: f32) -> f32 {
    (t / dauer + versatz).rem_euclid(1.0)
}

/// Wettersymbol `g` gross mit der linken oberen Ecke (`x`, `y`). `t`:
/// Sekunden seit dem Anfang der Bewegung; `None` = es steht still.
pub fn malen(z: &mut Zeichner<'_>, lage: (i32, i32, i32), code: u32, nacht: bool, t: Option<f32>) {
    malen_mit(z, lage, code, nacht, t, Farbsatz::jetzt());
}

/// Dasselbe mit den Farben `f`.
pub(crate) fn malen_mit(z: &mut Zeichner<'_>, (x, y, g): (i32, i32, i32), code: u32, nacht: bool, t: Option<f32>, f: &Farbsatz) {
    let art = art(code);
    let mond = nacht && matches!(art, Art::Klar | Art::Wolkig);
    if kern::thema::oldschool() || t.is_none() && !mond {
        return z_symbol_mit(z, (x, y, g), code, f);
    }
    let t = t.unwrap_or(0.0);
    let mut b = Blatt { z, x, y, g, f };
    let welle = |dauer: f32| (t * core::f32::consts::TAU / dauer).sin();
    let blau = f.nass;
    match art {
        Art::Klar if mond => {
            b.mond((30.0, 33.0, 18.0), (0.52, -0.34));
            // die Sterne funkeln, jeder für sich
            for (i, (sx, sy, r)) in [(49.0, 16.0, 2.7), (57.0, 32.0, 2.0), (45.0, 35.0, 1.8)].into_iter().enumerate() {
                let hell = 0.72 + 0.28 * (t * 1.9 + i as f32 * 2.1).cos();
                b.kreis(sx, sy, r * hell, f.mond);
            }
        }
        Art::Klar => b.sonne((32.0, 32.0, 14.0), Some((t * 0.22, 1.0 - (t * 1.4).cos()))),
        Art::Wolkig => {
            if mond {
                // die Wolke steht unten links davor: dort ist die Sichel offen
                b.mond((41.0, 21.0, 15.0), (-0.52, 0.3));
            } else {
                b.sonne((42.0, 21.0 - 0.8 * welle(9.0), 11.0), None);
            }
            b.wolke(2.5 * welle(7.0), 4.0, false);
        }
        Art::Bedeckt => {
            b.wolke(3.0 * welle(8.0), 0.0, false);
        }
        Art::Nebel => {
            b.wolke(0.0, -8.0, false);
            for (i, (a, e)) in [(12.0, 52.0), (18.0, 56.0), (10.0, 46.0)].into_iter().enumerate() {
                let (dx, y) = (3.5 * (t * 0.9 + i as f32 * 2.0).sin(), 44.0 + i as f32 * 6.0);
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
