//! A2-Nachweis (PC): Rechner per Touch – „12 × 3,5 =“ ergibt 42.

use desktop::gesten::Gesten;
use desktop::rechner::{anzeige_lage, anzeige_zuletzt, fensterlage, tastenmitte};
use kern::{KernAlloc, sys};
use std::path::Path;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(10), "Zeitüberschreitung: {was}; Anzeige {:?}", anzeige_zuletzt());
        std::thread::sleep(Duration::from_millis(10));
    }
}

struct Finger {
    g: Gesten,
    t: u64,
}

impl Finger {
    fn tippen(&mut self, x: i32, y: i32) {
        let mut d = 0;
        while d <= 80 {
            self.g.schritt(self.t + d, [Some((x, y)), None]);
            d += 50;
            std::thread::sleep(Duration::from_millis(5));
        }
        self.t += 130;
        self.g.schritt(self.t, [None, None]);
        std::thread::sleep(Duration::from_millis(60));
        self.t += 100;
        self.g.schritt(self.t, [None, None]);
        self.t += 600;
        std::thread::sleep(Duration::from_millis(120));
    }
}

/// Mitte der Taste `c` auf dem Bildschirm (Rand 5, Kopf 48).
fn taste(c: char) -> (i32, i32) {
    let ((fx, fy, ..), (x, y)) = (fensterlage(), tastenmitte(c).unwrap());
    (fx + 5 + x, fy + 48 + y)
}

#[test]
fn rechner_12_mal_3_5() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_a2_test_{}", std::process::id()));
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
    std::thread::sleep(Duration::from_millis(2500));
    kern::starte_name("rechner").unwrap();
    bis(|| anzeige_zuletzt() == "0", "Rechner offen");
    let mut f = Finger { g: Gesten::default(), t: 1000 };
    for c in "12*3,5=".chars() {
        let (x, y) = taste(c);
        f.tippen(x, y);
    }
    bis(|| anzeige_zuletzt() == "42", "12 × 3,5 = 42");
    std::thread::sleep(Duration::from_millis(300));
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join("a2_rechner.png"), &spatz::image::encode_png(w, h, &px));

    // Randfälle aus dem Review (19.12.): Rundungsrest, ± nach einer
    // Rechenart, führende Null nach ±, Ziffer nach %
    for (tasten, soll) in [("C0,3-0,1-0,2=", "0"), ("C5+n3=", "2"), ("C0n5", "-5"), ("C200+10%5=", "205"), ("C5/0=+", "Error"), ("7", "7"), ("*6=", "42")] {
        for c in tasten.chars() {
            let (x, y) = taste(c);
            f.tippen(x, y);
        }
        bis(|| anzeige_zuletzt() == soll, tasten);
    }

    // Englisch: Punkt als Dezimalzeichen
    for c in "C0,1+0,25=".chars() {
        let (x, y) = taste(c);
        f.tippen(x, y);
    }
    bis(|| anzeige_zuletzt() == "0.35", "0.1 + 0.25 = 0.35");
    for c in "C205".chars() {
        let (x, y) = taste(c);
        f.tippen(x, y);
    }

    // derselbe Rand wie bei den anderen Fenstern, Tasten hoch genug
    let (_, y, _, h) = fensterlage();
    assert_eq!((y, 360 - desktop::shell::LEISTE_H - y - h), (4, 2), "Rand oben und unten");
    assert!(tastenmitte('7').unwrap().1 - tastenmitte('C').unwrap().1 >= 42, "Tastenreihe");

    // Z44: Tipp auf die Anzeige kopiert die Zahl in die Zwischenablage
    let ((fx, fy, ..), (x, y, w, h)) = (fensterlage(), anzeige_lage());
    f.tippen(fx + 5 + x + w / 2, fy + 48 + y + h / 2);
    bis(|| sys::ablage_text().as_deref() == Some("205"), "Anzeige kopiert");
    std::thread::sleep(Duration::from_millis(200));
    let (w, h, px) = sys::foto();
    desktop::bild_schreiben(&dir.join("z44_rechner_kopiert.png"), &spatz::image::encode_png(w, h, &px));
}
