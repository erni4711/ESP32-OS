//! Minenfeld per Touch (PC): erstes Feld antippen (immer sicher, eine
//! Fläche öffnet sich), ein verdecktes Feld lange halten (Fahne), Schalter
//! „Tippen: Fahne“ und damit eine zweite Fahne, Bildschirmfoto.

use desktop::gesten::Gesten;
use desktop::minenfeld::{FX, FY, K_MODUS, feld_mitte, knopf_mitte, zuletzt};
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

/// Finger auf (x, y) für `ms` Millisekunden.
fn druecken(g: &mut Gesten, t: &mut u64, x: i32, y: i32, ms: u64) {
    let mut d = 0;
    while d <= ms {
        g.schritt(*t + d, [Some((x, y)), None]);
        d += 50;
        std::thread::sleep(Duration::from_millis(5));
    }
    *t += ms + 50;
    g.schritt(*t, [None, None]);
    std::thread::sleep(Duration::from_millis(60));
    *t += 100;
    g.schritt(*t, [None, None]);
    *t += 600;
    std::thread::sleep(Duration::from_millis(150));
}

/// Zahl hinter `wort` in „offen 12, Fahnen 1, Laeuft“.
fn zahl(wort: &str) -> usize {
    let z = zuletzt();
    z.split(", ").find_map(|t| t.strip_prefix(wort)).and_then(|n| n.trim().parse().ok()).unwrap_or(0)
}

#[test]
fn minenfeld_tippen_und_fahnen() {
    let wurzel = std::env::temp_dir().join("esp32os_minenfeld_test");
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
    kern::starte_name("minenfeld").unwrap();
    bis(|| zuletzt().contains("Bereit"), "Spiel offen");
    let mut g = Gesten::default();
    let mut t = 1000u64;
    // erster Tipp in der Mitte: sicher, öffnet mindestens die 3 × 3 Felder
    let (x, y) = feld_mitte(7, 4);
    druecken(&mut g, &mut t, AX + x, AY + y, 80);
    bis(|| zuletzt().contains("Laeuft"), "Spiel läuft");
    let offen = zahl("offen ");
    assert!(offen >= 9, "erster Tipp öffnet eine Fläche: {}", zuletzt());
    // Felder am Rand (meist noch verdeckt): lange halten (Rechtsklick)
    // setzt eine Fahne; offene Felder ändern sich nicht
    let rand = [(0, 0), (13, 0), (0, 7), (13, 7), (6, 0), (6, 7), (0, 3), (13, 3), (3, 0), (10, 7)];
    let mut kandidaten = rand.into_iter();
    while zahl("Fahnen ") < 1 {
        let (fx, fy) = kandidaten.next().unwrap_or_else(|| panic!("keine Fahne gesetzt: {}", zuletzt()));
        let (x, y) = feld_mitte(fx, fy);
        druecken(&mut g, &mut t, AX + x, AY + y, 800);
        std::thread::sleep(Duration::from_millis(100));
    }
    // Schalter „Tippen: Fahne“: jetzt setzt schon ein Tipp die Fahne
    let (x, y) = knopf_mitte(K_MODUS);
    druecken(&mut g, &mut t, AX + x, AY + y, 80);
    while zahl("Fahnen ") < 2 {
        let (fx, fy) = kandidaten.next().unwrap_or_else(|| panic!("keine zweite Fahne: {}", zuletzt()));
        let (x, y) = feld_mitte(fx, fy);
        druecken(&mut g, &mut t, AX + x, AY + y, 80);
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(zahl("offen "), offen, "Fahnen decken nichts auf: {}", zuletzt());
    // Spielzeit läuft (Anzeige alle 0,5 s)
    let z0 = zahl("Zeit ");
    std::thread::sleep(Duration::from_millis(1600));
    assert!(zahl("Zeit ") > z0, "Zeit läuft: {z0} → {}", zuletzt());
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join("minenfeld.png"), &spatz::image::encode_png(w, h, &px));
    eprintln!("Minenfeld: {}", zuletzt());
}
