//! Was über einer Webseite liegt ([`Sicht::deckend`]), ohne in ihrem Bild zu
//! stehen: die Griffe der Bildlaufleisten und unten der runde Rand des
//! Fensters. Die Seite reicht so bis an den Rahmen. Ihr Bild bleibt rein: Es
//! lässt sich verschieben und in den Ring legen, ohne dass das Programm neu
//! zeichnet, was darunter stand.

use crate::fenster::{self, Fenster, RAHMEN, Skin, Umriss, Welt, schmutz_rand};
use crate::grafik::{Clip, Ecken, Puffer, Zeichner, mischen565, zu565};
use crate::rollflaeche::{GRIFF_DECKUNG, Sicht};

/// Eine untere Ecke des Rahmens, wie sie über der Seite liegt.
pub(crate) struct Ecke {
    /// Lage im Fenster (logisch, auf dem Raster von 4 Punkten)
    lage: (i32, i32),
    farbe: Puffer,
    /// so viel davon (von 32), je Punkt
    deckung: Vec<u8>,
}

/// Die Ecken eines Fensters.
#[derive(Default)]
pub(crate) struct Fensterecken {
    v: Vec<Ecke>,
    fuer: Option<Wofuer>,
}

/// Wovon ihr Bild abhängt.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Wofuer {
    fenster: (i32, i32, i32, i32),
    umriss: Umriss,
    aktiv: bool,
    aussehen: (u32, u8, bool),
    /// links, rechts: Reicht eine Seite dorthin?
    reicht: [bool; 2],
}

/// Radius, mit dem das Innere unten endet; 0 = eckig.
pub(crate) fn innenradius(f: &Fenster) -> i32 {
    (f.umriss_rahmen.ecken.max() - (RAHMEN - f.umriss_rahmen.luft)).max(0)
}

/// Um so viel runder wird das Bild des Fensters unter einer Ecke gezeichnet.
const RUNDER: i32 = 2;

impl Fensterecken {
    /// Gehören sie zu `f`? (Gleich nach dem Ändern der Grösse noch zur alten.)
    fn gelten(&self, f: &Fenster) -> bool {
        self.fuer.is_some_and(|e| (e.fenster.2, e.fenster.3) == (f.w, f.h))
    }
}

impl Ecke {
    fn neu(f: &Fenster, skin: &Skin, aktiv: bool, rechts: bool) -> Option<Ecke> {
        let (r, u) = (innenradius(f), f.umriss_rahmen);
        // (so weit, wie auch die rundere Ecke darunter reicht)
        let n = u.luft + u.ecken.max() + RUNDER;
        let (x0, x1) = if rechts { ((f.w - n) & !3, (f.w + 3) & !3) } else { (0, (n + 3) & !3) };
        let (y0, y1) = ((f.h - n) & !3, (f.h + 3) & !3);
        if r == 0 || y0 < skin.hoehe || x0 < 0 {
            return None;
        }
        let neu = || Puffer::im_mass((x1 - x0) as usize, (y1 - y0) as usize, 0, crate::mass::display());
        let (mut farbe, mut maske) = (neu(), neu());
        let mut z = Zeichner::neu(&mut farbe);
        (z.ox, z.oy) = (-x0, -y0);
        fenster::rahmen_teil(&mut z, f, aktiv, (x0, y0, x1 - x0, y1 - y0));
        // Was vom Fenster zu sehen ist, ohne das runde Innere
        let mut z = Zeichner::neu(&mut maske);
        (z.ox, z.oy) = (-x0, -y0);
        z.rund(u.luft, u.luft, f.w - 2 * u.luft, f.h - 2 * u.luft, u.ecken, 0xFFFFFF);
        z.rund(RAHMEN, skin.hoehe, f.w - 2 * RAHMEN, f.h - skin.hoehe - RAHMEN, Ecken { ol: 0, or: 0, ul: r, ur: r }, 0);
        let deckung = maske.px.iter().map(|p| ((p >> 5 & 63) * 32 / 63) as u8).collect();
        Some(Ecke { lage: (x0, y0), farbe, deckung })
    }

    /// Im Fenster.
    fn ort(&self) -> Clip {
        Clip { x0: self.lage.0, y0: self.lage.1, x1: self.lage.0 + self.farbe.w as i32, y1: self.lage.1 + self.farbe.h as i32 }
    }

    /// Das Fenster liegt in `z` bei (fx, fy).
    fn zeichnen(&self, z: &mut Zeichner<'_>, (fx, fy): (i32, i32)) {
        let (b, h) = (self.farbe.gw(), self.farbe.gh());
        z.geraet(|g, l| {
            let (x, y) = (l.x(fx) + l.mass.kante(self.lage.0), l.y(fy) + l.mass.kante(self.lage.1));
            let s = g.sichtbar(x, y, b as i32, h as i32);
            if s.leer() {
                return;
            }
            for zy in s.y0..s.y1 {
                let ab = (zy - g.oy - y) as usize * b + (s.x0 - g.ox - x) as usize;
                let n = (s.x1 - s.x0) as usize;
                let ziel = &mut g.p.px[zy as usize * g.p.w + s.x0 as usize..][..n];
                for ((p, &c), &a) in ziel.iter_mut().zip(&self.farbe.px[ab..]).zip(&self.deckung[ab..]) {
                    *p = match a {
                        0 => *p,
                        32 => c,
                        a => mischen565(*p, c, a.into()),
                    };
                }
            }
        });
    }
}

/// Die Griffe über der Seite, sie steht bei `oben` ((x, y): Punkt (0, 0) des
/// Arbeitsbereichs). Auf heller Seite dunkel, auf dunkler hell.
pub(crate) fn griffe_zeichnen(z: &mut Zeichner<'_>, sicht: &Sicht, (x, y): (i32, i32), oben: i32) {
    let Some(seite) = sicht.deckend else { return };
    let farbe = zu565(if crate::dunkel::helligkeit(seite.farbe) > 120 { 0x000000 } else { 0xFFFFFF });
    for (gx, gy, w, h) in sicht.griff(oben).into_iter().chain(seite.quer) {
        let r = if crate::thema::oldschool() { 0 } else { w.min(h) / 2 };
        z.rund_mit(x + gx, y + gy, w, h, Ecken::rund(r), ((GRIFF_DECKUNG + 4) / 8) as u32, &|_| farbe);
    }
}

impl Welt {
    /// Was über den Seiten des Fensters in Slot `s` liegt. `rollt`: Die Griffe
    /// zeichnet schon der Ring.
    pub(crate) fn aufsatz_zeichnen(&self, z: &mut Zeichner<'_>, s: usize, rollt: bool) {
        let Some(fz) = self.slots[s].as_ref() else { return };
        let Some(f) = fz.fenster.as_ref() else { return };
        for g in fz.sichten.iter().filter(|g| g.sicht.deckend.is_some() && !rollt) {
            let (ox, oy) = f.ursprung(&self.skin);
            griffe_zeichnen(z, &g.sicht, (f.x + ox, f.y + oy), g.oben);
        }
        if fz.ecken.gelten(f) {
            fz.ecken.v.iter().for_each(|e| e.zeichnen(z, (f.x, f.y)));
        }
    }

    /// Umriss `u`, mit dem das Bild des Fensters `f` in Slot `s` zu zeichnen
    /// ist: Wo der Rahmen als [`Ecke`] darüber kommt, hört es etwas früher auf.
    /// Aussen ist die Rundung weich, dort schiene sonst die Seite durch.
    pub(crate) fn umriss_darunter(&self, s: usize, f: &Fenster, mut u: Umriss) -> Umriss {
        if let Some(e) = self.slots[s].as_ref().map(|fz| &fz.ecken).filter(|e| !e.v.is_empty() && e.gelten(f)) {
            let [links, rechts] = e.fuer.map_or([false; 2], |e| e.reicht).map(|da| if da { RUNDER } else { 0 });
            (u.ecken.ul, u.ecken.ur) = (u.ecken.ul + links, u.ecken.ur + rechts);
        }
        u
    }

    /// Reicht eine Seite im Fenster in Slot `s` bis in die unteren Ecken, muss
    /// der Rahmen darüber. Zu rufen, wenn sich eines davon ändert.
    pub(crate) fn ecken_neu(&mut self, s: usize) {
        let (skin, aktiv) = (self.skin.clone(), self.aktiv() == Some(s));
        let Some(fz) = self.slots[s].as_mut() else { return };
        let Some(f) = fz.fenster.as_ref().filter(|f| skin.modern && matches!(f.stil, 3 | 4)) else { return fz.ecken = Fensterecken::default() };
        let (ox, oy) = f.ursprung(&skin);
        let (l, r, u) = (RAHMEN - ox, f.w - RAHMEN - ox, f.h - RAHMEN - oy);
        let reicht = |s: &Sicht, rechts: bool| s.deckend.is_some() && s.l.1 + s.l.3 >= u - 1 && if rechts { s.l.0 + s.l.2 >= r - 1 } else { s.l.0 <= l + 1 };
        let reicht = [false, true].map(|rechts| fz.sichten.iter().any(|g| reicht(&g.sicht, rechts)));
        let fuer = Wofuer { fenster: (f.x, f.y, f.w, f.h), umriss: f.umriss_rahmen, aktiv, aussehen: crate::rollflaeche::aussehen(), reicht };
        if fz.ecken.fuer == Some(fuer) {
            return;
        }
        let v: Vec<_> = [false, true].into_iter().filter(|&rechts| reicht[usize::from(rechts)]).filter_map(|rechts| Ecke::neu(f, &skin, aktiv, rechts)).collect();
        let (x, y) = (f.x, f.y);
        let orte: Vec<_> = v.iter().chain(&fz.ecken.v).map(|e| e.ort().verschoben(x, y)).collect();
        fz.ecken = Fensterecken { v, fuer: Some(fuer) };
        orte.into_iter().for_each(|c| self.markiere(schmutz_rand(c)));
    }

    /// Wo die Griffe über den Seiten des Fensters in Slot `s` gerade stehen,
    /// auf dem Bildschirm.
    pub(crate) fn griffe_auf_schirm(&self, s: usize) -> Vec<Clip> {
        let Some(fz) = self.slots[s].as_ref() else { return Vec::new() };
        let Some(f) = fz.fenster.as_ref() else { return Vec::new() };
        let (ox, oy) = f.ursprung(&self.skin);
        let seiten = fz.sichten.iter().filter_map(|g| Some((g.sicht.griff(g.oben), g.sicht.deckend?.quer)));
        let v = seiten.flat_map(|(a, b)| a.into_iter().chain(b)).map(|(x, y, w, h)| (f.x + ox + x, f.y + oy + y, w, h));
        v.map(|(x, y, w, h)| Clip { x0: x, y0: y, x1: x + w, y1: y + h }).collect()
    }

    /// `f` ändert eine Seite im Fenster in Slot `s`: Die Griffe ziehen nach.
    pub(crate) fn mit_griffen<R>(&mut self, s: usize, f: impl FnOnce(&mut Welt) -> R) -> R {
        let vorher = self.griffe_auf_schirm(s);
        let r = f(self);
        let nachher = self.griffe_auf_schirm(s);
        if vorher != nachher {
            vorher.into_iter().chain(nachher).for_each(|c| self.markiere(schmutz_rand(c)));
        }
        r
    }
}
