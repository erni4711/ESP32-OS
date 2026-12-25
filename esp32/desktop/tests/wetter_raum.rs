//! Z163: Mit einem Fühler (SHT3x) zeigt das Wetter Temperatur und Feuchte im
//! Raum auch ohne Ort und ohne Netz; ohne ihn fragt es wie bisher zuerst nach
//! dem Ort.

use desktop::fuehler::{Messung, setzen};
use desktop::wetter::K_ORT;
use kern::{KernAlloc, sys};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn warten(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(8), "Zeitüberschreitung: {was}");
        warten(20);
    }
}

/// Kopf des Fensters mit der Zeile der Werte (im alten Stil weiter unten).
fn kopf() -> Vec<u32> {
    let (w, _, px) = sys::foto();
    (44..150).flat_map(|y| px[(y * w + 20) as usize..(y * w + 380) as usize].to_vec()).collect()
}

#[test]
fn raum_ohne_ort_und_netz() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_z163_{}", std::process::id()));
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nstyle=0\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    for stil in [0, kern::thema::OLDSCHOOL] {
        kern::thema::STIL.store(stil, std::sync::atomic::Ordering::Relaxed);
        setzen(Some(Messung { zehntelgrad: 214, prozent: 48 }));
        let pid = kern::starte_name("wetter").unwrap();
        bis(|| desktop::ui::knopf_mitte("wetter", K_ORT).is_some(), "Wetter mit den Werten im Raum");
        warten(600);
        assert!(!sys::tastatur_soll().0, "fragt nicht nach dem Ort");
        let (w, h, px) = sys::foto();
        let bild = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/erwartet/z163_ohne_ort_{stil}.png"));
        desktop::bild_schreiben(&bild, &spatz::image::encode_png(w, h, &px));
        // neuer Wert, dann fällt der Fühler aus
        let erst = kopf();
        setzen(Some(Messung { zehntelgrad: 225, prozent: 45 }));
        bis(|| kopf() != erst, "neuer Wert");
        let zweit = kopf();
        setzen(None);
        bis(|| kopf() != zweit, "Werte weg");
        kern::beende(pid);
        warten(300);
        kern::zwangsbeenden(pid, 2000);
        kern::aufraeumen();
    }
    // ohne Fühler: die Ortssuche
    kern::thema::STIL.store(0, std::sync::atomic::Ordering::Relaxed);
    kern::starte_name("wetter").unwrap();
    bis(|| sys::tastatur_soll().0, "ohne Fühler zuerst der Ort");
    let _ = std::fs::remove_dir_all(&wurzel);
}
