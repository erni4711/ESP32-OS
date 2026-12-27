//! Q2.2 (PC): Zwischen „Neuzeichnen beginnen“ (12.1) und „beenden“ (12.2)
//! übernimmt der Bildschirm ein Fenster nicht – ein halb gezeichnetes
//! Fenster kommt nie auf den Schirm. Ein Programm, das 12.2 nicht aufruft,
//! hält den Schirm höchstens 400 ms an.
use core::sync::atomic::{AtomicU32, Ordering};
use kern::{KernAlloc, ProgrammEintrag, sys};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// 0 = warten, 1 = rot (halb) → grün, 2 = rot ohne 12.2,
/// 3 = wie 1 mit 12.3 (Knöpfe bleiben), 4 = blau (ganz),
/// 5 = 80 ms neu zeichnen ohne Änderung, 6 = 12× ohne Pause neu zeichnen
/// (abwechselnd grün und weiss)
static SCHRITT: AtomicU32 = AtomicU32::new(0);
/// Programm ist mit dem Schritt fertig
static FERTIG: AtomicU32 = AtomicU32::new(0);

const ROT: u32 = 0xFF0000;
const GRUEN: u32 = 0x00FF00;
const WEISS: u32 = 0xFFFFFF;
const BLAU: u32 = 0x0000FF;

fn maler() {
    sys::neuzeichnen(1);
    sys::fenster(100 << 16 | 199, 100 << 16 | 99, 0x01_000000 | WEISS, 0, None);
    // unsichtbarer Knopf über dem ganzen Fenster (für 12.3)
    sys::knopf(199, 99, 0x4000_0000 | 5, 0);
    sys::neuzeichnen(2);
    loop {
        match SCHRITT.swap(0, Ordering::SeqCst) {
            3 => {
                sys::neuzeichnen(3);
                sys::rechteck(200, 100, ROT);
                std::thread::sleep(Duration::from_millis(60));
                sys::rechteck(200, 100, WEISS);
                sys::neuzeichnen(2);
                FERTIG.store(3, Ordering::SeqCst);
            }
            1 => {
                sys::neuzeichnen(1);
                sys::rechteck(200, 100, ROT);
                // (so lange braucht am Waveshare ein grosses Fenster)
                std::thread::sleep(Duration::from_millis(230));
                sys::rechteck(200, 100, GRUEN);
                // 12.1 hat die Knöpfe gelöscht: wie jedes Programm neu anlegen
                sys::knopf(199, 99, 0x4000_0000 | 5, 0);
                sys::neuzeichnen(2);
                FERTIG.store(1, Ordering::SeqCst);
            }
            4 => {
                sys::neuzeichnen(3);
                sys::rechteck(200, 100, BLAU);
                sys::neuzeichnen(2);
                FERTIG.store(4, Ordering::SeqCst);
            }
            5 => {
                sys::neuzeichnen(3);
                std::thread::sleep(Duration::from_millis(80));
                sys::rechteck(200, 100, BLAU);
                sys::neuzeichnen(2);
                FERTIG.store(5, Ordering::SeqCst);
            }
            6 => {
                for n in 0..12 {
                    sys::neuzeichnen(3);
                    sys::rechteck(200, 100, if n % 2 == 0 { GRUEN } else { WEISS });
                    std::thread::sleep(Duration::from_millis(40));
                    sys::neuzeichnen(2);
                }
                FERTIG.store(6, Ordering::SeqCst);
            }
            2 => {
                sys::neuzeichnen(1);
                sys::rechteck(200, 100, ROT);
                FERTIG.store(2, Ordering::SeqCst);
                // 12.2 kommt nie
                loop {
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
            _ => std::thread::sleep(Duration::from_millis(2)),
        }
    }
}

static P: &[ProgrammEintrag] = &[ProgrammEintrag { name: "maler", heap_kb: 256, bild_kb: 0, stapel_kb: 64, start: maler }];

/// Farbe in der Mitte des Fensters im zuletzt zusammengesetzten Bild.
fn mitte(s: &mut sys::Schirm, i: &mut usize) -> u32 {
    if let Some(n) = s.aktualisieren().expect("Bildpuffer") {
        *i = n;
    }
    let p = &s.puffer[*i];
    kern::grafik::von565(p.px[150 * p.w + 200]) & 0xFF_FFFF
}

#[test]
fn halb_gezeichnetes_fenster_nie_sichtbar() {
    kern::init(&kern::PC, P);
    kern::fenster::bildschirm(640, 360);
    kern::starte_name("maler").unwrap();
    let mut s = sys::Schirm::default();
    let mut i = 0;
    let t = Instant::now();
    while mitte(&mut s, &mut i) != WEISS {
        assert!(t.elapsed() < Duration::from_secs(3), "Fenster erscheint");
        std::thread::sleep(Duration::from_millis(2));
    }
    // 1) rot (halb) → grün: rot nie, danach grün
    SCHRITT.store(1, Ordering::SeqCst);
    let t = Instant::now();
    let mut gesehen = Vec::new();
    loop {
        let c = mitte(&mut s, &mut i);
        assert_ne!(c, ROT, "halb gezeichnetes Fenster sichtbar nach {:?}", t.elapsed());
        if gesehen.last() != Some(&c) {
            gesehen.push(c);
        }
        if FERTIG.load(Ordering::SeqCst) == 1 && c == GRUEN {
            break;
        }
        assert!(t.elapsed() < Duration::from_secs(3), "grün erscheint (gesehen {gesehen:x?})");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(gesehen, [WEISS, GRUEN], "nur ganze Bilder");
    // 1b) 12.3: ebenso nie rot, und der Knopf bleibt die ganze Zeit bestehen
    let knoepfe = || {
        kern::fenster::mit_welt(|w| {
            w.slots.iter().flatten().filter_map(|f| f.fenster.as_ref()).map(|f| f.knoepfe.iter().filter(|k| k.id == 5).count()).sum::<usize>()
        })
    };
    assert_eq!(knoepfe(), 1, "Knopf vorhanden");
    SCHRITT.store(3, Ordering::SeqCst);
    let t = Instant::now();
    let mut gesehen = Vec::new();
    loop {
        let c = mitte(&mut s, &mut i);
        assert_ne!(c, ROT, "12.3: halb gezeichnet sichtbar nach {:?}", t.elapsed());
        assert_eq!(knoepfe(), 1, "12.3: Knopf bleibt während des Neuzeichnens");
        if gesehen.last() != Some(&c) {
            gesehen.push(c);
        }
        if FERTIG.load(Ordering::SeqCst) == 3 && c == WEISS {
            break;
        }
        assert!(t.elapsed() < Duration::from_secs(3), "weiss erscheint (gesehen {gesehen:x?})");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(gesehen, [GRUEN, WEISS], "12.3: nur ganze Bilder");
    // 1c) Review Q2: Fenster wird blau (ein Bild), dann zeichnet das
    // Programm neu, während sich anderswo etwas ändert. Das nächste Bild
    // (anderer Puffer) darf im Fenster nicht den Stand von vor zwei
    // Bildern (weiss) zeigen.
    SCHRITT.store(4, Ordering::SeqCst);
    let t = Instant::now();
    while FERTIG.load(Ordering::SeqCst) != 4 || mitte(&mut s, &mut i) != BLAU {
        assert!(t.elapsed() < Duration::from_secs(3), "blau erscheint");
        std::thread::sleep(Duration::from_millis(1));
    }
    SCHRITT.store(5, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(20));
    kern::fenster::mit_welt(|w| w.markiere(kern::grafik::Clip { x0: 0, y0: 0, x1: 20, y1: 20 }));
    let vorher = i;
    let c = mitte(&mut s, &mut i);
    assert_ne!(i, vorher, "anderer Puffer zusammengesetzt");
    assert_eq!(c, BLAU, "gehaltenes Fenster zeigt den jetzigen Stand, nicht den von vor zwei Bildern");
    while FERTIG.load(Ordering::SeqCst) != 5 {
        std::thread::sleep(Duration::from_millis(1));
    }
    // 1d) Review Q2: zeichnet ein Programm ohne Pause neu, zeigt der
    // Schirm trotzdem laufend einen Stand (sonst stünde das Fenster bis zum
    // Ende still)
    SCHRITT.store(6, Ordering::SeqCst);
    let mut wechsel = 0;
    let mut letzte = mitte(&mut s, &mut i);
    while FERTIG.load(Ordering::SeqCst) != 6 {
        let c = mitte(&mut s, &mut i);
        if c != letzte {
            wechsel += 1;
            letzte = c;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(wechsel >= 2, "Fenster steht beim Neuzeichnen ohne Pause still ({wechsel} Wechsel in 480 ms)");
    // Pause mit Bildern: das nächste Halten beginnt frisch
    for _ in 0..40 {
        mitte(&mut s, &mut i);
        std::thread::sleep(Duration::from_millis(2));
    }
    // 1e) H4: Solange der Finger das Fenster zieht, wartet das Programm mit
    // dem Malen; es bewegt sich weiter und wird danach grün.
    let zug = |dx: i32| {
        kern::fenster::mit_welt(|w| {
            let s = w.slots.iter().position(|f| f.as_ref().is_some_and(|f| f.fenster.is_some())).unwrap();
            w.verschieben(s, dx, 0);
        })
    };
    zug(1);
    SCHRITT.store(1, Ordering::SeqCst);
    for n in 0..20 {
        zug(if n % 2 == 0 { -1 } else { 1 });
        std::thread::sleep(Duration::from_millis(10));
        assert_ne!(FERTIG.load(Ordering::SeqCst), 1, "malt unter dem Finger");
    }
    // … auch, wenn er kurz loslässt und nachfasst
    kern::fenster::mit_welt(|w| w.verschieben_ende());
    std::thread::sleep(Duration::from_millis(60));
    assert_ne!(FERTIG.load(Ordering::SeqCst), 1, "malt beim Nachfassen");
    kern::fenster::mit_welt(|w| {
        let s = w.slots.iter().position(|f| f.as_ref().is_some_and(|f| f.fenster.is_some())).unwrap();
        w.greifen(s);
    });
    std::thread::sleep(Duration::from_millis(400));
    assert_ne!(FERTIG.load(Ordering::SeqCst), 1, "malt unter dem ruhenden Finger");
    // (nur berührt, nicht bewegt: beim Loslassen sofort)
    kern::fenster::mit_welt(|w| w.verschieben_ende());
    let t = Instant::now();
    while FERTIG.load(Ordering::SeqCst) != 1 || mitte(&mut s, &mut i) != GRUEN {
        assert!(t.elapsed() < Duration::from_millis(500), "malt nach dem Loslassen");
        std::thread::sleep(Duration::from_millis(1));
    }
    // 1f) Als Antwort auf eine Berührung zählt nur, was sich am berührten
    // Fenster ändert, nicht eine Uhr daneben
    kern::fenster::mit_welt(|w| {
        use kern::fenster::ANDERES;
        let s = w.slots.iter().position(|f| f.as_ref().is_some_and(|f| f.fenster.is_some())).unwrap();
        let (r, h) = (w.fenster_rechteck(s), w.fenster_huelle(s));
        let daneben = kern::grafik::Clip { x0: h.x1 + 8, y0: r.y0, x1: h.x1 + 16, y1: r.y0 + 8 };
        for (ort, stelle, soll) in [((r.x0 + 9, r.y0 + 9), daneben, false), ((r.x0 + 9, r.y0 + 9), r, true), ((h.x1 + 9, r.y0 + 2), daneben, true)] {
            w.aufgesetzt(ort.0, ort.1);
            ANDERES.store(false, Ordering::SeqCst);
            w.markiere(stelle);
            assert_eq!(ANDERES.load(Ordering::SeqCst), soll, "Finger bei {ort:?}, neu {stelle:?}");
        }
    });
    // 2) ohne 12.2: nach höchstens 400 ms (+ Spielraum) trotzdem sichtbar
    SCHRITT.store(2, Ordering::SeqCst);
    while FERTIG.load(Ordering::SeqCst) != 2 {
        std::thread::sleep(Duration::from_millis(1));
    }
    let t = Instant::now();
    while mitte(&mut s, &mut i) != ROT {
        assert!(t.elapsed() < Duration::from_millis(900), "Fenster ohne 12.2 hält den Schirm nicht an");
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(t.elapsed() >= Duration::from_millis(300), "erst nach der Haltezeit sichtbar ({:?})", t.elapsed());
}
