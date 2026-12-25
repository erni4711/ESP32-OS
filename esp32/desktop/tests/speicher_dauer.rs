//! Dauerprobe 23.12. (Guition): viele verschiedene Programme nacheinander.
//! Die Taskleiste hob das Symbol jedes Programms auf, nach etwa 35 war ihr
//! Heap voll und sie stürzte ab. Der gemeinsame Zwischenspeicher der Symbole
//! belegte bis zu 0,5 MB, die dann einem weiteren Fenster fehlten.
use kern::KernAlloc;
use kern::grafik::{RESERVE, TEST_SYSTEM_FREI, TEST_SYSTEM_GESAMT, VORBEHALT_DIENSTE};
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(10), "Zeitüberschreitung: {was}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn leiste() -> (u32, usize, usize) {
    kern::liste().iter().find(|p| p.name == "@taskbar").map(|p| (p.pid, p.heap_belegt / 1024, p.heap_spitze / 1024)).expect("Taskleiste läuft")
}

#[test]
fn viele_programme_nacheinander() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_speicher_dauer_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::datei::einhaengen("/sys", &wurzel);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    desktop::konfig::laden();
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    bis(|| kern::liste().iter().any(|p| p.name == "@taskbar"), "Taskleiste");
    let anfang = leiste();
    // jedes eigene Programm einmal (die Spiele starten das Gerät neu; durch
    // C-Programme kann der PC das Zwangsbeenden nicht abwickeln)
    let namen: Vec<&'static str> = desktop::shell::anwendungen()
        .iter()
        .map(|a| a.programm)
        .filter(|n| desktop::PROGRAMME.iter().any(|e| e.name == *n) && !["browser", "shell", "matrix", "netz_laden", "http_tcp_demo", "absturz_test", "passwordgen", "thashview"].contains(n) && !n.ends_with("_demo") && !n.starts_with("basic"))
        .collect();
    println!("{} Programme", namen.len());
    assert!(namen.len() > 25);
    for n in &namen {
        kern::starte_name(n).unwrap();
        bis(|| kern::sys::fenster_liste().iter().any(|f| kern::liste().iter().any(|p| p.pid == f.pid && p.name == *n)), n);
        std::thread::sleep(Duration::from_millis(150));
        for p in kern::liste().iter().filter(|p| p.name == *n) {
            kern::zwangsbeenden(p.pid, 2000);
        }
        kern::aufraeumen();
    }
    let ende = leiste();
    println!("Taskleiste: {anfang:?} → {ende:?}");
    assert_eq!(anfang.0, ende.0, "Taskleiste neu gestartet: {:?}", kern::neue_abstuerze());
    assert!(ende.1 < 150 && ende.2 < 220, "Heap der Taskleiste: {ende:?}");

    // Speicher knapp: die gemerkten Symbole gehen, bevor ein Fenster
    // scheitert – gerade benutzte bleiben
    let da = |i: usize| desktop::shell::gemerktes(i, 40, |_| ()).is_some();
    let schluessel = [700_001usize, 700_002];
    let bild = || kolibri::dekoder::Rgba { w: 40, h: 40, px: vec![0; 1600], delay: 0 };
    desktop::shell::gemerkt(schluessel[0], 40, bild);
    std::thread::sleep(Duration::from_millis(2300));
    desktop::shell::gemerkt(schluessel[1], 40, bild);
    let _ = kern::neue_abstuerze();
    TEST_SYSTEM_FREI.store(700 * 1024, Relaxed);
    TEST_SYSTEM_GESAMT.store(RESERVE + VORBEHALT_DIENSTE + 16 * 1024, Relaxed);
    kern::starte_name("kalender").unwrap();
    bis(|| kern::neue_abstuerze().iter().any(|(n, e)| *n == "kalender" && *e == kern::Ende::SpeicherVoll), "Kalender endet sauber");
    TEST_SYSTEM_FREI.store(usize::MAX, Relaxed);
    TEST_SYSTEM_GESAMT.store(usize::MAX, Relaxed);
    assert!(!da(schluessel[0]), "altes Symbol geräumt");
    assert!(da(schluessel[1]), "eben benutztes Symbol bleibt");
    std::fs::remove_dir_all(&wurzel).ok();
}
