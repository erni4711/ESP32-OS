//! Z21: der Entwicklungs-Haken `DOOM_SPEICHERTEST` speichert nur in die
//! Plätze 6 und 7, räumt sie danach weg und lässt die Spielstände des
//! Nutzers (Plätze 0–5) unberührt. Läuft nur mit gesetzter Variable und
//! vorhandener WAD:
//!
//! ```text
//! DOOM_SPEICHERTEST=1 cargo test --release -p doom --test speichertest
//! ```

use doom::Doom;
use konsole::{Spiel, Wechsel};
use pudding_core::input::Input;
use std::path::Path;

#[test]
fn speichertest_laesst_die_spielstaende_des_nutzers_in_ruhe() {
    if option_env!("DOOM_SPEICHERTEST").is_none() {
        eprintln!("DOOM_SPEICHERTEST nicht gesetzt – Test übersprungen");
        return;
    }
    let pfad = Path::new(env!("CARGO_MANIFEST_DIR")).join("wad/DOOM1.WAD");
    let Ok(wad) = std::fs::read(&pfad) else {
        eprintln!("DOOM1.WAD fehlt – Test übersprungen");
        return;
    };
    let ordner = std::env::temp_dir().join("doom_speichertest/");
    let _ = std::fs::remove_dir_all(&ordner);
    let saves = ordner.join("saves");
    std::fs::create_dir_all(&saves).unwrap();
    // „Spielstände des Nutzers“ in den Plätzen 0–5
    let nutzer = |i: usize| format!("Spielstand {i} des Nutzers").into_bytes();
    for i in 0..6 {
        std::fs::write(saves.join(format!("doomsav{i}.dsg")), nutzer(i)).unwrap();
    }
    Doom::virtuelle_zeit();
    let mut d = Doom::starten(Box::leak(wad.into_boxed_slice()), ordner.to_str().unwrap());
    let mut fertig = false;
    for _ in 0..20_000 {
        if !matches!(d.update(&Input::default(), 1.0 / 35.0), Wechsel::Bleiben) {
            fertig = true;
            break;
        }
    }
    assert!(fertig, "Speichertest endet (8 Spielstände)");
    for i in 0..6 {
        assert_eq!(std::fs::read(saves.join(format!("doomsav{i}.dsg"))).unwrap(), nutzer(i), "Platz {i} unberührt");
    }
    for i in 6..8 {
        assert!(!saves.join(format!("doomsav{i}.dsg")).exists(), "Testplatz {i} weggeräumt");
    }
    let _ = std::fs::remove_dir_all(&ordner);
}
