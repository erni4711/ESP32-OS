//! Startbild. Ein Programm legt sein Fenster an (Funktion 0) und malt dann
//! noch eine Weile hinein, am Waveshare meist 60 bis 150 ms. Dauert es länger
//! ([`WARTEN_MS`]), erscheint sein leeres Fenster (Glas, Rahmen, Titel), und
//! der Inhalt blendet hinein, sobald er ganz da ist.
//!
//! Früher lohnt es sich nicht: Der Übergang des leeren Fensters braucht die
//! halbe Rechenzeit, und die fehlt dem Programm. Erschien es sofort, stand der
//! Inhalt von Minenfeld am Waveshare erst nach 439 statt 185 ms ganz da.
//!
//! Das Programm malt dabei ins eigene Bild. Zu sehen ist eine Kopie davon, wie
//! es leer war, an derselben Stelle wie sonst das alte Bild nach einem Tipp
//! ([`crate::abgang`]): Die Ausgabe wartet also nie auf das Programm, und
//! Schliessen, Ziehen oder Minimieren gehen wie dort. Die Kopie entsteht wenn
//! möglich schon, während der Finger auf dem Symbol liegt
//! ([`crate::vorrat`]), sonst in Funktion 0 (am Waveshare rund 15 ms).
//!
//! * Ist der Inhalt gleich fertig, kommt alles in einem Zug, sonst blendete es
//!   zweimal. Wie lang ein Programm beim letzten Mal brauchte, ist gemerkt.
//! * Nur Programmfenster, nur mit Animationen, nie im Stil „KolibriOS“; fehlt
//!   der Platz für die Kopie, wartet das Fenster wie ohne.
//! * Wohin ein Finger tippt, solange es leer ist, gilt für den Inhalt.

use crate::abgang::platz_fuer_bild;
use crate::fenster::{FadenZ, Welt};
use crate::grafik::Puffer;
use core::sync::atomic::{AtomicU8, AtomicU32, Ordering::Relaxed};

/// Kommt der Inhalt so bald (ms), wartet das leere Fenster auf ihn.
pub static WARTEN_MS: AtomicU32 = AtomicU32::new(160);

fn warten_ns() -> u64 {
    u64::from(WARTEN_MS.load(Relaxed)) * 1_000_000
}

/// So lange war es mindestens zu sehen, damit ein Tipp ihm galt: Der zweite
/// eines Doppeltipps auf das Symbol trifft sonst, was dort gleich steht.
const GESEHEN_NS: u64 = 200_000_000;
/// … und so lange gilt er.
const TIPP_NS: u64 = 1_000_000_000;

const KURZ: u8 = 1;
const LANG: u8 = 2;
/// Was die Programme zuletzt für ihren Inhalt brauchten, nach ihrem Namen
/// (teilen sich zwei einen Platz, schadet das nicht).
static ZULETZT: [AtomicU8; 64] = [const { AtomicU8::new(0) }; 64];

/// So viele leere Fenster erschienen vor ihrem Inhalt (Messung).
pub static GEZEIGT: AtomicU32 = AtomicU32::new(0);

fn zuletzt(name: &str) -> &'static AtomicU8 {
    let h = name.bytes().fold(0u32, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193));
    &ZULETZT[(h >> 13) as usize % ZULETZT.len()]
}

/// So lange (ms) braucht jedes Programm mindestens für sein erstes Bild
/// (Tests: Am PC ist jedes gleich fertig).
#[cfg(not(target_os = "espidf"))]
pub static TEST_LANGSAM: AtomicU32 = AtomicU32::new(0);

#[cfg(not(target_os = "espidf"))]
pub(crate) fn langsam() {
    let ms = TEST_LANGSAM.load(Relaxed);
    if ms > 0 && crate::sys::mit_eigenem(|w, s| w.slots[s].as_ref()?.grund_seit).is_some() {
        std::thread::sleep(core::time::Duration::from_millis(ms.into()));
    }
}

/// Das nächste Stück der Kopie `leer` des fertigen Bilds `p` (am Waveshare
/// rund 3 ms). false: Sie ist fertig, oder es fehlt der Platz.
pub(crate) fn kopieren(leer: &mut Option<Puffer>, p: &Puffer) -> bool {
    const STUECK: usize = 128 * 1024;
    if leer.is_none() && platz_fuer_bild(2 * p.px.len()) {
        *leer = crate::alloc::platz_auf_zeit(p.px.len()).map(|px| Puffer { px, ..*p });
    }
    let Some(l) = leer else { return false };
    let ab = l.px.len();
    let bis = (ab + STUECK).min(p.px.len());
    crate::kopierer::anhaengen(&mut l.px, &p.px[ab..bis]);
    bis < p.px.len()
}

/// Die ganze Kopie des leeren Fensters `p`. `leer`: was davon unter dem Finger
/// schon entstand, bis auf die ersten `kopf` Zeilen (da fehlte noch der
/// Titel).
pub(crate) fn kopie(leer: Option<Puffer>, p: &Puffer, kopf: i32) -> Option<Puffer> {
    let mut leer = leer.filter(|l| (l.w, l.h, l.mass) == (p.w, p.h, p.mass));
    if let Some(l) = &mut leer {
        let n = (p.mass.kante(kopf) as usize * p.gw()).min(l.px.len());
        l.px[..n].copy_from_slice(&p.px[..n]);
    }
    while kopieren(&mut leer, p) {}
    leer
}

impl Welt {
    /// Das Fenster in Slot `s` ist neu, und sein Grund entsteht gleich. Soll
    /// es davon eine Kopie geben? None: Es braucht keine.
    #[cfg_attr(target_os = "espidf", optimize(size))]
    pub(crate) fn startbild_kommt(&mut self, s: usize) -> Option<bool> {
        let wartet = self.einblenden_wartet(s);
        let fz = self.slots[s].as_mut().filter(|f| wartet && f.neuzeichnen_seit.is_some() && !f.rueckfrage)?;
        // (Bit 2: Den Grund füllt das Programm selbst)
        fz.fenster.as_ref().filter(|f| matches!(f.stil, 3 | 4) && f.flags & 4 == 0 && f.h >= 26 && f.ebene == 0 && !f.zugehoerig)?;
        fz.grund_seit = Some(crate::zeit::nanos());
        Some(zuletzt(&fz.name).load(Relaxed) != KURZ)
    }

    /// Der Grund steht, das Programm malt jetzt den Inhalt; `leer` = Kopie.
    #[cfg_attr(target_os = "espidf", optimize(size))]
    pub(crate) fn startbild_setzen(&mut self, s: usize, leer: Option<Puffer>) {
        let jetzt = crate::zeit::nanos();
        let wartet = self.einblenden_wartet(s);
        let Some(fz) = self.slots[s].as_mut().filter(|f| f.grund_seit.is_some()) else { return };
        fz.grund_seit = Some(jetzt);
        let warten = if zuletzt(&fz.name).load(Relaxed) == LANG { 0 } else { warten_ns() };
        if let Some(leer) = leer.filter(|_| wartet) {
            self.abgang_leer(s, leer, jetzt, jetzt + warten);
        }
    }

    /// Der Inhalt ist fertig (12.2). Ist das leere Fenster noch nicht zu
    /// sehen, erscheint es gleich mit ihm.
    #[cfg_attr(target_os = "espidf", optimize(size))]
    pub(crate) fn startbild_erledigt(&mut self, s: usize) {
        let jetzt = crate::zeit::nanos();
        let Some(seit) = self.slots[s].as_mut().and_then(|f| f.grund_seit.take()) else { return };
        let allein = self.einblenden_wartet(s);
        if allein {
            // (zu markieren ist nichts: Es war noch nicht zu sehen)
            self.abgaenge.retain(|a| a.ueber != Some(s));
        }
        let Some(fz) = self.slots[s].as_mut() else { return };
        // (während das leere Fenster erscheint, malt es halb so schnell)
        let grenze = if allein { warten_ns() } else { 2 * warten_ns() };
        zuletzt(&fz.name).store(if jetzt.saturating_sub(seit) > grenze { LANG } else { KURZ }, Relaxed);
        let tipp = fz.tipp_offen.take().filter(|t| jetzt.saturating_sub(t.1) < TIPP_NS);
        let Some(((x, y), wann)) = tipp else { return };
        let Some(f) = self.slots[s].as_ref().and_then(|f| f.fenster.as_ref()) else { return };
        if let Some(k) = self.knopf_an(s, f, x - f.x, y - f.y).filter(|k| !k.system)
            && let Some(fz) = self.slots[s].as_mut()
        {
            fz.knopf_melden(k.id << 8);
            fz.knopf_um = Some(wann);
        }
    }

    /// Ist vom Inhalt des Fensters `fz` in Slot `s` noch nichts zu sehen, weil
    /// sein Programm ihn zum ersten Mal malt?
    pub(crate) fn noch_leer(&self, s: usize, fz: &FadenZ) -> bool {
        fz.grund_seit.is_some() && self.noch_unsichtbar(s)
    }

    /// Tipp auf den Bildschirmpunkt `p` im Fenster in Slot `s`, an dem kein
    /// Knopf zu sehen war.
    pub(crate) fn leer_getippt(&mut self, s: usize, p: (i32, i32), jetzt: u64) {
        let gesehen = self.leeres_bild(s).is_some_and(|l| jetzt.saturating_sub(l.1) >= GESEHEN_NS);
        if let Some(fz) = self.slots[s].as_mut().filter(|_| gesehen) {
            fz.tipp_offen = Some((p, jetzt));
        }
    }

    /// Steht irgendwo ein leeres Fenster (Tests)?
    pub fn startbild_steht(&self) -> bool {
        (0..self.slots.len()).any(|s| self.leeres_bild(s).is_some())
    }
}
