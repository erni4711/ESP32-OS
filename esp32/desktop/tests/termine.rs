//! Z60-Nachweis (PC, 640×360): Termine im Kalender per Touch. Tag
//! antippen → Tagesansicht, „+“ → Titel und Uhrzeit über die
//! Bildschirmtastatur, Erinnerung „15 Minuten vorher“ im Menü; der Termin
//! steht in der Datei und als Punkt im Monat. Uhr kurz vor die
//! Erinnerungszeit stellen → die Taskleiste zeigt die Meldung. Löschen
//! will zwei Tipps.

use desktop::gesten::Gesten;
use desktop::kalender::{self, FX, FY, knopf_mitte, monat_zuletzt, tag_zuletzt};
use desktop::tastatur::tastenmitte;
use kern::{KernAlloc, sys};
use std::path::Path;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(15), "Zeitüberschreitung: {was}; Fenster {:?}", sys::fenster_liste().iter().map(|w| w.titel.clone()).collect::<Vec<_>>());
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

    fn knopf(&mut self, k: u32) {
        let (x, y) = knopf_mitte(k);
        let skin = kern::kern_abschnitt(|| kern::fenster::mit_welt(|w| w.skin.hoehe));
        self.tippen((FX + 5 + x, FY + skin + y));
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

fn tippe(f: &mut Finger, text: &str) {
    bis(|| sys::tastatur_soll().0, "Tastatur erscheint");
    std::thread::sleep(Duration::from_millis(300));
    let oben = desktop::tastatur::oben();
    for c in text.chars() {
        let (ebene, x, y) = tastenmitte(c, 640).unwrap_or_else(|| panic!("keine Taste für {c}"));
        assert_eq!(ebene, "normal", "{c}");
        f.tippen((x, oben + y));
    }
}

const DIALOG_OK: (i32, i32) = (20 + 5 + 380 + 45, 48 + 3 + 21);

fn kontext_eintrag(i: u32) -> (i32, i32) {
    desktop::ui::knopf_holen("kalender", 10 + i).expect("Kontextmenü")
}

/// Lokale Zeit stellen (21.12.2026 hh:mm:ss).
fn uhr(h: i64, m: i64, s: i64) {
    let tag = kern::zeit::tage_aus_datum(2026, 12, 21) * 86_400;
    let lokal = tag + h * 3600 + m * 60 + s;
    kern::zeit::unix_setzen(lokal - (kern::zeit::lokal(lokal) - lokal));
}

#[test]
fn termine_per_touch() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_z60_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nwidgets=0\n").unwrap();
    // ein Termin ist schon da (morgen, ohne Erinnerung)
    std::fs::write(wurzel.join("settings/termine.txt"), "2026-12-22;10:00;-;Weihnachtsessen\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    uhr(8, 0, 0);
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    let mut f = Finger { g: Gesten::default(), t: 1000 };

    desktop::shell::starten("kalender");
    bis(|| monat_zuletzt() == (2026, 12), "Dezember");
    // Tag 21 antippen
    f.knopf(kalender::K_TAG + 21);
    bis(|| tag_zuletzt() == 21, "Tagesansicht 21.");
    foto("z60_tag_leer");

    // „+“: Titel, Uhrzeit, Erinnerung
    f.knopf(kalender::K_NEU);
    bis(|| offen("New appointment"), "Dialog Titel");
    tippe(&mut f, "zahnarzt");
    f.tippen(DIALOG_OK);
    bis(|| offen("Time (e.g. 14:30)"), "Dialog Uhrzeit");
    tippe(&mut f, "0845");
    f.tippen(DIALOG_OK);
    bis(|| desktop::ui::knopf_mitte("kalender", 10).is_some(), "Erinnerungsmenü");
    foto("z60_erinnerung");
    f.tippen(kontext_eintrag(2));
    let datei = wurzel.join("settings/termine.txt");
    bis(|| std::fs::read_to_string(&datei).unwrap_or_default().contains("2026-12-21;08:45;15;zahnarzt"), "Termin gespeichert");
    bis(|| !sys::tastatur_soll().0, "Tastatur weg");
    foto("z60_tag");

    // zurück zum Monat: Punkte am 21. und 22.
    f.knopf(kalender::K_MONAT);
    bis(|| tag_zuletzt() == 0, "Monatsansicht");
    foto("z60_monat");

    // Uhr auf 08:29:58 → um 08:30 meldet die Taskleiste den Termin
    let vorher = desktop::termine::GEZEIGT.load(Relaxed);
    uhr(8, 29, 58);
    bis(|| desktop::termine::GEZEIGT.load(Relaxed) > vorher, "Erinnerung");
    bis(|| kern::liste().iter().any(|p| p.name == "@notify" && !p.endet), "Meldung offen");
    assert!(desktop::termine::wach(), "Bildschirm bleibt wach");
    foto("z60_erinnerung_meldung");
    // nicht ein zweites Mal in derselben Minute
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(desktop::termine::GEZEIGT.load(Relaxed), vorher + 1);

    // Meldung schliesst sich nach 4 s
    bis(|| !kern::liste().iter().any(|p| p.name == "@notify" && !p.endet), "Meldung zu");
    // Löschen: erster Tipp fragt, zweiter löscht
    f.knopf(kalender::K_TAG + 21);
    bis(|| tag_zuletzt() == 21, "Tagesansicht wieder");
    // Z172: Ein zweites Kalenderfenster hat inzwischen einen Termin gespeichert:
    // Er steht auch hier und überlebt das Löschen und einen neuen Termin
    let mut v = desktop::termine::alle();
    v.push(desktop::termine::Termin { tag: v[0].tag, minute: 600, vorher: None, titel: "Bluttest".into() });
    assert!(desktop::termine::speichern(&v));
    f.knopf(kalender::K_LOESCHEN);
    std::thread::sleep(Duration::from_millis(300));
    assert!(std::fs::read_to_string(&datei).unwrap().contains("zahnarzt"), "erster Tipp löscht nicht");
    f.knopf(kalender::K_LOESCHEN);
    bis(|| !std::fs::read_to_string(&datei).unwrap_or_default().contains("zahnarzt"), "gelöscht");
    assert!(std::fs::read_to_string(&datei).unwrap().contains("Weihnachtsessen"), "anderer Termin bleibt");
    assert!(std::fs::read_to_string(&datei).unwrap().contains("Bluttest"), "Termin des anderen Fensters bleibt");
    f.knopf(kalender::K_LOESCHEN);
    std::thread::sleep(Duration::from_millis(300));
    f.knopf(kalender::K_LOESCHEN);
    bis(|| !std::fs::read_to_string(&datei).unwrap_or_default().contains("Bluttest"), "auch der gelöscht");
    foto("z60_geloescht");
    // ist die Datei nicht zu lesen, überschreibt nichts die Termine
    std::fs::rename(&datei, wurzel.join("settings/weg.txt")).unwrap();
    std::fs::create_dir(&datei).unwrap();
    assert!(desktop::termine::laden().is_none(), "Lesefehler ist keine leere Liste");
    std::fs::remove_dir(&datei).unwrap();
    assert_eq!(desktop::termine::laden(), Some(vec![]), "ohne Datei leer");
}
