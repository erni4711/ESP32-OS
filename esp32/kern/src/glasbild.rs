//! Das Glas der Fenster als fertiges Bild, einmal für den ganzen Bildschirm.
//!
//! Wie es aussieht, hängt nur von der Stelle auf dem Bildschirm ab: Ein Bild
//! genügt allen Fenstern. Vorher rechnete es jede Rollfläche selbst aus, wenn
//! der Finger schon aufsetzte (Waveshare: 100 bis 240 ms, in denen das Programm
//! nichts anderes tat), und wo beim Ziehen und Blättern noch kein Inhalt stand,
//! entstand es in jedem Bild neu – je grösser die Lücke, desto langsamer.
//!
//! Die Taskleiste rechnet es in Ruhe, Streifen für Streifen ([`weiter`]). Es
//! liegt im Pool der Programme und macht als Erstes Platz, wenn etwas anderes
//! ihn braucht ([`crate::glas::speicher_schaffen`]). Ohne es geht alles wie
//! vorher.

use crate::alloc::Platz;
use crate::glas::{Fensterglas, Kulisse, Material};
use crate::grafik::{Clip, Zeichner};
use crate::kopierer::Block;
use crate::prozess::kern_abschnitt;
use crate::rollflaeche::Feld;
use std::sync::{Arc, Mutex};

/// So viel (Byte, am Stück) bleibt im Pool daneben frei: Dort starten noch
/// Programme, und Übergänge brauchen ein zweites Bild ihres Fensters.
const REST: usize = 4 * 1024 * 1024;
/// Reihen auf einmal (am Waveshare gut eine halbe ms).
const STREIFEN: usize = 16;

struct Glasbild {
    glas: Fensterglas,
    feld: Arc<Feld>,
    /// so viele Reihen stehen schon da
    reihen: usize,
}

static BILD: Mutex<Option<Glasbild>> = Mutex::new(None);

impl Glasbild {
    /// Noch ist nichts gerechnet. None: Die Fenster haben kein Glas, oder es
    /// fehlt der Platz.
    fn neu() -> Option<Glasbild> {
        let glas = Fensterglas::jetzt()?;
        let m = crate::mass::display();
        let (b, h) = crate::fenster::mit_welt(|w| (m.kante(w.w) as usize, m.kante(w.h) as usize));
        let n = Feld::bytes(b, h) / 2;
        let px = if crate::bereichspool::angelegt() { Platz::im_pool(n, REST) } else { Platz::im_system(n) }?;
        Some(Glasbild { glas, feld: Arc::new(Feld::neu(px, b, h, 0)), reihen: 0 })
    }

    fn fertig(&self) -> bool {
        self.reihen == self.feld.masse().1
    }

    fn gilt(&self) -> bool {
        Fensterglas::jetzt().is_some_and(|g| g == self.glas)
    }

    fn rechnen(&mut self) {
        let (b, h) = self.feld.masse();
        let bis = (self.reihen + STREIFEN).min(h);
        let mut glas = self.glas.reihen(0, b);
        for y in self.reihen..bis {
            // SAFETY: Bis es fertig ist, kennt das Feld nur dieser Faden
            // ([`weiter`]); vor dem Lesen ist jeder Punkt geschrieben.
            let ziel = unsafe {
                let p = self.feld.reihe(y);
                p.write_bytes(0, b);
                core::slice::from_raw_parts_mut(p, b)
            };
            glas.zeile(y as i32, 0, ziel);
        }
        self.reihen = bis;
    }
}

fn sperre() -> std::sync::MutexGuard<'static, Option<Glasbild>> {
    BILD.lock().unwrap_or_else(|e| e.into_inner())
}

/// Gerade ist nichts zu tun: das nächste Stück rechnen. false: Es ist fertig,
/// oder es geht im Augenblick nicht.
pub fn weiter() -> bool {
    kern_abschnitt(|| {
        let mut g = sperre();
        if g.as_ref().is_some_and(|b| b.fertig() && b.gilt()) {
            return false;
        }
        // (ohne die Sperre: Auf sie wartet auch die Anzeige)
        let da = g.take();
        drop(g);
        let Some(mut b) = da.filter(Glasbild::gilt).or_else(Glasbild::neu) else { return false };
        b.rechnen();
        let mehr = !b.fertig();
        // (wechselte inzwischen der Hintergrund, wirft es der nächste Aufruf
        // weg)
        *sperre() = Some(b);
        mehr
    })
}

/// Das fertige Bild, wenn es genau dieses Glas zeigt.
pub(crate) fn fuer(glas: &Fensterglas) -> Option<Arc<Feld>> {
    sperre().as_ref().filter(|b| b.fertig() && b.glas == *glas).map(|b| b.feld.clone())
}

/// Das Glas aus `m` über `k` im Ausschnitt `s` des Zeichners `z` holen, der
/// Punkt (0, 0) der Fläche liegt bei `lage` auf dem Schirm (Gerätepunkte).
/// Liefert, wie viele Reihen ab der obersten jetzt dastehen: Sie zu rechnen
/// dauert am Waveshare dreimal so lange.
pub(crate) fn hinein(z: &mut Zeichner<'_>, s: Clip, m: &Material, k: &Kulisse, lage: (i32, i32)) -> usize {
    let (w, h) = ((s.x1 - s.x0) as usize, (s.y1 - s.y0) as usize);
    if !crate::kopierer::lohnt(w * h) || s.y1 as usize * z.p.w > z.p.px.len() {
        return 0;
    }
    let (Ok(x), Ok(y)) = (usize::try_from(s.x0 - z.ox + lage.0), usize::try_from(s.y0 - z.oy + lage.1)) else { return 0 };
    kern_abschnitt(|| {
        let da = sperre().as_ref().filter(|b| b.fertig() && b.glas.zeigt(k, m)).map(|b| b.feld.clone());
        let Some(feld) = da.filter(|f| x + w <= f.masse().0 && y + h <= f.masse().1) else { return 0 };
        let b = Block { q: feld.reihe(0), qb: feld.schritt(), von: (x, y), z: z.p.px.as_mut_ptr(), zb: z.p.w, nach: (s.x0 as usize, s.y0 as usize), masse: (w, h) };
        // SAFETY: Beides liegt in seinem Bild (oben geprüft). Am fertigen Glas
        // schreibt niemand mehr, und das Ziel gehört dem Zeichner.
        unsafe { crate::kopierer::kopieren(&b, z.p.px.len()) }
    })
}

/// Speicher wird gebraucht, oder der Hintergrund wechselt; true, wenn etwas da
/// war.
pub(crate) fn weg() -> bool {
    kern_abschnitt(|| sperre().take().is_some())
}

/// Liegt es fertig bereit (Tests, Messung)?
pub fn bereit() -> bool {
    kern_abschnitt(|| sperre().as_ref().is_some_and(|b| b.fertig() && b.gilt()))
}
