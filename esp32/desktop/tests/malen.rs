//! Malen per Touch (PC): Farbe Rot antippen, mit dem Finger einen Strich
//! über die Leinwand ziehen (die Zeichenfläche malt sofort, ohne Wischen),
//! Bildschirmfoto prüfen, dann speichern und die PNG-Datei zurücklesen.

use desktop::gesten::Gesten;
use desktop::malen::{FX, FY, K_FUELLEN, K_SPEICHERN, K_ZURUECK, LX, LY, farbe_mitte, knopf_mitte, zuletzt};
use kern::{KernAlloc, sys};
use std::path::Path;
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

/// Arbeitsbereich des Fensters (Rand 5, Kopf 48).
const AX: i32 = FX + 5;
const AY: i32 = FY + 48;

fn tippen(g: &mut Gesten, t: &mut u64, x: i32, y: i32) {
    let mut d = 0;
    while d <= 80 {
        g.schritt(*t + d, [Some((x, y)), None]);
        d += 50;
        std::thread::sleep(Duration::from_millis(5));
    }
    *t += 130;
    g.schritt(*t, [None, None]);
    std::thread::sleep(Duration::from_millis(60));
    *t += 100;
    g.schritt(*t, [None, None]);
    *t += 600;
    std::thread::sleep(Duration::from_millis(150));
}

#[test]
fn malen_strich_und_speichern() {
    let wurzel = std::env::temp_dir().join("esp32os_malen_test");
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
    kern::starte_name("malen").unwrap();
    bis(|| !zuletzt().is_empty(), "Malen offen");
    std::thread::sleep(Duration::from_millis(300));
    let mut g = Gesten::default();
    let mut t = 1000u64;
    // Farbe Rot
    let (x, y) = farbe_mitte(2);
    tippen(&mut g, &mut t, AX + x, AY + y);
    bis(|| zuletzt().contains("E53935"), "Rot gewählt");
    // Strich: Finger setzt auf und zieht sofort (kein Wischen)
    let y0 = AY + LY + 100;
    for i in 0..=15 {
        g.schritt(t, [Some((AX + LX + 100 + i * 20, y0)), None]);
        t += 16;
        std::thread::sleep(Duration::from_millis(16));
    }
    g.schritt(t, [None, None]);
    t += 600;
    bis(|| zuletzt() == "Strich" || zuletzt() == "stroke", "Strich fertig");
    std::thread::sleep(Duration::from_millis(200));
    let (w, h, px) = sys::foto();
    // Bildschirm in 16 Bit (RGB565): Farbe je Kanal bis auf 8 genau
    let nah = |x: i32, y: i32, soll: u32| {
        let c = px[(y * w as i32 + x) as usize];
        (0..3).all(|k| ((c >> (k * 8)) as u8).abs_diff((soll >> (k * 8)) as u8) <= 8)
    };
    for x in [AX + LX + 110, AX + LX + 250, AX + LX + 390] {
        assert!(nah(x, y0, 0xE53935), "Strich bei x={x}");
    }
    assert!(nah(AX + LX + 250, y0 + 20, 0xFFFFFF), "neben dem Strich weiss");
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join("malen.png"), &spatz::image::encode_png(w, h, &px));
    // Strich über den unteren Rand hinaus (Loslassen über der Taskleiste,
    // kommt bei Malen nicht an – Review 18.12.)
    let (x, y) = farbe_mitte(5);
    tippen(&mut g, &mut t, AX + x, AY + y);
    bis(|| zuletzt().contains("43A047"), "Grün gewählt");
    for i in 0..=12 {
        g.schritt(t, [Some((AX + LX + 520, AY + LY + 150 + i * 15)), None]);
        t += 16;
        std::thread::sleep(Duration::from_millis(16));
    }
    g.schritt(t, [None, None]);
    t += 600;
    std::thread::sleep(Duration::from_millis(200));
    // neuer kurzer Strich oben: beendet den alten, keine Verbindungslinie
    for i in 0..=4 {
        g.schritt(t, [Some((AX + LX + 300 + i * 5, AY + LY + 30)), None]);
        t += 16;
        std::thread::sleep(Duration::from_millis(16));
    }
    g.schritt(t, [None, None]);
    t += 600;
    bis(|| zuletzt() == "Strich" || zuletzt() == "stroke", "Strich beendet");
    std::thread::sleep(Duration::from_millis(200));
    let (w2, _, px2) = sys::foto();
    let c = px2[((AY + LY + 120) * w2 as i32 + AX + LX + 410) as usize] & 0xFF_FFFF;
    assert!(c & 0xF8F8F8 == 0xF8F8F8, "keine Linie vom Rand zum neuen Strich: {c:06X}");
    // Füllen: Blau wählen, Farbeimer an, Leinwand oben links antippen –
    // die weisse Fläche wird blau, der rote Strich bleibt
    let (x, y) = farbe_mitte(6);
    tippen(&mut g, &mut t, AX + x, AY + y);
    let (x, y) = knopf_mitte(K_FUELLEN);
    tippen(&mut g, &mut t, AX + x, AY + y);
    bis(|| zuletzt() == "Füllen an" || zuletzt() == "fill on", "Füllen an");
    tippen(&mut g, &mut t, AX + LX + 30, AY + LY + 20);
    bis(|| zuletzt().starts_with("gefüllt") || zuletzt().starts_with("filled"), "gefüllt");
    std::thread::sleep(Duration::from_millis(200));
    let (w, h, px) = sys::foto();
    let nah = |x: i32, y: i32, soll: u32| {
        let c = px[(y * w as i32 + x) as usize];
        (0..3).all(|k| ((c >> (k * 8)) as u8).abs_diff((soll >> (k * 8)) as u8) <= 8)
    };
    assert!(nah(AX + LX + 300, AY + LY + 180, 0x1E88E5), "Fläche blau");
    assert!(nah(AX + LX + 250, y0, 0xE53935), "Strich bleibt rot");
    desktop::bild_schreiben(&dir.join("malen_fuellen.png"), &spatz::image::encode_png(w, h, &px));
    // Speichern und Datei prüfen
    let (x, y) = knopf_mitte(K_SPEICHERN);
    tippen(&mut g, &mut t, AX + x, AY + y);
    bis(|| zuletzt().starts_with("gespeichert") || zuletzt().starts_with("saved"), "gespeichert");
    let datei = std::fs::read_dir(wurzel.join("Zeichnungen")).unwrap().next().expect("Zeichnung").unwrap().path();
    let (_, bilder) = kolibri::dekoder::dekodieren(&std::fs::read(&datei).unwrap()).expect("PNG");
    let b = &bilder[0];
    assert_eq!((b.w, b.h), (desktop::malen::LW as u32, desktop::malen::LH as u32));
    assert_eq!(b.px[(100 * b.w + 250) as usize] & 0xFF_FFFF, 0xE53935, "Strich in der Datei");
    assert_eq!(b.px[0] & 0xFF_FFFF, 0x1E88E5, "gefüllte Fläche in der Datei");

    // Nochmals in die blaue Fläche: ändert nichts (0 Pixel) und kostet
    // keinen Rückgängig-Schritt – „Zurück“ nimmt danach das Füllen zurück
    tippen(&mut g, &mut t, AX + LX + 30, AY + LY + 20);
    bis(|| zuletzt() == "gefüllt 0" || zuletzt() == "filled 0", "Füllen ohne Wirkung");
    let (x, y) = knopf_mitte(K_ZURUECK);
    tippen(&mut g, &mut t, AX + x, AY + y);
    bis(|| zuletzt() == "zurückgenommen" || zuletzt() == "undone", "zurückgenommen");
    std::thread::sleep(Duration::from_millis(200));
    let (w, _, px) = sys::foto();
    let c = px[((AY + LY + 180) * w as i32 + AX + LX + 300) as usize] & 0xFF_FFFF;
    assert!(c & 0xF8F8F8 == 0xF8F8F8, "Füllen zurückgenommen, Fläche wieder weiss: {c:06X}");
}
