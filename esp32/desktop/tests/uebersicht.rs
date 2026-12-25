//! Z86-Nachweis (PC): App-Übersicht. Wischen von der Taskleiste nach oben
//! zeigt alle Fenster als Karten; antippen holt eines nach vorn (auch ein
//! minimiertes), nach oben wegwischen oder das Kreuz schliesst es, „Alle
//! schliessen“ alle. Ein Tipp daneben ändert nichts. Im Stil „KolibriOS“ gibt
//! es sie nicht.

use desktop::gesten::Gesten;
use desktop::uebersicht::karte_mitte;
use kern::{KernAlloc, sys, thema};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn da(name: &str) -> bool {
    kern::liste().iter().any(|p| p.name == name && !p.endet)
}

fn bis(sekunden: u64, mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(sekunden), "Zeitüberschreitung: {was}; {:?}", offen());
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

    /// Ziehen in 20-ms-Schritten.
    fn ziehen(&mut self, von: (i32, i32), nach: (i32, i32), schritte: i32) {
        for i in 0..=schritte {
            let p = (von.0 + (nach.0 - von.0) * i / schritte, von.1 + (nach.1 - von.1) * i / schritte);
            self.g.schritt(self.t, [Some(p), None]);
            self.t += 20;
            std::thread::sleep(Duration::from_millis(20));
        }
        self.g.schritt(self.t, [None, None]);
        self.t += 700;
        std::thread::sleep(Duration::from_millis(150));
    }

    /// Von der Taskleiste nach oben wischen.
    fn hoch(&mut self) {
        self.ziehen((330, 345), (330, 240), 7);
    }
}

/// Offene Programmfenster nach Titel.
fn offen() -> Vec<String> {
    sys::fenster_liste().iter().filter(|f| f.ebene == 0 && !f.titel.starts_with('@')).map(|f| f.titel.clone()).collect()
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

fn aktiv() -> String {
    sys::fenster_liste().iter().find(|f| f.aktiv && !f.minimiert).map(|f| f.titel.clone()).unwrap_or_default()
}

#[test]
fn uebersicht_waehlt_und_schliesst() {
    let wurzel = std::env::temp_dir().join("esp32os_z86_test");
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2000));
    let mut f = Finger { g: Gesten::default(), t: 1000 };
    // ohne Fenster öffnet sie nicht
    f.hoch();
    std::thread::sleep(Duration::from_millis(300));
    assert!(!da("@uebersicht"));

    for p in ["kalender", "rechner", "uhr", "umrechner"] {
        kern::starte_name(p).unwrap();
        bis(10, || sichtbar(p), p);
        std::thread::sleep(Duration::from_millis(300));
    }
    weg("rechner");
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(offen().len(), 4);
    let vorn = aktiv();
    let auf = |f: &mut Finger, n: usize| {
        f.hoch();
        bis(3, || da("@uebersicht"), "Übersicht offen");
        bis(3, || karte_mitte(n - 1).is_some(), "Karten");
        std::thread::sleep(Duration::from_millis(400));
        assert!((n..8).all(|i| karte_mitte(i).is_none()), "genau {n} Karten");
    };

    // neben die Karten tippen: alles wie vorher
    auf(&mut f, 4);
    assert_eq!(aktiv(), vorn, "die Übersicht nimmt den Fokus nicht");
    f.tippen(320, 5);
    bis(3, || !da("@uebersicht"), "zu");
    assert_eq!((aktiv(), offen().len()), (vorn.clone(), 4));

    // Review: ein Druck auf die Taskleiste schliesst sie, das Startmenü läge
    // sonst unsichtbar darunter
    auf(&mut f, 4);
    f.tippen(24, 336);
    bis(3, || !da("@uebersicht") && da("@menu"), "Startmenü statt Übersicht");
    f.tippen(24, 336);
    bis(3, || !da("@menu"), "Startmenü zu");
    std::thread::sleep(Duration::from_millis(300));

    // Review: am Kreuz angesetzt und seitlich weggezogen schliesst nichts
    auf(&mut f, 4);
    let (x, y) = karte_mitte(0).unwrap();
    f.ziehen((x, y), (x + 90, y + 4), 6);
    std::thread::sleep(Duration::from_millis(300));
    assert!(da("@uebersicht") && offen().len() == 4, "seitlich ziehen wählt nicht");
    f.tippen(320, 5);
    bis(3, || !da("@uebersicht"), "zu");

    // das minimierte Fenster holen (Reihenfolge wie die Taskleiste)
    auf(&mut f, 4);
    let (x, y) = karte_mitte(1).unwrap();
    f.tippen(x, y);
    bis(3, || !da("@uebersicht") && sichtbar("rechner"), "Rechner geholt");
    assert_ne!(aktiv(), vorn);

    // Karte ein wenig ziehen: bleibt; weit nach oben: geschlossen
    auf(&mut f, 4);
    let (x, y) = karte_mitte(3).unwrap();
    f.ziehen((x, y), (x, y - 25), 6);
    std::thread::sleep(Duration::from_millis(300));
    assert!(da("@uebersicht") && da("umrechner"));
    f.ziehen((x, y), (x, y - 90), 8);
    bis(3, || !da("umrechner"), "weggewischt");
    bis(3, || karte_mitte(3).is_none(), "drei Karten");
    std::thread::sleep(Duration::from_millis(400));

    // Kreuz an der Ecke rechts oben: Lage aus der Mitte und dem Fenster
    let slot = |n: &str| {
        let pid = kern::liste().iter().find(|p| p.name == n && !p.endet).unwrap().pid;
        sys::fenster_liste().iter().find(|f| f.pid == pid).unwrap().slot
    };
    let (_, _, w, h) = kern::vorschau::lage(slot("kalender")).unwrap();
    let (mx, my) = karte_mitte(0).unwrap();
    // drei nebeneinander: 188 breit oder 60 %
    let kw = (188 * 1000 / w).min(600) * w / 1000;
    f.tippen(mx + kw / 2 - 6, my - kw * h / w / 2 + 6);
    bis(3, || !da("kalender"), "Kreuz schliesst");
    std::thread::sleep(Duration::from_millis(500));
    assert!(da("@uebersicht") && da("rechner") && da("uhr"));

    // Review 22.12.: Eine Mitteilung über der Übersicht wegtippen trifft die
    // Karte darunter nicht
    let vorn = aktiv();
    kern::datei::starten("/sys/@notify", "'Eine Mitteilung, die bis über die Karte darunter reicht' -I");
    bis(3, || da("@notify"), "Mitteilung");
    std::thread::sleep(Duration::from_millis(500));
    let unter = (0..2).filter_map(karte_mitte).find(|&(x, _)| x > 340).unwrap();
    f.tippen(unter.0, 40);
    bis(3, || !da("@notify"), "weggetippt");
    std::thread::sleep(Duration::from_millis(300));
    assert!(da("@uebersicht") && da("rechner") && da("uhr"), "Karte darunter bleibt");
    assert_eq!(aktiv(), vorn);

    // Review 22.12.: „Entsperren“ liegt genau über „Alle schliessen“ – die
    // Sperre beendet die Übersicht, die Programme bleiben offen
    {
        use desktop::sperre;
        use std::sync::atomic::Ordering::Relaxed;
        let modus = sperre::MODUS.swap(sperre::SPERRE_AN, Relaxed);
        sperre::schoner_meldung(true);
        bis(5, || sperre::GESPERRT.load(Relaxed), "gesperrt");
        sperre::schoner_meldung(false);
        bis(3, || !da("@uebersicht"), "Übersicht endet mit der Sperre");
        std::thread::sleep(Duration::from_millis(800));
        f.tippen(320, 287);
        bis(5, || !sperre::GESPERRT.load(Relaxed), "entsperrt");
        std::thread::sleep(Duration::from_millis(400));
        assert!(da("rechner") && da("uhr"), "Programme bleiben offen");
        sperre::MODUS.store(modus, Relaxed);
    }
    auf(&mut f, 2);

    // alle schliessen: die Übersicht geht mit
    f.tippen(320, 287);
    bis(5, || !da("rechner") && !da("uhr") && !da("@uebersicht"), "alle zu");
    assert!(offen().is_empty());

    // einmaliger Hinweis beim zweiten Fenster (am Gerät)
    desktop::leiste::HINWEISE.store(true, std::sync::atomic::Ordering::Relaxed);
    kern::starte_name("rechner").unwrap();
    bis(10, || sichtbar("rechner"), "Rechner");
    std::thread::sleep(Duration::from_millis(800));
    assert!(!da("@notify"), "ein Fenster: kein Hinweis");
    kern::starte_name("kalender").unwrap();
    bis(5, || da("@notify"), "Hinweis beim zweiten Fenster");
    assert!(desktop::konfig::nachsehen(&wurzel.join("settings/esp32os.ini")).unwrap().contains("hint_overview"));
    bis(8, || !da("@notify"), "Hinweis geht von selbst");
    desktop::leiste::HINWEISE.store(true, std::sync::atomic::Ordering::Relaxed);
    std::thread::sleep(Duration::from_millis(1200));
    assert!(!da("@notify"), "nur einmal");
    for p in ["rechner", "kalender"] {
        kern::liste().iter().filter(|q| q.name == p).for_each(|q| {
            kern::beende(q.pid);
        });
    }

    // Stil „KolibriOS“: Wischen auf der Leiste tut nichts
    desktop::konfig::stil_setzen(thema::OLDSCHOOL);
    kern::starte_name("uhr").unwrap();
    bis(10, || sichtbar("uhr"), "Uhr");
    std::thread::sleep(Duration::from_millis(300));
    f.hoch();
    std::thread::sleep(Duration::from_millis(400));
    assert!(!da("@uebersicht"));
    assert!(kern::neue_abstuerze().is_empty());
}
