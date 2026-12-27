//! Z145-Nachweis (PC): Ist der interne Speicher fast voll, sagt es eine
//! Mitteilung – einmal; ein Tipp darauf öffnet die Seite „Speicher“.

use desktop::gesten::Gesten;
use desktop::notify;
use kern::{KernAlloc, sys};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;
static FREI: AtomicU64 = AtomicU64::new(20 << 10);

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(12), "Zeitüberschreitung: {was}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn speicher_fast_voll() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_z145_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    kern::datei::speicher_info_setzen(|_| Some((768 << 10, FREI.load(Relaxed))));
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    let da = |n: &str| kern::liste().iter().any(|p| p.name == n && !p.endet);
    bis(|| da("@notify"), "Mitteilung");
    std::thread::sleep(Duration::from_millis(900));
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join("z145_platz.png"), &spatz::image::encode_png(w, h, &px));
    let v = notify::verlauf();
    assert!(v.len() == 1 && v[0].ziel == "einstellungen storage", "{:?}", v.iter().map(|e| &e.ziel).collect::<Vec<_>>());
    // antippen
    let pid = kern::liste().iter().find(|p| p.name == "@notify").unwrap().pid;
    let (x, y) = kern::fenster::mit_welt(|w| w.slots.iter().flatten().filter(|s| s.pid == pid).find_map(|s| s.fenster.as_ref().map(|f| (f.x + f.w / 2, f.y + f.h / 2)))).unwrap();
    let mut g = Gesten::default();
    for (t, p) in [(1000, Some((x, y))), (1060, Some((x, y))), (1130, None), (1300, None)] {
        g.schritt(t, [p, None]);
        std::thread::sleep(Duration::from_millis(40));
    }
    bis(|| da("einstellungen"), "Seite „Speicher“");
    // Lässt sich eine Notiz darum nicht speichern, steht ganz da, was hilft
    // (vorher endete der Satz mit „lösche ei…“): 416 Punkte ohne Papierkorb,
    // Zeichen und Rand
    for s in [kern::sprache::Sprache::Deutsch, kern::sprache::Sprache::Englisch] {
        kern::sprache::setzen(s);
        // … auch wenn die Karte draussen ist
        for c in [kern::datei::VOLL, kern::datei::GERAET] {
            let satz = desktop::notizen::ungespeichert(c);
            let breit = kern::glatt::breite(desktop::ui::Schrift::Klein, &satz);
            assert!(breit <= 416 - 48 - 42, "{breit}: {satz}");
        }
    }
    assert!(kern::neue_abstuerze().is_empty());
}
