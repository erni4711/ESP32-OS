//! Z119, Prüfung vom 23.12.: Programme und grosse Blöcke des Systems teilen
//! sich den Pool. (1) Ein Programm startet nicht mit dem Block, den es selbst
//! gleich belegt – sonst fehlte der Platz für sein Fenster, und es endete mit
//! „Speicher voll“. (2) Ein grosses startet dann kleiner. (3) Zwischenspeicher
//! im Pool weichen einem Programm, dem sein Bereich fehlt.
use kern::grafik::{TEST_SYSTEM_FREI, TEST_SYSTEM_GESAMT};
use kern::{KernAlloc, Plattform, ProgrammEintrag, bereichspool as pool, sys};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

const KB: usize = 1024;
static WEITER: AtomicBool = AtomicBool::new(false);

fn programm() {
    while !WEITER.load(Relaxed) {
        sys::warten(1);
    }
}

static PROGRAMME: &[ProgrammEintrag] = &[
    ProgrammEintrag { name: "klein", heap_kb: 512, bild_kb: 0, stapel_kb: 48, start: programm },
    ProgrammEintrag { name: "mittel", heap_kb: 3700, bild_kb: 0, stapel_kb: 48, start: programm },
    ProgrammEintrag { name: "gross", heap_kb: 7700, bild_kb: 0, stapel_kb: 48, start: programm },
];

static BOARD: Plattform = Plattform {
    bereich_holen: |n| pool::bereich_holen(n).map_or(core::ptr::null_mut(), |a| a as *mut u8),
    bereich_frei: |p, n| assert!(pool::bereich_frei(p as usize, n)),
    ..kern::PC
};

fn bis(f: impl Fn() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(5), "Zeitüberschreitung: {was}");
        std::thread::sleep(Duration::from_millis(5));
        kern::aufraeumen();
    }
}

/// Fertiges Glas o. Ä. im Pool, das bei Bedarf weicht.
static VORRAT: Mutex<Vec<u8>> = Mutex::new(Vec::new());

fn raeumen() -> bool {
    kern::kern_abschnitt(|| !std::mem::take(&mut *VORRAT.lock().unwrap()).is_empty())
}

#[test]
fn programme_und_system_teilen_den_pool() {
    kern::init(&BOARD, PROGRAMME);
    TEST_SYSTEM_FREI.store(300 * KB, Relaxed);
    TEST_SYSTEM_GESAMT.store(2000 * KB, Relaxed);
    let speicher = Vec::leak(vec![0u8; 8000 * KB]);
    pool::anlegen(speicher.as_ptr() as usize, speicher.len());
    // zuerst ist die Hälfte belegt
    let halb = pool::bereich_holen(4000 * KB).unwrap();
    let leer = pool::stand().unwrap();

    // (1) danach blieben 250 KB: kein Fenster hätte mehr Platz
    assert!(kern::starte_name("mittel").is_err(), "Start ohne Platz für ein Fenster");
    assert_eq!(pool::stand().unwrap(), leer, "Bereich zurückgegeben");
    let p = kern::starte_name("klein").expect("klein passt");
    assert!(kern::system_frei() >= 512 * KB);
    WEITER.store(true, Relaxed);
    bis(|| kern::ende_von(p).is_some() && pool::stand().unwrap() == leer, "klein beendet");
    WEITER.store(false, Relaxed);

    // im gesunden Heap des Systems ist genug Platz für das Fenster
    TEST_SYSTEM_FREI.store(3000 * KB, Relaxed);
    let p = kern::starte_name("mittel").expect("Fenster passt in den Heap");
    WEITER.store(true, Relaxed);
    bis(|| kern::ende_von(p).is_some() && pool::stand().unwrap() == leer, "mittel beendet");
    WEITER.store(false, Relaxed);

    // (3) 600 KB Glas im Pool: es weicht dem Programm
    TEST_SYSTEM_FREI.store(300 * KB, Relaxed);
    kern::kern_abschnitt(|| *VORRAT.lock().unwrap() = vec![1; 600 * KB]);
    assert!(pool::stand().unwrap().2 >= 600 * KB, "Glas im Pool");
    let _ = kern::glas::SPEICHER_KNAPP.set(raeumen);
    TEST_SYSTEM_FREI.store(3000 * KB, Relaxed);
    let p = kern::starte_name("mittel").expect("das Glas weicht");
    assert!(VORRAT.lock().unwrap().is_empty());
    WEITER.store(true, Relaxed);
    bis(|| kern::ende_von(p).is_some() && pool::stand().unwrap() == leer, "mittel beendet");
    WEITER.store(false, Relaxed);

    // (2) ein grosses Programm nimmt nur so viel, dass ein Fenster bleibt
    TEST_SYSTEM_FREI.store(300 * KB, Relaxed);
    assert!(pool::bereich_frei(halb, 4000 * KB));
    let p = kern::starte_name("gross").expect("kleiner");
    let rest = pool::stand().unwrap().1;
    assert!((512 * KB..1024 * KB).contains(&rest), "Rest {} KB", rest / KB);
    WEITER.store(true, Relaxed);
    bis(|| kern::ende_von(p).is_some(), "gross beendet");
    assert!(kern::neue_abstuerze().is_empty());
}
