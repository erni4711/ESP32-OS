//! Suche im Startmenü am Waveshare (Massstab 2) mit vollen Ordnern: lange
//! Notizen und viele Dateien müssen neben ihrem Bild in den Heap passen.
#![cfg(target_pointer_width = "64")]
mod rollen_gemeinsam;

use kern::KernAlloc;
use rollen_gemeinsam::Geraet;

#[global_allocator]
static A: KernAlloc = KernAlloc;

#[test]
fn volle_ordner_passen_in_den_heap() {
    let mut d = Geraet::neu("suchew", kern::mass::Mass::ZWEI, |w| {
        std::fs::write(w.join("settings/esp32os.ini"), "[system]\nsetup=1\nlanguage=de\nstyle=0\nwidgets=0\n").unwrap();
        std::fs::create_dir_all(w.join("Notizen")).unwrap();
        for i in 0..80 {
            let mut text = format!("Notiz {i}\n") + &"Äpfel, Birnen und noch ein Satz dazu.\n".repeat(200);
            text += if i == 3 { "zuletzt Rhabarber\n" } else { "Ende\n" };
            std::fs::write(w.join(format!("Notizen/Notiz {i:02}.txt")), text).unwrap();
        }
        std::fs::create_dir_all(w.join("Downloads")).unwrap();
        for i in 0..200 {
            std::fs::write(w.join(format!("Downloads/Heruntergeladenes Bild mit langem Namen {i:03}.jpg")), b"x").unwrap();
        }
    });
    let pid = d.starten("@suche", "");
    d.ruhe(2500);
    "rhab".chars().for_each(desktop::tastatur::senden);
    d.ruhe(800);
    let p = kern::liste().into_iter().find(|p| p.pid == pid && !p.endet);
    let p = p.unwrap_or_else(|| panic!("Suche: {:?}, {:?}", kern::neue_abstuerze(), kern::letzte_volle_belegung()));
    println!("Heap der Suche: {} KB belegt, {} KB höchstens, von {} KB", p.heap_belegt / 1024, p.heap_spitze / 1024, p.heap_groesse / 1024);
    assert!(p.heap_spitze + 64 * 1024 < p.heap_groesse, "zu knapp");
    let (w, h, px) = kern::sys::foto();
    desktop::bild_schreiben(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/suche_waveshare.png"), &spatz::image::encode_png(w, h, &px));
    d.beenden(pid);
    let _ = std::fs::remove_dir_all(&d.wurzel);
}
