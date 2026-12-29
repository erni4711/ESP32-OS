//! Ein Programm schliesst sein Fenster, sichert noch und hält so lange seinen
//! Speicher, wie der Browser (2 bis 4 s). Was gleich danach startet, wartet
//! darauf, statt „zu wenig Speicher“ zu melden. (Guition 28.12.: „Malen“)
use kern::{KernAlloc, Plattform, ProgrammEintrag, StartFehler, bereichspool as pool, sys};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

const KB: usize = 1024;
/// So lange sichert es (ms).
const SICHERN: u64 = 2500;
/// Schliesst es sein Fenster zuerst?
static SAGT_ES: AtomicBool = AtomicBool::new(true);
static ZU: AtomicBool = AtomicBool::new(false);

fn gross() {
    let voll = std::hint::black_box(vec![1u8; 3900 * KB]);
    sys::fenster(300, 200, 0x13FF_FFFF, 0, Some("Gross"));
    sys::warten(5);
    if SAGT_ES.load(SeqCst) {
        sys::fenster_entfernen();
    }
    ZU.store(true, SeqCst);
    std::thread::sleep(Duration::from_millis(SICHERN));
    drop(voll);
}

fn klein() {
    sys::fenster(300, 200, 0x13FF_FFFF, 0, Some("Klein"));
    while sys::warte_ereignis() != 1 {}
}

static PROGRAMME: &[ProgrammEintrag] = &[
    ProgrammEintrag { name: "gross", heap_kb: 4000, bild_kb: 0, stapel_kb: 48, start: gross },
    ProgrammEintrag { name: "klein", heap_kb: 2000, bild_kb: 0, stapel_kb: 48, start: klein },
];

static BOARD: Plattform = Plattform {
    bereich_holen: |n| pool::bereich_holen(n).map_or(core::ptr::null_mut(), |a| a as *mut u8),
    bereich_frei: |p, n| assert!(pool::bereich_frei(p as usize, n)),
    ..kern::PC
};

fn bis(f: impl Fn() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(8), "Zeitüberschreitung: {was}");
        std::thread::sleep(Duration::from_millis(5));
        kern::aufraeumen();
    }
}

#[test]
fn start_wartet_auf_ein_programm_das_noch_sichert() {
    kern::init(&BOARD, PROGRAMME);
    let speicher = Vec::leak(vec![0u8; 5400 * KB]);
    pool::anlegen(speicher.as_ptr() as usize, speicher.len());
    let alles_frei = || bis(|| pool::stand().is_some_and(|s| s.1 > 5000 * KB), "alles wieder frei");

    let g = kern::starte_name("gross").expect("gross startet");
    bis(|| ZU.load(SeqCst), "sein Fenster ist zu");
    // (vor einem Neustart wartet das System darauf, dass es fertig sichert)
    assert!(kern::liste().iter().any(|p| p.pid == g && !p.endet), "es sichert noch und gilt nicht als beendet");
    let t = Instant::now();
    let k = kern::starte_name("klein").unwrap_or_else(|f| panic!("klein: {f:?} nach {:?}, Pool {:?}", t.elapsed(), pool::stand()));
    let dauer = t.elapsed();
    println!("klein startete nach {dauer:?}");
    assert!(dauer < Duration::from_millis(SICHERN + 600), "gleich, sobald Platz ist: {dauer:?}");
    assert!(kern::beende(k));
    bis(|| kern::ende_von(k).is_some() && kern::ende_von(g).is_some(), "beide enden");
    alles_frei();

    // Hält es sein Fenster offen, ist von ihm nichts zu erwarten: Die Meldung
    // kommt bald
    SAGT_ES.store(false, SeqCst);
    ZU.store(false, SeqCst);
    let g = kern::starte_name("gross").expect("gross startet wieder");
    bis(|| ZU.load(SeqCst), "es sichert");
    let t = Instant::now();
    assert_eq!(kern::starte_name("klein").err(), Some(StartFehler::KeinSpeicher));
    assert!(t.elapsed() < Duration::from_millis(1500), "{:?}", t.elapsed());
    bis(|| kern::ende_von(g).is_some(), "gross endet");
    alles_frei();
}
