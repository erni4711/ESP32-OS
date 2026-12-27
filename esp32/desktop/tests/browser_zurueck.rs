//! Z100: Im Browser vom linken Rand hereinwischen geht eine Seite zurück –
//! über den Knopf „Zurück“ der Werkzeugleiste; ohne Verlauf geschieht nichts.
#![cfg(target_pointer_width = "32")]
use desktop::gesten::Gesten;
use kern::{KernAlloc, sys};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// Farbe in der Mitte der Seite.
fn farbe() -> u32 {
    let (w, _, px) = sys::foto();
    let c = px[(230 * w + 450) as usize];
    // (RGB565: die unteren Bits fehlen)
    c & 0xF8_FCF8
}

fn bis(sek: u64, mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        if t.elapsed() >= Duration::from_secs(sek) && let Ok(d) = std::env::var("Z100_BILD") {
            let (w, h, px) = sys::foto();
            desktop::bild_schreiben(std::path::Path::new(&d), &spatz::image::encode_png(w, h, &px));
        }
        assert!(t.elapsed() < Duration::from_secs(sek), "Zeitüberschreitung: {was}, Farbe {:06X}", farbe());
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// NetSurf liest seine Dateien (Stilvorlagen) nach Umgebungsvariablen, und die
/// C-Laufzeit kennt nur die vom Programmstart: Der Test startet sich damit
/// selbst noch einmal. true = das ist geschehen.
fn mit_ressourcen() -> bool {
    if std::env::var_os("NETSURF_RES1").is_some() {
        return false;
    }
    let q = std::env::var("NETSURF_QUELLEN").unwrap_or_else(|_| r"C:\ns\3.11".into());
    // ohne Laufwerk: „:“ trennt die Einträge
    let ohne_lw = |p: String| p.replace('\\', "/").split_once(':').map_or(p.clone(), |(_, rest)| rest.to_string());
    let aus = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--nocapture", "--test-threads=1"])
        .env("NETSURF_RES1", ohne_lw(format!("{q}/erzeugt/res")))
        .env("NETSURF_RES2", ohne_lw(format!("{q}/netsurf/frontends/framebuffer/res")))
        .env("NETSURF_RES3", ohne_lw(format!("{}/../netsurf/res", env!("CARGO_MANIFEST_DIR"))))
        .status()
        .unwrap();
    assert!(aus.success(), "im zweiten Start gescheitert (siehe oben)");
    true
}

#[test]
fn vom_rand_eine_seite_zurueck() {
    if mit_ressourcen() {
        return;
    }
    let wurzel = std::env::temp_dir().join(format!("esp32os_z100_browser_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2000));
    let mut g = Gesten::default();
    let mut t = 5000u64;
    let mut finger = |von: (i32, i32), nach: (i32, i32)| {
        for i in 0..=6 {
            g.schritt(t, [Some((von.0 + (nach.0 - von.0) * i / 6, von.1 + (nach.1 - von.1) * i / 6)), None]);
            t += 16;
            std::thread::sleep(Duration::from_millis(10));
        }
        for _ in 0..10 {
            g.schritt(t, [None, None]);
            t += 60;
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    let (blau, rot) = (0x00_00F8, 0xF8_0000);
    // Seiten in der Adresse selbst: am PC gibt es im Test kein Netz
    let seite_b = "data:text/html,<body%2520style='background:%2523ff0000'>";
    let seite_a = format!("data:text/html,<body%20style='margin:0;background:%230000ff'><a%20style='display:block;width:300px;height:120px'%20href=%22{seite_b}%22>x</a>");
    let r = kern::datei::starten("/sys/browser", &seite_a);
    assert!(r >= 0, "Browser startet: {r}");
    bis(30, || farbe() == blau, "Seite A");
    // noch kein Verlauf: nichts
    finger((3, 220), (120, 224));
    std::thread::sleep(Duration::from_millis(800));
    assert_eq!(farbe(), blau, "ohne Verlauf bleibt die Seite");
    // Link antippen, dann zurückwischen
    finger((100, 140), (100, 140));
    bis(20, || farbe() == rot, "Seite B");
    std::thread::sleep(Duration::from_millis(500));
    finger((3, 220), (120, 224));
    bis(20, || farbe() == blau, "wieder Seite A");
    assert!(kern::neue_abstuerze().is_empty());
}
