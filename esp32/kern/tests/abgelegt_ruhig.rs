//! Ein Fenster, dessen Bild bei Speichernot gepackt wurde, zeigt es nur
//! ungefähr. Bald darauf malt sein Programm es neu – auch wenn sich sonst
//! nichts auf dem Bildschirm rührt. Reicht der Platz aber nicht für alle, die
//! zu sehen sind, nehmen sie ihn sich nicht reihum weg.
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use kern::grafik::{TEST_SYSTEM_FREI, TEST_SYSTEM_GESAMT};
use kern::kacheln::Kachelschirm;
use kern::mass::{self, Mass};
use kern::{KernAlloc, Plattform, ProgrammEintrag, ablegen, bereichspool as pool, fenster, sys};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

const KB: usize = 1024;
static GEMALT: AtomicU32 = AtomicU32::new(0);

fn laufen(x: u32, titel: &str) {
    loop {
        if sys::warte_ereignis() == 1 {
            sys::neuzeichnen(1);
            sys::fenster(x << 16 | 299, 20 << 16 | 299, 0x33_DDEEFF, 0, Some(titel));
            sys::neuzeichnen(2);
            GEMALT.fetch_add(1, Relaxed);
        }
    }
}

const fn eintrag(name: &'static str, start: fn()) -> ProgrammEintrag {
    ProgrammEintrag { name, heap_kb: 256, bild_kb: 0, stapel_kb: 128, start }
}
static P: &[ProgrammEintrag] = &[eintrag("links", || laufen(10, "Links")), eintrag("rechts", || laufen(320, "Rechts"))];

static BOARD: Plattform = Plattform {
    bereich_holen: |n| pool::bereich_holen(n).map_or(core::ptr::null_mut(), |a| a as *mut u8),
    bereich_frei: |p, n| assert!(pool::bereich_frei(p as usize, n)),
    ..kern::PC
};

/// Welche Fenster sind abgelegt? Von unten nach oben, zuletzt das aktive.
fn abgelegt() -> Vec<bool> {
    fenster::mit_welt(|w| w.stapel.iter().filter_map(|&s| Some(w.slots[s].as_ref()?.fenster.as_ref()?.abgelegt())).collect())
}

#[test]
fn abgelegtes_auf_ruhigem_schirm() {
    kern::init(&BOARD, P);
    let speicher = Vec::leak(vec![0u8; 16_000 * KB]);
    pool::anlegen(speicher.as_ptr() as usize, speicher.len());
    // Der Speicher des Systems ist voll: Bilder liegen im Pool
    TEST_SYSTEM_FREI.store(300 * KB, Relaxed);
    TEST_SYSTEM_GESAMT.store(2000 * KB, Relaxed);
    mass::display_setzen(Mass::ZWEI);
    fenster::bildschirm(640, 360);
    let mut schirm = Kachelschirm::<1>::default();
    let mut zeigen = |ms: u64, bis: &dyn Fn() -> bool| {
        let t = Instant::now();
        while t.elapsed() < Duration::from_millis(ms) && !bis() {
            schirm.aktualisieren(0, &mut |_| ());
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    for p in ["links", "rechts"] {
        kern::starte_name(p).unwrap();
        zeigen(500, &|| false);
    }
    assert_eq!(abgelegt(), [false; 2]);

    assert!(ablegen::ablegen(true));
    assert!(abgelegt().contains(&true));
    zeigen(6000, &|| abgelegt() == [false; 2]);
    assert_eq!(abgelegt(), [false; 2], "Das gepackte Bild bleibt stehen");

    // Nun belegt jemand, was dabei frei wird: Platz ist nur noch für eines
    assert!(ablegen::ablegen(true));
    while pool::bereich_holen(64 * KB).is_some() {}
    let vorher = GEMALT.load(Relaxed);
    zeigen(16_000, &|| false);
    let gemalt = GEMALT.load(Relaxed) - vorher;
    assert!(gemalt <= 2, "{gemalt}-mal gemalt, obwohl nichts geschieht");
    assert_eq!(abgelegt(), [true, false], "Das aktive geht vor");

    // Wird das andere aktiv, bekommt es den Platz, und dabei bleibt es
    let vorher = GEMALT.load(Relaxed);
    fenster::mit_welt(|w| w.aktivieren(w.stapel[0]));
    zeigen(12_000, &|| false);
    let gemalt = GEMALT.load(Relaxed) - vorher;
    assert!((1..=3).contains(&gemalt), "{gemalt}-mal gemalt");
    assert_eq!(abgelegt(), [true, false], "Das nun aktive geht vor");
    assert_eq!(kern::neue_abstuerze(), []);
}
