//! Sudoku per Finger ganz lösen (feste Saat): jedes freie Feld antippen,
//! dann die richtige Ziffer; am Ende „Geloest“, die Zeit steht still.

use desktop::sudoku::{FX, FY, K_ZIFFER, SAAT, Spiel, feld_mitte, zuletzt};
use desktop::gesten::Gesten;
use kern::KernAlloc;
use std::sync::atomic::Ordering;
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

/// Mitte eines Knopfs im Arbeitsbereich.
fn knopf(id: u32) -> (i32, i32) {
    let (x, y) = desktop::ui::knopf_holen("sudoku", id).unwrap_or_else(|| panic!("Knopf {id}; zuletzt {:?}", zuletzt()));
    (x - AX, y - AY)
}

fn tippen(g: &mut Gesten, t: &mut u64, (x, y): (i32, i32)) {
    for d in [0, 50] {
        g.schritt(*t + d, [Some((AX + x, AY + y)), None]);
        std::thread::sleep(Duration::from_millis(5));
    }
    *t += 100;
    g.schritt(*t, [None, None]);
    std::thread::sleep(Duration::from_millis(60));
    *t += 100;
    g.schritt(*t, [None, None]);
    *t += 600;
    std::thread::sleep(Duration::from_millis(80));
}

fn zahl(wort: &str) -> u32 {
    zuletzt().split(", ").find_map(|t| t.strip_prefix(wort)).and_then(|n| n.trim().parse().ok()).unwrap_or(u32::MAX)
}

fn starten(name: &str, wurzel: &std::path::Path) {
    let _ = std::fs::remove_dir_all(wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nlanguage=de\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", wurzel);
    kern::datei::einhaengen("/rd/1", wurzel);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    kern::starte_name(name).unwrap();
}

#[test]
fn sudoku_per_finger_loesen() {
    let saat = 7;
    let s = Spiel::neu(saat, 0);
    SAAT.store(saat, Ordering::Relaxed);
    starten("sudoku", &std::env::temp_dir().join(format!("esp32os_sudoku_loesen_{}", std::process::id())));
    let frei = s.vorgabe.iter().filter(|&&v| !v).count() as u32;
    bis(|| zahl("frei ") == frei, "Rätsel wie berechnet");
    let mut g = Gesten::default();
    let mut t = 1000u64;
    let mut rest = frei;
    for i in (0..81).filter(|&i| !s.vorgabe[i]) {
        tippen(&mut g, &mut t, feld_mitte(i % 9, i / 9));
        tippen(&mut g, &mut t, knopf(K_ZIFFER + u32::from(s.loesung[i]) - 1));
        rest -= 1;
        bis(|| zahl("frei ") == rest && zahl("Konflikte ") == 0, "Ziffer eingetragen");
    }
    bis(|| zuletzt().ends_with("Geloest"), "gelöst");
    let zeit = zahl("Zeit ");
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(zahl("Zeit "), zeit, "Zeit steht nach dem Lösen still: {}", zuletzt());
    eprintln!("Sudoku: {}", zuletzt());
}
