//! Solitär per Touch (PC): am Schluss räumt das Spiel selbst ab; ein Tipp
//! auf „Zurück“ nimmt eine Karte zurück, und das Abräumen ruht (legt sie
//! nicht gleich wieder hin). Ein eigener Zug (oberste Karte einer Spalte
//! zweimal antippen) setzt es fort bis zum Sieg; „Neues Spiel“ im Ergebnis
//! teilt neu aus.

use desktop::gesten::Gesten;
use desktop::solitaer::{FAST_GELOEST, FX, FY, K_NOCHMAL, K_ZURUECK, Spiel, spalte_karte, zuletzt};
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

/// Mitte eines Knopfs im Arbeitsbereich.
fn knopf(id: u32) -> (i32, i32) {
    let (x, y) = desktop::ui::knopf_holen("solitaer", id).unwrap_or_else(|| panic!("Knopf {id}; zuletzt {:?}", zuletzt()));
    (x - AX, y - AY)
}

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
    let wurzel = std::env::temp_dir().join(format!("esp32os_solitaer_abraeumen_test_{}", std::process::id()));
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
    tippen(&mut g, &mut t, knopf(K_ZURUECK));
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
    std::thread::sleep(Duration::from_millis(300));
    let (kx, ky) = desktop::ui::knopf_holen("solitaer", K_ZURUECK).unwrap();
    let zurueck = || {
        let (b, _, px) = kern::sys::foto();
        (ky - 16..ky + 16).flat_map(|y| px[y as usize * b + kx as usize - 20..][..40].to_vec()).collect::<Vec<_>>()
    };
    let nach_sieg = zurueck();
    // Ergebnis mit „Neues Spiel“: teilt neu aus, der Knopf ist wieder weg
    tippen(&mut g, &mut t, knopf(K_NOCHMAL));
    bis(|| zuletzt().starts_with("Bereit") && abgelegt() == 0, "neues Spiel");
    std::thread::sleep(Duration::from_millis(200));
    assert!(desktop::ui::knopf_mitte("solitaer", K_NOCHMAL).is_none(), "Ergebnis weg");
    // „Zurück“ war nach dem Sieg so blass wie jetzt, wo noch nichts gezogen ist
    assert!(nach_sieg == zurueck(), "Zurück nach dem Sieg");

    // Z135: mit Animationen fliegen die Karten beim Abräumen; es dauert nicht
    // länger und endet genauso
    for p in kern::liste().iter().filter(|p| p.name == "solitaer").map(|p| p.pid).collect::<Vec<_>>() {
        kern::zwangsbeenden(p, 2000);
    }
    let mut dauer = Vec::new();
    for an in [false, true] {
        kern::fenster::BEWEGUNG.store(an, Ordering::Relaxed);
        FAST_GELOEST.store(true, Ordering::Relaxed);
        kern::starte_name("solitaer").unwrap();
        bis(|| (1..40).contains(&abgelegt()), "räumt selbst ab");
        let (t0, n0) = (Instant::now(), abgelegt());
        bis(|| zuletzt().starts_with("Gewonnen") && abgelegt() == 52, "abgeräumt");
        dauer.push(t0.elapsed().as_millis() as usize / (52 - n0));
        for p in kern::liste().iter().filter(|p| p.name == "solitaer").map(|p| p.pid).collect::<Vec<_>>() {
            kern::zwangsbeenden(p, 2000);
        }
    }
    kern::fenster::BEWEGUNG.store(false, Ordering::Relaxed);
    eprintln!("ms je Karte ohne/mit Bewegung: {dauer:?}");
    assert!(dauer[1] < dauer[0] * 2, "Abräumen bleibt flott: {dauer:?}");
}
