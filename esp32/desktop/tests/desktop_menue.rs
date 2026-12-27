//! Z104-Nachweis (PC, 640×360 wie am Board): langer Druck auf eine freie
//! Stelle des Desktops öffnet ein Menü – Hintergrund ändern und Widgets
//! wählen führen direkt zur Stelle in den Einstellungen, Anordnen beginnt.

use core::sync::atomic::Ordering::Relaxed;
use desktop::anordnung::{X0, Y0, ZH, ZW};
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

/// Menü des Desktops: Mitte von Eintrag `i`.
fn eintrag(i: u32) -> (i32, i32) {
    desktop::ui::knopf_holen("@icon", 10 + i).expect("Menü")
}

fn laeuft(name: &str) -> bool {
    kern::liste().iter().any(|p| p.name == name && !p.endet)
}

#[test]
fn langer_druck_auf_freie_stelle() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_z104_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nwidgets=1\nlanguage=de\nstyle=0\n").unwrap();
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
    // eine freie Zelle: kein Symbol, kein Widget
    let belegt: Vec<_> = desktop::anwendungen().iter().filter_map(|a| desktop::shell::symbol_mitte(a.programm)).collect();
    let frei = (0..6).flat_map(|c| (1..4).map(move |r| (X0 + c * ZW + ZW / 2, Y0 + r * ZH + ZH / 2))).find(|p| !belegt.contains(p)).expect("freie Zelle");

    // kurz antippen: nichts geschieht
    let vorher = sys::fenster_liste().len();
    f.tippen(frei);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(sys::fenster_liste().len(), vorher, "kurzer Tipp öffnet nichts");

    // langer Druck: Menü
    f.halten(frei, 700);
    std::thread::sleep(Duration::from_millis(300));
    foto("z104_menue");
    // Kommt etwas nach vorn (hier wie ein Wecker, der klingelt), geht das
    // Menü zu: Der erste Tipp gälte sonst ihm und nicht „Stopp“
    let menues = || kern::fenster::mit_welt(|w| w.slots.iter().flatten().filter(|f| f.klappe && f.fenster.is_some()).count());
    assert_eq!(menues(), 1);
    // (eine Mitteilung stört es nicht)
    kern::datei::starten("/sys/@notify", "'Akku voll' -I");
    bis(|| kern::fenster::mit_welt(|w| w.slots.iter().flatten().any(|f| f.name == "@notify" && f.fenster.is_some())), "Mitteilung");
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(menues(), 1, "das Menü bleibt offen");
    let uhr = kern::starte_name("uhr").unwrap();
    bis(|| sys::fenster_liste().iter().any(|f| f.pid == uhr), "Uhr");
    bis(|| menues() == 0, "Menü zu");
    kern::beende(uhr);
    bis(|| !laeuft("uhr"), "Uhr zu");
    std::thread::sleep(Duration::from_millis(500));
    f.halten(frei, 700);
    std::thread::sleep(Duration::from_millis(300));
    // Hintergrund ändern: Einstellungen, zur Auswahl gerollt
    f.tippen(eintrag(0));
    bis(|| offen("Einstellungen"), "Einstellungen");
    std::thread::sleep(Duration::from_millis(1500));
    foto("z104_hintergrund");
    let sichtbar = |id: u32| desktop::ui::knopf_mitte("einstellungen", id).is_some();
    assert!(sichtbar(desktop::einstellungen::MOTIV) && sichtbar(desktop::einstellungen::MOTIV + 2), "Motive im Bild");
    assert!(!sichtbar(desktop::einstellungen::STIL), "der Anfang der Seite nicht");

    // schon offen: das Fenster verkleinern, Menü noch einmal, Widgets
    let slot = sys::fenster_liste().iter().find(|w| w.titel == "Einstellungen").unwrap().slot;
    sys::minimieren(0, slot as u32);
    std::thread::sleep(Duration::from_millis(600));
    f.halten(frei, 700);
    std::thread::sleep(Duration::from_millis(300));
    f.tippen(eintrag(1));
    bis(|| sichtbar(desktop::einstellungen::WIDGET), "Widgets im Bild");
    std::thread::sleep(Duration::from_millis(600));
    foto("z104_widgets");
    assert_eq!(sys::fenster_liste().iter().filter(|w| w.titel == "Einstellungen").count(), 1, "nur ein Fenster");
    kern::liste().iter().filter(|p| p.name == "einstellungen").for_each(|p| {
        kern::beende(p.pid);
    });
    bis(|| !laeuft("einstellungen"), "Einstellungen zu");

    // Anordnen beginnt, ein Tipp auf die freie Stelle beendet es
    std::thread::sleep(Duration::from_millis(500));
    f.halten(frei, 700);
    std::thread::sleep(Duration::from_millis(300));
    f.tippen(eintrag(2));
    bis(|| desktop::shell::ORDNEN.load(Relaxed), "Modus Anordnen");
    std::thread::sleep(Duration::from_millis(400));
    f.tippen(frei);
    bis(|| !desktop::shell::ORDNEN.load(Relaxed), "Modus beendet");

    // Symbole darüber gehen vor: Tipp startet das Programm
    std::thread::sleep(Duration::from_millis(300));
    f.tippen(desktop::shell::symbol_mitte("rechner").unwrap());
    bis(|| laeuft("rechner"), "Rechner startet");
    let _ = std::fs::remove_dir_all(&wurzel);
}
