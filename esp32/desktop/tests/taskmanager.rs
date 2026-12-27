//! A6-Nachweis (PC): Taskmanager aus dem Startmenü per Touch, Liste mit
//! Fäden und Speicher, Programm antippen, „Beenden“. Das Testprogramm
//! `endlostest` ruft keine Systemfunktion mehr: kooperativ endet es nie,
//! nach 2 s greift das Zwangsbeenden. Am PC lassen sich Threads nicht
//! anhalten – das Fenster verschwindet, der Thread läuft weiter, bis der Test
//! ihn freigibt (Meldung „liess sich nicht anhalten“); das echte Anhalten
//! prüft `kern/tests/zwang.rs` und am Board der Autopilot. Ausserdem:
//! Systemdienste lassen sich nicht beenden, Beenden ohne Auswahl.

use desktop::gesten::Gesten;
use desktop::taskmanager::{FY, LISTE_Y, beenden_lage, zeile_h};
use kern::{KernAlloc, sys};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

mod massstab;
use massstab::Foto;

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(10), "Zeitüberschreitung: {was}; Fenster: {:?}", sys::fenster_liste().iter().map(|f| f.titel.clone()).collect::<Vec<_>>());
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

fn foto(name: &str) {
    std::thread::sleep(Duration::from_millis(300));
    Foto::jetzt().ablegen(name);
}

fn da(titel: &str) -> bool {
    sys::fenster_liste().iter().any(|f| f.titel == titel)
}

fn laeuft(name: &str) -> bool {
    kern::liste().iter().any(|p| p.name == name)
}

/// Arbeitsbereich des Taskmanagers (Rand 5, Kopf 48).
const AX: i32 = 15;
const AY: i32 = FY + 48;

fn zeile(i: usize) -> (i32, i32) {
    (AX + 120, AY + LISTE_Y + i as i32 * zeile_h() + zeile_h() / 2)
}

fn beenden() -> (i32, i32) {
    let (x, y, b, h) = beenden_lage();
    (AX + x + b / 2, AY + y + h / 2)
}

/// Statuszeile (links vom Knopf) zeigt das Warnzeichen (orange)?
fn status_rot() -> bool {
    let (_, y, _, h) = beenden_lage();
    Foto::jetzt().teil((AX + 8, AY + y, 412, h)).into_iter().any(|p| {
        let (r, g, b) = ((p >> 16 & 255) as i32, (p >> 8 & 255) as i32, (p & 255) as i32);
        r > g + 50 && r > b + 80
    })
}

#[test]
fn taskmanager_beendet_haengendes_programm() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_a6_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    massstab::setzen();
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2500));

    // Hängendes Programm (nicht im Menü)
    kern::starte_name("endlostest").unwrap();
    bis(|| da("Endless loop"), "Endlostest offen");

    // Taskmanager über das Startmenü
    let mut f = Finger { g: Gesten::default(), t: 1000 };
    f.tippen(40, 340);
    bis(|| da("ESP32-OS"), "Startmenü");
    // Ordner „System“ im Startmenü, darin der Eintrag
    let (x, y) = desktop::shell::menue_eintrag_mitte("@system").unwrap();
    f.tippen(x, y);
    std::thread::sleep(Duration::from_millis(600));
    let (x, y) = desktop::shell::menue_eintrag_mitte_in("system", "taskmanager").unwrap();
    f.tippen(x, y);
    bis(|| da("Task manager"), "Taskmanager offen");
    let liste = desktop::taskmanager::liste();
    assert_eq!(liste[0].name, "endlostest", "Anwendungen zuerst: {:?}", liste.iter().map(|p| p.name).collect::<Vec<_>>());
    assert_eq!(liste[1].name, "taskmanager");
    assert!(liste.iter().any(|p| p.name == "@taskbar"));
    assert!(liste.iter().all(|p| p.heap_groesse > 0));
    foto("a6_liste");

    // Beenden ohne Auswahl: Hinweis
    let (bx, by) = beenden();
    f.tippen(bx, by);
    bis(status_rot, "Hinweis ohne Auswahl");
    foto("a6_ohne_auswahl");
    // Der Hinweis bleibt lesbar, auch wenn sich darunter Zahlen ändern, und
    // geht nach ein paar Sekunden von selbst
    std::thread::sleep(Duration::from_millis(2500));
    assert!(status_rot(), "Hinweis steht noch");
    bis(|| !status_rot(), "Hinweis geht von selbst");

    // Systemdienst: lässt sich nicht beenden
    let i = desktop::taskmanager::liste().iter().position(|p| p.name == "@taskbar").unwrap();
    assert!(i < desktop::taskmanager::ZEILEN);
    let (x, y) = zeile(i);
    f.tippen(x, y);
    f.tippen(bx, by);
    foto("a6_systemdienst");
    // länger als Wartezeit + Zwang: wäre sie beendet worden, wäre sie jetzt weg
    std::thread::sleep(Duration::from_millis(desktop::taskmanager::WARTE_MS as u64 + 800));
    assert!(laeuft("@taskbar") && da("@taskbar"), "Taskleiste läuft weiter");

    // Endlostest antippen, Beenden: kooperativ geht nichts (keine
    // Systemaufrufe), nach 2 s zwangsweise → Fenster weg
    let (x, y) = zeile(0);
    f.tippen(x, y);
    foto("a6_ausgewaehlt");
    let t = Instant::now();
    f.tippen(bx, by);
    bis(|| !da("Endless loop"), "Fenster des Hängers weg");
    let dauer = t.elapsed();
    assert!(dauer >= Duration::from_millis(1800), "erst kooperativ gewartet: {dauer:?}");
    assert!(da("Task manager"), "Taskmanager läuft weiter");
    std::thread::sleep(Duration::from_millis(600));
    foto("a6_beendet");
    // PC: Thread lief weiter → freigeben, dann ganz aufgeräumt
    assert!(laeuft("endlostest"));
    desktop::taskmanager::ENDLOS_STOPP.store(true, Ordering::Relaxed);
    bis(|| !laeuft("endlostest"), "Endlostest aufgeräumt");
    assert!(laeuft("@taskbar") && laeuft("taskmanager"));
    std::thread::sleep(Duration::from_millis(1200));
    foto("a6_liste_nachher");
    assert_eq!(desktop::taskmanager::liste()[0].name, "taskmanager");

    // Mehr Programme als Zeilen: die Liste rollt unter dem Finger, ein Tipp
    // trifft danach die Zeile, die jetzt dort steht
    for p in ["rechner", "uhr", "kalender", "sudoku"] {
        kern::starte_name(p).unwrap();
    }
    std::thread::sleep(Duration::from_millis(1500));
    let slot = sys::fenster_liste().iter().find(|f| f.titel == "Task manager").unwrap().slot;
    sys::eingabe::aktivieren(slot);
    std::thread::sleep(Duration::from_millis(1500));
    foto("a6_viele");
    let v = desktop::taskmanager::liste();
    let (x, y) = zeile(4);
    for i in 0..=10 {
        f.g.schritt(f.t, [Some((x, y - i * 7)), None]);
        f.t += 30;
        std::thread::sleep(Duration::from_millis(30));
    }
    f.t += 200; // kein Schwung
    f.g.schritt(f.t, [Some((x, y - 70)), None]);
    f.t += 50;
    f.g.schritt(f.t, [None, None]);
    f.t += 600;
    std::thread::sleep(Duration::from_millis(500));
    foto("a6_gerollt");
    // zwei Zeilen weiter: dort, wo vorher Zeile 2 stand, steht Zeile 4
    let hier = desktop::ui::knopf_mitte("taskmanager", desktop::taskmanager::K_ZEILE | v[4].pid).expect("Zeile 4 im Bild");
    assert!((hier.1 - zeile(2).1).abs() <= 14, "um den Fingerweg gerollt: {hier:?} statt {:?}", zeile(2));
    f.tippen(hier.0, hier.1);
    f.tippen(bx, by);
    let name = v[4].name;
    assert!(!name.starts_with('@'), "{name}");
    bis(|| !laeuft(name), "gewähltes Programm beendet");

    // Direkt nach dem Rollen gehen auch die Knöpfe daneben: „Beenden“ und
    // das × der Titelleiste (Prüfung 23.12.: beide waren weg)
    std::thread::sleep(Duration::from_millis(600));
    let knopf = || desktop::ui::knopf_mitte("taskmanager", desktop::taskmanager::K_BEENDEN).is_some();
    assert!(knopf());
    f.t += 1000;
    for i in 0..=10 {
        f.g.schritt(f.t, [Some((x, y - 60 + i * 7)), None]);
        f.t += 30;
        std::thread::sleep(Duration::from_millis(20));
    }
    f.g.schritt(f.t, [None, None]);
    f.t += 600;
    std::thread::sleep(Duration::from_millis(400));
    assert!(knopf(), "„Beenden“ nach dem Rollen");
    f.tippen(desktop::breites_fenster().0 + desktop::breites_fenster().1 - 30, FY + 24);
    bis(|| !laeuft("taskmanager"), "× nach dem Rollen");
}
