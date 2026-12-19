//! Solitär per Touch (PC): am Schluss räumt das Spiel selbst ab; ein Tipp
//! auf „Zurück“ nimmt eine Karte zurück, und das Abräumen ruht (legt sie
//! nicht gleich wieder hin). Ein eigener Zug (oberste Karte einer Spalte
//! zweimal antippen) setzt es fort bis zum Sieg.

use desktop::gesten::Gesten;
use desktop::solitaer::{FAST_GELOEST, FX, FY, Spiel, spalte_karte, zurueck_mitte, zuletzt};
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
    std::thread::sleep(Duration::from_millis(120));
}

/// Abgelegte Karten je Farbe aus dem Stand („Zi a/b/c/d“).
fn ziele() -> Option<[usize; 4]> {
    let z: Vec<usize> = zuletzt().split(", ").find_map(|t| t.strip_prefix("Zi "))?.split('/').filter_map(|n| n.parse().ok()).collect();
    z.try_into().ok()
}

fn abgelegt() -> usize {
    ziele().map_or(usize::MAX, |z| z.iter().sum())
}

#[test]
fn zurueck_haelt_das_abraeumen_an() {
    let wurzel = std::env::temp_dir().join("esp32os_solitaer_abraeumen_test");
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
    FAST_GELOEST.store(true, Ordering::Relaxed);
    kern::starte_name("solitaer").unwrap();
    let mut g = Gesten::default();
    let mut t = 1000u64;

    // es räumt selbst ab; dann „Zurück“
    bis(|| (3..40).contains(&abgelegt()), "räumt selbst ab");
    tippen(&mut g, &mut t, zurueck_mitte());
    std::thread::sleep(Duration::from_millis(300));
    let stand = abgelegt();
    assert!(stand < 52, "{}", zuletzt());
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(abgelegt(), stand, "nach Zurück ruht das Abräumen: {}", zuletzt());
    assert!(zuletzt().starts_with("Laeuft"), "{}", zuletzt());

    // oberste Karte der ersten nicht leeren Spalte zweimal antippen: eigener
    // Zug, danach räumt es bis zum Sieg ab
    let z = ziele().expect("Zielstapel");
    let mut modell = Spiel::fast_geloest();
    for (f, n) in z.iter().enumerate() {
        let l = modell.st.spalten[f].len() - n;
        modell.st.spalten[f].truncate(l);
    }
    let c = (0..4).find(|&c| !modell.st.spalten[c].is_empty()).expect("Spalte");
    let wo = spalte_karte(&modell, c, modell.st.spalten[c].len() - 1);
    tippen(&mut g, &mut t, wo);
    tippen(&mut g, &mut t, wo);
    bis(|| zuletzt().starts_with("Gewonnen") && abgelegt() == 52, "bis zum Sieg abgeräumt");
    eprintln!("Solitär: nach Zurück {stand} abgelegt, dann {}", zuletzt());
}
