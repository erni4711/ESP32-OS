//! Am Waveshare hat der Browser fast allen Speicher selbst: Passt der Ring
//! nicht neben das System, liegt er im Heap des Programms, solange es rollt.
//! Endet es dabei, bleibt sein Bereich, bis niemand mehr aus dem Ring liest.

use kern::grafik::{Puffer, TEST_SYSTEM_FREI, TEST_SYSTEM_GESAMT};
use kern::rollflaeche::{self, Auftrag, Deckend, Grenzen, Sicht};
use kern::{KernAlloc, ProgrammEintrag, fenster, sys, zeit};
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

const KB: usize = 1024;

/// So viele Streifen zeichnete die Liste.
static STREIFEN: AtomicU32 = AtomicU32::new(0);

fn liste() {
    let l = (0, 0, 600, 260);
    let s = Sicht { nr: 0, seite: 0, l, inhalt: 6000, zeilen: (0, 20), grenzen: Grenzen::KEINE, leiste: (0, 0, 0, 0), leiste_rand: 0, leiste_alt: None, eigener_grund: false, kanten: false, deckend: Some(Deckend { farbe: 0xFFFFFF, quer: Default::default() }) };
    let malen = |oben: i32, von: i32, bis: i32| {
        sys::malbereich(Some(l));
        sys::malen(|z| {
            for i in von / 20..=bis / 20 {
                z.rechteck(l.0, l.1 + i * 20 - oben, l.2, 20, (i as u32).wrapping_mul(0x12_3457) & 0xFF_FFFF);
            }
        });
        sys::malbereich(None);
    };
    let neu = |oben: &mut i32| {
        sys::neuzeichnen(1);
        sys::fenster(10 << 16 | 612, 10 << 16 | 330, 0x33_FFFFFF, 0, Some("Seite"));
        *oben = rollflaeche::lage(0, 0, *oben);
        malen(*oben, *oben, *oben + l.3);
        rollflaeche::anmelden(s, *oben);
        sys::neuzeichnen(2);
    };
    let mut oben = 0;
    loop {
        if sys::warte_ereignis_max(1) == 1 {
            neu(&mut oben);
        }
        loop {
            match rollflaeche::auftrag(0) {
                Auftrag::Nichts => break,
                Auftrag::Grund => {}
                Auftrag::Streifen(t) => {
                    STREIFEN.fetch_add(1, SeqCst);
                    malen(t.oben, t.von, t.bis);
                }
                Auftrag::Stand(o) => oben = o,
                Auftrag::Neu(o) => {
                    oben = o;
                    neu(&mut oben);
                }
            }
        }
    }
}

static P: &[ProgrammEintrag] = &[
    ProgrammEintrag { name: "gross", heap_kb: 8 * 1024, bild_kb: 0, stapel_kb: 128, start: liste },
    ProgrammEintrag { name: "klein", heap_kb: 2 * 1024, bild_kb: 0, stapel_kb: 128, start: liste },
];

fn ms() -> u64 {
    zeit::nanos() / 1_000_000
}

fn warten(was: &str, mut da: impl FnMut() -> bool) {
    let bis = Instant::now() + Duration::from_secs(20);
    while !da() {
        assert!(Instant::now() < bis, "{was}");
        std::thread::sleep(Duration::from_millis(3));
    }
}

fn belegt() -> usize {
    kern::liste()[0].heap_belegt
}

/// Wischt eine Weile; so viel mehr belegte das Programm dabei höchstens.
fn wischen(voll: &mut Puffer) -> usize {
    let (vorher, mut spitze) = (belegt(), 0);
    sys::eingabe::roll_fassen(250, 180, ms());
    for i in 0..60 {
        sys::eingabe::roll_ziehen((250, 180), (0, i * 9), i == 0, true, ms());
        sys::eingabe::roll_takt(ms(), true);
        sys::mitlesen(voll, None);
        spitze = spitze.max(belegt());
        std::thread::sleep(Duration::from_millis(4));
    }
    spitze.saturating_sub(vorher)
}

#[test]
fn ring_im_heap_des_programms() {
    kern::init(&kern::PC, P);
    kern::mass::display_setzen(kern::mass::Mass::ZWEI);
    fenster::bildschirm(640, 360);
    let mut voll = Puffer::fuer_display(640, 360, 0);
    let ring = 1200 * 520 * 2;

    // Genug Speicher im System: nicht im Programm
    let pid = kern::starte_name("gross").unwrap();
    warten("Das Fenster kommt nicht", rollflaeche::zu_rollen);
    let mehr = wischen(&mut voll);
    assert!(rollflaeche::stand().is_some_and(|s| s.zeigt) && mehr < 100 * KB, "{} KB im Programm, {:?}", mehr / KB, rollflaeche::stand());
    sys::eingabe::roll_los((0.0, 0.0), ms());
    warten("Der Ring bleibt", || {
        sys::eingabe::roll_takt(ms(), false);
        rollflaeche::stand().is_none()
    });

    // Zu wenig: im Programm, und danach wieder frei
    let frei = |n: usize| [&TEST_SYSTEM_FREI, &TEST_SYSTEM_GESAMT].iter().for_each(|t| t.store(n, SeqCst));
    frei(1800 * KB);
    let vorher = belegt();
    let mehr = wischen(&mut voll);
    assert!(rollflaeche::stand().is_some_and(|s| s.zeigt) && mehr > ring, "{} KB im Programm", mehr / KB);
    sys::eingabe::roll_los((0.0, 0.0), ms());
    warten("Der Ring bleibt im Programm", || {
        sys::eingabe::roll_takt(ms(), false);
        rollflaeche::stand().is_none() && belegt() < vorher + 100 * KB
    });

    // Für den Ring reicht es (im Programm), für den Streifen nicht, den das
    // Programm zeichnet (am Stück im System): Es rollt selbst weiter.
    // Vorher holte das System ihn ungefragt, und der App-Store stürzte ab
    // (Waveshare 28.12., neben drei offenen Programmen)
    TEST_SYSTEM_FREI.store(64 * KB, SeqCst);
    let streifen = STREIFEN.load(SeqCst);
    wischen(&mut voll);
    assert_eq!(STREIFEN.load(SeqCst), streifen, "Streifen ohne Platz");
    assert!(rollflaeche::stand().is_none_or(|s| !s.zeigt), "{:?}", rollflaeche::stand());
    sys::eingabe::roll_los((0.0, 0.0), ms());
    warten("Die Liste rollt noch", || {
        sys::eingabe::roll_takt(ms(), false);
        rollflaeche::stand().is_none()
    });
    // (ist wieder Platz, rollt es wie zuvor)
    frei(1800 * KB);
    wischen(&mut voll);
    assert!(rollflaeche::stand().is_some_and(|s| s.zeigt) && STREIFEN.load(SeqCst) > streifen);
    sys::eingabe::roll_los((0.0, 0.0), ms());
    warten("Der Ring bleibt nach dem Engpass", || {
        sys::eingabe::roll_takt(ms(), false);
        rollflaeche::stand().is_none() && belegt() < vorher + 100 * KB
    });

    // Endet das Programm, während es rollt, bleibt nichts zurück
    let abgelehnt = kern::heap::abgelehnte_freigaben();
    assert!(wischen(&mut voll) > ring);
    kern::beende(pid);
    warten("Das Programm endet nicht", || {
        kern::aufraeumen();
        sys::mitlesen(&mut voll, None);
        kern::liste().is_empty()
    });
    kern::aufraeumen();
    assert_eq!(kern::heap::abgelehnte_freigaben(), abgelehnt);

    // Auch im Programm kein Platz: wie früher, ohne Ring
    frei(usize::MAX);
    kern::starte_name("klein").unwrap();
    warten("Das zweite Fenster kommt nicht", rollflaeche::zu_rollen);
    frei(1800 * KB);
    assert!(wischen(&mut voll) < 100 * KB);
}
