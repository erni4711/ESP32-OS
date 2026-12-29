//! Startet ein grosses Programm aus dem Startmenü, ist das Menü fort, ehe die
//! Suche nach seinem Speicher beginnt. (Waveshare 28.12.: Neben drei
//! Programmen dauert die Suche 0,5 bis 1 s, und so lange stand das Menü nach
//! dem Tipp noch da.)
use desktop::gesten::Gesten;
use kern::{KernAlloc, Plattform, sys};
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// 0: noch niemand, 1: Menü war fort, 2: Menü stand noch da.
static STAND: AtomicU32 = AtomicU32::new(0);

fn menue_da() -> bool {
    let pids: Vec<u32> = kern::liste().iter().filter(|p| p.name == "@menu").map(|p| p.pid).collect();
    sys::fenster_liste().iter().any(|f| pids.contains(&f.pid))
}

/// Der Bereich des Bildbetrachters (8 MB) wird gesucht.
fn bereich_holen(n: usize) -> *mut u8 {
    if n > 8 << 20 {
        let _ = STAND.compare_exchange(0, 1 + u32::from(menue_da()), SeqCst, SeqCst);
    }
    (kern::PC.bereich_holen)(n)
}

static GERAET: Plattform = Plattform { bereich_holen, ..kern::PC };

fn bis(was: &str, f: impl Fn() -> bool) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(20), "{was}: {:?}", sys::fenster_liste().iter().map(|f| f.titel.clone()).collect::<Vec<_>>());
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn menue_geht_vor_dem_start() {
    kern::init(&GERAET, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    bis("Taskleiste", || sys::fenster_liste().iter().any(|f| f.titel == "@taskbar"));
    std::thread::sleep(Duration::from_millis(500));
    kern::starte_name("@menu").unwrap();
    bis("Menü offen", || menue_da() && desktop::shell::menue_eintrag_mitte("bildbetrachter").is_some());
    std::thread::sleep(Duration::from_millis(500));
    let ort = desktop::shell::menue_eintrag_mitte("bildbetrachter").unwrap();
    let (mut g, mut t) = (Gesten::default(), 5000u64);
    for finger in [Some(ort), Some(ort), None, None, None] {
        g.schritt(t, [finger, None]);
        t += 40;
        std::thread::sleep(Duration::from_millis(20));
    }
    bis("Start", || STAND.load(SeqCst) != 0);
    assert_eq!(STAND.load(SeqCst), 1, "das Menü stand noch da, als die Suche nach Speicher begann");
    bis("Bildbetrachter offen", || kern::liste().iter().any(|p| p.name == "bildbetrachter" && sys::fenster_liste().iter().any(|f| f.pid == p.pid)));
}
