//! Rollt eine Liste noch aus, hält ein Finger auf ihr sie nur an. Setzt er
//! daneben auf (ein Reiter, ein Knopf im Kopf), gilt sein Tipp: In den
//! Nachrichten ging er am Waveshare verloren (25.12.).

use kern::grafik::Puffer;
use kern::kacheln::{Kachelschirm, kachel};
use kern::mass::{self, Mass};
use kern::rollflaeche::{self, Auftrag, Grenzen, Griff, Sicht};
use kern::sys::eingabe;
use kern::{KernAlloc, ProgrammEintrag, fenster, sys, thema, zeit};
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

static KNOPF: AtomicU32 = AtomicU32::new(0);

/// Oben ein Knopf (30, 20, 120 × 40), darunter eine lange Liste.
fn programm() {
    let l = (10, 80, 420, 180);
    let s = Sicht { nr: 0, seite: 0, l, inhalt: 80 * 40, zeilen: (0, 40), grenzen: Grenzen::KEINE, leiste: (426, 80, 4, 180), leiste_rand: 0, leiste_alt: None, eigener_grund: false, kanten: false, deckend: None };
    let malen = |oben: i32, von: i32, bis: i32| {
        sys::malbereich(Some(l));
        sys::malen(|z| (von / 40..=bis / 40).for_each(|i| z.rechteck(20, 84 + i * 40 - oben, 90 + i * 7 % 60, 20, 0x20_3040 + 0x05_0903 * i as u32)));
        sys::malbereich(None);
    };
    let neu = |oben: &mut i32| {
        sys::neuzeichnen(1);
        sys::fenster(70 << 16 | 460, 40 << 16 | 300, 0x33_DDEEFF, 0, Some("Liste"));
        sys::knopf(30 << 16 | 120, 20 << 16 | 40, 7, 0x10_70C0);
        *oben = rollflaeche::lage(0, 0, *oben);
        malen(*oben, *oben, *oben + l.3);
        rollflaeche::anmelden(s, *oben);
        sys::neuzeichnen(2);
    };
    let mut oben = 0;
    loop {
        match sys::warte_ereignis_max(1) {
            1 => neu(&mut oben),
            3 => KNOPF.store(sys::knopf_id() >> 8, SeqCst),
            _ => {}
        }
        loop {
            match rollflaeche::auftrag(0) {
                Auftrag::Nichts => break,
                Auftrag::Grund => {}
                Auftrag::Streifen(t) => malen(t.oben, t.von, t.bis),
                Auftrag::Stand(o) => oben = o,
                Auftrag::Neu(o) => {
                    oben = o;
                    neu(&mut oben);
                }
            }
        }
    }
}

static P: &[ProgrammEintrag] = &[ProgrammEintrag { name: "liste", heap_kb: 512, bild_kb: 0, stapel_kb: 128, start: programm }];

#[test]
fn tipp_neben_der_rollenden_liste_gilt() {
    kern::init(&kern::PC, P);
    thema::STIL.store(thema::SCHLICHT, SeqCst);
    mass::display_setzen(Mass::EINS);
    fenster::bildschirm(640, 360);
    kern::starte_name("liste").unwrap();
    let bis = Instant::now() + Duration::from_secs(60);
    let warten = || {
        assert!(Instant::now() < bis, "dauert zu lange");
        std::thread::sleep(Duration::from_millis(3));
    };
    let ms = || zeit::nanos() / 1_000_000;
    let (mut schirm, mut k) = (Kachelschirm::<1>::default(), Puffer::fuer_display(kachel().0 as usize, kachel().1 as usize, 0));
    let mut bild = || {
        schirm.aktualisieren(0, &mut |a| (0..a.anzahl()).for_each(|i| a.zeichnen(i, &mut k)));
    };
    while !rollflaeche::zu_rollen() {
        bild();
        warten();
    }
    // Mitte des Knopfs und ein Punkt auf der Liste
    let knopf = kern::kern_abschnitt(|| fenster::knopf_mitte("liste", 7)).unwrap();
    let liste = (knopf.0 + 110, knopf.1 + 140);
    let mut schwung = || {
        eingabe::roll_fassen(liste.0, liste.1, ms());
        for i in 1..10 {
            eingabe::roll_ziehen((liste.0, liste.1 - 8 * i), (0, 8 * i), i == 1, true, ms());
            bild();
            warten();
        }
        eingabe::roll_los((0.0, 1.5), ms());
        for _ in 0..5 {
            eingabe::roll_takt(ms(), false);
            bild();
            warten();
        }
        assert!(rollflaeche::stand().is_some_and(|s| !s.ruht), "rollt nicht aus: {:?}", rollflaeche::stand());
    };
    // Auf der Liste: angehalten, kein Tippen
    schwung();
    assert_eq!(eingabe::roll_fassen(liste.0, liste.1, ms()), Griff::Angehalten);
    eingabe::roll_los((0.0, 0.0), ms());
    // Daneben: Sie steht, und der Knopf bekommt seinen Tipp
    schwung();
    assert_ne!(eingabe::roll_fassen(knopf.0, knopf.1, ms()), Griff::Angehalten, "der Tipp auf den Knopf ging verloren");
    assert!(rollflaeche::stand().is_none_or(|s| s.ruht), "rollt weiter: {:?}", rollflaeche::stand());
    eingabe::maus(knopf.0, knopf.1, 1);
    eingabe::maus(knopf.0, knopf.1, 0);
    while KNOPF.load(SeqCst) != 7 {
        eingabe::roll_takt(ms(), false);
        warten();
    }
}
