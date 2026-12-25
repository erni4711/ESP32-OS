//! Z17 (Review 19.12.): Herkunftsliste des Papierkorbs – über 64 KB wird
//! sie ganz gelesen (vorher ging beim nächsten Löschen die Herkunft der
//! übrigen Einträge verloren); lässt sie sich nicht schreiben, kommt die
//! Datei an ihren Ort zurück (sonst läge sie ohne Herkunft im Papierkorb).

use desktop::dateimanager::{in_papierkorb, wiederherstellen};
use kern::KernAlloc;

#[global_allocator]
static A: KernAlloc = KernAlloc;

#[test]
fn herkunft_gross_und_nicht_schreibbar() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_z17_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    let korb = wurzel.join("Papierkorb");
    std::fs::create_dir_all(&korb).unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::datei::einhaengen("/rd/1", &wurzel);

    // 1500 alte Einträge (~110 KB)
    let alt: String = (0..1500).map(|i| format!("eintrag{i:04}.txt\t/rd/1/ein/langer/pfad/zum/ordner/mit/vielen/teilen/eintrag{i:04}.txt\n")).collect();
    assert!(alt.len() > 100 * 1024);
    std::fs::write(korb.join(".herkunft"), &alt).unwrap();
    std::fs::write(wurzel.join("neu.txt"), "neu").unwrap();
    assert_eq!(in_papierkorb("/rd/1/neu.txt", "/rd/1/Papierkorb"), Ok("neu.txt".to_string()));
    let h = std::fs::read_to_string(korb.join(".herkunft")).unwrap();
    assert_eq!(h.lines().count(), 1501, "alle alten Einträge erhalten");
    assert!(h.starts_with(&alt) && h.ends_with("neu.txt\t/rd/1/neu.txt\n"));
    // der letzte alte Eintrag lässt sich noch wiederherstellen
    std::fs::write(korb.join("eintrag1499.txt"), "x").unwrap();
    assert_eq!(wiederherstellen("/rd/1/Papierkorb", "eintrag1499.txt"), Ok("/rd/1/ein/langer/pfad/zum/ordner/mit/vielen/teilen/eintrag1499.txt".to_string()));

    // SD-Karte: Eine Datei, die wie die Liste heisst, wird nicht zur Liste
    let sd = wurzel.join("sd");
    std::fs::create_dir_all(sd.join("ESP32-OS")).unwrap();
    std::fs::create_dir_all(sd.join("a")).unwrap();
    std::fs::write(sd.join("a/.herkunft"), "x.txt\t/rd/1/falsch.txt\n").unwrap();
    kern::datei::einhaengen("/sd0/1", &sd);
    let sdkorb = desktop::dateimanager::papierkorb_von("/sd0/1/a").unwrap();
    let name = in_papierkorb("/sd0/1/a/.herkunft", &sdkorb).unwrap();
    assert_ne!(name, ".herkunft");
    let liste = std::fs::read_to_string(sd.join("ESP32-OS/Papierkorb/.herkunft")).unwrap();
    assert_eq!(liste, format!("{name}\t/sd0/1/a/.herkunft\n"));
    assert_eq!(wiederherstellen(&sdkorb, &name), Ok("/sd0/1/a/.herkunft".to_string()));
    // Eine gefälschte Liste auf der Karte führt nicht in den internen Speicher
    std::fs::write(sd.join("ESP32-OS/Papierkorb/.herkunft"), "x.txt\t/rd/1/boese.ini\ny.txt\t/sd0/1/../../rd/1/boese.ini\n").unwrap();
    for n in ["x.txt", "y.txt"] {
        std::fs::write(sd.join("ESP32-OS/Papierkorb").join(n), "x").unwrap();
        assert!(wiederherstellen(&sdkorb, n).is_err());
        assert!(!wurzel.join("boese.ini").exists() && sd.join("ESP32-OS/Papierkorb").join(n).exists());
    }

    // Herkunftsliste schreibgeschützt: Löschen meldet den Fehler, die Datei
    // bleibt an ihrem Ort
    std::fs::write(wurzel.join("bleibt.txt"), "bleibt").unwrap();
    let mut rechte = std::fs::metadata(korb.join(".herkunft")).unwrap().permissions();
    rechte.set_readonly(true);
    std::fs::set_permissions(korb.join(".herkunft"), rechte.clone()).unwrap();
    assert!(in_papierkorb("/rd/1/bleibt.txt", "/rd/1/Papierkorb").is_err());
    assert_eq!(std::fs::read_to_string(wurzel.join("bleibt.txt")).unwrap(), "bleibt", "zurück am alten Ort");
    assert!(!korb.join("bleibt.txt").exists());
    #[allow(clippy::permissions_set_readonly_false)]
    rechte.set_readonly(false);
    std::fs::set_permissions(korb.join(".herkunft"), rechte).unwrap();
    let _ = std::fs::remove_dir_all(&wurzel);
}
