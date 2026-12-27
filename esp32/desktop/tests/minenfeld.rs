//! Minenfeld per Touch (PC): erstes Feld antippen (immer sicher, eine
//! Fläche öffnet sich), ein verdecktes Feld lange halten (Fahne),
//! Umschaltung „Fahne“ und damit eine zweite Fahne, Bildschirmfoto. Zuerst
//! auf „Leicht“ (grosse Felder), nach dem Wechsel der Stufe auf „Schwer“.

use desktop::gesten::Gesten;
use desktop::minenfeld::{FX, FY, K_MODUS, K_OEFFNEN, K_STUFE, LEICHT, SCHWER, STUFEN, feld_mitte, zuletzt};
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

/// Tippen, Fahne per Halten, Fahne per Umschaltung, Zeit läuft. Liefert die
/// Felder mit Fahne.
fn spielen(g: &mut Gesten, t: &mut u64, stufe: usize) -> Vec<(usize, usize)> {
    // erster Tipp in der Mitte: sicher, öffnet mindestens die 3 × 3 Felder
    let (x, y) = feld_mitte(stufe, 7, 4);
    druecken(g, t, AX + x, AY + y, 80);
    bis(|| zuletzt().contains("Laeuft"), "Spiel läuft");
    let offen = zahl("offen ");
    assert!(offen >= 9, "erster Tipp öffnet eine Fläche: {}", zuletzt());
    // Felder am Rand (meist noch verdeckt): lange halten (Rechtsklick)
    // setzt eine Fahne; offene Felder ändern sich nicht
    let (r, u) = (STUFEN[stufe].spalten - 1, STUFEN[stufe].zeilen - 1);
    let rand = [(0, 0), (r, 0), (0, u), (r, u), (6, 0), (6, u), (0, 3), (r, 3), (3, 0), (r - 3, u)];
    let mut kandidaten = rand.into_iter();
    let mut mit_fahne = Vec::new();
    while zahl("Fahnen ") < 1 {
        let (fx, fy) = kandidaten.next().unwrap_or_else(|| panic!("keine Fahne gesetzt: {}", zuletzt()));
        let (x, y) = feld_mitte(stufe, fx, fy);
        druecken(g, t, AX + x, AY + y, 800);
        std::thread::sleep(Duration::from_millis(100));
        if zahl("Fahnen ") > mit_fahne.len() {
            mit_fahne.push((fx, fy));
        }
    }
    // Umschaltung „Fahne“: jetzt setzt schon ein Tipp die Fahne
    let (x, y) = knopf(K_MODUS);
    druecken(g, t, AX + x, AY + y, 80);
    while zahl("Fahnen ") < 2 {
        let (fx, fy) = kandidaten.next().unwrap_or_else(|| panic!("keine zweite Fahne: {}", zuletzt()));
        let (x, y) = feld_mitte(stufe, fx, fy);
        druecken(g, t, AX + x, AY + y, 80);
        std::thread::sleep(Duration::from_millis(100));
        if zahl("Fahnen ") > mit_fahne.len() {
            mit_fahne.push((fx, fy));
        }
    }
    assert_eq!(zahl("offen "), offen, "Fahnen decken nichts auf: {}", zuletzt());
    // Spielzeit läuft
    let z0 = zahl("Zeit ");
    std::thread::sleep(Duration::from_millis(1600));
    assert!(zahl("Zeit ") > z0, "Zeit läuft: {z0} → {}", zuletzt());
    mit_fahne
}

#[test]
fn minenfeld_tippen_und_fahnen() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_minenfeld_test_{}", std::process::id()));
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
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    let foto = |name: &str| {
        let (w, h, px) = sys::foto();
        desktop::bild_schreiben(&dir.join(name), &spatz::image::encode_png(w, h, &px));
    };
    let mit_fahne = spielen(&mut g, &mut t, LEICHT);
    foto("minenfeld_leicht.png");
    // zurück auf „Öffnen“: ein Tipp auf eine Fahne ändert nichts mehr
    let (x, y) = knopf(K_OEFFNEN);
    druecken(&mut g, &mut t, AX + x, AY + y, 80);
    let vorher = (zahl("offen "), zahl("Fahnen "));
    assert_eq!(mit_fahne.len(), 2);
    for (fx, fy) in mit_fahne {
        let (x, y) = feld_mitte(LEICHT, fx, fy);
        druecken(&mut g, &mut t, AX + x, AY + y, 80);
    }
    assert_eq!((zahl("offen "), zahl("Fahnen ")), vorher, "Fahne schützt vor dem Öffnen: {}", zuletzt());
    // Stufe „Schwer“: neues Spiel, die Wahl steht in den Einstellungen;
    // mitten in der Partie erst beim zweiten Tipp
    let (x, y) = knopf(K_STUFE);
    druecken(&mut g, &mut t, AX + x, AY + y, 80);
    assert!(zuletzt().contains("Laeuft"), "fragt erst: {}", zuletzt());
    // (gleich nochmals wäre ein Doppeltipp und keine Antwort)
    std::thread::sleep(std::time::Duration::from_millis(300));
    druecken(&mut g, &mut t, AX + x, AY + y, 80);
    bis(|| zuletzt().contains("Bereit") && zahl("Fahnen ") == 0, "neues Spiel");
    bis(|| desktop::konfig::nachsehen(&wurzel.join("settings/esp32os.ini")).unwrap_or_default().contains("minefield_level=1"), "Stufe gespeichert");
    spielen(&mut g, &mut t, SCHWER);
    foto("minenfeld.png");
    eprintln!("Minenfeld: {}", zuletzt());
}
