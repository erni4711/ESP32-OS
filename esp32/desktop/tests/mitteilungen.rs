//! Z90-Nachweis (PC): Mitteilungen bleiben nach dem Verschwinden in einer
//! Liste, die Schnelleinstellungen zeigen sie (blättern, löschen); solange
//! etwas ungelesen ist, zeigt die Taskleiste einen Punkt.

use desktop::gesten::Gesten;
use desktop::notify::{UNGELESEN, verlauf};
use desktop::schnell::K_LEEREN;
use kern::{KernAlloc, sys};
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

mod massstab;
use massstab::Foto;

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn da(name: &str) -> bool {
    kern::liste().iter().any(|p| p.name == name && !p.endet)
}

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(10), "Zeitüberschreitung: {was}; {:?}", verlauf());
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Farbe des Punkts rechts oben neben der Uhr.
fn punkt() -> u32 {
    Foto::jetzt().bei(640 - 13, 360 - desktop::shell::LEISTE_H + 13)
}

#[test]
fn mitteilungen_bleiben_in_der_liste() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_z90_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    massstab::setzen();
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    // feste Zeit (Dienstag, 22.12.2026 14:35)
    kern::zeit::zone_setzen(3600, true);
    kern::zeit::unix_setzen(kern::zeit::utc_aus_lokal(kern::zeit::tage_aus_datum(2026, 12, 22) * 86_400 + 14 * 3600 + 35 * 60 + 5));
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2000));

    // ohne Mitteilungen: Schnelleinstellungen wie immer, ohne Karte
    kern::starte_name("@schnell").unwrap();
    bis(|| desktop::ui::knopf_holen("@schnell", 2).is_some(), "Schnelleinstellungen");
    let breite = || sys::fenster_liste().iter().find(|f| f.titel == "@schnell").map(|f| kern::vorschau::lage(f.slot).unwrap().2);
    let schmal = breite().unwrap();
    assert!(desktop::ui::knopf_mitte("@schnell", K_LEEREN).is_none());
    kern::starte_name("@schnell").unwrap();
    bis(|| !da("@schnell"), "zu");
    let ohne = punkt();

    for i in 1..=5 {
        kern::datei::starten("/sys/@notify", &format!("\"Nummer {i}\\nText dazu\" -tI"));
        bis(|| verlauf().len() == i, "gemerkt");
    }
    let v = verlauf();
    assert_eq!((v[0].titel.as_str(), v[0].text.as_str(), v[0].symbol), ("Nummer 5", "Text dazu", Some('I')));
    assert_eq!(UNGELESEN.load(Relaxed), 5);
    bis(|| !da("@notify"), "alle verschwunden");
    bis(|| punkt() != ohne, "Punkt bei der Uhr");

    // der Tipp auf die Uhr zeigt sie (sonst öffnet er den Kalender)
    for tasten in [0, 1, 0] {
        sys::eingabe::maus(600, 336, tasten);
        std::thread::sleep(Duration::from_millis(50));
    }
    bis(|| desktop::ui::knopf_holen("@schnell", K_LEEREN).is_some(), "mit Liste");
    assert!(!da("kalender"));
    assert!(breite().unwrap() > schmal + 300, "breiter mit der Karte");
    assert_eq!(UNGELESEN.load(Relaxed), 0, "gelesen");
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(punkt(), ohne, "Punkt weg");
    let foto = |name: &str| {
        Foto::jetzt().ablegen(name);
    };
    foto("z90_mitteilungen");
    // blättern (Wischen über der Liste)
    let mut g = Gesten::default();
    let mut t = 1000;
    for i in 0..=8 {
        g.schritt(t, [Some((200, 290 - 12 * i)), None]);
        t += 25;
        std::thread::sleep(Duration::from_millis(20));
    }
    g.schritt(t, [None, None]);
    std::thread::sleep(Duration::from_millis(400));
    foto("z90_geblaettert");
    // löschen
    let (x, y) = desktop::ui::knopf_holen("@schnell", K_LEEREN).unwrap();
    t += 1000;
    for (d, p) in [(0, Some((x, y))), (60, Some((x, y))), (140, None), (900, None)] {
        g.schritt(t + d, [p, None]);
        std::thread::sleep(Duration::from_millis(30));
    }
    bis(|| verlauf().is_empty(), "geleert");
    bis(|| desktop::ui::knopf_mitte("@schnell", K_LEEREN).is_none(), "Knopf weg");
    assert!(da("@schnell"));
    // Review 22.12.: ein zweiter Tipp auf die Uhr öffnet den Kalender, die
    // Schnelleinstellungen bleiben nicht dahinter stehen (Regler)
    for tasten in [0, 1, 0] {
        sys::eingabe::maus(600, 336, tasten);
        std::thread::sleep(Duration::from_millis(50));
    }
    bis(|| da("kalender") && !da("@schnell"), "Kalender statt Schnelleinstellungen");

    // Z107: Mitteilung mit Ziel – der Tipp auf den Hinweis öffnet es …
    let mut tipp = |x: i32, y: i32| {
        t += 1000;
        for (d, p) in [(0, Some((x, y))), (60, Some((x, y))), (140, None), (900, None)] {
            g.schritt(t + d, [p, None]);
            std::thread::sleep(Duration::from_millis(30));
        }
    };
    kern::datei::starten("/sys/@notify", "\"Neues Aussehen\\nHier wählen\" -tI >einstellungen style");
    bis(|| desktop::ui::knopf_holen("@notify", 2).is_some(), "Hinweis mit Ziel");
    assert_eq!(UNGELESEN.load(Relaxed), 1);
    std::thread::sleep(Duration::from_millis(400));
    let (x, y) = desktop::ui::knopf_holen("@notify", 2).unwrap();
    tipp(x, y);
    bis(|| da("einstellungen") && !da("@notify"), "Einstellungen offen");
    assert_eq!(UNGELESEN.load(Relaxed), 0, "geöffnet ist gelesen");
    for p in kern::liste().iter().filter(|p| p.name == "einstellungen") {
        kern::beende(p.pid);
    }
    bis(|| !da("einstellungen"), "Einstellungen zu");
    // … und später auch der auf die Zeile in der Liste
    kern::starte_name("@schnell").unwrap();
    let id = desktop::schnell::K_MITTEILUNG + verlauf()[0].nr;
    bis(|| desktop::ui::knopf_holen("@schnell", id).is_some(), "Zeile antippbar");
    std::thread::sleep(Duration::from_millis(400));
    foto("z107_liste");
    let alt = desktop::ui::knopf_holen("@schnell", id).unwrap();
    // inzwischen kommt eine neue: Sie steht gleich oben, die alte Zeile rückt
    // nach unten und öffnet weiterhin das Ihre
    kern::datei::starten("/sys/@notify", "\"Eben gekommen\" -tI >notizen");
    bis(|| desktop::ui::knopf_mitte("@schnell", id).is_some_and(|k| k.1 > alt.1 + 20), "Zeile rückt nach unten");
    assert_eq!(desktop::ui::knopf_mitte("@schnell", desktop::schnell::K_MITTEILUNG + verlauf()[0].nr), Some(alt), "die neue oben");
    bis(|| UNGELESEN.load(Relaxed) == 0, "zu sehen ist gelesen");
    bis(|| !da("@notify"), "Hinweis verschwunden");
    let (x, y) = desktop::ui::knopf_holen("@schnell", id).unwrap();
    tipp(x, y);
    bis(|| da("einstellungen") && !da("@schnell"), "aus der Liste geöffnet");
    // wegwischen schliesst, ohne zu öffnen
    kern::datei::starten("/sys/@notify", "\"Bleibt nicht\" -dI >notizen");
    bis(|| desktop::ui::knopf_holen("@notify", 2).is_some(), "zweiter Hinweis");
    std::thread::sleep(Duration::from_millis(400));
    let (x, y) = desktop::ui::knopf_holen("@notify", 2).unwrap();
    t += 1000;
    for i in 0..=8 {
        g.schritt(t, [Some((x + 12 * i, y)), None]);
        t += 25;
        std::thread::sleep(Duration::from_millis(20));
    }
    g.schritt(t, [None, None]);
    bis(|| !da("@notify"), "weggewischt");
    std::thread::sleep(Duration::from_millis(300));
    assert!(!da("notizen"), "Wischen öffnet nicht");

    // über einem offenen Fenster bleiben Minimieren und Schliessen frei, auf
    // dem freien Desktop steht die Mitteilung ganz oben
    let lage = |name: &str| {
        let pids: Vec<u32> = kern::liste().iter().filter(|p| p.name == name && !p.endet).map(|p| p.pid).collect();
        kern::fenster::mit_welt(|w| {
            w.slots.iter().flatten().filter(|s| pids.contains(&s.pid)).filter_map(|s| s.fenster.as_ref()).find(|f| f.w > 50).map(|f| {
                (f.y, f.x, f.h, f.knoepfe.iter().filter(|k| k.system).map(|k| (f.x + k.x, f.y + k.y, k.w, k.h)).collect::<Vec<_>>())
            })
        })
    };
    for offen in [true, false] {
        if !offen {
            for p in kern::liste().iter().filter(|p| ["einstellungen", "kalender"].contains(&&*p.name)) {
                kern::beende(p.pid);
            }
            // (auch das Fenster selbst: Am ausgelasteten PC stand es noch
            // da, als das Programm schon beendet war, und sie wich ihm aus)
            let zu = |n: &str| kern::fenster::mit_welt(|w| !w.slots.iter().flatten().any(|s| s.name == n && s.fenster.is_some()));
            bis(|| zu("einstellungen") && zu("kalender"), "alle Fenster zu");
        }
        kern::datei::starten("/sys/@notify", "\"Eine Mitteilung\nmit einem Text, der über mehr als eine Zeile läuft\" -tdI");
        bis(|| lage("@notify").is_some(), "Mitteilung da");
        std::thread::sleep(Duration::from_millis(600));
        let (y, x, h, _) = lage("@notify").unwrap();
        if offen {
            foto("z_mitteilung_fenster");
            assert_eq!(y, 8, "neben den Knöpfen, nicht darunter");
            let knoepfe = lage("einstellungen").unwrap().3;
            assert_eq!(knoepfe.len(), 2, "Minimieren und Schliessen: {knoepfe:?}");
            assert!(knoepfe.iter().all(|k| k.0 >= x + 300 || k.0 + k.2 <= x || k.1 >= y + h), "verdeckt: {knoepfe:?} von {x},{y}");
        } else {
            bis(|| lage("@notify").is_some_and(|l| (l.1 + 300, l.0) == (640 - 8, 8)), "ohne Fenster in der Ecke");
            let x = 640 - 8 - 300;
            // geht jetzt eines auf, macht sie ihm Platz
            kern::starte_name("kalender").unwrap();
            bis(|| lage("@notify").is_some_and(|l| l.1 < x), "weicht aus");
            std::thread::sleep(Duration::from_millis(600));
            foto("z_mitteilung_weicht");
        }
        for p in kern::liste().iter().filter(|p| p.name == "@notify") {
            kern::beende(p.pid);
        }
        bis(|| !da("@notify"), "Mitteilung zu");
    }
    // Quittungen kurz nacheinander lösen sich ab, statt sich bis auf die
    // Knöpfe der nächsten Rückfrage zu stapeln
    for i in 0..4 {
        desktop::notify::erledigt(&format!("Gelöscht {i}"), "");
        std::thread::sleep(Duration::from_millis(900));
        assert_eq!(kern::liste().iter().filter(|p| p.name == "@notify" && !p.endet).count(), 1, "nur die neuste");
        assert_eq!(lage("@notify").unwrap().0, 8, "am selben Platz");
    }
    assert!((0..4).all(|i| verlauf().iter().any(|e| e.titel.contains(&format!("Gelöscht {i}")))), "alle in der Liste");
}
