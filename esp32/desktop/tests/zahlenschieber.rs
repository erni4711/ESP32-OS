//! Zahlenschieber per Touch (PC): acht Wische in alle Richtungen bewegen
//! die Steine (je Wisch höchstens ein Zug), Bildschirmfoto des Spiels.
//! Spielende mit gestellter Stellung: Karte „Kein Zug mehr“, „Zug zurück“
//! nimmt sie weg, „Nochmal“ beginnt neu.

use desktop::gesten::Gesten;
use desktop::zahlenschieber::{FX, FY, K_NEU, K_ZURUECK, START, feld_mitte, zuege, zuletzt};
use kern::{KernAlloc, sys};
use std::path::Path;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(10), "Zeitüberschreitung: {was}; zuletzt {:?}", zuletzt());
        std::thread::sleep(Duration::from_millis(10));
    }
}

const AX: i32 = FX + 5;
const AY: i32 = FY + 48;

/// Alle Knöpfe mit der Kennung `id` (Bildschirm-Mitte), zuletzt der auf der
/// Karte über dem Spielfeld.
fn knoepfe(programm: &str, id: u32) -> Vec<(i32, i32)> {
    let pids: Vec<u32> = kern::liste().iter().filter(|p| p.name == programm && !p.endet).map(|p| p.pid).collect();
    kern::kern_abschnitt(|| {
        kern::fenster::mit_welt(|w| {
            let f = w.slots.iter().flatten().filter(|s| pids.contains(&s.pid)).find_map(|s| s.fenster.as_ref());
            f.map_or(Vec::new(), |f| f.knoepfe.iter().filter(|k| !k.system && k.id == id).map(|k| (f.x + k.x + k.w / 2, f.y + k.y + k.h / 2)).collect())
        })
    })
}

/// Schneller Wisch über 90 px in (dx, dy)-Richtung.
fn wischen(g: &mut Gesten, t: &mut u64, dx: i32, dy: i32) {
    let (x0, y0) = feld_mitte(1, 1);
    let (x0, y0) = (AX + x0 + 30 - dx * 45, AY + y0 + 30 - dy * 45);
    for i in 0..=6 {
        g.schritt(*t, [Some((x0 + dx * i * 15, y0 + dy * i * 15)), None]);
        *t += 16;
        std::thread::sleep(Duration::from_millis(16));
    }
    g.schritt(*t, [None, None]);
    *t += 600;
    // nächster Wisch erst nach der Ruhezeit (0,3 s)
    std::thread::sleep(Duration::from_millis(450));
}

#[test]
fn zahlenschieber_wischen() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_zahlenschieber_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nlanguage=de\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    kern::starte_name("zahlenschieber").unwrap();
    bis(|| zuletzt().starts_with("Punkte"), "Spiel offen");
    std::thread::sleep(Duration::from_millis(300));
    let mut g = Gesten::default();
    let mut t = 1000u64;
    for (dx, dy) in [(-1, 0), (1, 0), (-1, 0), (1, 0), (0, -1), (0, 1), (0, -1), (0, 1)] {
        wischen(&mut g, &mut t, dx, dy);
    }
    let n = zuege();
    assert!((6..=8).contains(&n), "{n} Züge aus 8 Wischen (je Wisch höchstens einer)");
    std::thread::sleep(Duration::from_millis(200));
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join("zahlenschieber.png"), &spatz::image::encode_png(w, h, &px));
    eprintln!("Zahlenschieber: {n} Züge, {}", zuletzt());

    // Z43: „Zug zurück“ – der Stand vor dem letzten Zug kommt wieder, nur
    // ein Schritt
    let vorher = zuletzt();
    let z0 = zuege();
    for (dx, dy) in [(-1, 0), (0, -1), (1, 0), (0, 1)] {
        wischen(&mut g, &mut t, dx, dy);
        if zuege() > z0 {
            break;
        }
    }
    assert!(zuege() > z0 && zuletzt() != vorher, "ein Zug: {}", zuletzt());
    let tipp = |g: &mut Gesten, t: &mut u64, (x, y): (i32, i32)| {
        g.schritt(*t, [Some((x, y)), None]);
        std::thread::sleep(Duration::from_millis(5));
        *t += 80;
        g.schritt(*t, [None, None]);
        std::thread::sleep(Duration::from_millis(40));
        *t += 700;
        g.schritt(*t, [None, None]);
        std::thread::sleep(Duration::from_millis(150));
    };
    let zurueck = desktop::ui::knopf_mitte("zahlenschieber", K_ZURUECK).unwrap();
    tipp(&mut g, &mut t, zurueck);
    bis(|| zuletzt() == vorher, "Zug zurückgenommen");
    tipp(&mut g, &mut t, zurueck);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(zuletzt(), vorher, "nur ein Schritt zurück");

    // Spielende: nach dem Wisch nach rechts passt nichts mehr zusammen
    // (der neue Stein unten links ist 2 oder 4, daneben 16, darüber 8)
    for p in kern::liste().iter().filter(|p| p.name == "zahlenschieber").map(|p| p.pid).collect::<Vec<_>>() {
        kern::zwangsbeenden(p, 2000);
    }
    START[0].store(0x2121_1212, std::sync::atomic::Ordering::Relaxed);
    START[1].store(0x3121_4560, std::sync::atomic::Ordering::Relaxed);
    kern::starte_name("zahlenschieber").unwrap();
    let anfang = "Punkte 0, grösster 64, Feld 4.2.4.2.2.4.2.4.8.2.4.2.16.32.64.0";
    bis(|| zuletzt() == anfang, "gestellte Stellung");
    std::thread::sleep(Duration::from_millis(300));
    wischen(&mut g, &mut t, 1, 0);
    bis(|| zuletzt().contains(", vorbei"), "kein Zug mehr");
    bis(|| knoepfe("zahlenschieber", K_NEU).len() == 2, "„Nochmal“ auf der Karte");
    std::thread::sleep(Duration::from_millis(200));
    let (w, h, px) = sys::foto();
    desktop::bild_schreiben(&dir.join("zahlenschieber_vorbei.png"), &spatz::image::encode_png(w, h, &px));
    tipp(&mut g, &mut t, zurueck);
    bis(|| zuletzt() == anfang && knoepfe("zahlenschieber", K_NEU).len() == 1, "Zug zurück nimmt die Karte weg");
    wischen(&mut g, &mut t, 1, 0);
    bis(|| zuletzt().contains(", vorbei") && knoepfe("zahlenschieber", K_NEU).len() == 2, "wieder zu Ende");
    let nochmal = knoepfe("zahlenschieber", K_NEU)[1];
    tipp(&mut g, &mut t, nochmal);
    bis(|| !zuletzt().contains("vorbei") && knoepfe("zahlenschieber", K_NEU).len() == 1, "neues Spiel");

    // Rekord erreicht, Zug zurückgenommen, neues Spiel: Er bleibt
    for p in kern::liste().iter().filter(|p| p.name == "zahlenschieber").map(|p| p.pid).collect::<Vec<_>>() {
        kern::zwangsbeenden(p, 2000);
    }
    assert_eq!(desktop::konfig::rekord_zahlenschieber(), 0, "noch kein Rekord");
    START[0].store(0x1100_0000, std::sync::atomic::Ordering::Relaxed);
    kern::starte_name("zahlenschieber").unwrap();
    bis(|| zuletzt().starts_with("Punkte 0, grösster 2, "), "zwei gleiche Steine");
    std::thread::sleep(Duration::from_millis(300));
    wischen(&mut g, &mut t, 1, 0);
    bis(|| zuletzt().starts_with("Punkte 4, "), "zusammengeschoben");
    tipp(&mut g, &mut t, zurueck);
    bis(|| zuletzt().starts_with("Punkte 0, "), "zurückgenommen");
    let neu = knoepfe("zahlenschieber", K_NEU)[0];
    tipp(&mut g, &mut t, neu);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(desktop::konfig::rekord_zahlenschieber(), 4, "der gezeigte Rekord ist gespeichert");

    // Z134: mit Animationen gleiten die Steine; am Ende steht dasselbe Bild
    // wie ohne
    std::thread::sleep(Duration::from_millis(300));
    let vor_dem_zug = sys::foto().2;
    kern::fenster::BEWEGUNG.store(true, std::sync::atomic::Ordering::Relaxed);
    let z0 = zuege();
    let bilder = std::sync::Arc::new(std::sync::Mutex::new(Vec::<Vec<u32>>::new()));
    let halt = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (b, a) = (bilder.clone(), halt.clone());
    let faden = std::thread::spawn(move || {
        while !a.load(std::sync::atomic::Ordering::Relaxed) {
            let px = sys::foto().2;
            let mut b = b.lock().unwrap();
            if b.last() != Some(&px) {
                b.push(px);
            }
            drop(b);
            std::thread::sleep(Duration::from_millis(4));
        }
    });
    for (dx, dy) in [(-1, 0), (0, -1), (1, 0), (0, 1)] {
        wischen(&mut g, &mut t, dx, dy);
        if zuege() > z0 {
            break;
        }
    }
    halt.store(true, std::sync::atomic::Ordering::Relaxed);
    faden.join().unwrap();
    let bilder = bilder.lock().unwrap();
    if std::env::var("BILDER").is_ok() {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"));
        for (i, px) in bilder.iter().enumerate().take(60) {
            desktop::bild_schreiben(&dir.join(format!("zahlen_{i:02}.png")), &spatz::image::encode_png(640, 360, px));
        }
    }
    assert!(zuege() > z0 && bilder.len() > 5, "{} Zwischenbilder", bilder.len());
    let vorher = sys::foto().2;
    assert!(!brett_gleich(&vor_dem_zug, &vorher), "es hat sich etwas bewegt");
    kern::fenster::BEWEGUNG.store(false, std::sync::atomic::Ordering::Relaxed);
    kern::kern_abschnitt(|| kern::fenster::mit_welt(kern::fenster::Welt::alle_neu_zeichnen));
    std::thread::sleep(Duration::from_millis(500));
    assert!(brett_gleich(&vorher, &sys::foto().2), "nach dem Zug wie frisch gezeichnet");

    // schnell hintereinander, noch während die Steine gleiten: Jeder Wisch
    // zählt (der Stein geht jedes Mal von einer Seite zur anderen)
    for an in [true, false] {
        kern::fenster::BEWEGUNG.store(an, std::sync::atomic::Ordering::Relaxed);
        for p in kern::liste().iter().filter(|p| p.name == "zahlenschieber").map(|p| p.pid).collect::<Vec<_>>() {
            kern::zwangsbeenden(p, 2000);
        }
        START[0].store(0x1000_0000, std::sync::atomic::Ordering::Relaxed);
        kern::starte_name("zahlenschieber").unwrap();
        bis(|| zuletzt().contains("Feld 2.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0"), "ein Stein");
        std::thread::sleep(Duration::from_millis(400));
        let z0 = zuege();
        for i in 0..6 {
            let dx = if i % 2 == 0 { 1 } else { -1 };
            let (x0, y0) = feld_mitte(1, 1);
            for k in 0..=5 {
                g.schritt(t, [Some((AX + x0 + 30 + dx * (k * 18 - 45), AY + y0)), None]);
                t += 16;
                std::thread::sleep(Duration::from_millis(16));
            }
            g.schritt(t, [None, None]);
            t += 40;
            std::thread::sleep(Duration::from_millis(40));
        }
        std::thread::sleep(Duration::from_millis(600));
        assert_eq!(zuege() - z0, 6, "jeder schnelle Wisch zählt (Bewegung {an}): {}", zuletzt());
    }
    kern::fenster::BEWEGUNG.store(false, std::sync::atomic::Ordering::Relaxed);
}

fn brett_gleich(a: &[u32], b: &[u32]) -> bool {
    let ((x0, y0), (x1, y1)) = (feld_mitte(0, 0), feld_mitte(3, 3));
    (AY + y0 - 30..AY + y1 + 30).all(|y| (AX + x0 - 30..AX + x1 + 30).all(|x| a[(y * 640 + x) as usize] == b[(y * 640 + x) as usize]))
}
