//! Der interne Speicher in „Dateien“ und in der Datei-Auswahl, wie am Board:
//! `/sys` und `/rd/1` sind derselbe Ort. Gezeigt wird nur „Intern“, auch wenn
//! „Dateien“ mit „/“ startet; Ordner des Systems stehen in „Dateien“ zuletzt
//! und in der Auswahl gar nicht; das Laufwerk darüber ist direkt wählbar.

use desktop::dateimanager::{K_EINTRAG, K_HOCH, info_zeile, pfad_zuletzt};
use desktop::gesten::Gesten;
use desktop::ui;
use kern::KernAlloc;
use kolibri::dialog::{KNOPF_AB, KNOPF_EINTRAG, KNOPF_ELTERN, Modus, datei_dialog};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

static GEWAEHLT: Mutex<Option<Option<String>>> = Mutex::new(None);

/// Ein Programm, das nach einer Datei fragt (`/sys` wie die C-Programme).
fn auswahl() {
    let r = datei_dialog(Modus::Oeffnen, "/sys", "", (420, 300), (10, 10));
    kern::prozess::kern_abschnitt(|| *GEWAEHLT.lock().unwrap() = Some(r.clone()));
}

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(8), "Zeitüberschreitung: {was} ({})", pfad_zuletzt());
        std::thread::sleep(Duration::from_millis(10));
    }
}

struct Finger {
    g: Gesten,
    t: u64,
}

impl Finger {
    fn knopf(&mut self, programm: &str, id: u32) {
        // Gleich nach dem Öffnen gälte er als zweiter Teil eines Doppeltipps
        std::thread::sleep(Duration::from_millis(400));
        let p = ui::knopf_holen(programm, id).unwrap_or_else(|| panic!("{programm}: Knopf {id}"));
        for s in [Some(p), Some(p), None, None] {
            self.g.schritt(self.t, [s, None]);
            self.t += 60;
            std::thread::sleep(Duration::from_millis(20));
        }
        self.t += 700;
    }
}

#[test]
fn intern_ist_ein_ort() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_intern_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    let (intern, sd) = (wurzel.join("intern"), wurzel.join("sd"));
    for o in ["settings", "doom", "Zeichnungen", "Alben"] {
        std::fs::create_dir_all(intern.join(o)).unwrap();
    }
    std::fs::write(intern.join("settings/esp32os.ini"), "[system]\nsetup=1\nlanguage=en\n").unwrap();
    std::fs::write(intern.join("Zeichnungen/haus.txt"), "x").unwrap();
    std::fs::create_dir_all(&sd).unwrap();
    std::fs::write(sd.join("karte.txt"), "x").unwrap();
    let mut programme = desktop::PROGRAMME.to_vec();
    programme.push(kern::ProgrammEintrag { name: "auswahl", heap_kb: 1024, bild_kb: 0, stapel_kb: 128, start: auswahl });
    kern::init(&kern::PC, programme.leak());
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &intern);
    kern::datei::einhaengen("/rd/1", &intern);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    let mut f = Finger { g: Gesten::default(), t: 1000 };

    // „/“ zeigte „rd“ und „sys“
    let pid = kern::datei::starten("/sys/dateimanager", "/");
    assert!(pid > 0);
    bis(|| pfad_zuletzt() == "/rd/1" && ui::knopf_mitte("dateimanager", K_EINTRAG + 3).is_some(), "Intern offen");
    assert!(ui::knopf_mitte("dateimanager", K_HOCH).is_none(), "über „Intern“ gibt es nichts");
    // Alben, Drawings (Zeichnungen), dann doom und settings
    for (i, name) in ["Alben", "Zeichnungen", "doom", "settings"].iter().enumerate() {
        f.knopf("dateimanager", K_EINTRAG + i as u32);
        bis(|| pfad_zuletzt() == format!("/rd/1/{name}"), name);
        f.knopf("dateimanager", K_HOCH);
        bis(|| pfad_zuletzt() == "/rd/1", "zurück");
    }
    kern::prozess::beende(pid as u32);

    // Auswahl: „Intern“ ohne Ordner des Systems, bei einem Laufwerk zuoberst
    assert!(kern::datei::starten("/sys/auswahl", "") > 0);
    let da = |id| ui::knopf_mitte("auswahl", id).is_some();
    bis(|| da(KNOPF_AB) && da(KNOPF_EINTRAG + 1), "Auswahl");
    assert!(!da(KNOPF_EINTRAG + 2), "Ordner des Systems in der Auswahl");
    assert!(!da(KNOPF_ELTERN), "nur ein Laufwerk");
    // mit Karte: darüber beide Laufwerke, ein Tipp führt direkt hinein
    kern::datei::einhaengen("/sd0/1", &sd);
    f.knopf("auswahl", KNOPF_EINTRAG + 1);
    for _ in 0..2 {
        f.knopf("auswahl", KNOPF_ELTERN);
    }
    assert!(!da(KNOPF_ELTERN) && da(KNOPF_EINTRAG + 1) && !da(KNOPF_EINTRAG + 2), "zwei Laufwerke");
    f.knopf("auswahl", KNOPF_EINTRAG + 1);
    f.knopf("auswahl", KNOPF_EINTRAG + 1);
    f.knopf("auswahl", KNOPF_EINTRAG);
    bis(|| GEWAEHLT.lock().unwrap().is_some(), "gewählt");
    assert_eq!(GEWAEHLT.lock().unwrap().take(), Some(Some("/rd/1/Zeichnungen/haus.txt".into())));

    // Lässt sich ein Ordner nicht lesen, steht der Grund da, nicht „0 Objekte“
    std::fs::create_dir_all(sd.join("Reise")).unwrap();
    let pid = kern::datei::starten("/sys/dateimanager", "/sd0/1");
    assert!(pid > 0);
    bis(|| pfad_zuletzt() == "/sd0/1" && ui::knopf_mitte("dateimanager", K_EINTRAG).is_some(), "Karte offen");
    std::fs::remove_dir_all(sd.join("Reise")).unwrap();
    f.knopf("dateimanager", K_EINTRAG);
    bis(|| pfad_zuletzt() == "/sd0/1/Reise", "Ordner offen");
    bis(|| info_zeile().starts_with("Read: "), &info_zeile());
    f.knopf("dateimanager", K_HOCH);
    bis(|| info_zeile().starts_with("1 item"), &info_zeile());
    kern::prozess::beende(pid as u32);
    let _ = std::fs::remove_dir_all(wurzel);
}
