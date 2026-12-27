//! Ein laufender Timer und das Schlummern überstehen einen Neustart (vor einem
//! Spiel, nach einem Update): Der Timer läuft in der Leiste weiter und
//! klingelt zur selben Sekunde.

use desktop::uhr;
use kern::{KernAlloc, sys};
use std::sync::atomic::Ordering::SeqCst;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(20), "{was}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn timer_laeuft_weiter() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_timer_{}", std::process::id()));
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    let ini = wurzel.join("settings/esp32os.ini");
    let ende = kern::zeit::unix() + 9;
    let schlummer = ende.div_euclid(60) + 8;
    std::fs::write(&ini, format!("[system]\nsetup=1\nstyle=0\nrunning={ende} 300 {schlummer}\n")).unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    bis(|| uhr::timer_stand().is_some_and(|(rest, dauer, laeuft)| laeuft && dauer == 300 && (1..=9).contains(&rest)), "Timer läuft weiter");
    bis(|| sys::fenster_liste().iter().any(|f| f.titel == "Clock" && f.minimiert), "in der Leiste");
    assert_eq!(uhr::SCHLUMMER.load(SeqCst), schlummer as u32);
    let t = uhr::naechstes_klingeln().expect("klingelt");
    assert!((t - ende).abs() <= 1, "zuerst der Timer: {t} statt {ende}");
    assert_eq!(uhr::KLINGELN.load(SeqCst), 0);
    bis(|| uhr::KLINGELN.load(SeqCst) == 2, "klingelt");
    assert!((kern::zeit::unix() - ende).abs() <= 1, "zur selben Sekunde");
    bis(|| sys::fenster_liste().iter().any(|f| f.titel == "Clock" && !f.minimiert), "Fenster da");
    // gilt nur einmal
    bis(|| !std::fs::read_to_string(&ini).unwrap().contains(&format!("running={ende}")), "vergessen");
    let _ = std::fs::remove_dir_all(&wurzel);
}
