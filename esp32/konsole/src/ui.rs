//! Gemeinsame Oberfläche aller Spiele: FPS-Anzeige und Home-Taste (zurück
//! zum Konsolen-Menü). Koordinaten in Bildpunkten des 640×360-Bildes.

use pudding_core::gfx::{Canvas, MAX_H, MAX_W, hex, text_width};
use pudding_core::input::{Input, MAX_TOUCH};
use pudding_core::nativ;
use spatz::render::overlay::fmt;

/// Gezeichnete Home-Taste (x, y, Breite, Höhe).
pub const HOME_RECT: (i32, i32, i32, i32) = (8, 8, 44, 44);
/// Trefferfläche der Home-Taste (grosszügiger als die Zeichnung).
pub const HOME_TREFFER: (u16, u16) = (72, 72);

fn im_home(x: u16, y: u16) -> bool {
    x < HOME_TREFFER.0 && y < HOME_TREFFER.1
}

/// Ergebnis eines Bildes für die Home-Taste.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HomeErgebnis {
    /// Losgelassen über der Taste → zurück zur Konsole.
    pub ausgeloest: bool,
    /// Der Finger gehört der Home-Taste – nicht ans Spiel weitergeben.
    pub verbraucht: bool,
}

/// Home-Taste wie ein Knopf: löst beim Loslassen über der Taste aus, und nur,
/// wenn der Finger auf ihr aufgesetzt hat. Ein anderer darf dabei liegen.
#[derive(Clone, Copy, Debug, Default)]
pub struct HomeTaste {
    /// Platz des Fingers, der auf ihr aufgesetzt hat
    finger: Option<usize>,
    /// Plätze, auf denen zuletzt ein Finger lag
    lagen: [bool; MAX_TOUCH],
    drin: bool,
}

impl HomeTaste {
    pub fn update(&mut self, input: &Input) -> HomeErgebnis {
        let drauf = |k: usize| input.touch[k].is_some_and(|(x, y)| im_home(x, y));
        let neu = (0..MAX_TOUCH).find(|&k| !self.lagen[k] && drauf(k));
        self.lagen = input.touch.map(|t| t.is_some());
        let losgelassen = self.finger.is_some_and(|k| !self.lagen[k]);
        let ausgeloest = losgelassen && self.drin;
        if losgelassen {
            self.finger = None;
        }
        self.finger = self.finger.or(neu);
        self.drin = self.finger.is_some_and(drauf);
        HomeErgebnis { ausgeloest, verbraucht: self.finger.is_some() }
    }

    /// Wird gerade gedrückt (Finger auf der Taste).
    pub fn gedrueckt(&self) -> bool {
        self.drin
    }
}

/// Home-Taste zeichnen: runde Fläche mit Haus.
pub fn home_taste(c: &mut Canvas, gedrueckt: bool) {
    let (x, y, w, h) = HOME_RECT;
    let (cx, cy) = (x + w / 2, y + h / 2);
    let r = (w / 2) as f32;
    if gedrueckt {
        c.mix_disc(cx as f32, cy as f32, r, hex(0xFFFFFF), 14);
    } else {
        c.mix_disc(cx as f32, cy as f32, r, hex(0x101018), 20);
    }
    c.mix_ring(cx as f32, cy as f32, r, 1.5, hex(0xFFFFFF), 18);
    let weiss = hex(0xFFFFFF);
    // Dach, Haus, Tür
    let (x, y) = (cx as f32, cy as f32);
    c.mix_poly(&[(x, y - 12.5), (x + 11.0, y - 2.0), (x - 11.0, y - 2.0)], weiss, 32);
    c.tafel(cx - 8, cy - 4, 16, 13, 1.5, weiss, 32);
    c.fill_rect(cx - 2, cy + 2, 4, 7, if gedrueckt { hex(0x606070) } else { hex(0x202028) });
}

/// Linke Kante der FPS-Anzeige neben der Home-Taste.
pub const FPS_X: i32 = HOME_RECT.0 + HOME_RECT.2 + 8;

/// Lage eines 4:3-Bilds im 640×360-Raster der Anzeigen (x0, y0, x1, y1):
/// in Displaypunkten füllt die Szene `szene` die Höhe des Displays (auf
/// 800×480 mehr als das Raster), sonst das Rechteck `sonst`.
pub fn bild_im_raster(sonst: (i32, i32, i32, i32), szene: (usize, usize)) -> [f32; 4] {
    let Some(panel) = nativ::panel() else {
        let (x, y, w, h) = sonst;
        return [x, y, x + w, y + h].map(|v| v as f32);
    };
    let m = nativ::Masse::neu((MAX_W, MAX_H), szene, panel);
    let (a, b) = (m.aus_szene(0.0, 0.0), m.aus_szene(szene.0 as f32, szene.1 as f32));
    [a.0, a.1, b.0, b.1]
}

/// Feine Kanten links und rechts eines Bilds mit Balken.
pub fn bild_kanten(c: &mut Canvas, bild: [f32; 4], farbe: u16) {
    let [x0, y0, x1, y1] = bild.map(|v| v as i32);
    c.fill_rect(x0 - 2, y0, 2, y1 - y0, farbe);
    c.fill_rect(x1, y0, 2, y1 - y0, farbe);
}

/// FPS-Anzeige oben links ab `x`: grün ab 90 % des Ziels (volle Bildrate des
/// Displays bzw. des Spiels, Doom: 35), gelb ab 55 %, sonst rot.
pub fn fps_mit_ziel(c: &mut Canvas, fps: f32, ziel: f32, x: i32) {
    fps_einheit(c, fps, ziel, x, 1);
}

/// Wie [`fps_mit_ziel`] auf einer Zeichenfläche mit `einheit` Bildpunkten
/// je Koordinate (Pudding-Panik: 2) – gleiche Grösse und Lage in Bildpunkten.
pub fn fps_einheit(c: &mut Canvas, fps: f32, ziel: f32, x: i32, einheit: i32) {
    let e = einheit.max(1);
    let t = fmt::<16>(format_args!("{:.0} FPS", fps));
    let w = text_width(t.as_str(), 2 / e) + 12 / e;
    c.tafel(x / e, 14 / e, w, 24 / e, (12 / e) as f32, hex(0x101018), 18);
    let farbe = if fps >= ziel * 0.9 {
        hex(0x8CFF8C)
    } else if fps >= ziel * 0.55 {
        hex(0xFFE070)
    } else {
        hex(0xFF7070)
    };
    c.text((x + 6) / e, 19 / e, t.as_str(), farbe, 2 / e);
}

#[cfg(test)]
mod tests {
    use super::*;
    use pudding_core::input::Input;

    fn tipp(x: u16, y: u16) -> Input {
        Input::touch_at(x, y)
    }

    #[test]
    fn home_loest_beim_loslassen_aus_und_verbraucht_den_tipp() {
        let mut h = HomeTaste::default();
        let r = h.update(&tipp(30, 30));
        assert!(!r.ausgeloest && r.verbraucht, "beim Drücken: noch nicht, aber nicht ins Spiel");
        let r = h.update(&Input::default());
        assert!(r.ausgeloest, "beim Loslassen");
    }

    #[test]
    fn tipp_ausserhalb_geht_ins_spiel() {
        let mut h = HomeTaste::default();
        let r = h.update(&tipp(300, 200));
        assert!(!r.ausgeloest && !r.verbraucht);
        assert!(!h.update(&Input::default()).ausgeloest);
    }

    #[test]
    fn hineinwischen_loest_nicht_aus() {
        let mut h = HomeTaste::default();
        assert!(!h.update(&tipp(200, 150)).verbraucht);
        assert!(!h.update(&tipp(30, 30)).verbraucht, "Finger kam von aussen");
        assert!(!h.update(&Input::default()).ausgeloest);
    }

    /// Der andere Daumen liegt am Knüppel oder schaut sich um.
    #[test]
    fn geht_auch_mit_dem_zweiten_finger() {
        let mit = |a, b| Input { touch: [a, b], ..Input::default() };
        let daumen = Some((250, 200));
        let mut h = HomeTaste::default();
        assert!(!h.update(&mit(daumen, None)).verbraucht);
        assert!(h.update(&mit(daumen, Some((30, 30)))).verbraucht && h.gedrueckt());
        assert!(h.update(&mit(daumen, None)).ausgeloest, "der Daumen darf liegen bleiben");
        assert!(!h.update(&mit(daumen, None)).verbraucht && !h.update(&Input::default()).ausgeloest);
        // kommt der Daumen erst dazu, bricht das nichts ab
        h.update(&mit(Some((30, 30)), None));
        assert!(h.update(&mit(Some((30, 30)), daumen)).verbraucht);
        assert!(h.update(&mit(None, daumen)).ausgeloest);
    }

    #[test]
    fn herauswischen_bricht_ab() {
        let mut h = HomeTaste::default();
        assert!(h.update(&tipp(30, 30)).verbraucht);
        assert!(h.update(&tipp(250, 200)).verbraucht, "derselbe Finger bleibt verbraucht");
        assert!(!h.update(&Input::default()).ausgeloest, "ausserhalb losgelassen");
    }
}
