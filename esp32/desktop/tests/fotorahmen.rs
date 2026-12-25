//! Z79-Nachweis (PC, 640×360): Bilderrahmen – per Touch einschalten (aus →
//! Uhr → Fotos → aus), Fotos wechseln, ein kaputtes Bild wird übersprungen,
//! ohne Bilder bleibt die Uhr, nach dem Entsperren ist der Speicher frei.

use core::sync::atomic::Ordering::Relaxed;
use desktop::einstellungen::ALWAYS_ON;
use desktop::gesten::Gesten;
use desktop::{fotorahmen, konfig, sperre};
use kern::{KernAlloc, sys};
use std::path::Path;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(10), "Zeitüberschreitung: {was}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

struct Finger {
    g: Gesten,
    t: u64,
}

impl Finger {
    fn tippen(&mut self, (x, y): (i32, i32)) {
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
        std::thread::sleep(Duration::from_millis(250));
    }
}

fn foto(name: &str) -> Vec<u32> {
    std::thread::sleep(Duration::from_millis(400));
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join(format!("{name}.png")), &spatz::image::encode_png(w, h, &px));
    px
}

/// Landschaft aus Farbverläufen (Himmel `oben`, Boden `unten`).
fn landschaft(w: usize, h: usize, oben: u32, unten: u32) -> Vec<u8> {
    let mut px = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let berg = h * 6 / 10 + ((x as f32 * 0.02).sin() * 24.0) as usize;
            let c = if y < berg { oben } else { unten };
            let f = 160 + (y * 95 / h) as u32;
            let k = |s: u32| (c >> s & 255) * f / 255;
            px.push(0xFF00_0000 | k(16) << 16 | k(8) << 8 | k(0));
        }
    }
    spatz::image::encode_png(w, h, &px)
}

fn blau(c: u32) -> bool {
    (c & 255) > (c >> 16 & 255) + 40
}
fn rot(c: u32) -> bool {
    (c >> 16 & 255) > (c & 255) + 40
}

/// Füllend skalieren ohne Zwischenbild: gleiches Ergebnis wie `fuellend`
/// (Farbverlauf, quer und hochkant, grösser und kleiner).
#[test]
fn fuellend_ohne_zwischenbild() {
    for (bw, bh) in [(1080u32, 2400u32), (800, 450), (300, 400), (64, 36), (640, 360)] {
        let px = (0..bw * bh).map(|i| {
            let (x, y) = (i % bw, i / bw);
            0xFF00_0000 | (x * 255 / bw) << 16 | (y * 255 / bh) << 8 | ((x + y) * 255 / (bw + bh))
        });
        let b = kolibri::dekoder::Rgba { w: bw, h: bh, px: px.collect(), delay: 0 };
        let (soll, ist) = (desktop::shell::fuellend(&b, 640, 360), desktop::shell::fuellend565(&b, 640, 360));
        assert_eq!(ist.len(), 640 * 360);
        for (i, (s, n)) in soll.px.iter().zip(&ist).enumerate() {
            let n = kern::grafik::von565(*n);
            for k in [0, 8, 16] {
                let d = (s >> k & 255).abs_diff(n >> k & 255);
                assert!(d <= 14, "{bw}×{bh}, Punkt {},{}: {s:08x} und {n:06x}", i % 640, i / 640);
            }
        }
    }
}

#[test]
fn bilderrahmen() {
    let basis = std::env::temp_dir().join(format!("esp32os_z79_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&basis);
    let (intern, karte) = (basis.join("intern"), basis.join("karte"));
    std::fs::create_dir_all(intern.join("settings")).unwrap();
    std::fs::write(intern.join("settings/esp32os.ini"), "[system]\nsetup=1\n").unwrap();
    std::fs::create_dir_all(&karte).unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &intern);
    kern::datei::einhaengen("/rd/1", &intern);
    kern::datei::einhaengen("/sd0/1", &karte);
    kern::zeit::zone_setzen(3600, true);
    kern::zeit::unix_setzen(kern::zeit::utc_aus_lokal(kern::zeit::tage_aus_datum(2026, 12, 22) * 86_400 + 9 * 3600 + 41 * 60 + 5));
    konfig::AKKU.store(80, Relaxed);
    konfig::HELLIGKEIT.store(8, Relaxed);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    let mut f = Finger { g: Gesten::default(), t: 1000 };

    // Einschalten per Touch: aus → Uhr → Fotos (Hinweis ohne Bilder)
    kern::datei::starten("/sys/einstellungen", "power");
    bis(|| sys::fenster_liste().iter().any(|w| w.titel == "Settings"), "Einstellungen offen");
    std::thread::sleep(Duration::from_millis(300));
    // Stufen: aus, Uhr, Fotos
    let knopf = |stufe: u32| desktop::ui::knopf_holen("einstellungen", ALWAYS_ON + stufe).expect("Always-on");
    f.tippen(knopf(1));
    bis(|| sperre::MODUS.load(Relaxed) == 3, "Always-on: Uhr");
    f.tippen(knopf(2));
    bis(fotorahmen::an, "Always-on: Fotos");
    assert!(desktop::konfig::nachsehen(&intern.join("settings/esp32os.ini")).unwrap().contains("lock=7"));
    foto("z79_einstellung");

    // Ohne Bilder: Always-on-Uhr auf Schwarz, Licht auf Stufe 1
    sperre::schoner_meldung(true);
    bis(|| sperre::GESPERRT.load(Relaxed), "gesperrt");
    std::thread::sleep(Duration::from_millis(1200));
    assert_eq!((fotorahmen::NUMMER.load(Relaxed), sperre::schoner_helligkeit()), (0, 1));
    assert!(foto("z79_ohne_bilder")[5 * 640 + 5] & 0xFF_FFFF == 0, "schwarz");

    // Drei Dateien: Blau, eine kaputte, Rot
    let ordner = karte.join("ESP32-OS/Fotos");
    std::fs::create_dir_all(&ordner).unwrap();
    std::fs::write(ordner.join("a.png"), landschaft(800, 450, 0x5AA0F0, 0x3C7850)).unwrap();
    std::fs::write(ordner.join("b.jpg"), b"\xFF\xD8\xFF kein Bild").unwrap();
    std::fs::write(ordner.join("c.png"), landschaft(300, 400, 0xF07840, 0x603020)).unwrap();
    std::fs::write(ordner.join("notiz.txt"), "kein Bild").unwrap();
    // Kameras legen Unterordner an; der erste Ordner mit Bildern gilt
    std::fs::create_dir_all(karte.join("DCIM/100CANON")).unwrap();
    std::fs::write(karte.join("DCIM/100CANON/IMG_1.JPG"), b"x").unwrap();
    assert_eq!(fotorahmen::bilder().len(), 3);
    std::fs::rename(&ordner, karte.join("weg")).unwrap();
    assert_eq!(fotorahmen::bilder(), ["/sd0/1/DCIM/100CANON/IMG_1.JPG"]);
    std::fs::rename(karte.join("weg"), &ordner).unwrap();
    fotorahmen::gleich_weiter();
    bis(|| fotorahmen::NUMMER.load(Relaxed) == 1, "erstes Foto");
    assert_eq!(sperre::schoner_helligkeit(), 4, "halbe Helligkeit");
    // das Sperrbild sieht einmal je Sekunde nach
    std::thread::sleep(Duration::from_millis(1100));
    assert!(blau(foto("z79_foto1")[20 * 640 + 320]), "blauer Himmel");
    fotorahmen::gleich_weiter();
    bis(|| fotorahmen::NUMMER.load(Relaxed) == 2, "zweites Foto (kaputtes übersprungen)");
    std::thread::sleep(Duration::from_millis(1100));
    assert!(rot(foto("z79_foto2")[20 * 640 + 320]), "roter Himmel");
    // jede Minute eins, nicht öfter
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(fotorahmen::NUMMER.load(Relaxed), 2);

    // Aufwecken: Sperrbild mit dem Foto; entsperrt ist alles frei
    sperre::schoner_meldung(false);
    std::thread::sleep(Duration::from_millis(800));
    foto("z79_gesperrt");
    f.tippen(sperre::knopf_mitte(sperre::ENTSPERREN));
    bis(|| !sperre::GESPERRT.load(Relaxed), "entsperrt");
    bis(|| fotorahmen::NUMMER.load(Relaxed) == 0 && fotorahmen::puffer(640, 360).is_none(), "Bild freigegeben");

    // ganz aus
    std::thread::sleep(Duration::from_millis(600));
    f.tippen(knopf(0));
    bis(|| sperre::MODUS.load(Relaxed) == sperre::SPERRE_AN, "Always-on aus");
    let _ = std::fs::remove_dir_all(&basis);
}
