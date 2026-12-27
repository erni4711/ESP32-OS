//! H6: Ein Programm, das Bild an Bild zeichnet (eine Seite unter dem Finger
//! verschieben), zeigt jedes fertige Bild. Vorher begann es das nächste, bevor
//! die Ausgabe das vorige genommen hatte, und die hielt das Fenster zurück.
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::SeqCst};
use kern::grafik::Puffer;
use kern::kacheln::{Kachelschirm, kachel};
use kern::mass::{self, Mass};
use kern::{KernAlloc, ProgrammEintrag, fenster, sys};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// Bilder, die das Programm fertig gezeichnet hat
static GEMALT: AtomicU32 = AtomicU32::new(0);
static LOS: AtomicBool = AtomicBool::new(false);
/// So lange (µs) wartete es mindestens auf die Ausgabe
static GEWARTET: AtomicU32 = AtomicU32::new(u32::MAX);

fn eilig() {
    sys::neuzeichnen(1);
    sys::fenster(100 << 16 | 199, 100 << 16 | 99, 0x01_FFFFFF, 0, None);
    sys::neuzeichnen(2);
    loop {
        if !LOS.load(SeqCst) {
            sys::warte_ereignis_max(1);
            continue;
        }
        let n = GEMALT.load(SeqCst) + 1;
        let ab = Instant::now();
        sys::neuzeichnen(3);
        GEWARTET.fetch_min(ab.elapsed().as_micros() as u32, SeqCst);
        sys::rechteck(200, 100, [0xFF0000, 0x00FF00, 0x0000FF][n as usize % 3]);
        std::thread::sleep(Duration::from_millis(6));
        sys::neuzeichnen(2);
        GEMALT.store(n, SeqCst);
    }
}

static P: &[ProgrammEintrag] = &[ProgrammEintrag { name: "eilig", heap_kb: 256, bild_kb: 0, stapel_kb: 128, start: eilig }];

#[test]
fn jedes_fertige_bild_ist_zu_sehen() {
    kern::init(&kern::PC, P);
    fenster::BEWEGUNG.store(false, SeqCst);
    mass::display_setzen(Mass::ZWEI);
    fenster::bildschirm(640, 360);
    let (kw, kh) = kachel();
    let mut schirm = Kachelschirm::<3>::default();
    let mut bild = Puffer::fuer_display(kw as usize, kh as usize, 0);
    let mut ziel = 0;
    // Ein Bild des Displays; liefert die Farbe mitten im Fenster, wenn es
    // dort neu ist
    let mut naechstes = || {
        let mut farbe = None;
        let neu = schirm.aktualisieren(ziel, &mut |a| {
            for i in 0..a.anzahl() {
                let c = a.stueck(i);
                a.zeichnen(i, &mut bild);
                if c.x0 <= 192 && 192 < c.x1 && c.y0 <= 144 && 144 < c.y1 {
                    let m = bild.mass;
                    farbe = Some(bild.px[(m.kante(144 - c.y0) * bild.gw() as i32 + m.kante(192 - c.x0)) as usize]);
                }
            }
        });
        ziel = if neu { (ziel + 1) % 3 } else { ziel };
        std::thread::sleep(Duration::from_millis(8));
        farbe
    };
    kern::starte_name("eilig").unwrap();
    let ab = Instant::now();
    while ab.elapsed() < Duration::from_millis(300) {
        naechstes();
    }
    LOS.store(true, SeqCst);
    let (ab, mut gesehen, mut zuletzt) = (Instant::now(), 0, None);
    while ab.elapsed() < Duration::from_millis(1500) {
        if let Some(f) = naechstes()
            && zuletzt != Some(f)
        {
            (gesehen, zuletzt) = (gesehen + 1, Some(f));
        }
    }
    LOS.store(false, SeqCst);
    let gemalt = GEMALT.load(SeqCst);
    println!("{gemalt} Bilder gemalt, {gesehen} gesehen");
    assert!(gemalt >= 20 && gesehen * 10 >= gemalt * 9, "{gemalt} Bilder gemalt, nur {gesehen} zu sehen");

    // Steht die Ausgabe (Bildschirm aus), wartet auch das Programm nicht
    std::thread::sleep(Duration::from_millis(200));
    let vorher = GEMALT.load(SeqCst);
    GEWARTET.store(u32::MAX, SeqCst);
    LOS.store(true, SeqCst);
    while GEMALT.load(SeqCst) < vorher + 20 {
        std::thread::sleep(Duration::from_millis(1));
    }
    LOS.store(false, SeqCst);
    let us = GEWARTET.load(SeqCst);
    assert!(us < 10_000, "das Programm wartet {us} µs auf eine Ausgabe, die steht");
}
