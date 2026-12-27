//! Nach der Home-Taste geht es in Doom dort weiter, wo man war: `beenden()`
//! sichert auf Platz 8, der nächste Start lädt ihn und wartet im Menü. Die
//! Plätze des Spielers bleiben, wie sie sind; ein beschädigter Stand führt in
//! den Titel. Fällt beim Austauschen der Strom aus, gilt der alte Stand
//! wieder. Mit der echten WAD (falls vorhanden); Doom gibt es nur einmal je
//! Prozess, darum startet sich der Test für jeden Start selbst.
//!
//! ```text
//! cargo test --release -p doom --test weiterspielen
//! ```

use doom::steuerung::Modus;
use doom::{Doom, ffi};
use konsole::Spiel;
use pudding_core::input::Input;
use core::ffi::{c_char, c_int};
use std::path::{Path, PathBuf};
use std::process::Command;

const START: &str = "DOOM_WEITER_START";

unsafe extern "C" {
    fn G_SaveGame(platz: c_int, name: *const c_char);
    static mut sfxVolume: c_int;
    static mut musicVolume: c_int;
}

/// Ein Start von Doom, wie ihn `START` nennt.
fn start(was: &str, wad: Vec<u8>, ordner: &Path) {
    let mut d = Doom::starten(Box::leak(wad.into_boxed_slice()), &format!("{}/", ordner.display()));
    let schritt = |d: &mut Doom, i: Input, n: usize| {
        for _ in 0..n {
            d.update(&i, 1.0 / 55.0);
        }
    };
    schritt(&mut d, Input::default(), 55);
    // SAFETY: reine Abfrage, Doom läuft nur in diesem Faden.
    let level = || unsafe { ffi::DG_Level() };
    match was {
        "neu" => {
            assert_eq!(d.modus(), Modus::Zwischen, "Titel");
            schritt(&mut d, Input::touch_at(320, 180), 1);
            schritt(&mut d, Input::default(), 20);
            for _ in 0..3 {
                schritt(&mut d, Input::touch_at(320, 128), 1);
                schritt(&mut d, Input::default(), 20);
            }
            assert_eq!((d.modus(), level()), (Modus::Spiel, 11), "neues Spiel");
            schritt(&mut d, Input::default(), 100);
            // im Menü eingestellt: kommt nach dem Neustart wieder
            // SAFETY: Doom läuft nur in diesem Faden.
            unsafe { sfxVolume = 3 };
            d.beenden();
            // Der neue Stand lässt sich nicht an seinen Platz bringen (hier
            // liegt dort ein Ordner, der nicht weicht): Der alte bleibt
            let platz = ordner.join("saves/doomsav7.dsg");
            std::fs::create_dir_all(platz.join("voll")).unwrap();
            std::fs::create_dir_all(ordner.join("saves/doomsav7.dsg.alt/voll")).unwrap();
            // SAFETY: Doom läuft nur in diesem Faden, zwischen zwei Tics.
            unsafe { G_SaveGame(7, c"VOLL".as_ptr()) };
            schritt(&mut d, Input::default(), 30);
            assert!(platz.join("voll").exists() && !ordner.join("saves/temp.dsg").exists());
            std::fs::remove_dir_all(platz).unwrap();
            std::fs::remove_dir_all(ordner.join("saves/doomsav7.dsg.alt")).unwrap();
        }
        "weiter" => {
            assert_eq!((d.modus(), level()), (Modus::Menue, 11), "angehalten im Menü");
            // SAFETY: Doom läuft nur in diesem Faden.
            unsafe {
                assert_eq!({ sfxVolume }, 3, "Lautstärke gemerkt");
                musicVolume = (musicVolume + 5) % 16;
            }
            // „Zurück“ schliesst das Menü: Es geht weiter, die Musik bleibt so
            schritt(&mut d, Input::touch_at(600, 36), 1);
            schritt(&mut d, Input::default(), 30);
            let cfg = std::fs::read_to_string(ordner.join("default.cfg")).expect("default.cfg");
            // SAFETY: Doom läuft nur in diesem Faden.
            let musik = unsafe { musicVolume };
            assert!(cfg.contains(&format!("music_volume {musik}\n")) && cfg.contains("sfx_volume 3\n"), "{cfg}");
            assert_eq!(d.modus(), Modus::Spiel, "im Level");
        }
        _ => assert_eq!(d.modus(), Modus::Zwischen, "beschädigt: Titel"),
    }
}

#[test]
fn home_taste_verliert_nichts() {
    let Ok(wad) = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("wad/DOOM1.WAD")) else {
        eprintln!("DOOM1.WAD fehlt – Test übersprungen");
        return;
    };
    if let Ok(s) = std::env::var(START) {
        let (was, ordner) = s.split_once('|').expect("was|Ordner");
        return start(was, wad, Path::new(ordner));
    }
    let ordner: PathBuf = std::env::temp_dir().join(format!("doom_weiter_{}", std::process::id()));
    let saves = ordner.join("saves");
    std::fs::create_dir_all(&saves).unwrap();
    for i in 0..6 {
        std::fs::write(saves.join(format!("doomsav{i}.dsg")), format!("Stand {i}")).unwrap();
    }
    let neustart = |was: &str| {
        let s = Command::new(std::env::current_exe().unwrap()).arg("--nocapture").env(START, format!("{was}|{}", ordner.display())).status().unwrap();
        assert!(s.success(), "Start „{was}“");
    };
    let auto = saves.join("doomsav8.dsg");
    neustart("neu");
    assert!(auto.exists(), "gesichert");
    neustart("weiter");
    // Strom weg zwischen den beiden Umbenennungen (Platz 8 und 0), kurz
    // danach (Platz 1)
    let alt = |i: u32| saves.join(format!("doomsav{i}.dsg.alt"));
    std::fs::rename(&auto, alt(8)).unwrap();
    std::fs::rename(saves.join("doomsav0.dsg"), alt(0)).unwrap();
    std::fs::write(alt(1), "früher").unwrap();
    std::fs::rename(ordner.join("default.cfg"), ordner.join("default.cfg.alt")).unwrap();
    neustart("weiter");
    let neben: Vec<_> = std::fs::read_dir(&saves).unwrap().flatten().map(|e| e.file_name()).filter(|n| !n.to_string_lossy().ends_with(".dsg")).collect();
    assert!(neben.is_empty(), "aufgeräumt: {neben:?}");
    let mut d = std::fs::read(&auto).expect("nach dem Laden noch da");
    d.truncate(d.len() / 2);
    std::fs::write(&auto, d).unwrap();
    neustart("kaputt");
    neustart("kaputt");
    for i in 0..6 {
        assert_eq!(std::fs::read(saves.join(format!("doomsav{i}.dsg"))).unwrap(), format!("Stand {i}").into_bytes(), "Platz {i} unberührt");
    }
    let _ = std::fs::remove_dir_all(&ordner);
}
