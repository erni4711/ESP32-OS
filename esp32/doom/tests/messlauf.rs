//! Messlauf mit der echten WAD (falls vorhanden): Der Autopilot kommt aus der
//! Vorführung ins Spiel und spielt; dabei ändert sich keine Datei – weder
//! Spielstände noch default.cfg, auch nicht beim Speichern im Spiel oder beim
//! Verlassen (am 22.11. hat ein Test Spielstände des Nutzers überschrieben).

use doom::steuerung::Modus;
use doom::Doom;
use konsole::{Rahmen, Spiel};
use pudding_core::input::Input;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

unsafe extern "C" {
    fn G_SaveGame(platz: core::ffi::c_int, name: *const core::ffi::c_char);
    fn M_SaveDefaults();
}

/// Alle Dateien unter `d` mit Inhalt.
fn dateien(d: &Path, alle: &mut BTreeMap<PathBuf, Vec<u8>>) {
    for e in std::fs::read_dir(d).unwrap().flatten() {
        if e.path().is_dir() {
            dateien(&e.path(), alle);
        } else {
            alle.insert(e.path(), std::fs::read(e.path()).unwrap());
        }
    }
}

#[test]
fn messlauf_spielt_und_hinterlaesst_nichts() {
    let pfad = Path::new(env!("CARGO_MANIFEST_DIR")).join("wad/DOOM1.WAD");
    let Ok(wad) = std::fs::read(&pfad) else {
        eprintln!("DOOM1.WAD fehlt – Test übersprungen");
        return;
    };
    let ordner = std::env::temp_dir().join("doom_messlauf/");
    let _ = std::fs::remove_dir_all(&ordner);
    std::fs::create_dir_all(ordner.join("saves")).unwrap();
    for i in 0..6 {
        std::fs::write(ordner.join(format!("saves/doomsav{i}.dsg")), format!("Spielstand {i} des Nutzers")).unwrap();
    }
    std::fs::write(ordner.join("default.cfg"), "screenblocks 9\nsfx_volume 3\n").unwrap();
    let mut vorher = BTreeMap::new();
    dateien(&ordner, &mut vorher);
    assert_eq!(vorher.len(), 7);

    doom::nur_lesen(true);
    let mut d = Doom::starten(Box::leak(wad.into_boxed_slice()), ordner.to_str().unwrap());
    d.autopilot();
    let dt = 1.0 / 66.0;
    let mut im_spiel = 0;
    for i in 0..66 * 60 {
        d.update(&Input::default(), dt);
        im_spiel += u32::from(d.modus() == Modus::Spiel);
        // Mitten im Spiel in jeden Platz speichern wollen
        if i % 600 == 599 {
            // SAFETY: Doom läuft nur in diesem Faden, zwischen zwei Tics.
            unsafe { G_SaveGame(i / 600, c"MESSLAUF".as_ptr()) };
        }
    }
    assert!(im_spiel > 66 * 50, "spielt sich selbst ({im_spiel} von {} Bildern im Spiel)", 66 * 60);
    // SAFETY: wie oben.
    unsafe { M_SaveDefaults() };
    let mut r = Rahmen::new(Box::new(d));
    r.messlauf();
    r.beenden();
    let mut nachher = BTreeMap::new();
    dateien(&ordner, &mut nachher);
    // (nicht jeder Wunsch trifft einen Tic, in dem Doom speichern darf)
    assert!(vorher == nachher, "Dateien geändert: {:?}", nachher.keys());
    assert!(doom::verhindert() >= 5, "Versuche kamen an ({})", doom::verhindert());
}
