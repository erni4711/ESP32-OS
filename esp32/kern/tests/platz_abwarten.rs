//! Ein Fenster braucht Platz, den ein Programm gerade noch belegt, das schon
//! enden soll (Waveshare 28.12.: Der PDF-Betrachter las noch von der Karte,
//! da endete der Umrechner mit „Speicher voll“). Es wartet kurz darauf.
use kern::grafik::{TEST_SYSTEM_FREI, TEST_SYSTEM_GESAMT};
use kern::{KernAlloc, Plattform, ProgrammEintrag, bereichspool as pool, sys};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

const KB: usize = 1024;
static LIEST: AtomicBool = AtomicBool::new(false);
/// So lange liest es noch.
static LESEN_US: AtomicU64 = AtomicU64::new(0);
static OFFEN: AtomicBool = AtomicBool::new(false);

/// Hält seinen Speicher fest und fragt lange nicht, ob es enden soll.
fn traege() {
    let voll = std::hint::black_box(vec![1u8; 3600 * KB]);
    LIEST.store(true, Relaxed);
    // (weit unter der Sekunde, die ein Fenster wartet: Unter Last dauert es länger)
    std::thread::sleep(Duration::from_micros(LESEN_US.load(Relaxed)));
    drop(voll);
    // (lange genug, dass der Test es beendet, ehe es von selbst endet)
    sys::warten(300);
}

fn neu() {
    sys::fenster(639, 383, 0x13FF_FFFF, 0, Some("Neu"));
    sys::warten(1);
    OFFEN.store(true, Relaxed);
}

static PROGRAMME: &[ProgrammEintrag] = &[
    ProgrammEintrag { name: "traege", heap_kb: 3900, bild_kb: 0, stapel_kb: 48, start: traege },
    ProgrammEintrag { name: "neu", heap_kb: 256, bild_kb: 0, stapel_kb: 48, start: neu },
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

#[test]
fn fenster_wartet_auf_endendes_programm() {
    kern::init(&BOARD, PROGRAMME);
    kern::mass::display_setzen(kern::mass::Mass::ZWEI);
    TEST_SYSTEM_FREI.store(200 * KB, Relaxed);
    TEST_SYSTEM_GESAMT.store(2000 * KB, Relaxed);
    let speicher = Vec::leak(vec![0u8; 5400 * KB]);
    pool::anlegen(speicher.as_ptr() as usize, speicher.len());
    // Einmal lange, dann oft kurz: Sein Bereich wird irgendwann frei, während
    // das Fenster entsteht – auch genau zwischen Versuch und Nachsehen
    for i in 0..150u64 {
        LESEN_US.store(if i == 0 { 150_000 } else { i * 37 % 1500 }, Relaxed);
        LIEST.store(false, Relaxed);
        OFFEN.store(false, Relaxed);
        let alt = kern::starte_name("traege").expect("traege");
        bis(|| LIEST.load(Relaxed), "traege hält den Speicher");
        assert!(kern::beende(alt));
        let p = kern::starte_name("neu").expect("neu startet");
        bis(|| kern::ende_von(p).is_some(), "neu endet");
        assert!(OFFEN.load(Relaxed), "Runde {i}: das Fenster ging auf: {:?}, Pool {:?}", kern::ende_von(p), pool::stand());
        // (der nächste Durchgang beginnt wieder mit leerem Pool)
        bis(|| pool::stand().is_some_and(|s| s.1 > 5000 * KB), "alles wieder frei");
    }
}
