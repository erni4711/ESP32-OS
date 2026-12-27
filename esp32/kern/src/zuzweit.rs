//! Arbeit auf beide Kerne verteilen: das Glas eines Fensters, die Bilder der
//! Übersicht. Wer sie hat, holt sich ein Stück nach dem anderen, und auf dem
//! anderen Kern tut ein Helfer dasselbe. Ist der gerade beschäftigt, macht der
//! erste alles selbst; gewartet wird nur auf ein Stück, das schon läuft.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::*};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};

struct Auftrag<'a> {
    f: &'a (dyn Fn(usize) + Sync),
    naechstes: AtomicUsize,
    anzahl: usize,
    kaputt: AtomicBool,
}

impl Auftrag<'_> {
    fn arbeiten(&self) {
        loop {
            let i = self.naechstes.fetch_add(1, Relaxed);
            if i >= self.anzahl {
                return;
            }
            (self.f)(i);
        }
    }
}

/// Was der Helfer eines Kerns tut; die Zahl ist die Adresse des Auftrags.
#[derive(Clone, Copy, PartialEq)]
enum Stand {
    /// Es gibt (noch) keinen Helfer
    Keiner,
    Frei,
    Angeboten(usize),
    Dabei(usize),
}

struct Helfer {
    stand: Mutex<Stand>,
    ruf: Condvar,
    fertig: Condvar,
}

static HELFER: [Helfer; 2] = [const { Helfer { stand: Mutex::new(Stand::Keiner), ruf: Condvar::new(), fertig: Condvar::new() } }; 2];

/// Liefert, welcher Helfer dem Aufrufer hilft (der auf dem anderen Kern), oder
/// None, wenn der Aufrufer nicht warten darf.
pub static WER_HILFT: OnceLock<fn() -> Option<usize>> = OnceLock::new();

impl Helfer {
    fn sperren(&self) -> MutexGuard<'_, Stand> {
        self.stand.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Schleife des Helfers `nr`; läuft in einem eigenen Faden auf seinem Kern.
pub fn helfen(nr: usize) -> ! {
    let h = &HELFER[nr];
    let mut s = h.sperren();
    *s = Stand::Frei;
    loop {
        let Stand::Angeboten(a) = *s else {
            s = h.ruf.wait(s).unwrap_or_else(|e| e.into_inner());
            continue;
        };
        *s = Stand::Dabei(a);
        drop(s);
        // SAFETY: `verteilen` hat den Auftrag angeboten und lässt ihn
        // bestehen, bis hier wieder `Frei` steht.
        let auftrag = unsafe { &*(a as *const Auftrag<'_>) };
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| auftrag.arbeiten())).is_err() {
            auftrag.kaputt.store(true, Relaxed);
        }
        s = h.sperren();
        *s = Stand::Frei;
        h.fertig.notify_all();
    }
}

/// Zieht das Angebot zurück oder wartet, bis der Helfer fertig ist – auch,
/// wenn der eigene Teil mit einer Panik endet.
struct Angebot<'a>(&'a Helfer, usize);

impl Drop for Angebot<'_> {
    fn drop(&mut self) {
        let mut s = self.0.sperren();
        if *s == Stand::Angeboten(self.1) {
            *s = Stand::Frei;
        }
        while *s == Stand::Dabei(self.1) {
            s = self.0.fertig.wait(s).unwrap_or_else(|e| e.into_inner());
        }
    }
}

/// Der Helfer, der gerade frei ist.
fn freier() -> Option<&'static Helfer> {
    let h = HELFER.get(WER_HILFT.get()?()?)?;
    (*h.stand.try_lock().ok()? == Stand::Frei).then_some(h)
}

/// `f(0)` bis `f(anzahl - 1)`, jedes genau einmal, in beliebiger Reihenfolge
/// und zwei zugleich. `f` darf nichts sperren, was der Aufrufer hält.
pub fn verteilen(anzahl: usize, f: &(dyn Fn(usize) + Sync)) {
    let Some(h) = freier().filter(|_| anzahl > 1) else { return (0..anzahl).for_each(f) };
    // (ein Programm darf hier nicht angehalten werden: Der Helfer liest auf
    // seinem Stapel)
    crate::prozess::kern_abschnitt(|| {
        let a = Auftrag { f, naechstes: AtomicUsize::new(0), anzahl, kaputt: AtomicBool::new(false) };
        let ort = (&raw const a).addr();
        {
            let mut s = h.sperren();
            if *s != Stand::Frei {
                drop(s);
                return a.arbeiten();
            }
            *s = Stand::Angeboten(ort);
            h.ruf.notify_one();
        }
        let angebot = Angebot(h, ort);
        a.arbeiten();
        drop(angebot);
        assert!(!a.kaputt.load(Relaxed), "Panik beim Helfer");
    });
}

/// Hat gerade jemand Zeit zu helfen?
pub fn moeglich() -> bool {
    freier().is_some()
}

/// PC-Tests: zwei Helfer starten, damit wirklich zwei Fäden arbeiten.
#[doc(hidden)]
pub fn test_helfer() {
    use std::sync::Once;
    static EINMAL: Once = Once::new();
    EINMAL.call_once(|| {
        std::thread::spawn(|| helfen(0));
        while *HELFER[0].sperren() == Stand::Keiner {
            std::thread::yield_now();
        }
        WER_HILFT.get_or_init(|| || Some(0));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jedes_stueck_genau_einmal() {
        test_helfer();
        for n in [0, 1, 2, 3, 17, 200] {
            let zaehler: Vec<AtomicUsize> = (0..n).map(|_| AtomicUsize::new(0)).collect();
            verteilen(n, &|i| {
                zaehler[i].fetch_add(1, Relaxed);
                std::thread::yield_now();
            });
            assert!(zaehler.iter().all(|z| z.load(Relaxed) == 1), "{n}");
        }
    }

    #[test]
    fn viele_zugleich_und_panik() {
        test_helfer();
        std::thread::scope(|s| {
            for faden in 0..4 {
                s.spawn(move || {
                    for lauf in 0..200 {
                        let summe = AtomicUsize::new(0);
                        verteilen(9, &|i| _ = summe.fetch_add(i + faden + lauf, Relaxed));
                        assert_eq!(summe.into_inner(), 36 + 9 * (faden + lauf));
                    }
                });
            }
        });
        let schief = std::panic::catch_unwind(|| verteilen(8, &|i| assert!(i != 5)));
        assert!(schief.is_err());
        // danach geht es weiter
        jedes_stueck_genau_einmal();
    }
}
