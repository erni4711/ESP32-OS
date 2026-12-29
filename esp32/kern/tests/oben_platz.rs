//! Ein kleines Programm legt sich oben zu den anderen, auch wenn der Speicher
//! voll ist und dort Bilder liegen: Sie rücken hinab, und was verdeckt ist,
//! wird dafür gepackt. (Waveshare 28.12.: „Dateien“ lag mitten im Speicher,
//! und der Browser startete deshalb nur noch klein oder gar nicht.)
use kern::grafik::{TEST_SYSTEM_FREI, TEST_SYSTEM_GESAMT};
use kern::{KernAlloc, Plattform, ProgrammEintrag, bereichspool as pool, sys};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

const KB: usize = 1024;
/// So viele Fenster über den ganzen Schirm sind schon offen.
const FENSTER: usize = 5;
static LOS: AtomicBool = AtomicBool::new(false);
static OFFEN: AtomicUsize = AtomicUsize::new(0);
/// Zuletzt geholter Bereich.
static BEREICH: AtomicUsize = AtomicUsize::new(0);

static BOARD: Plattform = Plattform {
    bereich_holen: |n| {
        let p = pool::bereich_holen(n);
        BEREICH.store(p.unwrap_or(0), SeqCst);
        p.map_or(core::ptr::null_mut(), |a| a as *mut u8)
    },
    bereich_frei: |p, n| assert!(pool::bereich_frei(p as usize, n)),
    ..kern::PC
};

fn bild() {
    while !LOS.load(SeqCst) {
        std::thread::sleep(Duration::from_millis(1));
    }
    sys::fenster(639, 359, 0x33FF_FFFF, 0, Some("Bild"));
    sys::neuzeichnen(2);
    OFFEN.fetch_add(1, SeqCst);
    klein()
}

fn klein() {
    loop {
        sys::warte_ereignis_max(10);
    }
}

static PROGRAMME: &[ProgrammEintrag] = &[
    ProgrammEintrag { name: "bild", heap_kb: 128, bild_kb: 0, stapel_kb: 48, start: bild },
    ProgrammEintrag { name: "klein", heap_kb: 1700, bild_kb: 0, stapel_kb: 48, start: klein },
];

#[test]
fn oben_bei_den_anderen_auch_wenn_es_voll_ist() {
    kern::mass::display_setzen(kern::mass::Mass::ZWEI);
    kern::init(&BOARD, PROGRAMME);
    // Im Heap des Systems ist wenig: Fenster liegen im Pool
    TEST_SYSTEM_FREI.store(200 * KB, SeqCst);
    TEST_SYSTEM_GESAMT.store(2000 * KB, SeqCst);
    kern::fenster::bildschirm(640, 360);
    let speicher = Vec::leak(vec![0u8; (FENSTER * 2000 + 700) * KB]);
    let anfang = speicher.as_ptr() as usize;
    pool::anlegen(anfang, speicher.len());
    // Erst alle Bereiche, dann die Bilder: Sie füllen den Platz darunter
    for _ in 0..FENSTER {
        kern::starte_name("bild").unwrap();
    }
    LOS.store(true, SeqCst);
    let t = Instant::now();
    while OFFEN.load(SeqCst) < FENSTER {
        assert!(t.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(5));
    }
    println!("vorher {}", pool::karte());
    kern::starte_name("klein").unwrap();
    let (karte, bei) = (pool::karte(), (BEREICH.load(SeqCst) - anfang) / KB);
    println!("nach dem Start {karte}, klein bei {bei}");
    // Über ihm liegen nur Programme, kein Bild und nichts Freies
    let darueber: Vec<&str> = karte.split_whitespace().filter(|s| s.split(['S', '-']).next().and_then(|a| a.parse().ok()).is_some_and(|a: usize| a > bei)).collect();
    assert!(darueber.is_empty(), "über ihm {darueber:?}");
}
