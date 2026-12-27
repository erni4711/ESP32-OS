//! Z53-Nachweis (PC, 640×360 wie am Board): dunkles Design. In den
//! Einstellungen (Anzeige) per Touch einschalten; Fenster, Knöpfe und Text
//! der Programme werden dunkel (Kern rechnet die Farben um), kräftige
//! Farben und Bilder bleiben. Fotos einiger Programme; per Touch wieder aus.

use core::sync::atomic::Ordering::Relaxed;
use desktop::einstellungen::DESIGN;
use desktop::gesten::Gesten;
use kern::{KernAlloc, sys};
use std::path::Path;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(10), "Zeitüberschreitung: {was}; Fenster {:?}", sys::fenster_liste().iter().map(|w| w.titel.clone()).collect::<Vec<_>>());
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
        std::thread::sleep(Duration::from_millis(150));
    }
}

fn foto(name: &str) {
    std::thread::sleep(Duration::from_millis(400));
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join(format!("{name}.png")), &spatz::image::encode_png(w, h, &px));
}

fn offen(titel: &str) -> bool {
    sys::fenster_liste().iter().any(|w| w.titel == titel)
}

fn knopf(titel: &str, id: u32) -> (i32, i32) {
    kern::kern_abschnitt(|| {
        kern::fenster::mit_welt(|w| {
            let s = w.fenster_liste().into_iter().find(|f| f.titel == titel).unwrap_or_else(|| panic!("Fenster {titel}")).slot;
            let fe = w.slots[s].as_ref().unwrap().fenster.as_ref().unwrap();
            let k = fe.knoepfe.iter().find(|k| k.id == id).unwrap_or_else(|| panic!("Knopf {id} in {titel}"));
            (fe.x + k.x + k.w / 2, fe.y + k.y + k.h / 2)
        })
    })
}

fn starten(name: &str, arg: &str) {
    kern::starte_mit(desktop::PROGRAMME.iter().find(|e| e.name == name).unwrap(), arg).unwrap();
}

/// Mittlere Helligkeit eines Fensters (Arbeitsbereich ohne Titel).
fn helligkeit(titel: &str) -> u32 {
    let (bw, _, px) = sys::foto();
    let (x, y, w, h) = kern::kern_abschnitt(|| {
        kern::fenster::mit_welt(|w| {
            let s = w.fenster_liste().into_iter().find(|f| f.titel == titel).unwrap().slot;
            let fe = w.slots[s].as_ref().unwrap().fenster.as_ref().unwrap();
            (fe.x, fe.y + 60, fe.w, fe.h - 70)
        })
    });
    let mut summe = 0u64;
    let mut n = 0u64;
    for yy in (y..y + h).step_by(3) {
        for xx in (x..x + w).step_by(3) {
            let c = px[yy as usize * bw + xx as usize];
            summe += u64::from((c >> 16 & 0xFF) * 299 + (c >> 8 & 0xFF) * 587 + (c & 0xFF) * 114) / 1000;
            n += 1;
        }
    }
    (summe / n.max(1)) as u32
}

#[test]
fn dunkles_design_per_touch() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_z53_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nwidgets=0\n").unwrap();
    std::fs::write(wurzel.join("notiz.txt"), "Einkauf: Brot, Milch\nTermin 14:00\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    kern::zeit::zone_setzen(3600, true);
    kern::zeit::unix_setzen(kern::zeit::utc_aus_lokal(kern::zeit::tage_aus_datum(2026, 12, 21) * 86_400 + 7 * 3600 + 12 * 60 + 5));
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    let mut f = Finger { g: Gesten::default(), t: 1000 };

    starten("einstellungen", "style");
    bis(|| offen("Settings"), "Einstellungen");
    std::thread::sleep(Duration::from_millis(400));
    let hell = helligkeit("Settings");
    f.tippen(desktop::ui::knopf_holen("einstellungen", DESIGN + 1).expect("Dunkel"));
    bis(|| kern::dunkel::AN.load(Relaxed), "dunkel an");
    std::thread::sleep(Duration::from_millis(600));
    let dunkel = helligkeit("Settings");
    assert!(hell > 150 && dunkel < 90, "Einstellungen hell {hell}, dunkel {dunkel}");
    foto("z53_einstellungen");
    let ini = desktop::konfig::nachsehen(&wurzel.join("settings/esp32os.ini")).unwrap();
    assert!(ini.contains("dark=1"), "{ini}");
    f.tippen(knopf("Settings", 1));
    bis(|| !offen("Settings"), "Einstellungen zu");

    // Programme im dunklen Design (je ein Foto)
    for (name, arg, titel, bild) in [
        ("dateimanager", "/sys", "Files", "z53_dateimanager"),
        ("rechner", "", "Calculator", "z53_rechner"),
        ("notizen", "/sys/notiz.txt", "notiz", "z53_notizen"),
        ("kalender", "", "Calendar", "z53_kalender"),
        ("taskmanager", "", "Task manager", "z53_taskmanager"),
        ("uhr", "", "Clock", "z53_uhr"),
        ("umrechner", "", "Unit converter", "z53_umrechner"),
    ] {
        starten(name, arg);
        bis(|| sys::fenster_liste().iter().any(|w| w.titel.starts_with(titel)), titel);
        std::thread::sleep(Duration::from_millis(900));
        let t = sys::fenster_liste().into_iter().find(|w| w.titel.starts_with(titel)).unwrap().titel;
        let h = helligkeit(&t);
        foto(bild);
        assert!(h < 110, "{t}: mittlere Helligkeit {h} (dunkel erwartet)");
        f.tippen(knopf(&t, 1));
        bis(|| !sys::fenster_liste().iter().any(|w| w.titel == t), "zu");
    }

    // Startmenü (Symbole ohne hellen Saum)
    desktop::shell::starten("@menu");
    bis(|| offen("ESP32-OS"), "Startmenü");
    std::thread::sleep(Duration::from_millis(900));
    foto("z53_menue");
    desktop::shell::starten("@menu");
    bis(|| !offen("ESP32-OS"), "Startmenü zu");

    // Spiele mit festen Farben (Karten, Spielfelder) bleiben hell
    for (name, titel, bild) in [("solitaer", "Solitaire", "z53_solitaer"), ("minenfeld", "Mine Field", "z53_minenfeld"), ("paare", "Pairs", "z53_paare"), ("vier", "Four in a Row", "z53_vier"), ("malen", "Paint", "z53_malen")] {
        starten(name, "");
        bis(|| offen(titel), titel);
        std::thread::sleep(Duration::from_millis(900));
        foto(bild);
        f.tippen(knopf(titel, 1));
        bis(|| !offen(titel), "zu");
    }

    // per Touch wieder aus: wieder hell
    starten("einstellungen", "style");
    bis(|| offen("Settings"), "Einstellungen wieder");
    std::thread::sleep(Duration::from_millis(400));
    f.tippen(desktop::ui::knopf_holen("einstellungen", DESIGN).expect("Hell"));
    bis(|| !kern::dunkel::AN.load(Relaxed), "dunkel aus");
    std::thread::sleep(Duration::from_millis(600));
    let wieder = helligkeit("Settings");
    assert!(wieder > 150, "wieder hell: {wieder}");
    let ini = desktop::konfig::nachsehen(&wurzel.join("settings/esp32os.ini")).unwrap();
    assert!(ini.contains("dark=0"), "{ini}");

    // Z153: „Automatisch“ wartet mit dem Umschalten auf eine offene Frage: Das
    // Programm dahinter könnte sich sonst erst nach der Antwort neu zeichnen
    f.tippen(desktop::ui::knopf_holen("einstellungen", DESIGN + 2).expect("Automatisch"));
    bis(|| desktop::konfig::nachsehen(&wurzel.join("settings/esp32os.ini")).is_ok_and(|i| i.contains("dark=2")), "Automatisch gespeichert");
    starten("pdfbetrachter", "");
    bis(|| offen("Open file"), "Datei öffnen");
    kern::zeit::unix_setzen(kern::zeit::utc_aus_lokal(kern::zeit::tage_aus_datum(2026, 12, 21) * 86_400 + 19 * 3600 + 30 * 60));
    std::thread::sleep(Duration::from_millis(2500));
    assert!(offen("Open file") && !kern::dunkel::AN.load(Relaxed), "umgeschaltet, während eine Frage offen ist");
    f.tippen(knopf("Open file", 1));
    bis(|| kern::dunkel::AN.load(Relaxed), "nach der Antwort dunkel");

    // Von Hand umgeschaltet (Schnelleinstellungen), während ein Programm auf
    // die Antwort wartet: Sein Fenster bleibt bis dahin ganz hell, nicht hell
    // mit dunkler Titelleiste
    use desktop::einstellungen::{WERKSZUSTAND, oeffnen};
    use desktop::konfig::{Design, design_setzen};
    let _ = design_setzen(Design::Hell);
    bis(|| !kern::dunkel::AN.load(Relaxed), "hell");
    assert!(oeffnen("system") > 0);
    std::thread::sleep(Duration::from_millis(900));
    f.tippen(desktop::ui::knopf_holen("einstellungen", WERKSZUSTAND).expect("Gerät zurücksetzen"));
    bis(|| offen("Erase this device?"), "Rückfrage");
    std::thread::sleep(Duration::from_millis(600));
    let leiste = || {
        let (bw, _, px) = sys::foto();
        let y = knopf("Settings", 1).1 as usize;
        (200..350).map(|x| px[y * bw + x] >> 8 & 255).sum::<u32>() / 150
    };
    let hell = leiste();
    let _ = design_setzen(Design::Dunkel);
    bis(|| kern::dunkel::AN.load(Relaxed), "dunkel");
    std::thread::sleep(Duration::from_millis(1500));
    assert!(helligkeit("Erase this device?") < 110, "die Frage ist dunkel");
    assert!(leiste().abs_diff(hell) < 12, "Titelleiste {} statt {hell} über einem hellen Fenster", leiste());
    f.tippen(knopf("Erase this device?", 1));
    bis(|| leiste() < 90 && helligkeit("Settings") < 110, "nach der Antwort alles dunkel");
}
