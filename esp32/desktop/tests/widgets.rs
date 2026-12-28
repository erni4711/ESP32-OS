//! Z50-Nachweis (PC, 640×360 wie der Desktop am Board): Widgets auf dem
//! Desktop – Uhr mit Datum, Wetter (letzter Stand aus der Konfiguration),
//! Akku, Wecker. Per Touch: Uhr-Kachel öffnet die Uhr, Akku-Kachel die
//! Einstellungen (Seite Akku); dort unter Anzeige → Widgets das Wetter
//! ausschalten – die Kachel verschwindet, der Akku rückt nach oben, die
//! Wahl steht in der Konfiguration.

use core::sync::atomic::Ordering::Relaxed;
use desktop::einstellungen::{Seite, WIDGET, seiten_knopf};
use desktop::gesten::Gesten;
use desktop::widgets::{self, Kachel};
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
    std::thread::sleep(Duration::from_millis(300));
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join(format!("{name}.png")), &spatz::image::encode_png(w, h, &px));
}

fn offen(titel: &str) -> bool {
    sys::fenster_liste().iter().any(|w| w.titel == titel)
}

/// Bildschirm-Mitte des Knopfs `id` im Fenster `titel`.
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

/// Steht das Symbol `b` irgendwo auf dem Schreibtisch bzw. in der Leiste?
fn zu_sehen(b: &kolibri::dekoder::Rgba, leiste: bool) -> bool {
    let (w, h, px) = sys::foto();
    let gleich = |a: u32, b: u32| [16, 8, 0].iter().all(|s| (a >> s & 255).abs_diff(b >> s & 255) < 10);
    let (von, bis) = if leiste { (h - 50, h) } else { (0, h - 50) };
    let (bw, bh) = (b.w as usize, b.h as usize);
    (von..=bis - bh).any(|y| (0..w - bw).any(|x| b.px.iter().enumerate().filter(|(_, p)| **p >> 24 == 255).all(|(i, p)| gleich(*p, px[(y + i / bw) * w + x + i % bw]))))
}

fn schliessen(f: &mut Finger, titel: &str) {
    f.tippen(knopf(titel, 1));
    bis(|| !offen(titel), titel);
}

#[test]
fn widgets_per_touch() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_z50_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    // Wetter-Ort und letzter Wetterstand wie nach einem Abruf, Wecker an
    std::fs::write(
        wurzel.join("settings/esp32os.ini"),
        "[system]\nsetup=1\nwetter_ort=Bern\nwetter_lat=46.9480\nwetter_lon=7.4474\nwidget_weather=-2.4;71;14:30\nalarm=06:45\nalarm_on=1\nwidgets=15\n",
    )
    .unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    // Feste Uhrzeit (Sonntag, 20.12.2026 14:35:05 Ortszeit), Akku 76 %
    kern::zeit::zone_setzen(3600, true);
    kern::zeit::unix_setzen(kern::zeit::utc_aus_lokal(kern::zeit::tage_aus_datum(2026, 12, 20) * 86_400 + 14 * 3600 + 35 * 60 + 5));
    desktop::konfig::AKKU.store(76, Relaxed);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2500));

    // alle vier Kacheln da, mit den Werten von oben
    let s = widgets::stand();
    assert_eq!(s.akku, Some(76));
    assert_eq!(s.wecker, Some(6 * 60 + 45));
    assert_eq!(s.ort.as_deref(), Some("Bern"));
    assert_eq!(s.wetter.as_ref().map(|w| (w.code, w.stand.as_str())), Some((71, "14:30")));
    for k in &widgets::ALLE[..4] {
        assert!(desktop::shell::widget_mitte(*k).is_some(), "Kachel {k:?}");
    }
    assert!(desktop::shell::widget_mitte(Kachel::Termin).is_none(), "kein Termin");
    foto("z50_widgets");

    // Uhr-Kachel → Uhr
    let mut f = Finger { g: Gesten::default(), t: 1000 };
    f.tippen(desktop::shell::widget_mitte(Kachel::Uhr).unwrap());
    bis(|| offen("Clock"), "Uhr offen");
    schliessen(&mut f, "Clock");

    // Akku-Kachel → Einstellungen, Seite Akku
    f.tippen(desktop::shell::widget_mitte(Kachel::Akku).unwrap());
    bis(|| offen("Settings"), "Einstellungen offen");
    std::thread::sleep(Duration::from_millis(400));
    foto("z50_akku_seite");
    // Personalisieren: Widget „Wetter“ aus
    let knopf_e = |id: u32| desktop::ui::knopf_holen("einstellungen", id).unwrap_or_else(|| panic!("Knopf {id}"));
    f.tippen(knopf_e(seiten_knopf(Seite::Stil)));
    std::thread::sleep(Duration::from_millis(300));
    f.tippen(knopf_e(WIDGET + 1));
    bis(|| widgets::AN.load(Relaxed) & Kachel::Wetter.bit() == 0, "Wetter-Widget aus");
    foto("z50_einstellungen");
    // 1 + 4 + 8 + 16 (Termin, neu dazu) + 32 (Merker); die Datei folgt dem
    // Schalter kurz danach
    let ini = || desktop::konfig::nachsehen(&wurzel.join("settings/esp32os.ini")).unwrap_or_default();
    bis(|| ini().contains("widgets=61"), "widgets=61 in der Datei");
    schliessen(&mut f, "Settings");

    // Desktop ohne Wetter-Kachel, Akku rückt nach oben
    bis(|| desktop::shell::widget_mitte(Kachel::Wetter).is_none(), "Wetter-Kachel weg");
    let (_, y_uhr) = desktop::shell::widget_mitte(Kachel::Uhr).unwrap();
    let (_, y_akku) = desktop::shell::widget_mitte(Kachel::Akku).unwrap();
    assert!(y_akku - y_uhr < 112, "Akku direkt unter der Uhr: {y_uhr} {y_akku}");
    std::thread::sleep(Duration::from_millis(1500));
    foto("z50_ohne_wetter");

    // Z89: Termin eintragen – die Kachel erscheint und öffnet den Kalender
    use desktop::termine::Termin;
    let heute = kern::zeit::tage_aus_datum(2026, 12, 20);
    let termin = |tag, minute, titel: &str| Termin { tag, minute, vorher: None, titel: titel.into() };
    assert!(desktop::termine::speichern(&[termin(heute, 9 * 60, "Vorbei"), termin(heute, 17 * 60 + 30, "Zahnarzt"), termin(heute + 1, 600, "Morgen")]));
    bis(|| desktop::shell::widget_mitte(Kachel::Termin).is_some(), "Termin-Kachel");
    let s = widgets::stand().termin.unwrap();
    assert_eq!((s.morgen, s.zeit.as_str(), s.titel.as_str()), (false, "17:30", "Zahnarzt"));
    std::thread::sleep(Duration::from_millis(1200));
    foto("z89_termin");
    f.tippen(desktop::shell::widget_mitte(Kachel::Termin).unwrap());
    bis(|| offen("Calendar"), "Kalender offen");
    schliessen(&mut f, "Calendar");
    // Z92: Monatsblatt in den Einstellungen einschalten: zwei Zeilen hoch,
    // die Tage mit Terminen sind markiert, ein Tipp öffnet den Kalender
    assert!(widgets::stand().monat.is_none(), "aus, bis man es einschaltet");
    assert!(kern::datei::starten("/sys/einstellungen", "style") > 0);
    bis(|| offen("Settings"), "Einstellungen offen");
    std::thread::sleep(Duration::from_millis(400));
    f.tippen(knopf_e(WIDGET + 5));
    bis(|| widgets::AN.load(Relaxed) & Kachel::Monat.bit() != 0, "Monat an");
    // in der Datei steht das Monatsblatt bei 64 (32 ist der Merker)
    bis(|| ini().contains("widgets=125"), "widgets=125 in der Datei");
    schliessen(&mut f, "Settings");
    bis(|| desktop::shell::widget_mitte(Kachel::Monat).is_some(), "Monatsblatt");
    assert_eq!(widgets::stand().monat, Some((heute, 1 << 19 | 1 << 20)));
    std::thread::sleep(Duration::from_millis(1500));
    foto("z92_monat");
    f.tippen(desktop::shell::widget_mitte(Kachel::Monat).unwrap());
    bis(|| offen("Calendar"), "Kalender offen");
    schliessen(&mut f, "Calendar");
    // Das Symbol des Kalenders zeigt den heutigen Tag, auf dem Schreibtisch
    // und in der Leiste, und um Mitternacht den neuen – auch ohne Widgets
    let _ = desktop::konfig::symbole_setzen(desktop::symbole::KLASSISCH);
    let an = widgets::AN.swap(0, Relaxed);
    f.tippen(desktop::shell::symbol_mitte("kalender").unwrap());
    bis(|| offen("Calendar"), "Kalender offen");
    std::thread::sleep(Duration::from_millis(400));
    for w in sys::fenster_liste().iter().filter(|w| w.titel == "Calendar") {
        sys::minimieren(0, w.slot as u32);
    }
    let tag_stellen = |tag, h: i64, s: i64| kern::zeit::unix_setzen(kern::zeit::utc_aus_lokal(kern::zeit::tage_aus_datum(2026, 12, tag) * 86_400 + h * 3600 + s));
    let ueberall = |was: &str| {
        for (g, teil) in [(48, "Schreibtisch"), (28, "Leiste")] {
            bis(|| zu_sehen(&desktop::shell::symbol_eigen(52, g), g == 28), &format!("{was}: {teil}"));
        }
    };
    ueberall("der 20.");
    tag_stellen(23, 12, 0);
    ueberall("der 23.");
    let davor = desktop::shell::symbol_eigen(52, 48);
    // (erst jetzt kurz vor Mitternacht: Auf einem vollen Rechner war sie sonst
    // schon vorbei, bevor das alte Symbol festgehalten war)
    tag_stellen(23, 23, 3598);
    bis(|| desktop::shell::symbol_eigen(52, 48).px != davor.px, "Mitternacht");
    ueberall("der 24.");
    foto("z92_kalendertag");
    widgets::AN.store(an, Relaxed);
    // nach einem Neustart gilt es weiter
    widgets::AN.store(0, Relaxed);
    desktop::konfig::laden();
    assert_eq!(widgets::AN.load(Relaxed), 0x3D);
    // im Stil „KolibriOS“ gibt es sie nicht
    desktop::konfig::stil_setzen(kern::thema::OLDSCHOOL);
    bis(|| desktop::shell::widget_mitte(Kachel::Termin).is_none(), "alter Stil ohne Termin");
    assert!(desktop::shell::widget_mitte(Kachel::Monat).is_none(), "und ohne Monatsblatt");
}
