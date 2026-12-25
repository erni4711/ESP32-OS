//! ESP32-OS (Z86): Verkleinerte Bilder anderer Fenster im eigenen Fenster –
//! für die App-Übersicht. Nichts wird kopiert: gezeichnet wird direkt aus dem
//! Bild des anderen Fensters, gesperrt ist dabei nur dieses und das eigene.

use crate::fenster::Bild as Fensterbild;
use crate::grafik::{Puffer, Zeichner, eckendeckung, mischen565};

type Lage = (i32, i32, i32, i32);

/// Verkleinertes Fenster: Slot, Ziel im eigenen Fenster, Eckradius, Deckung
/// (0–32), gemittelt (schön, langsamer) statt einzelner Punkte.
#[derive(Clone, Copy, Debug)]
pub struct Bild {
    pub slot: usize,
    pub ziel: Lage,
    pub r: i32,
    pub deckung: u32,
    pub glatt: bool,
}

/// Zeichnet andere Fenster ([`malen`]).
pub struct Fenstermaler {
    /// Slot, Bild und Luft um den Umriss aller anderen Fenster
    bilder: Vec<(usize, Fensterbild, i32)>,
}

impl Fenstermaler {
    pub fn bild(&self, z: &mut Zeichner<'_>, b: Bild) {
        let Some((_, bild, luft)) = self.bilder.iter().find(|f| f.0 == b.slot) else { return };
        let q = bild.lock().unwrap_or_else(|e| e.into_inner());
        if !q.px.is_empty() {
            verkleinert(z, &q, *luft, b);
        }
    }
}

/// Zeichnen wie [`crate::sys::malen`], dazu die Bilder der anderen Fenster.
pub fn malen<R>(f: impl FnOnce(&mut Zeichner<'_>, &Fenstermaler) -> R) -> Option<R> {
    crate::pinsel::weg();
    crate::prozess::kern_abschnitt(|| {
        let (eigen, maler) = crate::sys::mit_eigenem(|w, s| {
            let schirm = w.w;
            let andere = w.slots.iter().enumerate().filter(|&(i, _)| i != s);
            let bilder = andere.filter_map(|(i, f)| f.as_ref()?.fenster.as_ref().map(|f| (i, f.buf.clone(), f.umriss(schirm).luft))).collect();
            Some((w.slots[s].as_ref()?.fenster.as_ref()?.buf.clone(), Fenstermaler { bilder }))
        })?;
        // (Welt frei; niemand sonst hält zwei Bilder zugleich)
        let r = f(&mut Zeichner::neu(&mut eigen.lock().unwrap_or_else(|e| e.into_inner())), &maler);
        crate::sys::mit_eigenem(|w, s| {
            w.markiere_fenster(s);
            w.rahmen_nachholen(s);
            // Wurde eines der anderen inzwischen aktiv, kam sein Rahmen nicht
            // an das gesperrte Bild; sein Programm zeichnet vielleicht nie
            (0..w.slots.len()).for_each(|i| w.rahmen_nachholen(i));
            Some(())
        });
        Some(r)
    })
}

/// Sichtbare Lage des Fensters in `slot` auf dem Bildschirm.
pub fn lage(slot: usize) -> Option<Lage> {
    crate::prozess::kern_abschnitt(|| {
        crate::fenster::mit_welt(|w| {
            let f = w.slots.get(slot)?.as_ref()?.fenster.as_ref()?;
            let l = f.umriss(w.w).luft;
            Some((f.x + l, f.y + l, f.w - 2 * l, f.h - 2 * l))
        })
    })
}

fn verkleinert(z: &mut Zeichner<'_>, q: &Puffer, luft: i32, b: Bild) {
    let (x, y, w, h) = b.ziel;
    let (qw, qh) = (q.w as i32 - 2 * luft, q.h as i32 - 2 * luft);
    let s = z.sichtbar(x, y, w, h);
    if s.leer() || qw < 1 || qh < 1 || b.deckung == 0 {
        return;
    }
    let (x0, y0) = (x + z.ox, y + z.oy);
    let r = b.r.min(w / 2).min(h / 2);
    // Schritt in der Quelle je Punkt (16.16) und Proben je Richtung
    let (sx, sy) = ((qw << 16) / w, (qh << 16) / h);
    let n = if b.glatt { ((sx + 0xFFFF) >> 16).clamp(1, 4) } else { 1 };
    let teiler = (n * n) as u32;
    for yy in s.y0..s.y1 {
        let v = yy - y0;
        let ziel = &mut z.p.px[yy as usize * z.p.w + s.x0 as usize..][..(s.x1 - s.x0) as usize];
        // Quellzeilen dieser Zeile
        let zeile = |j: i32| {
            let qy = ((v * sy + sy * (2 * j + 1) / (2 * n)) >> 16).clamp(0, qh - 1) + luft;
            &q.px[qy as usize * q.w + luft as usize..][..qw as usize]
        };
        let zeilen: [&[u16]; 4] = core::array::from_fn(|j| zeile((j as i32).min(n - 1)));
        let dy = v.min(h - 1 - v);
        for (i, p) in ziel.iter_mut().enumerate() {
            let u = s.x0 + i as i32 - x0;
            let farbe = if n == 1 {
                zeilen[0][((u * sx + sx / 2) >> 16).min(qw - 1) as usize]
            } else {
                let (mut rot, mut gruen, mut blau) = (0u32, 0u32, 0u32);
                for zeile in &zeilen[..n as usize] {
                    for k in 0..n {
                        let c = u32::from(zeile[((u * sx + sx * (2 * k + 1) / (2 * n)) >> 16).clamp(0, qw - 1) as usize]);
                        rot += c >> 11;
                        gruen += c >> 5 & 63;
                        blau += c & 31;
                    }
                }
                let m = |v: u32| (v + teiler / 2) / teiler;
                (m(rot) << 11 | m(gruen) << 5 | m(blau)) as u16
            };
            let dx = u.min(w - 1 - u);
            let a = if dx < r && dy < r { b.deckung * eckendeckung(dx, dy, r) / 32 } else { b.deckung };
            *p = if a >= 32 { farbe } else { mischen565(*p, farbe, a) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verkleinert_mittelt_und_schneidet() {
        // links rot, rechts blau, mit 2 Punkten Luft ringsum
        let mut q = Puffer::neu(44, 24, 0x00FF00);
        for (i, p) in q.px.iter_mut().enumerate() {
            let (x, y) = (i % 44, i / 44);
            if (2..42).contains(&x) && (2..22).contains(&y) {
                *p = if x < 22 { 0xF800 } else { 0x001F };
            }
        }
        for glatt in [false, true] {
            let mut p = Puffer::neu(30, 20, 0);
            let bild = Bild { slot: 0, ziel: (5, 5, 10, 5), r: 0, deckung: 32, glatt };
            verkleinert(&mut Zeichner::neu(&mut p), &q, 2, bild);
            let zeile: Vec<u16> = p.px[7 * 30..8 * 30].to_vec();
            assert_eq!(&zeile[4..16], &[0, 0xF800, 0xF800, 0xF800, 0xF800, 0xF800, 0x1F, 0x1F, 0x1F, 0x1F, 0x1F, 0], "glatt {glatt}");
            assert!(p.px[4 * 30..5 * 30].iter().all(|&c| c == 0) && p.px[10 * 30..11 * 30].iter().all(|&c| c == 0));
            // halb ausserhalb: kein Zugriff daneben
            verkleinert(&mut Zeichner::neu(&mut p), &q, 2, Bild { ziel: (-7, 14, 20, 12), r: 4, ..bild });
        }
    }
}
