//! Was das System für immer behält, gehört in seinen eigenen Heap. Mitten im
//! Pool der Programme teilte es den Platz, und niemand kann es verschieben:
//! Der Browser startete danach bis zum nächsten Neustart mit 7 bis 9 statt
//! 10,7 MB (Test `speicher_waveshare` des Desktops, 26.12.).
use kern::grafik::{Puffer, TEST_SYSTEM_FREI, TEST_SYSTEM_GESAMT};
use kern::kacheln::Kachelschirm;
use kern::mass::{self, Mass};
use kern::{KernAlloc, ProgrammEintrag, bereichspool as pool, fenster};
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

static P: &[ProgrammEintrag] = &[ProgrammEintrag { name: "kurz", heap_kb: 64, bild_kb: 0, stapel_kb: 48, start: || {} }];

/// So viel hat das System in seinem Heap frei (KB).
fn frei(kb: usize) {
    TEST_SYSTEM_FREI.store(kb * 1024 / 2, Relaxed);
    TEST_SYSTEM_GESAMT.store(kb * 1024, Relaxed);
}

fn im_pool() -> usize {
    pool::stand().unwrap().2
}

#[test]
fn was_bleibt_liegt_nicht_im_pool() {
    kern::init(&kern::PC, P);
    mass::display_setzen(Mass::ZWEI);
    fenster::bildschirm(640, 360);
    let grund = Puffer::fuer_display(640, 360, 0);
    fenster::mit_welt(|w| w.hintergrund_bild = Some(grund));
    let speicher = Vec::leak(vec![0u8; 8 << 20]);
    pool::anlegen(speicher.as_ptr() as usize, speicher.len());

    // Die Liste des Bildplaners wächst, während der Heap knapp ist: Sie muss
    // in den Pool. Sobald wieder Platz ist, zieht sie um
    let mut schirm = Kachelschirm::<1>::default();
    let mut bild = || {
        fenster::mit_welt(|w| w.alles());
        assert!(schirm.aktualisieren(0, &mut |_| ()), "kein neues Bild");
    };
    frei(390);
    bild();
    assert!(im_pool() > 0, "sonst prüft das nichts");
    bild();
    frei(2048);
    bild();
    assert_eq!(im_pool(), 0, "Die Liste des Bildplaners bleibt im Pool");

    // Viele Programme enden, während der Heap knapp ist: Die Liste, wie sie
    // endeten, wächst nicht in den Pool
    frei(390);
    for i in 0..300u32 {
        let pid = kern::starte_name("kurz").unwrap();
        let t = Instant::now();
        while kern::ende_von(pid).is_none() {
            assert!(t.elapsed() < Duration::from_secs(5), "Programm {i} endet nicht");
            kern::aufraeumen();
            std::thread::yield_now();
        }
        assert_eq!(im_pool(), 0, "nach {} Programmen liegt etwas vom System im Pool: {}", i + 1, pool::karte());
    }
}
