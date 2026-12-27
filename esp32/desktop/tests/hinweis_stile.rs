//! Z89: Nach dem Update von einer Fassung ohne Stile (kein `style` in der
//! ini) zeigt der Stil „KolibriOS“ einmal den Hinweis auf die anderen.

use kern::{KernAlloc, thema};
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn da(name: &str) -> bool {
    kern::liste().iter().any(|p| p.name == name && !p.endet)
}

#[test]
fn hinweis_nach_dem_update_einmal() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_z89_hinweis_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    let ini = wurzel.join("settings/esp32os.ini");
    std::fs::write(&ini, "[system]\nsetup=1\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    // Vorgabe wie am Gerät
    thema::vorgabe_setzen(thema::OLDSCHOOL);
    desktop::konfig::laden();
    desktop::leiste::HINWEISE.store(true, Relaxed);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    let start = || {
        kern::starte_name("@taskbar").unwrap();
        let t = Instant::now();
        while !da("@notify") && t.elapsed() < Duration::from_secs(3) {
            std::thread::sleep(Duration::from_millis(10));
        }
        da("@notify")
    };
    let ende = |n: &str| {
        kern::liste().iter().filter(|p| p.name == n).for_each(|p| {
            kern::beende(p.pid);
        });
        std::thread::sleep(Duration::from_millis(400));
    };
    assert!(start(), "Hinweis");
    assert!(std::fs::read_to_string(&ini).unwrap().contains("hint_styles=1"));
    std::thread::sleep(Duration::from_millis(5000));
    assert!(da("@notify"), "bleibt, bis man tippt");
    ende("@notify");
    ende("@taskbar");
    assert!(!start(), "nur einmal");
    ende("@taskbar");
    // wer seinen Stil gewählt hat, braucht ihn nicht
    std::fs::write(&ini, "[system]\nsetup=1\nstyle=2\n").unwrap();
    assert!(!start(), "Stil gewählt: kein Hinweis");
}
