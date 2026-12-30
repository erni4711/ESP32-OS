//! Fehlt für ein Fenster der Speicher, räumt der Kern zuerst die
//! Zwischenspeicher (darunter `SPEICHER_KNAPP`) und versucht es noch
//! einmal – erst dann endet das Programm.
use kern::grafik::{RESERVE, TEST_SYSTEM_FREI, TEST_SYSTEM_GESAMT, VORBEHALT_DIENSTE};
use kern::{KernAlloc, ProgrammEintrag, sys};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

static GERUFEN: AtomicU32 = AtomicU32::new(0);
static OFFEN: AtomicU32 = AtomicU32::new(0);

/// Beim ersten Mal gibt es etwas zu räumen, danach nichts mehr.
fn raeumen() -> bool {
    if GERUFEN.fetch_add(1, Relaxed) != 0 {
        return false;
    }
    TEST_SYSTEM_GESAMT.store(4 << 20, Relaxed);
    true
}

fn programm() {
    sys::fenster(20 << 16 | 299, 20 << 16 | 199, 0x34_FFFFFF, 0, Some("Probe"));
    OFFEN.fetch_add(1, Relaxed);
    sys::warte_ereignis_max(1);
}

static PROGRAMME: &[ProgrammEintrag] = &[ProgrammEintrag { name: "probe", heap_kb: 128, bild_kb: 0, stapel_kb: 48, start: programm }];

fn lauf() -> bool {
    let vorher = OFFEN.load(Relaxed);
    let pid = kern::starte_name("probe").unwrap();
    let t = Instant::now();
    while kern::ende_von(pid).is_none() {
        assert!(t.elapsed() < Duration::from_secs(5), "Zeitüberschreitung");
        std::thread::sleep(Duration::from_millis(5));
    }
    kern::aufraeumen();
    kern::neue_abstuerze().is_empty() && OFFEN.load(Relaxed) == vorher + 1
}

#[test]
fn erst_raeumen_dann_aufgeben() {
    kern::init(&kern::PC, PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    assert!(kern::glas::SPEICHER_KNAPP.set(raeumen).is_ok());
    let knapp = || {
        TEST_SYSTEM_FREI.store(700 * 1024, Relaxed);
        TEST_SYSTEM_GESAMT.store(RESERVE + VORBEHALT_DIENSTE + 16 * 1024, Relaxed);
    };
    knapp();
    assert!(lauf(), "Fenster nach dem Räumen");
    assert_eq!(GERUFEN.load(Relaxed), 1);
    knapp();
    assert!(!lauf(), "nichts mehr zu räumen: das Programm endet");
    // (dreimal nachgesehen: Ein rechnendes Programm könnte eben Platz lassen)
    assert_eq!(GERUFEN.load(Relaxed), 1 + 3);
}
