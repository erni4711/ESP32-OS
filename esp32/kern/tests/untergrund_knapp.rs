//! Glas über anderen Fenstern bei fast vollem Heap des Programms: Den
//! Untergrund setzt es zusammen, während es die Fensterwelt gesperrt hält.
//! Ging ihm dabei der Speicher aus, endete es auf der Stelle – und wartete
//! beim Abmelden auf seine eigene Sperre. Danach stand das ganze Gerät.
use core::sync::atomic::{AtomicU32, Ordering::SeqCst};
use kern::grafik::TEST_SYSTEM_FREI;
use kern::mass::{self, Mass};
use kern::{KernAlloc, Plattform, ProgrammEintrag, fenster, sys, thema};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

static BOARD: Plattform = Plattform { panik_beendet_task: true, ..kern::PC };
static STUFE: AtomicU32 = AtomicU32::new(0);
const KB: usize = 1024;

/// Ein Fenster mit runden Ecken und Schatten.
fn unten() {
    loop {
        if sys::warte_ereignis() == 1 {
            sys::neuzeichnen(1);
            sys::fenster(40 << 16 | 499, 40 << 16 | 249, 0x33_DDEEFF, 0, Some("Unten"));
            sys::neuzeichnen(2);
        }
    }
}

fn menue() {
    let (b, h) = (640, 100);
    let bild = Vec::<u8>::with_capacity(mass::display().anzahl(b, h).unwrap() * 2 + 2 * KB);
    let mut voll: Vec<Option<Vec<u8>>> = Vec::with_capacity(4096);
    while sys::programm_speicher_groesster_block().unwrap() > 6 * KB {
        voll.push(Some(Vec::with_capacity(2 * KB)));
    }
    // Platz ist genug, aber ausser für das Bild selbst nur in kleinen Lücken
    voll.iter_mut().step_by(2).for_each(|v| *v = None);
    drop(bild);
    // … und auch das System hat gerade nichts übrig
    TEST_SYSTEM_FREI.store(100 * KB, SeqCst);
    STUFE.store(1, SeqCst);
    let da = sys::untergrund(0, 20, b as i32, h as i32).is_some();
    TEST_SYSTEM_FREI.store(usize::MAX, SeqCst);
    STUFE.store(if da { 3 } else { 2 }, SeqCst);
}

const fn eintrag(name: &'static str, heap_kb: usize, start: fn()) -> ProgrammEintrag {
    ProgrammEintrag { name, heap_kb, bild_kb: 0, stapel_kb: 128, start }
}
static P: &[ProgrammEintrag] = &[eintrag("unten", 256, unten), eintrag("menue", 2048, menue)];

#[test]
fn voller_heap_haelt_die_welt_nicht_an() {
    kern::init(&BOARD, P);
    kern::TEST_OHNE_ABWICKELN.store(true, SeqCst);
    thema::STIL.store(thema::SCHLICHT, SeqCst);
    mass::display_setzen(Mass::ZWEI);
    fenster::bildschirm(640, 360);
    kern::starte_name("unten").unwrap();
    let bis = |f: &dyn Fn() -> bool, was: &str| {
        let t = Instant::now();
        while !f() {
            assert!(t.elapsed() < Duration::from_secs(5), "Zeitüberschreitung: {was}, Stufe {}", STUFE.load(SeqCst));
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    bis(&|| !sys::fenster_liste().is_empty(), "Fenster da");
    std::thread::sleep(Duration::from_millis(100));
    let p = kern::starte_name("menue").unwrap();
    bis(&|| kern::ende_von(p).is_some(), "Menü zu Ende");
    assert_eq!(STUFE.load(SeqCst), 3, "Untergrund trotz vollem Heap");
    // Die Welt ist frei
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || tx.send(sys::fenster_liste().len()));
    assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Ok(1), "Die Fensterwelt ist gesperrt");
}
