//! Malen per Touch (PC): Farbe Rot antippen, mit dem Finger einen Strich
//! über die Leinwand ziehen (die Zeichenfläche malt sofort, ohne Wischen),
//! Bildschirmfoto prüfen, Farbe aus der Palette, Werkzeuge wechseln, dann
//! speichern und die PNG-Datei zurücklesen.

use desktop::gesten::Gesten;
use desktop::malen::{FX, FY, K_FARBE, K_FUELLEN, K_NEU, K_PALETTE, K_RADIERER, K_SPEICHERN, K_STAERKE, K_STIFT, K_ZURUECK, LX, LY, STAERKEN, zuletzt};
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

fn knopf(g: &mut Gesten, t: &mut u64, id: u32) {
    let (x, y) = desktop::ui::knopf_mitte("malen", id).unwrap_or_else(|| panic!("Knopf {id}"));
    tippen(g, t, x, y);
}

#[test]
fn malen_strich_und_speichern() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_malen_test_{}", std::process::id()));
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
    // Strichstärke: ein Punkt in echter Grösse, jeder Tipp zeigt die nächste
    let breit = || {
        let (x, y) = desktop::ui::knopf_mitte("malen", K_STAERKE).expect("Stärke");
        let (w, _, px) = sys::foto();
        (x - 20..x + 20).filter(|x| px[((y - 1) * w as i32 + x) as usize] >> 8 & 255 < 60).count()
    };
    let mut punkte = vec![breit()];
    for _ in STAERKEN {
        knopf(&mut g, &mut t, K_STAERKE);
        std::thread::sleep(Duration::from_millis(200));
        punkte.push(breit());
    }
    assert!(punkte[1] >= 18 && punkte[2] <= 4 && (8..=10).contains(&punkte[0]) && punkte[3] == punkte[0], "Punkte: {punkte:?}");
    // Farbe Rot
    knopf(&mut g, &mut t, K_FARBE + 2);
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
    // Nur die Leiste neu gezeichnet: dasselbe Bild wie das ganze Fenster
    // neu (Palette auf und wieder zu)
    knopf(&mut g, &mut t, K_STAERKE);
    std::thread::sleep(Duration::from_millis(300));
    let teil = sys::foto().2;
    knopf(&mut g, &mut t, K_PALETTE);
    std::thread::sleep(Duration::from_millis(300));
    let offen = sys::foto().2;
    knopf(&mut g, &mut t, K_PALETTE);
    std::thread::sleep(Duration::from_millis(300));
    let ganz = sys::foto().2;
    // (nur der Inhalt: der gemerkte Rahmen weicht um eine Farbstufe ab)
    let anders = |a: &[u32]| (AY..AY + LY + desktop::malen::LH).flat_map(|y| (AX..AX + desktop::malen::LW).map(move |x| (x, y))).filter(|(x, y)| a[(y * w as i32 + x) as usize] != ganz[(y * w as i32 + x) as usize]).count();
    assert!(anders(&offen) > 1000, "Palette war zu sehen");
    assert_eq!(anders(&teil), 0, "Leiste allein anders als das ganze Fenster");
    for _ in 1..STAERKEN.len() {
        knopf(&mut g, &mut t, K_STAERKE);
    }
    // Strich über den unteren Rand hinaus (Loslassen über der Taskleiste,
    // kommt bei Malen nicht an – Review 18.12.)
    knopf(&mut g, &mut t, K_FARBE + 5);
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
    knopf(&mut g, &mut t, K_FARBE + 6);
    knopf(&mut g, &mut t, K_FUELLEN);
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
    knopf(&mut g, &mut t, K_SPEICHERN);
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
    knopf(&mut g, &mut t, K_ZURUECK);
    bis(|| zuletzt() == "zurückgenommen" || zuletzt() == "undone", "zurückgenommen");
    std::thread::sleep(Duration::from_millis(200));
    let (w, _, px) = sys::foto();
    let c = px[((AY + LY + 180) * w as i32 + AX + LX + 300) as usize] & 0xFF_FFFF;
    assert!(c & 0xF8F8F8 == 0xF8F8F8, "Füllen zurückgenommen, Fläche wieder weiss: {c:06X}");

    // Palette: Violett gibt es nur dort; ein Druck neben die offene Palette
    // schliesst sie und malt nicht
    let punkt = |x: i32, y: i32| {
        let (w, _, px) = sys::foto();
        px[((AY + LY + y) * w as i32 + AX + LX + x) as usize] & 0xFF_FFFF
    };
    knopf(&mut g, &mut t, K_STIFT);
    bis(|| zuletzt() == "Stift" || zuletzt() == "pen", "Stift");
    assert!(desktop::ui::knopf_mitte("malen", K_FARBE + 7).is_none(), "Palette zu");
    knopf(&mut g, &mut t, K_PALETTE);
    bis(|| desktop::ui::knopf_mitte("malen", K_FARBE + 7).is_some(), "Palette offen");
    std::thread::sleep(Duration::from_millis(200));
    let (w, h, px) = sys::foto();
    desktop::bild_schreiben(&dir.join("malen_palette.png"), &spatz::image::encode_png(w, h, &px));
    tippen(&mut g, &mut t, AX + LX + 60, AY + LY + 180);
    bis(|| desktop::ui::knopf_mitte("malen", K_FARBE + 7).is_none(), "daneben getippt: Palette zu");
    assert!(punkt(60, 180) & 0xF8F8F8 == 0xF8F8F8, "kein Punkt auf der Leinwand");
    knopf(&mut g, &mut t, K_PALETTE);
    knopf(&mut g, &mut t, K_FARBE + 7);
    bis(|| zuletzt().contains("8E24AA"), "Violett gewählt");
    assert!(desktop::ui::knopf_mitte("malen", K_FARBE + 7).is_none(), "Palette nach der Wahl zu");
    knopf(&mut g, &mut t, K_STAERKE);
    bis(|| zuletzt() == "Stärke 10" || zuletzt() == "size 10", "Stärke");
    tippen(&mut g, &mut t, AX + LX + 60, AY + LY + 180);
    std::thread::sleep(Duration::from_millis(200));
    assert!(nah_farbe(punkt(60, 180), 0x8E24AA), "violetter Punkt: {:06X}", punkt(60, 180));
    // Radierer an (nochmals antippen: wieder Stift)
    knopf(&mut g, &mut t, K_RADIERER);
    bis(|| zuletzt() == "Radierer an" || zuletzt() == "eraser on", "Radierer an");
    tippen(&mut g, &mut t, AX + LX + 60, AY + LY + 180);
    std::thread::sleep(Duration::from_millis(200));
    assert!(punkt(60, 180) & 0xF8F8F8 == 0xF8F8F8, "wegradiert: {:06X}", punkt(60, 180));
    knopf(&mut g, &mut t, K_RADIERER);
    bis(|| zuletzt() == "Radierer aus" || zuletzt() == "eraser off", "Radierer aus");
    knopf(&mut g, &mut t, K_NEU);
    bis(|| zuletzt() == "neue Leinwand" || zuletzt() == "new canvas", "neue Leinwand");
    std::thread::sleep(Duration::from_millis(200));
    assert!(punkt(250, 100) & 0xF8F8F8 == 0xF8F8F8, "Leinwand leer: {:06X}", punkt(250, 100));
    // Schliessen speichert, was noch nicht gespeichert ist
    tippen(&mut g, &mut t, AX + LX + 60, AY + LY + 180);
    std::thread::sleep(Duration::from_millis(200));
    let schliessen = kern::kern_abschnitt(|| {
        kern::fenster::mit_welt(|w| {
            let f = w.slots.iter().flatten().filter(|f| f.name == "malen").find_map(|f| f.fenster.as_ref()).unwrap();
            let k = f.knoepfe.iter().find(|k| k.id == 1).unwrap();
            (f.x + k.x + k.w / 2, f.y + k.y + k.h / 2)
        })
    });
    // Geht das nicht, bleibt sie offen, auch beim Doppeltipp
    let ordner = wurzel.join(desktop::malen::ordner().strip_prefix("/rd/1/").unwrap());
    let beiseite = ordner.with_extension("alt");
    std::fs::rename(&ordner, &beiseite).unwrap();
    std::fs::write(&ordner, "kein Ordner").unwrap();
    for finger in [Some(schliessen), Some(schliessen), None, None, Some(schliessen), Some(schliessen), None, None] {
        g.schritt(t, [finger, None]);
        t += 40;
        std::thread::sleep(Duration::from_millis(15));
    }
    t += 600;
    std::thread::sleep(Duration::from_millis(400));
    assert!(kern::liste().iter().any(|p| p.name == "malen" && !p.endet), "die Zeichnung ist noch da: {}", zuletzt());
    std::fs::remove_file(&ordner).unwrap();
    std::fs::rename(&beiseite, &ordner).unwrap();
    tippen(&mut g, &mut t, schliessen.0, schliessen.1);
    bis(|| !kern::liste().iter().any(|p| p.name == "malen" && !p.endet), "Malen zu");
    assert!(zuletzt().starts_with("gespeichert") || zuletzt().starts_with("saved"), "{}", zuletzt());
}

/// Gleich bis auf die Rundung des Bildspeichers (RGB565).
fn nah_farbe(a: u32, b: u32) -> bool {
    (0..3).all(|k| ((a >> (k * 8)) as u8).abs_diff((b >> (k * 8)) as u8) <= 8)
}
