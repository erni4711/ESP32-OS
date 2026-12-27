//! „Programm beenden“ im Taskmanager verliert nichts: Ein gesundes Programm
//! schliesst sich wie mit dem × und sichert vorher. Malen hat einen Strich,
//! den noch niemand gespeichert hat; danach liegt das Bild im Ordner. Geht das
//! nicht, bleibt Malen offen; erst ein zweites Mal „Beenden“ gilt trotzdem.

use desktop::gesten::Gesten;
use desktop::malen::{FY, LX, LY, zuletzt};
use desktop::taskmanager::{K_BEENDEN, K_ZEILE};
use kern::{KernAlloc, sys};
use std::path::Path;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn ms(n: u64) {
    std::thread::sleep(Duration::from_millis(n));
}

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(12), "Zeitüberschreitung: {was}; Malen: {:?}", zuletzt());
        ms(10);
    }
}

fn tippen(g: &mut Gesten, t: &mut u64, (x, y): (i32, i32)) {
    for d in [0, 50] {
        g.schritt(*t + d, [Some((x, y)), None]);
        ms(5);
    }
    *t += 130;
    g.schritt(*t, [None, None]);
    ms(60);
    *t += 100;
    g.schritt(*t, [None, None]);
    *t += 600;
    ms(220);
}

/// Alle PNG-Dateien unter `p`.
fn bilder(p: &Path) -> Vec<String> {
    let mut v = Vec::new();
    for e in std::fs::read_dir(p).into_iter().flatten().flatten() {
        let q = e.path();
        if q.is_dir() {
            v.extend(bilder(&q));
        } else if q.extension().is_some_and(|e| e == "png") {
            v.push(q.display().to_string());
        }
    }
    v
}

/// Malen öffnen und einen Strich ziehen.
fn malen(g: &mut Gesten, t: &mut u64) {
    kern::starte_name("malen").unwrap();
    bis(|| sys::fenster_liste().iter().any(|f| f.aktiv && f.titel == "Paint"), "Malen offen");
    ms(600);
    for i in 0..=15 {
        g.schritt(*t, [Some((desktop::malen::FX + 5 + LX + 100 + i * 20, FY + 48 + LY + 100)), None]);
        *t += 16;
        ms(16);
    }
    g.schritt(*t, [None, None]);
    *t += 600;
    bis(|| zuletzt() == "stroke", "Strich");
}

#[test]
fn beenden_sichert_zuerst() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_tm_sichert_{}", std::process::id()));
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
    ms(2500);
    let (mut g, mut t) = (Gesten::default(), 1000u64);
    malen(&mut g, &mut t);
    assert_eq!(bilder(&wurzel), Vec::<String>::new());

    kern::starte_name("taskmanager").unwrap();
    let pid = desktop::taskmanager::liste().iter().find(|p| p.name == "malen").unwrap().pid;
    let wo = |id| desktop::ui::knopf_mitte("taskmanager", id);
    bis(|| wo(K_ZEILE | pid).is_some(), "Zeile von Malen");
    ms(400);
    tippen(&mut g, &mut t, wo(K_ZEILE | pid).unwrap());
    tippen(&mut g, &mut t, wo(K_BEENDEN).unwrap());
    bis(|| !kern::liste().iter().any(|p| p.pid == pid), "Malen beendet");
    assert_eq!(bilder(&wurzel).len(), 1, "das Bild ist gesichert; Malen: {}", zuletzt());

    // Es lässt sich nicht speichern (hier: Wo der Ordner sein sollte, liegt
    // eine Datei)
    std::fs::remove_dir_all(wurzel.join("Zeichnungen")).unwrap();
    std::fs::write(wurzel.join("Zeichnungen"), "").unwrap();
    malen(&mut g, &mut t);
    let pid = desktop::taskmanager::liste().iter().find(|p| p.name == "malen").unwrap().pid;
    let slot = sys::fenster_liste().iter().find(|f| f.titel == "Task manager").unwrap().slot;
    sys::eingabe::aktivieren(slot);
    ms(600);
    bis(|| wo(K_ZEILE | pid).is_some(), "Zeile von Malen");
    tippen(&mut g, &mut t, wo(K_ZEILE | pid).unwrap());
    tippen(&mut g, &mut t, wo(K_BEENDEN).unwrap());
    // (länger als die Frist und das Beenden danach)
    ms(9500);
    assert!(kern::liste().iter().any(|p| p.pid == pid && !p.endet), "Malen bleibt offen");
    tippen(&mut g, &mut t, wo(K_BEENDEN).unwrap());
    bis(|| !kern::liste().iter().any(|p| p.pid == pid), "beim zweiten Mal beendet");
}
