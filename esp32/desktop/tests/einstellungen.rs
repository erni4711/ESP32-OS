//! P3-Nachweis (PC): Einstellungen per Touch – jede Seite bedient, Werte in
//! `/sys/settings/esp32os.ini` gespeichert und nach einem nachgestellten
//! Neustart (`konfig::laden`) wieder da. Hintergrund: Verlauf und Bild aus
//! Datei (Dateidialog per Touch), Desktop danach fotografiert.

use core::sync::atomic::Ordering::Relaxed;
use desktop::einstellungen::{self as es, Seite, regler_lage, regler_x, seiten_knopf};
use desktop::gesten::Gesten;
use desktop::konfig::{self, Hintergrund};
use kern::{KernAlloc, sys};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

mod massstab;
use massstab::Foto;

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

fn foto(name: &str) -> Foto {
    std::thread::sleep(Duration::from_millis(250));
    let f = Foto::jetzt();
    f.ablegen(name);
    f
}

fn ini(wurzel: &Path) -> String {
    desktop::konfig::nachsehen(&wurzel.join("settings/esp32os.ini")).unwrap_or_default()
}

/// Knopf der Einstellungen (rollt dorthin).
fn knopf(id: u32) -> (i32, i32) {
    desktop::ui::knopf_holen("einstellungen", id).unwrap_or_else(|| panic!("Knopf {id}"))
}

impl Finger {
    fn knopf(&mut self, id: u32) {
        let (x, y) = knopf(id);
        self.tippen(x, y);
    }
    fn seite(&mut self, s: Seite) {
        self.knopf(seiten_knopf(s));
        std::thread::sleep(Duration::from_millis(150));
    }
    /// Auf der Zeichenfläche von `von` nach `bis` ziehen.
    fn ziehen(&mut self, von: (i32, i32), bis: (i32, i32)) {
        for k in 0..=10 {
            let p = (von.0 + (bis.0 - von.0) * k / 10, von.1 + (bis.1 - von.1) * k / 10);
            self.g.schritt(self.t + 30 * k as u64, [Some(p), None]);
            std::thread::sleep(Duration::from_millis(15));
        }
        self.t += 400;
        std::thread::sleep(Duration::from_millis(100));
        self.g.schritt(self.t, [None, None]);
        self.t += 700;
        std::thread::sleep(Duration::from_millis(250));
    }
}

#[test]
fn einstellungen_per_touch_und_nach_neustart() {
    let wurzel: PathBuf = std::env::temp_dir().join(format!("esp32os_p3_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    // Ersteinrichtung schon erledigt (eigener Test: ersteinrichtung.rs)
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\n").unwrap();
    let bilder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/bilder");
    kern::init(&kern::PC, desktop::PROGRAMME);
    massstab::setzen();
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    kern::datei::einhaengen("/sd0/1", &bilder);
    // Speicherplatz kommt am Board aus FatFs; hier feste Werte
    kern::datei::speicher_info_setzen(|_| Some((1024 << 20, 300 << 20)));
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    kern::starte_name("einstellungen").unwrap();
    bis(|| sys::fenster_liste().iter().any(|f| f.titel == "Settings"), "Einstellungen offen");
    foto("p3_start");
    let mut f = Finger { g: Gesten::default(), t: 1000 };

    // Anzeige: Helligkeit am Regler von 8 auf 10 ziehen, auf 9 tippen
    f.seite(Seite::Anzeige);
    let y = regler_lage().1;
    f.ziehen((regler_x(8, 1, 10), y), (regler_x(10, 1, 10), y));
    bis(|| konfig::HELLIGKEIT.load(Relaxed) == 10, "Helligkeit 10");
    bis(|| ini(&wurzel).contains("brightness=10"), "beim Loslassen gespeichert");
    f.tippen(regler_x(9, 1, 10), y);
    bis(|| konfig::HELLIGKEIT.load(Relaxed) == 9 && ini(&wurzel).contains("brightness=9"), "Helligkeit 9");
    // Y10: Bildschirm um 180° drehen – an, gespeichert, wieder aus, wieder an
    assert!(!konfig::GEDREHT.load(Relaxed));
    f.knopf(es::DREHEN);
    bis(|| konfig::GEDREHT.load(Relaxed), "gedreht");
    bis(|| ini(&wurzel).contains("rotate_180=1"), "gedreht gespeichert");
    f.knopf(es::DREHEN);
    bis(|| !konfig::GEDREHT.load(Relaxed), "nicht gedreht");
    bis(|| ini(&wurzel).contains("rotate_180=0"), "nicht gedreht gespeichert");
    f.knopf(es::DREHEN);
    bis(|| konfig::GEDREHT.load(Relaxed), "wieder gedreht");
    let taskleiste_speicher = (5 + 330 + 145, 48 + 186 + 24);
    assert!(!konfig::TASKLEISTE_SPEICHER.load(Relaxed));
    f.tippen(taskleiste_speicher.0, taskleiste_speicher.1);
    bis(|| konfig::TASKLEISTE_SPEICHER.load(Relaxed), "Speicheranzeige an");
    assert!(ini(&wurzel).contains("taskbar_memory=1"));
    f.tippen(taskleiste_speicher.0, taskleiste_speicher.1);
    bis(|| !konfig::TASKLEISTE_SPEICHER.load(Relaxed), "Speicheranzeige aus");
    assert!(ini(&wurzel).contains("taskbar_memory=0"));
    f.tippen(taskleiste_speicher.0, taskleiste_speicher.1);
    bis(|| konfig::TASKLEISTE_SPEICHER.load(Relaxed), "Speicheranzeige wieder an");
    foto("p3_anzeige");
    // Ein Tipp in ein Fenster davor verstellt den Regler dahinter nicht
    kern::starte_name("notizen").unwrap();
    std::thread::sleep(Duration::from_millis(900));
    f.tippen(regler_x(3, 1, 10), regler_lage().1);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(konfig::HELLIGKEIT.load(Relaxed), 9, "Regler unter einem anderen Fenster");
    for p in kern::liste().iter().filter(|p| p.name == "notizen") {
        kern::beende(p.pid);
    }
    bis(|| !kern::liste().iter().any(|p| p.name == "notizen"), "Notizen zu");
    std::thread::sleep(Duration::from_millis(400));

    // Ton: Lautstärke 6 → 5, Probeton angefordert
    f.seite(Seite::Ton);
    konfig::TON_PROBE.store(false, Relaxed);
    f.tippen(regler_x(5, 0, 10), regler_lage().1);
    bis(|| konfig::LAUTSTAERKE.load(Relaxed) == 5, "Lautstärke 5");
    bis(|| konfig::TON_PROBE.load(Relaxed) && ini(&wurzel).contains("volume=5"), "Probeton, gespeichert");
    // Z140: Weckton wählen (spielt vor), leise beginnen, Tasten und Mitteilungen
    use desktop::toene::{ANSCHWELLEN, HINWEISTON, TASTENTON, WECKTON};
    f.knopf(es::WECKTON + 2);
    bis(|| WECKTON.load(Relaxed) == 2 && ini(&wurzel).contains("alarm_sound=2"), "Weckton Harfe");
    for (i, (an, name)) in [(&ANSCHWELLEN, "alarm_fade"), (&TASTENTON, "key_sound"), (&HINWEISTON, "notify_sound")].into_iter().enumerate() {
        f.knopf(es::TON + i as u32);
        bis(|| an.load(Relaxed) && ini(&wurzel).contains(&format!("{name}=1")), name);
    }
    foto("p3_ton");
    f.knopf(es::TON + 1);
    bis(|| !TASTENTON.load(Relaxed) && ini(&wurzel).contains("key_sound=0"), "Tastenton wieder aus");

    // Akku: ohne Messung klarer Hinweis
    f.seite(Seite::Akku);
    foto("p3_akku");

    // Datum/Zeit: Jahr + 1, Uhr stellen
    let jahr = |u: i64| kern::zeit::datum_aus_tagen(kern::zeit::lokal(u).div_euclid(86_400)).0;
    let vorher = jahr(kern::zeit::unix());
    f.seite(Seite::Zeit);
    f.knopf(es::FELD_PLUS + 2);
    foto("p3_zeit");
    f.knopf(es::UEBERNEHMEN);
    bis(|| jahr(kern::zeit::unix()) == vorher + 1, "Jahr gestellt");
    let gesichert: i64 = ini(&wurzel).lines().find_map(|l| l.strip_prefix("clock=")).unwrap().trim().parse().unwrap();
    assert!((gesichert - kern::zeit::unix()).abs() <= 2, "Uhrzeit gesichert");
    // Zeitzone: die Liste, eine Stadt weiter, die Uhrzeit rückt mit
    let versatz = || kern::zeit::lokal(kern::zeit::unix()) - kern::zeit::unix();
    let vorher = versatz();
    f.knopf(es::ZONE);
    foto("p3_zonen");
    // Vom Rand hereinwischen geht zurück: Der Knopf „Zurück“ steht über der
    // gewählten Zone und ist beim Öffnen nicht zu sehen
    let offen = || desktop::ui::knopf_mitte("einstellungen", es::ZONE + 1 + desktop::zonen::gewaehlt() as u32).is_some();
    assert!(offen(), "Liste der Zeitzonen");
    f.ziehen((3, 200), (120, 204));
    bis(|| !offen() && desktop::ui::knopf_mitte("einstellungen", es::ZONE).is_some(), "zurück bei Datum & Zeit");
    assert_eq!(versatz(), vorher, "Zeitzone unverändert");
    f.knopf(es::ZONE);
    f.knopf(es::ZONE + 1 + desktop::zonen::gewaehlt() as u32 + 2);
    bis(|| versatz() == vorher + 3600, "Athen eine Stunde vor Zürich");
    assert!(ini(&wurzel).contains("timezone=athens"), "gespeichert");
    foto("p3_zone_athen");

    // Touch: Touchpad-Modus an, Layout US
    f.seite(Seite::Touch);
    f.knopf(es::TOUCHPAD);
    bis(sys::eingabe::touchpad, "Touchpad an");
    // im Touchpad-Modus klickt Tippen am Zeiger – erst wieder aus (Zeiger
    // liegt über dem Knopf, siehe touchpad.rs), dann das Layout
    sys::eingabe::touchpad_setzen(false);
    bis(|| ini(&wurzel).contains("touchpad=1"), "Touchpad gespeichert");
    f.knopf(es::LAYOUT + 1);
    bis(|| ini(&wurzel).contains("keyboard=us"), "Layout US");
    foto("p3_touch");

    // Personalisieren: jede Einstellung einmal, gespeichert und angewendet
    f.seite(Seite::Stil);
    foto("z81_personalisieren");
    f.knopf(es::STIL + 2);
    bis(|| kern::thema::oldschool() && ini(&wurzel).contains("style=2"), "KolibriOS");
    foto("z81_oldschool");
    f.knopf(es::STIL + 1);
    bis(|| kern::thema::STIL.load(Relaxed) == 1, "Schlicht");
    f.knopf(es::STIL);
    bis(|| kern::thema::STIL.load(Relaxed) == 0, "Glas");
    f.knopf(es::DESIGN + 1);
    bis(|| kern::dunkel::AN.load(Relaxed) && ini(&wurzel).contains("dark=1"), "dunkel");
    f.knopf(es::DESIGN);
    bis(|| !kern::dunkel::AN.load(Relaxed) && ini(&wurzel).contains("dark=0"), "hell");
    f.knopf(es::GLAS + 2);
    bis(|| ini(&wurzel).contains("glass=2"), "mattes Glas");
    f.knopf(es::AKZENT + 5);
    bis(|| ini(&wurzel).contains("accent=5"), "Akzent Rot");
    f.knopf(es::SYMBOLE + 1);
    bis(|| ini(&wurzel).contains("icons=1"), "Symbole Neu");
    foto("z81_symbole");
    f.knopf(es::MOTIV + 2);
    bis(|| konfig::hintergrund() == Hintergrund::Motiv(2) && ini(&wurzel).contains("wallpaper=m2"), "Motiv Wald");
    // grüner Verlauf, dann Bild aus Datei (Dateidialog)
    f.knopf(es::VERLAUF + 1);
    bis(|| konfig::hintergrund() == Hintergrund::Verlauf(1), "Verlauf grün");
    // Z94: Akzentfarbe automatisch – Grün zum grünen Verlauf, Blau zum
    // blauen Motiv; eine feste Farbe bleibt, was immer dahinter liegt
    let akzent = || kern::thema::AKZENTE[usize::from(kern::thema::AKZENT.load(Relaxed))].0;
    assert_eq!(akzent(), "Red", "fest gewählt");
    f.knopf(es::AKZENT + 9);
    bis(|| akzent() == "Green" && ini(&wurzel).contains("accent=auto"), "Grün zum Verlauf");
    f.knopf(es::MOTIV);
    bis(|| akzent() == "Blue", "Blau zum Motiv");
    f.knopf(es::VERLAUF + 1);
    bis(|| akzent() == "Green", "wieder Grün");
    foto("p3_hintergrund");
    f.knopf(es::BILD);
    bis(|| sys::fenster_liste().iter().any(|f| f.titel == "Open file"), "Dateidialog");
    // jedes sichtbare Bild zeigt eine Vorschau
    bis(|| kolibri::dialog::vorschauen() >= 3, "Vorschaubilder");
    let nachgetragen = foto("z81_dateidialog");
    // Die Bilder kamen einzeln in ihre Zeilen: Ganz neu gezeichnet sieht das
    // Fenster ebenso aus
    kern::fenster::neu_zeichnen(sys::fenster_liste().iter().find(|f| f.titel == "Open file").unwrap().pid);
    let ganz = foto("z81_dateidialog");
    // (die Mitte: Die runden Ecken eines Fensters mischen sich bei jedem
    // Zeichnen von Neuem mit dem, was dort steht)
    let mitte = |f: &Foto| f.teil((84, 24, 472, 262));
    let anders = mitte(&nachgetragen).iter().zip(&mitte(&ganz)).filter(|(a, b)| a != b).count();
    assert_eq!(anders, 0, "nachgetragene Vorschaubilder");
    // Escape schliesst ihn wie „Abbrechen“
    sys::eingabe::taste(27 << 8);
    bis(|| !sys::fenster_liste().iter().any(|f| f.titel == "Open file"), "Escape schliesst den Dateidialog");
    f.knopf(es::BILD);
    bis(|| sys::fenster_liste().iter().any(|f| f.titel == "Open file"), "Dateidialog wieder offen");
    // Einträge: animation, farben, foto …
    f.knopf(kolibri::dialog::KNOPF_EINTRAG + 2);
    bis(|| konfig::hintergrund() == Hintergrund::Bild("/sd0/1/foto.jpg".into()), "Bild als Hintergrund");
    assert!(wurzel.join("settings/wallpaper.rgb").exists());

    // Speicher
    f.seite(Seite::Speicher);
    foto("p3_speicher");

    // Sprache: Deutsch
    f.seite(Seite::Sprache);
    f.knopf(es::SPRACHE + 1);
    bis(|| kern::sprache::aktuell() == kern::sprache::Sprache::Deutsch, "Deutsch");
    bis(|| sys::fenster_liste().iter().any(|f| f.titel == "Einstellungen"), "Titel deutsch");
    foto("p3_sprache_de");

    // Q2: „Ort für das Wetter“ startet die Ortssuche der Wetter-App
    f.seite(Seite::Stil);
    f.knopf(es::WETTER_ORT);
    bis(|| sys::fenster_liste().iter().any(|f| f.titel == "Ort suchen"), "Ortssuche der Wetter-App");
    foto("q2_einstellungen_wetter_ort");
    let wetter: Vec<u32> = kern::liste().iter().filter(|p| p.name == "wetter").map(|p| p.pid).collect();
    assert_eq!(wetter.len(), 1, "eine Wetter-App");
    kern::zwangsbeenden(wetter[0], 2000);
    bis(|| !sys::fenster_liste().iter().any(|f| f.titel == "Ort suchen"), "Ortssuche zu");
    assert!(sys::fenster_liste().iter().any(|f| f.titel == "Einstellungen"), "Einstellungen offen");

    // Einstellungen schliessen → Desktop mit Bild-Hintergrund (deutsch)
    f.tippen(640 - 28, 24);
    bis(|| !sys::fenster_liste().iter().any(|f| f.titel == "Einstellungen"), "geschlossen");
    let schirm = foto("p3_desktop_bild");
    assert!(kern::liste().iter().any(|p| p.name == "@icon"), "@icon läuft noch");
    // Der Hintergrund kommt on demand aus dem System-Heap; @icon behält nur
    // Desktopzustand in seiner 256-KB-Arena.
    let spitze = kern::liste().iter().find(|p| p.name == "@icon").map_or(0, |p| p.heap_spitze);
    println!("@icon Spitze mit Hintergrundbild: {} KB", spitze / 1024);
    assert!(spitze <= 256 * 1024, "@icon braucht mit Hintergrundbild {} KB – 256-KB-Reserve prüfen", spitze / 1024);
    // Pixel rechts oben im Desktop = vorbereitetes Hintergrundbild
    let bild = konfig::hintergrund();
    let soll = desktop::shell::hintergrund_puffer(&bild, false, 640, 360);
    for (x, y) in [(600, 300), (420, 200), (630, 310)] {
        let s = kern::grafik::von565(soll.px[massstab::kante(y) * soll.gw() + massstab::kante(x)]);
        assert_eq!(schirm.bei(x, y), s, "Hintergrundbild bei ({x}, {y})");
    }
    // Z113: in voller Schärfe – so nah am Foto wie dessen eigene Verkleinerung
    let foto = &desktop::bildbetrachter::laden("/sd0/1/foto.jpg").unwrap()[0];
    let genau = desktop::shell::fuellend565(foto, massstab::kante(640) as u32, massstab::kante(360) as u32);
    let abstand = |p: &[u16]| {
        let k = |v: u16, i: u32| (kern::grafik::von565(v) >> (8 * i) & 255) as f64;
        p.iter().zip(&genau).map(|(&a, &b)| (0..3).map(|i| (k(a, i) - k(b, i)).powi(2)).sum::<f64>()).sum::<f64>() / (3 * p.len()) as f64
    };
    println!("Hintergrund: mittlerer quadratischer Fehler {:.1}", abstand(&soll.px));
    assert!(abstand(&soll.px) < 30.0, "unscharf: {:.1}", abstand(&soll.px));
    let datei = wurzel.join("settings/wallpaper.rgb");
    let n = std::fs::metadata(&datei).unwrap().len();
    println!("Hintergrund: {n} Bytes");
    assert!(n < 120_000, "klein genug für die interne Partition");
    // das Rohbild halber Grösse von früher bleibt lesbar (in anderen
    // Massstäben rechnet „@hintergrund“ es erst um)
    let jpeg = std::fs::read(&datei).unwrap();
    let mut roh = [320u32.to_le_bytes(), 180u32.to_le_bytes()].concat();
    roh.extend((0..320 * 180).flat_map(|_| 0x07E0u16.to_le_bytes()));
    std::fs::write(&datei, roh).unwrap();
    assert!(!kern::mass::display().eins() || desktop::shell::hintergrund_puffer(&bild, false, 640, 360).px.iter().all(|&p| p == 0x07E0), "Rohbild");
    std::fs::write(&datei, jpeg).unwrap();

    // „Neustart“: Werte zurücksetzen und aus der ini laden
    konfig::HELLIGKEIT.store(3, Relaxed);
    konfig::GEDREHT.store(false, Relaxed);
    konfig::TASKLEISTE_SPEICHER.store(false, Relaxed);
    konfig::LAUTSTAERKE.store(10, Relaxed);
    kern::sprache::setzen(kern::sprache::Sprache::Englisch);
    desktop::tastatur::layout_setzen(desktop::tastatur::Layout::Ch);
    konfig::laden();
    assert_eq!(konfig::HELLIGKEIT.load(Relaxed), 9);
    assert!(konfig::GEDREHT.load(Relaxed), "Drehung aus der ini");
    assert!(konfig::TASKLEISTE_SPEICHER.load(Relaxed), "Speicheranzeige aus der ini");
    assert_eq!(konfig::LAUTSTAERKE.load(Relaxed), 5);
    assert_eq!(kern::sprache::aktuell(), kern::sprache::Sprache::Deutsch);
    assert_eq!(desktop::tastatur::layout(), desktop::tastatur::Layout::Us);
    assert!(sys::eingabe::touchpad(), "Touchpad-Modus aus der ini");
    sys::eingabe::touchpad_setzen(false);
    assert_eq!(konfig::hintergrund(), Hintergrund::Bild("/sd0/1/foto.jpg".into()));
}
