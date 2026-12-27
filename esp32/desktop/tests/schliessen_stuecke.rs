//! H5: Ein Fenster über die ganze Breite geht zu: In jedem Bild ist nur zu
//! zeichnen, was sich ändert – nicht noch dreimal das ganze Fenster, dessen
//! Bild zuerst stehen bleibt (drei Bildspeicher gehen reihum).

use kern::kacheln::Kachelschirm;
use kern::mass::Mass;
use std::time::{Duration, Instant};

#[test]
fn schliessen_zeichnet_nur_die_kante() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_schliessen_stuecke_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nlanguage=de\nstyle=0\nwidgets=15\nmotion=1\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::mass::display_setzen(Mass::ZWEI);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    let _ = desktop::konfig::stil_setzen(0);
    let mut schirm = Kachelschirm::<3>::default();
    let mut ziel = 0;
    let mut laufen = |ms: u64| {
        let (t, mut v, mut naechstes) = (Instant::now(), Vec::new(), Instant::now());
        while t.elapsed() < Duration::from_millis(ms) {
            let mut masse = (0, 0);
            let neu = schirm.aktualisieren(ziel, &mut |a| masse = (a.anzahl(), (0..a.anzahl()).map(|i| a.stueck(i).flaeche()).sum::<i64>()));
            if neu {
                ziel = (ziel + 1) % 3;
                v.push(masse);
            }
            // (im Takt des Displays)
            naechstes += Duration::from_micros(15_140);
            std::thread::sleep(naechstes.saturating_duration_since(Instant::now()));
        }
        v
    };
    laufen(1500);
    kern::starte_name("einstellungen").unwrap();
    laufen(2500);
    let voll = 640 * 320;
    let f = kern::sys::fenster_liste().into_iter().rev().find(|f| f.ebene == 0 && !f.titel.starts_with('@')).expect("Fenster");
    kern::beende(f.pid);
    let bilder = laufen(500);
    println!("Schliessen: {bilder:?}");
    // (die Leiste und der Schreibtisch darunter kommen dazu)
    let gross = bilder.iter().map(|b| b.1).max().unwrap();
    assert!(bilder.len() >= 8, "nur {} Bilder", bilder.len());
    assert!(gross <= voll * 3 / 4, "{gross} Punkte in einem Bild");
}
