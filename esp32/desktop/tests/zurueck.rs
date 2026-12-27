//! Z100: Vom linken Rand hereinwischen geht eine Ebene zurück – in Dateien
//! und Kalender, sonst nirgends. Zu kurz, weiter innen begonnen, nach oben oder
//! im Stil „KolibriOS“ geschieht nichts, und auf der obersten Ebene auch nicht.

use desktop::dateimanager::pfad_zuletzt;
use desktop::gesten::Gesten;
use kern::thema::{GLAS, OLDSCHOOL, STIL};
use kern::{KernAlloc, sys};
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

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
    /// Von `von` nach `nach` ziehen; `unterwegs` läuft, bevor er loslässt.
    fn ziehen(&mut self, von: (i32, i32), nach: (i32, i32), unterwegs: impl FnOnce()) {
        for i in 0..=8 {
            let p = (von.0 + (nach.0 - von.0) * i / 8, von.1 + (nach.1 - von.1) * i / 8);
            self.g.schritt(self.t, [Some(p), None]);
            self.t += 16;
        }
        unterwegs();
        self.g.schritt(self.t, [None, None]);
        self.t += 700;
        self.g.schritt(self.t, [None, None]);
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// Blase in der Akzentfarbe (Loslassen gilt) am Rand auf Höhe `y`?
fn blase(y: i32) -> bool {
    let (w, _, px) = sys::foto();
    let a = kern::thema::akzent();
    let nah = |c: u32| (0..3).all(|k| (c >> (8 * k) & 255).abs_diff(a >> (8 * k) & 255) < 12);
    (y - 14..y + 14).flat_map(|yy| (4..46).map(move |x| (yy * w as i32 + x) as usize)).filter(|&i| nah(px[i])).count() > 500
}

#[test]
fn vom_rand_zurueck() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_z100_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    let (sys_dir, sd) = (wurzel.join("sys"), wurzel.join("sd"));
    std::fs::create_dir_all(sys_dir.join("settings")).unwrap();
    std::fs::write(sys_dir.join("settings/esp32os.ini"), "[system]\nsetup=1\n").unwrap();
    std::fs::create_dir_all(sd.join("Fotos/Sommer/Tessin")).unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &sys_dir);
    kern::datei::einhaengen("/rd/1", &sys_dir);
    kern::datei::einhaengen("/sd0/1", &sd);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2000));
    let mut f = Finger { g: Gesten::default(), t: 1000 };
    // ohne Programm: nichts da, keine Blase
    f.ziehen((3, 200), (120, 204), || assert!(!blase(200), "Blase ohne Ziel"));

    kern::datei::starten("/sys/dateimanager", "/sd0/1/Fotos/Sommer/Tessin");
    bis(|| pfad_zuletzt() == "/sd0/1/Fotos/Sommer/Tessin", "Ordner offen");
    std::thread::sleep(Duration::from_millis(300));
    let bleibt = |f: &mut Finger, von, nach, was: &str| {
        f.ziehen(von, nach, || ());
        assert_eq!(pfad_zuletzt(), "/sd0/1/Fotos/Sommer/Tessin", "{was}");
    };
    bleibt(&mut f, (3, 200), (45, 200), "zu kurz");
    bleibt(&mut f, (60, 200), (200, 200), "nicht am Rand begonnen");
    bleibt(&mut f, (3, 200), (60, 90), "nach oben");
    // hinein und wieder hinaus: doch nicht
    f.g.schritt(f.t, [Some((3, 200)), None]);
    f.t += 16;
    f.g.schritt(f.t, [Some((90, 202)), None]);
    bleibt(&mut f, (90, 202), (6, 202), "zurückgeschoben");
    assert!(!blase(200), "Blase wieder weg");

    // zweimal zurück, dann ist oben Schluss
    f.ziehen((3, 200), (110, 208), || assert!(blase(200), "Blase zu sehen"));
    bis(|| pfad_zuletzt() == "/sd0/1/Fotos/Sommer", "eine Ebene");
    f.ziehen((8, 120), (110, 120), || ());
    bis(|| pfad_zuletzt() == "/sd0/1/Fotos", "zweite Ebene");
    f.ziehen((8, 120), (110, 120), || ());
    bis(|| pfad_zuletzt() == "/sd0/1", "Gerät");
    std::thread::sleep(Duration::from_millis(300));
    f.ziehen((8, 120), (110, 120), || assert!(!blase(120), "oben gibt es kein Zurück"));
    assert_eq!(pfad_zuletzt(), "/sd0/1");

    // im Stil „KolibriOS“ bleibt alles, wie es war
    kern::datei::starten("/sys/dateimanager", "/sd0/1/Fotos");
    bis(|| pfad_zuletzt() == "/sd0/1/Fotos", "zweites Fenster");
    std::thread::sleep(Duration::from_millis(300));
    STIL.store(OLDSCHOOL, Relaxed);
    f.ziehen((3, 200), (110, 200), || ());
    assert_eq!(pfad_zuletzt(), "/sd0/1/Fotos", "Stil KolibriOS");
    STIL.store(GLAS, Relaxed);
    f.ziehen((3, 200), (110, 200), || ());
    bis(|| pfad_zuletzt() == "/sd0/1", "wieder an");
}
