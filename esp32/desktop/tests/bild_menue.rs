//! Z114-Nachweis (PC): Menü zum Bild im Bildbetrachter – als Hintergrund
//! nehmen und in den Papierkorb legen, danach stimmt auch die Galerie. Im
//! Stil „KolibriOS“ gibt es das Menü nicht.

use desktop::bildbetrachter::{K_GALERIE, K_MENUE, stand};
use desktop::galerie::K_BILD;
use desktop::konfig::{self, Hintergrund};
use kern::{KernAlloc, sys};
use std::path::Path;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(20), "Zeitüberschreitung: {was}; zeigt: {}; Fenster {:?}", stand(), sys::fenster_liste().iter().map(|f| f.titel.clone()).collect::<Vec<_>>());
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn offen(titel: &str) -> bool {
    sys::fenster_liste().iter().any(|f| f.titel == titel || f.titel.starts_with(&format!("{titel} - ")))
}

fn foto(name: &str) {
    std::thread::sleep(Duration::from_millis(600));
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join(format!("{name}.png")), &spatz::image::encode_png(w, h, &px));
}

fn tippen((x, y): (i32, i32)) {
    sys::eingabe::maus(x, y, 1);
    std::thread::sleep(Duration::from_millis(60));
    sys::eingabe::maus(x, y, 0);
    std::thread::sleep(Duration::from_millis(120));
}

fn knopf(id: u32) -> Option<(i32, i32)> {
    desktop::ui::knopf_mitte("bildbetrachter", id)
}

const HINTERGRUND: usize = 0;
const LOESCHEN: usize = 1;

/// Eintrag `i` im Menü zum Bild antippen.
fn menue(i: usize) {
    let k = knopf(K_MENUE).expect("Knopf fürs Menü");
    tippen(k);
    std::thread::sleep(Duration::from_millis(300));
    if i == 0 {
        foto("z114_menue");
    }
    tippen(kolibri::dialog::kontextmenue_mitte(k.0, k.1, &["Set as wallpaper", "Delete"], i));
}

/// Mitte von „Löschen“ bzw. „Abbrechen“ in der Rückfrage (430 breit, mittig;
/// die Nummern der Knöpfe hat auch das Fenster darunter).
fn rueckfrage(ja: bool) -> (i32, i32) {
    let (w, h) = (430, 48 + 5 + 8 + 44 + 10 + 42 + 10);
    let (x, y) = ((640 - w) / 2, (360 - 48 - h) / 2);
    (x + w - 18 - 62 - if ja { 0 } else { 132 }, y + h - 10 - 21)
}

fn bestaetigen() {
    bis(|| offen("Delete"), "Rückfrage");
    // (gleich danach wäre es ein Doppeltipp und keine Antwort)
    std::thread::sleep(Duration::from_millis(400));
    tippen(rueckfrage(true));
}

#[test]
fn hintergrund_und_papierkorb() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_bildmenue_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    let (sd, intern) = (wurzel.join("sd"), wurzel.join("intern"));
    std::fs::create_dir_all(sd.join("Fotos")).unwrap();
    std::fs::create_dir_all(sd.join("ESP32-OS")).unwrap();
    std::fs::create_dir_all(intern.join("settings")).unwrap();
    for (i, c) in [0xFF20_80C0u32, 0xFFC0_4020, 0xFF20_A040].into_iter().enumerate() {
        let px: Vec<u32> = (0..800 * 450).map(|p| if (p % 800 / 100 + p / 800 / 90) % 2 == 0 { c } else { 0xFFF0_F0F0 }).collect();
        std::fs::write(sd.join(format!("Fotos/bild{i}.png")), spatz::image::encode_png(800, 450, &px)).unwrap();
    }
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sd0/1", &sd);
    kern::datei::einhaengen("/sys", &intern);
    kern::datei::einhaengen("/rd/1", &intern);
    desktop::konfig::laden();
    kern::starte_name("@icon").unwrap();
    kern::starte_name("@taskbar").unwrap();
    assert!(kern::datei::starten("/sys/bildbetrachter", "") > 0);
    bis(|| offen("Pictures") && knopf(K_BILD + 2).is_some(), "Galerie");

    // neustes zuerst: bild2, bild1, bild0
    tippen(knopf(K_BILD + 1).unwrap());
    bis(|| stand().contains("2/3") && stand().contains("bild1"), "Bild offen");
    menue(HINTERGRUND);
    bis(|| konfig::hintergrund() == Hintergrund::Bild("/sd0/1/Fotos/bild1.png".into()), "Hintergrund gesetzt");
    assert!(konfig::hintergrund_jpeg().is_some(), "gespeichert");
    bis(|| kern::liste().iter().any(|p| p.name == "@notify"), "Hinweis");
    foto("z114_hintergrund");
    // geht das Speichern nicht, steht da, woran es liegen dürfte
    let sperre = intern.join("settings/wallpaper.rgb~");
    std::fs::create_dir_all(sperre.join("x")).unwrap();
    menue(HINTERGRUND);
    bis(|| desktop::notify::verlauf().iter().any(|e| format!("{} {}", e.titel, e.text).contains("Not saved. Is the storage full?")), "Grund genannt");
    std::fs::remove_dir_all(&sperre).unwrap();

    // löschen: Rückfrage, Papierkorb, das nächste Bild rückt nach
    menue(LOESCHEN);
    bestaetigen();
    bis(|| stand().contains("2/2") && stand().contains("bild0"), "nächstes Bild");
    assert!(!sd.join("Fotos/bild1.png").exists());
    assert!(sd.join("ESP32-OS/Papierkorb/bild1.png").exists());
    tippen(knopf(K_GALERIE).unwrap());
    bis(|| offen("Pictures") && knopf(K_BILD + 1).is_some(), "Galerie danach");
    assert!(knopf(K_BILD + 2).is_none(), "noch zwei Bilder");

    // ablehnen ändert nichts; alle löschen führt zur leeren Galerie
    tippen(knopf(K_BILD).unwrap());
    bis(|| stand().contains("1/2") && stand().contains("bild2"), "erstes Bild");
    menue(LOESCHEN);
    bis(|| offen("Delete"), "Rückfrage");
    std::thread::sleep(Duration::from_millis(200));
    tippen(rueckfrage(false));
    bis(|| !offen("Delete"), "abgelehnt");
    assert!(sd.join("Fotos/bild2.png").exists());
    // echte Tastatur: Enter löscht nicht aus Versehen, Esc bricht ab
    std::thread::sleep(Duration::from_millis(300));
    menue(LOESCHEN);
    bis(|| offen("Delete"), "Rückfrage");
    sys::eingabe::taste(13 << 8);
    std::thread::sleep(Duration::from_millis(300));
    assert!(offen("Delete") && sd.join("Fotos/bild2.png").exists(), "Enter löscht nicht");
    sys::eingabe::taste(27 << 8);
    bis(|| !offen("Delete"), "Esc bricht ab");
    assert!(sd.join("Fotos/bild2.png").exists());
    for _ in 0..2 {
        std::thread::sleep(Duration::from_millis(300));
        menue(LOESCHEN);
        bestaetigen();
        bis(|| !offen("Delete"), "Rückfrage zu");
    }
    bis(|| offen("Pictures"), "leere Galerie");
    assert_eq!(std::fs::read_dir(sd.join("Fotos")).unwrap().count(), 0);
    bis(|| knopf(2).is_some_and(|k| k.1 > 150), "„Datei öffnen“ in der Mitte");
    for p in kern::liste().iter().filter(|p| p.name == "bildbetrachter") {
        kern::zwangsbeenden(p.pid, 2000);
    }

    // Was „Dateien“ derweil umbenennt oder löscht: Das Bild behält seinen
    // Platz unter dem neuen Namen, gelöschte sind aus der Reihe
    for i in 0..3 {
        std::fs::copy(sd.join(format!("ESP32-OS/Papierkorb/bild{i}.png")), sd.join(format!("Fotos/bild{i}.png"))).unwrap();
    }
    assert!(kern::datei::starten("/sys/bildbetrachter", "/sd0/1/Fotos/bild1.png") > 0);
    bis(|| stand().starts_with("2/3") && stand().contains("bild1"), "aus dem Ordner");
    assert_eq!(kern::datei::umbenennen("/sd0/1/Fotos/bild1.png", "Haus.png"), kern::datei::OK);
    bis(|| stand().starts_with("2/3") && stand().contains("Haus.png") && offen("Haus.png"), "umbenannt");
    assert_eq!(kern::datei::loeschen("/sd0/1/Fotos/bild0.png"), kern::datei::OK);
    bis(|| stand().starts_with("1/2") && stand().contains("Haus.png"), "eines davor gelöscht");
    assert_eq!(kern::datei::loeschen("/sd0/1/Fotos/Haus.png"), kern::datei::OK);
    bis(|| stand().starts_with("1/1") && stand().contains("bild2"), "das gezeigte gelöscht");
    assert_eq!(kern::datei::loeschen("/sd0/1/Fotos/bild2.png"), kern::datei::OK);
    bis(|| !kern::liste().iter().any(|p| p.name == "bildbetrachter" && !p.endet), "keines mehr: zu");

    // Stil „KolibriOS“: ohne Menü
    kern::thema::STIL.store(kern::thema::OLDSCHOOL, std::sync::atomic::Ordering::Relaxed);
    std::fs::rename(sd.join("ESP32-OS/Papierkorb/bild0.png"), sd.join("Fotos/bild0.png")).unwrap();
    assert!(kern::datei::starten("/sys/bildbetrachter", "/sd0/1/Fotos/bild0.png") > 0);
    bis(|| stand().contains("1/1"), "Bild im Stil KolibriOS");
    std::thread::sleep(Duration::from_millis(300));
    assert!(knopf(K_MENUE).is_none());
    std::fs::remove_dir_all(&wurzel).ok();
}
