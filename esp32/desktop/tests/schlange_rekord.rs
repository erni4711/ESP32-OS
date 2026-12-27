//! Schlange per Finger: mit fester Saat bis zum Apfel lenken (Tipp über
//! bzw. unter den Kopf, sobald er in der Spalte des Apfels ist), fressen,
//! dann in die Wand – der Rekord steht danach auf 1 und in den Einstellungen.

use desktop::gesten::Gesten;
use desktop::schlange::{FX, FY, SAAT, Spiel, feld_mitte, zuletzt};
use kern::KernAlloc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(10), "Zeitüberschreitung: {was}; zuletzt {:?}", zuletzt());
        std::thread::sleep(Duration::from_millis(2));
    }
}

const AX: i32 = FX + 5;
const AY: i32 = FY + 48;

/// Schneller Tipp (wenige ms echte Zeit), damit die Wende noch vor dem
/// nächsten Schritt ankommt.
fn tippen(g: &mut Gesten, t: &mut u64, (x, y): (i32, i32)) {
    for d in [0, 50] {
        g.schritt(*t + d, [Some((AX + x, AY + y)), None]);
        std::thread::sleep(Duration::from_millis(1));
    }
    *t += 100;
    g.schritt(*t, [None, None]);
    std::thread::sleep(Duration::from_millis(1));
    *t += 100;
    g.schritt(*t, [None, None]);
    *t += 600;
}

fn zahl(wort: &str) -> u32 {
    zuletzt().split(", ").find_map(|t| t.strip_prefix(wort)).and_then(|n| n.trim().parse().ok()).unwrap_or(u32::MAX)
}

fn kopf() -> (i32, i32) {
    let z = zuletzt();
    let k = z.split(", ").find_map(|t| t.strip_prefix("Kopf ")).unwrap_or_else(|| panic!("kein Kopf: {z}"));
    let (x, y) = k.split_once('/').unwrap();
    (x.parse().unwrap(), y.parse().unwrap())
}

#[test]
fn schlange_rekord_per_finger() {
    // Saat mit dem Apfel rechts vom Kopf, nicht in seiner Zeile
    let (saat, (ax, ay), (kx, ky)) = (1..10_000u32)
        .map(|n| {
            let s = Spiel::neu(n);
            (n, s.apfel, s.kopf())
        })
        .find(|&(_, (ax, ay), (kx, ky))| ax > kx + 2 && ay != ky)
        .unwrap();
    SAAT.store(saat, Ordering::Relaxed);
    let wurzel = std::env::temp_dir().join(format!("esp32os_schlange_rekord_{}", std::process::id()));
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
    bis(|| zuletzt().contains("Bereit") && kopf() == (kx, ky), "Spiel offen");
    std::thread::sleep(Duration::from_millis(300));
    let mut g = Gesten::default();
    let mut t = 1000u64;
    // Tipp vor den Kopf: geradeaus nach rechts los
    tippen(&mut g, &mut t, feld_mitte(kx + 3, ky));
    bis(|| zuletzt().contains("Laeuft"), "läuft");
    // in der Spalte des Apfels nach oben bzw. unten abbiegen
    bis(|| kopf().0 == ax, "Spalte des Apfels");
    tippen(&mut g, &mut t, feld_mitte(ax, ay));
    bis(|| zahl("Punkte ") == 1 && zahl("Laenge ") == 4, "Apfel gefressen");
    assert_eq!(kopf().0, ax, "senkrecht in der Spalte des Apfels");
    // weiter bis in die Wand: vorbei, Rekord 1 gespeichert
    bis(|| zuletzt().ends_with("Vorbei"), "Wand");
    assert_eq!(zahl("Rekord "), 1);
    let ini = || desktop::konfig::nachsehen(&wurzel.join("settings/esp32os.ini")).unwrap_or_default();
    bis(|| ini().contains("best_snake=1"), "Rekord gespeichert");
    eprintln!("Schlange: Saat {saat}, Apfel {ax}/{ay}: {}", zuletzt());
}
