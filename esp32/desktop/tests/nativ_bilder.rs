//! H4 (PC): Programme mit eigenen Bildpunkten im Massstab eines Displays
//! (`Z81_MASS`: 5 = Guition, sonst 8 = Waveshare) – eigenes Hintergrundbild
//! von früher, Foto, PDF, Zeichnung, Schach und Solitär. Nichts davon wird
//! aus logischen Punkten vergrössert, und jedes kommt mit seinem Heap aus.
//! Bilder zum Ansehen nach `Z81_BILDER`.

use core::sync::atomic::Ordering::Relaxed;
use desktop::gesten::Gesten;
use desktop::konfig::{self, Hintergrund};
use desktop::{malen, pdfbetrachter};
use kern::mass::Mass;
use kern::{KernAlloc, sys};
use kolibri::dekoder::Rgba;
use std::path::Path;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn warten(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(20), "Zeitüberschreitung: {was}; Abstürze {:?}", kern::neue_abstuerze());
        warten(10);
    }
}

/// Bildschirmfoto; seit dem letzten darf nichts vergrössert worden sein.
fn foto(name: &str) -> (i32, Vec<u32>) {
    warten(400);
    let s = kern::grafik::unscharf_seither();
    let (w, h, px) = sys::foto();
    if let Ok(ordner) = std::env::var("Z81_BILDER") {
        desktop::bild_schreiben(&Path::new(&ordner).join(format!("{name}.png")), &spatz::image::encode_png(w, h, &px));
    }
    assert!(s.is_empty(), "{name}: vergrössert {s:?}");
    (w as i32, px)
}

/// Programm starten und auf sein Fenster warten.
fn auf(name: &str, arg: &str) {
    assert!(kern::datei::starten(&format!("/sys/{name}"), arg) > 0, "{name}");
    bis(|| laeuft(name).is_some_and(|pid| sys::fenster_liste().iter().any(|f| f.pid == pid)), name);
    warten(500);
}

fn laeuft(name: &str) -> Option<u32> {
    kern::liste().iter().find(|p| p.name == name && !p.endet).map(|p| p.pid)
}

/// Spitze des Heaps nennen, Programm beenden.
fn zu(name: &str) {
    let p = kern::liste().into_iter().find(|p| p.name == name).unwrap_or_else(|| panic!("{name} läuft nicht mehr"));
    let heap = desktop::PROGRAMME.iter().find(|e| e.name == name).unwrap().heap();
    println!("{name}: Spitze {} von {heap} KB", p.heap_spitze / 1024);
    kern::zwangsbeenden(p.pid, 2000);
    bis(|| laeuft(name).is_none(), name);
    warten(200);
}

struct Finger {
    g: Gesten,
    t: u64,
}

impl Finger {
    fn schritt(&mut self, dt: u64, f: [Option<(i32, i32)>; 2]) {
        self.t += dt;
        self.g.schritt(self.t, f);
        warten(8);
    }
    fn los(&mut self) {
        self.schritt(30, [None, None]);
        warten(60);
        self.schritt(100, [None, None]);
        self.t += 600;
        warten(300);
    }
    fn ziehen(&mut self, (x, y): (i32, i32), (dx, dy): (i32, i32)) {
        for i in 0..=10 {
            self.schritt(25, [Some((x + dx * i / 10, y + dy * i / 10)), None]);
        }
        self.los();
    }
    fn knopf(&mut self, programm: &str, id: u32) {
        let p = desktop::ui::knopf_mitte(programm, id).unwrap_or_else(|| panic!("Knopf {id}"));
        self.schritt(0, [Some(p), None]);
        self.schritt(80, [Some(p), None]);
        self.los();
    }
    fn zoom(&mut self, x: i32, y: i32, a: i32, b: i32) {
        for i in 0..=10 {
            let d = (a + (b - a) * i / 10) / 2;
            self.schritt(30, [Some((x - d, y)), Some((x + d, y))]);
        }
    }
}

#[test]
fn eigene_bildpunkte_nativ() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_nativ_bilder_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nlanguage=de\nwallpaper=/sd0/1/foto.jpg\n").unwrap();
    // eigenes Hintergrundbild, wie es bis 1.3 vorbereitet wurde: ganz rot
    let mut roh = [320u32.to_le_bytes(), 180u32.to_le_bytes()].concat();
    roh.extend([0x00, 0xF8].repeat(320 * 180));
    let ablage = wurzel.join("settings/wallpaper.rgb");
    std::fs::write(&ablage, &roh).unwrap();
    // Kopie als Karte: Malen legt seine Zeichnungen darauf ab
    let (tests, karte) = (Path::new(env!("CARGO_MANIFEST_DIR")).join("tests"), wurzel.join("karte"));
    std::fs::create_dir_all(&karte).unwrap();
    for n in ["foto.jpg", "transparent.png"] {
        std::fs::copy(tests.join("bilder").join(n), karte.join(n)).unwrap();
    }
    kern::init(&kern::PC, desktop::PROGRAMME);
    let mass = if std::env::var("Z81_MASS").as_deref() == Ok("5") { Mass::FUENF_VIERTEL } else { Mass::ZWEI };
    let (sw, sh) = (640, if mass == Mass::ZWEI { 360 } else { 384 });
    kern::mass::display_setzen(mass);
    kern::fenster::bildschirm(sw, sh);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    for (ort, p) in [("/sys", &wurzel), ("/rd/1", &wurzel), ("/sd0/1", &karte), ("/sd0/2", &tests.join("pdf"))] {
        kern::datei::einhaengen(ort, p);
    }
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());

    // Hintergrund: das alte Bild passt nicht zum Display, es entsteht aus dem
    // Original neu
    kern::starte_name("@start").unwrap();
    bis(|| konfig::hintergrund_passt(sw, sh), "Hintergrundbild neu vorbereitet");
    let geraet = (mass.kante(sw) as u32, mass.kante(sh) as u32);
    assert_eq!(kolibri::dekoder::masse(&std::fs::read(&ablage).unwrap()), Some(geraet));
    warten(1500);
    let mitte = |(w, px): (i32, Vec<u32>)| px[(mass.kante(sh) / 2 * w + w / 2) as usize] & 0xFF_FFFF;
    let c = mitte(foto("1_hintergrund_neu"));
    assert!(c >> 16 < 0xE0 || c & 0xFFFF > 0x4040, "noch das alte Bild: {c:06X}");
    // Original weg: Es entsteht aus dem kleineren Bild, das selbst bleibt
    let gruen = Rgba { w: 640, h: 360, px: vec![0xFF00_C000; 640 * 360], delay: 0 };
    let klein = kolibri::jpegschreiber::schreiben(640, 360, 90, &mut |y, z| z.copy_from_slice(&gruen.px[y as usize * 640..][..640]));
    std::fs::write(&ablage, &klein).unwrap();
    assert!(konfig::hintergrund_setzen(Hintergrund::Bild("/sd0/1/weg.jpg".into())));
    bis(|| konfig::hintergrund_passt(sw, sh), "das kleinere Bild umgerechnet");
    warten(1500);
    let c = mitte(foto("2_hintergrund_ohne_original"));
    assert!(c >> 8 & 255 > 0xA0 && c >> 16 < 0x30, "das vorbereitete Bild: {c:06X}");
    assert!(std::fs::read(&ablage).unwrap() == klein, "unverändert");
    assert!(konfig::hintergrund_setzen(Hintergrund::Motiv(0)));
    warten(1000);

    let mut f = Finger { g: Gesten::default(), t: 1000 };
    // Bildbetrachter: eingepasst, zwei Finger (dabei schnell gerechnet), danach
    // fein, geschoben, durchsichtiges Bild
    auf("bildbetrachter", "/sd0/1/foto.jpg");
    let ganz = foto("3_foto").1;
    f.zoom(300, 200, 80, 260);
    let schnell = foto("4_foto_zoom").1;
    f.los();
    assert!(schnell != ganz, "Zoom wirkt");
    f.ziehen((300, 200), (-60, -30));
    foto("5_foto_geschoben");
    zu("bildbetrachter");
    auf("bildbetrachter", "/sd0/1/transparent.png");
    foto("6_durchsichtig");
    zu("bildbetrachter");

    // PDF: ganze Breite, dann bis zur Grenze vergrössert und gerollt
    auf("pdfbetrachter", "/sd0/2/bericht.pdf");
    foto("7_pdf");
    for _ in 0..8 {
        f.knopf("pdfbetrachter", pdfbetrachter::K_GROSS);
    }
    assert!(pdfbetrachter::stand().contains("300%"), "{}", pdfbetrachter::stand());
    foto("8_pdf_300");
    let vorher = pdfbetrachter::GEZEICHNET.load(Relaxed);
    for _ in 0..12 {
        f.ziehen((300, 300), (0, -180));
    }
    let stuecke = pdfbetrachter::GEZEICHNET.load(Relaxed) - vorher;
    println!("12 Wische bei 300 %: {stuecke} Stücke gezeichnet");
    assert!(stuecke <= 12, "{stuecke}");
    foto("9_pdf_gerollt");
    f.zoom(300, 200, 260, 120);
    foto("10_pdf_zoom_offen");
    f.los();
    zu("pdfbetrachter");

    // Malen: Striche, Füllen, vier Schritte zurück, Speichern
    auf("malen", "");
    let (x, y) = (malen::FX + 5 + malen::LX, malen::FY + 48 + malen::LY);
    for (i, id) in [2, 6, 5, 2, 6].into_iter().enumerate() {
        f.knopf("malen", malen::K_FARBE + id);
        f.ziehen((x + 60, y + 30 + 30 * i as i32), (420, 20));
    }
    f.knopf("malen", malen::K_FUELLEN);
    f.ziehen((x + 20, y + 190), (0, 0));
    foto("11_malen");
    f.knopf("malen", malen::K_ZURUECK);
    f.knopf("malen", malen::K_SPEICHERN);
    bis(|| malen::zuletzt().starts_with("gespeichert"), "gespeichert");
    let datei = std::fs::read_dir(karte.join("Zeichnungen")).unwrap().next().expect("Zeichnung").unwrap().path();
    let b = kolibri::dekoder::dekodieren(&std::fs::read(&datei).unwrap()).expect("PNG").1.remove(0);
    assert_eq!((b.w as i32, b.h as i32), malen::leinwand_masse());
    assert!(b.px.iter().any(|p| p & 0xFF_FFFF == 0xE53935), "roter Strich in der Datei");
    zu("malen");
    // die Zeichnung im Bildbetrachter
    auf("bildbetrachter", &format!("/sd0/1/Zeichnungen/{}", datei.file_name().unwrap().to_str().unwrap()));
    foto("12_zeichnung");
    zu("bildbetrachter");

    for (i, name) in ["schach", "solitaer", "rss"].into_iter().enumerate() {
        auf(name, "");
        foto(&format!("{}_{name}", 13 + i));
        zu(name);
    }
    println!("@icon: Spitze {} KB", kern::liste().iter().find(|p| p.name == "@icon").map_or(0, |p| p.heap_spitze / 1024));
    let ab = kern::neue_abstuerze();
    assert!(ab.is_empty(), "{ab:?}");
    std::fs::remove_dir_all(&wurzel).ok();
}
