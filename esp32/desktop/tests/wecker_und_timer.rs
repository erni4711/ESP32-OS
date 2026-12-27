//! Wecker und Timer klingeln zusammen: Das zweite wartet, bis das erste
//! gestoppt oder verschoben ist. Vorher überschrieb eines das andere: Auf dem
//! Schirm stand der Wecker, „Schlummern“ galt aber dem Timer, und der Wecker
//! kam nie wieder.

use desktop::uhr::{self, anzeige_zuletzt};
use kern::{KernAlloc, sys};
use std::sync::atomic::Ordering::SeqCst;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn warten(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(20), "{was}; es klingelt {}, Anzeige {:?}", uhr::KLINGELN.load(SeqCst), anzeige_zuletzt());
        warten(10);
    }
}

fn knopf(id: u32) {
    warten(400);
    let (x, y) = desktop::ui::knopf_mitte("uhr", id).expect("Knopf");
    for tasten in [0, 1, 0] {
        sys::eingabe::maus(x, y, tasten);
        warten(60);
    }
}

fn klingelt(was: u8, text: &str) {
    bis(|| uhr::KLINGELN.load(SeqCst) == was && anzeige_zuletzt().starts_with(text), text);
}

#[test]
fn eines_nach_dem_anderen() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_beide_{}", std::process::id()));
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    // Der Timer endet in 6 s, das Schlummern des Weckers ist gerade vorbei
    let ende = kern::zeit::unix() + 6;
    let minute = || kern::zeit::unix().div_euclid(60) as u32;
    std::fs::write(wurzel.join("settings/esp32os.ini"), format!("[system]\nsetup=1\nstyle=0\nrunning={ende} 300 {}\n", minute())).unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    klingelt(1, "Alarm");
    bis(|| kern::zeit::unix() > ende + 1, "der Timer ist abgelaufen");
    assert_eq!(uhr::KLINGELN.load(SeqCst), 1, "der Wecker klingelt noch");
    // Schlummern gilt dem Wecker, danach meldet sich der Timer
    knopf(uhr::K_SCHLUMMERN);
    klingelt(2, "Time");
    assert!(uhr::SCHLUMMER.load(SeqCst) + 1 >= minute() + uhr::SCHLUMMER_MIN, "der Wecker kommt wieder");
    // … und umgekehrt: Der Wecker ist dran, während der Timer klingelt
    uhr::SCHLUMMER.store(minute(), SeqCst);
    warten(1500);
    assert_eq!(uhr::KLINGELN.load(SeqCst), 2, "der Timer klingelt noch");
    knopf(uhr::K_STOPP);
    klingelt(1, "Alarm");
    knopf(uhr::K_STOPP);
    bis(|| uhr::KLINGELN.load(SeqCst) == 0, "beide gestoppt");
    warten(1500);
    assert_eq!((uhr::KLINGELN.load(SeqCst), uhr::SCHLUMMER.load(SeqCst)), (0, 0), "und still");
    let _ = std::fs::remove_dir_all(&wurzel);
}
