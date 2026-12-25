//! M4/M6: Pool für die Speicherbereiche der Programme. Dauertest M4: Die
//! Bereiche kamen einzeln aus dem PSRAM-Heap des Systems und lagen zwischen
//! dessen Belegungen (Fenster, Abrufe, Bilder) – nach einer Stunde war der
//! grösste freie Block 6 MB, obwohl 10 MB frei waren, und der Browser (10 MB)
//! bzw. der PDF-Betrachter (8 MB) starteten nicht mehr. Der Pool ist ein
//! Block, beim ersten Programmstart einmal reserviert; darin liegen nur
//! Programmbereiche. Kleine Bereiche (< `GRENZE_KLEIN`) kommen vom oberen
//! Ende, grosse vom unteren – so zerstückeln die immer laufenden kleinen
//! Dienste (Taskleiste, Tastatur, Menü) den Platz der grossen nicht. Freie
//! Stücke werden beim Zurückgeben mit den Nachbarn verschmolzen.
//!
//! Z119: Auch grosse Blöcke des Systems (Fensterbilder, Glas) kommen von
//! hier, sobald sein eigener Heap zerstückelt oder knapp ist
//! ([`gross_holen`]). Dauerlauf 23.12.: 2,6 MB frei, grösster Block 488 KB –
//! kein Programm startete mehr, während im Pool 14 MB leer standen.
//!
//! Reine Buchhaltung über Adressen (kein Zugriff auf den Speicher selbst):
//! am PC prüfbar.

use core::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};

/// Bereiche darunter gelten als klein (vom oberen Ende).
pub const GRENZE_KLEIN: usize = 2 * 1024 * 1024;
/// Ausrichtung der Bereiche.
pub const AUSRICHTUNG: usize = 64;

/// Reservierung nach dem Speicherbedarf der aktivierten Programme begrenzen.
pub fn reservierung(block: usize, reserve: usize, browser_an: bool) -> usize {
    let groesse = block.saturating_sub(reserve) / 1024 * 1024;
    if browser_an { groesse } else { groesse.min(12 * 1024 * 1024) }
}

pub struct Pool {
    anfang: usize,
    ende: usize,
    /// freie Stücke (Anfang, Länge), nach Adresse sortiert, nie benachbart
    frei: Vec<(usize, usize)>,
}

fn aufrunden(n: usize) -> usize {
    n.div_ceil(AUSRICHTUNG) * AUSRICHTUNG
}

impl Pool {
    /// Pool über [anfang, anfang + laenge) (anfang ausgerichtet).
    pub fn neu(anfang: usize, laenge: usize) -> Pool {
        let a = aufrunden(anfang);
        let l = (laenge - (a - anfang)) / AUSRICHTUNG * AUSRICHTUNG;
        // wächst nie: gerufen wird auch aus dem Allokator
        let mut frei = Vec::with_capacity(MAX_STUECKE);
        frei.push((a, l));
        Pool { anfang: a, ende: a + l, frei }
    }

    /// Liegt `p` im Pool?
    pub fn enthaelt(&self, p: usize) -> bool {
        (self.anfang..self.ende).contains(&p)
    }

    /// Bereich der Länge `n` holen (Adresse) oder None.
    pub fn holen(&mut self, n: usize) -> Option<usize> {
        let n = aufrunden(n.max(1));
        if n < GRENZE_KLEIN {
            self.von_oben(n)
        } else {
            // gross: niedrigstes passendes Stück, vom unteren Ende
            let i = self.frei.iter().position(|&(_, l)| l >= n)?;
            let (a, l) = self.frei[i];
            if l == n {
                self.frei.remove(i);
            } else {
                self.frei[i] = (a + n, l - n);
            }
            Some(a)
        }
    }

    /// Vom oberen Ende des höchsten passenden Stücks.
    fn von_oben(&mut self, n: usize) -> Option<usize> {
        let n = aufrunden(n.max(1));
        let i = self.frei.iter().rposition(|&(_, l)| l >= n)?;
        let (a, l) = self.frei[i];
        if l == n {
            self.frei.remove(i);
        } else {
            self.frei[i] = (a, l - n);
        }
        Some(a + l - n)
    }

    /// Bereich zurückgeben (mit den Nachbarn verschmelzen).
    pub fn frei(&mut self, p: usize, n: usize) {
        let n = aufrunden(n.max(1));
        let i = self.frei.partition_point(|&(a, _)| a < p);
        self.frei.insert(i, (p, n));
        // mit dem rechten Nachbarn
        if i + 1 < self.frei.len() && self.frei[i].0 + self.frei[i].1 == self.frei[i + 1].0 {
            self.frei[i].1 += self.frei[i + 1].1;
            self.frei.remove(i + 1);
        }
        // mit dem linken Nachbarn
        if i > 0 && self.frei[i - 1].0 + self.frei[i - 1].1 == self.frei[i].0 {
            self.frei[i - 1].1 += self.frei[i].1;
            self.frei.remove(i);
        }
    }

    /// Freie Bytes und grösstes freies Stück.
    pub fn stand(&self) -> (usize, usize) {
        (self.frei.iter().map(|&(_, l)| l).sum(), self.frei.iter().map(|&(_, l)| l).max().unwrap_or(0))
    }
}

/// So viele Blöcke des Systems liegen höchstens im Pool.
const MAX_GROSS: usize = 256;
/// Freie Stücke: höchstens eines mehr als Belegungen (Programme und System).
const MAX_STUECKE: usize = MAX_GROSS + 128;

struct Gemeinsam {
    pool: Pool,
    /// Blöcke des Systems (Adresse, Länge): nur sie nimmt [`gross_frei`]
    gross: Vec<(usize, usize)>,
}

/// Der Pool des Boards; am PC nur in Tests angelegt. Die Sperre ist ein
/// Blatt: Unter ihr wird nichts belegt und keine andere genommen.
static POOL: Mutex<Option<Gemeinsam>> = Mutex::new(None);
/// Grenzen des Pools für die Prüfung ohne Sperre (0, 0 = keiner).
static VON: AtomicUsize = AtomicUsize::new(0);
static BIS: AtomicUsize = AtomicUsize::new(0);

fn pool() -> MutexGuard<'static, Option<Gemeinsam>> {
    POOL.lock().unwrap_or_else(|e| e.into_inner())
}

/// Den Pool anlegen (einmal; der Speicher gehört ihm für immer).
pub fn anlegen(anfang: usize, laenge: usize) {
    crate::kern_abschnitt(|| {
        let neu = Gemeinsam { pool: Pool::neu(anfang, laenge), gross: Vec::with_capacity(MAX_GROSS) };
        let mut g = pool();
        if g.is_none() {
            VON.store(neu.pool.anfang, Ordering::Release);
            BIS.store(neu.pool.ende, Ordering::Release);
            *g = Some(neu);
        }
    });
}

pub fn angelegt() -> bool {
    BIS.load(Ordering::Acquire) != 0
}

/// Bereich für ein Programm; None: kein Pool oder kein Platz.
pub fn bereich_holen(n: usize) -> Option<usize> {
    crate::kern_abschnitt(|| pool().as_mut()?.pool.holen(n))
}

/// Bereich zurückgeben; false: er stammt nicht aus dem Pool.
pub fn bereich_frei(p: usize, n: usize) -> bool {
    crate::kern_abschnitt(|| match pool().as_mut() {
        Some(g) if g.pool.enthaelt(p) => {
            g.pool.frei(p, n);
            true
        }
        _ => false,
    })
}

/// Freie Bytes, grösstes freies Stück und Bytes in Blöcken des Systems.
pub fn stand() -> Option<(usize, usize, usize)> {
    if !angelegt() {
        return None;
    }
    crate::kern_abschnitt(|| pool().as_ref().map(|g| (g.pool.stand().0, g.pool.stand().1, g.gross.iter().map(|&(_, l)| l).sum())))
}

/// Block für das System; null: kein Pool oder kein Platz.
pub(crate) fn gross_holen(n: usize) -> *mut u8 {
    if !angelegt() {
        return core::ptr::null_mut();
    }
    let p = crate::kern_abschnitt(|| {
        let mut g = pool();
        let g = g.as_mut().filter(|g| g.gross.len() < MAX_GROSS)?;
        let p = g.pool.von_oben(n)?;
        g.gross.push((p, n));
        Some(p)
    });
    p.map_or(core::ptr::null_mut(), |p| p as *mut u8)
}

/// Block des Systems zurückgeben; None: Die Adresse liegt nicht im Pool.
/// Some(false): Sie liegt darin, ist aber kein Block des Systems (doppelt
/// freigegeben, oder das Programm, dem er gehörte, ist beendet).
pub(crate) fn gross_frei(p: usize) -> Option<bool> {
    if !(VON.load(Ordering::Acquire)..BIS.load(Ordering::Acquire)).contains(&p) {
        return None;
    }
    crate::kern_abschnitt(|| {
        let mut g = pool();
        let g = g.as_mut()?;
        let Some(i) = g.gross.iter().position(|&(a, _)| a == p) else { return Some(false) };
        let (a, l) = g.gross.swap_remove(i);
        g.pool.frei(a, l);
        Some(true)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    const MB: usize = 1024 * 1024;

    #[test]
    fn reservierung_ohne_browser_ist_begrenzt() {
        assert_eq!(reservierung(21 * MB, 6 * MB, true), 15 * MB);
        assert_eq!(reservierung(21 * MB, 6 * MB, false), 12 * MB);
        assert_eq!(reservierung(16 * MB, 6 * MB, false), 10 * MB);
        assert_eq!(reservierung(4 * MB, 6 * MB, false), 0);
    }

    #[test]
    fn klein_oben_gross_unten_und_verschmelzen() {
        let mut p = Pool::neu(0x1000_0000, 16 * MB);
        let taskleiste = p.holen(560 * 1024).unwrap();
        let tastatur = p.holen(560 * 1024).unwrap();
        let icon = p.holen(4 * MB).unwrap();
        // klein oben, gross unten
        assert!(taskleiste > icon && tastatur > icon);
        assert_eq!(icon, 0x1000_0000);
        // Browser (10,4 MB) passt neben den Diensten
        let browser = p.holen(10 * MB + 400 * 1024).unwrap();
        p.frei(browser, 10 * MB + 400 * 1024);
        // Menü auf/zu, Musik auf/zu, viele Runden: der grosse Block bleibt
        for _ in 0..200 {
            let menue = p.holen(1076 * 1024).unwrap();
            let musik = p.holen(2308 * 1024).unwrap();
            p.frei(menue, 1076 * 1024);
            p.frei(musik, 2308 * 1024);
            let pdf = p.holen(8 * MB + 300 * 1024).unwrap();
            p.frei(pdf, 8 * MB + 300 * 1024);
        }
        let (frei, block) = p.stand();
        assert_eq!(frei, 16 * MB - 4 * MB - 2 * aufrunden(560 * 1024));
        assert_eq!(block, frei, "nach allen Runden ein einziges freies Stück");
        // alles zurück: wieder ganz
        p.frei(icon, 4 * MB);
        p.frei(tastatur, 560 * 1024);
        p.frei(taskleiste, 560 * 1024);
        assert_eq!(p.stand(), (16 * MB, 16 * MB));
    }

    #[test]
    fn zu_gross_gibt_none() {
        let mut p = Pool::neu(0x1000_0000, 4 * MB);
        assert!(p.holen(5 * MB).is_none());
        assert!(p.enthaelt(0x1000_0000) && !p.enthaelt(0x1000_0000 + 4 * MB));
    }
}
