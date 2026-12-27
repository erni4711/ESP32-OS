//! Der Rand einer Glasfläche, Punkt für Punkt gerechnet: so, wie ihn
//! [`rand`](super::rand) in einem Zug nachmacht. Massstab für die Tests.

use super::*;

const V: usize = 4;

impl Kulisse {
    /// Eine Bildschirmzeile ab `x`, `n` Punkte lang: weiche Farben der
    /// Viertelspalten, senkrecht schon gemittelt (mal 8).
    pub(super) fn zeile(&self, x: i32, y: i32, n: i32, aus: &mut Vec<[i32; 3]>) {
        let p = self.lauf(y - self.y, self.h);
        let (j, fy, voll) = ((p >> (self.stufe + 1)) as usize, p & (self.teile() - 1), self.teile());
        let j1 = (j + 1).min(self.h - 1);
        let ab = self.spalte(x);
        let bis = (self.spalte(x + n) + 1).min(self.w - 1);
        aus.clear();
        for i in ab..=bis {
            let (o, u) = (&self.weich[j * self.w + i], &self.weich[j1 * self.w + i]);
            aus.push(core::array::from_fn(|k| (i32::from(o[k]) * (voll - fy) + i32::from(u[k]) * fy) >> (self.stufe - 2)));
        }
    }

    fn spalte(&self, x: i32) -> usize {
        (self.lauf(x - self.x, self.w) >> (self.stufe + 1)) as usize
    }

    /// Farbe (mal 16) bei `x` aus [`Kulisse::zeile`] ab `x0`.
    #[inline]
    pub(super) fn in_zeile(&self, spalten: &[[i32; 3]], x0: i32, x: i32) -> [i32; 3] {
        let p = self.lauf(x - self.x, self.w);
        let i = (p >> (self.stufe + 1)) as usize - self.spalte(x0);
        let (f, voll) = (p & (self.teile() - 1), self.teile());
        let (a, b) = (&spalten[i], &spalten[(i + 1).min(spalten.len() - 1)]);
        core::array::from_fn(|k| (a[k] * (voll - f) + b[k] * f) >> self.stufe)
    }

    /// Fast scharfer Farbwert (Mittel aus 3 × 3), mal 16; `kanal` 0 = Rot.
    #[inline]
    fn fast_scharf(&self, x: i32, y: i32, kanal: usize) -> i32 {
        let (x, y) = (x - self.x, y - self.y);
        let (bw, bh) = (self.scharf.w as i32, self.scharf.h as i32);
        if self.stand != 0 {
            // das Bild des Desktops hat keine feine Schrift: ein Punkt genügt
            // (neun Zugriffe je Farbe machten den Rand teuer)
            let p = i32::from(self.scharf.px[y.clamp(0, bh - 1) as usize * self.scharf.w + x.clamp(0, bw - 1) as usize]);
            return match kanal {
                0 => ((p >> 11) * 527 + 23) >> 2,
                1 => ((p >> 5 & 63) * 259 + 33) >> 2,
                _ => ((p & 31) * 527 + 23) >> 2,
            };
        }
        let mut s = 0;
        for (dy, gy) in [(-1, 1), (0, 2), (1, 1)] {
            let z = (y + dy).clamp(0, bh - 1) as usize * self.scharf.w;
            for (dx, gx) in [(-1, 1), (0, 2), (1, 1)] {
                let p = i32::from(self.scharf.px[z + (x + dx).clamp(0, bw - 1) as usize]);
                s += gx * gy * match kanal {
                    0 => (p >> 11) * 527 + 23 >> 6,
                    1 => (p >> 5 & 63) * 259 + 33 >> 6,
                    _ => (p & 31) * 527 + 23 >> 6,
                };
            }
        }
        s
    }
}

impl Reihen<'_> {
    /// Farbe (mal 16, 0–4080) in den Einheiten der Gruppen.
    #[inline]
    pub(super) fn fein(f: [i32; 3]) -> [i32; 3] {
        [(f[0] * 509_896 + 32_768) >> 16, (f[1] * 518_120 + 32_768) >> 16, (f[2] * 127_474 + 32_768) >> 16]
    }

    /// Wie [`Reihen::zeile`], wenn die Tönung nur für diese Zeile gilt:
    /// `spalten` aus [`Kulisse::zeile`] ab dem Bildschirmpunkt `x0`.
    fn genau(&mut self, y: i32, von: i32, (spalten, x0): (&[[i32; 3]], i32), ton: impl Fn([i32; 3]) -> [i32; 3], ziel: &mut [u16]) {
        let s0 = self.k.spalte(x0);
        Self::knoten(&mut self.mitte, self.ab, self.gruppen, self.k, |i| Self::fein(ton(spalten[i.saturating_sub(s0).min(spalten.len() - 1)].map(|v| v * 2))));
        self.malen(y, von, ziel);
    }
}

/// Getönter Grund `s` (mal 16), wo nötig weiter zur Tönung hin
/// ([`Material::lesbar`]); am Rand, wo sie weniger deckt, auch davon weniger.
#[inline]
fn lesbar(s: [i32; 3], ton: &[i32; 3], m: &Material, deckung: i32) -> [i32; 3] {
    if m.lesbar == 0 {
        return s;
    }
    // Meist reicht es. Das zeigen schon ganze Zahlen: So hell wie das Mittel
    // der Kanäle ist eine Farbe mindestens, höchstens so hell wie ihr
    // hellster (genau gerechnet kostete jedes Fenster am Board 13 ms mehr).
    let g = m.lesbar * 16;
    let mittel = (s[0].min(4080) * 54 + s[1].min(4080) * 183 + s[2].min(4080) * 18) / 256;
    if if ton[1] > g { mittel >= g } else { s[0].max(s[1]).max(s[2]) <= g } {
        return s;
    }
    let (l, t, g) = (helle(&s), helle(ton), g as f32);
    // helles Glas (t > g) zu dunkel oder dunkles zu hell? Dann ist t != l
    if !(t > g && l < g || t < g && l > g) {
        return s;
    }
    let a = ((g - l) * 256.0 / (t - l)) as i32 * deckung.min(m.deckung) / m.deckung.max(1);
    // Weiss über Schwarz gäbe mattes Grau: ein Hauch Blau, gleich hell
    let blau = if t > g { KUEHL } else { [0; 3] };
    core::array::from_fn(|n| s[n] + (ton[n] + blau[n] - s[n]) * a / 256)
}

/// Untergrund `c` (mal 16), kräftiger, getönt und hell (dunkel) genug.
#[inline]
fn getoent_roh(c: [i32; 3], ton: &[i32; 3], m: &Material, deckung: i32) -> [i32; 3] {
    let grau = (c[0] * 77 + c[1] * 150 + c[2] * 29) / 256;
    let s = core::array::from_fn(|n| {
        let s = grau + (c[n] - grau) * m.saettigung / 256;
        s + (ton[n] - s) * deckung / 256
    });
    lesbar(s, ton, m, deckung)
}

/// Getönter Untergrund `c` (mal 16) mit Glanz, Ergebnis 0–255.
#[inline]
pub(super) fn getoent(c: [i32; 3], ton: &[i32; 3], m: &Material, deckung: i32, glanz: i32) -> [i32; 3] {
    getoent_roh(c, ton, m, deckung).map(|s| (s + (4080 - s) * glanz / 256) / 16)
}

/// Wie [`getoent`], Ergebnis mal 16 und im Bereich 0–4080.
#[inline]
pub(super) fn getoent16(c: [i32; 3], ton: &[i32; 3], m: &Material, deckung: i32, glanz: i32) -> [i32; 3] {
    getoent_roh(c, ton, m, deckung).map(|s| (s + (4080 - s) * glanz / 256).clamp(0, 4080))
}

/// Licht kommt von oben links; die Gegenseite schimmert schwächer. `n` zeigt
/// nach aussen.
fn licht_auf((nx, ny): (f32, f32)) -> f32 {
    let l = -(nx * 0.55 + ny * 0.835);
    hoch17((if l > 0.0 { l } else { -l * 0.72 }).min(1.0))
}

/// [`Randstufe`] für eine Richtung nach aussen, fertig in ganzen Zahlen: an
/// den geraden Kanten gilt sie für die ganze Reihe.
pub(super) struct Saumstufe {
    /// Versatz des gebrochenen Bilds je Farbe
    v: [(i32, i32); 3],
    klar: i32,
    ton: i32,
    schein: i32,
    linie: i32,
    kante: i32,
}

/// `n` = Richtung nach aussen, `licht` = Licht darauf.
fn saumstufe(m: &Material, s: &Randstufe, n: (f32, f32), licht: f32) -> Saumstufe {
    // je Farbe etwas anders gebrochen
    let v = [256 - m.farbig, 256, 256 + m.farbig].map(|f| {
        let l = s.versatz * f as f32 / 256.0;
        ((0.5 - n.0 * l).floor() as i32, (0.5 - n.1 * l).floor() as i32)
    });
    Saumstufe {
        v,
        klar: s.klar,
        ton: s.ton,
        schein: ((s.schein.0 + s.schein.1 * licht) * 256.0) as i32,
        linie: (s.linie * (1.0 - licht) * 256.0) as i32,
        kante: ((s.kante.0 + s.kante.1 * licht) * 256.0) as i32,
    }
}

/// Punkt im Saum: Tönung, dann Schein, dunkle Linie, Lichtkante. `c` =
/// Untergrund samt gebrochenem Bild (mal 16).
#[inline]
fn saumfarbe(m: &Material, s: &Saumstufe, ton: &[i32; 3], glanz: i32, c: [i32; 3]) -> [i32; 3] {
    getoent(c, ton, m, s.ton, glanz).map(|v| {
        let v = v + (255 - v) * s.schein / 256;
        let v = v - v * s.linie / 256;
        v + (255 - v) * s.kante / 256
    })
}

/// `c` = weicher Untergrund (mal 16), `p` = Bildschirmpunkt.
#[inline]
pub(super) fn saumpunkt(k: &Kulisse, m: &Material, s: &Saumstufe, ton: &[i32; 3], glanz: i32, mut c: [i32; 3], p: (i32, i32)) -> [i32; 3] {
    if s.klar > 0 {
        // gebrochenes Bild von weiter innen
        for (i, v) in s.v.iter().enumerate() {
            c[i] += (k.fast_scharf(p.0 + v.0, p.1 + v.1, i) - c[i]) * s.klar / 256;
        }
    }
    saumfarbe(m, s, ton, glanz, c)
}

/// Wie [`saumpunkt`] für eine Reihe an der oberen oder unteren Kante. Ohne
/// gebrochenes Bild sind Tönung, Schein, Linie und Lichtkante für die ganze
/// Reihe gleich und gerade Funktionen der Farbe: dann genügt es, sie an den
/// Viertelpunkten zu rechnen ([`Reihen::genau`]). Sonst: Das Mittel aus 3 × 3 Punkten wandert mit, je
/// Punkt und Farbe kommt nur eine Spalte dazu. `ziel` beginnt beim Bildschirmpunkt `p`.
#[allow(clippy::too_many_arguments)]
pub(super) fn saumzeile(ziel: &mut [u16], k: &Kulisse, m: &Material, s: &Saumstufe, ton: &[i32; 3], glanz: i32, spalten: &[[i32; 3]], x0: i32, p: (i32, i32)) {
    if s.klar <= 0 {
        let farbe = |c| {
            getoent16(c, ton, m, s.ton, glanz).map(|v| {
                let v = v + (4080 - v) * s.schein / 256;
                let v = v - v * s.linie / 256;
                (v + (4080 - v) * s.kante / 256).clamp(0, 4080)
            })
        };
        return Reihen::neu(k, p.0, ziel.len() as i32).genau(p.1, 0, (spalten, x0), farbe, ziel);
    }
    let (bw, bh) = (k.scharf.w as i32, k.scharf.h as i32);
    let n = ziel.len() as i32;
    let x = p.0 - k.x;
    // drei Zeilen je Farbe; ragt etwas über das Bild hinaus: Punkt für Punkt
    let innen = s.v.iter().all(|v| v.0 == 0 && (1..bh - 1).contains(&(p.1 + v.1 - k.y))) && x >= 1 && x + n < bw;
    if !innen {
        for (i, px) in ziel.iter_mut().enumerate() {
            let sx = p.0 + i as i32;
            let f = saumpunkt(k, m, s, ton, glanz, k.in_zeile(spalten, x0, sx), (sx, p.1));
            *px = raster565(f[0], f[1], f[2], sx, p.1);
        }
        return;
    }
    let zeilen: [[&[u16]; 3]; 3] = core::array::from_fn(|i| {
        core::array::from_fn(|r| {
            let y = (p.1 + s.v[i].1 - k.y + r as i32 - 1) as usize;
            &k.scharf.px[y * k.scharf.w + x as usize - 1..][..n as usize + 2]
        })
    });
    let kanal = |i: usize, q: u16| match i {
        0 => (i32::from(q >> 11) * 527 + 23) >> 6,
        1 => (i32::from(q >> 5 & 63) * 259 + 33) >> 6,
        _ => (i32::from(q & 31) * 527 + 23) >> 6,
    };
    let spalte = |i: usize, x: usize| kanal(i, zeilen[i][0][x]) + 2 * kanal(i, zeilen[i][1][x]) + kanal(i, zeilen[i][2][x]);
    let mut a: [i32; 3] = core::array::from_fn(|i| spalte(i, 0));
    let mut b: [i32; 3] = core::array::from_fn(|i| spalte(i, 1));
    for (u, px) in ziel.iter_mut().enumerate() {
        let sx = p.0 + u as i32;
        let mut c = k.in_zeile(spalten, x0, sx);
        for i in 0..3 {
            let neu = spalte(i, u + 2);
            c[i] += (a[i] + 2 * b[i] + neu - c[i]) * s.klar / 256;
            (a[i], b[i]) = (b[i], neu);
        }
        let f = saumfarbe(m, s, ton, glanz, c);
        *px = raster565(f[0], f[1], f[2], sx, p.1);
    }
}

/// Eine Fläche wie [`flaeche_rechnen`]. `nur_farbe`: Ecken nicht weich
/// mischen.
pub(super) fn flaeche_einzeln(z: &mut Zeichner<'_>, (x, y, w, h): (i32, i32, i32, i32), e: Ecken, m: &Material, k: &Kulisse, lage: (i32, i32), nur_farbe: bool) {
    let sicht = z.sichtbar(x, y, w, h);
    if sicht.leer() || w < 2 || h < 2 {
        return;
    }
    z.beruehrt = z.beruehrt.vereinigung(sicht);
    let ton = kanaele(m.ton).map(|t| t * 16);
    let (rand, saum) = saumbreite(m, (w, h), k.mass);
    let stufen = randstufen(m, rand, saum, k.mass);
    // gerade Kanten: links, rechts, oben, unten
    let gerade = [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)].map(|n| (n, licht_auf(n)));
    // Stufe im Abstand `d` von der geraden Kante `i`; weiter innen als der
    // Saum gilt die letzte (nur Untergrund)
    let stufe_bei = |i: usize, d: i32| saumstufe(m, &stufen[(d * 4 + 2).min(stufen.len() as i32 - 1) as usize], gerade[i].0, gerade[i].1);
    let seiten: [Vec<Saumstufe>; 2] = [0, 1].map(|i| (0..saum.max(e.max())).map(|d| stufe_bei(i, d)).collect());
    let (u0, u1) = (sicht.x0 - z.ox - x, sicht.x1 - z.ox - x);
    let mut spalten: Vec<[i32; 3]> = Vec::with_capacity(w as usize / V + 3);
    // das Innere
    let mut reihen: Option<Reihen> = None;
    let ton_innen = toenen(k, m, m.deckung, y + lage.1, h);
    let e_max = e.max();
    // Ein Punkt am Rand oder in einer Ecke: `c` = weicher Untergrund dort,
    // `ziel` = Index der Spalte 0 (bei einem Teilstück links vom Puffer)
    let rand = |z: &mut Zeichner<'_>, u: i32, v: i32, ziel: i32, c: [i32; 3], (sx0, sy): (i32, i32), glanz: i32| {
        let (dx, dy) = (u.min(w - 1 - u), v.min(h - 1 - v));
        let ecke = dx < e_max && dy < e_max;
        // Abstand zur Kante, Richtung nach aussen, Licht darauf
        let r = if !ecke {
            0
        } else {
            match (u < w / 2, v < h / 2) {
                (true, true) => e.ol,
                (false, true) => e.or,
                (false, false) => e.ur,
                (true, false) => e.ul,
            }
        };
        let mut deckung = 32;
        let ecke_hier;
        let s = if dx < r && dy < r {
            deckung = eckendeckung(dx, dy, r);
            if deckung == 0 {
                return;
            }
            let (ax, ay) = ((r - dx) as f32 - 0.5, (r - dy) as f32 - 0.5);
            let l = (ax * ax + ay * ay).sqrt().max(0.001);
            let n = (if u < w / 2 { -ax } else { ax } / l, if v < h / 2 { -ay } else { ay } / l);
            let abstand = (r as f32 - l).max(0.0);
            ecke_hier = saumstufe(m, &stufen[((abstand * 4.0) as usize).min(stufen.len() - 1)], n, licht_auf(n));
            &ecke_hier
        } else if dx < dy {
            match seiten[usize::from(u >= w / 2)].get(dx as usize) {
                Some(s) => s,
                None => {
                    ecke_hier = stufe_bei(usize::from(u >= w / 2), dx);
                    &ecke_hier
                }
            }
        } else {
            ecke_hier = stufe_bei(2 + usize::from(v >= h / 2), dy);
            &ecke_hier
        };
        let f = saumpunkt(k, m, s, &ton, glanz, c, (sx0 + u, sy));
        let p = raster565(f[0], f[1], f[2], sx0 + u, sy);
        let q = &mut z.p.px[(ziel + u) as usize];
        *q = if deckung >= 32 || nur_farbe { p } else { mischen565(*q, p, deckung) };
    };
    for v in sicht.y0 - z.oy - y..sicht.y1 - z.oy - y {
        let glanz = glanz_bei(m, v, h);
        let sy = y + v + lage.1;
        let sx0 = x + lage.0;
        let ziel = (y + v + z.oy) * z.p.w as i32 + x + z.ox;
        let mitte = v >= saum && v < h - saum;
        // innen: nur getönter Untergrund, am Stück
        let innen_ab = saum.max(if v.min(h - 1 - v) < e_max { e_max } else { 0 });
        let (m0, m1) = if mitte { (innen_ab.max(u0), (w - innen_ab).min(u1)) } else { (u1, u1) };
        if m1 > m0 {
            let a = (ziel + m0) as usize;
            let r = reihen.get_or_insert_with(|| Reihen::neu(k, sx0 + u0, u1 - u0));
            r.zeile_je(sy, m0 - u0, &ton_innen, &mut z.p.px[a..a + (m1 - m0) as usize]);
            // links und rechts davon einzeln
            for (a, b) in [(u0, m0), (m1, u1)].into_iter().filter(|(a, b)| b > a) {
                k.zeile(sx0 + a, sy, b - a, &mut spalten);
                for u in a..b {
                    let c = k.in_zeile(&spalten, sx0 + a, sx0 + u);
                    rand(z, u, v, ziel, c, (sx0, sy), glanz);
                }
            }
            continue;
        }
        k.zeile(sx0 + u0, sy, u1 - u0, &mut spalten);
        // oben und unten: die Reihe zwischen den Ecken am Stück
        let (m0, m1) = if mitte {
            (m0, m1)
        } else {
            let dy = v.min(h - 1 - v);
            let ab = dy.max(if dy < e_max { e_max } else { 0 });
            let (m0, m1) = (ab.max(u0), (w - ab).min(u1));
            if m1 > m0 {
                let a = (ziel + m0) as usize;
                let s = stufe_bei(2 + usize::from(v >= h / 2), dy);
                saumzeile(&mut z.p.px[a..a + (m1 - m0) as usize], k, m, &s, &ton, glanz, &spalten, sx0 + u0, (sx0 + m0, sy));
            }
            (m0, m1)
        };
        for u in (u0..m0.min(u1)).chain(m1.max(u0).max(m0.min(u1))..u1) {
            let c = k.in_zeile(&spalten, sx0 + u0, sx0 + u);
            rand(z, u, v, ziel, c, (sx0, sy), glanz);
        }
    }
}
