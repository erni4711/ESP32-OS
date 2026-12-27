//! Ein Systemfenster (Tastatur, Menü, Meldung) wählt seine Ebene, bevor es
//! entsteht: Das vordere Fenster behält dabei den Fokus – sein Rahmen
//! wechselte sonst kurz auf „inaktiv“ und zurück –, und das Systemfenster
//! malt nur einmal, gleich in den richtigen Farben.
//!
//! Ein gewöhnliches Fenster davor nimmt den Fokus; der Rahmen dahinter wird
//! gleich danach inaktiv gezeichnet.

use kern::{KernAlloc, ProgrammEintrag, sys};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::SeqCst};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

static BILDER: AtomicU32 = AtomicU32::new(0);
static LOS: AtomicBool = AtomicBool::new(false);

fn malen(ebx: u32, ecx: u32, titel: Option<&str>) {
    sys::neuzeichnen(1);
    sys::fenster(ebx, ecx, if titel.is_some() { 0x33_C0C0C0 } else { 0x01_C0C0C0 }, 0, titel);
    sys::neuzeichnen(2);
}

fn programm(ebx: u32, ecx: u32, titel: &str) {
    loop {
        if sys::warte_ereignis() == 1 {
            malen(ebx, ecx, Some(titel));
        }
    }
}

fn hinten() {
    programm(20 << 16 | 249, 20 << 16 | 199, "Hinten");
}

fn vorn() {
    programm(300 << 16 | 249, 20 << 16 | 199, "Vorn");
}

fn oben() {
    sys::maske(1);
    while !LOS.load(SeqCst) {
        sys::warten(1);
    }
    sys::fensterebene(2, u32::MAX, 1);
    loop {
        if sys::warte_ereignis() == 1 {
            malen(100 << 16 | 299, 230 << 16 | 99, None);
            BILDER.fetch_add(1, SeqCst);
        }
    }
}

static PROGRAMME: [ProgrammEintrag; 3] = [
    ProgrammEintrag { name: "hinten", heap_kb: 256, bild_kb: 0, stapel_kb: 64, start: hinten },
    ProgrammEintrag { name: "vorn", heap_kb: 256, bild_kb: 0, stapel_kb: 64, start: vorn },
    ProgrammEintrag { name: "@oben", heap_kb: 256, bild_kb: 0, stapel_kb: 64, start: oben },
];

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(5), "Zeitüberschreitung: {was}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn aktiv() -> Option<String> {
    sys::fenster_liste().into_iter().find(|f| f.aktiv).map(|f| f.titel)
}

/// Titelleiste des Fensters bei (`x`, 20).
fn leiste(x: usize) -> Vec<u32> {
    let (w, _, px) = sys::foto();
    (24..36).flat_map(|y| px[y * w + x..y * w + x + 250].to_vec()).collect()
}

#[test]
fn systemfenster_nimmt_den_fokus_nicht() {
    kern::init(&kern::PC, &PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 1).unwrap();
    kern::starte_name("hinten").unwrap();
    bis(|| aktiv().as_deref() == Some("Hinten"), "erstes Fenster");
    std::thread::sleep(Duration::from_millis(300));
    let im_fokus = leiste(20);
    kern::starte_name("vorn").unwrap();
    bis(|| aktiv().as_deref() == Some("Vorn"), "zweites Fenster");
    bis(|| leiste(20) != im_fokus, "Rahmen dahinter ist inaktiv");

    kern::starte_name("@oben").unwrap();
    std::thread::sleep(Duration::from_millis(200));
    LOS.store(true, SeqCst);
    let t = Instant::now();
    while t.elapsed() < Duration::from_millis(500) {
        assert_eq!(aktiv().as_deref(), Some("Vorn"), "das vordere Fenster verliert den Fokus");
    }
    assert_eq!(BILDER.load(SeqCst), 1, "das Systemfenster malt genau einmal");
}
