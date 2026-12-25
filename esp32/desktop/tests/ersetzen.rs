//! Eine Datei ersetzen, während ein anderer sie liest: Danach steht der neue
//! Stand da und keine Hilfsdatei („…~“) bleibt liegen.

use kern::KernAlloc;
use std::sync::atomic::{AtomicBool, Ordering};

#[global_allocator]
static A: KernAlloc = KernAlloc;

#[test]
fn keine_hilfsdatei_bleibt() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_ersetzen_{}", std::process::id()));
    std::fs::create_dir_all(&wurzel).unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::datei::einhaengen("/rd/1", &wurzel);
    let datei = wurzel.join("notiz.txt");
    std::fs::write(&datei, "Anfang").unwrap();
    static ENDE: AtomicBool = AtomicBool::new(false);
    let leser: Vec<_> = (0..2)
        .map(|_| {
            let d = datei.clone();
            std::thread::spawn(move || while !ENDE.load(Ordering::Relaxed) {
                let _ = std::fs::read(&d);
            })
        })
        .collect();
    let mut falsch = Vec::new();
    for i in 0..300 {
        let soll = format!("Stand {i}");
        let c = desktop::dateimanager::ersetzen("/rd/1/notiz.txt", soll.as_bytes());
        let rest = wurzel.join("notiz.txt~").exists();
        let ist = std::fs::read_to_string(&datei).unwrap_or_default();
        if c != kern::datei::OK || rest || ist != soll {
            falsch.push(format!("{i}: Ergebnis {c}, Hilfsdatei {rest}, Inhalt {ist:?}"));
            let _ = std::fs::remove_file(wurzel.join("notiz.txt~"));
        }
    }
    ENDE.store(true, Ordering::Relaxed);
    leser.into_iter().for_each(|l| l.join().unwrap());
    let _ = std::fs::remove_dir_all(&wurzel);
    assert!(falsch.is_empty(), "{} von 300 falsch, z. B. {:?}", falsch.len(), &falsch[..falsch.len().min(4)]);
}
