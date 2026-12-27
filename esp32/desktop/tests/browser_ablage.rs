//! localStorage: Fällt beim Speichern zwischen Löschen und Umbenennen der
//! Strom aus, liegt die Ablage einer Seite nur noch in „….json.neu“. Beim
//! nächsten Besuch ist sie wieder da. Nur 32 Bit wie das Board:
//!
//! ```text
//! cargo test --profile sim -p desktop --target i686-pc-windows-msvc --test browser_ablage
//! ```
#![cfg(target_pointer_width = "32")]

use netsurf::{c_umgebung, js_konsole, lauf_mit};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Hier liegen die Ablagen der Seiten.
static ORDNER: Mutex<Option<PathBuf>> = Mutex::new(None);
/// Rückgabe des Browsers und was die Seiten nach console.log schrieben.
static ERGEBNIS: Mutex<Option<(i32, String)>> = Mutex::new(None);

unsafe extern "C" {
    fn ns_programm_daten_start() -> usize;
}

fn dateien() -> Vec<PathBuf> {
    let ordner = ORDNER.lock().unwrap().clone().unwrap();
    std::fs::read_dir(ordner).map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default()
}

fn seite(pfad: &str) -> &'static str {
    match pfad {
        "/a" => "<body><script>localStorage.setItem('k', '1'); setTimeout(() => { location.href = '/b'; }, 300);</script></body>",
        "/b" => {
            // Der Strom fiel aus, als die alte Datei schon gelöscht war
            if let [d] = dateien().as_slice() {
                std::fs::rename(d, d.with_extension("json.neu")).unwrap();
            }
            "<body><script>console.log('k', localStorage.getItem('k')); localStorage.setItem('n', '2');</script></body>"
        }
        _ => "",
    }
}

fn server() -> u16 {
    let s = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = s.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut s in s.incoming().flatten() {
            let (mut kopf, mut b) = (Vec::new(), [0u8; 1]);
            while !kopf.ends_with(b"\r\n\r\n") && s.read(&mut b).is_ok_and(|n| n == 1) {
                kopf.push(b[0]);
            }
            let inhalt = seite(String::from_utf8_lossy(&kopf).split_whitespace().nth(1).unwrap_or("/"));
            let _ = write!(s, "HTTP/1.0 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\r\n{inhalt}", inhalt.len());
        }
    });
    port
}

/// NetSurf als Programm von ESP32-OS, wie am Board.
fn programm() {
    // SAFETY: das einzige laufende NetSurf-Programm.
    unsafe { ns_programm_daten_start() };
    js_konsole(true);
    let r = lauf_mit(&format!("http://127.0.0.1:{}/a", server()), 480, 320, 2000, true).map_or(-1, |l| l.0);
    *ERGEBNIS.lock().unwrap() = Some((r, js_konsole(true)));
}

#[test]
fn ablage_uebersteht_einen_stromausfall() {
    // (ohne Laufwerk: „:“ trennt die Einträge)
    let ohne_lw = |p: &str| p.replace('\\', "/").split_once(':').map_or(p.to_string(), |(_, rest)| rest.to_string());
    let q = std::env::var("NETSURF_QUELLEN").unwrap_or_else(|_| r"C:\ns\3.11".into());
    let ordner = std::env::temp_dir().join(format!("esp32os_ablage_{}", std::process::id()));
    std::fs::create_dir_all(&ordner).unwrap();
    for (name, wert) in [
        ("NETSURF_RES1", ohne_lw(&format!("{q}/erzeugt/res"))),
        ("NETSURF_RES2", ohne_lw(&format!("{q}/netsurf/frontends/framebuffer/res"))),
        ("NETSURF_RES3", ohne_lw(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../netsurf/res").to_string_lossy())),
        ("NS_DATEN_ORDNER", ordner.to_string_lossy().replace('\\', "/")),
    ] {
        assert!(c_umgebung(name, &wert));
    }
    *ORDNER.lock().unwrap() = Some(ordner.join("speicher"));
    static EINTRAG: kern::ProgrammEintrag = kern::ProgrammEintrag { name: "netsurf_test", heap_kb: 128 * 1024, bild_kb: 0, stapel_kb: 2048, start: programm };
    kern::init(&kern::PC, desktop::PROGRAMME);
    let pid = kern::starte(&EINTRAG).expect("Programm startet");
    let t = Instant::now();
    while kern::ende_von(pid).is_none() {
        kern::aufraeumen();
        assert!(t.elapsed() < Duration::from_secs(60), "Programm endet nicht");
        std::thread::sleep(Duration::from_millis(5));
    }
    let (r, konsole) = ERGEBNIS.lock().unwrap().take().expect("Ergebnis");
    assert_eq!(r, 0, "Browser endet normal");
    assert!(konsole.contains("log: k 1\n"), "gespeicherter Wert: {konsole:?}");
    let [d] = &dateien()[..] else { panic!("eine Datei, keine .neu: {:?}", dateien()) };
    let inhalt = std::fs::read_to_string(d).unwrap();
    assert!(d.extension().is_some_and(|e| e == "json") && inhalt.ends_with(r#"[["k","1"],["n","2"]]"#), "{d:?}: {inhalt:?}");
    let _ = std::fs::remove_dir_all(&ordner);
}
