//! Vier in einer Reihe per Touch (PC): Spalten antippen, der Computer
//! antwortet jedes Mal; volle Spalte (im Bild geprüft) nimmt keinen Stein; Spiel bis zum
//! Ende, Stufe wechseln (neues Spiel, Computer beginnt), Bildschirmfoto.

use desktop::gesten::Gesten;
use desktop::vier::{FX, FY, K_STUFE, feld_mitte, knopf_mitte, zuletzt};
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
    std::thread::sleep(Duration::from_millis(150));
}

/// Zahl hinter `wort` in „Zuege 4, du 0, Computer 0, Mittel, DuDran“.
fn zahl(wort: &str) -> u32 {
    zuletzt().split(", ").find_map(|t| t.strip_prefix(wort)).and_then(|n| n.trim().parse().ok()).unwrap_or(u32::MAX)
}

#[test]
fn vier_tippen_bis_zum_ende() {
    let wurzel = std::env::temp_dir().join("esp32os_vier_test");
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
    kern::starte_name("vier").unwrap();
    bis(|| zuletzt().contains("DuDran"), "Spiel offen");
    let mut g = Gesten::default();
    let mut t = 1000u64;
    // Mitte antippen (oberste Reihe – zählt die ganze Spalte), Computer antwortet
    tippen(&mut g, &mut t, feld_mitte(3, 0));
    bis(|| zahl("Zuege ") == 2 && zuletzt().contains("DuDran"), "Computer antwortet");
    // Spalte 0 füllen: nach 6 Steinen (rote und gelbe) nimmt sie nichts mehr
    let mut zuege = 2;
    while zuletzt().contains("DuDran") {
        tippen(&mut g, &mut t, feld_mitte(0, 3));
        std::thread::sleep(Duration::from_millis(300));
        let z = zahl("Zuege ");
        if z == zuege {
            break; // Spalte voll
        }
        bis(|| !zuletzt().contains("ComputerDran"), "Computer zieht");
        zuege = zahl("Zuege ");
    }
    // Spalte 0 ist voll (alle sechs Felder rot oder gelb im Bild), ein
    // weiterer Tipp dort ändert nichts
    // (Computer und Ablauf ohne Zufall: das Spiel läuft immer gleich und ist hier noch offen)
    assert!(zuletzt().contains("DuDran"), "nach voller Spalte: {}", zuletzt());
    {
        let (w, _, px) = sys::foto();
        for y in 0..6 {
            let (x0, y0) = feld_mitte(0, y);
            let c = px[((AY + y0) * w as i32 + AX + x0) as usize] & 0xFF_FFFF;
            let (r, g, b) = (c >> 16 & 255, c >> 8 & 255, c & 255);
            assert!(r > 200 && b < 80 && (g < 80 || g > 160), "Feld (0, {y}) belegt: {c:06X}");
        }
        let z = zahl("Zuege ");
        tippen(&mut g, &mut t, feld_mitte(0, 3));
        std::thread::sleep(Duration::from_millis(500));
        assert!(zahl("Zuege ") == z && zuletzt().contains("DuDran"), "volle Spalte: {}", zuletzt());
    }
    // weiter, bis das Spiel endet (der Computer gewinnt gegen „immer links“)
    let mut sp = 0;
    while zuletzt().contains("DuDran") {
        let vorher = zahl("Zuege ");
        tippen(&mut g, &mut t, feld_mitte(sp, 5));
        std::thread::sleep(Duration::from_millis(250));
        if zahl("Zuege ") == vorher {
            sp += 1;
            assert!(sp < 7, "keine freie Spalte: {}", zuletzt());
            continue;
        }
        bis(|| !zuletzt().contains("ComputerDran"), "Computer zieht");
    }
    assert!(zuletzt().contains("Verloren") || zuletzt().contains("Gewonnen") || zuletzt().contains("Unentschieden"), "{}", zuletzt());
    assert_eq!(zahl("du ") + zahl("Computer "), u32::from(!zuletzt().contains("Unentschieden")), "Zähler: {}", zuletzt());
    std::thread::sleep(Duration::from_millis(200));
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join("vier.png"), &spatz::image::encode_png(w, h, &px));
    // Stufe wechseln: neues Spiel auf „Schwer“, jetzt beginnt der Computer
    tippen(&mut g, &mut t, knopf_mitte(K_STUFE));
    bis(|| zuletzt().contains("Schwer") && zahl("Zuege ") == 1 && zuletzt().contains("DuDran"), "Computer beginnt");
    eprintln!("Vier: {}", zuletzt());
}
