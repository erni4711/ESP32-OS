//! Z161: freier Arbeitsspeicher in der Taskleiste (Idee und erste Fassung:
//! erni4711). Eingeschaltet wird er mit dem Finger in den Einstellungen; ein
//! Tipp auf die Zahl öffnet den Taskmanager.

use desktop::einstellungen as es;
use desktop::gesten::Gesten;
use desktop::{shell, ui};
use kern::wlan::{Netz, Sicherheit, Simulation};
use kern::{KernAlloc, sys};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

const MB: usize = 1024 * 1024;
static FREI: AtomicUsize = AtomicUsize::new(0);

fn warten(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(10), "Zeitüberschreitung: {was}; Fenster {:?}", sys::fenster_liste().iter().map(|w| w.titel.clone()).collect::<Vec<_>>());
        warten(10);
    }
}

struct Finger {
    g: Gesten,
    t: u64,
}

impl Finger {
    fn tippen(&mut self, p: (i32, i32)) {
        for d in [0, 50] {
            self.g.schritt(self.t + d, [Some(p), None]);
            warten(5);
        }
        for d in [130, 230] {
            self.g.schritt(self.t + d, [None, None]);
            warten(40);
        }
        self.t += 830;
        warten(150);
    }
}

/// Nur die Taskleiste, ohne die Uhr rechts.
fn leiste() -> Vec<u32> {
    let (w, h, px) = sys::foto();
    (h - 44..h).flat_map(|y| px[(y * w) as usize..(y * w + w - 70) as usize].to_vec()).collect()
}

fn foto(name: &str) {
    warten(500);
    let (w, h, px) = sys::foto();
    desktop::bild_schreiben(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/erwartet/{name}.png")), &spatz::image::encode_png(w, h, &px));
}

#[test]
fn freier_speicher_in_der_taskleiste() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_z161_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    let ini = wurzel.join("settings/esp32os.ini");
    std::fs::write(&ini, "[system]\nsetup=1\nstyle=0\nwidgets=0\nanimations=0\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    let netz = Netz { ssid: "Gast".into(), rssi: -50, kanal: 6, sicherheit: Sicherheit::Offen, ax: false };
    assert!(kern::wlan::treiber_setzen(Box::new(Simulation::neu(vec![(netz, String::new())]))));
    kern::zeit::unix_setzen(kern::zeit::tage_aus_datum(2026, 12, 22) * 86_400 + 13 * 3600);
    desktop::konfig::AKKU.store(80, Ordering::Relaxed);
    FREI.store(9 * MB + MB / 2, Ordering::Relaxed);
    desktop::taskmanager::speicher_quelle_setzen(|| [(100 * 1024, 500 * 1024), (FREI.load(Ordering::Relaxed), 32 * MB)]);
    shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    bis(|| kern::glas::desktop().is_some(), "Desktop");
    warten(1500);
    let mut f = Finger { g: Gesten::default(), t: 1000 };
    let ohne = leiste();

    // ab Werk aus: ein anderer Wert ändert nichts
    FREI.store(5 * MB, Ordering::Relaxed);
    warten(2500);
    assert!(leiste() == ohne, "ausgeschaltet zeigt die Leiste nichts");

    es::oeffnen("style");
    bis(|| ui::knopf_mitte("einstellungen", es::STIL).is_some(), "Personalisieren");
    // (bis zu den Farben darunter rollen, dann steht der Schalter ganz da)
    ui::knopf_holen("einstellungen", es::AKZENT).expect("Akzentfarben");
    warten(600);
    f.tippen(ui::knopf_mitte("einstellungen", es::LEISTE_SPEICHER).expect("Schalter"));
    bis(|| ui::knopf_mitte("@taskbar", 7).is_some(), "Anzeige in der Leiste");
    assert!(desktop::konfig::nachsehen(&ini).unwrap().contains("taskbar_memory=1"));
    for p in ["rechner", "uhr", "kalender"] {
        shell::starten(p);
        bis(|| kern::liste().iter().any(|q| q.name == p), p);
        warten(600);
    }
    foto("z161_speicher");

    // neuer Wert: spätestens nach zwei Sekunden da
    let vorher = leiste();
    FREI.store(3 * MB, Ordering::Relaxed);
    bis(|| leiste() != vorher, "neuer Wert");

    f.tippen(ui::knopf_mitte("@taskbar", 7).unwrap());
    bis(|| sys::fenster_liste().iter().any(|w| w.aktiv && w.titel == "Task manager"), "Taskmanager");
    // noch ein Tipp öffnet keinen zweiten
    f.tippen(ui::knopf_mitte("@taskbar", 7).unwrap());
    warten(500);
    assert_eq!(kern::liste().iter().filter(|p| p.name == "taskmanager").count(), 1);

    // im Stil „KolibriOS“ bleibt die Leiste, wie sie war
    desktop::konfig::stil_setzen(kern::thema::OLDSCHOOL);
    warten(1500);
    assert!(ui::knopf_mitte("@taskbar", 7).is_none(), "nicht im Stil „KolibriOS“");
    desktop::konfig::stil_setzen(0);
    bis(|| ui::knopf_mitte("@taskbar", 7).is_some(), "wieder da");
    let _ = std::fs::remove_dir_all(&wurzel);
}
