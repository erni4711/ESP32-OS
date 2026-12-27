//! Bilder fürs README, aus demselben Code am PC gezeichnet. Kein Test: läuft
//! nur auf Verlangen und schreibt nach `README_BILDER`
//! (`README_BILDER=<Ordner> cargo test -p desktop --test readme_bilder -- --ignored`).

use desktop::gesten::Gesten;
use desktop::konfig::{self, Design};
use desktop::widgets::Kachel;
use desktop::{musik, notizen, uhr};
use kern::fenster::knopf_druecken;
use kern::{KernAlloc, sys};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// Der Tag auf den Bildern: 21.12.2026.
const TAG: i64 = 20808;

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(10), "Zeitüberschreitung: {was}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn da(name: &str) -> bool {
    kern::liste().iter().any(|p| p.name == name && !p.endet)
}

fn beenden(name: &str) {
    for p in kern::liste().iter().filter(|p| p.name == name) {
        kern::beende(p.pid);
    }
    bis(|| !da(name), name);
    std::thread::sleep(Duration::from_millis(400));
}

/// Die Programme wie am Gerät: Am PC mit 64 Bit fehlen der Browser und die
/// C-Programme, und im Startmenü stünde „Netzwerk“ statt „Mehr“.
fn programme() -> Vec<desktop::shell::Anwendung> {
    let mut v = desktop::anwendungen();
    if !v.iter().any(|a| a.programm == "browser") {
        let i = v.iter().position(|a| a.programm == "wlananalyse").unwrap();
        let fehlt = [
            ("browser", "Browser", 125),
            ("pdfbetrachter", "PDF viewer", 73),
            ("passwordgen", "Passwords", 69),
            ("thashview", "Checksums", 58),
            ("shell", "Console", 1),
        ];
        v.splice(
            i..i,
            fehlt.map(|(programm, titel, symbol)| desktop::shell::Anwendung {
                programm,
                titel,
                titel_de: titel,
                symbol,
                auf_desktop: programm == "browser",
            }),
        );
    }
    v
}

/// ID3v2.3 vor eine MP3-Datei setzen.
fn mit_id3(ton: &[u8], titel: &str, cover: &[u8]) -> Vec<u8> {
    let mut r = Vec::new();
    for (name, inhalt) in [
        ("TIT2", [b"\0", titel.as_bytes()].concat()),
        ("TPE1", b"\0The Test Orchestra".to_vec()),
        ("TALB", b"\0Winter Walks".to_vec()),
        ("APIC", [b"\0image/jpeg\0\x03\0".as_slice(), cover].concat()),
    ] {
        r.extend(name.as_bytes());
        r.extend((inhalt.len() as u32).to_be_bytes());
        r.extend([0, 0]);
        r.extend(inhalt);
    }
    let n = r.len();
    let mut v = b"ID3\x03\0\0".to_vec();
    v.extend([21, 14, 7, 0].map(|s| (n >> s & 0x7F) as u8));
    v.extend(r);
    v.extend(ton);
    v
}

#[test]
#[ignore = "zeichnet nur Bilder"]
fn readme_bilder() {
    let ziel = PathBuf::from(std::env::var("README_BILDER").expect("README_BILDER"));
    let foto = |name: &str| {
        std::thread::sleep(Duration::from_millis(900));
        let (w, h, px) = sys::foto();
        std::fs::write(ziel.join(format!("{name}.png")), spatz::image::encode_png(w, h, &px)).unwrap();
    };
    let wurzel = std::env::temp_dir().join(format!("esp32os_readme_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    let (sys_dir, sd) = (wurzel.join("sys"), wurzel.join("sd"));
    std::fs::create_dir_all(sys_dir.join("settings")).unwrap();
    std::fs::write(sys_dir.join("settings/esp32os.ini"), "[system]\nsetup=1\n").unwrap();
    let (musik_dir, notiz_dir) = (sd.join("ESP32-OS/Musik"), sd.join("ESP32-OS/Notizen"));
    std::fs::create_dir_all(&musik_dir).unwrap();
    std::fs::create_dir_all(&notiz_dir).unwrap();
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let ton = std::fs::read(tests.join("daten/Testton 1.mp3")).unwrap();
    let cover = std::fs::read(tests.join("readme/cover.jpg")).unwrap();
    for (i, t) in
        ["Morning by the Lake", "First Snow", "Lanterns", "The Long Way Home", "Quiet Harbour"].iter().enumerate()
    {
        std::fs::write(musik_dir.join(format!("{:02}.mp3", i + 1)), mit_id3(&ton, t, &cover)).unwrap();
    }
    for (n, t) in [
        ("Ideas", "Ideas\nBirdhouse for the balcony\nRepair the old lamp"),
        ("Packing list", "Packing list\nTent, sleeping bag, torch"),
        ("Shopping", "Shopping\nMilk, bread, coffee\n2 kg flour\n"),
    ] {
        let p = notiz_dir.join(format!("{n}.txt"));
        std::fs::write(&p, t).unwrap();
        std::fs::File::options()
            .write(true)
            .open(&p)
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH + Duration::from_secs(TAG as u64 * 86400 + 9 * 3600))
            .unwrap();
    }

    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::mass::display_setzen(kern::mass::Mass::ZWEI);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &sys_dir);
    kern::datei::einhaengen("/rd/1", &sys_dir);
    kern::datei::einhaengen("/sd0/1", &sd);
    let heute = TAG;
    assert_eq!(heute, kern::zeit::tage_aus_datum(2026, 12, 21));
    let stellen = || kern::zeit::unix_setzen(kern::zeit::utc_aus_lokal(heute * 86400 + 10 * 3600 + 10 * 60));
    stellen();
    desktop::shell::anwendungen_setzen(&programme());
    std::thread::spawn(|| {
        loop {
            kern::ton::dazumischen(&mut [0i16; 512]);
            std::thread::sleep(Duration::from_micros(11_600));
        }
    });
    let termin = |tage: i64, minute: u16, titel: &str| desktop::termine::Termin {
        tag: heute + tage,
        minute: minute.into(),
        vorher: None,
        titel: titel.into(),
    };
    assert!(desktop::termine::speichern(&[
        termin(0, 18 * 60, "Movie night"),
        termin(2, 600, "Bike service"),
        termin(8, 540, "Dentist")
    ]));
    assert!(konfig::widgets_setzen(Kachel::Uhr.bit() | Kachel::Musik.bit() | Kachel::Termin.bit()));
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    konfig::LAUTSTAERKE.store(6, Relaxed);

    // Musik: Player, Widget auf dem Desktop, Sperrbildschirm
    kern::starte_name("musik").unwrap();
    bis(|| musik::GELESEN.load(Relaxed) == 5, "Liste gelesen");
    knopf_druecken("musik", musik::K_TITEL);
    bis(|| musik::cover_nr() != 0, "Cover");
    std::thread::sleep(Duration::from_millis(1500));
    foto("music");
    knopf_druecken("musik", musik::K_SPIELEN);
    bis(|| !musik::zustand().1, "Pause");
    let pid = kern::liste().iter().find(|p| p.name == "musik").unwrap().pid;
    sys::minimieren(1, pid);
    std::thread::sleep(Duration::from_millis(1200));
    foto("desktop");
    stellen();
    desktop::sperre::sperren();
    foto("lock");
    let (x, y) = desktop::sperre::knopf_mitte(desktop::sperre::ENTSPERREN);
    let mut g = Gesten::default();
    for (t, p) in [(1000, Some((x, y))), (1080, Some((x, y))), (1140, None), (1300, None)] {
        g.schritt(t, [p, None]);
        std::thread::sleep(Duration::from_millis(40));
    }
    bis(|| !da("@sperre"), "entsperrt");
    beenden("musik");

    desktop::shell::starten("@menu");
    foto("start");
    beenden("@menu");
    kern::starte_name("kalender").unwrap();
    foto("calendar");
    beenden("kalender");
    kern::starte_name("notizen").unwrap();
    bis(|| desktop::ui::knopf_holen("notizen", notizen::K_EINTRAG + 2).is_some(), "Liste");
    std::thread::sleep(Duration::from_millis(500));
    knopf_druecken("notizen", notizen::K_EINTRAG + 2);
    foto("notes");
    beenden("notizen");
    stellen();
    kern::starte_name("uhr").unwrap();
    std::thread::sleep(Duration::from_millis(600));
    knopf_druecken("uhr", uhr::K_REITER + 2);
    std::thread::sleep(Duration::from_millis(400));
    knopf_druecken("uhr", uhr::K_T_START);
    std::thread::sleep(Duration::from_millis(2500));
    foto("timer");
    beenden("uhr");
    assert!(konfig::design_setzen(Design::Dunkel));
    std::thread::sleep(Duration::from_millis(1500));
    kern::starte_name("einstellungen").unwrap();
    std::thread::sleep(Duration::from_millis(600));
    knopf_druecken("einstellungen", desktop::einstellungen::seiten_knopf(desktop::einstellungen::Seite::Stil));
    foto("dark");
    assert!(kern::neue_abstuerze().is_empty());
}

/// Beispielbild für die Galerie: Himmel, Sonne und drei Hügelketten.
fn landschaft(i: u32) -> Vec<u8> {
    const FARBEN: [(u32, u32); 6] = [
        (0x6A85A8, 0x5D3B63),
        (0x7FA3B8, 0x34506B),
        (0x2F7BD6, 0x2E6B4F),
        (0xC8553D, 0x4A3A38),
        (0xE8A26A, 0x3F4F74),
        (0x9A8BD8, 0x7A3558),
    ];
    let (w, h, z) = (640i32, 480i32, i as f32);
    let (oben, land) = FARBEN[i as usize % FARBEN.len()];
    let misch = |a: u32, b: u32, t: f32| {
        [16, 8, 0].iter().fold(0xFF00_0000, |c, &s| {
            c | (((a >> s & 255) as f32 * (1.0 - t) + (b >> s & 255) as f32 * t) as u32) << s
        })
    };
    let sonne = (120 + (i as i32 * 157) % 400, 110 + (i as i32 * 37) % 70);
    let px: Vec<u32> = (0..w * h)
        .map(|n| {
            let (x, y) = (n % w, n / w);
            let mut c = misch(oben, 0xFFE9CF, y as f32 / 400.0);
            if (x - sonne.0).pow(2) + (y - sonne.1).pow(2) < 42 * 42 {
                c = 0xFFFF_F3D0;
            }
            for k in 0..3 {
                let f = k as f32;
                let kamm = 230.0
                    + 75.0 * f
                    + 38.0 * (x as f32 * (0.009 + 0.003 * f) + z * 1.7 + f * 2.1).sin()
                    + 14.0 * (x as f32 * 0.031 + z + f).sin();
                if y as f32 > kamm {
                    c = misch(misch(oben, land, 0.45 + 0.27 * f), 0, 0.12 * f);
                }
            }
            c
        })
        .collect();
    spatz::image::encode_png(w as usize, h as usize, &px)
}

/// Die Einzelbilder fürs README in der Auflösung des Waveshare
/// (`README_BILDER=<Ordner> cargo test -p desktop --test readme_bilder -- --ignored --exact readme_einzeln`):
/// die drei Stile mit Startmenü, Übersicht, Insel, Widgets, Schach, dunkle
/// Einstellungen. Ohne Wetter: Es stünde ein Ort darauf.
#[test]
#[ignore = "zeichnet nur Bilder"]
fn readme_einzeln() {
    use desktop::insel::{K_OEFFNEN, K_ZEILE};
    let ziel = PathBuf::from(std::env::var("README_BILDER").expect("README_BILDER"));
    let foto = |name: &str| {
        std::thread::sleep(Duration::from_millis(1500));
        let (w, h, px) = sys::foto();
        std::fs::write(ziel.join(format!("{name}.png")), spatz::image::encode_png(w, h, &px)).unwrap();
    };
    let wurzel = std::env::temp_dir().join(format!("esp32os_readme_einzeln_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    let notizen = wurzel.join("ESP32-OS/Notizen");
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::create_dir_all(&notizen).unwrap();
    std::fs::write(notizen.join("Shopping.txt"), "Shopping\nMilk, bread, coffee\n2 kg flour\n").unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nmotion=0\nschach=1;w;r1bqk2r/ppp2ppp/2np1n2/2b1p3/2B1P3/2NP1N2/PPP2PPP/R1BQK2R w KQkq - 0 6;\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::mass::display_setzen(kern::mass::Mass::ZWEI);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    for p in ["/sys", "/rd/1", "/sd0/1"] {
        kern::datei::einhaengen(p, &wurzel);
    }
    let stellen = || kern::zeit::unix_setzen(kern::zeit::utc_aus_lokal(TAG * 86400 + 10 * 3600 + 10 * 60));
    stellen();
    konfig::AKKU.store(76, Relaxed);
    desktop::shell::anwendungen_setzen(&programme());
    let termin = desktop::termine::Termin { tag: TAG, minute: 18 * 60, vorher: None, titel: "Movie night".into() };
    assert!(desktop::termine::speichern(&[termin]));
    assert!(konfig::widgets_setzen(Kachel::Uhr.bit() | Kachel::Termin.bit() | Kachel::Akku.bit()));
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(3000));
    let zu = || {
        for p in kern::liste().iter().filter(|p| !p.name.starts_with('@')) {
            kern::beende(p.pid);
        }
        bis(|| kern::liste().iter().all(|p| p.name.starts_with('@')), "alles zu");
        std::thread::sleep(Duration::from_millis(500));
    };
    for (stil, design, name) in
        [(2, Design::Hell, "kolibrios"), (0, Design::Hell, "glas"), (0, Design::Dunkel, "dunkel")]
    {
        assert!(konfig::stil_setzen(stil) && konfig::design_setzen(design));
        std::thread::sleep(Duration::from_millis(2500));
        stellen();
        foto(&format!("{name}_desktop"));
        desktop::shell::starten("@menu");
        foto(&format!("{name}_menue"));
        beenden("@menu");
    }
    kern::starte_name("einstellungen").unwrap();
    std::thread::sleep(Duration::from_millis(900));
    knopf_druecken("einstellungen", desktop::einstellungen::seiten_knopf(desktop::einstellungen::Seite::Stil));
    foto("settings-dark");
    zu();
    assert!(konfig::design_setzen(Design::Hell));
    std::thread::sleep(Duration::from_millis(2500));
    kern::starte_name("schach").unwrap();
    foto("chess");
    zu();
    // Widgets, einige gestapelt, und die Galerie mit gemalten Landschaften
    let fotos = wurzel.join("ESP32-OS/Fotos");
    std::fs::create_dir_all(&fotos).unwrap();
    for i in 0..12 {
        std::fs::write(fotos.join(format!("{i:02}.png")), landschaft(i)).unwrap();
    }
    std::fs::write(
        notizen.join("Weekend.txt"),
        "Weekend\nMilk and bread\nCoffee beans\nCable for the printer, USB-C to USB-B, at least two metres long\n",
    )
    .unwrap();
    assert!(konfig::widgets_setzen(
        [Kachel::Uhr, Kachel::Akku, Kachel::Termin, Kachel::Monat, Kachel::Notiz, Kachel::Foto]
            .iter()
            .fold(0, |b, k| b | k.bit())
    ));
    std::thread::sleep(Duration::from_millis(2500));
    foto("widgets");
    kern::starte_name("bildbetrachter").unwrap();
    std::thread::sleep(Duration::from_millis(4000));
    foto("galerie");
    zu();
    assert!(konfig::widgets_setzen(Kachel::Uhr.bit() | Kachel::Termin.bit() | Kachel::Akku.bit()));
    // Übersicht mit vier Fenstern, dann die Insel mit dem Timer
    stellen();
    kern::starte_name("uhr").unwrap();
    std::thread::sleep(Duration::from_millis(900));
    knopf_druecken("uhr", uhr::K_REITER + 2);
    std::thread::sleep(Duration::from_millis(500));
    knopf_druecken("uhr", uhr::K_T_START);
    for p in ["kalender", "rechner", "einstellungen"] {
        kern::starte_name(p).unwrap();
        std::thread::sleep(Duration::from_millis(900));
    }
    kern::starte_name("@uebersicht").unwrap();
    foto("uebersicht");
    beenden("@uebersicht");
    for p in kern::liste().iter().filter(|p| !p.name.starts_with('@')) {
        sys::minimieren(1, p.pid);
    }
    bis(|| desktop::ui::knopf_holen("@insel", K_OEFFNEN).is_some(), "Insel");
    std::thread::sleep(Duration::from_millis(800));
    knopf_druecken("@insel", K_OEFFNEN);
    bis(|| desktop::ui::knopf_holen("@inselkarte", K_ZEILE + 1).is_some(), "Karte");
    foto("insel");
    assert!(kern::neue_abstuerze().is_empty());
}
