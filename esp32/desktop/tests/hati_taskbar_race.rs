#![cfg(all(feature = "hati", not(feature = "experimental-hati-eapps")))]

use kern::{KernAlloc, ProgrammEintrag, sys};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;
static STALL_TASKBAR: AtomicBool = AtomicBool::new(false);
static NOTIFIED: AtomicBool = AtomicBool::new(false);

fn delayed_taskbar() {
    sys::warten(if STALL_TASKBAR.load(Ordering::Relaxed) { 1000 } else { 50 });
    sys::maske(0x07);
    sys::fenster(1279, 760 << 16 | 39, 0x01_303030, 0, Some("delayed taskbar"));
    sys::fensterebene(2, u32::MAX, 1);
    loop {
        sys::warte_ereignis();
    }
}

fn notification() {
    NOTIFIED.store(true, Ordering::Relaxed);
}

static PROGRAMS: &[ProgrammEintrag] = &[
    ProgrammEintrag { name: "@taskbar", heap_kb: 256, stapel_kb: 48, start: delayed_taskbar },
    ProgrammEintrag { name: "@meldung", heap_kb: 256, stapel_kb: 48, start: notification },
    ProgrammEintrag { name: "hati", heap_kb: 512, stapel_kb: 48, start: desktop::hati::programm },
];

#[test]
fn preview_waits_for_delayed_taskbar_before_taking_fullscreen() {
    kern::init(&kern::PC, PROGRAMS);
    kern::fenster::bildschirm(1280, 800);
    let taskbar = kern::starte_name("@taskbar").unwrap();
    let preview = kern::starte_name("hati").unwrap();
    let start = Instant::now();
    loop {
        let visible = kern::fenster::mit_welt(|world| {
            let bar_ready = world.fenster_liste().iter().any(|f| f.pid == taskbar && f.ebene == 1);
            let panel_ready = world.fenster_liste().iter().any(|f| f.pid == preview && f.ebene == 1);
            if !bar_ready || !panel_ready {
                return false;
            }
            let Some(slot) = world.fenster_bei(640, 790) else { return false };
            assert_eq!(world.slots[slot].as_ref().unwrap().pid, preview, "taskbar covered the preview");
            true
        });
        if visible {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(8), "preview or delayed taskbar did not appear");
        std::thread::sleep(Duration::from_millis(20));
    }
    kern::sprache::setzen(kern::sprache::Sprache::Deutsch);
    sys::alle_neu_zeichnen();
    let start = Instant::now();
    while !sys::fenster_liste().iter().any(|f| f.pid == preview && f.titel == "HATi-Panel-Vorschau") {
        assert!(start.elapsed() < Duration::from_secs(8), "preview title did not change language");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(kern::beende(taskbar));
    let start = Instant::now();
    while kern::liste().iter().any(|p| p.pid == taskbar) {
        assert!(start.elapsed() < Duration::from_secs(8), "taskbar did not stop");
        std::thread::sleep(Duration::from_millis(20));
    }
    let taskbar = kern::starte_name("@taskbar").unwrap();
    let start = Instant::now();
    loop {
        let visible = kern::fenster::mit_welt(|world| {
            if !world.fenster_liste().iter().any(|f| f.pid == taskbar && f.ebene == 1) {
                return false;
            }
            world.fenster_bei(640, 790).and_then(|slot| world.slots[slot].as_ref()).is_some_and(|f| f.pid == preview)
        });
        if visible {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(8), "preview did not recover after taskbar restart");
        std::thread::sleep(Duration::from_millis(20));
    }

    assert!(kern::beende(preview));
    assert!(kern::beende(taskbar));
    let start = Instant::now();
    while kern::liste().iter().any(|p| p.pid == preview || p.pid == taskbar) {
        assert!(start.elapsed() < Duration::from_secs(8), "programs did not stop");
        std::thread::sleep(Duration::from_millis(20));
    }

    STALL_TASKBAR.store(true, Ordering::Relaxed);
    let taskbar = kern::starte_name("@taskbar").unwrap();
    let preview = kern::starte_name("hati").unwrap();
    let start = Instant::now();
    while !NOTIFIED.load(Ordering::Relaxed) {
        assert!(start.elapsed() < Duration::from_secs(8), "missing taskbar failure notification");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(sys::fenster_liste().iter().all(|f| f.pid != preview), "preview appeared over an unready taskbar");
    assert!(kern::beende(taskbar));
}
