//! Ein grosses Programm startet auch, wenn das Bild eines Fensters, das dafür
//! klein werden muss, fast eine Sekunde lang besetzt ist. (Waveshare 28.12.:
//! Der Browser gab nach 0,5 s auf und meldete „zu wenig Speicher“, in einem von
//! 14 Starts neben Dateien und Uhr.)
use kern::grafik::{TEST_SYSTEM_FREI, TEST_SYSTEM_GESAMT};
use kern::{KernAlloc, Plattform, ProgrammEintrag, bereichspool as pool, sys};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

const KB: usize = 1024;
static OFFEN: AtomicBool = AtomicBool::new(false);
static HAELT: AtomicBool = AtomicBool::new(false);

static BOARD: Plattform = Plattform {
    bereich_holen: |n| pool::bereich_holen(n).map_or(core::ptr::null_mut(), |a| a as *mut u8),
    bereich_frei: |p, n| assert!(pool::bereich_frei(p as usize, n)),
    ..kern::PC
};

fn dateien() {
    sys::fenster(639, 359, 0x33FF_FFFF, 0, Some("Dateien"));
    sys::neuzeichnen(2);
    OFFEN.store(true, SeqCst);
    loop {
        sys::warte_ereignis_max(10);
    }
}

fn browser() {
    loop {
        sys::warte_ereignis_max(10);
    }
}

static PROGRAMME: &[ProgrammEintrag] = &[
    ProgrammEintrag { name: "browser", heap_kb: 10 * 1024 + 512, bild_kb: 0, stapel_kb: 384, start: browser },
    ProgrammEintrag { name: "dateien", heap_kb: 128, bild_kb: 0, stapel_kb: 48, start: dateien },
];

#[test]
fn start_wartet_auf_besetztes_bild() {
    kern::mass::display_setzen(kern::mass::Mass::ZWEI);
    kern::init(&BOARD, PROGRAMME);
    // Im Heap des Systems ist wenig: Fenster liegen im Pool
    TEST_SYSTEM_FREI.store(200 * KB, SeqCst);
    TEST_SYSTEM_GESAMT.store(2000 * KB, SeqCst);
    kern::fenster::bildschirm(640, 360);
    let speicher = Vec::leak(vec![0u8; 7400 * KB]);
    pool::anlegen(speicher.as_ptr() as usize, speicher.len());
    kern::starte_name("dateien").unwrap();
    let t = Instant::now();
    while !OFFEN.load(SeqCst) {
        assert!(t.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(5));
    }
    println!("vorher {}", pool::karte());
    let bild = kern::fenster::mit_welt(|w| w.slots.iter().flatten().find_map(|f| f.fenster.as_ref()).unwrap().buf.clone());
    let faden = std::thread::spawn(move || {
        let _g = bild.lock().unwrap();
        HAELT.store(true, SeqCst);
        std::thread::sleep(Duration::from_millis(900));
    });
    while !HAELT.load(SeqCst) {
        std::thread::yield_now();
    }
    let t = Instant::now();
    let r = kern::starte_name("browser");
    println!("{r:?} nach {:?}; {}", t.elapsed(), pool::karte());
    faden.join().unwrap();
    assert!(r.is_ok(), "{r:?}");
    assert!(t.elapsed() < Duration::from_millis(1800), "{:?}", t.elapsed());
}
