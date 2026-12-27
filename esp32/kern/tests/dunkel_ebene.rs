//! Review Z53: Das dunkle Design färbt nur Fenster der Ebene 0 um. Setzt
//! ein Programm seine Ebene erst nach dem ersten Zeichnen (Taskleiste,
//! Sperre), zeigte das erste Bild umgefärbte Farben, bis es von selbst neu
//! zeichnete. Der Kern verlangt beim Ebenenwechsel ein Neuzeichnen.

use kern::{KernAlloc, ProgrammEintrag, sys};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// Anzahl der Neuzeichnen-Ereignisse.
static BILDER: AtomicU32 = AtomicU32::new(0);

fn zeichnen() {
    sys::neuzeichnen(1);
    sys::fenster(20 << 16 | 199, 20 << 16 | 99, 0x00_C0C0C0, 0, None);
    sys::neuzeichnen(2);
}

/// Zeichnet, setzt danach Ebene 1 und zeichnet bei jedem Ereignis 1 neu.
fn oben() {
    zeichnen();
    BILDER.fetch_add(1, Ordering::SeqCst);
    sys::fensterebene(2, u32::MAX, 1);
    loop {
        if sys::warte_ereignis() == 1 {
            zeichnen();
            BILDER.fetch_add(1, Ordering::SeqCst);
        }
    }
}

static PROGRAMME: [ProgrammEintrag; 1] = [ProgrammEintrag { name: "oben", heap_kb: 256, bild_kb: 0, stapel_kb: 64, start: oben }];

fn pixel(x: usize, y: usize) -> u32 {
    let (w, _, px) = sys::foto();
    px[y * w + x] & 0xFF_FFFF
}

#[test]
fn ebenenwechsel_zeichnet_ohne_umfaerben() {
    kern::init(&kern::PC, &PROGRAMME);
    kern::fenster::bildschirm(400, 300);
    kern::dunkel::AN.store(true, Ordering::SeqCst);
    kern::starte_name("oben").unwrap();
    let t = Instant::now();
    while BILDER.load(Ordering::SeqCst) < 2 {
        assert!(t.elapsed() < Duration::from_secs(5), "kein zweites Bild nach dem Ebenenwechsel");
        std::thread::sleep(Duration::from_millis(10));
    }
    std::thread::sleep(Duration::from_millis(200));
    // Ebene 1: eigene Farbe, nicht umgefärbt
    // (RGB565: 0xC0C0C0 wird 0xC6C3C6; umgefärbt wäre es dunkel)
    let p = pixel(100, 60);
    assert!(p >> 16 & 255 > 0xB0 && p & 255 > 0xB0, "umgefärbt: {p:06x}");
}
