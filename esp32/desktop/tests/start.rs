//! Der Start in den Punkten eines Displays (Waveshare): Das Logo steht in der
//! Mitte, und der Schreibtisch zeichnet sich genau einmal.

use kern::mass::Mass;
use kern::{KernAlloc, sys};
use std::sync::Mutex;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

static LOG: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn im_log(anfang: &str) -> usize {
    kern::kern_abschnitt(|| LOG.lock().unwrap().iter().filter(|z| z.starts_with(anfang)).count())
}

fn gezeichnet() -> usize {
    im_log("@icon: gezeichnet")
}

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(10), "Zeitüberschreitung: {was}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Spalten und Zeilen des Logos: alles, was kräftig blau ist.
fn logo() -> Option<(usize, usize, usize, usize)> {
    let (w, _, px) = sys::foto();
    let blau = |p: &u32| p & 255 > 0x90 && p >> 16 & 255 < 0x60;
    let v: Vec<_> = px.iter().enumerate().filter(|(_, p)| blau(p)).map(|(i, _)| (i % w, i / w)).collect();
    Some((v.iter().map(|p| p.0).min()?, v.iter().map(|p| p.0).max()?, v.iter().map(|p| p.1).min()?, v.iter().map(|p| p.1).max()?))
}

#[test]
fn start_waveshare() {
    kern::init(&kern::PC, desktop::PROGRAMME);
    sys::debug_ausgabe_setzen(|z| kern::kern_abschnitt(|| LOG.lock().unwrap().push(z.to_string())));
    kern::mass::display_setzen(Mass::ZWEI);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    let wurzel = std::env::temp_dir().join(format!("esp32os_start_{}", std::process::id()));
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nstyle=0\n").unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    // wie die Firmware: ohne Fenster dieselbe Farbe, Einstellungen schon da
    kern::fenster::mit_welt(|w| w.hintergrund = desktop::shell::START_GRUND);
    desktop::konfig::laden_zum_start();
    // so viele Widgets wie am Gerät
    desktop::widgets::AN.store(0x1F, Relaxed);
    desktop::konfig::WECKER.store(1 << 16 | 7 * 60, Relaxed);
    // auch Schriften und Logo hat sie schon vorbereitet
    desktop::shell::startbild_vorbereiten();
    let vorab = desktop::shell::startbild_belegt();
    assert!(vorab > 240 * 240 * 4 + 500_000, "{vorab} Bytes vor dem Pool");
    kern::starte_name("@start").unwrap();
    bis(|| logo().is_some(), "Logo");
    assert!(!desktop::konfig::GELADEN.load(Relaxed), "gilt nur für einen Start");
    assert_eq!(vorab - desktop::shell::startbild_belegt(), 240 * 240 * 4, "das Logo braucht niemand mehr");
    std::thread::sleep(Duration::from_millis(60));
    let (x0, x1, y0, y1) = logo().unwrap();
    // 43 von 64 Teilen breit, 48 hoch, im Quadrat aus 240 Punkten
    assert!((x0 + x1).abs_diff(1280 + 240 * 5 / 64) <= 4, "Logo von {x0} bis {x1}");
    assert!((175..=182).contains(&(y1 - y0)), "Logo von {y0} bis {y1}");
    // Er rechnet neben dem Startbild; das bleibt stehen, bis es ihn freigibt
    loop {
        let bild = logo();
        if im_log("Startbild: Desktop bereit") > 0 {
            break;
        }
        assert_eq!(bild, Some((x0, x1, y0, y1)), "Startbild");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(gezeichnet(), 1, "erst der Schreibtisch, dann weg mit dem Startbild");
    // Die Schriftzeichen lagen schon bereit, als er zeichnete
    assert_eq!(im_log("Startbild: Desktop bereit"), 1);
    kern::kern_abschnitt(|| {
        let l = LOG.lock().unwrap();
        let z = l.iter().find(|z| z.starts_with("@icon: gezeichnet")).unwrap();
        assert!(z.contains("Uhr") && z.contains("; 0 Byte neue Zeichen"), "{z}");
    });
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(gezeichnet(), 1, "Schreibtisch gezeichnet: {:?}", LOG.lock().unwrap());
    let _ = std::fs::remove_dir_all(&wurzel);
}
