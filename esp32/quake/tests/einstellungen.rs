//! Z21: Einstellungen aus dem Optionsmenü bleiben erhalten – beenden()
//! schreibt config.cfg, und die festen Vorgaben setzen gesicherte Werte beim
//! nächsten Start nicht mehr zurück. Quake gibt es nur einmal je Prozess:
//! der zweite Start läuft als eigener Prozess (dieses Testprogramm mit
//! `QUAKE_EINSTELLUNGEN_ZWEITER=<Ordner>`). Mit der echten PAK, nur 32 Bit:
//!
//! ```text
//! cargo test --profile sim -q -p quake --target i686-pc-windows-msvc --test einstellungen
//! ```
#![cfg(target_pointer_width = "32")]

use core::ffi::{c_char, c_float};
use konsole::{Spiel, Wechsel};
use pudding_core::input::Input;
use quake::{Pak, Quake};
use std::ffi::CString;
use std::path::Path;
use std::time::Duration;

unsafe extern "C" {
    fn QG_CvarWert(name: *const c_char) -> c_float;
}

fn wert(name: &str) -> f32 {
    let c = CString::new(name).unwrap();
    // SAFETY: Quake wartet zwischen zwei `update` auf seinen nächsten Auftrag.
    unsafe { QG_CvarWert(c.as_ptr()) }
}

fn quake_in(ordner: &Path) -> Option<Quake> {
    let pfad = Path::new(env!("CARGO_MANIFEST_DIR")).join("pak/pak0.pak");
    let pak = std::fs::read(&pfad).ok()?;
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(120));
        eprintln!("Quake hängt");
        std::process::exit(101);
    });
    Quake::virtuelle_zeit();
    let mut q = Quake::starten(Pak::Speicher(Box::leak(pak.into_boxed_slice())), pfad.to_str().unwrap(), ordner.to_str().unwrap());
    for _ in 0..5 {
        assert!(matches!(q.update(&Input::default(), 0.05), Wechsel::Bleiben));
    }
    Some(q)
}

#[test]
fn einstellungen_bleiben_erhalten() {
    if let Ok(ordner) = std::env::var("QUAKE_EINSTELLUNGEN_ZWEITER") {
        // zweiter Start: die gesicherten Werte gelten
        let _q = quake_in(Path::new(&ordner)).expect("PAK");
        assert_eq!(wert("volume"), 0.25, "Lautstärke aus config.cfg");
        assert_eq!(wert("sensitivity"), 9.0, "Empfindlichkeit aus config.cfg");
        assert_eq!(wert("joyadvaxisx"), 3.0, "Touch-Achsen weiter fest");
        return;
    }
    let ordner = std::env::temp_dir().join("quake_einstellungen_test");
    let _ = std::fs::remove_dir_all(&ordner);
    std::fs::create_dir_all(ordner.join("id1")).unwrap();
    let Some(mut q) = quake_in(&ordner) else {
        eprintln!("pak0.pak fehlt – Test übersprungen");
        return;
    };
    // erster Start: Vorgaben der Konsole
    assert_eq!(wert("volume"), 0.8);
    assert_eq!(wert("sensitivity"), 5.0);
    quake::ffi::befehl("volume 0.25\nsensitivity 9\n");
    assert!(matches!(q.update(&Input::default(), 0.05), Wechsel::Bleiben));
    q.beenden();
    let cfg = std::fs::read_to_string(ordner.join("id1/config.cfg")).expect("config.cfg geschrieben");
    assert!(cfg.contains("volume \"0.25\""), "{cfg}");
    let ok = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "einstellungen_bleiben_erhalten", "--nocapture"])
        .env("QUAKE_EINSTELLUNGEN_ZWEITER", &ordner)
        .status()
        .unwrap()
        .success();
    assert!(ok, "zweiter Start mit den gesicherten Werten");
    let _ = std::fs::remove_dir_all(&ordner);
}
