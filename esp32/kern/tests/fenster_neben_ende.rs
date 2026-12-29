//! Ein Programm hat sein Fenster geschlossen und sichert noch; so lange hält es
//! seinen Speicher. Öffnet sich gerade jetzt ein anderes Fenster, wartet das
//! nicht darauf: Es räumt, was sich räumen lässt. (Waveshare 28.12.: Gleich
//! nach dem Schliessen des Browsers kam das Startmenü erst nach 2 bis 4,5 s.)
use kern::grafik::{TEST_SYSTEM_FREI, TEST_SYSTEM_GESAMT};
use kern::{KernAlloc, Plattform, ProgrammEintrag, bereichspool as pool, sys};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

const KB: usize = 1024;
/// So lange sichert es (ms).
const SICHERN: u64 = 3000;
static ZU: AtomicBool = AtomicBool::new(false);
static NEU: AtomicBool = AtomicBool::new(false);

fn gross() {
    let voll = std::hint::black_box(vec![1u8; 3900 * KB]);
    sys::fenster(300, 200, 0x13FF_FFFF, 0, Some("Gross"));
    sys::warten(5);
    sys::fenster_entfernen();
    ZU.store(true, SeqCst);
    std::thread::sleep(Duration::from_millis(SICHERN));
    drop(voll);
}

/// Zeichnet sein Fenster und wartet.
fn hinten() {
    loop {
        if sys::warte_ereignis() == 1 {
            sys::neuzeichnen(1);
            sys::fenster(639, 359, 0x0140_6080, 0, Some("Hinten"));
            sys::neuzeichnen(2);
        }
    }
}

fn neu() {
    sys::fenster(639, 359, 0x0180_6040, 0, Some("Neu"));
    NEU.store(true, SeqCst);
    while sys::warte_ereignis() != 1 {}
    sys::warten(100);
}

static PROGRAMME: &[ProgrammEintrag] = &[
    ProgrammEintrag { name: "gross", heap_kb: 4000, bild_kb: 0, stapel_kb: 48, start: gross },
    ProgrammEintrag { name: "hinten", heap_kb: 128, bild_kb: 0, stapel_kb: 48, start: hinten },
    ProgrammEintrag { name: "neu", heap_kb: 128, bild_kb: 0, stapel_kb: 48, start: neu },
];

static BOARD: Plattform = Plattform {
    bereich_holen: |n| pool::bereich_holen(n).map_or(core::ptr::null_mut(), |a| a as *mut u8),
    bereich_frei: |p, n| assert!(pool::bereich_frei(p as usize, n)),
    ..kern::PC
};

fn bis(f: impl Fn() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(8), "Zeitüberschreitung: {was}, Pool {:?}", pool::stand());
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn neues_fenster_raeumt_statt_zu_warten() {
    kern::mass::display_setzen(kern::mass::Mass::ZWEI);
    kern::init(&BOARD, PROGRAMME);
    // Im Heap des Systems ist wenig: Die Bilder der Fenster liegen im Pool
    TEST_SYSTEM_FREI.store(200 * KB, SeqCst);
    TEST_SYSTEM_GESAMT.store(2000 * KB, SeqCst);
    // Neben beiden Bereichen und dem Bild von „hinten“ (1,8 MB) fehlt dem
    // neuen Fenster fast die Hälfte
    let speicher = Vec::leak(vec![0u8; 7300 * KB]);
    pool::anlegen(speicher.as_ptr() as usize, speicher.len());
    kern::starte_name("hinten").expect("hinten startet");
    bis(|| sys::fenster_liste().iter().any(|f| f.titel == "Hinten"), "Fenster hinten");
    let g = kern::starte_name("gross").expect("gross startet");
    bis(|| ZU.load(SeqCst), "sein Fenster ist zu");
    println!("Pool vorher: {:?}", pool::stand());
    let t = Instant::now();
    kern::starte_name("neu").expect("neu startet");
    println!("mit dem Bereich von neu: {:?}", pool::stand());
    bis(|| NEU.load(SeqCst), "neues Fenster");
    let dauer = t.elapsed();
    println!("Fenster nach {dauer:?}, Pool {:?}, Abstürze {:?}", pool::stand(), kern::neue_abstuerze());
    assert!(kern::liste().iter().any(|p| p.pid == g), "das andere sichert noch");
    assert!(dauer < Duration::from_millis(600), "{dauer:?}");
}
