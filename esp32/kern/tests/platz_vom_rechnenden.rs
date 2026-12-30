//! Ein Fenster braucht Platz, den ein grosses Programm frei hat, mit dem es
//! aber gerade rechnet (Waveshare 30.12.: „Bilder“ rechnete seine Vorschauen,
//! 5 s nach dem Start ging „News“ auf und endete mit „Speicher voll“). Es
//! wartet darauf, und das Programm lässt ihm zwischen zwei Bildern den Vortritt.
use kern::grafik::{TEST_SYSTEM_FREI, TEST_SYSTEM_GESAMT};
use kern::{KernAlloc, Plattform, ProgrammEintrag, bereichspool as pool, sys};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

const KB: usize = 1024;
static RECHNET: AtomicBool = AtomicBool::new(false);
static OFFEN: AtomicBool = AtomicBool::new(false);
/// So lange rechnet es an einem Bild.
static BILD_US: AtomicU64 = AtomicU64::new(0);
static BILDER: AtomicU64 = AtomicU64::new(0);

/// Wie der Bildbetrachter: ein Bild nach dem anderen, dazwischen kaum Pause.
fn bilder() {
    sys::fenster(99, 99, 0x13FF_FFFF, 0, Some("Bilder"));
    sys::speicher_behalten(|| {
        loop {
            let frei = sys::programm_speicher_groesster_block().unwrap();
            RECHNET.store(true, Relaxed);
            std::thread::sleep(Duration::from_micros(BILD_US.load(Relaxed)));
            // (was eben frei war, ist es noch)
            drop(std::hint::black_box(vec![1u8; frei]));
            BILDER.fetch_add(1, Relaxed);
            sys::warte_ereignis_max(1);
        }
    });
}

fn neu() {
    sys::fenster(639, 383, 0x13FF_FFFF, 0, Some("Neu"));
    sys::warten(1);
    OFFEN.store(true, Relaxed);
}

static PROGRAMME: &[ProgrammEintrag] = &[
    ProgrammEintrag { name: "bilder", heap_kb: 5400, bild_kb: 0, stapel_kb: 48, start: bilder },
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
        assert!(t.elapsed() < Duration::from_secs(12), "Zeitüberschreitung: {was}; {:?}; {:?}", pool::stand(), kern::neue_abstuerze());
        std::thread::sleep(Duration::from_millis(3));
        kern::aufraeumen();
    }
}

#[test]
fn fenster_wartet_auf_rechnendes_programm() {
    kern::init(&BOARD, PROGRAMME);
    kern::mass::display_setzen(kern::mass::Mass::ZWEI);
    TEST_SYSTEM_FREI.store(200 * KB, Relaxed);
    TEST_SYSTEM_GESAMT.store(2000 * KB, Relaxed);
    let speicher = Vec::leak(vec![0u8; 8200 * KB]);
    pool::anlegen(speicher.as_ptr() as usize, speicher.len());
    // Einmal ein langes Bild, dann kurze: Die Pause dazwischen ist winzig
    for i in 0..40u64 {
        BILD_US.store(if i == 0 { 900_000 } else { 2_000 + i * 997 % 30_000 }, Relaxed);
        RECHNET.store(false, Relaxed);
        OFFEN.store(false, Relaxed);
        let b = kern::starte_name("bilder").expect("bilder");
        bis(|| RECHNET.load(Relaxed), "bilder rechnet");
        // (andere Fenster belegen den Rest bis auf 1 MB)
        let n = pool::stand().unwrap().1 - 1024 * KB;
        let andere = pool::bereich_holen(n).unwrap();
        let p = kern::starte_name("neu").expect("neu startet");
        bis(|| kern::ende_von(p).is_some(), "neu endet");
        assert!(OFFEN.load(Relaxed), "Runde {i}: das Fenster ging auf: {:?}, Pool {:?}", kern::ende_von(p), pool::stand());
        // … und das andere rechnet danach weiter
        let vorher = BILDER.load(Relaxed);
        bis(|| BILDER.load(Relaxed) > vorher + 1, "bilder rechnet weiter");
        assert!(kern::ende_von(b).is_none() && kern::neue_abstuerze().is_empty());
        kern::beende(b);
        assert!(pool::bereich_frei(andere, n));
        bis(|| pool::stand().is_some_and(|s| s.1 > 7800 * KB), "alles wieder frei");
    }
}
