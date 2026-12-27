//! P5-Nachweis (PC-Teil): Energie-Seite per Touch (Bildschirm aus nach 30 s,
//! Ruhezustand nach 1 min), Werte gespeichert und nach „Neustart“ wieder da,
//! der Desktop meldet sie der Firmware (`Spiel`); „Ruhezustand“ im
//! Startmenü; Akkustand in der Taskleiste, sobald die Firmware ihn misst.
//! Das Abschalten/Aufwachen selbst prüft der Board-Lauf.

use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use desktop::einstellungen::{AUS, JETZT_SPERREN, PIN, PIN_AENDERN, RUHE, SPERREN, Seite, WERKSZUSTAND, seiten_knopf};
use desktop::sperre;
use desktop::gesten::Gesten;
use desktop::konfig;
use kern::{KernAlloc, sys};
use konsole::Spiel;
use std::path::Path;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(5), "Zeitüberschreitung: {was}; Fenster: {:?}", sys::fenster_liste().iter().map(|f| f.titel.clone()).collect::<Vec<_>>());
        std::thread::sleep(Duration::from_millis(10));
    }
}

struct Finger {
    g: Gesten,
    t: u64,
}

impl Finger {
    fn tippen(&mut self, x: i32, y: i32) {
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
        std::thread::sleep(Duration::from_millis(220));
    }
}

fn foto(name: &str) -> Vec<u32> {
    std::thread::sleep(Duration::from_millis(300));
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join(format!("{name}.png")), &spatz::image::encode_png(w, h, &px));
    px
}

/// Knopf der Einstellungen (rollt dorthin).
fn e(id: u32) -> (i32, i32) {
    desktop::ui::knopf_holen("einstellungen", id).unwrap_or_else(|| panic!("Knopf {id}"))
}

fn ini(w: &Path) -> String {
    desktop::konfig::nachsehen(&w.join("settings/esp32os.ini")).unwrap_or_default()
}

#[test]
fn energie_ruhezustand_akku() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_p5_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    let mut d = desktop::Desktop::neu(|| 0);
    assert_eq!(d.bildschirm_aus_s(), Some(120), "Standard: 2 min");
    assert_eq!(d.ruhe_nach_s(), Some(300), "Standard: 5 min");
    let mut f = Finger { g: Gesten::default(), t: 1000 };

    // Energie-Seite: Bildschirm aus nach 30 s, Ruhezustand nach 1 min
    kern::starte_name("einstellungen").unwrap();
    bis(|| sys::fenster_liste().iter().any(|f| f.titel == "Settings"), "Einstellungen");
    let (x, y) = e(seiten_knopf(Seite::Energie));
    f.tippen(x, y);
    let (x, y) = e(AUS);
    f.tippen(x, y);
    let (x, y) = e(RUHE);
    f.tippen(x, y);
    bis(|| ini(&wurzel).contains("screen_off=30") && ini(&wurzel).contains("sleep_after=60"), "gespeichert");
    foto("p5_energie");
    assert_eq!(d.bildschirm_aus_s(), Some(30));
    assert_eq!(d.ruhe_nach_s(), Some(60));
    // „Nie“ = keine Zeit
    let (x, y) = e(AUS + 5);
    f.tippen(x, y);
    bis(|| d.bildschirm_aus_s().is_none(), "nie");
    let (x, y) = e(AUS);
    f.tippen(x, y);
    bis(|| d.bildschirm_aus_s() == Some(30), "wieder 30 s");

    // Z67: „Sperren nach 3 min“ (wie Windows): Sperre an, nach 179 s ohne
    // Berührung noch nicht, nach 180 s gesperrt (Bildschirm bleibt an)
    let gesperrt = || kern::liste().iter().any(|p| p.name == "@sperre" && !p.endet);
    let (x, y) = e(SPERREN + 2);
    f.tippen(x, y);
    bis(|| ini(&wurzel).contains("lock_after=180") && ini(&wurzel).contains("lock=1"), "Sperren nach 3 min");
    foto("z67_energie");
    d.leerlauf(179);
    std::thread::sleep(Duration::from_millis(300));
    assert!(!gesperrt(), "nach 179 s noch nicht");
    d.leerlauf(180);
    bis(gesperrt, "nach 3 min gesperrt");
    foto("z67_gesperrt");
    let entsperren = || {
        let (x, y) = desktop::sperre::knopf_mitte(desktop::sperre::ENTSPERREN);
        (x, y)
    };
    let (x, y) = entsperren();
    f.tippen(x, y);
    bis(|| !gesperrt() && !desktop::sperre::GESPERRT.load(Relaxed), "entsperrt");
    // „Jetzt sperren“ auf der Seite
    let (x, y) = e(JETZT_SPERREN);
    f.tippen(x, y);
    bis(gesperrt, "jetzt gesperrt");
    let (x, y) = entsperren();
    f.tippen(x, y);
    bis(|| !gesperrt(), "wieder entsperrt");
    // „Sperren nach 3 min“ gilt auch, wenn der Bildschirm früher ausgeht
    sperre::schoner_meldung(true);
    std::thread::sleep(Duration::from_millis(500));
    assert!(!gesperrt(), "dunkel, aber noch keine 3 min");
    sperre::schoner_meldung(false);

    // PIN auf dem Ziffernfeld: zu kurz, verschieden, dann gesetzt
    let pin = |f: &mut Finger, ziffern: &[u32]| {
        std::thread::sleep(Duration::from_millis(500));
        for z in ziffern {
            let (x, y) = sperre::knopf_mitte(sperre::ZIFFER + z);
            f.tippen(x, y);
        }
        let (x, y) = sperre::knopf_mitte(sperre::OK);
        f.tippen(x, y);
        std::thread::sleep(Duration::from_millis(300));
    };
    let gesetzt = |p: &str| sperre::PIN.load(Relaxed) == sperre::pin_pruefsumme(p);
    let (x, y) = e(PIN);
    f.tippen(x, y);
    pin(&mut f, &[1, 2]);
    foto("z_pin_zu_kurz");
    pin(&mut f, &[1, 2, 3, 4]);
    pin(&mut f, &[1, 2, 3, 5]);
    foto("z_pin_verschieden");
    pin(&mut f, &[1, 2, 3, 4]);
    pin(&mut f, &[1, 2, 3, 4]);
    bis(|| gesetzt("1234"), "PIN gesetzt");
    foto("z_pin_gesetzt");
    // auch mit den Tasten einer echten Tastatur: Esc bricht ab
    let tasten = |s: &str| {
        std::thread::sleep(Duration::from_millis(500));
        s.bytes().for_each(|c| sys::eingabe::taste(u32::from(c) << 8));
        std::thread::sleep(Duration::from_millis(300));
    };
    let (x, y) = e(PIN_AENDERN);
    f.tippen(x, y);
    tasten("1234\r");
    tasten("2468\r");
    tasten("2468\r");
    bis(|| gesetzt("2468"), "PIN mit Tasten geändert");
    f.tippen(x, y);
    tasten("2468\r");
    tasten("1234\r");
    tasten("\x1b");
    assert!(gesetzt("2468"), "Esc bricht ab");
    f.tippen(x, y);
    for p in ["2468", "1234", "1234"] {
        tasten(&format!("{p}\r"));
    }
    bis(|| gesetzt("1234"), "PIN wieder wie vorher");
    // ändern und entfernen nur mit der jetzigen
    let (x, y) = e(PIN_AENDERN);
    f.tippen(x, y);
    pin(&mut f, &[9, 9, 9, 9]);
    assert!(gesetzt("1234"));
    pin(&mut f, &[1, 2, 3, 4]);
    pin(&mut f, &[5, 6, 7, 8]);
    pin(&mut f, &[5, 6, 7, 8]);
    bis(|| gesetzt("5678"), "PIN geändert");
    let (x, y) = e(PIN);
    f.tippen(x, y);
    std::thread::sleep(Duration::from_millis(500));
    let (x, y) = sperre::knopf_mitte(22);
    f.tippen(x, y);
    assert!(gesetzt("5678"), "abgebrochen: PIN bleibt");
    let (x, y) = e(PIN);
    f.tippen(x, y);
    pin(&mut f, &[5, 6, 7, 8]);
    bis(|| sperre::PIN.load(Relaxed) == 0, "PIN entfernt");

    // Werkszustand: erst nach der Rückfrage
    static WERK: AtomicU32 = AtomicU32::new(0);
    desktop::shell::haken_setzen(desktop::shell::Haken { neustart: || {}, werkszustand: || _ = WERK.fetch_add(1, Relaxed), spiel: |_| {} });
    let (x, y) = e(seiten_knopf(Seite::System));
    f.tippen(x, y);
    // (ans Ende der Seite wischen)
    for i in 0..=12 {
        f.g.schritt(f.t, [Some((420, 280 - 18 * i)), None]);
        f.t += 20;
        std::thread::sleep(Duration::from_millis(20));
    }
    f.g.schritt(f.t, [None, None]);
    f.t += 700;
    std::thread::sleep(Duration::from_millis(900));
    foto("z_werkszustand");
    for (taste, wie_oft) in [(3, 0), (2, 1)] {
        let (x, y) = e(WERKSZUSTAND);
        f.tippen(x, y);
        std::thread::sleep(Duration::from_millis(500));
        if taste == 2 {
            foto("z_werkszustand_frage");
        }
        let (x, y) = e(taste);
        f.tippen(x, y);
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(WERK.load(Relaxed), wie_oft);
    }
    // Mit PIN kommt vor der Rückfrage das Ziffernfeld, in jedem Stil
    assert!(konfig::pin_setzen(Some("1234")));
    let gefragt = || sys::fenster_liste().iter().any(|f| f.titel == "Erase this device?");
    for stil in kern::thema::REIHE {
        kern::thema::STIL.store(stil, Relaxed);
        sys::alle_neu_zeichnen();
        std::thread::sleep(Duration::from_millis(500));
        let (x, y) = e(WERKSZUSTAND);
        f.tippen(x, y);
        std::thread::sleep(Duration::from_millis(500));
        assert!(!gefragt(), "Stil {stil}: Rückfrage ohne PIN");
        tasten("\x1b");
        // (die Meldung vom letzten Mal ist weg, die Seite kürzer)
        let (x, y) = e(WERKSZUSTAND);
        f.tippen(x, y);
        tasten("1234\r");
        bis(gefragt, "Rückfrage nach der PIN");
        // (so lange gilt ein Tipp noch der Taste davor)
        std::thread::sleep(Duration::from_millis(500));
        let (x, y) = e(2);
        f.tippen(x, y);
        bis(|| WERK.swap(1, Relaxed) == 2, "mit PIN gelöscht");
    }
    kern::thema::STIL.store(kern::thema::GLAS, Relaxed);
    assert!(konfig::pin_setzen(None));
    sys::alle_neu_zeichnen();
    std::thread::sleep(Duration::from_millis(500));
    let (x, y) = e(seiten_knopf(Seite::Energie));
    f.tippen(x, y);
    // „Aus“: keine Sperre nach Zeit mehr
    let (x, y) = e(SPERREN);
    f.tippen(x, y);
    bis(|| ini(&wurzel).contains("lock=0"), "Sperre aus");
    d.leerlauf(10_000);
    std::thread::sleep(Duration::from_millis(300));
    assert!(!gesperrt(), "aus: nie gesperrt");
    f.tippen(640 - 5 - 30, 24);
    bis(|| !sys::fenster_liste().iter().any(|f| f.titel == "Settings"), "zu");

    // „Neustart“: Werte aus der ini
    konfig::BILDSCHIRM_AUS.store(999, Relaxed);
    konfig::RUHE_NACH.store(999, Relaxed);
    konfig::laden();
    assert_eq!((d.bildschirm_aus_s(), d.ruhe_nach_s()), (Some(30), Some(60)));

    // Startmenü → „Sleep“: die Firmware erhält einmal „Ruhe jetzt“
    f.tippen(40, 360 - 20);
    bis(|| sys::fenster_liste().iter().any(|f| f.titel == "ESP32-OS"), "Startmenü");
    foto("p5_menue");
    let (x, y) = desktop::shell::menue_eintrag_mitte("@ruhe").unwrap();
    f.tippen(x, y);
    bis(|| konfig::RUHE_JETZT.load(Relaxed), "Ruhe gewünscht");
    assert!(d.ruhe_jetzt(), "einmal true");
    assert!(!d.ruhe_jetzt(), "danach false");

    // Z67: Startmenü → System... → „Sperren“ (auch mit Sperre aus)
    let gesperrt = || kern::liste().iter().any(|p| p.name == "@sperre" && !p.endet);
    f.tippen(40, 360 - 20);
    bis(|| sys::fenster_liste().iter().any(|f| f.titel == "ESP32-OS"), "Startmenü");
    let (x, y) = desktop::shell::menue_eintrag_mitte("@system").unwrap();
    f.tippen(x, y);
    std::thread::sleep(Duration::from_millis(500));
    foto("z67_menue");
    let (x, y) = desktop::shell::menue_eintrag_mitte_in("system", "@sperren").expect("Sperren im Menü");
    f.tippen(x, y);
    bis(gesperrt, "über das Startmenü gesperrt");
    let (x, y) = desktop::sperre::knopf_mitte(desktop::sperre::ENTSPERREN);
    f.tippen(x, y);
    bis(|| !gesperrt(), "entsperrt");

    // Akkustand in der Taskleiste (Firmware mit Spannungsteiler)
    let ohne = foto("p5_leiste_ohne_akku");
    d.akku(Some(76));
    std::thread::sleep(Duration::from_millis(800));
    let mit = foto("p5_leiste_akku");
    // Taskleiste ohne die Uhr (rechte 60 px), sonst stört ein Minutenwechsel
    let leiste = |px: &[u32]| px[(360 - 48) * 640..].iter().enumerate().filter(|(i, _)| i % 640 < 580).map(|(_, p)| *p).collect::<Vec<_>>();
    assert_ne!(leiste(&ohne), leiste(&mit), "Akkuanzeige erscheint");
    // unter 20 % und unter 10 % je eine Warnung, dazwischen keine
    let warnungen = || desktop::notify::verlauf().iter().filter(|e| e.titel == "Battery low").count();
    for (stand, soll) in [(21, 0), (19, 1), (12, 1), (20, 1), (9, 2), (30, 2), (15, 3)] {
        d.akku(Some(stand));
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!(warnungen(), soll, "{stand} %");
        if stand == 9 {
            foto("z_akku_schwach");
        }
        // sie bleibt stehen, bis er geladen ist (sonst stünde „9 %“ noch da,
        // wenn er voll ist, und beim nächsten Mal käme eine zweite dazu)
        let steht = kern::liste().iter().any(|p| p.name == "@notify" && !p.endet);
        assert!(steht || stand != 9, "Warnung bei 9 %");
        assert!(!steht || stand != 30, "Warnung noch da bei 30 %");
    }
    kern::liste().iter().filter(|p| p.name == "@notify").for_each(|p| _ = kern::beende(p.pid));
    d.akku(None);
    std::thread::sleep(Duration::from_millis(800));
    assert_eq!(leiste(&foto("p5_leiste_wieder_ohne")), leiste(&ohne), "ohne Messung keine Anzeige");
}
