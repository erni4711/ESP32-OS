//! K303: Ein Hardware-Fehler mitten in malloc oder free (der Heap des Programms
//! ist beschädigt, seine Sperre bleibt zu) beendet nur das Programm. Bis zum
//! 27.12. startete das ganze Gerät neu. Hält ein anderer Faden die Sperre,
//! bleibt es beim Neustart.

use kern::{Ende, KernAlloc, ProgrammEintrag};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::SeqCst};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

static NEBENFADEN: AtomicU32 = AtomicU32::new(0);
static ABGELEHNT: AtomicBool = AtomicBool::new(false);

fn mitten_in_malloc() {
    let _bleibt = vec![1u8; 40_000];
    // ein zweiter Faden, der weiter belegen will: Er wartet nicht für immer
    kern::faden_starten(64, Box::new(|| {
        NEBENFADEN.store(1, SeqCst);
        loop {
            kern::pruefe_ende();
            drop(std::hint::black_box(vec![7u8; 100]));
        }
    }))
    .expect("Nebenfaden");
    while NEBENFADEN.load(SeqCst) == 0 {
        std::thread::sleep(Duration::from_millis(1));
    }
    kern::prozess::heap_sperren_test();
    assert!(kern::hw_fehler_abfangen(7, 0x1234, 0xB, 0x5678), "nur dieses Programm");
    kern::hw_fehler_beenden()
}

fn ein_anderer_haelt() {
    let zu = Arc::new(AtomicBool::new(false));
    let z = zu.clone();
    // (sein Heap bleibt danach gesperrt: ohne Speicher weiter)
    kern::faden_starten(64, Box::new(move || {
        kern::prozess::heap_sperren_test();
        z.store(true, SeqCst);
        while !ABGELEHNT.load(SeqCst) {
            std::hint::spin_loop();
        }
        kern::hw_fehler_abfangen(7, 1, 2, 3);
        kern::hw_fehler_beenden()
    }))
    .expect("Nebenfaden");
    while !zu.load(SeqCst) {
        std::hint::spin_loop();
    }
    ABGELEHNT.store(!kern::hw_fehler_abfangen(7, 1, 2, 3), SeqCst);
    loop {
        kern::pruefe_ende();
        std::hint::spin_loop();
    }
}

fn danach() {
    drop(std::hint::black_box(vec![0u8; 100_000]));
}

fn ende(e: &'static ProgrammEintrag) -> Ende {
    let pid = kern::starte(e).expect(e.name);
    let t = Instant::now();
    loop {
        kern::aufraeumen();
        if let Some(e) = kern::ende_von(pid)
            && !kern::liste().iter().any(|p| p.pid == pid)
        {
            return e;
        }
        assert!(t.elapsed() < Duration::from_secs(20), "{} endet nicht", e.name);
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn nur_das_programm_endet() {
    static KAPUTT: ProgrammEintrag = ProgrammEintrag { name: "kaputt", heap_kb: 512, bild_kb: 0, stapel_kb: 256, start: mitten_in_malloc };
    static ANDERER: ProgrammEintrag = ProgrammEintrag { name: "anderer", heap_kb: 512, bild_kb: 0, stapel_kb: 256, start: ein_anderer_haelt };
    static DANACH: ProgrammEintrag = ProgrammEintrag { name: "danach", heap_kb: 512, bild_kb: 0, stapel_kb: 256, start: danach };
    kern::init(&kern::PC, &[]);
    for _ in 0..20 {
        NEBENFADEN.store(0, SeqCst);
        match ende(&KAPUTT) {
            Ende::Absturz(t) => assert!(t.contains("Store access fault") && t.contains("0x00001234"), "{t}"),
            e => panic!("{e:?}"),
        }
        assert!(matches!(ende(&DANACH), Ende::Normal));
    }
    assert!(matches!(ende(&ANDERER), Ende::Absturz(_)));
    assert!(ABGELEHNT.load(SeqCst), "der Faden, der die Sperre nicht hält");
    assert!(matches!(ende(&DANACH), Ende::Normal));
}
