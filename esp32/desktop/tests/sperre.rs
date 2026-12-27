//! Z51-Nachweis (PC, 640×360 wie am Board): Sperrbildschirm. In den Einstellungen
//! (Energie) per Touch Sperrbildschirm und Always-on einschalten; der
//! Schoner der Firmware (hier nachgestellt) sperrt: Always-on-Bild (Uhr auf
//! Schwarz, Helligkeit 1), Aufwecken zeigt das Sperrbild, ein Wisch
//! entsperrt. Mit PIN: Wisch öffnet das Ziffernfeld, falsche PIN wird
//! abgewiesen, richtige entsperrt.

use core::sync::atomic::Ordering::Relaxed;
use desktop::einstellungen::{ALWAYS_ON, SPERREN};
use desktop::gesten::Gesten;
use desktop::sperre;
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

    /// Wisch von unten nach oben.
    fn wischen_hoch(&mut self, x: i32, y0: i32, y1: i32) {
        for i in 0..=10 {
            self.g.schritt(self.t, [Some((x, y0 + (y1 - y0) * i / 10)), None]);
            self.t += 20;
            std::thread::sleep(Duration::from_millis(5));
        }
        self.g.schritt(self.t, [None, None]);
        self.t += 600;
        std::thread::sleep(Duration::from_millis(300));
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

fn gesperrt() -> bool {
    sperre::GESPERRT.load(Relaxed) && kern::liste().iter().any(|p| p.name == "@sperre" && !p.endet)
}

fn frei() -> bool {
    !sperre::GESPERRT.load(Relaxed) && !kern::liste().iter().any(|p| p.name == "@sperre" && !p.endet)
}

#[test]
fn sperrbildschirm_per_touch() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_z51_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nalarm=06:45\nalarm_on=1\nwidgets=15\nwetter_ort=Musterdorf\nwetter_lat=47.0\nwetter_lon=8.0\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    kern::zeit::zone_setzen(3600, true);
    kern::zeit::unix_setzen(kern::zeit::utc_aus_lokal(kern::zeit::tage_aus_datum(2026, 12, 21) * 86_400 + 7 * 3600 + 12 * 60 + 5));
    desktop::konfig::AKKU.store(64, Relaxed);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    let mut f = Finger { g: Gesten::default(), t: 1000 };

    // Ohne Sperre: Schoner sperrt nicht
    sperre::schoner_meldung(true);
    std::thread::sleep(Duration::from_millis(500));
    assert!(frei(), "Sperre ist aus");
    assert_eq!(sperre::schoner_helligkeit(), 0);
    sperre::schoner_meldung(false);

    // Einstellungen → Energie: Always-on (schaltet die Sperre mit ein)
    kern::starte_mit(desktop::PROGRAMME.iter().find(|e| e.name == "einstellungen").unwrap(), "power").unwrap();
    bis(|| offen("Settings"), "Einstellungen");
    std::thread::sleep(Duration::from_millis(400));
    f.tippen(desktop::ui::knopf_holen("einstellungen", ALWAYS_ON + 1).expect("Always-on: Uhr"));
    bis(|| sperre::MODUS.load(Relaxed) == sperre::SPERRE_AN | sperre::ALWAYS_ON, "Always-on an");
    foto("z51_einstellungen");
    let ini = desktop::konfig::nachsehen(&wurzel.join("settings/esp32os.ini")).unwrap();
    assert!(ini.contains("lock=3"), "{ini}");
    f.tippen(knopf("Settings", 1));
    bis(|| !offen("Settings"), "Einstellungen zu");

    // Z80: nächster Termin und Wetter auf dem Sperrbild
    std::fs::write(wurzel.join("settings/termine.txt"), "2026-12-21;18:00;60;Weihnachtsessen im Dorf\n").unwrap();
    desktop::widgets::wetter_setzen_test(3.4, 61);

    // Schoner: gesperrt, Always-on-Bild, Licht auf Stufe 1, kein Ruhezustand
    sperre::schoner_meldung(true);
    bis(gesperrt, "gesperrt");
    assert_eq!(sperre::schoner_helligkeit(), 1);
    assert!(!sperre::ruhe_erlaubt());
    foto("z51_always_on");
    // Aufwecken (die Firmware schluckt die erste Berührung): Sperrbild
    sperre::schoner_meldung(false);
    std::thread::sleep(Duration::from_millis(1500));
    foto("z51_gesperrt");
    // ein Tipp neben den Knopf entsperrt nicht, ein Wisch schon
    f.tippen((100, 100));
    assert!(gesperrt(), "Tipp daneben entsperrt nicht");
    f.wischen_hoch(320, 300, 120);
    bis(frei, "entsperrt per Wisch");

    // Review Z51: eine App (Ebene 0) ist offen – der Wisch geht an die
    // Sperre, nicht an die App darunter
    kern::starte_name("zahlenschieber").unwrap();
    bis(|| offen("Number Slide"), "Zahlenschieber");
    std::thread::sleep(Duration::from_millis(400));
    let zuege = desktop::zahlenschieber::zuege();
    sperre::schoner_meldung(true);
    bis(gesperrt, "gesperrt über der App");
    sperre::schoner_meldung(false);
    std::thread::sleep(Duration::from_millis(800));
    for (x, y0, y1) in [(320, 300, 120), (320, 120, 300)] {
        f.wischen_hoch(x, y0, y1);
        bis(frei, "entsperrt per Wisch über der App");
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(desktop::zahlenschieber::zuege(), zuege, "Wisch auf dem Sperrbild bewegt nichts in der App");
        sperre::schoner_meldung(true);
        bis(gesperrt, "wieder gesperrt über der App");
        sperre::schoner_meldung(false);
        std::thread::sleep(Duration::from_millis(800));
    }
    // Wecker klingelt (Uhr liegt unter der Sperre): „Stopp“ auf dem Sperrbild
    kern::starte_name("uhr").unwrap();
    bis(|| offen("Clock"), "Uhr");
    desktop::uhr::KLINGELN.store(1, Relaxed);
    std::thread::sleep(Duration::from_millis(1500));
    assert!(gesperrt(), "Wecker entsperrt nicht");
    foto("z51_wecker");
    f.tippen(sperre::knopf_mitte(sperre::STOPP));
    bis(|| desktop::uhr::KLINGELN.load(Relaxed) == 0, "Wecker gestoppt");
    assert!(gesperrt(), "Stopp entsperrt nicht");
    // Z172: Danach ist es still – die Uhr merkt, dass hier gestoppt wurde
    let toene = || {
        std::thread::sleep(Duration::from_millis(400));
        desktop::konfig::SIGNAL.store(0, Relaxed);
        std::thread::sleep(Duration::from_millis(2500));
        desktop::konfig::SIGNAL.load(Relaxed)
    };
    assert_eq!(toene(), 0, "nach Stopp still");
    desktop::uhr::KLINGELN.store(1, Relaxed);
    assert!(toene() > 0, "klingelt");
    f.tippen(sperre::knopf_mitte(sperre::SCHLUMMERN));
    bis(|| desktop::uhr::KLINGELN.load(Relaxed) == 0, "schlummert");
    assert!(desktop::uhr::SCHLUMMER.swap(0, Relaxed) > 0);
    assert_eq!(toene(), 0, "beim Schlummern still");
    // ein Timer lässt sich nicht verschieben: nur „Stopp“, breiter
    desktop::uhr::KLINGELN.store(2, Relaxed);
    assert!(toene() > 0, "Timer klingelt");
    foto("z172_timer");
    let (x, y) = sperre::knopf_mitte(sperre::STOPP);
    f.tippen((x + 100, y));
    bis(|| desktop::uhr::KLINGELN.load(Relaxed) == 0, "Timer gestoppt");
    assert_eq!(toene(), 0, "Timer still");
    f.wischen_hoch(320, 300, 120);
    bis(frei, "entsperrt nach dem Wecker");
    for titel in ["Clock", "Number Slide"] {
        f.tippen(knopf(titel, 1));
        bis(|| !offen(titel), "App zu");
    }

    // Mit PIN 2580: Wisch → Ziffernfeld; 1111 falsch, 2580 richtig
    assert!(desktop::konfig::pin_setzen(Some("2580")));
    sperre::schoner_meldung(true);
    bis(gesperrt, "wieder gesperrt");
    sperre::schoner_meldung(false);
    std::thread::sleep(Duration::from_millis(1500));
    f.tippen(sperre::knopf_mitte(sperre::ENTSPERREN));
    std::thread::sleep(Duration::from_millis(300));
    // Mehr als vier Ziffern rücken alle Punkte; nur sie zeichnet das Feld neu,
    // und das sieht aus wie ganz von vorn
    for z in [3, 3, 3, 3, 3] {
        f.tippen(sperre::knopf_mitte(sperre::ZIFFER + z));
    }
    f.tippen(sperre::knopf_mitte(sperre::LOESCHEN));
    f.tippen(sperre::knopf_mitte(sperre::ZIFFER + 3));
    std::thread::sleep(Duration::from_millis(400));
    let punkte = sys::foto().2;
    kern::kern_abschnitt(|| kern::fenster::mit_welt(|w| w.alle_neu_zeichnen()));
    std::thread::sleep(Duration::from_millis(900));
    let anders = sys::foto().2.iter().zip(&punkte).filter(|(a, b)| a != b).count();
    assert_eq!(anders, 0, "nur die Punkte gezeichnet oder alles: dasselbe Bild");
    for _ in 0..5 {
        f.tippen(sperre::knopf_mitte(sperre::LOESCHEN));
    }
    for z in [1, 1, 1, 1] {
        f.tippen(sperre::knopf_mitte(sperre::ZIFFER + z));
    }
    f.tippen(sperre::knopf_mitte(sperre::OK));
    std::thread::sleep(Duration::from_millis(400));
    assert!(gesperrt(), "falsche PIN entsperrt nicht");
    foto("z51_pin_falsch");
    // nochmals auf „OK“ (doppelt getippt): kein zweiter Fehlversuch
    let zeile = || sys::foto().2[640 * 55..640 * 80].to_vec();
    let falsch = zeile();
    f.tippen(sperre::knopf_mitte(sperre::OK));
    // Der Wecker lässt sich auch hier abstellen
    desktop::uhr::KLINGELN.store(1, Relaxed);
    std::thread::sleep(Duration::from_millis(1500));
    foto("z_pin_wecker");
    f.tippen(desktop::ui::knopf_holen("@sperre", sperre::STOPP).expect("Stopp auf dem Ziffernfeld"));
    bis(|| desktop::uhr::KLINGELN.load(Relaxed) == 0, "vom Ziffernfeld aus gestoppt");
    // Eine Mitteilung wartet, bis jemand hinsieht, und steht so lange auf dem
    // Sperrbild (mit PIN ohne Inhalt)
    let meldung = || kern::liste().iter().any(|p| p.name == "@notify" && !p.endet);
    kern::datei::starten("/sys/@notify", "\"Paket\\nliegt beim Nachbarn\" -tI");
    std::thread::sleep(Duration::from_millis(5500));
    assert!(meldung(), "wartet unter der Sperre");
    f.tippen(sperre::knopf_mitte(22));
    foto("z_neues_gesperrt");
    f.tippen(sperre::knopf_mitte(sperre::ENTSPERREN));
    // fünfmal falsch: Der Grund bleibt mit der Restzeit stehen
    for i in 0..4 {
        for z in [1, 1, 1, 1] {
            f.tippen(sperre::knopf_mitte(sperre::ZIFFER + z));
        }
        f.tippen(sperre::knopf_mitte(sperre::OK));
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(zeile() == falsch, i < 3, "erst nach dem fünften Versuch warten, {i}");
    }
    f.tippen(sperre::knopf_mitte(22));
    f.tippen(sperre::knopf_mitte(sperre::ENTSPERREN));
    foto("z_pin_warten");
    std::thread::sleep(Duration::from_secs(30));
    for z in [2, 5, 8, 0] {
        f.tippen(sperre::knopf_mitte(sperre::ZIFFER + z));
    }
    f.tippen(sperre::knopf_mitte(sperre::OK));
    bis(frei, "entsperrt mit PIN");
    std::thread::sleep(Duration::from_millis(1000));
    assert!(meldung(), "nach dem Entsperren sichtbar");
    foto("z_neues_entsperrt");
    bis(|| !meldung(), "Mitteilung geht danach von selbst");
    let ini = desktop::konfig::nachsehen(&wurzel.join("settings/esp32os.ini")).unwrap();
    assert!(!ini.contains("2580"), "PIN nie im Klartext: {ini}");
    assert!(ini.contains(&format!("pin={:08x}", sperre::pin_pruefsumme("2580"))), "{ini}");

    // Sperre per Touch wieder aus, nur mit der PIN: der Schoner sperrt nicht
    // mehr, Licht aus
    kern::starte_mit(desktop::PROGRAMME.iter().find(|e| e.name == "einstellungen").unwrap(), "power").unwrap();
    bis(|| offen("Settings"), "Einstellungen wieder");
    std::thread::sleep(Duration::from_millis(400));
    f.tippen(desktop::ui::knopf_holen("einstellungen", SPERREN).expect("Sperren: Aus"));
    std::thread::sleep(Duration::from_millis(600));
    assert!(sperre::MODUS.load(Relaxed) & sperre::SPERRE_AN != 0, "erst die PIN");
    foto("z_sperre_aus_pin");
    // (klingelt dabei der Wecker, lässt er sich auch hier stoppen)
    desktop::uhr::KLINGELN.store(1, Relaxed);
    for (i, z) in [2, 5, 8, 0].into_iter().enumerate() {
        f.tippen(sperre::knopf_mitte(sperre::ZIFFER + z));
        if i == 0 {
            // (hier steht er oben rechts)
            f.tippen((desktop::shell::bildschirm().0 - 90, 44));
            bis(|| desktop::uhr::KLINGELN.load(Relaxed) == 0, "Stopp über dem Ziffernfeld");
        }
    }
    f.tippen(sperre::knopf_mitte(sperre::OK));
    bis(|| sperre::MODUS.load(Relaxed) & sperre::SPERRE_AN == 0, "Sperre aus");
    f.tippen(knopf("Settings", 1));
    bis(|| !offen("Settings"), "Einstellungen zu");
    sperre::schoner_meldung(true);
    std::thread::sleep(Duration::from_millis(500));
    assert!(frei(), "Sperre aus: kein Sperrbild");
    assert_eq!(sperre::schoner_helligkeit(), 0);
    assert!(sperre::ruhe_erlaubt());
    sperre::schoner_meldung(false);

    // Review Z51: Start mit PIN (und Sperre an) → gleich gesperrt
    sperre::MODUS.store(sperre::SPERRE_AN, Relaxed);
    sperre::beim_start();
    bis(gesperrt, "gesperrt beim Start mit PIN");
    // „gesperrt“ gilt schon, bevor das Bild mit dem Knopf steht
    std::thread::sleep(Duration::from_millis(500));
    f.tippen(sperre::knopf_mitte(sperre::ENTSPERREN));
    std::thread::sleep(Duration::from_millis(300));
    for z in [2, 5, 8, 0] {
        f.tippen(sperre::knopf_mitte(sperre::ZIFFER + z));
    }
    f.tippen(sperre::knopf_mitte(sperre::OK));
    bis(frei, "entsperrt nach dem Start");
    // „gesperrt“ ohne laufendes @sperre (z. B. Absturz) blockiert nicht
    sperre::GESPERRT.store(true, Relaxed);
    sperre::sperren();
    bis(gesperrt, "neu gesperrt trotz alter Marke");
}
