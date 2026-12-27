//! Z116-Nachweis (PC): Ein Programm mit offener Rückfrage hat einen Eintrag
//! in der Taskleiste und eine Karte in der Übersicht. Antippen minimiert und
//! holt beide Fenster, das Kreuz schliesst beide. Im Stil „KolibriOS“ hat wie
//! dort jedes Fenster seinen Eintrag.

use desktop::bildbetrachter::{K_MENUE, stand};
use desktop::uebersicht::karte_mitte;
use kern::{KernAlloc, sys};
use std::path::Path;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn fenster() -> Vec<(String, bool, bool)> {
    sys::fenster_liste().iter().filter(|f| f.ebene == 0 && !f.titel.starts_with('@')).map(|f| (f.titel.clone(), f.aktiv, f.minimiert)).collect()
}

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(15), "Zeitüberschreitung: {was}; {:?}", fenster());
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn da(titel: &str) -> bool {
    fenster().iter().any(|f| f.0.starts_with(titel))
}

/// Eigenschaft des Fensters mit diesem Titel: (aktiv, minimiert).
fn wie(titel: &str) -> (bool, bool) {
    fenster().iter().find(|f| f.0.starts_with(titel)).map_or((false, false), |f| (f.1, f.2))
}

fn tippen((x, y): (i32, i32)) {
    sys::eingabe::maus(x, y, 1);
    std::thread::sleep(Duration::from_millis(60));
    sys::eingabe::maus(x, y, 0);
    std::thread::sleep(Duration::from_millis(250));
}

/// Einträge in der Taskleiste.
fn eintraege() -> usize {
    let pid = kern::liste().iter().find(|p| p.name == "@taskbar").map_or(0, |p| p.pid);
    kern::fenster::mit_welt(|w| {
        w.slots.iter().flatten().filter(|f| f.pid == pid).filter_map(|f| f.fenster.as_ref()).map(|f| f.knoepfe.iter().filter(|k| !k.system && (100..200).contains(&k.id)).count()).sum()
    })
}

fn foto(name: &str) {
    std::thread::sleep(Duration::from_millis(600));
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join(format!("{name}.png")), &spatz::image::encode_png(w, h, &px));
}

/// Rückfrage „Löschen“ im Bildbetrachter öffnen.
fn rueckfrage_oeffnen() {
    let k = desktop::ui::knopf_mitte("bildbetrachter", K_MENUE).expect("Menü");
    tippen(k);
    std::thread::sleep(Duration::from_millis(300));
    tippen(kolibri::dialog::kontextmenue_mitte(k.0, k.1, &["Set as wallpaper", "Delete"], 1));
    bis(|| da("Delete"), "Rückfrage");
    std::thread::sleep(Duration::from_millis(400));
}

#[test]
fn ein_eintrag_je_programm() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_leistedialog_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    let (sd, intern) = (wurzel.join("sd"), wurzel.join("intern"));
    std::fs::create_dir_all(sd.join("Fotos")).unwrap();
    std::fs::create_dir_all(intern.join("settings")).unwrap();
    let px: Vec<u32> = (0..800 * 450).map(|p| if p % 800 < 400 { 0xFF20_80C0 } else { 0xFFF0_F0F0 }).collect();
    std::fs::write(sd.join("Fotos/bild.png"), spatz::image::encode_png(800, 450, &px)).unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sd0/1", &sd);
    kern::datei::einhaengen("/sys", &intern);
    kern::datei::einhaengen("/rd/1", &intern);
    desktop::konfig::laden();
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@icon").unwrap();
    kern::starte_name("@taskbar").unwrap();
    // (ein Fenster, das die Arbeitsfläche füllt, muss sie schon kennen)
    bis(|| kern::fenster::mit_welt(|w| w.arbeitsflaeche.3 + 1 < kern::fenster::hoehe()), "Taskleiste hat ihren Platz");
    let uhr = kern::starte_name("uhr").unwrap();
    bis(|| sys::fenster_liste().iter().any(|f| f.pid == uhr), "Uhr");
    assert!(kern::datei::starten("/sys/bildbetrachter", "/sd0/1/Fotos/bild.png") > 0);
    bis(|| stand().contains("bild") && desktop::ui::knopf_mitte("bildbetrachter", K_MENUE).is_some(), "Bild offen");
    bis(|| eintraege() == 2, "zwei Einträge");

    rueckfrage_oeffnen();
    assert_eq!(fenster().len(), 3, "Uhr, Bild, Rückfrage");
    assert_eq!(eintraege(), 2, "die Rückfrage hat keinen eigenen Eintrag");
    foto("z116_rueckfrage");
    // Minimieren gibt es nur am Fenster des Programms
    let min = |titel: &str| {
        kern::fenster::mit_welt(|w| w.slots.iter().flatten().filter_map(|f| f.fenster.as_ref()).find(|f| f.titel.starts_with(titel)).map(|f| f.knoepfe.iter().filter(|k| k.system).map(|k| k.id).collect::<Vec<_>>()))
    };
    assert_eq!(min("Delete"), Some(vec![1]));
    assert_eq!(min("bild.png"), Some(vec![1, 0xFFFF]));

    // Antippen: beide weg, noch einmal: beide da, die Rückfrage oben
    let e = desktop::leiste::fenster_eintrag_mitte(1);
    tippen(e);
    bis(|| wie("Delete").1 && wie("bild.png").1, "beide minimiert");
    assert_eq!(eintraege(), 2);
    tippen(e);
    bis(|| !wie("bild.png").1 && wie("Delete") == (true, false), "beide zurück, Rückfrage aktiv");

    // ein anderes Programm davor, dann wieder her
    tippen(desktop::leiste::fenster_eintrag_mitte(0));
    bis(|| !wie("Delete").0, "Uhr aktiv");
    tippen(e);
    bis(|| wie("Delete") == (true, false), "Rückfrage wieder oben");

    // Tipp neben die Rückfrage (Prüfung vom 23.12.: das Bild lag dann über
    // ihr, und das Programm wartete unsichtbar): sie bleibt oben und offen,
    // und der Tipp aufs Menü des Bildes gilt nicht
    let menue = desktop::ui::knopf_mitte("bildbetrachter", K_MENUE).expect("Menü sichtbar");
    tippen(menue);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(wie("Delete"), (true, false), "Rückfrage bleibt vorn");
    let oben = kern::fenster::mit_welt(|w| w.stapel.iter().rev().filter_map(|&s| w.slots[s].as_ref()?.fenster.as_ref()).filter(|f| f.ebene == 0).map(|f| f.titel.clone()).next());
    assert!(oben.as_deref().is_some_and(|t| t.starts_with("Delete")), "oben liegt {oben:?}");

    // Minimieren am Fenster des Programms nimmt die Rückfrage mit
    let titelknopf = |id: u32| {
        kern::fenster::mit_welt(|w| {
            w.slots.iter().flatten().filter_map(|f| f.fenster.as_ref()).find(|f| f.titel.starts_with("bild.png")).and_then(|f| f.knoepfe.iter().find(|k| k.system && k.id == id).map(|k| (f.x + k.x + k.w / 2, f.y + k.y + k.h / 2)))
        })
        .expect("Titelknopf")
    };
    tippen(titelknopf(0xFFFF));
    bis(|| wie("Delete").1 && wie("bild.png").1, "beide minimiert (Titelknopf)");
    tippen(e);
    bis(|| wie("Delete") == (true, false) && !wie("bild.png").1, "beide zurück");

    // Schliessen: erst die Rückfrage, das Bild bleibt, sein Menü auch zu
    tippen(titelknopf(1));
    bis(|| !da("Delete"), "Rückfrage zu");
    std::thread::sleep(Duration::from_millis(600));
    assert!(da("bild.png"), "das Programm bleibt offen");
    assert!(sd.join("Fotos/bild.png").exists(), "nichts gelöscht");
    let menues = kern::fenster::mit_welt(|w| w.slots.iter().flatten().filter(|f| f.name == "bildbetrachter" && f.fenster.is_some()).count());
    assert_eq!(menues, 1, "der Tipp von vorhin öffnet nachträglich kein Menü");
    rueckfrage_oeffnen();

    // Übersicht: eine Karte; ihr Kreuz schliesst Rückfrage und Programm
    kern::starte_name("@uebersicht").unwrap();
    bis(|| karte_mitte(1).is_some(), "Karten");
    std::thread::sleep(Duration::from_millis(500));
    assert!(karte_mitte(2).is_none(), "zwei Karten");
    foto("z116_uebersicht");
    let (x, y) = karte_mitte(1).unwrap();
    // nach oben wegwischen
    sys::eingabe::maus(x, y, 1);
    for i in 1..=12 {
        std::thread::sleep(Duration::from_millis(15));
        sys::eingabe::maus(x, y - i * 8, 1);
    }
    sys::eingabe::maus(x, y - 96, 0);
    bis(|| !da("Delete") && !da("bild.png"), "Rückfrage und Programm zu");
    assert!(sd.join("Fotos/bild.png").exists(), "nichts gelöscht");
    assert!(sys::fenster_liste().iter().any(|f| f.pid == uhr), "die Uhr bleibt");
    let _ = std::fs::remove_dir_all(&wurzel);
}
