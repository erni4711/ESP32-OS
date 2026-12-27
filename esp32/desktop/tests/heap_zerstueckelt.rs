//! Extremtest 7.12. (Guition, Szenario 157): nach den Speicher-Szenarien
//! war der System-Heap zerstückelt – 2,7 MB frei, grösster Block 1,3 MB.
//! Der Vorbehalt für die Dienste wurde vom grössten Block abgezogen; für
//! den Dateimanager blieb kein Fenster, obwohl kein Programm offen war
//! („Fenster: zu wenig Systemspeicher“). Jetzt zählt der Vorbehalt am
//! gesamten freien Heap: der Dateimanager öffnet, bei wirklich knappem
//! Heap endet er weiter sauber. Lauf 4: auch das Startmenü (Dienst) öffnet
//! bei zerstückeltem Heap, solange sein Puffer in den grössten Block passt.
#![cfg(target_pointer_width = "32")]
use desktop::gesten::Gesten;
use kern::KernAlloc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

const START: (i32, i32) = (40, 340);

fn bis(f: impl Fn() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(10), "Zeit abgelaufen: {was}");
        std::thread::sleep(Duration::from_millis(20));
        kern::aufraeumen();
    }
}

fn offen(name: &str) -> bool {
    kern::liste().iter().any(|p| p.name == name)
}

#[test]
fn dateimanager_bei_zerstueckeltem_heap() {
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2000));
    let _ = kern::neue_abstuerze();

    // Lage am Board: grösster Block 1312 KB, gesamt 2773 KB frei
    kern::grafik::TEST_SYSTEM_FREI.store(1312 * 1024, Relaxed);
    kern::grafik::TEST_SYSTEM_GESAMT.store(2773 * 1024, Relaxed);
    let pid = kern::starte_name("dateimanager").unwrap();
    bis(|| kern::sys::fenster_liste().iter().any(|f| f.pid == pid), "Fenster des Dateimanagers");
    kern::aufraeumen();
    let a = kern::neue_abstuerze();
    assert!(a.is_empty(), "keine Abstürze: {a:?}");
    assert!(offen("dateimanager"), "Dateimanager offen");
    kern::beende(pid);
    bis(|| !offen("dateimanager"), "Dateimanager zu");

    // 25.12.: Es genügt, dass das Fenster in den grössten Block passt; die
    // Reserve darf woanders liegen
    // (Kalender: Fenster 301 KB; darunter startet gar kein Programm mehr)
    kern::grafik::TEST_SYSTEM_FREI.store(540 * 1024, Relaxed);
    let pid = kern::starte_name("kalender").unwrap();
    bis(|| kern::sys::fenster_liste().iter().any(|f| f.pid == pid), "Fenster des Kalenders");
    assert!(kern::neue_abstuerze().is_empty());
    kern::beende(pid);
    bis(|| !offen("kalender"), "Kalender zu");

    // wirklich knapp (gesamt kaum über dem Vorbehalt): sauber abgelehnt
    kern::grafik::TEST_SYSTEM_GESAMT.store(kern::grafik::RESERVE + kern::grafik::VORBEHALT_DIENSTE + 16 * 1024, Relaxed);
    kern::starte_name("dateimanager").unwrap();
    std::thread::sleep(Duration::from_millis(800));
    kern::aufraeumen();
    let a = kern::neue_abstuerze();
    assert!(a.iter().any(|(n, e)| *n == "dateimanager" && *e == kern::Ende::SpeicherVoll), "Dateimanager endet sauber: {a:?}");

    // Lauf 4: das Startmenü (Dienst) bei zerstückeltem Heap – grösster Block
    // 400 KB (Menü am PC 353 KB, am Board 298 KB), gesamt reichlich: das Menü
    // passt in den Block, die Reserve bleibt vom gesamten Heap (vorher:
    // Puffer plus Reserve am Stück verlangt → „@menu: Speicher voll“)
    kern::grafik::TEST_SYSTEM_FREI.store(400 * 1024, Relaxed);
    kern::grafik::TEST_SYSTEM_GESAMT.store(2048 * 1024, Relaxed);
    let mut g = Gesten::default();
    let mut t = 5000u64;
    g.schritt(t, [Some(START), None]);
    t += 100;
    g.schritt(t, [None, None]);
    for _ in 0..8 {
        t += 20;
        g.schritt(t, [None, None]);
        std::thread::sleep(Duration::from_millis(20));
    }
    bis(|| kern::liste().iter().any(|p| p.name == "@menu") && kern::sys::fenster_liste().iter().any(|f| kern::liste().iter().any(|p| p.name == "@menu" && p.pid == f.pid)), "Startmenü mit Fenster");
    kern::aufraeumen();
    let a = kern::neue_abstuerze();
    assert!(a.is_empty(), "keine Abstürze: {a:?}");

    kern::grafik::TEST_SYSTEM_FREI.store(usize::MAX, Relaxed);
    kern::grafik::TEST_SYSTEM_GESAMT.store(usize::MAX, Relaxed);
}
