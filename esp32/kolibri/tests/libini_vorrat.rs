//! Einstellungen beim Start aus dem Speicher: dieselben Werte wie aus der
//! Datei, und jede Änderung gilt sofort. (Eigenes Programm: Der Vorrat ist
//! einer für alle, die übrigen Tests verwürfen ihn.)

use kern::KernAlloc;
use kolibri::libini as ini;

#[global_allocator]
static A: KernAlloc = KernAlloc;

static WAEHREND: std::sync::Mutex<Vec<Option<String>>> = std::sync::Mutex::new(Vec::new());

#[test]
fn vorrat() {
    let dir = std::env::temp_dir().join(format!("esp32os_vorrat_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let schreiben = |n: &str, t: &str| std::fs::write(dir.join(n), t).unwrap();
    schreiben("a.ini", "[system]\r\nstyle=1\r\n; dark=9\r\nDark = 2\r\n[wlan]\r\nstyle=5\r\n");
    schreiben("b.ini", "[system]\r\nstyle=7\r\n");
    kern::init(&kern::PC, &[]);
    kern::datei::einhaengen("/v", &dir);
    let (a, b) = ("/v/a.ini", "/v/b.ini");
    let alle = || [("system", "style"), ("SYSTEM", "dark"), ("wlan", "Style"), ("wlan", "dark"), ("fehlt", "style")].map(|(s, k)| ini::lesen(a, s, k));
    let aus_datei = alle();
    assert_eq!(aus_datei.each_ref().map(|w| w.as_deref()), [Some("1"), Some("2"), Some("5"), None, None]);
    ini::vorrat_anlegen(a);
    assert_eq!(alle(), aus_datei);
    // wirklich aus dem Speicher: die Datei selbst fragt er nicht mehr
    schreiben("a.ini", "[system]\r\nstyle=3\r\n");
    assert_eq!(ini::lesen(a, "system", "style").as_deref(), Some("1"));
    // andere Dateien geht er nichts an
    assert_eq!(ini::lesen(b, "system", "style").as_deref(), Some("7"));
    // Schreiben geht von der Datei aus, nicht vom Vorrat, und verwirft ihn
    assert!(ini::schreiben(a, "system", "accent", "4"));
    assert_eq!(ini::lesen(a, "system", "accent").as_deref(), Some("4"));
    assert_eq!(ini::lesen(a, "system", "style").as_deref(), Some("3"));
    assert_eq!(ini::lesen(a, "system", "dark"), None);
    // loslassen und von selbst verfallen
    ini::vorrat_anlegen(a);
    schreiben("a.ini", "[system]\r\nstyle=4\r\n");
    ini::vorrat_loslassen();
    assert_eq!(ini::lesen(a, "system", "style").as_deref(), Some("4"));
    ini::vorrat_anlegen(a);
    schreiben("a.ini", "[system]\r\nstyle=6\r\n");
    std::thread::sleep(std::time::Duration::from_millis(5200));
    assert_eq!(ini::lesen(a, "system", "style").as_deref(), Some("6"));
    // Während ein anderer speichert, liest niemand die Datei: Der alte Inhalt
    // gilt aus dem Speicher, danach der neue
    ini::stromausfall_haken(|_| {
        let w = ini::lesen("/v/a.ini", "system", "style");
        WAEHREND.lock().unwrap().push(w);
    });
    assert!(ini::schreiben(a, "system", "style", "8"));
    ini::stromausfall_haken(|_| {});
    let waehrend = std::mem::take(&mut *WAEHREND.lock().unwrap());
    assert_eq!(waehrend, vec![Some("6".to_string()); ini::SCHRITTE], "beim Speichern");
    assert_eq!(ini::lesen(a, "system", "style").as_deref(), Some("8"));
    // Anlegen, während ein anderer schreibt: Was geschrieben ist, gilt
    let fertig = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|s| {
        s.spawn(|| {
            while !fertig.load(std::sync::atomic::Ordering::Relaxed) {
                ini::vorrat_anlegen(a);
            }
        });
        let alt = (0..50).map(|i| i.to_string()).find(|n| {
            assert!(ini::schreiben(a, "system", "style", n));
            ini::lesen(a, "system", "style").as_deref() != Some(n)
        });
        fertig.store(true, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(alt, None, "nach dem Schreiben noch der alte Wert");
    });
    // ohne Datei gibt es keinen
    ini::vorrat_anlegen("/v/fehlt.ini");
    assert_eq!(ini::lesen("/v/fehlt.ini", "system", "style"), None);
    let _ = std::fs::remove_dir_all(&dir);
}
