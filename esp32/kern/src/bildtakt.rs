//! Bewegung im Takt des Displays: Ein Programm zeichnet für jedes Bild, das
//! die Anzeige ausgibt, genau einmal ([`crate::sys::warte_bild`]) und rechnet
//! mit der Zeit dieses Bilds ([`crate::sys::bild_zeit`]). Feste Wartezeiten
//! passten zu keinem Display: mal kam ein Bild doppelt, mal zwei in einem.
//!
//! Arbeitet die Anzeige voraus (Bewegung ohne Finger), beginnt ein Bild früher,
//! als es seinem Platz in der Reihe entspricht. Damit die Bewegung trotzdem
//! gleichmässig läuft, rechnet es mit der Zeit, zu der es dran ist ([`beginnt`]).
//!
//! Den Takt gibt [`crate::kacheln::Kachelschirm`] an. Gibt es gerade kein
//! Bild (nichts geändert, Anzeige aus, Tests am PC), gilt [`OHNE_MS`].
use crate::fenster::Welt;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Condvar, MutexGuard};
use std::time::Duration;

/// So lange ohne neues Bild, bis ein Programm trotzdem weitermacht.
pub(crate) const OHNE_MS: u64 = 16;
/// … und so lange, wenn auf dem Schirm noch etwas aussteht: Dann kommt das
/// Bild gleich, es dauert nur länger als sonst.
pub(crate) const OFFEN_MS: u64 = 100;

/// Zahl der Bilder und Zeit des letzten (µs, die unteren 32 Bit: Am Gerät
/// gibt es keine 64-Bit-Atomics). Geschrieben nur mit der Welt in der Hand.
static NUMMER: AtomicU32 = AtomicU32::new(0);
static ZEIT: AtomicU32 = AtomicU32::new(0);
/// Wann zuletzt wirklich eines kam (µs, wie [`ZEIT`]).
static AUSGABE: AtomicU32 = AtomicU32::new(0);
/// Nur wer auf ein Bild wartet: Jedes Bild alle Programme zu wecken, wäre
/// sechzigmal in der Sekunde umsonst.
static WECKER: Condvar = Condvar::new();

/// Zeit des Bilds, das gerade entsteht (µs, wie [`ZEIT`]), und wie viel sie
/// dem Beginn voraus ist (µs).
static DRAN: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];

/// Die Anzeige beginnt ein Bild: Es ist `voraus` µs später dran, als wenn es
/// gleich beim nächsten Bildwechsel zu sehen wäre.
pub fn beginnt(voraus: u32) {
    let voraus = voraus.min(50_000);
    DRAN[0].store(((crate::zeit::nanos() / 1000) as u32).wrapping_add(voraus), Relaxed);
    DRAN[1].store(voraus, Relaxed);
}

/// … in ganzen ms, für die Gesten.
pub fn voraus_ms() -> u64 {
    u64::from(DRAN[1].load(Relaxed) / 1000)
}

/// Mit dieser Zeit (ns) rechnen die Bewegungen des Bilds, das jetzt (`jetzt`)
/// zusammengesetzt wird.
pub(crate) fn dran(jetzt: u64) -> u64 {
    let vor = DRAN[0].load(Relaxed).wrapping_sub((jetzt / 1000) as u32) as i32;
    jetzt + if DRAN[1].load(Relaxed) > 0 { u64::from(vor.clamp(0, 50_000) as u32) * 1000 } else { 0 }
}

/// Ein Bild ist zusammengesetzt; begonnen hat es bei `ab` (ns). Wer darauf
/// wartet, kommt dran, sobald die Welt frei ist.
pub(crate) fn bild(ab: u64) {
    ZEIT.store((ab / 1000) as u32, Relaxed);
    AUSGABE.store((crate::zeit::nanos() / 1000) as u32, Relaxed);
    NUMMER.fetch_add(1, Relaxed);
    WECKER.notify_all();
}

/// Kein Bild gekommen: Die Zeit geht trotzdem weiter.
pub(crate) fn ohne_bild() {
    ZEIT.store((crate::zeit::nanos() / 1000) as u32, Relaxed);
}

/// Ein Ereignis (mit [`fenster::wecken`]).
pub(crate) fn wecken() {
    WECKER.notify_all();
}

pub(crate) fn nummer() -> u32 {
    NUMMER.load(Relaxed)
}

/// Zeit des letzten Bilds in ns; liegt es länger zurück, jetzt.
pub(crate) fn zeit() -> u64 {
    let jetzt = crate::zeit::nanos() / 1000;
    // (negativ: Die Anzeige arbeitet voraus)
    let alter = i64::from((jetzt as u32).wrapping_sub(ZEIT.load(Relaxed)) as i32);
    if (-100_000..OFFEN_MS as i64 * 1000).contains(&alter) { jetzt.saturating_add_signed(-alter) * 1000 } else { jetzt * 1000 }
}

/// µs von der gemerkten Zeit bis `jetzt`.
fn seit(z: &AtomicU32, jetzt: u64) -> u64 {
    u64::from((jetzt as u32).wrapping_sub(z.load(Relaxed)))
}

/// Bis zu `ms` auf ein Bild oder ein Ereignis warten (gibt die Welt frei).
pub(crate) fn schlafen(g: MutexGuard<'static, Option<Welt>>, ms: u64) {
    crate::handuhr::legt_sich();
    drop(WECKER.wait_timeout(g, Duration::from_millis(ms)).unwrap_or_else(|e| e.into_inner()));
}

/// Steht auf dem Schirm noch etwas aus? (Nur, wenn überhaupt jemand ausgibt.)
pub(crate) fn offen(w: &Welt) -> bool {
    !w.alles_gezeigt() && seit(&AUSGABE, crate::zeit::nanos() / 1000) < 1_000_000
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Arbeitet die Anzeige voraus, rechnet das Bild mit seinem Platz in der
    /// Reihe; danach gilt wieder die Zeit, zu der es entsteht.
    #[test]
    fn voraus_gilt_der_platz_in_der_reihe() {
        beginnt(12_000);
        let jetzt = crate::zeit::nanos();
        let d = dran(jetzt);
        assert!(d > jetzt && d <= jetzt + 12_001_000, "{}", d as i64 - jetzt as i64);
        assert_eq!(voraus_ms(), 12);
        // (später im selben Bild: dieselbe Zeit)
        assert!(dran(jetzt + 5_000_000).abs_diff(d) < 2_000);
        bild(d);
        assert!(zeit().abs_diff(d) < 2_000, "die Programme bekommen sie auch");
        beginnt(0);
        assert_eq!(dran(jetzt), jetzt);
        assert_eq!(voraus_ms(), 0);
    }
}
