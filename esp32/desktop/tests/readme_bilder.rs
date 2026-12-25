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

/// ID3v2.3 vor eine MP3-Datei setzen.
fn mit_id3(ton: &[u8], titel: &str, cover: &[u8]) -> Vec<u8> {
    let mut r = Vec::new();
    for (name, inhalt) in [("TIT2", [b"\0", titel.as_bytes()].concat()), ("TPE1", b"\0The Test Orchestra".to_vec()), ("TALB", b"\0Winter Walks".to_vec()), ("APIC", [b"\0image/jpeg\0\x03\0".as_slice(), cover].concat())] {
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
    let wurzel = std::env::temp_dir().join("esp32os_readme");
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
    for (i, t) in ["Morning by the Lake", "First Snow", "Lanterns", "The Long Way Home", "Quiet Harbour"].iter().enumerate() {
        std::fs::write(musik_dir.join(format!("{:02}.mp3", i + 1)), mit_id3(&ton, t, &cover)).unwrap();
    }
    for (n, t) in [("Ideas", "Ideas\nBirdhouse for the balcony\nRepair the old lamp"), ("Packing list", "Packing list\nTent, sleeping bag, torch"), ("Shopping", "Shopping\nMilk, bread, coffee\n2 kg flour\n")] {
        let p = notiz_dir.join(format!("{n}.txt"));
        std::fs::write(&p, t).unwrap();
        std::fs::File::options().write(true).open(&p).unwrap().set_modified(std::time::UNIX_EPOCH + Duration::from_secs(TAG as u64 * 86400 + 9 * 3600)).unwrap();
    }

    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &sys_dir);
    kern::datei::einhaengen("/rd/1", &sys_dir);
    kern::datei::einhaengen("/sd0/1", &sd);
    let heute = TAG;
    assert_eq!(heute, kern::zeit::tage_aus_datum(2026, 12, 21));
    let stellen = || kern::zeit::unix_setzen(kern::zeit::utc_aus_lokal(heute * 86400 + 10 * 3600 + 10 * 60));
    stellen();
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    std::thread::spawn(|| {
        loop {
            kern::ton::dazumischen(&mut [0i16; 512]);
            std::thread::sleep(Duration::from_micros(11_600));
        }
    });
    let termin = |tage: i64, minute: u16, titel: &str| desktop::termine::Termin { tag: heute + tage, minute: minute.into(), vorher: None, titel: titel.into() };
    assert!(desktop::termine::speichern(&[termin(0, 18 * 60, "Movie night"), termin(2, 600, "Bike service"), termin(8, 540, "Dentist")]));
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
