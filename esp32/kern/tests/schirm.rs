//! K5-Nachweis (PC-Teil): Dirty-Rect-Doppelpuffer liefert dasselbe Bild wie
//! vollständiges Zusammensetzen und setzt bei kleinen Änderungen wenig neu.

use kern::sys::{self, Schirm};
use kern::{KernAlloc, ProgrammEintrag};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

static SCHRITT: AtomicU32 = AtomicU32::new(0);
static FERTIG: AtomicU32 = AtomicU32::new(0);

fn prog() {
    let mut zuletzt = u32::MAX;
    loop {
        let s = SCHRITT.load(Ordering::SeqCst);
        if s != zuletzt {
            match s {
                0 => {
                    sys::pruefe_ereignis();
                    sys::fenster(50 << 16 | 199, 40 << 16 | 149, 0x33_FFFFFF, 0, Some("Dirty"));
                }
                1 => sys::pixel(10, 10, 0xFF0000),
                2 => sys::rechteck(20 << 16 | 30, 20 << 16 | 10, 0x00FF00),
                3 => sys::fenster_bewegen(300, 150, -1, -1),
                4 => sys::text(5 << 16 | 60, 0x90_000000, b"Text\0", 0, 0),
                _ => {}
            }
            zuletzt = s;
            FERTIG.store(s + 1, Ordering::SeqCst);
        }
        sys::warte_ereignis_max(1);
    }
}

static P: &[ProgrammEintrag] = &[ProgrammEintrag { name: "dirty", heap_kb: 256, stapel_kb: 128, start: prog }];

fn vergleiche(schirm: &mut Schirm) -> i64 {
    // zwei Runden, damit beide Puffer aktuell sind
    let mut fl = 0;
    for _ in 0..2 {
        if let Some(i) = schirm.aktualisieren().expect("Bildpuffer") {
            fl = fl.max(schirm.letzte_flaeche);
            let (_, _, voll) = sys::foto();
            let teil: Vec<u32> = schirm.puffer[i].px.iter().map(|&c| kern::grafik::von565(c)).collect();
            assert!(teil == voll, "Teilbild weicht vom Vollbild ab");
        }
    }
    fl
}

fn vergleiche_streifen() {
    kern::kern_abschnitt(|| {
        kern::fenster::mit_welt(|welt| {
            let (w, h) = (welt.w as usize, welt.h as usize);
            let mut voll = kern::grafik::Puffer::neu(w, h, 0);
            welt.komponieren(&mut voll);
            for y in (0..h).step_by(37) {
                let rows = (h - y).min(37);
                let mut streifen = kern::grafik::Puffer::neu(w, rows, 0);
                welt.komponieren_streifen(&mut streifen, y);
                assert_eq!(streifen.px, voll.px[y * w..(y + rows) * w], "Streifen bei Zeile {y}");
            }
        })
    });
}

#[test]
fn dirty_rects_gleich_vollbild_und_klein() {
    kern::init(&kern::PC, P);
    kern::fenster::bildschirm(1280, 800);
    let mut begrenzt = Schirm::default();
    let fehlversuch = |s: &mut Schirm, block, gesamt| {
        kern::grafik::TEST_SYSTEM_FREI.store(block, Ordering::SeqCst);
        kern::grafik::TEST_SYSTEM_GESAMT.store(gesamt, Ordering::SeqCst);
        let ergebnis = s.aktualisieren();
        kern::grafik::TEST_SYSTEM_FREI.store(usize::MAX, Ordering::SeqCst);
        kern::grafik::TEST_SYSTEM_GESAMT.store(usize::MAX, Ordering::SeqCst);
        assert_eq!(ergebnis, Err(sys::SchirmFehler::SpeicherVoll));
    };
    let bytes = 1280 * 800 * 2;
    fehlversuch(&mut begrenzt, bytes - 1, 8 * 1024 * 1024);
    fehlversuch(&mut begrenzt, bytes, bytes + kern::grafik::RESERVE - 1);
    assert_eq!((begrenzt.puffer[0].w, begrenzt.puffer[0].h), (1, 1));
    kern::grafik::TEST_SYSTEM_FREI.store(bytes, Ordering::SeqCst);
    kern::grafik::TEST_SYSTEM_GESAMT.store(bytes + kern::grafik::RESERVE, Ordering::SeqCst);
    let erster = begrenzt.aktualisieren();
    kern::grafik::TEST_SYSTEM_FREI.store(usize::MAX, Ordering::SeqCst);
    kern::grafik::TEST_SYSTEM_GESAMT.store(usize::MAX, Ordering::SeqCst);
    let erster = erster.unwrap().unwrap();
    kern::kern_abschnitt(|| kern::fenster::mit_welt(|w| {
        w.hintergrund = 0xff0000;
        w.markiere(kern::grafik::Clip { x0: 0, y0: 0, x1: 1280, y1: 800 });
    }));
    fehlversuch(&mut begrenzt, bytes - 1, 8 * 1024 * 1024);
    let zweiter = begrenzt.aktualisieren().unwrap().unwrap();
    assert_ne!(erster, zweiter);
    assert!(begrenzt.puffer[zweiter].px.iter().all(|&p| p == kern::grafik::zu565(0xff0000)));
    let erneut = begrenzt.aktualisieren().unwrap().unwrap();
    assert_eq!(erneut, erster);
    assert!(begrenzt.puffer[erneut].px.iter().all(|&p| p == kern::grafik::zu565(0xff0000)));
    kern::fenster::bildschirm(1280, 720);
    fehlversuch(&mut begrenzt, 1280 * 720 * 2 - 1, 8 * 1024 * 1024);
    assert!(begrenzt.puffer.iter().all(|p| (p.w, p.h) == (1280, 800)));
    let resized = begrenzt.aktualisieren().unwrap().unwrap();
    assert_eq!((begrenzt.puffer[resized].w, begrenzt.puffer[resized].h), (1280, 720));
    drop(begrenzt);
    kern::fenster::bildschirm(640, 360);
    let mut schirm = Schirm::default();
    let pid = kern::starte_name("dirty").unwrap();
    let t = Instant::now();
    let mut flaechen = Vec::new();
    for s in 0..5 {
        SCHRITT.store(s, Ordering::SeqCst);
        while FERTIG.load(Ordering::SeqCst) != s + 1 {
            assert!(t.elapsed() < Duration::from_secs(5), "Schritt {s}");
            std::thread::sleep(Duration::from_millis(2));
        }
        std::thread::sleep(Duration::from_millis(5));
        flaechen.push(vergleiche(&mut schirm));
        if s == 1 {
            // O1: nur die Zeile des Pixels hat sich geändert
            let z = schirm.letzte_zeilen.expect("Zeilen");
            assert!(z.1 - z.0 <= 2 && z.0 > 0, "Zeilen nach dem Pixel: {z:?}");
        }
        if s == 0 {
            // Start: beide Puffer wurden neu angelegt, einmal leer nachziehen
            vergleiche(&mut schirm);
        }
        if s == 0 || s == 3 {
            vergleiche_streifen();
        }
    }
    let (_, _, erwartet) = sys::foto();
    kern::kern_abschnitt(|| kern::fenster::mit_welt(|w| {
        w.alles();
        let faden = w.slots.iter_mut().flatten().find(|f| f.name == "dirty").unwrap();
        faden.neuzeichnen_seit = Some(kern::zeit::nanos());
    }));
    let mut streifen = kern::grafik::Puffer::neu(640, 37, 0);
    assert_eq!(
        sys::streifen_ausgeben(&mut streifen, |_, _| -> Result<(), ()> { panic!("halb gezeichnetes Fenster") }),
        Ok(false)
    );
    kern::kern_abschnitt(|| kern::fenster::mit_welt(|w| {
        w.slots.iter_mut().flatten().find(|f| f.name == "dirty").unwrap().neuzeichnen_seit = None;
    }));
    let mut aufrufe = 0;
    let fehlgeschlagen = sys::streifen_ausgeben(&mut streifen, |_, _| {
        aufrufe += 1;
        if aufrufe == 2 { Err("Ausgabe fehlgeschlagen") } else { Ok(()) }
    });
    assert_eq!(fehlgeschlagen, Err("Ausgabe fehlgeschlagen"));
    assert_eq!(streifen.h, 37);
    let mut bild = vec![0u32; 640 * 360];
    let gezeichnet = sys::streifen_ausgeben(&mut streifen, |y, p| {
        for (ziel, &quelle) in bild[y * 640..(y + p.h) * 640].iter_mut().zip(&p.px) {
            *ziel = kern::grafik::von565(quelle);
        }
        Ok::<(), ()>(())
    });
    assert_eq!(gezeichnet, Ok(true));
    assert_eq!(bild, erwartet, "Streifenausgabe weicht vom Vollbild ab");
    assert_eq!(streifen.h, 37);
    assert_eq!(sys::streifen_ausgeben(&mut streifen, |_, _| Ok::<(), ()>(())), Ok(false));
    // ohne Änderung: nichts zu tun
    assert!(schirm.aktualisieren().unwrap().is_none() && schirm.aktualisieren().unwrap().is_none());
    // Pixel und kleines Rechteck setzen nur winzige Flächen neu
    eprintln!("Flächen je Schritt: {flaechen:?}");
    assert!(flaechen[1] <= 4, "Pixel: {}", flaechen[1]);
    assert!(flaechen[2] <= 31 * 11 * 2, "Rechteck: {}", flaechen[2]);
    // Verschieben: alter + neuer Platz (2 × 200×150), weniger als halber Schirm
    assert!(flaechen[3] <= 2 * 200 * 150 && flaechen[3] < 640 * 360 / 2, "Verschieben: {}", flaechen[3]);
    eprintln!("Flächen je Schritt: {flaechen:?}");
    kern::beende(pid);
}

/// O1: Gleiche Felder aus beiden Bildern des Doppelpuffers zählen einmal;
/// statt des ganzen Bildschirms wird höchstens die Hülle zusammengesetzt.
#[test]
fn rechtecke_zusammenfassen_scrollen() {
    use kern::grafik::Clip;
    let feld = Clip { x0: 5, y0: 40, x1: 635, y1: 300 };
    // Scrollen: dasselbe Feld jetzt und im vorigen Bild, dazu der Rollbalken
    let balken = Clip { x0: 630, y0: 40, x1: 640, y1: 300 };
    let r = sys::rechtecke_zusammenfassen(vec![feld, balken, feld]);
    let huelle = Clip { x0: 5, y0: 40, x1: 640, y1: 300 };
    assert_eq!(r, vec![huelle], "ein Feld plus Rollbalken → Hülle");
    assert!(huelle.flaeche() < 640 * 360, "nicht der ganze Bildschirm");
    // enthaltenes Rechteck entfällt, getrennte kleine bleiben einzeln
    let klein = Clip { x0: 10, y0: 50, x1: 20, y1: 60 };
    assert_eq!(sys::rechtecke_zusammenfassen(vec![feld, klein]), vec![feld]);
    let a = Clip { x0: 0, y0: 0, x1: 10, y1: 10 };
    let b = Clip { x0: 600, y0: 300, x1: 610, y1: 310 };
    assert_eq!(sys::rechtecke_zusammenfassen(vec![a, b, a]), vec![a, b]);
    assert!(sys::rechtecke_zusammenfassen(vec![]).is_empty());
}

#[test]
fn streifen_mit_ueberlappenden_fenstern_und_zeiger() {
    use kern::fenster::{Fenster, Welt};
    use kern::grafik::Puffer;

    let mut welt = Welt::neu(83, 79);
    welt.hintergrund = 0x123456;
    welt.hintergrund_bild = Some(Puffer::neu(83, 79, 0x456789));
    for (tid, x, y, farbe) in [(1, 3, 5, 0xff0000), (2, 20, 33, 0x00ff00)] {
        welt.faden_neu(tid, tid, "test");
        let slot = welt.slot_von(tid).unwrap();
        welt.slots[slot].as_mut().unwrap().fenster = Some(Fenster {
            x,
            y,
            w: 45,
            h: 40,
            stil: 1,
            flags: 0,
            arbeit: 0,
            kopf: 0,
            titel: String::new(),
            buf: Puffer::neu(45, 40, farbe),
            knoepfe: Vec::new(),
            knoepfe_vorher: Vec::new(),
            minimiert: false,
            vor_max: None,
            immer_oben: false,
            unbeweglich: false,
            ebene: 0,
            zeiger: 0,
            zeichenflaeche: None,
            versatz: 0,
        });
        welt.stapel.push(slot);
    }
    welt.touchpad = true;
    welt.maus.x = 35;
    welt.maus.y = 36;

    let mut voll = Puffer::neu(83, 79, 0);
    welt.komponieren(&mut voll);
    for y in (0..79).step_by(13) {
        let rows = (79 - y).min(13);
        let mut streifen = Puffer::neu(83, rows, 0);
        welt.komponieren_streifen(&mut streifen, y);
        assert_eq!(streifen.px, voll.px[y * 83..(y + rows) * 83], "Streifen bei Zeile {y}");
    }
}
