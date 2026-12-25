//! Z109-Nachweis (PC): „Bilder“ ohne Datei zeigt die Galerie – Vorschaubilder
//! kommen, Rollen lädt weitere, ein Tipp öffnet das Bild, der Knopf mit den
//! Kacheln führt an dieselbe Stelle zurück, eine kaputte Datei stört nicht,
//! und beim Schliessen endet auch der ladende Faden.

use desktop::bildbetrachter::{K_GALERIE, K_WEITER, stand};
use desktop::galerie::K_BILD;
use kern::{KernAlloc, sys};
use std::path::Path;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(20), "Zeitüberschreitung: {was}; zeigt: {}", stand());
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn titel() -> String {
    sys::fenster_liste().into_iter().map(|f| f.titel).find(|t| t == "Pictures" || t.starts_with("Image Viewer")).unwrap_or_default()
}

fn foto(name: &str) -> (usize, Vec<u32>) {
    std::thread::sleep(Duration::from_millis(400));
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join(format!("{name}.png")), &spatz::image::encode_png(w, h, &px));
    (w, px)
}

fn tippen((x, y): (i32, i32)) {
    sys::eingabe::maus(x, y, 1);
    std::thread::sleep(Duration::from_millis(60));
    sys::eingabe::maus(x, y, 0);
    std::thread::sleep(Duration::from_millis(80));
}

/// Um `px` nach unten rollen, in Schritten wie unter dem Finger.
fn rollen(px: i32) {
    sys::eingabe::maus(300, 200, 0);
    for i in 0..10 {
        sys::eingabe::scroll_px(0, px * (i + 1) / 10 - px * i / 10, i == 0);
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn knopf(id: u32) -> Option<(i32, i32)> {
    desktop::ui::knopf_holen("bildbetrachter", id)
}

/// Farbe in der Mitte von Bild `i` (falls zu sehen).
fn mitte(i: u32) -> Option<u32> {
    let (x, y) = knopf(K_BILD + i)?;
    let (w, _, px) = sys::foto();
    Some(px[y as usize * w + x as usize] & 0xFF_FFFF)
}

fn nah(a: u32, b: u32) -> bool {
    (0..3).all(|i| (a >> (8 * i) & 255).abs_diff(b >> (8 * i) & 255) < 24)
}

/// Farbe von Bild `i`: kräftig und für jedes anders.
fn farbe(i: u32) -> u32 {
    let k = |n: u32| 40 + (i * n % 5) * 45;
    k(1) << 16 | k(2) << 8 | k(3)
}

#[test]
fn galerie_per_touch() {
    let sd = std::env::temp_dir().join(format!("esp32os_galerie_{}", std::process::id()));
    let fotos = sd.join("Fotos/Sommer");
    std::fs::create_dir_all(&fotos).unwrap();
    std::fs::create_dir_all(sd.join("Zeichnungen")).unwrap();
    for i in 0..60u32 {
        // gleiches Datum: nach Namen, das letzte zuerst
        std::fs::write(fotos.join(format!("bild{:02}.png", 59 - i)), spatz::image::encode_png(320, 200, &vec![0xFF00_0000 | farbe(i); 320 * 200])).unwrap();
    }
    std::fs::write(sd.join("Fotos/aaa.jpg"), b"\xff\xd8\xff\xe0kaputt").unwrap();
    std::fs::write(sd.join("Zeichnungen/eins.png"), spatz::image::encode_png(640, 360, &vec![0xFF12_3456; 640 * 360])).unwrap();

    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sd0/1", &sd);
    kern::starte_name("@taskbar").unwrap();
    let pid = kern::datei::starten("/sys/bildbetrachter", "") as u32;
    assert!(pid > 0);
    bis(|| titel() == "Pictures", "Galerie offen");
    bis(|| (0..8).all(|i| mitte(i).is_some_and(|c| nah(c, farbe(i)))), "erste Vorschaubilder");
    foto("z109_galerie");

    // rollen: andere Bilder, auch die werden geladen
    let vorher = knopf(K_BILD + 8).expect("dritte Reihe angeschnitten").1;
    rollen(212);
    bis(|| knopf(K_BILD + 8).is_some_and(|k| k.1 < vorher - 100), "gerollt");
    bis(|| (8..16).all(|i| mitte(i).is_some_and(|c| nah(c, farbe(i)))), "Vorschau nach dem Rollen");
    let stelle = knopf(K_BILD + 13).unwrap();

    // öffnen, blättern, zurück an dieselbe Stelle
    tippen(stelle);
    bis(|| stand().contains("14/62") && titel().contains("bild46.png"), "Bild 14 offen");
    foto("z109_bild");
    tippen(knopf(K_WEITER).unwrap());
    bis(|| titel().contains("bild45.png"), "nächstes in der Reihenfolge der Galerie");
    tippen(knopf(K_GALERIE).expect("Knopf zur Galerie"));
    bis(|| titel() == "Pictures", "zurück");
    assert_eq!(knopf(K_BILD + 13), Some(stelle), "gleiche Stelle");
    bis(|| (8..16).all(|i| mitte(i).is_some_and(|c| nah(c, farbe(i)))), "Vorschau noch da");

    // ganz nach unten: kaputte Datei zeigt ein Zeichen, Zeichnungen folgen
    for _ in 0..12 {
        rollen(200);
        std::thread::sleep(Duration::from_millis(120));
    }
    bis(|| mitte(61).is_some_and(|c| nah(c, 0x12_3456)), "Zeichnung am Ende");
    assert!(knopf(K_BILD + 60).is_some(), "kaputte Datei steht in der Galerie");
    assert!(desktop::ui::knopf_mitte("bildbetrachter", 2).is_none(), "„Datei öffnen“ ist aus dem Bild gerollt");
    foto("z109_ende");
    // kaputtes Bild öffnen: Meldung statt Absturz, zurück geht
    tippen(knopf(K_BILD + 60).unwrap());
    bis(|| titel().contains("aaa.jpg"), "kaputtes Bild offen");
    tippen(knopf(K_GALERIE).unwrap());
    bis(|| titel() == "Pictures", "zurück vom kaputten Bild");

    // schliessen, gleich nach dem Rollen: Programm samt Faden weg
    // (Prüfung 23.12.: die Knöpfe der Titelleiste waren danach tot)
    rollen(-300);
    bis(|| desktop::ui::knopf_mitte("bildbetrachter", K_BILD + 61).is_none(), "zurückgerollt");
    tippen((608, 24));
    bis(|| !kern::liste().iter().any(|p| p.pid == pid), "Programm beendet");

    // ohne Bilder: Hinweis und Knopf „Datei öffnen“
    std::fs::remove_dir_all(sd.join("Fotos")).unwrap();
    std::fs::remove_dir_all(sd.join("Zeichnungen")).unwrap();
    assert!(kern::datei::starten("/sys/bildbetrachter", "") > 0);
    bis(|| titel() == "Pictures", "leere Galerie");
    bis(|| knopf(2).is_some_and(|k| k.1 > 150), "Knopf in der Mitte");
    foto("z109_leer");
    let _ = std::fs::remove_dir_all(&sd);
}
