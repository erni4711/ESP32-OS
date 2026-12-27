//! H7: Die Taskleiste zeichnet nur, was sich geändert hat – und sieht danach
//! Punkt für Punkt aus wie ganz neu gezeichnet.
use kern::KernAlloc;
use kern::grafik::Puffer;
use kern::mass::Mass;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// Die Leiste, sobald sie sich nicht mehr ändert.
fn leiste() -> Vec<u16> {
    let bild = || {
        let mut p = Puffer::fuer_display(640, kern::fenster::hoehe() as usize, 0);
        let _ = kern::sys::mitlesen(&mut p, None);
        let ab = p.mass.kante(kern::fenster::hoehe() - desktop::shell::LEISTE_H) as usize * p.gw();
        p.px.split_off(ab)
    };
    let (mut alt, mut seit) = (bild(), Instant::now());
    let bis = Instant::now() + Duration::from_secs(20);
    while seit.elapsed() < Duration::from_millis(1500) && Instant::now() < bis {
        std::thread::sleep(Duration::from_millis(30));
        let neu = bild();
        if neu != alt {
            (alt, seit) = (neu, Instant::now());
        }
    }
    alt
}

#[test]
fn teile_ergeben_die_ganze_leiste() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_leiste_teile_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nlanguage=de\nstyle=0\nwidgets=0\nmotion=0\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::mass::display_setzen(Mass::ZWEI);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    let _ = desktop::konfig::stil_setzen(0);
    leiste();
    let vergleichen = |was: &str| {
        // (springt dazwischen die Uhr um, noch einmal)
        for versuch in 0..3 {
            let teile = leiste();
            kern::sys::alle_neu_zeichnen();
            let ganz = leiste();
            match teile.iter().zip(&ganz).position(|(a, b)| a != b) {
                None => return,
                Some(i) if versuch == 2 => panic!("{was}: anders bei ({}, {})", i % 1280, i / 1280),
                Some(_) => {}
            }
        }
    };
    vergleichen("leer");
    let vorher = leiste();
    for name in ["rechner", "uhr", "notizen"] {
        kern::starte_name(name).unwrap();
        vergleichen(name);
    }
    assert!(vorher != leiste(), "keine Einträge zu sehen");
    let fenster = |n: &str| {
        let pid = kern::liste().iter().find(|p| p.name == n).unwrap().pid;
        kern::sys::fenster_liste().iter().find(|f| f.pid == pid).unwrap().slot
    };
    kern::sys::minimieren(0, fenster("uhr") as u32);
    vergleichen("minimiert");
    kern::sys::minimieren(2, fenster("rechner") as u32);
    vergleichen("nach vorn");
    desktop::konfig::AKKU.store(40, std::sync::atomic::Ordering::Relaxed);
    vergleichen("Akku da");
    desktop::konfig::AKKU.store(39, std::sync::atomic::Ordering::Relaxed);
    vergleichen("Akku anders");
    for name in ["notizen", "rechner", "uhr"] {
        kern::liste().iter().filter(|p| p.name == name).for_each(|p| _ = kern::beende(p.pid));
        vergleichen("geschlossen");
    }
}
