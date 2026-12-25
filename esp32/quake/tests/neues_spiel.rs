//! Z21: „New Game“ im laufenden Spiel fragt nach, ohne zu hängen (vorher
//! wartete SCR_ModalMessage in einer Schleife auf eine Taste, die nie kam).
//! Mit der echten PAK (falls vorhanden), nur 32 Bit wie das Board:
//!
//! ```text
//! cargo test --profile sim -q -p quake --target i686-pc-windows-msvc --test neues_spiel
//! ```
#![cfg(target_pointer_width = "32")]

use core::ffi::{CStr, c_char, c_int};
use konsole::{Spiel, Wechsel};
use pudding_core::input::Input;
use quake::{Pak, Quake};
use std::time::Duration;

unsafe extern "C" {
    fn QG_Karte() -> *const c_char;
    fn Key_Event(key: c_int, down: c_int);
    fn Cbuf_AddText(text: *const c_char);
    fn M_Menu_SinglePlayer_f();
    static m_state: c_int;
    static key_dest: c_int;
}

const K_ENTER: c_int = 13;
const K_ESCAPE: c_int = 27;
/// Menüzustände aus menu.c (Reihenfolge der Aufzählung).
const M_NONE: c_int = 0;
const M_SINGLEPLAYER: c_int = 2;
const M_NEUESSPIEL: c_int = 19;
/// key_dest: Spiel bzw. Menü (key_game, key_console, key_message, key_menu).
const KEY_GAME: c_int = 0;
const KEY_MENU: c_int = 3;

fn karte() -> String {
    // SAFETY: Quake wartet zwischen zwei `update` auf seinen nächsten Auftrag.
    unsafe { CStr::from_ptr(QG_Karte()) }.to_string_lossy().into_owned()
}

fn taste(k: c_int) {
    // SAFETY: wie oben – Quake steht zwischen zwei Bildern.
    unsafe {
        Key_Event(k, 1);
        Key_Event(k, 0);
    }
}

fn zustand() -> (c_int, c_int) {
    // SAFETY: wie oben.
    unsafe { (m_state, key_dest) }
}

#[test]
fn neues_spiel_fragt_ohne_zu_haengen() {
    let pfad = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("pak/pak0.pak");
    let Ok(pak) = std::fs::read(&pfad) else {
        eprintln!("pak0.pak fehlt – Test übersprungen");
        return;
    };
    // Wächter: hängt Quake, endet der Test mit Fehler statt nie
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(120));
        eprintln!("Quake hängt (Rückfrage „New Game“)");
        std::process::exit(101);
    });
    let ordner = std::env::temp_dir().join("quake_neues_spiel_test");
    let _ = std::fs::remove_dir_all(&ordner);
    std::fs::create_dir_all(ordner.join("id1")).unwrap();
    Quake::virtuelle_zeit();
    let mut q = Quake::starten(
        Pak::Speicher(Box::leak(pak.into_boxed_slice())),
        pfad.to_str().unwrap(),
        ordner.to_str().unwrap(),
    );
    let mut schritt = |n: u32| {
        for _ in 0..n {
            assert!(matches!(q.update(&Input::default(), 0.05), Wechsel::Bleiben), "Quake will beenden");
        }
    };
    schritt(5);
    // SAFETY: wie oben.
    unsafe { Cbuf_AddText(c"map e1m1\n".as_ptr()) };
    schritt(40);
    assert_eq!(karte(), "e1m1", "im Spiel");

    // Menü → Einzelspieler → „New Game“: Rückfrage als Menüzustand
    taste(K_ESCAPE);
    // SAFETY: wie oben.
    unsafe { M_Menu_SinglePlayer_f() };
    assert_eq!(zustand(), (M_SINGLEPLAYER, KEY_MENU));
    taste(K_ENTER);
    assert_eq!(zustand(), (M_NEUESSPIEL, KEY_MENU), "Rückfrage offen");
    schritt(5);
    // Zurück = nein: wieder im Einzelspieler-Menü, Level bleibt
    taste(K_ESCAPE);
    assert_eq!(zustand(), (M_SINGLEPLAYER, KEY_MENU), "nein");
    schritt(5);
    assert_eq!(karte(), "e1m1");
    // OK = ja: neues Spiel ab „start“
    taste(K_ENTER);
    assert_eq!(zustand().0, M_NEUESSPIEL);
    taste(K_ENTER);
    assert_eq!(zustand(), (M_NONE, KEY_GAME), "ja");
    schritt(40);
    assert_eq!(karte(), "start", "neues Spiel geladen");
}
