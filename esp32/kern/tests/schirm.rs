//! K5-Nachweis (PC-Teil): Dirty-Rect-Doppelpuffer liefert dasselbe Bild wie
//! vollständiges Zusammensetzen und setzt bei kleinen Änderungen wenig neu.

use kern::sys::{self, Schirm};
use kern::{KernAlloc, ProgrammEintrag};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

static SCHRITT: AtomicU32 = AtomicU32::new(0);
static FERTIG: AtomicU32 = AtomicU32::new(0);

struct TestFoto {
    pixel: Arc<[u16]>,
    flip: bool,
}

impl sys::DirektFoto for TestFoto {
    fn pixel(&self) -> &[u16] { &self.pixel }
    fn flip(&self) -> bool { self.flip }
}

struct TestFotoQuelle(Mutex<TestFoto>);

impl sys::DirektFotoQuelle for TestFotoQuelle {
    fn aufnehmen(&self) -> Result<Box<dyn sys::DirektFoto>, String> {
        let foto = self.0.lock().map_err(|e| e.to_string())?;
        Ok(Box::new(TestFoto { pixel: Arc::clone(&foto.pixel), flip: foto.flip }))
    }
}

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
                5 | 9 => sys::neuzeichnen(1),
                6 => sys::neuzeichnen(3),
                7 | 8 | 10 => sys::neuzeichnen(2),
                11 => sys::pixel(10, 30, 0xFF0000),
                12 => sys::blit(0, [20, 40, 1, 1, 0, 0, 1, 1], &[0, 255, 0, 255], 4),
                13 => {
                    sys::fenster_entfernen();
                    sys::fenster(50 << 16 | 199, 40 << 16 | 149, 0x33_FFFFFF, 0, Some("Direct"));
                }
                14 => sys::fenster_bewegen(320, 170, 179, 119),
                15 => sys::knopf(10 << 16 | 9, 10 << 16 | 9, 8, 0x405080),
                16 => sys::neuzeichnen(1),
                17 => sys::neuzeichnen(2),
                18 => sys::pixel(30, 30, 0x0000FF),
                19 => { sys::neuzeichnen(1); sys::neuzeichnen(2); }
                20 => sys::pixel(10, 80, 0xCC0088),
                21 => {
                    sys::pixel(11, 10, 0x0088CC);
                    sys::pixel(11, 90, 0x88CC00);
                }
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
    kern::thema::STIL.store(kern::thema::OLDSCHOOL, std::sync::atomic::Ordering::Relaxed);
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
            // O1: nur die Stelle des Pixels hat sich geändert
            let [b] = schirm.letzte_bereiche[..] else { panic!("{:?}", schirm.letzte_bereiche) };
            assert!(b.y1 - b.y0 <= 2 && b.y0 > 0 && b.x1 - b.x0 <= 2 && b.x0 > 0, "nach dem Pixel: {b:?}");
        }
        if s == 0 {
            let alle = kern::fenster::fensterpuffer();
            assert!(alle.0 > 0 && alle.1 > 0);
            assert_eq!(kern::fenster::fensterpuffer_wo(|_| true), alle);
            assert_eq!(kern::fenster::fensterpuffer_wo(|_| false), (0, 0));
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
        sys::streifen_ausgeben(&mut streifen, false, |_, _| -> Result<(), ()> { panic!("halb gezeichnetes Fenster") }),
        Ok(false)
    );
    kern::kern_abschnitt(|| kern::fenster::mit_welt(|w| {
        w.slots.iter_mut().flatten().find(|f| f.name == "dirty").unwrap().neuzeichnen_seit = None;
    }));
    let mut snapshot = vec![0u32; 640 * 360];
    let mut row = 0;
    assert_eq!(sys::foto_streifen_mit(&mut streifen, 360, |p| {
        for (ziel, &quelle) in snapshot[row * 640..(row + p.h) * 640].iter_mut().zip(&p.px) {
            *ziel = kern::grafik::von565(quelle);
        }
        row += p.h;
        Ok::<(), ()>(())
    }), Ok(true));
    assert_eq!(snapshot, erwartet);
    assert_eq!(streifen.h, 37);
    let mut snapshot_calls = 0;
    assert_eq!(sys::foto_streifen_mit(&mut streifen, 360, |_| {
        snapshot_calls += 1;
        if snapshot_calls == 10 { Err("stop") } else { Ok(()) }
    }), Err("stop"));
    assert_eq!(streifen.h, 37);
    let mut wrong = kern::grafik::Puffer::neu(639, 37, 0);
    assert_eq!(sys::foto_streifen_mit(&mut wrong, 360, |_| Ok::<(), ()>(())), Ok(false));
    assert_eq!(sys::foto_streifen_mit(&mut streifen, 361, |_| Ok::<(), ()>(())), Ok(false));
    let mut aufrufe = 0;
    let fehlgeschlagen = sys::streifen_ausgeben(&mut streifen, false, |_, _| {
        aufrufe += 1;
        if aufrufe == 2 { Err("Ausgabe fehlgeschlagen") } else { Ok(()) }
    });
    assert_eq!(fehlgeschlagen, Err("Ausgabe fehlgeschlagen"));
    assert_eq!(streifen.h, 37);
    let mut bild = vec![0u32; 640 * 360];
    let gezeichnet = sys::streifen_ausgeben(&mut streifen, false, |y, p| {
        for (ziel, &quelle) in bild[y * 640..(y + p.h) * 640].iter_mut().zip(&p.px) {
            *ziel = kern::grafik::von565(quelle);
        }
        Ok::<(), ()>(())
    });
    assert_eq!(gezeichnet, Ok(true));
    assert_eq!(bild, erwartet, "Streifenausgabe weicht vom Vollbild ab");
    assert_eq!(streifen.h, 37);
    assert_eq!(sys::streifen_ausgeben(&mut streifen, true, |_, _| Ok::<(), ()>(())), Ok(false));
    // ohne Änderung: nichts zu tun
    assert!(schirm.aktualisieren().unwrap().is_none() && schirm.aktualisieren().unwrap().is_none());
    // Pixel und kleines Rechteck setzen nur winzige Flächen neu
    eprintln!("Flächen je Schritt: {flaechen:?}");
    assert!(flaechen[1] <= 4, "Pixel: {}", flaechen[1]);
    assert!(flaechen[2] <= 31 * 11 * 2, "Rechteck: {}", flaechen[2]);
    // Verschieben: alter + neuer Platz (2 × 200×150), weniger als halber Schirm
    assert!(flaechen[3] <= 2 * 200 * 150 && flaechen[3] < 640 * 360 / 2, "Verschieben: {}", flaechen[3]);
    eprintln!("Flächen je Schritt: {flaechen:?}");

    let zeichne_schritt = |s| {
        SCHRITT.store(s, Ordering::SeqCst);
        let bis = Instant::now() + Duration::from_secs(2);
        while FERTIG.load(Ordering::SeqCst) != s + 1 {
            assert!(Instant::now() < bis, "Streifen-Schritt {s}");
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    let mut teilbild = |fehler_bei: Option<usize>| {
        let mut zeilen = Vec::new();
        let result = sys::streifen_ausgeben(&mut streifen, true, |y, p| {
            zeilen.push((y, p.h));
            if fehler_bei == Some(zeilen.len()) { return Err("Streifenfehler"); }
            for (ziel, &quelle) in bild[y * 640..(y + p.h) * 640].iter_mut().zip(&p.px) {
                *ziel = kern::grafik::von565(quelle);
            }
            Ok(())
        });
        if result == Ok(true) {
            assert_eq!(bild, sys::foto().2, "grundiertes Teilbild muss dem Vollbild entsprechen");
        }
        assert_eq!(streifen.h, 37);
        (result, zeilen)
    };
    zeichne_schritt(20);
    let (result, zeilen) = teilbild(None);
    assert_eq!(result, Ok(true));
    assert_eq!(zeilen.len(), 1, "ein Pixel darf nur einen Streifen neu zusammensetzen");
    zeichne_schritt(21);
    assert_eq!(teilbild(Some(2)).0, Err("Streifenfehler"));
    let (result, zeilen) = teilbild(None);
    assert_eq!(result, Ok(true));
    assert_eq!(zeilen.len(), 2, "fehlgeschlagene Ausgabe muss beide Dirty-Streifen behalten");
    let alte_maus = kern::fenster::mit_welt(|w| {
        let alt = (w.touchpad, w.maus.x, w.maus.y);
        w.touchpad = true;
        w.markiere(w.zeiger_rechteck());
        w.maus(630, 350, 0);
        alt
    });
    let (result, zeilen) = teilbild(None);
    assert_eq!(result, Ok(true));
    assert!(zeilen.contains(&(333, 27)), "letzter Streifen muss am Bildschirmrand enden");
    kern::fenster::mit_welt(|w| {
        w.markiere(w.zeiger_rechteck());
        w.maus(alte_maus.1, alte_maus.2, 0);
        w.touchpad = alte_maus.0;
    });
    assert_eq!(teilbild(None).0, Ok(true));
    assert_eq!(teilbild(None).0, Ok(false));

    let jetzt = kern::zeit::nanos();
    kern::kern_abschnitt(|| kern::fenster::mit_welt(|w| w.direkt_redraw_einschalten(jetzt)));
    assert_eq!(kern::fenster::fensterstatistik_wo(|_| true), (0, 1));
    assert!(!sys::foto_in(&mut kern::grafik::Puffer::neu(1, 1, 0)));
    let schritt = |s| {
        SCHRITT.store(s, Ordering::SeqCst);
        let bis = Instant::now() + Duration::from_secs(2);
        while FERTIG.load(Ordering::SeqCst) != s + 1 {
            assert!(Instant::now() < bis, "Redraw-Schritt {s}");
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    schritt(5);
    kern::kern_abschnitt(|| kern::fenster::mit_welt(|w| {
        w.direkt_redraw_anfordern(kern::grafik::Clip { x0: 300, y0: 150, x1: 310, y1: 160 }, jetzt + 1);
        w.slots.iter_mut().flatten().find(|f| f.pid == pid).unwrap().redraw = false;
    }));
    schritt(6);
    schritt(7);
    assert!(kern::kern_abschnitt(|| kern::fenster::mit_welt(|w| w.direkt_redraw_status(jetzt + 2).0)));
    schritt(8);
    assert!(kern::kern_abschnitt(|| kern::fenster::mit_welt(|w| {
        w.slots.iter().flatten().find(|f| f.pid == pid).unwrap().redraw
    })));
    schritt(9);
    schritt(10);
    assert_eq!(kern::kern_abschnitt(|| kern::fenster::mit_welt(|w| w.direkt_redraw_status(jetzt + 3))), (false, vec![]));

    let (x, y, ax, ay) = kern::kern_abschnitt(|| kern::fenster::mit_welt(|w| {
        let f = w.slots.iter().flatten().find(|f| f.pid == pid).unwrap().fenster.as_ref().unwrap();
        let (ax, ay, _, _) = f.arbeitsbereich(&w.skin);
        (f.x, f.y, ax, ay)
    }));
    let mut pixel = vec![0u16; 640 * 360];
    let mut falsch = vec![0u16; 1];
    assert_eq!(
        kern::fenster::mit_direkt_ziel(&mut falsch, false, |_| ()),
        Err(kern::fenster::DirektZielFehler::UngueltigeFlaeche)
    );
    assert_eq!(kern::fenster::direkt_hintergrund_aktualisieren(), Err(kern::fenster::DirektZeichenfehler::KeinZiel));
    kern::kern_abschnitt(|| kern::fenster::mit_welt(|w| {
        w.schmutz_holen();
        assert!(!w.direkt_arbeit_offen(true));
    }));
    SCHRITT.store(11, Ordering::SeqCst);
    let bis = Instant::now() + Duration::from_secs(2);
    while !kern::kern_abschnitt(|| kern::fenster::mit_welt(|w| w.direkt_arbeit_offen(true))) {
        assert!(Instant::now() < bis, "wartender Zeichner muss Arbeit anmelden");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_ne!(FERTIG.load(Ordering::SeqCst), 12, "Zeichnen ohne Ziel muss warten");
    kern::fenster::mit_direkt_ziel(&mut pixel, false, |_| {
        assert_eq!(
            kern::fenster::mit_direkt_ziel(&mut falsch, false, |_| ()),
            Err(kern::fenster::DirektZielFehler::BereitsBelegt)
        );
        schritt(11);
        schritt(12);
        assert!(kern::fenster::direkt_hintergrund_aktualisieren().is_ok());
    }).unwrap();
    let index = |px: i32, py: i32| (639 - px) as usize * 360 + py as usize;
    assert_eq!(pixel[index(x + ax + 10, y + ay + 30)], kern::grafik::zu565(0xFF0000));
    assert_eq!(pixel[index(x + 20, y + 40)], kern::grafik::zu565(0x00FF00));
    let quelle = Arc::new(TestFotoQuelle(Mutex::new(TestFoto { pixel: Arc::from(pixel.as_slice()), flip: false })));
    assert!(sys::direkt_fotoquelle_setzen(quelle.clone()).is_ok());
    let mut bild = kern::grafik::Puffer::neu(640, 360, 0);
    assert!(sys::foto_in(&mut bild));
    let red = (y + ay + 30) as usize * 640 + (x + ax + 10) as usize;
    let green = (y + 40) as usize * 640 + (x + 20) as usize;
    assert_eq!(bild.px[red], kern::grafik::zu565(0xFF0000));
    assert_eq!(bild.px[green], kern::grafik::zu565(0x00FF00));
    assert_eq!(sys::bildpunkt(red as u32), 0xFF0000);
    assert_eq!(sys::foto().2[green], 0x00FF00);
    let mut teile = [kern::grafik::Puffer::neu(640, 200, 0), kern::grafik::Puffer::neu(640, 160, 0)];
    assert!(sys::foto_streifen(&mut teile));
    assert_eq!(&teile[0].px, &bild.px[..640 * 200]);
    assert_eq!(&teile[1].px, &bild.px[640 * 200..]);
    let mut streifen = kern::grafik::Puffer::neu(640, 37, 0);
    let mut kopie = Vec::new();
    assert_eq!(sys::foto_streifen_mit(&mut streifen, 360, |teil| {
        kern::fenster::mit_welt(|w| assert_eq!((w.w, w.h), (640, 360)));
        kopie.extend_from_slice(&teil.px[..teil.w * teil.h]);
        if kopie.len() == 640 * 37 {
            *quelle.0.lock().unwrap() = TestFoto { pixel: Arc::from(vec![0; 640 * 360]), flip: false };
        }
        Ok::<(), ()>(())
    }), Ok(true));
    assert_eq!(kopie, bild.px);
    assert_eq!(sys::foto_streifen_mit(&mut streifen, 360, |_| Err::<(), _>("stop")), Err("stop"));
    assert_eq!(streifen.h, 37);

    kern::kern_abschnitt(|| kern::fenster::mit_welt(|w| { w.schmutz_holen(); }));
    let panik = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        kern::fenster::mit_direkt_ziel(&mut pixel, false, |_| panic!("test")).unwrap();
    }));
    assert!(panik.is_err());
    assert!(kern::kern_abschnitt(|| kern::fenster::mit_welt(|w| w.direkt_arbeit_offen(true))));
    kern::fenster::mit_direkt_ziel(&mut pixel, true, |sitzung| {
        schritt(13);
        assert_eq!(kern::fenster::fensterstatistik_wo(|_| true), (0, 1));
        schritt(14);
        kern::kern_abschnitt(|| kern::fenster::mit_welt(|w| {
            let slot = w.slots.iter().position(|f| f.as_ref().is_some_and(|f| f.pid == pid)).unwrap();
            let f = w.slots[slot].as_ref().unwrap().fenster.as_ref().unwrap();
            assert_eq!((f.x, f.y, f.w, f.h, f.buf.px.len()), (320, 170, 180, 120, 0));
            w.maximieren_umschalten(slot);
            assert_eq!(w.slots[slot].as_ref().unwrap().fenster.as_ref().unwrap().buf.px.len(), 0);
            w.maximieren_umschalten(slot);
            let f = w.slots[slot].as_ref().unwrap().fenster.as_ref().unwrap();
            assert_eq!((f.x, f.y, f.w, f.h, f.buf.px.len()), (320, 170, 180, 120, 0));
        }));
        schritt(15);
        schritt(16);
        assert!(matches!(sitzung.abschliessen(kern::zeit::nanos(), true).unwrap(), kern::fenster::DirektAbschluss::Warten(_)));
        schritt(17);
        assert!(matches!(
            sitzung.abschliessen(kern::zeit::nanos(), true).unwrap(),
            kern::fenster::DirektAbschluss::Fertig { geaendert: true, fenster: true, .. }
        ));
        assert!(matches!(sitzung.abschliessen(kern::zeit::nanos(), true), Err(kern::fenster::DirektZeichenfehler::KeinZiel)));
        let mut innen = vec![0u16; 640 * 360];
        kern::fenster::mit_direkt_ziel(&mut innen, false, |innere_sitzung| {
            assert!(matches!(sitzung.abschliessen(kern::zeit::nanos(), true), Err(kern::fenster::DirektZeichenfehler::KeinZiel)));
            assert!(kern::fenster::direkt_hintergrund_aktualisieren().is_ok());
            assert!(matches!(
                innere_sitzung.abschliessen(kern::zeit::nanos(), true).unwrap(),
                kern::fenster::DirektAbschluss::Fertig { .. }
            ));
        }).unwrap();
        let panik = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            kern::fenster::mit_direkt_ziel(&mut innen, false, |_| panic!("nested")).unwrap();
        }));
        assert!(panik.is_err());
        SCHRITT.store(18, Ordering::SeqCst);
        let bis = Instant::now() + Duration::from_secs(2);
        while !kern::kern_abschnitt(|| kern::fenster::mit_welt(|w| w.direkt_arbeit_offen(true))) {
            assert!(Instant::now() < bis, "Zeichnen nach Abschluss muss warten");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_ne!(FERTIG.load(Ordering::SeqCst), 19);
    }).unwrap();
    let button_x = 320 + 5 + 15;
    let button_y = 170 + 22 + 16;
    assert_eq!(pixel[button_x * 360 + 359 - button_y], kern::grafik::zu565(0x405080));
    *quelle.0.lock().unwrap() = TestFoto { pixel: Arc::from(pixel.as_slice()), flip: true };
    assert!(sys::foto_in(&mut bild));
    assert_eq!(bild.px[button_y * 640 + button_x], kern::grafik::zu565(0x405080));
    kern::fenster::mit_direkt_ziel(&mut pixel, true, |_| schritt(18)).unwrap();
    schritt(19);
    kern::fenster::mit_direkt_ziel(&mut pixel, false, |sitzung| {
        let jetzt = kern::zeit::nanos();
        let grenze = kern::fenster::NEUZEICHNEN_HALTEN_NS;
        kern::kern_abschnitt(|| kern::fenster::mit_welt(|w| {
            let r = w.fenster_rechteck(w.slot_von(pid).unwrap());
            w.direkt_redraw_anfordern(r, jetzt + grenze - 1);
            w.markiere(r);
        }));
        assert!(matches!(sitzung.abschliessen(jetzt, true).unwrap(), kern::fenster::DirektAbschluss::Warten(_)));
        assert!(matches!(
            sitzung.abschliessen(jetzt + grenze + 1, true).unwrap(),
            kern::fenster::DirektAbschluss::Fertig { geaendert: true, .. }
        ), "new redraws must not keep one framebuffer lease indefinitely");
    }).unwrap();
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
fn direkter_zeiger_laessst_sich_ohne_vollbildpuffer_wiederherstellen() {
    let mut welt = kern::fenster::Welt::neu(83, 79);
    welt.hintergrund = 0x123456;
    let mut hintergrund = kern::grafik::Puffer::neu(83, 79, 0);
    for (i, p) in hintergrund.px.iter_mut().enumerate() { *p = (i as u16).wrapping_mul(7919); }
    welt.hintergrund_bild = Some(hintergrund);
    welt.touchpad = true;
    for (x, y) in [(0, 0), (35, 36), (82, 78)] {
        welt.maus.x = x;
        welt.maus.y = y;
        let mut referenz = kern::grafik::Puffer::neu(83, 79, 0);
        welt.komponieren(&mut referenz);
        for flip in [false, true] {
            let mut pixel = vec![0u16; 83 * 79];
            for y in 0..79usize {
                for x in 0..83usize {
                    let i = if flip { x * 79 + 78 - y } else { (82 - x) * 79 + y };
                    pixel[i] = welt.hintergrund_bild.as_ref().unwrap().px[y * 83 + x];
                }
            }
            let alt = pixel.clone();
            let zeiger = welt.direkt_zeiger_zeichnen(&mut pixel, flip).unwrap().unwrap();
            for y in 0..79usize {
                for x in 0..83usize {
                    let i = if flip { x * 79 + 78 - y } else { (82 - x) * 79 + y };
                    assert_eq!(pixel[i], referenz.px[y * 83 + x]);
                }
            }
            assert_eq!(zeiger.wiederherstellen(&mut pixel[..1]), Err(kern::fenster::DirektZeichenfehler::UngueltigeFlaeche));
            zeiger.wiederherstellen(&mut pixel).unwrap();
            assert_eq!(pixel, alt);
        }
    }
}

#[test]
fn einzelbild_zeichnet_nur_unverdecktes_fenster_und_erhaelt_den_fallback() {
    use kern::fenster::{Fenster, Welt};
    use kern::grafik::{Puffer, zu565};

    for flip in [false, true] {
        let mut welt = Welt::neu(8, 6);
        for (tid, x, y, w, h, farbe) in [(1, 0, 0, 8, 6, 0x112233), (2, 2, 1, 3, 2, 0x00ff00)] {
            welt.faden_neu(tid, tid, "test");
            let slot = welt.slot_von(tid).unwrap();
            welt.slots[slot].as_mut().unwrap().fenster = Some(Fenster {
                x, y, w, h, stil: 1, flags: 0, arbeit: 0, kopf: 0, titel: String::new(),
                buf: Puffer::neu(w as usize, h as usize, farbe),
                knoepfe: Vec::new(), knoepfe_vorher: Vec::new(), minimiert: tid == 2,
                vor_max: None, immer_oben: false, unbeweglich: false, ebene: 0,
                zeiger: 0, zeichenflaeche: None, versatz: 0,
            });
            welt.stapel.push(slot);
        }
        let panel = welt.slot_von(1).unwrap();
        let overlay = welt.slot_von(2).unwrap();
        let mut framebuffer = vec![zu565(0x112233); 8 * 6];
        welt.schmutz.clear();
        assert!(welt.einzelbild_zeichnen(panel, &mut framebuffer, flip, |z| z.rechteck(1, 1, 2, 2, 0xff0000)).unwrap());
        let pos = |x: usize, y: usize| if flip { x * 6 + 5 - y } else { (7 - x) * 6 + y };
        assert_eq!(framebuffer[pos(1, 1)], zu565(0xff0000));
        assert_eq!(welt.slots[panel].as_ref().unwrap().fenster.as_ref().unwrap().buf.px[9], zu565(0xff0000));
        assert!(welt.schmutz.is_empty());

        welt.slots[overlay].as_mut().unwrap().fenster.as_mut().unwrap().minimiert = false;
        let before = framebuffer.clone();
        assert!(!welt.einzelbild_zeichnen(panel, &mut framebuffer, flip, |z| z.rechteck(0, 0, 8, 6, 0x0000ff)).unwrap());
        assert_eq!(framebuffer, before, "covered windows must use the compositor");
        assert_eq!(welt.slots[panel].as_ref().unwrap().fenster.as_ref().unwrap().buf.px[0], zu565(0x0000ff));
        assert!(!welt.schmutz.is_empty());
        welt.slots[overlay].as_mut().unwrap().fenster.as_mut().unwrap().minimiert = true;
        let mut composed = Puffer::neu(8, 6, 0);
        welt.komponieren(&mut composed);
        for y in 0..6 {
            for x in 0..8 { framebuffer[pos(x, y)] = composed.px[y * 8 + x]; }
        }
        welt.schmutz.clear();
        assert!(welt.einzelbild_zeichnen(panel, &mut framebuffer, flip, |z| z.rechteck(4, 3, 2, 2, 0xffffff)).unwrap());
        welt.komponieren(&mut composed);
        for y in 0..6 {
            for x in 0..8 { assert_eq!(framebuffer[pos(x, y)], composed.px[y * 8 + x]); }
        }
        welt.touchpad = true;
        assert!(!welt.einzelbild_zeichnen(panel, &mut framebuffer, flip, |z| z.rechteck(0, 0, 1, 1, 0)).unwrap());
    }
}

#[test]
fn streifen_mit_ueberlappenden_fenstern_und_zeiger() {
    use kern::fenster::{Fenster, Welt};
    use kern::grafik::{Clip, Puffer};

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

    let pruefen = |welt: &Welt, slot: usize| {
        let angefordert = Clip { x0: 0, y0: 8, x1: 70, y1: 70 };
        let mut gesehen = vec![0u8; 83 * 79];
        welt.sichtbare_fensterteile(slot, angefordert, |r| {
            for y in r.y0..r.y1 {
                for x in r.x0..r.x1 {
                    gesehen[y as usize * 83 + x as usize] += 1;
                }
            }
        });
        let position = welt.stapel.iter().position(|&s| s == slot);
        for y in 0..79 {
            for x in 0..83 {
                let punkt = Clip { x0: x, y0: y, x1: x + 1, y1: y + 1 };
                let sichtbar = position.is_some_and(|p| {
                    punkt.schnitt(angefordert) == punkt
                        && punkt.schnitt(welt.fenster_rechteck(slot)) == punkt
                        && welt.stapel[p + 1..].iter().all(|&s| punkt.schnitt(welt.fenster_rechteck(s)).leer())
                });
                assert_eq!(gesehen[y as usize * 83 + x as usize], u8::from(sichtbar), "slot={slot}, x={x}, y={y}");
            }
        }
    };
    let unten = welt.stapel[0];
    let oben = welt.stapel[1];
    for slot in [unten, oben, 999] { pruefen(&welt, slot); }
    for flip in [false, true] {
        let mut pixel = vec![0x5555u16; 83 * 79];
        let bereich = Clip { x0: 0, y0: 10, x1: 70, y1: 65 };
        welt.direkt_hintergrund_zeichnen(&mut pixel, flip, bereich).unwrap();
        for y in 0..79usize {
            for x in 0..83usize {
                let im_bereich = x < 70 && (10..65).contains(&y);
                let verdeckt = ((3..48).contains(&x) && (5..45).contains(&y))
                    || ((20..65).contains(&x) && (33..73).contains(&y));
                let erwartet = if im_bereich && !verdeckt { kern::grafik::zu565(0x456789) } else { 0x5555 };
                let i = if flip { x * 79 + 78 - y } else { (82 - x) * 79 + y };
                assert_eq!(pixel[i], erwartet);
            }
        }
    }
    for slot in [unten, oben] { welt.slots[slot].as_mut().unwrap().redraw = false; }
    welt.direkt_redraw_einschalten(0);
    assert_eq!(
        welt.direkt_hintergrund_erneuern(&mut [0], false),
        Err(kern::fenster::DirektZeichenfehler::UngueltigeFlaeche)
    );
    let mut hintergrund = vec![0x5555u16; 83 * 79];
    assert!(!welt.direkt_hintergrund_erneuern(&mut hintergrund, false).unwrap().leer());
    assert_eq!(hintergrund[(82 - 1) * 79 + 1], kern::grafik::zu565(0x456789));
    assert_eq!(hintergrund[(82 - 5) * 79 + 6], 0x5555);
    assert!(welt.direkt_hintergrund_erneuern(&mut hintergrund, false).unwrap().leer());
    assert!(welt.slots[unten].as_ref().unwrap().redraw);
    assert!(welt.slots[oben].as_ref().unwrap().redraw);
    assert_eq!(welt.direkt_redraw_status(99_999_999), (true, vec![]));
    assert_eq!(welt.direkt_redraw_status(100_000_000), (false, vec![1, 2]));
    assert_eq!(welt.direkt_redraw_status(100_000_001), (false, vec![]));
    welt.direkt_redraw_anfordern(Clip { x0: 4, y0: 6, x1: 5, y1: 7 }, 100_000_002);
    assert_eq!(welt.direkt_redraw_status(100_000_003), (true, vec![]));
    welt.slots[oben].as_mut().unwrap().fenster.as_mut().unwrap().x = 55;
    for slot in [unten, oben] { welt.slots[slot].as_mut().unwrap().redraw = false; }
    welt.aktivieren(unten);
    assert!(welt.slots[oben].as_ref().unwrap().redraw, "alter Fenstertitel muss neu gezeichnet werden");
    welt.slots[oben].as_mut().unwrap().fenster.as_mut().unwrap().x = 20;
    welt.aktivieren(oben);
    for slot in [unten, oben] {
        welt.slots[slot].as_mut().unwrap().fenster.as_mut().unwrap().buf = kern::grafik::Puffer::neu(45, 40, 0);
    }
    for flip in [false, true] {
        let mut pixel = vec![0u16; 83 * 79];
        welt.direkt_zeichnen(oben, &mut pixel, flip, |z| z.rechteck(0, 0, 45, 40, 0x00ff00)).unwrap();
        welt.direkt_zeichnen(unten, &mut pixel, flip, |z| z.rechteck(0, 0, 45, 40, 0xff0000)).unwrap();
        for y in 0..79usize {
            for x in 0..83usize {
                let expected = if (20..65).contains(&x) && (33..73).contains(&y) {
                    kern::grafik::zu565(0x00ff00)
                } else if (3..48).contains(&x) && (5..45).contains(&y) {
                    kern::grafik::zu565(0xff0000)
                } else {
                    0
                };
                let i = if flip { x * 79 + 78 - y } else { (82 - x) * 79 + y };
                assert_eq!(pixel[i], expected, "flip={flip}, x={x}, y={y}");
            }
        }
    }
    let f = welt.slots[unten].as_mut().unwrap().fenster.as_mut().unwrap();
    f.stil = 3;
    f.flags = 2;
    let mut pixel = vec![0u16; 83 * 79];
    welt.direkt_zeichnen(unten, &mut pixel, false, |z| z.rechteck(-30, -30, 100, 100, 0xff0000)).unwrap();
    for y in 0..79usize {
        for x in 0..83usize {
            let client = (8..43).contains(&x) && (27..40).contains(&y);
            let abgedeckt = (20..65).contains(&x) && (33..73).contains(&y);
            assert_eq!(pixel[(82 - x) * 79 + y], if client && !abgedeckt { kern::grafik::zu565(0xff0000) } else { 0 });
        }
    }
    assert_eq!(
        welt.direkt_zeichnen(999, &mut pixel, false, |_| {}),
        Err(kern::fenster::DirektZeichenfehler::KeinFenster)
    );
    assert_eq!(
        welt.direkt_zeichnen(unten, &mut pixel[..1], false, |_| {}),
        Err(kern::fenster::DirektZeichenfehler::UngueltigeFlaeche)
    );
    let skin = welt.skin.clone();
    let farbe = welt.farben[4];
    let f = welt.slots[unten].as_mut().unwrap().fenster.as_mut().unwrap();
    f.flags = 1;
    f.arbeit = 0xa0b0c0;
    f.titel = "Window".into();
    f.buf.px.fill(0x5555);
    kern::fenster::fenster_zeichnen(f, &skin, false, farbe);
    for flip in [false, true] {
        let mut pixel = vec![0x5555u16; 83 * 79];
        welt.direkt_zeichnen(oben, &mut pixel, flip, |z| z.rechteck(0, 0, 45, 40, 0x00ff00)).unwrap();
        welt.direkt_fenster_zeichnen(unten, &mut pixel, flip).unwrap();
        for y in 0..79usize {
            for x in 0..83usize {
                let expected = if (20..65).contains(&x) && (33..73).contains(&y) {
                    kern::grafik::zu565(0x00ff00)
                } else if (3..48).contains(&x) && (5..45).contains(&y) {
                    welt.slots[unten].as_ref().unwrap().fenster.as_ref().unwrap().buf.px[(y - 5) * 45 + x - 3]
                } else {
                    0x5555
                };
                let i = if flip { x * 79 + 78 - y } else { (82 - x) * 79 + y };
                assert_eq!(pixel[i], expected, "window decoration flip={flip}, x={x}, y={y}");
            }
        }
    }
    let f = welt.slots[unten].as_mut().unwrap().fenster.as_mut().unwrap();
    f.stil = 1;
    f.flags = 0;
    welt.slots[oben].as_mut().unwrap().fenster.as_mut().unwrap().minimiert = true;
    pruefen(&welt, unten);
    pruefen(&welt, oben);
    let fenster = welt.slots[oben].as_mut().unwrap().fenster.as_mut().unwrap();
    fenster.minimiert = false;
    fenster.x = -20;
    fenster.y = -10;
    welt.stapel.reverse();
    for slot in [unten, oben] { pruefen(&welt, slot); }
    assert_eq!(welt.fensterstatistik_wo(|_| true), (2 * 45 * 40 * 2, 2));
    assert_eq!(welt.fensterstatistik_wo(|_| false), (0, 2));
    for slot in [unten, oben] {
        welt.slots[slot].as_mut().unwrap().fenster.as_mut().unwrap().buf.px = Vec::new();
    }
    assert_eq!(welt.fensterstatistik_wo(|_| panic!("empty pixel storage has no address to classify")), (0, 2));
    let mut pixel = vec![0u16; 83 * 79];
    welt.direkt_zeichnen(oben, &mut pixel, false, |z| z.rechteck(0, 0, 45, 40, 0x00ff00)).unwrap();
    welt.direkt_zeichnen(unten, &mut pixel, false, |z| z.rechteck(0, 0, 45, 40, 0xff0000)).unwrap();
    assert_eq!(welt.fensterstatistik_wo(|_| true), (0, 2));
    assert_eq!(pixel[82 * 79], kern::grafik::zu565(0x00ff00));
    assert_eq!(pixel[(82 - 5) * 79 + 6], kern::grafik::zu565(0xff0000));
    assert_eq!(pixel[(82 - 22) * 79 + 35], kern::grafik::zu565(0xff0000));
    welt.slots[unten].as_mut().unwrap().fenster.as_mut().unwrap().stil = 0;
    welt.slots[oben].as_mut().unwrap().fenster.as_mut().unwrap().stil = 0;
    let malen = |welt: &kern::fenster::Welt, pixel: &mut [u16], flip, puffer: &mut Vec<usize>| {
        for slot in [oben, unten, unten, oben] {
            welt.direkt_zeichnen(slot, pixel, flip, |z| {
                puffer.push(z.p.px.as_ptr() as usize);
                z.rechteck(2, 3, 10, 12, 0x123456);
                z.pixel(6, 8, kern::grafik::INVERT);
                z.maske4(&[0x8f], 7, 9, 2, 1, 0xffffff, None);
            }).unwrap();
        }
        welt.direkt_fenster_zeichnen(oben, pixel, flip).unwrap();
        welt.direkt_zeichnen(oben, pixel, flip, |z| {
            puffer.push(z.p.px.as_ptr() as usize);
            z.pixel(1, 1, kern::grafik::INVERT);
        }).unwrap();
    };
    let mut erwartete_bilder = Vec::new();
    for flip in [false, true] {
        let mut pixel = (0..83 * 79).map(|i| (i as u16).wrapping_mul(7919)).collect::<Vec<_>>();
        malen(&welt, &mut pixel, flip, &mut Vec::new());
        erwartete_bilder.push(pixel);
    }
    welt.app_zeichenpuffer_einschalten().unwrap();
    let mut puffer = Vec::new();
    for (flip, erwartet) in [false, true].into_iter().zip(erwartete_bilder) {
        let mut pixel = (0..83 * 79).map(|i| (i as u16).wrapping_mul(7919)).collect::<Vec<_>>();
        let ziel = pixel.as_ptr() as usize;
        malen(&welt, &mut pixel, flip, &mut puffer);
        assert_eq!(pixel, erwartet, "shared application rendering, flip={flip}");
        assert!(puffer.iter().all(|&p| p != ziel), "application drawing must not target scanout");
        assert!(puffer.iter().all(|&p| p == puffer[0]), "all windows share one allocation");
        assert_eq!(welt.fensterstatistik_wo(|_| true), (83 * 79 * 2, 2));
        assert_eq!(welt.fensterstatistik_wo(|_| false), (0, 2));
    }
    welt.slots[oben].as_mut().unwrap().redraw = false;
    welt.faden_weg(1);
    assert!(welt.slots[oben].as_ref().unwrap().redraw, "removing a window must redraw what it exposes");
    assert!(welt.direkt_redraw_status(kern::zeit::nanos()).0);
}
