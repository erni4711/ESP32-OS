//! `sys::grund_steht`: Beim ganzen Aufbau füllten viele Programme ihren Grund
//! Stück für Stück ein zweites Mal. Ausgelassen wird das nur dort, wo seit
//! `sys::fenster` niemand gemalt hat, und nur bis zum Ende dieses Bilds.

use kern::{KernAlloc, ProgrammEintrag, sys};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

static FERTIG: AtomicBool = AtomicBool::new(false);
static FALSCH: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Ganzer Arbeitsbereich, links oben, rechts unten.
const ALLES: (i32, i32, i32, i32) = (0, 0, 300, 200);
const OBEN: (i32, i32, i32, i32) = (0, 0, 60, 60);
const UNTEN: (i32, i32, i32, i32) = (200, 120, 60, 60);

#[track_caller]
fn soll(wann: &str, alles: bool, oben: bool, unten: bool) {
    let ist = [ALLES, OBEN, UNTEN].map(sys::grund_steht);
    if ist != [alles, oben, unten] {
        FALSCH.lock().unwrap().push(format!("{wann}: {ist:?}"));
    }
}

fn fenster() {
    sys::fenster(20 << 16 | 399, 20 << 16 | 299, 0x33 << 24 | 0xF0F0F0, 0, Some("Grund"));
}

fn programm() {
    soll("ohne Fenster", false, false, false);
    for runde in 0..2 {
        sys::neuzeichnen(1);
        fenster();
        soll("frisch", true, true, true);
        sys::malen(|_| soll("nichts gemalt", true, true, true));
        sys::malen(|z| z.rechteck(10, 10, 20, 20, 0x3070C0));
        soll("links oben gemalt", false, false, true);
        sys::malen(|_| soll("mitten im Malen", false, false, true));
        // ein Teil mitten im Ganzen gehört dazu
        sys::neuzeichnen(3);
        soll("im Teil", false, false, true);
        sys::neuzeichnen(2);
        // (Knöpfe ohne eigenes Aussehen malen nichts)
        sys::knopf(200 << 16 | 40, 120 << 16 | 20, 0x4000_0000 | 7, 0);
        soll("Fläche zum Antippen", false, false, true);
        // mehr Stellen, als er sich einzeln merkt
        for i in 0..20 {
            sys::malen(|z| z.rechteck(i % 5 * 9, 64 + i / 5 * 9, 1, 1, 0xFFFFFF));
        }
        soll("viele Stellen", false, false, true);
        sys::knopf(200 << 16 | 40, 120 << 16 | 20, 8, 0x3070C0);
        soll("Knopf gemalt", false, false, false);
        fenster();
        soll("neu gefüllt", true, true, true);
        // (nur verschoben: dasselbe Bild)
        sys::fenster_bewegen(24, -1, -1, -1);
        soll("verschoben", true, true, true);
        sys::fenster_bewegen(-1, -1, 379 - runde, -1);
        soll("neue Grösse", false, false, false);
        // (dieselbe noch einmal ändert nichts, holt den Grund aber nicht zurück)
        sys::fenster_bewegen(-1, -1, 379 - runde, -1);
        soll("neue Grösse", false, false, false);
        sys::neuzeichnen(2);
        soll("Bild fertig", false, false, false);
        sys::neuzeichnen(3);
        soll("nur ein Teil neu", false, false, false);
        sys::neuzeichnen(2);
    }
    FERTIG.store(true, SeqCst);
    loop {
        sys::warte_ereignis_max(100);
    }
}

static PROGRAMME: [ProgrammEintrag; 1] = [ProgrammEintrag { name: "grund", heap_kb: 256, bild_kb: 0, stapel_kb: 64, start: programm }];

#[test]
fn grund_steht_bis_jemand_malt() {
    kern::init(&kern::PC, &PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::starte_name("grund").unwrap();
    let t = Instant::now();
    while !FERTIG.load(SeqCst) {
        assert!(t.elapsed() < Duration::from_secs(20), "wird nicht fertig");
        std::thread::sleep(Duration::from_millis(5));
    }
    let falsch = FALSCH.lock().unwrap();
    assert!(falsch.is_empty(), "{falsch:#?}");
}
