//! Messlauf mit der echten PAK (falls vorhanden): Quake schreibt und löscht
//! keine Datei – weder config.cfg noch Spielstände.

use konsole::{Rahmen, Spiel};
use pudding_core::input::Input;
use quake::{Pak, Quake};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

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
fn messlauf_hinterlaesst_nichts() {
    let pfad = Path::new(env!("CARGO_MANIFEST_DIR")).join("pak/pak0.pak");
    let Ok(pak) = std::fs::read(&pfad) else {
        eprintln!("pak0.pak fehlt – Test übersprungen");
        return;
    };
    let ordner = std::env::temp_dir().join("quake_messlauf");
    let _ = std::fs::remove_dir_all(&ordner);
    std::fs::create_dir_all(ordner.join("id1")).unwrap();
    std::fs::write(ordner.join("id1/config.cfg"), "sensitivity 7\nvolume 0.3\n").unwrap();
    std::fs::write(ordner.join("id1/s0.sav"), "Spielstand des Nutzers").unwrap();
    let mut vorher = BTreeMap::new();
    dateien(&ordner, &mut vorher);

    Quake::virtuelle_zeit();
    quake::nur_lesen(true);
    let mut q = Quake::starten(Pak::Speicher(Box::leak(pak.into_boxed_slice())), pfad.to_str().unwrap(), ordner.to_str().unwrap());
    // (gespielt wird nur mit 32 Bit wie am Board, siehe autopilot.rs)
    if cfg!(target_pointer_width = "32") {
        q.autopilot(true);
    }
    for i in 0..33 * 30 {
        q.update(&Input::default(), 1.0 / 33.0);
        if i % 200 == 199 {
            quake::befehl("save s0\n");
            quake::befehl("host_writeconfig\n");
        }
    }
    assert!(q.bilder() > 500, "läuft ({})", q.bilder());
    quake::ffi::konfig_schreiben();
    let mut r = Rahmen::new(Box::new(q));
    r.messlauf();
    r.beenden();
    let mut nachher = BTreeMap::new();
    dateien(&ordner, &mut nachher);
    assert!(vorher == nachher, "Dateien geändert: {:?}", nachher.keys());
    assert!(quake::verhindert() >= 1, "Versuch kam an");
}
