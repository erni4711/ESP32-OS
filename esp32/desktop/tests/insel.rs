//! Z85-Nachweis (PC): Glas-Insel. Läuft im Hintergrund ein Timer und ein
//! Titel, steht in der Taskleiste eine Pille; ein Tipp öffnet die Karte, ihre
//! Tasten bedienen die Programme (Pause, nächster Titel, Timer anhalten), ein
//! Tipp auf die Zeile holt das Programm nach vorn, einer daneben schliesst
//! sie. Endet alles, verschwindet die Pille; im Stil „KolibriOS“ gibt es sie
//! nicht.

use desktop::gesten::Gesten;
use desktop::insel::{K_OEFFNEN, K_ZEILE, taetigkeiten};
use kern::{KernAlloc, sys, thema};
use std::path::Path;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn da(name: &str) -> bool {
    kern::liste().iter().any(|p| p.name == name && !p.endet)
}

fn bis(sekunden: u64, mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(sekunden), "Zeitüberschreitung: {was}; {:?}; {:?}", taetigkeiten(false), kern::neue_abstuerze().len());
        std::thread::sleep(Duration::from_millis(10));
    }
}

struct Finger {
    g: Gesten,
    t: u64,
}

impl Finger {
    fn tippen(&mut self, x: i32, y: i32) {
        for d in [0, 50] {
            self.g.schritt(self.t + d, [Some((x, y)), None]);
            std::thread::sleep(Duration::from_millis(5));
        }
        for d in [130, 230] {
            self.g.schritt(self.t + d, [None, None]);
            std::thread::sleep(Duration::from_millis(40));
        }
        self.t += 830;
        std::thread::sleep(Duration::from_millis(150));
    }

    fn knopf(&mut self, programm: &str, k: u32) {
        let (x, y) = desktop::ui::knopf_holen(programm, k).unwrap_or_else(|| panic!("{programm}: Knopf {k} fehlt; {:?}", taetigkeiten(false)));
        self.tippen(x, y);
    }
}

/// Fenster des Programms minimieren (wie sein Eintrag in der Taskleiste).
fn weg(name: &str) {
    let pid = kern::liste().iter().find(|p| p.name == name && !p.endet).unwrap().pid;
    sys::minimieren(1, pid);
}

fn sichtbar(name: &str) -> bool {
    let pids: Vec<u32> = kern::liste().iter().filter(|p| p.name == name && !p.endet).map(|p| p.pid).collect();
    sys::fenster_liste().iter().any(|f| pids.contains(&f.pid) && !f.minimiert)
}

#[test]
fn insel_zeigt_und_bedient() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_z85_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    let (sys_dir, sd) = (wurzel.join("sys"), wurzel.join("sd"));
    std::fs::create_dir_all(sys_dir.join("settings")).unwrap();
    std::fs::write(sys_dir.join("settings/esp32os.ini"), "[system]\nsetup=1\n").unwrap();
    std::fs::create_dir_all(sd.join("ESP32-OS/Musik")).unwrap();
    let daten = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/daten");
    for n in ["Testton 1.mp3", "Testton 2.mp3"] {
        std::fs::copy(daten.join(n), sd.join("ESP32-OS/Musik").join(n)).unwrap();
    }
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &sys_dir);
    kern::datei::einhaengen("/rd/1", &sys_dir);
    kern::datei::einhaengen("/sd0/1", &sd);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    // Audio-Faden der Firmware: holt den Ton ab
    std::thread::spawn(|| {
        loop {
            kern::ton::dazumischen(&mut [0i16; 512]);
            std::thread::sleep(Duration::from_micros(11_600));
        }
    });
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2000));
    let mut f = Finger { g: Gesten::default(), t: 1000 };
    assert!(!da("@insel"), "ohne Tätigkeit keine Pille");

    // Timer stellen und starten; im Vordergrund zeigt ihn die Uhr selbst
    kern::starte_name("uhr").unwrap();
    bis(10, || desktop::ui::knopf_holen("uhr", desktop::uhr::K_REITER + 2).is_some(), "Uhr offen");
    f.knopf("uhr", desktop::uhr::K_REITER + 2);
    f.knopf("uhr", desktop::uhr::K_T_START);
    bis(3, || da("@insel"), "Pille startet");
    std::thread::sleep(Duration::from_millis(600));
    assert!(!sichtbar("@insel"), "die Uhr ist vorn: keine Pille");
    // Review: ohne Fenster darf sie nicht auf das Neuzeichnen warten – das
    // Ereignis käme endlos wieder und das Programm liefe leer
    let maske = kern::fenster::mit_welt(|w| w.slots.iter().flatten().find(|f| f.name == "@insel").map(|f| f.maske)).unwrap();
    assert_eq!(maske & 1, 0, "Maske {maske:x}");
    weg("uhr");
    bis(3, || sichtbar("@insel"), "Pille mit dem Timer");
    // Review: ein Tipp auf die Taskleiste legt sie nicht über die Pille
    f.tippen(24, 336);
    bis(3, || da("@menu"), "Startmenü");
    f.tippen(24, 336);
    bis(3, || !da("@menu"), "Startmenü zu");
    f.knopf("@insel", K_OEFFNEN);
    bis(3, || desktop::ui::knopf_holen("@inselkarte", K_ZEILE + 1).is_some(), "Karte offen");
    assert!(!sichtbar("@insel"), "die Karte ersetzt die Pille");
    // Pause: der Timer steht
    f.knopf("@inselkarte", K_ZEILE + 1);
    bis(3, || desktop::uhr::timer_stand().is_some_and(|t| !t.2), "Timer angehalten");
    let rest = desktop::uhr::timer_stand().unwrap().0;
    std::thread::sleep(Duration::from_millis(1200));
    assert_eq!(desktop::uhr::timer_stand().unwrap().0, rest, "steht");
    // daneben tippen: zu, die Pille ist wieder da
    f.tippen(100, 60);
    bis(3, || !da("@inselkarte") && sichtbar("@insel"), "Karte zu");

    // Klingelt es, macht die Karte Platz: Der erste Tipp gilt „Stopp“
    std::thread::sleep(Duration::from_millis(400));
    f.knopf("@insel", K_OEFFNEN);
    bis(3, || desktop::ui::knopf_holen("@inselkarte", K_ZEILE).is_some(), "Karte offen");
    desktop::uhr::KLINGELN.store(1, Relaxed);
    bis(3, || sichtbar("uhr") && !da("@inselkarte"), "nur noch die Uhr");
    std::thread::sleep(Duration::from_millis(400));
    f.knopf("uhr", desktop::uhr::K_STOPP);
    bis(3, || desktop::uhr::KLINGELN.load(Relaxed) == 0, "gestoppt");
    weg("uhr");
    bis(3, || sichtbar("@insel"), "Pille wieder da");
    std::thread::sleep(Duration::from_millis(400));

    // auf der Pille nach oben wischen: die App-Übersicht, wie überall auf der
    // Leiste (nicht die Karte)
    let (x, _) = desktop::ui::knopf_holen("@insel", K_OEFFNEN).unwrap();
    for i in 0..=7 {
        f.g.schritt(f.t, [Some((x, 345 - 15 * i)), None]);
        f.t += 20;
        std::thread::sleep(Duration::from_millis(20));
    }
    f.g.schritt(f.t, [None, None]);
    f.t += 700;
    bis(3, || da("@uebersicht"), "Übersicht");
    std::thread::sleep(Duration::from_millis(500));
    assert!(!da("@inselkarte"), "keine Karte");
    f.tippen(320, 5);
    bis(3, || !da("@uebersicht") && sichtbar("@insel"), "Übersicht zu");

    // dazu Musik (stumm): sie läuft, also steht sie vorn
    desktop::konfig::LAUTSTAERKE.store(0, Relaxed);
    kern::datei::starten("/sys/musik", "/sd0/1/ESP32-OS/Musik/Testton 1.mp3");
    bis(10, || desktop::musik::zustand().1, "Musik spielt");
    weg("musik");
    bis(3, || taetigkeiten(true).len() == 2, "zwei Tätigkeiten");
    assert_eq!(taetigkeiten(true)[0].art, desktop::insel::Art::Musik);
    std::thread::sleep(Duration::from_millis(400));
    f.knopf("@insel", K_OEFFNEN);
    bis(3, || desktop::ui::knopf_holen("@inselkarte", K_ZEILE + 12).is_some(), "Karte mit zwei Zeilen");
    // Pause (für ein ruhiges Bild), dann der nächste Titel
    f.knopf("@inselkarte", K_ZEILE + 2);
    bis(3, || !desktop::musik::zustand().1, "Musik angehalten");
    f.knopf("@inselkarte", K_ZEILE + 3);
    bis(5, || desktop::musik::zustand().0.contains('2') && desktop::musik::zustand().1, "nächster Titel spielt");
    assert!(da("@inselkarte"), "die Karte bleibt offen");
    f.knopf("@inselkarte", K_ZEILE + 2);
    bis(3, || !desktop::musik::zustand().1, "Musik angehalten");
    std::thread::sleep(Duration::from_millis(400));
    let k = taetigkeiten(false);
    assert!(k.iter().all(|a| !a.laeuft) && k.iter().any(|a| a.titel == "Testton 2"), "{k:?}");
    // Z87: gesperrt lässt sich die Musik auch bedienen
    f.tippen(100, 60);
    bis(3, || !da("@inselkarte"), "Karte zu");
    desktop::sperre::sperren();
    bis(5, || da("@sperre"), "gesperrt");
    std::thread::sleep(Duration::from_millis(700));
    let (x, y) = desktop::sperre::knopf_mitte(desktop::sperre::K_MEDIEN + 1);
    f.tippen(x, y);
    bis(3, || desktop::musik::zustand().1, "spielt aus der Sperre");
    assert!(da("@sperre"), "bleibt gesperrt");
    std::thread::sleep(Duration::from_millis(500));
    f.tippen(x, y);
    bis(3, || !desktop::musik::zustand().1, "angehalten aus der Sperre");
    if let Ok(o) = std::env::var("Z87_BILD") {
        std::thread::sleep(Duration::from_millis(500));
        let (w, h, px) = sys::foto();
        std::fs::write(o, spatz::image::encode_png(w, h, &px)).unwrap();
    }
    let (x, y) = desktop::sperre::knopf_mitte(desktop::sperre::ENTSPERREN);
    f.tippen(x, y);
    bis(3, || !da("@sperre"), "entsperrt");
    bis(3, || sichtbar("@insel"), "Pille wieder da");
    f.knopf("@insel", K_OEFFNEN);
    bis(3, || desktop::ui::knopf_holen("@inselkarte", K_ZEILE).is_some(), "Karte offen");
    // Zeile antippen: das Programm kommt nach vorn, die Karte geht
    let zeile = taetigkeiten(true).iter().position(|a| a.art == desktop::insel::Art::Musik).unwrap() as u32;
    f.knopf("@inselkarte", K_ZEILE + zeile * 10);
    bis(3, || sichtbar("musik") && !da("@inselkarte"), "Musik vorn");

    // ohne Tätigkeit verschwindet die Pille
    let beenden = |n: &str| kern::liste().iter().filter(|p| p.name == n).for_each(|p| {
        kern::beende(p.pid);
    });
    beenden("musik");
    beenden("uhr");
    bis(5, || !da("@insel"), "Pille weg");

    // Stil „KolibriOS“: keine Pille
    desktop::konfig::stil_setzen(thema::OLDSCHOOL);
    kern::starte_name("uhr").unwrap();
    std::thread::sleep(Duration::from_millis(800));
    f.knopf("uhr", desktop::uhr::K_REITER + 2);
    f.knopf("uhr", desktop::uhr::K_T_START);
    bis(3, || desktop::uhr::timer_stand().is_some(), "Timer läuft");
    weg("uhr");
    std::thread::sleep(Duration::from_millis(1200));
    assert!(!da("@insel"), "KolibriOS ohne Pille");
    desktop::konfig::stil_setzen(thema::GLAS);
    bis(3, || sichtbar("@insel"), "im Glas wieder da");
    // abgeschaltet (Einstellungen, Personalisieren) und wieder an
    desktop::konfig::insel_setzen(false);
    bis(3, || !da("@insel"), "abgeschaltet");
    std::thread::sleep(Duration::from_millis(1200));
    assert!(!da("@insel"), "bleibt aus");
    assert!(desktop::konfig::nachsehen(&sys_dir.join("settings/esp32os.ini")).unwrap().contains("island=0"));
    desktop::konfig::insel_setzen(true);
    bis(3, || sichtbar("@insel"), "wieder an");
    assert!(kern::neue_abstuerze().is_empty());
}
