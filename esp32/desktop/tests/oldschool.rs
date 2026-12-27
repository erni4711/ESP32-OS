//! Stil „KolibriOS“ (intern `oldschool`) per Touch: in Liquid Glass starten,
//! in den Einstellungen umschalten, dann Startmenü, Taskleiste, Tastatur,
//! Suche, Sperre und die Kacheln der Einstellungen bedienen und wieder zurück.
//! Prüft, was die Finger bewirken, nicht das Aussehen – Bilder nur mit
//! `OLDSCHOOL_BILDER=<Ordner>`.

use core::sync::atomic::Ordering::Relaxed;
use desktop::einstellungen::{self as es, Seite, seiten_knopf};
use desktop::gesten::Gesten;
use desktop::konfig::{self, Hintergrund};
use desktop::{shell, sperre, suche, tastatur, ui};
use kern::wlan::{Netz, Sicherheit, Simulation};
use kern::{KernAlloc, sys, thema};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn warten(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(8), "Zeitüberschreitung: {was}; Fenster: {:?}", sys::fenster_liste().iter().map(|f| (f.titel.clone(), f.aktiv, f.minimiert)).collect::<Vec<_>>());
        warten(10);
    }
}

fn foto(name: &str) {
    if let Ok(o) = std::env::var("OLDSCHOOL_BILDER") {
        warten(350);
        let (b, h, px) = sys::foto();
        desktop::bild_schreiben(&Path::new(&o).join(format!("{name}.png")), &spatz::image::encode_png(b, h, &px));
    }
}

/// Fenster des Programms `name` (Titel, aktiv, minimiert).
fn fenster(name: &str) -> Option<(String, bool, bool)> {
    let pids: Vec<u32> = kern::liste().iter().filter(|p| p.name == name && !p.endet).map(|p| p.pid).collect();
    sys::fenster_liste().into_iter().find(|f| pids.contains(&f.pid)).map(|f| (f.titel, f.aktiv, f.minimiert))
}

/// Das Fenster ist offen, aktiv und nicht minimiert.
fn vorn(name: &str) -> bool {
    fenster(name).is_some_and(|f| f.1 && !f.2)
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
            d += 25;
            warten(5);
        }
        self.t += ms + 50;
        self.g.schritt(self.t, [None, None]);
        warten(60);
        self.t += 100;
        self.g.schritt(self.t, [None, None]);
        self.t += 600;
        warten(220);
    }
    fn tippen(&mut self, p: (i32, i32)) {
        self.halten(p, 75);
    }
    /// Knopf `id` der Einstellungen (rollt dorthin).
    fn knopf(&mut self, id: u32) {
        let p = ui::knopf_holen("einstellungen", id).unwrap_or_else(|| panic!("Knopf {id}"));
        self.tippen(p);
        warten(120);
    }
    /// Startknopf, dann Eintrag `programm` im Ordner `ordner`.
    fn menue(&mut self, ordner: &str, programm: &str) {
        self.tippen((30, 336));
        bis(|| vorn("@menu"), "Startmenü");
        for (o, eintrag) in shell::ordner_weg(ordner) {
            self.tippen(shell::menue_eintrag_mitte_in(o, eintrag).unwrap_or_else(|| panic!("Ordner {eintrag}")));
            warten(500);
        }
        bis(|| vorn("@menu"), "Ordner");
        self.tippen(shell::menue_eintrag_mitte_in(ordner, programm).unwrap_or_else(|| panic!("{programm} im Menü")));
        bis(|| fenster("@menu").is_none(), "Menü zu");
    }
    /// Zeichen auf der Bildschirmtastatur (Ebene „normal“).
    fn schreiben(&mut self, s: &str) {
        for c in s.chars() {
            let (ebene, x, y) = tastatur::tastenmitte(c, 640).unwrap_or_else(|| panic!("Taste {c}"));
            assert_eq!(ebene, "normal");
            self.tippen((x, tastatur::oben() + y));
        }
    }
    fn schliessen(&mut self, name: &str) {
        for p in kern::liste().iter().filter(|p| p.name == name).map(|p| p.pid).collect::<Vec<_>>() {
            kern::zwangsbeenden(p, 2000);
        }
        bis(|| fenster(name).is_none(), "zu");
        warten(150);
    }
}

fn ini(wurzel: &Path) -> String {
    desktop::konfig::nachsehen(&wurzel.join("settings/esp32os.ini")).unwrap_or_default()
}

#[test]
fn kolibrios_per_touch_und_zurueck() {
    let wurzel: PathBuf = std::env::temp_dir().join(format!("esp32os_oldschool_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nicons=1\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    let netz = |ssid: &str| Netz { ssid: ssid.into(), rssi: -50, sicherheit: Sicherheit::Offen, kanal: 6, ax: false };
    assert!(kern::wlan::treiber_setzen(Box::new(Simulation::neu(vec![(netz("Gast"), String::new())]))));
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    for p in ["/sys", "/rd/1", "/sd0/1"] {
        kern::datei::einhaengen(p, &wurzel);
    }
    shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    bis(|| kern::glas::desktop().is_some(), "Hintergrund");
    warten(1500);
    // ohne „style“ am PC: Glas mit dem ersten Bild
    assert!(!thema::oldschool() && konfig::hintergrund() == Hintergrund::Motiv(0));
    assert_eq!(shell::name(), "ESP32-OS");
    let mut f = Finger { g: Gesten::default(), t: 1000 };

    // Umschalten in den Einstellungen
    f.menue("", "einstellungen");
    bis(|| vorn("einstellungen"), "Einstellungen");
    f.knopf(seiten_knopf(Seite::Stil));
    f.knopf(es::STIL + u32::from(thema::OLDSCHOOL));
    bis(|| thema::oldschool() && konfig::hintergrund() == Hintergrund::Verlauf(0), "Stil KolibriOS");
    warten(800);
    let text = ini(&wurzel);
    assert!(text.contains("style=2") && text.contains("wallpaper=0") && text.contains("icons=0"), "{text}");
    assert_eq!(shell::name(), "KolibriOS");
    foto("einst_stil");

    // Seiten: Zurück, Kachel, Knöpfe und Felder des Reglers
    f.knopf(seiten_knopf(Seite::Start));
    foto("einst_start");
    f.knopf(seiten_knopf(Seite::Anzeige));
    let vorher = konfig::HELLIGKEIT.load(Relaxed);
    f.knopf(es::MINUS);
    bis(|| konfig::HELLIGKEIT.load(Relaxed) == vorher - 1, "Helligkeit −");
    f.knopf(es::PLUS);
    bis(|| konfig::HELLIGKEIT.load(Relaxed) == vorher, "Helligkeit +");
    f.tippen((es::regler_x(3, 1, 10), es::regler_lage().1));
    bis(|| konfig::HELLIGKEIT.load(Relaxed) == 3 && ini(&wurzel).contains("brightness=3"), "Helligkeit 3");
    // den Akku gibt es nur, wenn das Gerät seinen Stand kennt
    assert!(desktop::ui::knopf_mitte("einstellungen", es::WIDGET + 2).is_none());
    // die unterste Reihe (36 Punkte hoch) endet vor dem Rahmen des Fensters
    assert!(ui::knopf_mitte("einstellungen", es::WIDGET + 3).unwrap().1 + 18 + 5 <= 360 - shell::LEISTE_H);
    f.knopf(es::WIDGET + 3);
    bis(|| desktop::widgets::AN.load(Relaxed) == desktop::widgets::Kachel::Wecker.bit(), "Wecker-Widget an");
    f.knopf(es::WIDGET + 3);
    bis(|| desktop::widgets::AN.load(Relaxed) == 0, "Wecker-Widget aus");
    // dunkel und wieder hell über denselben Knopf (aus → an → automatisch)
    f.knopf(es::DESIGN + 1);
    bis(|| kern::dunkel::AN.load(Relaxed), "dunkel");
    warten(400);
    foto("einst_dunkel");
    f.knopf(es::DESIGN + 2);
    f.knopf(es::DESIGN);
    bis(|| konfig::design() == konfig::Design::Hell && !kern::dunkel::AN.load(Relaxed), "hell");
    warten(400);
    f.knopf(seiten_knopf(Seite::Start));
    f.knopf(seiten_knopf(Seite::Energie));
    // Always-on: aus → Uhr → Fotos → aus
    for (stufe, soll) in [(1, sperre::SPERRE_AN | sperre::ALWAYS_ON), (2, sperre::SPERRE_AN | sperre::ALWAYS_ON | sperre::FOTOS), (0, sperre::SPERRE_AN)] {
        f.knopf(es::ALWAYS_ON + stufe);
        bis(|| sperre::MODUS.load(Relaxed) == soll, "Always-on");
    }
    // jede Seite öffnen: Kachel da, Zurück da
    for s in [Seite::Ton, Seite::Akku, Seite::Zeit, Seite::Touch, Seite::Speicher, Seite::Sprache, Seite::System, Seite::Wlan] {
        f.knopf(seiten_knopf(Seite::Start));
        f.knopf(seiten_knopf(s));
        bis(|| ui::knopf_mitte("einstellungen", seiten_knopf(Seite::Start)).is_some() && ui::knopf_mitte("einstellungen", seiten_knopf(Seite::Ton)).is_none(), "Seite");
        if s == Seite::System {
            foto("einst_system");
        }
    }
    // von der WLAN-Seite zurück („Anderes Netz…“ lag über „<“)
    f.knopf(seiten_knopf(Seite::Start));
    bis(|| ui::knopf_mitte("einstellungen", seiten_knopf(Seite::Ton)).is_some(), "von WLAN zurück");

    // Taskleiste: Eintrag minimiert und holt zurück; WLAN öffnet die Seite
    f.tippen(shell::fenster_eintrag_mitte(0, 1));
    bis(|| fenster("einstellungen").is_some_and(|f| f.2), "minimiert");
    f.tippen(shell::fenster_eintrag_mitte(0, 1));
    bis(|| vorn("einstellungen"), "wieder da");
    f.schliessen("einstellungen");
    f.tippen(desktop::leiste::zustand_mitte().expect("WLAN-Anzeige"));
    bis(|| vorn("einstellungen") && ui::knopf_mitte("einstellungen", es::WLAN + desktop::wlan::SUCHEN).is_some(), "Einstellungen, Seite WLAN");
    bis(|| ui::knopf_mitte("einstellungen", es::WLAN + desktop::wlan::ZEILE).is_some(), "Netz in der Liste");
    foto("einst_wlan");
    f.schliessen("einstellungen");

    // Startmenü: Titel, Programm, Rechnen mit den Tasten
    f.tippen((30, 336));
    bis(|| fenster("@menu").is_some_and(|f| f.0 == "KolibriOS"), "Menü „KolibriOS“");
    foto("menue");
    f.tippen((30, 336));
    bis(|| fenster("@menu").is_none(), "Startknopf schliesst das Menü");
    f.menue("", "rechner");
    bis(|| vorn("rechner"), "Rechner");
    let taste = |c| {
        let ((fx, fy, ..), (x, y)) = (desktop::rechner::fensterlage(), desktop::rechner::tastenmitte(c).unwrap());
        (fx + 5 + x, fy + 48 + y)
    };
    for c in ['7', '*', '8', '='] {
        f.tippen(taste(c));
    }
    bis(|| desktop::rechner::anzeige_zuletzt() == "56", "7 × 8 = 56");
    foto("rechner");

    // zweites Fenster: beide Einträge treffen das richtige
    f.menue("", "notizen");
    bis(|| vorn("notizen"), "Notizen");
    f.tippen(shell::fenster_eintrag_mitte(0, 2));
    bis(|| vorn("rechner"), "Rechner nach vorn");
    f.tippen(shell::fenster_eintrag_mitte(1, 2));
    bis(|| vorn("notizen"), "Notizen nach vorn");

    // Tastatur: ins Textfeld tippen, drei Zeichen schreiben, ausblenden
    f.tippen(ui::knopf_mitte("notizen", desktop::notizen::K_TEXT).expect("Textfeld"));
    warten(400);
    f.schreiben("uhr");
    bis(|| desktop::notizen::zeichen_zuletzt() == 3, "drei Zeichen");
    foto("tastatur");
    let (x, y) = tastatur::sondertaste("weg", 640);
    f.tippen((x, tastatur::oben() + y));
    bis(|| !sys::tastatur_soll().0, "Tastatur weg");
    f.schliessen("notizen");
    f.schliessen("rechner");

    // Suche: tippen, erster Treffer startet
    f.menue("", "@suche");
    bis(|| fenster("@suche").is_some(), "Suche");
    warten(300);
    f.schreiben("uhr");
    bis(|| suche::angezeigt().starts_with("uhr"), "Treffer");
    foto("suche");
    let (x, y, w, h) = suche::treffer_lage(0, 640);
    f.tippen((x + w / 2, y + h / 2));
    bis(|| fenster("uhr").is_some(), "Uhr gestartet");
    f.schliessen("uhr");

    // Kontextmenü auf dem Desktop: langer Druck, „Öffnen“
    let p = shell::symbol_mitte("rechner").unwrap();
    f.halten(p, 900);
    warten(300);
    foto("kontext");
    // „Abbrechen“ steht nur hier im Menü
    let hoch = |namen: &[&str]| kolibri::dialog::kontextmenue_lage(p.0, p.1, namen).3;
    assert!(hoch(&["Open", "Cancel"]) > hoch(&["Open"]));
    f.tippen(kolibri::dialog::kontextmenue_mitte(p.0, p.1, &["Open", "Arrange desktop", "Cancel"], 0));
    bis(|| fenster("rechner").is_some(), "Rechner über das Kontextmenü");
    f.schliessen("rechner");

    // Sperren über System, mit PIN entsperren
    sperre::PIN.store(sperre::pin_pruefsumme("1234"), Relaxed);
    f.menue("system", "@sperren");
    bis(|| sperre::GESPERRT.load(Relaxed) && kern::liste().iter().any(|p| p.name == "@sperre"), "gesperrt");
    warten(600);
    foto("sperre");
    f.tippen(sperre::knopf_mitte(sperre::ENTSPERREN));
    warten(300);
    foto("pin");
    for d in [1, 2, 3, 4] {
        f.tippen(sperre::knopf_mitte(sperre::ZIFFER + d));
    }
    f.tippen(sperre::knopf_mitte(sperre::OK));
    bis(|| !sperre::GESPERRT.load(Relaxed), "entsperrt");
    warten(500);

    // wie früher: langer Druck auf eine freie Stelle öffnet kein Menü, der
    // Tipp auf einen Hinweis schliesst ihn nur
    let fenster_zahl = || sys::fenster_liste().len();
    let vorher = fenster_zahl();
    f.halten((330, 290), 700);
    assert_eq!(fenster_zahl(), vorher, "kein Menü auf der freien Stelle");
    kern::datei::starten("/sys/@notify", "\"Bild gespeichert\" -dI >notizen");
    bis(|| fenster("@notify").is_some(), "Hinweis");
    warten(400);
    f.tippen((500, 30));
    bis(|| fenster("@notify").is_none(), "Hinweis zu");
    warten(300);
    assert!(fenster("notizen").is_none(), "öffnet nichts");

    // Zurück auf Glas, während ein Programm offen ist
    f.menue("", "rechner");
    bis(|| vorn("rechner"), "Rechner");
    f.menue("", "einstellungen");
    bis(|| vorn("einstellungen"), "Einstellungen");
    f.knopf(seiten_knopf(Seite::Stil));
    f.knopf(es::STIL + u32::from(thema::GLAS));
    bis(|| !thema::oldschool() && konfig::hintergrund() == Hintergrund::Motiv(0), "zurück auf Glas");
    warten(900);
    // Bild und Symbole wie vor dem Ausflug in den alten Stil
    let text = ini(&wurzel);
    assert!(["wallpaper=m0", "icons=1"].iter().all(|z| text.lines().any(|l| l.trim() == *z)), "{text}");
    foto("glas");
    // die Seitenleiste ist wieder da
    f.knopf(seiten_knopf(Seite::Anzeige));
    // Taskleiste: der erste Eintrag ist der Rechner; er rechnet weiter
    f.tippen(shell::fenster_eintrag_mitte(0, 2));
    bis(|| vorn("rechner"), "Rechner nach vorn (Glas)");
    for c in ['C', '6', '+', '1', '='] {
        f.tippen(taste(c));
    }
    bis(|| desktop::rechner::anzeige_zuletzt() == "7", "6 + 1 = 7 (Glas)");
    f.schliessen("rechner");
    f.schliessen("einstellungen");
    // Startmenü und Desktop der neuen Oberfläche
    f.menue("", "kalender");
    bis(|| vorn("kalender"), "Kalender (Glas)");
    f.schliessen("kalender");
    f.tippen(shell::symbol_mitte("info").unwrap());
    bis(|| fenster("info").is_some(), "Info vom Desktop (Glas)");
    foto("glas_info");
    // Eigene Wahl überlebt den Weg zum anderen Stil und zurück
    let stand = || (konfig::hintergrund(), desktop::symbole::ART.load(Relaxed));
    assert!(konfig::hintergrund_setzen(Hintergrund::Motiv(3)) && konfig::symbole_setzen(desktop::symbole::NEU));
    assert!(konfig::stil_setzen(thema::OLDSCHOOL));
    assert_eq!(stand(), (Hintergrund::Verlauf(0), desktop::symbole::KLASSISCH));
    assert!(konfig::hintergrund_setzen(Hintergrund::Verlauf(2)));
    assert!(konfig::stil_setzen(thema::SCHLICHT));
    assert_eq!(stand(), (Hintergrund::Motiv(3), desktop::symbole::NEU));
    assert!(konfig::stil_setzen(thema::GLAS));
    assert_eq!(stand(), (Hintergrund::Motiv(3), desktop::symbole::NEU), "Glas und Schlicht teilen die Wahl");
    assert!(konfig::stil_setzen(thema::OLDSCHOOL));
    assert_eq!(stand(), (Hintergrund::Verlauf(2), desktop::symbole::KLASSISCH));
    warten(600);
    let ab = kern::neue_abstuerze();
    assert!(ab.is_empty(), "Abstürze: {ab:?}");
    println!("Heap: {:?}", kern::liste().iter().map(|p| (p.name, p.heap_belegt / 1024, p.heap_spitze / 1024)).collect::<Vec<_>>());
    let _ = std::fs::remove_dir_all(&wurzel);
}
