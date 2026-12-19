//! Paare per Touch (PC): Karte 0 und nacheinander andere Karten antippen,
//! falsche Paare drehen sich von selbst wieder um, bis das erste Paar
//! gefunden ist; Bildschirmfoto mit offenen Karten, Neues Spiel.

use desktop::gesten::Gesten;
use desktop::paare::{FX, FY, KARTEN, karte_mitte, knopf_mitte, zuletzt};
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

fn tippen(g: &mut Gesten, t: &mut u64, (x, y): (i32, i32)) {
    for d in [0, 50] {
        g.schritt(*t + d, [Some((AX + x, AY + y)), None]);
        std::thread::sleep(Duration::from_millis(5));
    }
    *t += 100;
    g.schritt(*t, [None, None]);
    std::thread::sleep(Duration::from_millis(60));
    *t += 100;
    g.schritt(*t, [None, None]);
    *t += 600;
    std::thread::sleep(Duration::from_millis(120));
}

fn zahl(wort: &str) -> u32 {
    zuletzt().split(", ").find_map(|t| t.strip_prefix(wort)).and_then(|n| n.trim().parse().ok()).unwrap_or(u32::MAX)
}

#[test]
fn paare_tippen_bis_zum_ersten_paar() {
    let wurzel = std::env::temp_dir().join("esp32os_paare_test");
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
    kern::starte_name("paare").unwrap();
    bis(|| zuletzt().contains("Bereit"), "Spiel offen");
    let mut g = Gesten::default();
    let mut t = 1000u64;
    let mut gefunden = false;
    for k in 1..KARTEN {
        tippen(&mut g, &mut t, karte_mitte(0));
        bis(|| zahl("offen ") == 1, "Karte 0 offen");
        tippen(&mut g, &mut t, karte_mitte(k));
        bis(|| zahl("Zuege ") == k as u32, "Zug gezählt");
        if zahl("Paare ") == 1 {
            gefunden = true;
            break;
        }
        // falsches Paar dreht sich nach 0,9 s selbst um
        bis(|| zahl("offen ") == 0, "zugedeckt");
    }
    assert!(gefunden, "Partner von Karte 0 nicht gefunden: {}", zuletzt());
    // zwei weitere Karten offen lassen (fürs Bild)
    for k in [1, 2] {
        tippen(&mut g, &mut t, karte_mitte(k));
    }
    std::thread::sleep(Duration::from_millis(200));
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join("paare.png"), &spatz::image::encode_png(w, h, &px));
    tippen(&mut g, &mut t, knopf_mitte());
    bis(|| zuletzt().contains("Bereit") && zahl("Zuege ") == 0, "neues Spiel");
    eprintln!("Paare: {}", zuletzt());
}
