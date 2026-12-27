//! Paare per Touch (PC): Karte 0 und nacheinander andere Karten antippen,
//! falsche Paare drehen sich von selbst wieder um, bis das erste Paar
//! gefunden ist; Bildschirmfoto mit offenen Karten, Neues Spiel.
//!
//! Die Zeit stellt der Test weiter ([`handuhr`]): Eine offene Karte wartet
//! 0,9 s, eine Rückfrage 3 s, und ein voller Rechner braucht für zwei Tipps
//! auch einmal länger.

use desktop::gesten::Gesten;
use desktop::paare::{FX, FY, K_NEU, KARTEN, karte_mitte, zuletzt};
use kern::{KernAlloc, handuhr, sys};
use std::path::Path;
use std::time::Duration;

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn weiter(ms: u64) {
    handuhr::weiter(Duration::from_millis(ms));
}

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    for _ in 0..1000 {
        if f() {
            return;
        }
        weiter(10);
    }
    panic!("Zeitüberschreitung: {was}; zuletzt {:?}", zuletzt());
}

const AX: i32 = FX + 5;
const AY: i32 = FY + 48;

fn tippen(g: &mut Gesten, t: &mut u64, (x, y): (i32, i32)) {
    for d in [0, 50] {
        g.schritt(*t + d, [Some((AX + x, AY + y)), None]);
        weiter(5);
    }
    *t += 100;
    g.schritt(*t, [None, None]);
    weiter(60);
    *t += 100;
    g.schritt(*t, [None, None]);
    *t += 600;
    weiter(120);
}

fn zahl(wort: &str) -> u32 {
    zuletzt().split(", ").find_map(|t| t.strip_prefix(wort)).and_then(|n| n.trim().parse().ok()).unwrap_or(u32::MAX)
}

#[test]
fn paare_tippen_bis_zum_ersten_paar() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_paare_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nlanguage=de\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    handuhr::anhalten();
    kern::starte_name("@start").unwrap();
    (0..25).for_each(|_| weiter(100));
    kern::starte_name("paare").unwrap();
    bis(|| zuletzt().contains("Bereit"), "Spiel offen");
    let mut g = Gesten::default();
    let mut t = 1000u64;
    let mut gefunden = false;
    for k in 1..KARTEN {
        tippen(&mut g, &mut t, karte_mitte(0));
        bis(|| zahl("offen ") == 1, "Karte 0 offen");
        tippen(&mut g, &mut t, karte_mitte(k));
        bis(|| zahl("Zuege ") == k as u32, "Zug gezählt");
        if zahl("Paare ") == 1 {
            gefunden = true;
            break;
        }
        // falsches Paar dreht sich nach 0,9 s selbst um
        bis(|| zahl("offen ") == 0, "zugedeckt");
    }
    assert!(gefunden, "Partner von Karte 0 nicht gefunden: {}", zuletzt());
    // zwei weitere Karten offen lassen (fürs Bild)
    for k in [1, 2] {
        tippen(&mut g, &mut t, karte_mitte(k));
    }
    weiter(200);
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join("paare.png"), &spatz::image::encode_png(w, h, &px));
    let (x, y) = desktop::ui::knopf_mitte("paare", K_NEU).unwrap();
    // mitten in der Partie erst beim zweiten Tipp
    tippen(&mut g, &mut t, (x - AX, y - AY));
    assert!(zuletzt().contains("Laeuft"), "fragt erst: {}", zuletzt());
    // (gleich nochmals wäre ein Doppeltipp und keine Antwort)
    weiter(300);
    tippen(&mut g, &mut t, (x - AX, y - AY));
    bis(|| zuletzt().contains("Bereit") && zahl("Zuege ") == 0, "neues Spiel");
    eprintln!("Paare: {}", zuletzt());

    // Z134: mit Animationen drehen sich die Karten um; zwei schnelle Tipps
    // (der zweite, während die erste sich noch dreht) zählen beide
    kern::fenster::BEWEGUNG.store(true, std::sync::atomic::Ordering::Relaxed);
    let mut bilder: Vec<Vec<u32>> = Vec::new();
    let mut zusehen = |ms: u64| {
        for _ in 0..ms / 5 {
            weiter(5);
            let px = sys::foto().2;
            if bilder.last() != Some(&px) {
                bilder.push(px);
            }
        }
    };
    let schnell = |g: &mut Gesten, t: &mut u64, k: usize| {
        let (x, y) = karte_mitte(k);
        g.schritt(*t, [Some((AX + x, AY + y)), None]);
        g.schritt(*t + 40, [None, None]);
        g.schritt(*t + 130, [None, None]);
        *t += 200;
    };
    for k in [7, 8] {
        schnell(&mut g, &mut t, k);
        zusehen(90);
    }
    for _ in 0..100 {
        if zahl("Zuege ") == 1 {
            break;
        }
        zusehen(10);
    }
    assert_eq!(zahl("Zuege "), 1, "beide Tipps zählen: {}", zuletzt());
    let ruhig = sys::foto().2;
    zusehen(100);
    if std::env::var("BILDER").is_ok() {
        for (i, px) in bilder.iter().enumerate().take(60) {
            desktop::bild_schreiben(&Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("paare_{i:02}.png")), &spatz::image::encode_png(640, 360, px));
        }
    }
    assert!(bilder.len() > 8, "{} Zwischenbilder", bilder.len());
    // offen sieht die Karte aus wie ohne Bewegung
    kern::fenster::BEWEGUNG.store(false, std::sync::atomic::Ordering::Relaxed);
    let karten = |px: &[u32]| -> Vec<u32> {
        let ((x0, y0), (x1, y1)) = (karte_mitte(7), karte_mitte(8));
        (AY + y0 - 27..AY + y1 + 27).flat_map(|y| (AX + x0 - 33..AX + x1 + 33).map(move |x| (y * 640 + x) as usize)).map(|i| px[i]).collect()
    };
    kern::kern_abschnitt(|| kern::fenster::mit_welt(kern::fenster::Welt::alle_neu_zeichnen));
    weiter(300);
    assert_eq!(zahl("offen "), 2 - 2 * zahl("Paare "), "noch offen");
    assert!(karten(&ruhig) == karten(&sys::foto().2), "umgedreht wie frisch gezeichnet");
    // Auch wenn beide kommen, bevor das Spiel wieder nachsieht
    weiter(2000);
    for k in [9, 10] {
        schnell(&mut g, &mut t, k);
    }
    bis(|| zahl("Zuege ") == 2, "beide Tipps zählen, auf einmal");
}
