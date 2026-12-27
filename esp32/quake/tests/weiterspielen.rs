//! Nach der Home-Taste geht es in Quake dort weiter, wo man war: `beenden()`
//! schreibt `auto.sav`, der nächste Start lädt es und wartet im Menü; ein
//! abgeschnittener Stand führt in die Vorführung. Speichern im Menü ersetzt
//! den alten Stand erst, wenn der neue ganz ist. Mit der echten PAK (falls
//! vorhanden), nur 32 Bit wie das Board. Quake gibt es nur einmal je Prozess,
//! darum startet sich der Test für jeden Start selbst:
//!
//! ```text
//! cargo test --profile sim -q -p quake --target i686-pc-windows-msvc --test weiterspielen
//! ```
#![cfg(target_pointer_width = "32")]

use core::ffi::{CStr, c_char, c_int, c_void};
use konsole::Spiel;
use pudding_core::input::Input;
use quake::steuerung::Modus;
use quake::{Pak, Quake, befehl};
use std::ffi::CString;
use std::path::Path;
use std::process::Command;

const START: &str = "QUAKE_WEITER_START";

unsafe extern "C" {
    fn QG_Karte() -> *const c_char;
    static loadable: [c_int; 12];
    fn fopen(pfad: *const c_char, art: *const c_char) -> *mut c_void;
    fn fputs(text: *const c_char, f: *mut c_void) -> c_int;
    fn Host_Austauschen(f: *mut c_void, name: *const c_char) -> c_int;
}

/// Speicher voll: Das Schreiben in „<name>.neu“ scheitert (hier, weil die
/// Datei nur zum Lesen offen ist). Hat Quake sie trotzdem übernommen?
fn uebernommen_trotz_fehler(name: &Path) -> bool {
    let neu = name.with_extension("sav.neu");
    std::fs::write(&neu, "5\nhalb").unwrap();
    let c = |p: &Path| CString::new(p.to_str().unwrap()).unwrap();
    // SAFETY: gültige Zeichenketten, die Datei schliesst Host_Austauschen.
    let r = unsafe {
        let f = fopen(c(&neu).as_ptr(), c"r".as_ptr());
        assert!(!f.is_null());
        fputs(c"}\n".as_ptr(), f);
        Host_Austauschen(f, c(name).as_ptr())
    };
    r != 0 || neu.exists()
}

fn karte() -> String {
    // SAFETY: Quake wartet zwischen zwei `update` auf seinen nächsten Auftrag.
    unsafe { CStr::from_ptr(QG_Karte()) }.to_string_lossy().into_owned()
}

/// Ein Start von Quake, wie ihn `START` nennt.
fn start(was: &str, pak: Vec<u8>, pfad: &Path, ordner: &str) {
    Quake::virtuelle_zeit();
    let mut q = Quake::starten(Pak::Speicher(Box::leak(pak.into_boxed_slice())), pfad.to_str().unwrap(), ordner);
    let schritt = |q: &mut Quake, n: usize| {
        for _ in 0..n {
            q.update(&Input::default(), 0.05);
        }
    };
    if was == "gleich" {
        // Home, während der Stand noch lädt
        return q.beenden();
    }
    schritt(&mut q, 60);
    let weiter = |karte_soll: &str| assert_eq!((q.modus(), karte().as_str()), (Modus::Menue, karte_soll), "{was}: angehalten im Menü");
    match was {
        "neu" => {
            assert_ne!(q.modus(), Modus::Spiel, "Vorführung");
            befehl("map e1m1\n");
            schritt(&mut q, 60);
            assert_eq!((q.modus(), karte().as_str()), (Modus::Spiel, "e1m1"));
            q.beenden();
        }
        "tot" => {
            // Im nächsten Level gestorben: Da sichert Quake nicht mehr
            weiter("e1m1");
            befehl("map e1m2\n");
            schritt(&mut q, 60);
            befehl("kill\n");
            schritt(&mut q, 10);
            q.beenden();
        }
        "quit" => {
            weiter("e1m2");
            befehl("map e1m3\n");
            schritt(&mut q, 60);
            // (in der Konsole fragt es nicht nach)
            befehl("toggleconsole\nquit\n");
            schritt(&mut q, 20);
            panic!("Quit beendet das Programm");
        }
        "nach_quit" => weiter("e1m3"),
        "platz" => {
            weiter("e1m1");
            befehl("togglemenu\n");
            let datei = |name: &str| Path::new(ordner).join("id1").join(name);
            let alt = std::fs::read(datei("s0.sav")).unwrap();
            // Die Nebendatei lässt sich nicht anlegen: Der alte Stand bleibt
            std::fs::create_dir(datei("s0.sav.neu")).unwrap();
            befehl("save s0\n");
            schritt(&mut q, 5);
            let bleibt = std::fs::read(datei("s0.sav")).unwrap() == alt;
            std::fs::remove_dir(datei("s0.sav.neu")).unwrap();
            assert!(!uebernommen_trotz_fehler(&datei("s0.sav")) && std::fs::read(datei("s0.sav")).unwrap() == alt, "Speicher voll");
            // Von früher: Beim Speichern fiel der Strom aus, s1.sav ist leer
            std::fs::write(datei("s1.sav"), "").unwrap();
            befehl("save s0\nmenu_load\n");
            schritt(&mut q, 5);
            let neu = std::fs::read(datei("s0.sav")).unwrap();
            assert!(neu != alt && neu.trim_ascii_end().ends_with(b"}"), "gespeichert");
            assert!(!datei("s0.sav.neu").exists());
            // SAFETY: wie bei karte()
            let ladbar = unsafe { [loadable[0], loadable[1], loadable[2], loadable[3], loadable[4]] };
            assert_eq!((bleibt, ladbar), (true, [1, 0, 1, 1, 0]), "alter Stand bleibt, leere Felder sind frei");
        }
        "weiter" => {
            weiter("e1m1");
            befehl("togglemenu\n");
            schritt(&mut q, 20);
            assert_eq!((q.modus(), karte().as_str()), (Modus::Spiel, "e1m1"), "es geht weiter");
        }
        _ => assert_ne!(karte(), "e1m1", "abgeschnitten: Vorführung"),
    }
}

#[test]
fn home_taste_verliert_nichts() {
    let pfad = Path::new(env!("CARGO_MANIFEST_DIR")).join("pak/pak0.pak");
    let Ok(pak) = std::fs::read(&pfad) else {
        eprintln!("pak0.pak fehlt – Test übersprungen");
        return;
    };
    if let Ok(s) = std::env::var(START) {
        let (was, ordner) = s.split_once('|').expect("was|Ordner");
        return start(was, pak, &pfad, ordner);
    }
    let ordner = std::env::temp_dir().join(format!("quake_weiter_{}", std::process::id()));
    std::fs::create_dir_all(ordner.join("id1")).unwrap();
    let neustart = |was: &str| {
        let s = Command::new(std::env::current_exe().unwrap()).arg("--nocapture").env(START, format!("{was}|{}", ordner.display())).status().unwrap();
        assert!(s.success(), "Start „{was}“");
    };
    let auto = ordner.join("id1/auto.sav");
    neustart("neu");
    neustart("gleich");
    neustart("weiter");
    // Speichern im Menü. Vorher fiel beim Austauschen der Strom aus: s2 ist
    // schon gelöscht, bei s3 und s4 ist der neue Stand halb
    let id1 = |name: &str| ordner.join("id1").join(name);
    let d = std::fs::read(&auto).unwrap();
    for (name, laenge) in [("s0.sav", d.len()), ("s2.sav.neu", d.len()), ("s3.sav", d.len()), ("s3.sav.neu", d.len() / 2), ("s4.sav.neu", 0)] {
        std::fs::write(id1(name), &d[..laenge]).unwrap();
    }
    neustart("platz");
    assert!(std::fs::read(id1("s2.sav")).unwrap() == d && std::fs::read(id1("s3.sav")).unwrap() == d);
    assert!(["s2.sav.neu", "s3.sav.neu", "s4.sav.neu", "s4.sav"].iter().all(|n| !id1(n).exists()), "aufgeräumt");
    neustart("tot");
    neustart("quit");
    neustart("nach_quit");
    let d = std::fs::read(&auto).expect("nach dem Laden noch da");
    std::fs::write(&auto, &d[..d.len() / 2]).unwrap();
    neustart("kaputt");
    let _ = std::fs::remove_dir_all(&ordner);
}
