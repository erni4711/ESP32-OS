//! Ein C-Programm beenden, während es in einer Funktion des Systems wartet
//! (Prüfsummen im Datei-Dialog): Nur das Programm endet. Am PC rollt der Kern
//! dafür den Stapel zurück – auch durch die C-Schnittstellen von kolibri und
//! dem Browser (sein offenes Menü).
#![cfg(target_pointer_width = "32")]

use desktop::gesten::Gesten;
use kern::{KernAlloc, sys};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// Menüknopf in der Leiste des Browsers.
const MENUE: (i32, i32) = (614, 64);

fn fenster_von(pid: u32) -> usize {
    sys::fenster_liste().iter().filter(|f| f.pid == pid).count()
}

fn warte_auf(was: &str, mut f: impl FnMut() -> bool) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(15), "{was}; {:?}", sys::fenster_liste().iter().map(|f| f.titel.clone()).collect::<Vec<_>>());
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn mitten_im_dialog() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_c_beenden_{}", std::process::id()));
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nlanguage=en\n").unwrap();
    std::fs::write(wurzel.join("a.txt"), "x").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    for _ in 0..3 {
        let pid = kern::starte_name("thashview").unwrap();
        warte_auf("kein Datei-Dialog", || fenster_von(pid) > 0);
        std::thread::sleep(Duration::from_millis(300));
        kern::zwangsbeenden(pid, 5000);
        assert!(!kern::liste().iter().any(|p| p.pid == pid && !p.endet), "beendet");
        assert_eq!(fenster_von(pid), 0, "Fenster weg");
    }
    // Browser: Knopf „…“ oben rechts, dann beenden
    let pid = kern::starte_name("browser").unwrap();
    warte_auf("kein Browser", || fenster_von(pid) > 0);
    std::thread::sleep(Duration::from_millis(3000));
    let (mut g, mut t) = (Gesten::default(), 5000u64);
    g.schritt(t, [Some(MENUE), None]);
    for _ in 0..10 {
        t += 40;
        g.schritt(t, [None, None]);
        std::thread::sleep(Duration::from_millis(20));
    }
    if let Some(o) = std::env::var_os("C_BEENDEN_BILD") {
        let (w, h, px) = sys::foto();
        desktop::bild_schreiben(std::path::Path::new(&o), &spatz::image::encode_png(w, h, &px));
    }
    warte_auf("kein Menü im Browser", || fenster_von(pid) > 1);
    std::thread::sleep(Duration::from_millis(300));
    kern::zwangsbeenden(pid, 5000);
    assert_eq!(fenster_von(pid), 0, "Browser und Menü weg");
    std::fs::remove_dir_all(&wurzel).ok();
}
