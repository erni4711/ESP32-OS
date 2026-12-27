//! Ein Programm startet nicht, weil der Speicher fehlt, und für das Fenster der
//! Meldung fehlt er auch: Dann steht sie bei den Mitteilungen. Vorher geschah
//! auf den Tipp gar nichts.
use desktop::notify;
use kern::KernAlloc;
use kern::grafik::TEST_BEREICH_MAX;
use std::sync::atomic::Ordering::Relaxed;

#[global_allocator]
static A: KernAlloc = KernAlloc;

#[test]
fn meldung_steht_in_der_liste() {
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::sprache::setzen(kern::sprache::Sprache::Deutsch);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    // kein Programm bekommt noch einen Bereich
    TEST_BEREICH_MAX.store(0, Relaxed);
    desktop::shell::starten("rechner");
    let v = notify::verlauf();
    assert_eq!((v.len(), notify::UNGELESEN.load(Relaxed)), (1, 1), "{v:?}");
    assert_eq!(v[0].titel, "Programm nicht gestartet");
    assert!(v[0].text.contains("zu wenig Speicher frei") && !v[0].text.contains('\n'), "{}", v[0].text);
    println!("{}: {}", v[0].titel, v[0].text);
}
