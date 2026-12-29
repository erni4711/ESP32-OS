//! Ein grosses Programm startet auch, wenn ihm für den halben Heap ein paar KB
//! am Stück fehlen, und fängt dann kleiner an. (Waveshare 28.12.: Der Browser
//! startet aus dem Startmenü, während dieses noch 628 KB hält. 7215 KB waren
//! am Stück frei, 7324 brauchte er für Bereich und Fenster; „zu wenig
//! Speicher“ in einem von vier Versuchen.)
use kern::{Plattform, ProgrammEintrag, StartFehler, bereichspool as pool, sys};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const KB: usize = 1024;
/// Am Stück frei am Waveshare, und die Lücke daneben, in die kein Fenster passt.
const STUECK: usize = 7214 * KB;
const LUECKE: usize = 992 * KB;
/// Bild eines Fensters über die ganze Breite.
const FENSTER: usize = 1560 * KB;

fn bereich_holen(n: usize) -> *mut u8 {
    pool::bereich_holen(n).map_or(std::ptr::null_mut(), |a| a as *mut u8)
}

fn bereich_frei(p: *mut u8, n: usize) {
    assert!(pool::bereich_frei(p as usize, n));
}

// Im Heap des Systems ist wenig, Fenster liegen im Pool
fn frei() -> usize {
    pool::stand().map_or(0, |s| s.1).max(1024 * KB)
}

fn frei_gesamt() -> usize {
    pool::stand().map_or(0, |s| s.0) + 1749 * KB
}

static BOARD: Plattform = Plattform { system_frei: frei, system_frei_gesamt: frei_gesamt, bereich_holen, bereich_frei, ..kern::PC };

fn programm() {
    loop {
        sys::warte_ereignis_max(10);
    }
}

/// Ergebnis der beiden Starts aus dem Startmenü, und wie viel dabei am Stück
/// frei war (KB).
static ERGEBNIS: Mutex<Vec<(Result<u32, StartFehler>, usize)>> = Mutex::new(Vec::new());

/// Startet den Browser wie `shell::starten_mit`: erst neben dem eigenen
/// Fenster, dann ohne es.
fn menue() {
    sys::fenster(10 << 16 | 559, 10 << 16 | 311, 0x33_FFFFFF, 0, None);
    sys::neuzeichnen(2);
    for _ in 0..2 {
        let stueck = pool::stand().unwrap().1 / KB;
        ERGEBNIS.lock().unwrap().push((kern::starte(&TABELLE[0]), stueck));
        sys::fenster_weichen();
    }
    programm();
}

static TABELLE: [ProgrammEintrag; 2] = [
    ProgrammEintrag { name: "browser", heap_kb: 10 * 1024 + 512, bild_kb: 0, stapel_kb: 384, start: programm },
    ProgrammEintrag { name: "@menu", heap_kb: 512, bild_kb: 0, stapel_kb: 48, start: menue },
];

#[test]
fn grosses_programm_faengt_kleiner_an() {
    kern::mass::display_setzen(kern::mass::Mass::ZWEI);
    kern::init(&BOARD, &TABELLE);
    let menue = 640 * KB;
    let ganz = LUECKE + menue + STUECK;
    let speicher = Vec::leak(vec![0u8; ganz + 128]);
    pool::anlegen((speicher.as_ptr() as usize).next_multiple_of(128), ganz);
    // Der Bereich des Startmenüs liegt zwischen dem Stück und der Lücke
    let [luecke, mitte, stueck] = [LUECKE, menue, STUECK].map(|n| pool::bereich_holen(n).unwrap());
    assert!(pool::bereich_frei(mitte, menue));
    kern::starte(&TABELLE[1]).unwrap();
    assert!(pool::bereich_frei(luecke, LUECKE) && pool::bereich_frei(stueck, STUECK));
    let t = Instant::now();
    while ERGEBNIS.lock().unwrap().len() < 2 {
        assert!(t.elapsed() < Duration::from_secs(20), "{}", pool::karte());
        std::thread::sleep(Duration::from_millis(5));
    }
    let e = std::mem::take(&mut *ERGEBNIS.lock().unwrap());
    println!("{e:?}; {}", pool::karte());
    // Neben dem Fenster des Menüs ginge es nur viel kleiner: erst schliessen
    assert_eq!(e[0].0, Err(StartFehler::KeinSpeicher));
    let Ok(pid) = e[1].0 else { panic!("startet gar nicht: {}", pool::karte()) };
    let heap = kern::liste().iter().find(|p| p.pid == pid).unwrap().heap_groesse / KB;
    println!("startet mit {heap} KB");
    assert!((4500..5500).contains(&heap), "{heap} KB");
    // und sein Fenster passt daneben
    assert!(pool::stand().unwrap().1 >= FENSTER, "{}", pool::karte());
}
