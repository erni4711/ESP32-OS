//! Wetter zum ersten Mal, ohne WLAN: Die Ortssuche fände nichts, also sagt das
//! Programm zuerst, was fehlt, und öffnet keinen Dialog. Ist das WLAN da,
//! bittet es um den Ort.
use desktop::ui;
use desktop::wetter::{K_ORT, K_WLAN};
use kern::wlan::{Netz, Sicherheit, Simulation};
use kern::{KernAlloc, sys};
use std::path::Path;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(15), "Zeitüberschreitung: {was}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn erst_das_wlan_dann_der_ort() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_wetter_ohne_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    let netz = Netz { ssid: "Test".into(), rssi: -50, kanal: 6, sicherheit: Sicherheit::Wpa2, ax: false };
    assert!(kern::wlan::treiber_setzen(Box::new(Simulation::neu(vec![(netz, "geheim123".into())]))));
    let t0 = Instant::now();
    let wache = || _ = kern::wlan::wache(t0.elapsed().as_millis() as u64);
    bis(
        || {
            wache();
            kern::wlan::vorhanden()
        },
        "Funkteil da",
    );
    kern::starte_name("wetter").unwrap();
    let gibt = |id: u32| ui::knopf_holen("wetter", id).is_some();
    bis(|| gibt(K_WLAN), "Knopf zum WLAN");
    std::thread::sleep(Duration::from_millis(600));
    let dialog = || sys::fenster_liste().iter().any(|f| f.titel == "Search place");
    assert!(!dialog() && gibt(K_ORT), "kein Dialog; der Ort lässt sich trotzdem wählen");
    let (w, h, px) = sys::foto();
    let bilder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&bilder.join("wetter_ohne_wlan.png"), &spatz::image::encode_png(w, h, &px));
    kern::wlan::verbinden("Test", "geheim123", false).unwrap();
    bis(
        || {
            wache();
            !gibt(K_WLAN)
        },
        "bittet um den Ort, sobald das WLAN da ist",
    );
    assert!(!dialog() && gibt(K_ORT), "ohne Dialog ungefragt");
    let _ = std::fs::remove_dir_all(&wurzel);
}
