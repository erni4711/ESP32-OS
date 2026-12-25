//! Z18 (Review 19.12.): zwei Meldungen (`@notify`) kurz nacheinander liegen
//! übereinander, nicht aufeinander. Vorher setzte die zweite die belegten
//! Plätze zurück, wenn die erste ihr Fenster noch nicht hatte.
use kern::{KernAlloc, sys};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

#[test]
fn zwei_meldungen_eigene_plaetze() {
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    // viele Durchgänge (Z71): beendete Meldungen, die der Kern noch nicht
    // aufgeräumt hatte, hielten ihren Platz – das traf vorher nur manchmal
    for _ in 0..300 {
        let a = kern::datei::starten("/sys/@notify", "'Erste Meldung' -d");
        let b = kern::datei::starten("/sys/@notify", "'Zweite Meldung' -d");
        assert!(a > 0 && b > 0, "gestartet: {a} {b}");
        let t = Instant::now();
        let lagen = loop {
            let l: Vec<(u32, i32)> = kern::fenster::mit_welt(|w| {
                w.slots.iter().flatten().filter(|f| f.pid == a as u32 || f.pid == b as u32).filter_map(|f| f.fenster.as_ref().filter(|fe| fe.titel.starts_with("@notify:")).map(|fe| (f.pid, fe.y))).collect()
            });
            if l.len() == 2 {
                break l;
            }
            assert!(t.elapsed() < Duration::from_secs(5), "zwei Meldungsfenster: {l:?}");
            std::thread::sleep(Duration::from_millis(5));
        };
        // gezeichnet (Titel gesetzt): die Lage steht
        assert_ne!(lagen[0].1, lagen[1].1, "eigene Plätze: {lagen:?}");
        // und zwar die obersten beiden, nicht immer tiefere
        assert!(lagen.iter().all(|l| l.1 <= 8 + 84), "Plätze wieder frei: {lagen:?}");
        // beide schliessen, dann gibt es wieder alle Plätze
        for p in [a, b] {
            kern::zwangsbeenden(p as u32, 2000);
        }
        let t = Instant::now();
        while sys::fenster_liste().iter().any(|f| f.pid == a as u32 || f.pid == b as u32) {
            assert!(t.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
