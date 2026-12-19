//! Schlange per Touch (PC): Tipp vor den Kopf startet, Wisch nach oben
//! lenkt, Tipp links neben den Kopf biegt ab, Pause hält an, Weiter, gegen
//! den linken Rand → vorbei,
//! Bildschirmfoto, Neues Spiel.

use desktop::gesten::Gesten;
use desktop::schlange::{FX, FY, K_NEU, K_PAUSE, feld_mitte, knopf_mitte, zuletzt};
use kern::{KernAlloc, sys};
use std::path::Path;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(10), "Zeitüberschreitung: {was}; zuletzt {:?}", zuletzt());
        std::thread::sleep(Duration::from_millis(5));
    }
}

const AX: i32 = FX + 5;
const AY: i32 = FY + 48;

fn tippen(g: &mut Gesten, t: &mut u64, (x, y): (i32, i32)) {
    for d in [0, 50] {
        g.schritt(*t + d, [Some((AX + x, AY + y)), None]);
        std::thread::sleep(Duration::from_millis(5));
    }
    *t += 100;
    g.schritt(*t, [None, None]);
    std::thread::sleep(Duration::from_millis(30));
    *t += 100;
    g.schritt(*t, [None, None]);
    *t += 600;
}

/// Schneller Wisch über 90 px nach (dx, dy) ab (x, y).
fn wischen(g: &mut Gesten, t: &mut u64, (x, y): (i32, i32), dx: i32, dy: i32) {
    for i in 0..=6 {
        g.schritt(*t, [Some((AX + x + dx * i * 15, AY + y + dy * i * 15)), None]);
        *t += 16;
        std::thread::sleep(Duration::from_millis(16));
    }
    g.schritt(*t, [None, None]);
    *t += 600;
}

/// Kopf (x, y) aus „…, Kopf 9/6, …“.
fn kopf() -> (i32, i32) {
    let z = zuletzt();
    let k = z.split(", ").find_map(|t| t.strip_prefix("Kopf ")).unwrap_or_else(|| panic!("kein Kopf: {z}"));
    let (x, y) = k.split_once('/').unwrap();
    (x.parse().unwrap(), y.parse().unwrap())
}

#[test]
fn schlange_tippen_wischen_pause() {
    let wurzel = std::env::temp_dir().join("esp32os_schlange_test");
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
    kern::starte_name("schlange").unwrap();
    bis(|| zuletzt().contains("Bereit"), "Spiel offen");
    std::thread::sleep(Duration::from_millis(300));
    let mut g = Gesten::default();
    let mut t = 1000u64;
    let (kx, ky) = kopf();
    // Tipp rechts vor den Kopf: es geht geradeaus los
    tippen(&mut g, &mut t, feld_mitte(kx + 5, ky));
    bis(|| zuletzt().contains("Laeuft") && kopf().0 > kx, "läuft nach rechts");
    // Wisch nach oben (unten auf dem Feld, weg vom Kopf): biegt nach oben ab
    wischen(&mut g, &mut t, feld_mitte(18, 10), 0, -1);
    bis(|| kopf().1 < ky, "nach oben");
    // Tipp links neben den Kopf: biegt nach links ab
    let (x_oben, _) = kopf();
    tippen(&mut g, &mut t, feld_mitte((x_oben - 4).max(0), kopf().1));
    bis(|| kopf().0 < x_oben, "nach links");
    let y_links = kopf().1;
    // Pause: der Kopf bleibt stehen
    tippen(&mut g, &mut t, knopf_mitte(K_PAUSE));
    bis(|| zuletzt().contains("Pause"), "Pause");
    let stand = kopf();
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(kopf(), stand, "steht in der Pause");
    tippen(&mut g, &mut t, knopf_mitte(K_PAUSE));
    // weiter nach links bis an den Rand → vorbei
    bis(|| zuletzt().contains("Vorbei"), "Rand links");
    assert_eq!(kopf(), (0, y_links), "am linken Rand: {}", zuletzt());
    std::thread::sleep(Duration::from_millis(200));
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join("schlange.png"), &spatz::image::encode_png(w, h, &px));
    tippen(&mut g, &mut t, knopf_mitte(K_NEU));
    bis(|| zuletzt().contains("Bereit") && zuletzt().starts_with("Laenge 3"), "neues Spiel");
    eprintln!("Schlange: {}", zuletzt());
}
