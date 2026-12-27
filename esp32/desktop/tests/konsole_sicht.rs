//! Z170: Die Eingabezeile der Konsole bleibt über der Bildschirmtastatur,
//! auch nach langer Ausgabe; ohne Tastatur steht wieder alles da.
#![cfg(target_pointer_width = "32")]
use desktop::gesten::Gesten;
use desktop::tastatur::{oben, sondertaste, tastenmitte};
use kern::{KernAlloc, sys};
use std::path::Path;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn warten(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

fn tippe(g: &mut Gesten, t: &mut u64, text: &str) {
    for c in text.chars() {
        let (x, y) = if c == '\n' { sondertaste("enter", 640) } else { tastenmitte(c, 640).map(|(_, x, y)| (x, y)).unwrap() };
        g.schritt(*t, [Some((x, oben() + y)), None]);
        for i in 0..8 {
            g.schritt(*t + 100 + 20 * i, [None, None]);
            warten(10);
        }
        *t += 500;
        warten(if c == '\n' { 700 } else { 50 });
    }
}

/// Schneller Wisch in der Konsole von `von` nach `bis`, mit Ausrollen.
fn wische(g: &mut Gesten, t: &mut u64, von: i32, bis: i32) {
    for i in 0..=6 {
        g.schritt(*t, [Some((300, von + (bis - von) * i / 6)), None]);
        *t += 16;
        warten(16);
    }
    for _ in 0..70 {
        g.schritt(*t, [None, None]);
        *t += 16;
        warten(8);
    }
    *t += 500;
    warten(150);
}

/// Oberkante der sichtbaren Schreibmarke hinter dem `# ` – im Bild gesucht,
/// über der Tastatur; `None`: Sie ist nicht zu sehen.
fn marke() -> Option<i32> {
    let (da, feld) = sys::tastatur_soll();
    let f = feld.expect("Textfeld");
    let (w, h, px) = sys::foto();
    let unten = if da { oben() } else { h as i32 };
    let voll = |y: i32| (f.x0 + 12..f.x0 + 18).all(|x| px[y as usize * w + x as usize] & 0xFF > 0x80);
    (f.y0..unten - 2).rev().find(|&y| (y..y + 3).all(voll)).map(|y| (f.y0..=y).rev().take_while(|&y| voll(y)).last().unwrap_or(y))
}

fn foto(name: &str) {
    let (w, h, px) = sys::foto();
    desktop::bild_schreiben(&Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/erwartet/{name}.png")), &spatz::image::encode_png(w, h, &px));
}

#[test]
fn eingabezeile_bleibt_sichtbar() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_konsole_sicht_{}", std::process::id()));
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nlanguage=en\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    warten(2500);
    kern::starte_name("shell").unwrap();
    warten(1500);
    assert!(sys::tastatur_soll().0, "Bildschirmtastatur erscheint");
    let (mut g, mut t) = (Gesten::default(), 5000u64);
    // die Tastatur springt beim Tippen nie unter dem Finger weg
    let fest = oben();
    tippe(&mut g, &mut t, "ver\n");
    assert_eq!(oben(), fest, "Tastatur nach kurzer Ausgabe");
    assert!(marke().is_some(), "kurz: Eingabezeile zu sehen");
    for runde in 0..2 {
        tippe(&mut g, &mut t, "help\n");
        assert_eq!(oben(), fest, "Tastatur nach langer Ausgabe");
        warten(600);
        assert!(marke().is_some(), "Eingabezeile zu sehen ({runde})");
    }
    foto("z170_konsole");
    // Tastatur weg: die ganze Konsole, die Zeile steht wieder weiter unten
    let mit = marke();
    sys::tastatur_umschalten();
    let beginn = Instant::now();
    while marke().is_none_or(|y| Some(y) <= mit) {
        assert!(beginn.elapsed() < Duration::from_secs(3), "ohne Tastatur unverändert: {:?}", marke());
        warten(20);
    }
    warten(400);
    foto("z170_konsole_ganz");
    // und zurück
    sys::tastatur_umschalten();
    let beginn = Instant::now();
    while marke() != mit {
        assert!(beginn.elapsed() < Duration::from_secs(3), "wieder mit Tastatur: {:?} statt {mit:?}", marke());
        warten(20);
    }
    warten(500);
    // zurückblättern: Wischen nach unten holt die hinausgerollten Zeilen,
    // eine Taste führt ans Ende zurück
    let am_ende = sys::foto().2;
    let mut bilder = vec![am_ende.clone()];
    for _ in 0..3 {
        wische(&mut g, &mut t, 62, 90);
        let b = sys::foto().2;
        assert!(marke().is_none(), "zurückgeblättert: keine Schreibmarke");
        assert!(!bilder.contains(&b), "die Ansicht rollt nicht weiter");
        bilder.push(b);
    }
    foto("z170_konsole_zurueck");
    // ganz oben steht der Anfang, danach bewegt sich nichts mehr
    for _ in 0..12 {
        wische(&mut g, &mut t, 60, 120);
    }
    let oben_bild = sys::foto().2;
    foto("z170_konsole_anfang");
    wische(&mut g, &mut t, 60, 120);
    assert!(sys::foto().2 == oben_bild, "über den Anfang hinaus gerollt");
    // wieder nach vorn und zurück ans Ende
    wische(&mut g, &mut t, 118, 62);
    assert!(sys::foto().2 != oben_bild, "nach vorn rollt nichts");
    // (die Schreibmarke steht hinter dem „v“, gesucht wird sie am Anfang)
    let vorher = sys::foto().2;
    tippe(&mut g, &mut t, "v");
    warten(400);
    assert!(sys::foto().2 != vorher, "eine Taste führt ans Ende zurück");
    tippe(&mut g, &mut t, "er\n");
    warten(300);
    assert_eq!(marke(), mit, "die Eingabezeile steht wieder über der Tastatur");
    // löschen: wieder ganz oben
    tippe(&mut g, &mut t, "clear\n");
    assert_eq!(oben(), fest, "Tastatur nach clear");
    assert!(marke().is_some() && marke() < mit, "nach clear: {:?}", marke());
    std::fs::remove_dir_all(&wurzel).ok();
}
