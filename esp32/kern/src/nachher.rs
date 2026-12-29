//! Dateien, die ein Programm zum Schluss sichert: Es übergibt den Inhalt und
//! endet, geschrieben wird danach. (Waveshare 28.12.: Der Browser schrieb
//! Verlauf und Cookies selbst. Das dauert dort 3 bis 4 s, weil jede Datei ein
//! Dutzend Blöcke im Flash löscht; so lange hielt er bis 7 MB fest, obwohl
//! sein Fenster zu war, und das Startmenü bekam keinen Platz.)
//!
//! Geschrieben wird mit [`crate::sicher`]: Fällt der Strom aus, bleibt der alte
//! oder der neue Stand ganz.

use crate::kern_abschnitt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex, MutexGuard};

pub struct Auftrag {
    ziel: String,
    pub inhalt: Vec<u8>,
}

/// Was noch nicht im Flash steht. Der Erste ist vielleicht gerade dran; er
/// geht erst, wenn er fertig ist.
static WARTEND: Mutex<Vec<Arc<Auftrag>>> = Mutex::new(Vec::new());
/// Nur einer schreibt, sonst käme ein älterer Stand nach dem neueren an.
static SCHREIBT: Mutex<()> = Mutex::new(());
static FADEN_LAEUFT: AtomicBool = AtomicBool::new(false);

/// So lange dauert eine Datei in Tests zusätzlich (ms).
#[cfg(not(target_os = "espidf"))]
pub static TEST_BREMSE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

fn wartend() -> MutexGuard<'static, Vec<Arc<Auftrag>>> {
    WARTEND.lock().unwrap_or_else(|e| e.into_inner())
}

/// `inhalt` bald nach `ziel` schreiben. false: Dafür ist kein Speicher da, der
/// Aufrufer schreibt selbst.
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn sichern(ziel: &str, inhalt: &[u8]) -> bool {
    kern_abschnitt(|| {
        let mut v = Vec::new();
        if !crate::alloc::uebrig(inhalt.len()) || v.try_reserve_exact(inhalt.len()).is_err() {
            return false;
        }
        v.extend_from_slice(inhalt);
        let neu = Arc::new(Auftrag { ziel: ziel.into(), inhalt: v });
        {
            let mut w = wartend();
            // (derselbe noch einmal: Es gilt nur der neuere)
            w.retain(|a| a.ziel != neu.ziel);
            w.push(neu);
        }
        if !FADEN_LAEUFT.swap(true, SeqCst) && !crate::prozess::hilfsfaden(c"nachher", if cfg!(target_os = "espidf") { 8 * 1024 } else { 256 * 1024 }, faden) {
            FADEN_LAEUFT.store(false, SeqCst);
            fertig();
        }
        true
    })
}

#[cfg_attr(target_os = "espidf", optimize(size))]
fn faden() {
    loop {
        fertig();
        FADEN_LAEUFT.store(false, SeqCst);
        // Kam genau dazwischen etwas, ist es noch an diesem Faden
        if wartend().is_empty() || FADEN_LAEUFT.swap(true, SeqCst) {
            return;
        }
    }
}

/// Alles Wartende jetzt schreiben (vor einem Neustart, vor einer Sicherung).
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn fertig() {
    kern_abschnitt(|| {
        let _nur_einer = SCHREIBT.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            let Some(a) = wartend().first().cloned() else { return };
            let t = crate::sys::zeit_ns();
            #[cfg(not(target_os = "espidf"))]
            std::thread::sleep(std::time::Duration::from_millis(TEST_BREMSE.load(SeqCst).into()));
            let ok = crate::sicher::schreiben(Path::new(&a.ziel), &a.inhalt).is_ok();
            // (der alte Stand soll nicht liegen bleiben: gelöschter Verlauf)
            let _ = std::fs::remove_file(format!("{}.alt", a.ziel));
            crate::sys::debug_text(&format!("Gesichert: {} in {} ms ({ok})", a.ziel, crate::sys::zeit_ns().wrapping_sub(t) / 1_000_000));
            // (kam derweil ein neuerer Stand, ist der noch dran)
            wartend().retain(|b| !Arc::ptr_eq(&a, b));
        }
    })
}

/// Was nach `ziel` soll, solange es noch nicht im Flash steht.
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn wartet(ziel: &str) -> Option<Arc<Auftrag>> {
    kern_abschnitt(|| wartend().iter().find(|a| a.ziel == ziel).cloned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// Ein Test für alles: Die Warteschlange gibt es nur einmal.
    #[test]
    fn uebergeben_kostet_keine_zeit_und_der_neuere_gilt() {
        let ordner = std::env::temp_dir().join(format!("kern_nachher_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&ordner);
        std::fs::create_dir_all(&ordner).unwrap();
        let ort = |n: &str| ordner.join(n).to_str().unwrap().to_string();
        let (a, b) = (ort("Adressen"), ort("Cookies"));
        std::fs::write(&a, "alt").unwrap();
        TEST_BREMSE.store(150, SeqCst);
        let t = Instant::now();
        assert!(sichern(&a, b"eins") && sichern(&b, b"Kekse"));
        assert!(t.elapsed() < Duration::from_millis(100), "wartete {:?}", t.elapsed());
        // Noch steht die alte Datei da, wer fragt, bekommt aber den neuen Stand
        assert_eq!((std::fs::read(&a).unwrap(), wartet(&a).unwrap().inhalt.clone()), (b"alt".to_vec(), b"eins".to_vec()));
        std::thread::sleep(Duration::from_millis(50));
        // Mitten im Schreiben kommt ein neuerer
        assert!(sichern(&a, b"zwei") && wartet(&a).unwrap().inhalt == b"zwei");
        fertig();
        assert!(wartet(&a).is_none() && wartet(&b).is_none());
        assert_eq!((std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap()), (b"zwei".to_vec(), b"Kekse".to_vec()));
        assert_eq!(std::fs::read_dir(&ordner).unwrap().count(), 2, "weder .neu noch .alt bleibt liegen");
        // Geht es nicht, bleibt die alte, und die Schlange steht nicht still
        TEST_BREMSE.store(0, SeqCst);
        assert!(sichern(&ort("gibt/es/nicht"), b"x") && sichern(&b, b"mehr Kekse"));
        fertig();
        assert_eq!(std::fs::read(&b).unwrap(), b"mehr Kekse");
        std::fs::remove_dir_all(&ordner).unwrap();
    }
}
