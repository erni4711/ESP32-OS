//! Z55-Nachweis (PC, 640×360 wie am Board): Desktop anordnen wie bei
//! Android. Langer Druck auf ein Symbol → „Desktop anordnen“; dann zieht
//! der Finger Symbole und Widgets in andere Zellen, die übrigen Symbole
//! rücken nach. Tippen beendet den Modus; die Lage steht in der
//! Konfiguration und gilt nach einem Neustart des Desktops wieder.

use core::sync::atomic::Ordering::Relaxed;
use desktop::anordnung::{SPALTEN, X0, Y0, ZH, ZW};
use desktop::gesten::Gesten;
use desktop::widgets::Kachel;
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
    fn halten(&mut self, (x, y): (i32, i32), ms: u64) {
        let mut d = 0;
        while d <= ms {
            self.g.schritt(self.t + d, [Some((x, y)), None]);
            d += 50;
            std::thread::sleep(Duration::from_millis(5));
        }
        self.t += ms + 50;
        self.g.schritt(self.t, [None, None]);
        std::thread::sleep(Duration::from_millis(60));
        self.t += 100;
        self.g.schritt(self.t, [None, None]);
        self.t += 600;
        std::thread::sleep(Duration::from_millis(200));
    }
    fn tippen(&mut self, p: (i32, i32)) {
        self.halten(p, 80);
    }
    /// Finger aufsetzen, in Schritten nach `b` ziehen, loslassen.
    fn ziehen(&mut self, a: (i32, i32), b: (i32, i32)) {
        let n = 12;
        for i in 0..=n {
            let p = (a.0 + (b.0 - a.0) * i / n, a.1 + (b.1 - a.1) * i / n);
            self.g.schritt(self.t, [Some(p), None]);
            self.t += 30;
            std::thread::sleep(Duration::from_millis(40));
        }
        self.g.schritt(self.t, [None, None]);
        self.t += 100;
        std::thread::sleep(Duration::from_millis(60));
        self.g.schritt(self.t, [None, None]);
        self.t += 600;
        std::thread::sleep(Duration::from_millis(400));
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

/// Mitte der Zelle (Spalte, Zeile).
fn zelle(c: i32, r: i32) -> (i32, i32) {
    (X0 + c * ZW + ZW / 2, Y0 + r * ZH + ZH / 2)
}

/// Kontextmenü des Desktops: Mitte von Eintrag `i`.
fn menue_eintrag(i: i32) -> (i32, i32) {
    desktop::ui::knopf_holen("@icon", 10 + i as u32).expect("Kontextmenü")
}

fn ini(wurzel: &Path) -> String {
    desktop::konfig::nachsehen(&wurzel.join("settings/esp32os.ini")).unwrap()
}

fn anordnen_beginnen(f: &mut Finger, programm: &str) {
    f.halten(desktop::shell::symbol_mitte(programm).expect("Symbol"), 700);
    std::thread::sleep(Duration::from_millis(300));
    f.tippen(menue_eintrag(1));
    bis(|| desktop::shell::ORDNEN.load(Relaxed), "Modus Anordnen");
    std::thread::sleep(Duration::from_millis(400));
}

#[test]
fn desktop_anordnen_per_touch() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_z55_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    // nur das Uhr-Widget (wie am Board, ohne Akku/Wetter)
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nwidgets=1\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    kern::zeit::zone_setzen(3600, true);
    kern::zeit::unix_setzen(kern::zeit::utc_aus_lokal(kern::zeit::tage_aus_datum(2026, 12, 21) * 86_400 + 8 * 3600 + 30 * 60 + 5));
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    let mut f = Finger { g: Gesten::default(), t: 1000 };

    // Raster 6 × 4: Uhr-Widget rechts oben (Spalten 4–5), Symbole spaltenweise
    assert_eq!(desktop::shell::widget_mitte(Kachel::Uhr), Some((X0 + 5 * ZW, zelle(0, 0).1)));
    assert_eq!(desktop::shell::symbol_mitte("info"), Some(zelle(0, 0)));
    assert_eq!(desktop::shell::symbol_mitte("dateimanager"), Some(zelle(0, 1)));
    foto("z55_desktop");

    // Langer Druck auf „Info“ → Kontextmenü mit „Desktop anordnen“
    f.halten(desktop::shell::symbol_mitte("info").unwrap(), 700);
    std::thread::sleep(Duration::from_millis(300));
    foto("z55_kontextmenue");
    // ein Tipp auf den Startknopf schliesst es: Es läge sonst über dem
    // Startmenü
    let menues = || kern::fenster::mit_welt(|w| w.slots.iter().flatten().filter(|f| f.klappe && f.fenster.is_some()).map(|f| f.name.clone()).collect::<Vec<_>>());
    assert_eq!(menues(), ["@icon"]);
    f.tippen((24, 340));
    bis(|| menues() == ["@menu"], "nur noch das Startmenü");
    f.tippen((24, 340));
    bis(|| menues().is_empty(), "Startmenü zu");
    f.halten(desktop::shell::symbol_mitte("info").unwrap(), 700);
    std::thread::sleep(Duration::from_millis(300));
    f.tippen(menue_eintrag(1));
    bis(|| desktop::shell::ORDNEN.load(Relaxed), "Modus Anordnen");
    foto("z55_anordnen");
    // Meldung schliessen lassen wir offen – sie liegt rechts oben

    // „Info“ an den Rand von „Rechner“ (2. Spalte oben) ziehen: die beiden
    // tauschen (mitten darauf gäbe es einen Ordner, siehe `ordner.rs`)
    let rechner = desktop::shell::symbol_mitte("rechner").unwrap();
    assert_eq!(rechner, zelle(1, 0));
    f.ziehen(zelle(0, 0), (zelle(1, 0).0 - 42, zelle(1, 0).1));
    assert!(desktop::shell::ORDNEN.load(Relaxed), "Ziehen beendet den Modus nicht");
    bis(|| ini(&wurzel).contains("layout="), "Lage gespeichert");
    assert_eq!(desktop::shell::symbol_mitte("info"), Some(zelle(1, 0)));
    assert_eq!(desktop::shell::symbol_mitte("rechner"), Some(zelle(0, 0)));

    // Uhr-Widget nach links unten ziehen (am linken Teil anfassen): die
    // Symbole dort rücken in freie Zellen
    let vorher: Vec<_> = desktop::anwendungen().iter().filter(|a| a.auf_desktop).map(|a| a.programm).collect();
    f.ziehen((X0 + 4 * ZW + 20, zelle(0, 0).1), (X0 + 20, zelle(0, 3).1));
    assert_eq!(desktop::shell::widget_mitte(Kachel::Uhr), Some((X0 + ZW, zelle(0, 3).1)));
    foto("z55_verschoben");
    // kein Symbol verloren, keine Zelle doppelt
    let mut belegt = std::collections::HashSet::new();
    for p in &vorher {
        let m = desktop::shell::symbol_mitte(p).unwrap_or_else(|| panic!("{p} fehlt"));
        let z = ((m.0 - X0) / ZW, (m.1 - Y0) / ZH);
        assert!(z.0 < SPALTEN && belegt.insert(z), "{p} in Zelle {z:?} doppelt");
        assert!(!(z.1 == 3 && z.0 <= 1), "{p} unter dem Widget");
    }

    // über den Rand: Widget nach ganz rechts geht nicht (bleibt)
    f.ziehen((X0 + ZW + 20, zelle(0, 3).1), (X0 + 5 * ZW + 20, zelle(0, 3).1));
    assert_eq!(desktop::shell::widget_mitte(Kachel::Uhr), Some((X0 + 5 * ZW, zelle(0, 3).1)), "rechter Rand: Spalten 4–5");

    // Der Lautstärkeregler der Schnelleinstellungen liegt über der Uhr:
    // Dort zu ziehen verschiebt sie nicht
    let schnell = || kern::liste().iter().any(|p| p.name == "@schnell" && !p.endet);
    let laut = desktop::konfig::LAUTSTAERKE.load(Relaxed);
    kern::starte_name("@schnell").unwrap();
    bis(|| schnell() && desktop::ui::knopf_holen("@schnell", 2).is_some(), "Schnelleinstellungen");
    std::thread::sleep(Duration::from_millis(500));
    f.ziehen((600, 260), (600, 160));
    assert_ne!(desktop::konfig::LAUTSTAERKE.load(Relaxed), laut, "der Regler ging mit");
    assert_eq!(desktop::shell::widget_mitte(Kachel::Uhr), Some((X0 + 5 * ZW, zelle(0, 3).1)), "die Uhr darunter bleibt");
    kern::starte_name("@schnell").unwrap();
    bis(|| !schnell(), "Schnelleinstellungen zu");
    assert!(desktop::shell::ORDNEN.load(Relaxed));

    // Review Z55: Wetter bis über die Taskleiste ziehen – das Loslassen
    // kommt beim Desktop nicht an; der nächste Tipp schliesst den Zug ab
    // (Wetter landet in der letzten Zelle, Würfelwelt tauscht) und beendet
    assert_eq!(desktop::shell::symbol_mitte("@spiel_wuerfelwelt"), Some(zelle(2, 3)));
    f.ziehen(zelle(2, 0), (zelle(2, 0).0 + 42, 340));
    assert!(desktop::shell::ORDNEN.load(Relaxed));
    // Tippen beendet den Modus; Symbole starten wieder
    f.tippen(zelle(0, 0));
    bis(|| !desktop::shell::ORDNEN.load(Relaxed), "Modus beendet");
    assert!(!offen("Calculator"), "Tippen im Modus startet nichts");
    std::thread::sleep(Duration::from_millis(300));
    foto("z55_fertig");
    // nach dem Ende alles wie im Modus: auch Programme mit „@“ im Namen
    assert_eq!(desktop::shell::symbol_mitte("@spiel_doom"), Some(zelle(3, 0)));
    assert_eq!(desktop::shell::symbol_mitte("notizen"), Some(zelle(3, 2)));
    let lage = ini(&wurzel);
    assert!(lage.contains("rechner@0,0") && lage.contains("info@1,0") && lage.contains("w:clock@4,3"), "{lage}");
    assert!(lage.contains("wetter@2,3") && lage.contains("@spiel_wuerfelwelt@2,0"), "{lage}");
    f.tippen(desktop::shell::symbol_mitte("rechner").unwrap());
    bis(|| offen("Calculator"), "Rechner startet");

    // Widget lang drücken: „Widget entfernen“
    kern::liste().iter().filter(|p| p.name == "rechner").for_each(|p| _ = kern::beende(p.pid));
    std::thread::sleep(Duration::from_millis(600));
    let w = desktop::shell::widget_mitte(Kachel::Uhr).unwrap();
    f.halten(w, 700);
    std::thread::sleep(Duration::from_millis(400));
    foto("z_widget_menue");
    let menue = ["Open", "Arrange desktop", "Remove widget", "Cancel"];
    f.tippen(kolibri::dialog::kontextmenue_mitte(w.0, w.1, &menue, 2));
    bis(|| desktop::shell::widget_mitte(Kachel::Uhr).is_none(), "Widget entfernt");
    // (die Mitteilung dazu läge sonst da, wo gleich der Finger ansetzt)
    let mitteilung = || kern::liste().iter().any(|p| p.name == "@notify" && !p.endet);
    bis(mitteilung, "Mitteilung");
    bis(|| !mitteilung(), "Mitteilung weg");

    // Z92: Monatsblatt zwischen gespeicherten Symbolen: es erscheint, zwei
    // Zeilen hoch. An der unteren Hälfte angefasst folgt es dem Finger
    // (Review 22.12.: rutschte sonst eine Zeile tiefer)
    kern::liste().iter().filter(|p| p.name == "rechner").for_each(|p| {
        kern::beende(p.pid);
    });
    desktop::widgets::AN.store(Kachel::Uhr.bit() | Kachel::Monat.bit(), Relaxed);
    bis(|| desktop::shell::widget_mitte(Kachel::Monat).is_some(), "Monatsblatt");
    std::thread::sleep(Duration::from_millis(1200));
    let mitte = |c: i32, r: i32| Some((X0 + (c + 1) * ZW, Y0 + (r + 1) * ZH));
    assert_eq!(desktop::shell::widget_mitte(Kachel::Monat), mitte(4, 0));
    f.halten(zelle(3, 3), 700);
    std::thread::sleep(Duration::from_millis(300));
    f.tippen(menue_eintrag(if desktop::ui::knopf_holen("@icon", 13).is_some() { 1 } else { 0 }));
    bis(|| desktop::shell::ORDNEN.load(Relaxed), "Modus Anordnen");
    std::thread::sleep(Duration::from_millis(400));
    f.ziehen(zelle(4, 1), zelle(2, 1));
    assert_eq!(desktop::shell::widget_mitte(Kachel::Monat), mitte(2, 0), "bleibt in den Zeilen 0–1");
    f.ziehen(zelle(3, 0), zelle(3, 3));
    assert_eq!(desktop::shell::widget_mitte(Kachel::Monat), mitte(2, 2), "nicht über den unteren Rand");
    f.ziehen(zelle(2, 3), zelle(0, 3));
    assert_eq!(desktop::shell::widget_mitte(Kachel::Monat), mitte(0, 2));
    for p in &vorher {
        let m = desktop::shell::symbol_mitte(p).unwrap_or_else(|| panic!("{p} fehlt"));
        let z = ((m.0 - X0) / ZW, (m.1 - Y0) / ZH);
        assert!(!(z.0 <= 1 && z.1 >= 2), "{p} unter dem Monatsblatt");
    }
    foto("z92_verschoben");
    // Im Modus geht ein Widget weg und kommt wieder (Einstellungen über die
    // Taskleiste): Es verschwindet und erscheint gleich, nicht erst am Ende
    let monat = || {
        let (w, _, px) = sys::foto();
        (Y0 + 2 * ZH..Y0 + 4 * ZH).flat_map(|y| px[y as usize * w + X0 as usize..][..2 * ZW as usize].to_vec()).collect::<Vec<u32>>()
    };
    let da = monat();
    let anders = |b: &[u32]| b.iter().zip(&da).filter(|(a, b)| a != b).count();
    assert!(desktop::konfig::widgets_setzen(Kachel::Uhr.bit()));
    bis(|| anders(&monat()) > 2000, "Monatsblatt verschwindet im Modus");
    // … ein ganz neues, das beim Beginn des Modus nicht dabei war, erscheint
    std::thread::sleep(Duration::from_millis(600));
    let vor = sys::foto().2;
    assert!(desktop::konfig::widgets_setzen(Kachel::Uhr.bit() | Kachel::Wetter.bit()));
    bis(|| desktop::shell::widget_mitte(Kachel::Wetter).is_some(), "Platz für das Wetter");
    let (mx, my) = desktop::shell::widget_mitte(Kachel::Wetter).unwrap();
    let neu = || {
        let (w, _, px) = sys::foto();
        (my - ZH / 3..my + ZH / 3).flat_map(|y| (mx - ZW * 3 / 4..mx + ZW * 3 / 4).map(move |x| y as usize * w + x as usize)).filter(|&i| px[i] != vor[i]).count()
    };
    bis(|| neu() > 500, "neues Widget erscheint im Modus");
    assert!(desktop::shell::ORDNEN.load(Relaxed), "Modus läuft weiter");
    assert!(desktop::konfig::widgets_setzen(Kachel::Uhr.bit() | Kachel::Monat.bit()));
    bis(|| anders(&monat()) == 0, "Monatsblatt ist im Modus wieder da");
    // Modus beenden: ein Tipp auf eine leere Zelle
    let leer = (0..SPALTEN).flat_map(|c| (0..4).map(move |r| zelle(c, r))).find(|&q| sys::eingabe::zeichenflaeche_bei(q.0, q.1) && vorher.iter().all(|p| desktop::shell::symbol_mitte(p) != Some(q)) && q.1 < zelle(0, 2).1 && q.0 < zelle(4, 0).0);
    if let Some(q) = leer {
        f.tippen(q);
        bis(|| !desktop::shell::ORDNEN.load(Relaxed), "Modus beendet");
    }

    // ohne Widgets bleibt die gespeicherte Lage (neues Raster)
    desktop::widgets::AN.store(0, Relaxed);
    std::thread::sleep(Duration::from_millis(1500));
    assert!(desktop::shell::symbol_mitte("rechner").is_some());
    assert_eq!(desktop::shell::widget_mitte(Kachel::Uhr), None);
    let _ = anordnen_beginnen;
}
