//! Paare per Finger gewinnen (feste Saat): jedes Paar nacheinander
//! aufdecken; am Ende „Gewonnen“ mit 12 Zügen, der Bestwert steht in den
//! Einstellungen; „Nochmal“ auf der Karte beginnt ein neues Spiel.

use desktop::paare::{FX, FY, K_NEU, KARTEN, SAAT, Spiel, karte_mitte, zuletzt};
use desktop::gesten::Gesten;
use kern::KernAlloc;
use std::sync::atomic::Ordering;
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

fn tippen(g: &mut Gesten, t: &mut u64, (x, y): (i32, i32)) {
    for d in [0, 50] {
        g.schritt(*t + d, [Some((AX + x, AY + y)), None]);
        std::thread::sleep(Duration::from_millis(5));
    }
    *t += 100;
    g.schritt(*t, [None, None]);
    std::thread::sleep(Duration::from_millis(60));
    *t += 100;
    g.schritt(*t, [None, None]);
    *t += 600;
    std::thread::sleep(Duration::from_millis(80));
}

fn zahl(wort: &str) -> u32 {
    zuletzt().split(", ").find_map(|t| t.strip_prefix(wort)).and_then(|n| n.trim().parse().ok()).unwrap_or(u32::MAX)
}

/// Alle Knöpfe mit der Kennung `id` (Bildschirm-Mitte), zuletzt der auf der
/// Karte über dem Spielfeld.
fn knoepfe(programm: &str, id: u32) -> Vec<(i32, i32)> {
    let pids: Vec<u32> = kern::liste().iter().filter(|p| p.name == programm && !p.endet).map(|p| p.pid).collect();
    kern::kern_abschnitt(|| {
        kern::fenster::mit_welt(|w| {
            let f = w.slots.iter().flatten().filter(|s| pids.contains(&s.pid)).find_map(|s| s.fenster.as_ref());
            f.map_or(Vec::new(), |f| f.knoepfe.iter().filter(|k| !k.system && k.id == id).map(|k| (f.x + k.x + k.w / 2, f.y + k.y + k.h / 2)).collect())
        })
    })
}

fn starten(name: &str, wurzel: &std::path::Path) {
    let _ = std::fs::remove_dir_all(wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nlanguage=de\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", wurzel);
    kern::datei::einhaengen("/rd/1", wurzel);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    kern::starte_name(name).unwrap();
}

#[test]
fn paare_per_finger_gewinnen() {
    let saat = 11;
    let s = Spiel::neu(saat);
    SAAT.store(saat, Ordering::Relaxed);
    let wurzel = std::env::temp_dir().join(format!("esp32os_paare_gewinnen_{}", std::process::id()));
    starten("paare", &wurzel);
    bis(|| zuletzt().contains("Bereit"), "Spiel offen");
    let mut g = Gesten::default();
    let mut t = 1000u64;
    let mut erledigt = [false; KARTEN];
    let mut paare = 0;
    for a in 0..KARTEN {
        if erledigt[a] {
            continue;
        }
        let b = (a + 1..KARTEN).find(|&b| s.karte[b] == s.karte[a]).unwrap();
        (erledigt[a], erledigt[b]) = (true, true);
        tippen(&mut g, &mut t, karte_mitte(a));
        tippen(&mut g, &mut t, karte_mitte(b));
        paare += 1;
        bis(|| zahl("Paare ") == paare && zahl("Zuege ") == paare, "Paar gefunden");
    }
    bis(|| zuletzt().ends_with("Gewonnen"), "gewonnen");
    let ini = || desktop::konfig::nachsehen(&wurzel.join("settings/esp32os.ini")).unwrap_or_default();
    bis(|| ini().contains("best_pairs=12"), "Bestwert gespeichert");
    bis(|| knoepfe("paare", K_NEU).len() == 2, "„Nochmal“ auf der Karte");
    std::thread::sleep(Duration::from_millis(300));
    let (w, h, px) = kern::sys::foto();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join("paare_gewonnen.png"), &spatz::image::encode_png(w, h, &px));
    eprintln!("Paare: {}", zuletzt());
    let (x, y) = knoepfe("paare", K_NEU)[1];
    tippen(&mut g, &mut t, (x - AX, y - AY));
    bis(|| zuletzt().contains("Bereit") && zahl("Zuege ") == 0, "neues Spiel");
    assert_eq!(knoepfe("paare", K_NEU).len(), 1, "Karte weg");
}
