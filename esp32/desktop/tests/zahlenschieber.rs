//! Zahlenschieber per Touch (PC): acht Wische in alle Richtungen bewegen
//! die Steine (je Wisch höchstens ein Zug), Bildschirmfoto des Spiels.

use desktop::gesten::Gesten;
use desktop::zahlenschieber::{FX, FY, feld_mitte, zuege, zuletzt};
use kern::{KernAlloc, sys};
use std::path::Path;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(10), "Zeitüberschreitung: {was}; zuletzt {:?}", zuletzt());
        std::thread::sleep(Duration::from_millis(10));
    }
}

const AX: i32 = FX + 5;
const AY: i32 = FY + 48;

/// Schneller Wisch über 90 px in (dx, dy)-Richtung.
fn wischen(g: &mut Gesten, t: &mut u64, dx: i32, dy: i32) {
    let (x0, y0) = feld_mitte(1, 1);
    let (x0, y0) = (AX + x0 + 30 - dx * 45, AY + y0 + 30 - dy * 45);
    for i in 0..=6 {
        g.schritt(*t, [Some((x0 + dx * i * 15, y0 + dy * i * 15)), None]);
        *t += 16;
        std::thread::sleep(Duration::from_millis(16));
    }
    g.schritt(*t, [None, None]);
    *t += 600;
    // nächster Wisch erst nach der Ruhezeit (0,3 s)
    std::thread::sleep(Duration::from_millis(450));
}

#[test]
fn zahlenschieber_wischen() {
    let wurzel = std::env::temp_dir().join("esp32os_zahlenschieber_test");
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nlanguage=de\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    kern::starte_name("zahlenschieber").unwrap();
    bis(|| zuletzt().starts_with("Punkte"), "Spiel offen");
    std::thread::sleep(Duration::from_millis(300));
    let mut g = Gesten::default();
    let mut t = 1000u64;
    for (dx, dy) in [(-1, 0), (1, 0), (-1, 0), (1, 0), (0, -1), (0, 1), (0, -1), (0, 1)] {
        wischen(&mut g, &mut t, dx, dy);
    }
    let n = zuege();
    assert!((6..=8).contains(&n), "{n} Züge aus 8 Wischen (je Wisch höchstens einer)");
    std::thread::sleep(Duration::from_millis(200));
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join("zahlenschieber.png"), &spatz::image::encode_png(w, h, &px));
    eprintln!("Zahlenschieber: {n} Züge, {}", zuletzt());
}
