//! Z34: Minenfeld per Touch gewinnen (feste Saat, alle Felder ohne Mine
//! antippen) – die Bestzeit steht danach in der Leiste und in den
//! Einstellungen (`best_minefield`) und bleibt nach „Neues Spiel“. Z37:
//! dasselbe Spiel langsamer gewonnen ändert die Bestzeit nicht. Gespielt
//! wird „Schwer“; „Leicht“ hat eine eigene Bestzeit (`best_minefield_easy`).

use desktop::gesten::Gesten;
use desktop::minenfeld::{FX, FY, K_NEU, K_STUFE, LEICHT, SCHWER, STUFEN, Spiel, feld_mitte, zuletzt};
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

/// Mitte eines Knopfs im Arbeitsbereich.
fn knopf(id: u32) -> (i32, i32) {
    let (x, y) = desktop::ui::knopf_holen("minenfeld", id).unwrap_or_else(|| panic!("Knopf {id}; zuletzt {:?}", zuletzt()));
    (x - AX, y - AY)
}

/// Kurzer Tipp auf (x, y).
fn tippen(g: &mut Gesten, t: &mut u64, x: i32, y: i32) {
    g.schritt(*t, [Some((x, y)), None]);
    std::thread::sleep(Duration::from_millis(5));
    *t += 80;
    g.schritt(*t, [None, None]);
    std::thread::sleep(Duration::from_millis(40));
    *t += 100;
    g.schritt(*t, [None, None]);
    *t += 600;
    std::thread::sleep(Duration::from_millis(40));
}

#[test]
fn minenfeld_gewinnen_bestzeit() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_minenfeld_bestzeit_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nlanguage=de\nminefield_level=1\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    desktop::konfig::laden();
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    const SAAT: u32 = 0x00C0_FFEE;
    desktop::minenfeld::SAAT.store(SAAT, core::sync::atomic::Ordering::Relaxed);
    kern::starte_name("minenfeld").unwrap();
    bis(|| zuletzt().contains("Bereit"), "Spiel offen");
    assert!(zuletzt().contains("Beste 0"), "noch keine Bestzeit: {}", zuletzt());
    // Gleiches Spiel nebenher (in `gewinnen`): weiss, wo die Minen liegen
    let mut g = Gesten::default();
    let mut t = 1000u64;
    let tipp = |g: &mut Gesten, t: &mut u64, modell: &mut Spiel, x: usize, y: usize| {
        let vorher = modell.offene();
        assert!(modell.aufdecken(x, y));
        let (px, py) = feld_mitte(modell.stufe, x, y);
        tippen(g, t, AX + px, AY + py);
        let soll = format!("offen {}", modell.offene());
        bis(|| zuletzt().starts_with(&soll), &format!("Feld ({x}, {y}) offen ({vorher} → {})", modell.offene()));
    };
    let gewinnen = |g: &mut Gesten, t: &mut u64, stufe: usize, pause_ms: u64| {
        let mut modell = Spiel::neu(SAAT, stufe);
        tipp(g, t, &mut modell, 7, 4);
        std::thread::sleep(Duration::from_millis(pause_ms));
        for y in 0..STUFEN[stufe].zeilen {
            for x in 0..STUFEN[stufe].spalten {
                if !modell.mine[y][x] && !modell.offen[y][x] {
                    tipp(g, t, &mut modell, x, y);
                }
            }
        }
    };
    gewinnen(&mut g, &mut t, SCHWER, 0);
    bis(|| zuletzt().contains("Gewonnen"), "gewonnen");
    assert!(zuletzt().ends_with(", Rekord"), "neue Bestzeit gemeldet: {}", zuletzt());
    // Z36: alle Minen mit Fahne
    assert!(zuletzt().contains(&format!("Fahnen {}", STUFEN[SCHWER].minen)), "Fahnen auf allen Minen: {}", zuletzt());
    let beste: u32 = zuletzt().split(", ").find_map(|s| s.strip_prefix("Beste ")).and_then(|n| n.parse().ok()).unwrap();
    assert!(beste >= 1, "Bestzeit gesetzt: {}", zuletzt());
    let ini = || desktop::konfig::nachsehen(&wurzel.join("settings/esp32os.ini")).unwrap_or_default();
    bis(|| ini().contains(&format!("best_minefield={beste}")), "Bestzeit gespeichert");
    std::thread::sleep(Duration::from_millis(300));
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join("minenfeld_bestzeit.png"), &spatz::image::encode_png(w, h, &px));
    // Neues Spiel (dieselbe Saat): Bestzeit bleibt stehen
    desktop::minenfeld::SAAT.store(SAAT, core::sync::atomic::Ordering::Relaxed);
    let (x, y) = knopf(K_NEU);
    tippen(&mut g, &mut t, AX + x, AY + y);
    bis(|| zuletzt().contains("Bereit") && zuletzt().contains(&format!("Beste {beste}")), "neues Spiel mit Bestzeit");
    // Z37: langsamer gewonnen – Bestzeit und ini unverändert, kein „Rekord“
    gewinnen(&mut g, &mut t, SCHWER, u64::from(beste) * 1000 + 2000);
    bis(|| zuletzt().contains("Gewonnen"), "zweites Spiel gewonnen");
    let z = zuletzt();
    assert!(z.contains(&format!("Beste {beste}")) && !z.contains("Rekord"), "langsamer: Bestzeit bleibt {beste}: {z}");
    let zeit: u32 = z.split(", ").find_map(|s| s.strip_prefix("Zeit ")).and_then(|n| n.parse().ok()).unwrap();
    assert!(zeit > beste, "zweites Spiel langsamer: {zeit} s");
    assert!(ini().contains(&format!("best_minefield={beste}")), "ini unverändert");
    eprintln!("Minenfeld: {z}");
    // „Leicht“: eigene Bestzeit, die von „Schwer“ bleibt
    desktop::minenfeld::SAAT.store(SAAT, core::sync::atomic::Ordering::Relaxed);
    let (x, y) = knopf(K_STUFE);
    tippen(&mut g, &mut t, AX + x, AY + y);
    bis(|| zuletzt().contains("Bereit") && zuletzt().contains("Beste 0"), "Leicht ohne Bestzeit");
    gewinnen(&mut g, &mut t, LEICHT, 0);
    bis(|| zuletzt().ends_with(", Rekord") && zuletzt().contains(&format!("Fahnen {}", STUFEN[LEICHT].minen)), "Leicht gewonnen");
    bis(|| ini().contains("best_minefield_easy=") && ini().contains(&format!("best_minefield={beste}")), "zwei Bestzeiten");
}
