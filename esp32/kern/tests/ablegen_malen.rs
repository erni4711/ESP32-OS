//! Fehlt Speicher, liegt das Bild des Schreibtischs klein gepackt da, und wer
//! hineinzeichnet, packt es vorher aus. Geht das gerade nicht, darf kein
//! Strich für immer verloren gehen: Der Schreibtisch malt von sich aus
//! vielleicht nie mehr.
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::SeqCst};
use kern::grafik::{TEST_SYSTEM_FREI, TEST_SYSTEM_GESAMT};
use kern::kacheln::Kachelschirm;
use kern::{KernAlloc, ProgrammEintrag, sys};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// Zahl, die der Schreibtisch zuletzt malen wollte, und die, die im Bild steht.
static SOLL: AtomicU32 = AtomicU32::new(0);
static IST: AtomicU32 = AtomicU32::new(0);
/// Er malt von sich aus; er tut gerade nichts.
static MALT: AtomicBool = AtomicBool::new(false);
static RUHT: AtomicBool = AtomicBool::new(false);

fn zahl_malen() {
    let n = SOLL.load(SeqCst);
    if sys::malen(|z| z.rechteck(10, 10, 100, 100, n)).is_some() {
        IST.store(n, SeqCst);
    } else {
        // (der nächste Strich würde den fehlenden sonst zudecken)
        MALT.store(false, SeqCst);
    }
}

/// Malt wie ein Widget nur seine Stelle neu, ohne 12.1 und 12.2.
fn schreibtisch() {
    loop {
        if sys::pruefe_ereignis() == 1 {
            sys::neuzeichnen(1);
            sys::fenster(639, 359, 0x01_203040, 0, None);
            zahl_malen();
            sys::neuzeichnen(2);
        } else if MALT.load(SeqCst) {
            SOLL.fetch_add(1, SeqCst);
            zahl_malen();
            // (dazwischen lässt sich sein Bild ablegen)
            let ab = Instant::now();
            while ab.elapsed() < Duration::from_micros(150) {
                core::hint::spin_loop();
            }
        } else {
            RUHT.store(true, SeqCst);
            sys::warte_ereignis_max(1);
        }
    }
}

static P: &[ProgrammEintrag] = &[
    ProgrammEintrag { name: "@icon", heap_kb: 256, bild_kb: 0, stapel_kb: 128, start: schreibtisch },
    ProgrammEintrag { name: "zu_gross", heap_kb: 256, bild_kb: 0, stapel_kb: 64, start: || {} },
];

/// Genug für alles; zu wenig, um ein Programm zu starten; am Stück zu wenig
/// auch für das Bild des Schreibtischs (gepackt und mit Reserve reicht es).
const VIEL: (usize, usize) = (usize::MAX, usize::MAX);
const KNAPP: (usize, usize) = (500 * 1024, 64 << 20);
const NICHTS: (usize, usize) = (100 * 1024, 480 * 1024);

fn speicher((block, gesamt): (usize, usize)) {
    TEST_SYSTEM_GESAMT.store(gesamt, SeqCst);
    TEST_SYSTEM_FREI.store(block, SeqCst);
}

fn ist_abgelegt() -> bool {
    kern::fenster::mit_welt(|w| w.slots.iter().flatten().any(|f| f.name == "@icon" && f.fenster.as_ref().is_some_and(|f| f.abgelegt())))
}

fn warten_bis(was: &str, f: &mut dyn FnMut() -> bool) {
    let bis = Instant::now() + Duration::from_secs(6);
    while !f() {
        assert!(Instant::now() < bis, "{was}; im Bild steht {} statt {}, abgelegt: {}", IST.load(SeqCst), SOLL.load(SeqCst), ist_abgelegt());
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn malt(an: bool) {
    RUHT.store(false, SeqCst);
    MALT.store(an, SeqCst);
    if !an {
        warten_bis("Der Schreibtisch kommt nicht zur Ruhe", &mut || RUHT.load(SeqCst));
    }
}

/// Der Schreibtisch malt nicht mehr von selbst, und sonst ändert sich auf dem
/// Schirm nichts: Steht im Bild bald, was er zuletzt malen wollte?
fn steht_bald(schirm: &mut Kachelschirm<1>, was: &str) {
    warten_bis(&format!("{was}: Ein Strich fehlt, und niemand lässt ihn nachholen"), &mut || {
        schirm.aktualisieren(0, &mut |_| {});
        IST.load(SeqCst) == SOLL.load(SeqCst)
    });
}

#[test]
fn kein_strich_geht_verloren() {
    kern::init(&kern::PC, P);
    kern::fenster::bildschirm(640, 360);
    kern::starte_name("@icon").unwrap();
    warten_bis("Das Fenster kommt nicht", &mut || kern::fenster::mit_welt(|w| w.slots.iter().flatten().any(|f| f.fenster.is_some())));
    let mut schirm = Kachelschirm::<1>::default();
    SOLL.store(1, SeqCst);
    kern::fenster::mit_welt(|w| w.alle_neu_zeichnen());
    steht_bald(&mut schirm, "Anfang");
    // Ein Programm startet, der Platz reicht nicht: Das Bild wird gepackt.
    let ablegen = |m| {
        speicher(m);
        assert!(kern::starte_name("zu_gross").is_err());
    };
    malt(false);
    warten_bis("Das Bild lässt sich nicht ablegen", &mut || {
        ablegen(NICHTS);
        ist_abgelegt()
    });
    // Nun malt er, aber es ist kein Platz, um es auszupacken
    let vorher = SOLL.load(SeqCst);
    malt(true);
    warten_bis("Der Schreibtisch malt nicht", &mut || SOLL.load(SeqCst) != vorher);
    malt(false);
    assert!(ist_abgelegt() && IST.load(SeqCst) != SOLL.load(SeqCst));
    speicher(VIEL);
    steht_bald(&mut schirm, "Kein Platz zum Auspacken");
    // Platz ist da, aber abgelegt wird genau, während er malt
    let ende = Instant::now() + Duration::from_secs(5);
    while Instant::now() < ende {
        malt(true);
        let bis = SOLL.load(SeqCst) + 50;
        while SOLL.load(SeqCst) < bis && MALT.load(SeqCst) {
            ablegen(KNAPP);
        }
        malt(false);
        speicher(VIEL);
        steht_bald(&mut schirm, "Abgelegt beim Malen");
    }
}
