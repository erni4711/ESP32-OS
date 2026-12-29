//! Z60-Nachweis (PC, 640×360): Termine im Kalender per Touch. Tag
//! antippen → Tagesansicht, „+“ → Titel und Uhrzeit über die
//! Bildschirmtastatur, Erinnerung „15 Minuten vorher“ im Menü; der Termin
//! steht in der Datei und als Punkt im Monat. Uhr kurz vor die
//! Erinnerungszeit stellen → die Taskleiste zeigt die Meldung. Löschen
//! will zwei Tipps.

use desktop::gesten::Gesten;
use desktop::kalender::{self, fensterlage, knopf_mitte, monat_zuletzt, tag_zuletzt};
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

    /// Zwei Tipps dicht nacheinander, wie ein Doppeltipp.
    fn doppelt(&mut self, p: (i32, i32)) {
        for finger in [Some(p), Some(p), None, None, Some(p), Some(p), None, None] {
            self.g.schritt(self.t, [finger, None]);
            self.t += 40;
            std::thread::sleep(Duration::from_millis(15));
        }
        self.t += 600;
        std::thread::sleep(Duration::from_millis(400));
    }

    fn wo(&self, k: u32) -> (i32, i32) {
        let ((fx, fy, ..), (x, y)) = (fensterlage(), knopf_mitte(k));
        let skin = kern::kern_abschnitt(|| kern::fenster::mit_welt(|w| w.skin.hoehe));
        (fx + 5 + x, fy + skin + y)
    }

    fn knopf(&mut self, k: u32) {
        self.tippen(self.wo(k));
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
    // (die Tastatur beginnt den Titel von selbst gross)
    tippe(&mut f, "zahnarzt");
    f.tippen(DIALOG_OK);
    bis(|| offen("Time (e.g. 14:30)"), "Dialog Uhrzeit");
    // vertippt: Der Dialog fragt nochmals
    tippe(&mut f, "99");
    f.tippen(DIALOG_OK);
    bis(|| offen("Not a time, e.g. 14:30"), "Dialog Uhrzeit, zweiter Versuch");
    tippe(&mut f, "0845");
    f.tippen(DIALOG_OK);
    bis(|| desktop::ui::knopf_mitte("kalender", 10).is_some(), "Erinnerungsmenü");
    foto("z60_erinnerung");
    f.tippen(kontext_eintrag(2));
    let datei = wurzel.join("settings/termine.txt");
    bis(|| std::fs::read_to_string(&datei).unwrap_or_default().contains("2026-12-21;08:45;15;Zahnarzt"), "Termin gespeichert");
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
    bis(|| !desktop::notify::verlauf().is_empty(), "Meldung im Verlauf");
    assert_eq!(desktop::notify::verlauf()[0].symbol, Some('A'), "mit Glocke");
    foto("z60_erinnerung_meldung");
    // nicht ein zweites Mal in derselben Minute
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(desktop::termine::GEZEIGT.load(Relaxed), vorher + 1);

    // Meldung schliesst sich nach 4 s
    bis(|| !kern::liste().iter().any(|p| p.name == "@notify" && !p.endet), "Meldung zu");
    // Ein Tipp auf den Termin fragt, was anders werden soll: nur die Uhrzeit
    f.knopf(kalender::K_TAG + 21);
    bis(|| tag_zuletzt() == 21, "Tagesansicht zum Ändern");
    f.knopf(kalender::K_TERMIN);
    bis(|| desktop::ui::knopf_mitte("kalender", 10).is_some(), "Menü zum Termin");
    foto("z_termin_menue");
    f.tippen(kontext_eintrag(1));
    bis(|| offen("Time (e.g. 14:30)"), "Dialog Uhrzeit ändern");
    tippe(&mut f, "0930");
    f.tippen(DIALOG_OK);
    bis(|| std::fs::read_to_string(&datei).unwrap_or_default().contains("2026-12-21;09:30;15;Zahnarzt"), "Termin geändert");
    assert!(!std::fs::read_to_string(&datei).unwrap().contains("08:45"), "die alte Zeit ist weg");
    bis(|| !sys::tastatur_soll().0, "Tastatur weg (2)");
    foto("z_termin_geaendert");
    // auf einen anderen Tag: im Monat antippen; abbrechen lässt alles, wie es ist
    let verschieben = |f: &mut Finger| {
        std::thread::sleep(Duration::from_millis(400));
        f.knopf(kalender::K_TERMIN);
        bis(|| desktop::ui::knopf_mitte("kalender", 10).is_some(), "Menü zum Termin");
        f.tippen(kontext_eintrag(2));
        bis(|| tag_zuletzt() == 0, "Monat zum Verschieben");
        std::thread::sleep(Duration::from_millis(400));
    };
    verschieben(&mut f);
    foto("z_termin_verschieben");
    f.knopf(kalender::K_ABBRECHEN);
    f.knopf(kalender::K_TAG + 21);
    bis(|| tag_zuletzt() == 21, "nur geöffnet");
    assert!(std::fs::read_to_string(&datei).unwrap().contains("2026-12-21;09:30;15;Zahnarzt"));
    verschieben(&mut f);
    f.knopf(kalender::K_TAG + 24);
    bis(|| std::fs::read_to_string(&datei).unwrap_or_default().contains("2026-12-24;09:30;15;Zahnarzt"), "verschoben");
    bis(|| tag_zuletzt() == 24, "der neue Tag ist offen");
    assert!(!std::fs::read_to_string(&datei).unwrap().contains("2026-12-21"), "nur noch dort");
    verschieben(&mut f);
    f.knopf(kalender::K_TAG + 21);
    bis(|| std::fs::read_to_string(&datei).unwrap_or_default().contains("2026-12-21;09:30;15;Zahnarzt"), "und zurück");
    std::thread::sleep(Duration::from_millis(300));
    f.knopf(kalender::K_MONAT);
    bis(|| tag_zuletzt() == 0, "Monatsansicht (2)");
    // Löschen: erster Tipp fragt, zweiter löscht
    f.knopf(kalender::K_TAG + 21);
    bis(|| tag_zuletzt() == 21, "Tagesansicht wieder");
    // Z172: Ein zweites Kalenderfenster hat inzwischen einen Termin gespeichert:
    // Er steht auch hier und überlebt das Löschen und einen neuen Termin
    let mut v = desktop::termine::alle();
    v.push(desktop::termine::Termin { tag: v[0].tag, minute: 600, vorher: None, titel: "Bluttest".into() });
    assert!(desktop::termine::speichern(&v));
    f.doppelt(f.wo(kalender::K_LOESCHEN));
    assert!(std::fs::read_to_string(&datei).unwrap().contains("Zahnarzt"), "ein Tipp, auch ein doppelter, löscht nicht");
    f.knopf(kalender::K_LOESCHEN);
    // (beim Ersetzen fehlt die Datei einen Augenblick)
    bis(|| std::fs::read_to_string(&datei).is_ok_and(|s| !s.contains("Zahnarzt")), "gelöscht");
    assert!(std::fs::read_to_string(&datei).unwrap().contains("Weihnachtsessen"), "anderer Termin bleibt");
    assert!(std::fs::read_to_string(&datei).unwrap().contains("Bluttest"), "Termin des anderen Fensters bleibt");
    f.knopf(kalender::K_LOESCHEN);
    std::thread::sleep(Duration::from_millis(300));
    f.knopf(kalender::K_LOESCHEN);
    bis(|| !std::fs::read_to_string(&datei).unwrap_or_default().contains("Bluttest"), "auch der gelöscht");
    foto("z60_geloescht");
    // Fünf Termine füllen den Tag: Die Meldung deckt keinen davon zu und geht
    // nach ein paar Sekunden von selbst
    let voll: Vec<_> = (0..5).map(|i| desktop::termine::Termin { tag: v[0].tag, minute: 540 + i * 60, vorher: None, titel: format!("Termin {}", i + 1) }).collect();
    assert!(desktop::termine::speichern(&voll));
    std::thread::sleep(Duration::from_millis(1500));
    f.knopf(kalender::K_LOESCHEN + 4);
    foto("z_termine_voll_meldung");
    std::thread::sleep(Duration::from_millis(6500));
    foto("z_termine_voll");
    f.knopf(kalender::K_LOESCHEN + 4);
    std::thread::sleep(Duration::from_millis(1500));
    assert!(std::fs::read_to_string(&datei).unwrap().contains("Termin 5"), "die Frage von vorhin gilt nicht mehr");
    // an einem vollen Tag ist der geänderte Termin auch am Ende zu sehen: Die
    // letzte Zeile ist er
    f.knopf(kalender::K_TERMIN);
    bis(|| desktop::ui::knopf_mitte("kalender", 10).is_some(), "Menü zu Termin 1");
    f.tippen(kontext_eintrag(1));
    bis(|| offen("Time (e.g. 14:30)"), "Dialog Uhrzeit (voller Tag)");
    let mehr: Vec<_> = (0..7).map(|i| desktop::termine::Termin { tag: v[0].tag, minute: 540 + i * 60, vorher: None, titel: format!("Termin {}", i + 1) }).collect();
    assert!(desktop::termine::speichern(&mehr));
    tippe(&mut f, "2330");
    f.tippen(DIALOG_OK);
    bis(|| std::fs::read_to_string(&datei).unwrap().contains("23:30;-;Termin 1") || !sys::tastatur_soll().0, "verschoben ans Ende");
    std::thread::sleep(Duration::from_millis(800));
    foto("z_termine_ans_ende");
    f.knopf(kalender::K_LOESCHEN + 4);
    std::thread::sleep(Duration::from_millis(500));
    f.knopf(kalender::K_LOESCHEN + 4);
    bis(|| !std::fs::read_to_string(&datei).unwrap().contains("Termin 1"), "der letzte in der Liste ist er");
    assert!(std::fs::read_to_string(&datei).unwrap().contains("Termin 7"));
    // War das Gerät aus oder lief ein Spiel, kommt die Erinnerung nachher,
    // auch Stunden später und nur einmal; nach mehr als 12 Stunden nicht mehr
    let am = |h: u32| desktop::termine::Termin { tag: v[0].tag, minute: h * 60, vorher: Some(0), titel: format!("um {h}") };
    uhr(8, 31, 0);
    std::thread::sleep(Duration::from_millis(1500));
    assert!(desktop::termine::speichern(&[am(9), am(23)]));
    std::thread::sleep(Duration::from_millis(1500));
    let vorher = desktop::termine::GEZEIGT.load(Relaxed);
    uhr(14, 20, 0);
    bis(|| desktop::termine::GEZEIGT.load(Relaxed) > vorher, "Erinnerung nachgeholt");
    std::thread::sleep(Duration::from_millis(800));
    foto("z_erinnerung_verpasst");
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(desktop::termine::GEZEIGT.load(Relaxed), vorher + 1, "nur die eine, nur einmal");
    // „1 Tag vorher“ auch nach mehr als 12 Stunden, solange der Termin noch
    // bevorsteht; ein Termin, der schon war, nicht
    uhr(8, 31, 0);
    std::thread::sleep(Duration::from_millis(1500));
    let morgen = desktop::termine::Termin { tag: v[0].tag + 1, minute: 600, vorher: Some(1440), titel: "Zug nach Bern".into() };
    assert!(desktop::termine::speichern(&[am(9), morgen.clone()]));
    std::thread::sleep(Duration::from_millis(1500));
    let vorher = desktop::termine::GEZEIGT.load(Relaxed);
    uhr(23, 0, 0);
    let t = Instant::now();
    while desktop::termine::GEZEIGT.load(Relaxed) == vorher && t.elapsed() < Duration::from_secs(4) {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(desktop::termine::speichern(&[am(9), morgen]));
    std::thread::sleep(Duration::from_millis(2500));
    assert_eq!(desktop::termine::GEZEIGT.load(Relaxed), vorher + 1, "Erinnerung an den Termin morgen, einmal; keine an den von heute früh");
    // Geht das Speichern nicht, bleibt das Getippte für den nächsten Versuch
    let neben = wurzel.join("settings/termine.txt~");
    std::fs::create_dir(&neben).unwrap();
    std::fs::write(neben.join("x"), "x").unwrap();
    let stand = std::fs::read_to_string(&datei).unwrap();
    let ok = |f: &mut Finger, dialog: &str| {
        bis(|| offen(dialog), dialog);
        std::thread::sleep(Duration::from_millis(400));
        f.tippen(DIALOG_OK);
    };
    bis(|| !kern::liste().iter().any(|p| p.name == "@notify" && !p.endet), "Meldung zu (2)");
    f.knopf(kalender::K_NEU);
    bis(|| offen("New appointment"), "Dialog Titel, ohne Platz");
    tippe(&mut f, "kino");
    ok(&mut f, "New appointment");
    bis(|| offen("Time (e.g. 14:30)"), "Dialog Uhrzeit, ohne Platz");
    tippe(&mut f, "2015");
    ok(&mut f, "Time (e.g. 14:30)");
    bis(|| desktop::ui::knopf_mitte("kalender", 10).is_some(), "Erinnerungsmenü, ohne Platz");
    f.tippen(kontext_eintrag(0));
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(std::fs::read_to_string(&datei).unwrap(), stand, "nichts gespeichert");
    foto("z_termin_ungespeichert");
    std::fs::remove_dir_all(&neben).unwrap();
    f.knopf(kalender::K_NEU);
    ok(&mut f, "New appointment");
    ok(&mut f, "Time (e.g. 14:30)");
    bis(|| desktop::ui::knopf_mitte("kalender", 10).is_some(), "Erinnerungsmenü, zweiter Versuch");
    f.tippen(kontext_eintrag(0));
    bis(|| std::fs::read_to_string(&datei).unwrap_or_default().contains("20:15;-;Kino"), "das Getippte war noch da");
    // … und danach beginnt ein neuer wieder leer
    f.knopf(kalender::K_NEU);
    ok(&mut f, "New appointment");
    std::thread::sleep(Duration::from_millis(500));
    assert!(!offen("Time (e.g. 14:30)"), "leerer Titel: kein Termin");
    // ist die Datei nicht zu lesen, überschreibt nichts die Termine
    std::fs::rename(&datei, wurzel.join("settings/weg.txt")).unwrap();
    std::fs::create_dir(&datei).unwrap();
    assert!(desktop::termine::laden().is_none(), "Lesefehler ist keine leere Liste");
    std::fs::remove_dir(&datei).unwrap();
    assert_eq!(desktop::termine::laden(), Some(vec![]), "ohne Datei leer");
}
