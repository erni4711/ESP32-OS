//! Z115-Nachweis (PC): Geänderte Einstellungen gelten sofort und kommen
//! gesammelt in die Datei. Vorher schrieb jeder Wert sie einzeln (am Gerät
//! gegen eine Sekunde, ein Stilwechsel sechsmal).

use desktop::konfig;
use kern::KernAlloc;
use kolibri::libini;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// Wie oft die Datei geschrieben wurde.
static GESCHRIEBEN: AtomicUsize = AtomicUsize::new(0);
/// Beim nächsten Schreiben mittendrin einen Wert ändern.
static DAZWISCHEN: AtomicBool = AtomicBool::new(false);

fn haken(schritt: usize) {
    if schritt == 2 && DAZWISCHEN.swap(false, SeqCst) {
        assert!(konfig::widget_speichern("wert", "neu"));
    }
    if schritt == 6 {
        GESCHRIEBEN.fetch_add(1, SeqCst);
    }
}

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(20), "Zeitüberschreitung: {was}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn gesammelt_und_nichts_verloren() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_sammeln_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    let ini = || std::fs::read_to_string(wurzel.join("settings/esp32os.ini")).unwrap_or_default();
    libini::stromausfall_haken(haken);
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    konfig::laden();

    // ohne Schreibtisch: gleich in die Datei
    assert!(konfig::widget_speichern("wert", "eins"));
    assert!(ini().contains("wert=eins"));
    assert_eq!(GESCHRIEBEN.swap(0, SeqCst), 1);
    // steht schon so da: kein Schreiben
    assert!(konfig::widget_speichern("wert", "eins"));
    assert_eq!(GESCHRIEBEN.load(SeqCst), 0);

    kern::starte_name("@icon").unwrap();
    bis(|| kern::glas::desktop().is_some(), "Schreibtisch");
    std::thread::sleep(Duration::from_millis(300));

    // Stil hin und her samt Hintergrund und Symbolen: gilt gleich, ein Schreiben
    assert!(konfig::stil_setzen(2) && konfig::widget_speichern("wert", "zwei") && konfig::helligkeit_setzen(4));
    assert_eq!(konfig::widget_lesen("wert").as_deref(), Some("zwei"));
    assert_eq!(GESCHRIEBEN.load(SeqCst), 0, "erst, wenn es ruhig ist");
    bis(|| ini().contains("wert=zwei"), "geschrieben");
    let text = ini();
    assert!(text.contains("style=2") && text.contains("brightness=4") && text.contains("wallpaper_1=") && text.contains("icons_1="), "{text}");
    bis(|| GESCHRIEBEN.load(SeqCst) > 0, "gezählt");
    assert_eq!(GESCHRIEBEN.swap(0, SeqCst), 1, "alles in einem Zug");
    assert_eq!(konfig::widget_lesen("wert").as_deref(), Some("zwei"));

    // ändert sich ein Wert mitten im Schreiben, geht der neue nicht verloren
    DAZWISCHEN.store(true, SeqCst);
    assert!(konfig::widget_speichern("wert", "alt"));
    bis(|| ini().contains("wert=alt"), "der alte zuerst");
    assert_eq!(konfig::widget_lesen("wert").as_deref(), Some("neu"));
    bis(|| ini().contains("wert=neu"), "dann der neue");

    // vor einem Neustart: sofort
    assert!(konfig::widget_speichern("wert", "zeile1\r\nzeile2"));
    let gelesen = konfig::widget_lesen("wert");
    assert!(konfig::sichern());
    assert_eq!(libini::lesen(konfig::DATEI, "system", "wert"), gelesen);
    std::fs::remove_dir_all(&wurzel).ok();
}
