//! Ein sehr langer Text in der Zwischenablage: Ein Programm, in dessen Heap
//! er nicht passt, bekommt keinen Text und läuft weiter. Es endete auf der
//! Stelle, und die Kopie im Speicher des Systems blieb bis zum Neustart.
use core::sync::atomic::{AtomicU32, Ordering::SeqCst};
use kern::{Ende, KernAlloc, Plattform, ProgrammEintrag, sys};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

static BOARD: Plattform = Plattform { panik_beendet_task: true, ..kern::PC };
/// Was das Programm bekam: 1 + Länge in Byte, 1 = nichts.
static BEKAM: AtomicU32 = AtomicU32::new(0);

fn einfuegen() {
    let t = sys::ablage_text();
    BEKAM.store(1 + t.map_or(0, |t| t.len() as u32), SeqCst);
}

static P: &[ProgrammEintrag] = &[ProgrammEintrag { name: "einfuegen", heap_kb: 256, bild_kb: 0, stapel_kb: 128, start: einfuegen }];

/// Text ablegen, einfügen lassen: (Ende, bekommen, Zuwachs im System in KB).
fn mit(ablegen: impl FnOnce()) -> (Option<Ende>, u32, isize) {
    ablegen();
    BEKAM.store(0, SeqCst);
    let vorher = kern::system_belegt();
    let p = kern::starte_name("einfuegen").unwrap();
    let t = Instant::now();
    while kern::ende_von(p).is_none() {
        assert!(t.elapsed() < Duration::from_secs(5), "endet nicht");
        std::thread::sleep(Duration::from_millis(5));
    }
    std::thread::sleep(Duration::from_millis(100));
    kern::aufraeumen();
    (kern::ende_von(p), BEKAM.load(SeqCst), (kern::system_belegt() - vorher) / 1024)
}

#[test]
fn langer_text_beendet_kein_kleines_programm() {
    kern::init(&BOARD, P);
    kern::TEST_OHNE_ABWICKELN.store(true, SeqCst);
    let kurz = mit(|| sys::ablage_text_setzen("Grüezi"));
    assert_eq!((kurz.0, kurz.1), (Some(Ende::Normal), 1 + 7), "kurzer Text");
    // UTF-8, dann mit einem Byte, das keines ist (das wächst beim Umwandeln)
    let lang = "x".repeat(600 * 1024);
    let mut kaputt = [&[0u8; 12][..], &vec![b'x'; 60 * 1024]].concat();
    kaputt[12] = 0xFC;
    for (was, r) in [("600 KB", mit(|| sys::ablage_text_setzen(&lang))), ("60 KB, kein UTF-8", mit(|| _ = sys::ablage(2, 0, &kaputt)))] {
        println!("{was}: {r:?}");
        assert_eq!((r.0, r.1), (Some(Ende::Normal), 1), "{was}: kein Text, das Programm lebt");
        assert!(r.2 < 100, "{was}: {} KB blieben im System", r.2);
    }
}
