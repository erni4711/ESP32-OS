//! A5-Nachweis (PC): Musikplayer aus dem Startmenü, MP3 aus
//! `/sd0/1/ESP32-OS/Musik` (eigene Testtöne, `werkzeuge/test_mp3.py`).
//! Ein Test-Faden spielt die Rolle des Audio-Fadens der Firmware (holt den
//! Strom in Echtzeit ab) und prüft, dass wirklich die Töne der Dateien
//! ankommen: Titel 1 beginnt mit ~382 Hz, Titel 2 mit ~1916 Hz. Pause hält
//! den Ton an, Weiter spielt an derselben Stelle weiter, nach dem Ende von
//! Titel 1 kommt Titel 2, „nächster“/„zurück“ wechseln, der Regler stellt
//! die Lautstärke.

use desktop::gesten::Gesten;
use desktop::musik::{self, zustand};
use kern::{KernAlloc, sys};
use std::path::Path;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn bis(sekunden: u64, mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(sekunden), "Zeitüberschreitung: {was}; Zustand {:?}; Programme {:?}; Abstürze {:?}", zustand(), kern::liste().iter().map(|p| (p.name, p.heap_belegt, p.heap_groesse)).collect::<Vec<_>>(), kern::neue_abstuerze().iter().map(|(n, e)| format!("{n}: {e:?}")).collect::<Vec<_>>());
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
        std::thread::sleep(Duration::from_millis(150));
    }

    fn ziehen(&mut self, von: (i32, i32), nach: (i32, i32)) {
        for i in 0..=10 {
            let p = (von.0 + (nach.0 - von.0) * i / 10, von.1 + (nach.1 - von.1) * i / 10);
            self.g.schritt(self.t, [Some(p), None]);
            self.t += 20;
            std::thread::sleep(Duration::from_millis(20));
        }
        self.g.schritt(self.t, [None, None]);
        self.t += 700;
        std::thread::sleep(Duration::from_millis(150));
    }

    fn knopf(&mut self, k: u32) {
        let (x, y) = desktop::ui::knopf_holen("musik", k).unwrap_or_else(|| panic!("Knopf {k} fehlt; {:?}", zustand()));
        self.tippen(x, y);
    }
}

fn foto(name: &str) {
    std::thread::sleep(Duration::from_millis(300));
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join(format!("{name}.png")), &spatz::image::encode_png(w, h, &px));
}

/// Abgeholte Ausgabe (links), mit Zeitpunkt jedes Blocks.
type Mitschnitt = Arc<Mutex<Vec<i16>>>;

/// Audio-Faden: alle 11,6 ms 256 Frames abholen (wie die Firmware).
fn audio_faden(m: Mitschnitt) {
    std::thread::spawn(move || {
        let start = Instant::now();
        let mut bloecke = 0u64;
        loop {
            let mut out = [0i16; 512];
            kern::ton::dazumischen(&mut out);
            m.lock().unwrap().extend(out.iter().step_by(2));
            bloecke += 1;
            let soll = Duration::from_micros(bloecke * 256 * 1_000_000 / u64::from(kern::ton::RATE));
            if let Some(w) = soll.checked_sub(start.elapsed()) {
                std::thread::sleep(w);
            }
        }
    });
}

/// RMS und Frequenz (Nulldurchgänge) der letzten `ms` des Mitschnitts.
fn messen(m: &Mitschnitt, ms: u32) -> (f64, f64) {
    let v = m.lock().unwrap();
    let n = (kern::ton::RATE * ms / 1000) as usize;
    let s = &v[v.len().saturating_sub(n)..];
    let rms = (s.iter().map(|&x| f64::from(x) * f64::from(x)).sum::<f64>() / s.len().max(1) as f64).sqrt();
    let null = s.windows(2).filter(|w| (w[0] < 0) != (w[1] < 0)).count();
    (rms, null as f64 / 2.0 / (s.len() as f64 / f64::from(kern::ton::RATE)))
}

#[test]
fn musik_spielt_pause_weiter_naechster() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_a5_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    let sys_dir = wurzel.join("sys");
    let sd = wurzel.join("sd");
    std::fs::create_dir_all(sys_dir.join("settings")).unwrap();
    std::fs::write(sys_dir.join("settings/esp32os.ini"), "[system]\nsetup=1\n").unwrap();
    let musik_dir = sd.join("ESP32-OS/Musik");
    std::fs::create_dir_all(&musik_dir).unwrap();
    let ini = || desktop::konfig::nachsehen(&sys_dir.join("settings/esp32os.ini")).unwrap_or_default();
    let daten = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/daten");
    for n in ["Testton 1.mp3", "Testton 2.mp3"] {
        std::fs::copy(daten.join(n), musik_dir.join(n)).unwrap();
    }
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &sys_dir);
    kern::datei::einhaengen("/rd/1", &sys_dir);
    kern::datei::einhaengen("/sd0/1", &sd);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    let m: Mitschnitt = Arc::new(Mutex::new(Vec::new()));
    audio_faden(m.clone());
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2500));

    let mut f = Finger { g: Gesten::default(), t: 1000 };
    f.tippen(40, 340);
    bis(10, || sys::fenster_liste().iter().any(|w| w.titel == "ESP32-OS"), "Startmenü");
    let (x, y) = desktop::shell::menue_eintrag_mitte("musik").unwrap();
    f.tippen(x, y);
    bis(10, || sys::fenster_liste().iter().any(|w| w.titel == "Music"), "Musik offen");
    // Titel 1 antippen: Ton ~382 Hz kommt an
    f.knopf(musik::K_TITEL);
    bis(10, || zustand().0 == "Testton 1.mp3" && zustand().1, "Titel 1 spielt");
    std::thread::sleep(Duration::from_millis(250));
    let (rms, hz) = messen(&m, 250);
    assert!(rms > 1000.0 && (340.0..430.0).contains(&hz), "Titel 1: RMS {rms:.0}, {hz:.0} Hz");
    bis(10, || zustand().2 >= 1, "Position 0:01");
    foto("a5_spielt");
    // Lautstärke am Regler: antippen, dann ziehen – wirkt sofort, gespeichert
    // beim Loslassen, ohne Probeton
    let laut = || desktop::konfig::LAUTSTAERKE.load(Relaxed);
    let (x, y) = musik::regler_punkt(3);
    f.tippen(x, y);
    bis(5, || laut() == 3 && ini().contains("volume=3"), "Lautstärke 30 %");
    f.ziehen(musik::regler_punkt(3), musik::regler_punkt(6));
    bis(5, || laut() == 6 && ini().contains("volume=6"), "Lautstärke 60 %");
    assert!(!desktop::konfig::TON_PROBE.load(Relaxed), "kein Probeton");
    assert!(zustand().1, "spielt weiter");

    // Pause: Ton weg, Position bleibt
    f.knopf(musik::K_SPIELEN);
    bis(10, || !zustand().1, "Pause");
    std::thread::sleep(Duration::from_millis(400));
    let (rms, _) = messen(&m, 300);
    assert!(rms < 1.0, "Pause ist still: RMS {rms:.1}");
    let pos = zustand().2;
    std::thread::sleep(Duration::from_millis(1200));
    assert_eq!(zustand().2, pos, "Position steht in der Pause");
    foto("a5_pause");
    // Weiter: gleiche Stelle, Ton wieder da
    f.knopf(musik::K_SPIELEN);
    bis(10, || zustand().1, "Weiter");
    std::thread::sleep(Duration::from_millis(400));
    let (rms, _) = messen(&m, 250);
    assert!(rms > 1000.0, "weiter: RMS {rms:.0}");
    assert!(zustand().2 >= pos && zustand().2 <= pos + 1, "weiter an derselben Stelle: {pos} → {}", zustand().2);

    // Ende von Titel 1 (8 s) → Titel 2 (~1916 Hz)
    bis(15, || zustand().0 == "Testton 2.mp3", "automatisch Titel 2");
    std::thread::sleep(Duration::from_millis(400));
    let (rms, hz) = messen(&m, 250);
    assert!(rms > 1000.0 && (1700.0..2150.0).contains(&hz), "Titel 2: RMS {rms:.0}, {hz:.0} Hz");
    // zurück (unter 3 s): Titel 1; nächster: Titel 2
    f.knopf(musik::K_ZURUECK);
    bis(10, || zustand().0 == "Testton 1.mp3" && zustand().1, "zurück → Titel 1");
    f.knopf(musik::K_NAECHSTER);
    bis(10, || zustand().0 == "Testton 2.mp3" && zustand().1, "nächster → Titel 2");
    // letzter Titel zu Ende: Wiedergabe hört auf
    bis(12, || !zustand().1, "Ende der Liste");
    std::thread::sleep(Duration::from_millis(300));
    let (rms, _) = messen(&m, 200);
    assert!(rms < 1.0, "danach still: RMS {rms:.1}");

    // Z33: „Wdh. alle“ – nach dem letzten Titel wieder der erste
    f.knopf(musik::K_WIEDERHOLEN);
    bis(5, || musik::modi() == (false, 1), "Wiederholen: alle");
    f.knopf(musik::K_TITEL + 1);
    bis(10, || zustand().0 == "Testton 2.mp3" && zustand().1, "Titel 2 spielt");
    bis(15, || zustand().0 == "Testton 1.mp3" && zustand().1, "nach dem letzten wieder Titel 1");
    // „Wdh. Titel“ – Titel 1 beginnt nach seinem Ende von vorn
    f.knopf(musik::K_WIEDERHOLEN);
    bis(5, || musik::modi() == (false, 2), "Wiederholen: Titel");
    bis(15, || zustand().2 >= 6, "Titel 1 kurz vor dem Ende");
    bis(10, || zustand().0 == "Testton 1.mp3" && zustand().1 && zustand().2 <= 1, "Titel 1 von vorn");
    // Zufall an (jeder Titel einmal); Bildschirmfoto mit beiden Schaltern
    f.knopf(musik::K_ZUFALL);
    bis(5, || musik::modi() == (true, 2), "Zufall an");
    foto("a5_zufall");
    f.knopf(musik::K_WIEDERHOLEN);
    f.knopf(musik::K_ZUFALL);
    bis(5, || musik::modi() == (false, 0), "beides wieder aus");
    f.knopf(musik::K_SPIELEN);
    bis(10, || !zustand().1, "Pause am Schluss");

    // Ein in „Dateien“ angetipptes Lied spielt im offenen Musikfenster, auch
    // aus einem Ordner, der dort nicht in der Liste steht
    let laeuft = || kern::liste().iter().filter(|p| p.name == "musik" && !p.endet).count();
    let anderer = sd.join("Podcast");
    std::fs::create_dir_all(&anderer).unwrap();
    std::fs::copy(daten.join("Testton 1.mp3"), anderer.join("Folge 7.mp3")).unwrap();
    for (ordner, i, titel, hz_soll) in [("/sd0/1/ESP32-OS/Musik", 1, "Testton 2.mp3", 1850.0..2800.0), ("/sd0/1/Podcast", 0, "Folge 7.mp3", 340.0..1800.0)] {
        kern::datei::starten("/sys/dateimanager", ordner);
        let k = desktop::dateimanager::K_EINTRAG + i;
        bis(10, || desktop::dateimanager::pfad_zuletzt() == ordner && desktop::ui::knopf_mitte("dateimanager", k).is_some(), "Dateien offen");
        // (früher gälte der Tipp als zweiter Teil eines Doppeltipps)
        std::thread::sleep(Duration::from_millis(500));
        let (x, y) = desktop::ui::knopf_mitte("dateimanager", k).unwrap();
        f.tippen(x, y);
        bis(10, || zustand().0 == titel && zustand().1, "Lied aus Dateien spielt");
        std::thread::sleep(Duration::from_millis(400));
        let (rms, hz) = messen(&m, 250);
        assert!(rms > 1000.0 && hz_soll.contains(&hz), "{titel}: RMS {rms:.0}, {hz:.0} Hz");
        assert_eq!(laeuft(), 1, "kein zweites Musikfenster");
        assert!(desktop::ui::knopf_mitte("musik", musik::K_SPIELEN).is_some_and(|_| sys::fenster_liste().iter().any(|w| w.titel == "Music")), "das Fenster ist da");
        kern::fenster::knopf_druecken("dateimanager", 1);
        bis(10, || !kern::liste().iter().any(|p| p.name == "dateimanager"), "Dateien zu");
    }

    // Neu geöffnet: alles, wo Musik liegt, auch was mit Interpret und Album
    // auf eine gewöhnliche Karte kopiert wurde
    kern::fenster::knopf_druecken("musik", 1);
    bis(10, || laeuft() == 0, "Musik zu");
    let album = sd.join("Music/Interpret/Album");
    std::fs::create_dir_all(&album).unwrap();
    std::fs::copy(daten.join("Testton 1.mp3"), album.join("Aus dem Album.mp3")).unwrap();
    std::fs::write(album.join("._Aus dem Album.mp3"), "macOS").unwrap();
    kern::starte_name("musik").unwrap();
    bis(10, || desktop::ui::knopf_mitte("musik", musik::K_TITEL + 2).is_some(), "drei Titel");
    assert!(desktop::ui::knopf_mitte("musik", musik::K_TITEL + 3).is_none(), "nur drei");
    f.knopf(musik::K_TITEL + 2);
    bis(10, || zustand().0 == "Aus dem Album.mp3" && zustand().1, "Titel aus dem Album");
    f.knopf(musik::K_SPIELEN);
    bis(10, || !zustand().1, "Pause ganz am Schluss");

    // Eine kaputte Datei dazwischen hält die übrigen nicht auf
    kern::fenster::knopf_druecken("musik", 1);
    bis(10, || laeuft() == 0, "Musik zu (2)");
    std::fs::write(album.join("Bruch.mp3"), "kein Ton ".repeat(2000)).unwrap();
    std::fs::copy(daten.join("Testton 2.mp3"), album.join("Chor.mp3")).unwrap();
    kern::starte_name("musik").unwrap();
    bis(10, || desktop::ui::knopf_mitte("musik", musik::K_TITEL + 2).is_some(), "fünf Titel");
    f.knopf(musik::K_TITEL + 2);
    bis(10, || zustand().0 == "Aus dem Album.mp3" && zustand().1, "Titel vor dem kaputten");
    bis(15, || zustand().0 == "Chor.mp3" && zustand().1, "der übernächste spielt");
    f.knopf(musik::K_ZURUECK);
    bis(10, || zustand().0 == "Bruch.mp3" && !zustand().1, "von Hand gewählt: gemeldet");
    foto("z_musik_kaputt");

    // „Alle wiederholen“: Auch über kaputte am Ende der Liste geht es weiter,
    // und bei lauter kaputten bleibt es beim ersten davon stehen
    kern::fenster::knopf_druecken("musik", 1);
    bis(10, || laeuft() == 0, "Musik zu (3)");
    let kaputt = |n: usize| (1..=n).for_each(|i| std::fs::write(album.join(format!("Ende {i}.mp3")), "kein Ton ".repeat(2000)).unwrap());
    kaputt(2);
    kern::starte_name("musik").unwrap();
    bis(10, || desktop::ui::knopf_mitte("musik", musik::K_TITEL + 4).is_some(), "sieben Titel");
    f.knopf(musik::K_WIEDERHOLEN);
    bis(5, || musik::modi() == (false, 1), "Wiederholen: alle (2)");
    f.knopf(musik::K_TITEL + 4);
    bis(10, || zustand().0 == "Chor.mp3" && zustand().1, "der letzte ganze Titel");
    bis(15, || zustand().0 == "Testton 1.mp3" && zustand().1, "wieder von vorn");
    kern::fenster::knopf_druecken("musik", 1);
    bis(10, || laeuft() == 0, "Musik zu (4)");
    kaputt(9);
    kern::starte_name("musik").unwrap();
    bis(10, || desktop::ui::knopf_mitte("musik", musik::K_TITEL + 4).is_some(), "vierzehn Titel");
    f.knopf(musik::K_TITEL + 4);
    bis(10, || zustand().0 == "Chor.mp3" && zustand().1, "der letzte ganze Titel (2)");
    bis(15, || zustand().0 == "Ende 1.mp3" && !zustand().1, "beim ersten kaputten");
    std::thread::sleep(Duration::from_millis(1000));
    assert_eq!((zustand().0.as_str(), zustand().1), ("Ende 1.mp3", false), "bleibt dort");

    // In „Dateien“ umbenannt, während die Liste offen ist: Sie zeigt den neuen
    // Namen, und das Lied spielt
    kern::fenster::knopf_druecken("musik", 1);
    bis(10, || laeuft() == 0, "Musik zu (5)");
    kern::starte_name("musik").unwrap();
    bis(10, || desktop::ui::knopf_mitte("musik", musik::K_TITEL + 2).is_some(), "Liste offen");
    assert_eq!(kern::datei::umbenennen("/sd0/1/Music/Interpret/Album/Aus dem Album.mp3", "Abendlied.mp3"), kern::datei::OK);
    std::thread::sleep(Duration::from_millis(1500));
    f.knopf(musik::K_TITEL + 2);
    bis(10, || zustand().0 == "Abendlied.mp3" && zustand().1, "das umbenannte Lied");
}
