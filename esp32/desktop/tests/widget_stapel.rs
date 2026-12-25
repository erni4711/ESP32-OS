//! Z110-Nachweis (PC): Widgets, die keinen Platz haben, liegen hinter einem
//! gleich grossen. Wischen blättert – je Wisch eines, auch ein langer; ein
//! Tipp öffnet, was oben liegt; Symbole und freie Stellen rollen nicht. Im
//! Stil „KolibriOS“ bleibt es wie früher (was nicht passt, fehlt).

use core::sync::atomic::Ordering::Relaxed;
use desktop::gesten::Gesten;
use desktop::shell::{symbol_mitte, widget_mitte};
use desktop::widgets::Kachel::{self, *};
use kern::{KernAlloc, sys, thema};
use std::path::Path;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(10), "Zeitüberschreitung: {was}; oben {:?}", oben());
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn foto(name: &str) {
    std::thread::sleep(Duration::from_millis(300));
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join(format!("{name}.png")), &spatz::image::encode_png(w, h, &px));
}

/// Widgets, die gerade zu sehen sind.
fn oben() -> Vec<Kachel> {
    desktop::widgets::ALLE.into_iter().filter(|&k| widget_mitte(k).is_some()).collect()
}

struct Finger {
    g: Gesten,
    t: u64,
}

impl Finger {
    fn wisch(&mut self, (x, y): (i32, i32), dy: i32, dauer: u64) {
        for i in 0..=10 {
            self.g.schritt(self.t, [Some((x, y + dy * i / 10)), None]);
            self.t += dauer / 10;
            std::thread::sleep(Duration::from_millis(dauer / 10));
        }
        self.g.schritt(self.t, [None, None]);
        self.t += 100;
        self.g.schritt(self.t, [None, None]);
        self.t += 100;
    }
}

#[test]
fn stapel_per_touch() {
    let sd = std::env::temp_dir().join(format!("esp32os_stapel_{}", std::process::id()));
    std::fs::create_dir_all(sd.join("Fotos")).unwrap();
    std::fs::write(sd.join("Fotos/bild.png"), spatz::image::encode_png(320, 240, &vec![0xFF20_8040; 320 * 240])).unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sd0/1", &sd);
    let intern = sd.join("intern");
    std::fs::create_dir_all(intern.join("settings")).unwrap();
    kern::datei::einhaengen("/sys", &intern);
    kern::datei::einhaengen("/rd/1", &intern);
    desktop::konfig::AKKU.store(76, Relaxed);
    desktop::konfig::WECKER.store(1 << 16 | 450, Relaxed);
    kern::zeit::zone_setzen(3600, true);
    kern::zeit::unix_setzen(kern::zeit::utc_aus_lokal(kern::zeit::tage_aus_datum(2026, 12, 20) * 86_400 + 14 * 3600 + 35 * 60 + 5));
    // auf 64 und 32 Bit dieselben Symbole, also gleich viel Platz für Kacheln
    desktop::shell::anwendungen_setzen(&desktop::anwendungen().into_iter().filter(|a| a.programm != "browser").collect::<Vec<_>>());
    kern::starte_name("@icon").unwrap();
    kern::starte_name("@taskbar").unwrap();

    // was passt, liegt offen; ohne Stapel ändert Wischen nichts
    let bit = |k: &[Kachel]| k.iter().fold(0, |b, k| b | k.bit());
    desktop::konfig::widgets_setzen(bit(&[Uhr, Wetter]));
    bis(|| oben() == [Uhr, Wetter], "zwei Widgets offen");
    let mut f = Finger { g: Gesten::default(), t: 1000 };
    f.wisch(widget_mitte(Uhr).unwrap(), -50, 100);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(oben(), [Uhr, Wetter]);

    // alle: zwei Stapel
    desktop::konfig::widgets_setzen(bit(&desktop::widgets::ALLE));
    bis(|| oben() == [Uhr, Monat, Notiz] && desktop::shell::STAPEL_DA.load(Relaxed), "drei oben");
    foto("z110_stapel");
    let uhr = widget_mitte(Uhr).unwrap();
    f.wisch((uhr.0, uhr.1 + 20), -50, 100);
    bis(|| oben() == [Wetter, Monat, Notiz], "Wetter statt Uhr");
    assert_eq!(widget_mitte(Wetter), Some(uhr), "gleicher Platz");
    // ein langer, langsamer Wisch blättert nur einmal
    f.wisch((uhr.0, uhr.1 - 20), 280, 700);
    bis(|| oben() == [Uhr, Monat, Notiz], "zurück zur Uhr");
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(oben(), [Uhr, Monat, Notiz], "nur einmal");
    // zwei schnelle Wische blättern zweimal, auch mit Animation
    kern::fenster::BEWEGUNG.store(true, Relaxed);
    f.wisch((uhr.0, uhr.1 + 20), -50, 60);
    f.wisch((uhr.0, uhr.1 + 20), -50, 60);
    bis(|| oben() == [Akku, Monat, Notiz], "zwei weiter");
    // im Kreis: hinter dem Wecker kommt wieder die Uhr
    f.wisch((uhr.0, uhr.1 + 20), -50, 60);
    bis(|| oben() == [Wecker, Monat, Notiz], "Wecker");
    f.wisch((uhr.0, uhr.1 + 20), -50, 60);
    bis(|| oben() == [Uhr, Monat, Notiz], "wieder die Uhr");
    f.wisch((uhr.0, uhr.1 - 20), 50, 60);
    bis(|| oben() == [Wecker, Monat, Notiz], "rückwärts");
    kern::fenster::BEWEGUNG.store(false, Relaxed);

    // das Foto hinter der Notiz; auf Symbolen und dem Monatsblatt nichts
    let notiz = widget_mitte(Notiz).unwrap();
    f.wisch(notiz, -50, 100);
    bis(|| oben() == [Wecker, Monat, Foto], "Foto statt Notiz");
    foto("z110_geblaettert");
    f.wisch(widget_mitte(Monat).unwrap(), -50, 100);
    f.wisch(symbol_mitte("dateimanager").unwrap(), -50, 100);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(oben(), [Wecker, Monat, Foto]);

    // Tipp öffnet, was oben liegt
    f.wisch((uhr.0, uhr.1 - 20), 50, 60);
    bis(|| oben() == [Akku, Monat, Foto], "Akku oben");
    f.wisch(uhr, 0, 40);
    bis(|| kern::liste().iter().any(|p| p.name == "einstellungen"), "Akku-Kachel öffnet die Einstellungen");

    // nach dem Neustart des Desktops liegt dasselbe oben: gespeichert wird,
    // sobald es ruht, und gelesen beim Start
    let ini = intern.join("settings/esp32os.ini");
    let lesen = || std::fs::read_to_string(&ini).unwrap_or_default();
    let soll = Akku.bit() | Foto.bit();
    bis(|| lesen().contains(&format!("widget_top={soll}\n")) || lesen().contains(&format!("widget_top={soll}\r\n")), "gespeichert");
    for p in kern::liste().iter().filter(|p| ["einstellungen", "@icon"].contains(&p.name)) {
        kern::zwangsbeenden(p.pid, 2000);
    }
    assert!(desktop::konfig::widget_speichern("widget_top", &(Wetter.bit() | Notiz.bit()).to_string()));
    kern::starte_name("@icon").unwrap();
    bis(|| oben() == [Wetter, Monat, Notiz], "wie gespeichert");

    // Stil „KolibriOS“: keine Stapel, die ersten vier wie früher
    desktop::konfig::stil_setzen(thema::OLDSCHOOL);
    bis(|| !oben().contains(&Foto) && oben().contains(&Uhr), "KolibriOS");
    bis(|| !desktop::shell::STAPEL_DA.load(Relaxed), "keine Stapel");
    let v = oben();
    f.wisch(widget_mitte(Uhr).unwrap(), -50, 100);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(oben(), v);
    let _ = std::fs::remove_dir_all(&sd);
}
