//! D3-Nachweis (PC): App-Store per Touch – Doom (eigenes Abbild) entfernen
//! (mit Bestätigung) und wieder installieren (Download simuliert, mit
//! Fortschritt; am Board GitHub-Release mit SHA-256), mitten im Download
//! abbrechen, rollen und das Fenster schliessen, PasswordGen
//! (einkompiliert) entfernen; der Zustand steht in den Einstellungen und gilt
//! nach dem Neuladen, Startmenü-Liste folgt. Fotos.

use desktop::gesten::Gesten;
use kern::{KernAlloc, sys};
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// Simulierte Abbilder: Zustand je Platz, Liste der Vorgänge.
static ABBILD_DA: Mutex<Vec<(String, bool)>> = Mutex::new(Vec::new());
static VORGAENGE: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Der Download hält bei 50 % an, solange das gesetzt ist (Foto).
static HALT: AtomicBool = AtomicBool::new(false);
static BEI_50: AtomicBool = AtomicBool::new(false);
/// Der Server schweigt, ehe der Download anfängt.
static STUMM: AtomicBool = AtomicBool::new(false);
static WARTET: AtomicBool = AtomicBool::new(false);
/// Der Download kommt beschädigt an.
static KAPUTT: AtomicBool = AtomicBool::new(false);

/// Version der Abbilder, soweit bekannt
static ALT: Mutex<Vec<(&str, &str)>> = Mutex::new(Vec::new());

struct Simuliert;

impl kern::aktualisierung::Abbilder for Simuliert {
    fn vorhanden(&self, platz: &str) -> Option<bool> {
        ABBILD_DA.lock().unwrap().iter().find(|(p, _)| p == platz).map(|(_, d)| *d)
    }
    fn fassung(&self, platz: &str) -> Option<String> {
        ALT.lock().unwrap().iter().find(|(p, _)| *p == platz).map(|(_, f)| f.to_string())
    }
    fn installieren(&self, platz: &str, datei: &str, fortschritt: kern::aktualisierung::Fortschritt) -> Result<(), String> {
        while STUMM.load(Relaxed) {
            WARTET.store(true, Relaxed);
            std::thread::sleep(Duration::from_millis(5));
        }
        WARTET.store(false, Relaxed);
        for p in [0, 50, 100] {
            let mut halt = fortschritt(p);
            BEI_50.store(p == 50, Relaxed);
            while !halt && p == 50 && HALT.load(Relaxed) {
                std::thread::sleep(Duration::from_millis(5));
                halt = fortschritt(p);
            }
            if halt {
                BEI_50.store(false, Relaxed);
                merken(&["abgebrochen", platz]);
                return Err(kern::aktualisierung::abgebrochen());
            }
        }
        if KAPUTT.load(Relaxed) {
            return Err(kern::sprache::t("Download damaged, not installed. Try again.", "Download beschädigt, nicht installiert. Versuche es nochmals.").into());
        }
        merken(&["installieren", platz, datei]);
        for e in ABBILD_DA.lock().unwrap().iter_mut().filter(|(p, _)| p == platz) {
            e.1 = true;
        }
        Ok(())
    }
    fn entfernen(&self, platz: &str) -> Result<(), String> {
        merken(&["entfernen", platz]);
        for e in ABBILD_DA.lock().unwrap().iter_mut().filter(|(p, _)| p == platz) {
            e.1 = false;
        }
        Ok(())
    }
}

/// (im Speicher des Systems: Den des Programms gibt es nach dem Schliessen
/// nicht mehr)
fn merken(was: &[&str]) {
    kern::kern_abschnitt(|| VORGAENGE.lock().unwrap().push(was.join(" ")));
}

fn vorgaenge() -> Vec<String> {
    VORGAENGE.lock().unwrap().clone()
}

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(5), "Zeitüberschreitung: {was}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn fnv(px: &[u32]) -> u64 {
    px.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &p| (h ^ u64::from(p)).wrapping_mul(0x100_0000_01b3))
}

fn bild(name: &str) {
    std::thread::sleep(Duration::from_millis(300));
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    std::fs::create_dir_all(&dir).unwrap();
    // Uhr der Taskleiste ausblenden
    let maske: Vec<u32> = px.iter().enumerate().map(|(i, &p)| if i % w >= w - 66 && i / w >= h - 40 { 0 } else { p }).collect();
    let ist = format!("{:016x}", fnv(&maske));
    if std::env::var_os("ERWARTET_NEU").is_some() {
        desktop::bild_schreiben(&dir.join(format!("{name}.png")), &spatz::image::encode_png(w, h, &px));
        std::fs::write(dir.join(format!("{name}.fnv")), &ist).unwrap();
    } else {
        let soll = std::fs::read_to_string(dir.join(format!("{name}.fnv"))).expect("ERWARTET_NEU=1");
        if soll.trim() != ist {
            desktop::bild_schreiben(&dir.join(format!("{name}.ist.png")), &spatz::image::encode_png(w, h, &px));
            panic!("Bild {name} weicht ab");
        }
    }
}

struct Finger {
    g: Gesten,
    t: u64,
}

impl Finger {
    fn tippen(&mut self, (x, y): (i32, i32)) {
        self.g.schritt(self.t, [Some((x, y)), None]);
        self.t += 80;
        std::thread::sleep(Duration::from_millis(5));
        self.g.schritt(self.t, [None, None]);
        self.t += 100;
        std::thread::sleep(Duration::from_millis(30));
        self.g.schritt(self.t, [None, None]);
        self.t += 100;
        std::thread::sleep(Duration::from_millis(300));
    }

    /// Zweimal rasch nacheinander tippen.
    fn doppelt(&mut self, p: (i32, i32)) {
        for f in [Some(p), None, None, Some(p), None, None] {
            self.g.schritt(self.t, [f, None]);
            self.t += 50;
            std::thread::sleep(Duration::from_millis(25));
        }
        self.t += 600;
        std::thread::sleep(Duration::from_millis(500));
    }

    /// Langsam ziehen und stehen lassen (ohne Schwung).
    fn wischen(&mut self, von: (i32, i32), bis: (i32, i32)) {
        for i in 0..=24 {
            let i = i.min(16);
            let p = (von.0 + (bis.0 - von.0) * i / 16, von.1 + (bis.1 - von.1) * i / 16);
            self.g.schritt(self.t, [Some(p), None]);
            self.t += 30;
            std::thread::sleep(Duration::from_millis(20));
        }
        self.g.schritt(self.t, [None, None]);
        self.t += 700;
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn im_startmenue(name: &str) -> bool {
    desktop::shell::anwendungen().iter().any(|a| a.programm == name)
}

#[test]
fn app_store_entfernen_und_installieren() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_appstore_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::datei::einhaengen("/sys", &wurzel);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    *ABBILD_DA.lock().unwrap() = vec![("doomapp".into(), true), ("quakeapp".into(), true)];
    assert!(kern::aktualisierung::abbilder_setzen(Box::new(Simuliert)));
    desktop::konfig::laden();
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@taskbar").unwrap();
    // (ein Fenster, das die Arbeitsfläche füllt, muss sie schon kennen)
    bis(|| kern::fenster::mit_welt(|w| w.arbeitsflaeche.3 + 1 < kern::fenster::hoehe()), "Taskleiste hat ihren Platz");
    let pid = kern::starte_name("appstore").unwrap();
    bis(|| sys::fenster_liste().iter().any(|f| f.pid == pid), "App-Store offen");
    // die Taskleiste trägt das Fenster erst danach ein
    std::thread::sleep(Duration::from_millis(900));
    bild("d3_appstore");
    let mut f = Finger { g: Gesten::default(), t: 1000 };
    let knopf = |z| desktop::ui::knopf_holen("appstore", desktop::appstore::K_ZEILE + z).expect("Knopf");

    // Doom (Zeile 0, eigenes Abbild): erstes Tippen fragt nur nach
    assert!(im_startmenue("@spiel_doom"));
    f.tippen(knopf(0));
    assert!(vorgaenge().is_empty(), "ohne Bestätigung nichts gelöscht");
    assert!(desktop::appstore::sichtbar("@spiel_doom"));
    bild("d3_doom_bestaetigen");
    f.tippen(knopf(0));
    bis(|| !vorgaenge().is_empty(), "Doom entfernt");
    assert_eq!(vorgaenge(), ["entfernen doomapp"]);
    assert!(!desktop::appstore::sichtbar("@spiel_doom") && !im_startmenue("@spiel_doom"), "Doom weg");
    bild("d3_doom_entfernt");
    // gescheitert: der Grund steht da, Doom bleibt weg
    KAPUTT.store(true, Relaxed);
    f.tippen(knopf(0));
    bis(|| desktop::appstore::status_zuletzt().contains("damaged"), "Meldung: gescheitert");
    assert!(!desktop::appstore::sichtbar("@spiel_doom") && !im_startmenue("@spiel_doom"), "nicht installiert");
    bild("d3_doom_gescheitert");
    KAPUTT.store(false, Relaxed);
    // Der Server schweigt: „Abbrechen“ wartet nicht auf ihn
    STUMM.store(true, Relaxed);
    f.tippen(knopf(0));
    bis(|| WARTET.load(Relaxed), "Verbindung zum Download");
    std::thread::sleep(Duration::from_millis(600));
    f.tippen(knopf(0));
    bis(|| desktop::appstore::status_zuletzt().ends_with("Cancelled."), "abgebrochen, obwohl der Server schweigt");
    STUMM.store(false, Relaxed);
    bis(|| !vorgaenge()[1..].is_empty(), "auch der Download ist zu Ende");
    assert_eq!(vorgaenge()[1], "abgebrochen doomapp");
    VORGAENGE.lock().unwrap().pop();
    // wieder installieren (Download simuliert), Fortschritt in der Zeile
    // (ein Doppeltipp bricht nicht gleich wieder ab)
    HALT.store(true, Relaxed);
    f.doppelt(knopf(0));
    bis(|| BEI_50.load(Relaxed), "Download bei 50 %");
    assert!(desktop::appstore::status_zuletzt().ends_with("downloading..."));
    bild("d3_doom_laedt");
    // das Fenster lebt: Die Liste rollt, der Knopf der Zeile bricht ab
    let (x, y) = knopf(0);
    f.wischen((x - 200, y + 150), (x - 200, y + 50));
    bis(|| desktop::appstore::knopf_mitte(0).is_none_or(|p| p.1 < y), "gerollt beim Laden");
    f.wischen((x - 200, y + 50), (x - 200, y + 200));
    bis(|| desktop::appstore::knopf_mitte(0) == Some((x, y)), "zurück");
    // Ein anderer Knopf sagt, warum er jetzt nichts tut
    f.tippen(knopf(1));
    bis(|| desktop::appstore::status_zuletzt().starts_with("Wait for the download"), "Hinweis beim Laden");
    assert!(BEI_50.load(Relaxed) && desktop::appstore::sichtbar("@spiel_quake"), "lädt weiter");
    f.tippen((x, y));
    bis(|| desktop::appstore::status_zuletzt().ends_with("Cancelled."), "Meldung: abgebrochen");
    assert_eq!(vorgaenge()[1], "abgebrochen doomapp");
    assert!(!desktop::appstore::sichtbar("@spiel_doom"), "nicht installiert");
    // Fenster schliessen bricht ebenfalls ab
    f.tippen(knopf(0));
    bis(|| BEI_50.load(Relaxed), "Download läuft wieder");
    // (den Knopf in der Titelleiste legt der Kern an)
    let zu = kern::fenster::mit_welt(|w| {
        let f = w.aktiv().and_then(|s| w.slots[s].as_ref()?.fenster.as_ref()).expect("Fenster");
        let k = f.knoepfe.iter().find(|k| k.system && k.id == 1).expect("Schliessen");
        (f.x + k.x + k.w / 2, f.y + k.y + k.h / 2)
    });
    f.tippen(zu);
    bis(|| !sys::fenster_liste().iter().any(|f| f.pid == pid), "Fenster zu");
    assert_eq!(vorgaenge()[2], "abgebrochen doomapp");
    HALT.store(false, Relaxed);
    let pid = kern::starte_name("appstore").unwrap();
    bis(|| sys::fenster_liste().iter().any(|f| f.pid == pid), "App-Store wieder offen");
    std::thread::sleep(Duration::from_millis(900));
    f.tippen(knopf(0));
    bis(|| vorgaenge().len() == 4, "Doom installiert");
    assert_eq!(vorgaenge()[3], "installieren doomapp doomapp.bin");
    bis(|| desktop::appstore::sichtbar("@spiel_doom") && im_startmenue("@spiel_doom"), "Doom wieder da");
    bild("d3_doom_installiert");

    // PasswordGen (Zeile 4, einkompiliert): sofort entfernt (im Startmenü
    // nur am Board – die C-Programme gibt es nur auf 32 Bit)
    f.tippen(knopf(4));
    bis(|| !desktop::appstore::sichtbar("passwordgen"), "PasswordGen entfernt");
    bild("d3_passwordgen_entfernt");
    let ini = || desktop::konfig::nachsehen(&wurzel.join("settings/esp32os.ini")).unwrap_or_default();
    bis(|| ini().contains("hidden_apps=passwordgen"), "in der Datei ausgeblendet");
    // „Neustart“: Zustand kommt aus den Einstellungen
    desktop::appstore::laden("");
    assert!(desktop::appstore::sichtbar("passwordgen"));
    // Ein Tipp auf „Öffnen“ startet (Zeile 2: Pudding Panik)
    static GESTARTET: AtomicU32 = AtomicU32::new(0);
    desktop::shell::haken_setzen(desktop::shell::Haken { neustart: || {}, werkszustand: || {}, spiel: |_| _ = GESTARTET.fetch_add(1, Relaxed) });
    f.tippen(desktop::ui::knopf_holen("appstore", desktop::appstore::K_OEFFNEN + 2).expect("Öffnen"));
    bis(|| GESTARTET.load(Relaxed) == 1, "Pudding Panik gestartet");
    desktop::konfig::laden();
    assert!(!desktop::appstore::sichtbar("passwordgen") && desktop::appstore::sichtbar("@spiel_doom"));

    f.tippen(knopf(4));
    bis(|| desktop::appstore::sichtbar("passwordgen"), "PasswordGen wieder installiert");
    assert_eq!(vorgaenge().len(), 4, "einkompilierte Programme laden nichts");

    // Z17: Einstellungen nicht schreibbar (statt des Ordners „settings“
    // liegt dort eine Datei) → der Store meldet es, statt „entfernt“ zu
    // zeigen (nach dem Neustart wäre es wieder da)
    let (ordner, beiseite) = (wurzel.join("settings"), wurzel.join("settings_beiseite"));
    std::fs::rename(&ordner, &beiseite).unwrap();
    std::fs::write(&ordner, "keine Einstellungen").unwrap();
    f.tippen(knopf(4));
    bis(|| desktop::appstore::status_zuletzt().contains("not saved"), "Meldung: nicht gespeichert");
    std::fs::remove_file(&ordner).unwrap();
    std::fs::rename(&beiseite, &ordner).unwrap();
    f.tippen(knopf(4));
    bis(|| desktop::appstore::status_zuletzt().ends_with("installed"), "wieder gespeichert");
    assert!(desktop::appstore::sichtbar("passwordgen"));
    // andere Sprache: Die Meldung stünde sonst weiter auf Englisch da
    assert!(desktop::konfig::sprache_setzen(kern::sprache::Sprache::Deutsch));
    bis(|| desktop::appstore::status_zuletzt().is_empty(), "Meldung der alten Sprache weg");
    kern::zwangsbeenden(pid, 2000);

    // K284: Doom ist von früher (ohne Angabe), Quake so neu wie das System
    assert!(desktop::konfig::sprache_setzen(kern::sprache::Sprache::Englisch));
    *ALT.lock().unwrap() = vec![("doomapp", ""), ("quakeapp", desktop::shell::VERSION)];
    let vorher = vorgaenge().len();
    let pid = kern::starte_name("appstore").unwrap();
    bis(|| desktop::ui::knopf_holen("appstore", desktop::appstore::K_NEU).is_some(), "neue Version für Doom");
    assert!(desktop::ui::knopf_holen("appstore", desktop::appstore::K_NEU + 1).is_none(), "Quake ist neu");
    // (die Suche nach Quakes Knopf rollte bis ans Ende)
    desktop::ui::knopf_holen("appstore", desktop::appstore::K_NEU);
    std::thread::sleep(Duration::from_millis(900));
    bild("k284_neue_version");
    KAPUTT.store(true, Relaxed);
    f.tippen(desktop::ui::knopf_holen("appstore", desktop::appstore::K_NEU).unwrap());
    bis(|| desktop::appstore::status_zuletzt().contains("damaged"), "Download kaputt");
    KAPUTT.store(false, Relaxed);
    std::thread::sleep(Duration::from_millis(900));
    f.tippen(desktop::ui::knopf_holen("appstore", desktop::appstore::K_NEU).expect("nochmals"));
    bis(|| desktop::appstore::status_zuletzt().ends_with("installed"), "neue Version da");
    assert_eq!(vorgaenge()[vorher..], ["installieren doomapp doomapp.bin"], "nicht erst entfernt");
    bis(|| desktop::ui::knopf_holen("appstore", desktop::appstore::K_NEU).is_none(), "nichts Neues mehr");
    kern::zwangsbeenden(pid, 2000);
    let _ = std::fs::remove_dir_all(&wurzel);
}
