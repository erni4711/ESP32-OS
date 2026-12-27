//! Für Tests, die in jedem Massstab laufen: `TEST_MASS=8` (Waveshare) oder
//! `5` (Guition), sonst 1. Gerechnet und getippt wird in logischen Punkten,
//! ein Foto steht in Gerätepunkten – [`Foto`] rechnet dazwischen um.
#![allow(dead_code)]

use kern::mass::{self, Mass};
use std::path::Path;

/// Vor dem ersten Bild.
pub fn setzen() {
    mass::display_setzen(match std::env::var("TEST_MASS").as_deref() {
        Ok("8") => Mass::ZWEI,
        Ok("5") => Mass::FUENF_VIERTEL,
        _ => Mass::EINS,
    });
}

/// Kante des logischen Punkts `l` im Foto.
pub fn kante(l: i32) -> usize {
    mass::display().kante(l) as usize
}

pub struct Foto {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u32>,
}

impl Foto {
    pub fn jetzt() -> Foto {
        let (w, h, px) = kern::sys::foto();
        Foto { w, h, px }
    }

    /// Farbe am logischen Punkt (x, y).
    pub fn bei(&self, x: i32, y: i32) -> u32 {
        self.px[kante(y) * self.w + kante(x)]
    }

    /// Alle Gerätepunkte des logischen Rechtecks (x, y, Breite, Höhe).
    pub fn teil(&self, (x, y, b, h): (i32, i32, i32, i32)) -> Vec<u32> {
        (kante(y)..kante(y + h)).flat_map(|z| self.px[z * self.w + kante(x)..z * self.w + kante(x + b)].iter().copied()).collect()
    }

    /// Zu den Erwartungsbildern; die gibt es nur im Massstab 1.
    pub fn ablegen(&self, name: &str) {
        if mass::display().eins() {
            let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
            desktop::bild_schreiben(&dir.join(format!("{name}.png")), &spatz::image::encode_png(self.w, self.h, &self.px));
        }
    }
}
