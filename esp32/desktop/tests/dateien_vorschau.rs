//! Z111-Nachweis (PC): „Dateien“ zeigt Bilddateien als kleine Vorschau –
//! auch nach dem Rollen und nach dem Ersetzen einer Datei; eine kaputte
//! behält das Zeichen; ein Tipp öffnet das Bild; Ordner wechseln, während
//! noch geladen wird, stört nicht. MP3-Dateien zeigen ihr Cover (Z139). Im Stil „KolibriOS“ bleibt es beim
//! Symbol.

use desktop::dateimanager::{K_EINTRAG, K_HOCH};
use desktop::ui::knopf_mitte;
use kern::{KernAlloc, sys};
use std::path::Path;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(20), "Zeitüberschreitung: {was}; {}", desktop::dateimanager::pfad_zuletzt());
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn foto(name: &str) {
    std::thread::sleep(Duration::from_millis(300));
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join(format!("{name}.png")), &spatz::image::encode_png(w, h, &px));
}

/// (nach einer Pause: Ein Tipp gleich nach dem vorigen ist ein Doppeltipp und
/// trifft nichts, was erst seither dort liegt)
fn tippen((x, y): (i32, i32)) {
    std::thread::sleep(Duration::from_millis(500));
    for tasten in [0, 1, 0] {
        sys::eingabe::maus(x, y, tasten);
        std::thread::sleep(Duration::from_millis(70));
    }
}

fn rollen(px: i32) {
    sys::eingabe::maus(400, 200, 0);
    for i in 0..10 {
        sys::eingabe::scroll_px(0, px * (i + 1) / 10 - px * i / 10, i == 0);
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn zeile(i: u32) -> Option<(i32, i32)> {
    knopf_mitte("dateimanager", K_EINTRAG + i)
}

/// Farbe in der Mitte des Bilds von Zeile `i` (x fest, siehe `liste_malen`).
fn farbe_von(i: u32) -> Option<u32> {
    let (_, y) = zeile(i)?;
    let (w, _, px) = sys::foto();
    Some(px[y as usize * w + 5 + 172 + 20] & 0xFF_FFFF)
}

fn nah(a: u32, b: u32) -> bool {
    (0..3).all(|i| (a >> (8 * i) & 255).abs_diff(b >> (8 * i) & 255) < 24)
}

/// Kräftig und für jedes Bild anders.
fn farbe(i: u32) -> u32 {
    let k = |n: u32| 40 + (i * n % 5) * 45;
    k(1) << 16 | k(2) << 8 | k(3)
}

fn bild(c: u32) -> Vec<u8> {
    spatz::image::encode_png(320, 200, &vec![0xFF00_0000 | c; 320 * 200])
}

#[test]
fn vorschau_in_der_liste() {
    let sd = std::env::temp_dir().join(format!("esp32os_z111_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&sd);
    let fotos = sd.join("Fotos");
    std::fs::create_dir_all(&fotos).unwrap();
    for i in 0..20 {
        std::fs::write(fotos.join(format!("bild{i:02}.png")), bild(farbe(i))).unwrap();
    }
    // Z172: Handyfoto (blau) mit einer grossen Vorschau im Kopf (512 × 384, rot)
    std::fs::create_dir_all(sd.join("Handy")).unwrap();
    std::fs::write(sd.join("Handy/foto.jpg"), include_bytes!("daten/exif_512.jpg")).unwrap();
    std::fs::write(fotos.join("x_kaputt.jpg"), b"\xff\xd8\xff\xe0kaputt").unwrap();
    std::fs::write(fotos.join("y_notiz.txt"), "Hallo").unwrap();
    // Musik mit Cover (ID3v2.3, PNG) und ohne
    let rahmen = [b"\0image/png\0\x03\0".as_slice(), &bild(0xE0_20_A0)].concat();
    let n = rahmen.len() + 10;
    let laenge = [21, 14, 7, 0].map(|s| (n >> s & 0x7F) as u8);
    let mp3 = [b"ID3\x03\0\0".as_slice(), &laenge, b"APIC", &(rahmen.len() as u32).to_be_bytes(), &[0, 0], &rahmen, &[0xFF, 0xFB, 0x90, 0]].concat();
    std::fs::write(fotos.join("z_lied.MP3"), mp3).unwrap();
    std::fs::write(fotos.join("zz_ohne.mp3"), [0xFF, 0xFB, 0x90, 0]).unwrap();
    // feste Zeit für Dateien und Uhr (Dienstag, 22.12.2026 14:35)
    let zeit = kern::zeit::tage_aus_datum(2026, 12, 22) * 86_400 + 13 * 3600 + 35 * 60 + 5;
    for e in std::fs::read_dir(&fotos).unwrap() {
        let f = std::fs::File::options().write(true).open(e.unwrap().path()).unwrap();
        f.set_modified(std::time::UNIX_EPOCH + Duration::from_secs(zeit as u64)).unwrap();
    }
    kern::zeit::zone_setzen(3600, true);
    kern::zeit::unix_setzen(zeit);
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sd0/1", &sd);
    kern::starte_name("@taskbar").unwrap();
    assert!(kern::datei::starten("/sys/dateimanager", "/sd0/1/Fotos") > 0);
    let da = |v: std::ops::Range<u32>| v.clone().all(|i| farbe_von(i).is_some_and(|c| nah(c, farbe(i))));
    bis(|| da(0..4), "Vorschau der ersten Zeilen");
    foto("z111_vorschau");

    rollen(6 * 42);
    bis(|| zeile(0).is_none() && da(6..10), "Vorschau nach dem Rollen");
    // ganz unten: kaputte Datei und Text behalten ihr Zeichen
    for _ in 0..4 {
        rollen(300);
        std::thread::sleep(Duration::from_millis(60));
    }
    bis(|| zeile(23).is_some() && farbe_von(22).is_some_and(|c| nah(c, 0xE0_20_A0)), "Ende der Liste mit Cover");
    std::thread::sleep(Duration::from_millis(300));
    foto("z111_ende");

    // Ordner verlassen, sobald geladen wird, und wieder hinein – mehrmals
    for _ in 0..4 {
        bis(|| knopf_mitte("dateimanager", K_HOCH).is_some(), "Knopf zurück");
        tippen(knopf_mitte("dateimanager", K_HOCH).unwrap());
        bis(|| desktop::dateimanager::pfad_zuletzt() == "/sd0/1", "oben");
        // eine Datei ist inzwischen eine andere
        std::fs::write(fotos.join("bild01.png"), bild(0x10_E0_30)).unwrap();
        tippen(zeile(0).unwrap());
        bis(|| desktop::dateimanager::pfad_zuletzt() == "/sd0/1/Fotos", "wieder im Ordner");
    }
    bis(|| farbe_von(1).is_some_and(|c| nah(c, 0x10_E0_30)) && da(2..4), "ersetzte Datei");

    // der Tipp auf die Zeile öffnet das Bild
    tippen(zeile(2).unwrap());
    bis(|| sys::fenster_liste().iter().any(|f| f.titel.contains("bild02.png")), "Bild offen");
    for p in kern::liste().iter().filter(|p| p.name == "bildbetrachter") {
        kern::beende(p.pid);
    }
    bis(|| !kern::liste().iter().any(|p| p.name == "bildbetrachter"), "Bild zu");

    // Z172: Eine grosse Vorschau im Kopf der Datei braucht nicht mehr Speicher,
    // als das Programm hat (sonst endete „Dateien“ mit „Speicher voll“)
    tippen(knopf_mitte("dateimanager", K_HOCH).unwrap());
    bis(|| desktop::dateimanager::pfad_zuletzt() == "/sd0/1", "oben");
    tippen(zeile(1).unwrap());
    bis(|| desktop::dateimanager::pfad_zuletzt() == "/sd0/1/Handy", "Ordner des Handys");
    bis(|| farbe_von(0).is_some_and(|c| nah(c, 0xE0_30_40)), "Vorschau aus dem Kopf");
    tippen(knopf_mitte("dateimanager", K_HOCH).unwrap());
    bis(|| desktop::dateimanager::pfad_zuletzt() == "/sd0/1", "oben");
    tippen(zeile(0).unwrap());
    bis(|| desktop::dateimanager::pfad_zuletzt() == "/sd0/1/Fotos" && farbe_von(2).is_some_and(|c| nah(c, farbe(2))), "wieder bei den Fotos");

    // im Stil „KolibriOS“ wie früher das Symbol
    desktop::konfig::stil_setzen(kern::thema::OLDSCHOOL);
    std::thread::sleep(Duration::from_millis(900));
    foto("z111_kolibrios");
    assert!(!farbe_von(2).is_some_and(|c| nah(c, farbe(2))), "keine Vorschau im alten Stil");
    // das Programm ging nie verloren
    assert_eq!(kern::liste().iter().filter(|p| p.name == "dateimanager" && !p.endet).count(), 1);
    assert!(kern::neue_abstuerze().is_empty());
    let _ = std::fs::remove_dir_all(&sd);
}
