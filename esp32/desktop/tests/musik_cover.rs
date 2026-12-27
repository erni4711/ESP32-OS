//! Z137-Nachweis (PC): Titel, Interpret und Cover aus der MP3-Datei im
//! Player, auf der Glas-Insel und auf dem Sperrbildschirm. Ein grosser Kopf
//! (Cover, Anhänge) verdeckt die Länge des Titels nicht mehr. Ohne Angaben
//! hilft der Dateiname; ein kaputtes Cover zeigt die Kachel mit der Note.

use desktop::gesten::Gesten;
use desktop::insel::{K_OEFFNEN, K_ZEILE};
use desktop::musik::{self, angezeigt, cover_nr, gesamt, zustand};
use kern::{KernAlloc, sys};
use std::path::Path;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn bis(sekunden: u64, mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(sekunden), "Zeitüberschreitung: {was}; {:?} {:?} Cover {}; Abstürze {}", zustand(), angezeigt(), cover_nr(), kern::neue_abstuerze().len());
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn da(name: &str) -> bool {
    kern::liste().iter().any(|p| p.name == name && !p.endet)
}

fn tippen(g: &mut Gesten, t: &mut u64, (x, y): (i32, i32)) {
    for d in [0, 50] {
        g.schritt(*t + d, [Some((x, y)), None]);
        std::thread::sleep(Duration::from_millis(5));
    }
    for d in [130, 230] {
        g.schritt(*t + d, [None, None]);
        std::thread::sleep(Duration::from_millis(40));
    }
    *t += 830;
    std::thread::sleep(Duration::from_millis(150));
}

fn foto(name: &str) -> Vec<u32> {
    std::thread::sleep(Duration::from_millis(400));
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join(format!("{name}.png")), &spatz::image::encode_png(w, h, &px));
    px
}

/// ID3v2.3 vor eine MP3-Datei setzen.
fn mit_id3(ton: &[u8], rahmen: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut r = Vec::new();
    for (name, inhalt) in rahmen {
        r.extend(name.as_bytes());
        r.extend((inhalt.len() as u32).to_be_bytes());
        r.extend([0, 0]);
        r.extend(inhalt);
    }
    let n = r.len();
    let mut v = b"ID3\x03\0\0".to_vec();
    v.extend([21, 14, 7, 0].map(|s| (n >> s & 0x7F) as u8));
    v.extend(r);
    v.extend(ton);
    v
}

fn utf16(s: &str) -> Vec<u8> {
    [vec![1, 0xFF, 0xFE], s.encode_utf16().flat_map(u16::to_le_bytes).collect()].concat()
}

#[test]
fn titel_interpret_und_cover() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_z137_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    let (sys_dir, sd) = (wurzel.join("sys"), wurzel.join("sd"));
    std::fs::create_dir_all(sys_dir.join("settings")).unwrap();
    std::fs::write(sys_dir.join("settings/esp32os.ini"), "[system]\nsetup=1\n").unwrap();
    let musik_dir = sd.join("ESP32-OS/Musik");
    std::fs::create_dir_all(&musik_dir).unwrap();
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let ton = [1, 2].map(|i| std::fs::read(tests.join(format!("daten/Testton {i}.mp3"))).unwrap());
    let jpeg = std::fs::read(tests.join("bilder/foto.jpg")).unwrap();
    let bild = |d: &[u8]| [b"\0image/jpeg\0\x03\0".as_slice(), d].concat();
    // 300 KB Anhang vor dem Cover, wie sie manche Programme schreiben
    let anhang = [b"\0application/x\0a\0b\0".as_slice(), &vec![0x55; 300 * 1024]].concat();
    let datei = |name: &str, d: Vec<u8>| std::fs::write(musik_dir.join(name), d).unwrap();
    datei("01.mp3", mit_id3(&ton[0], &[("TIT2", utf16("Wintermorgen über dem See")), ("TPE1", b"\0Das Testorchester".to_vec()), ("TALB", b"\0Klangproben".to_vec()), ("GEOB", anhang), ("APIC", bild(&jpeg))]));
    datei("02 - Band - Lied aus dem Namen.mp3", ton[1].clone());
    datei("03.mp3", mit_id3(&ton[1], &[("TIT2", b"\0Kaputtes Bild".to_vec()), ("APIC", bild(&[0xFF, 0xD8, 0xFF, 1, 2, 3, 4, 5]))]));
    datei("04.mp3", ton[0].clone());

    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &sys_dir);
    kern::datei::einhaengen("/rd/1", &sys_dir);
    kern::datei::einhaengen("/sd0/1", &sd);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    // Audio-Faden der Firmware: holt den Ton ab
    std::thread::spawn(|| {
        loop {
            kern::ton::dazumischen(&mut [0i16; 512]);
            std::thread::sleep(Duration::from_micros(11_600));
        }
    });
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    desktop::konfig::LAUTSTAERKE.store(0, Relaxed);
    kern::starte_name("musik").unwrap();
    let mut g = Gesten::default();
    let mut t = 1000u64;
    let knopf = |p: &str, k: u32| {
        bis(5, || desktop::ui::knopf_holen(p, k).is_some(), "Knopf");
        desktop::ui::knopf_holen(p, k).unwrap()
    };
    let bereich = |px: &[u32], (x, y, w, h): (i32, i32, i32, i32)| -> Vec<u32> { (y..y + h).flat_map(|j| (x..x + w).map(move |i| (j * 640 + i) as usize)).map(|i| px[i]).collect() };
    const KACHEL: (i32, i32, i32, i32) = (musik::FX + 5 + 248, musik::FY + 48 + 2, 68, 68);

    // Z139: die Liste nennt Titel und Interpret aus den Dateien, auch ohne
    // dass etwas spielt
    bis(5, || musik::GELESEN.load(Relaxed) == 4, "Liste gelesen");
    let liste = foto("z139_liste");
    // zweizeilig: mit Interpret steht auch unten in der Zeile etwas, ohne
    // (Zeile 4, „04“) nur in der Mitte
    let unten = |i: i32| {
        let v = bereich(&liste, (musik::FX + 5 + 24, musik::FY + 48 + 9 + 42 * i + 28, 80, 7));
        v.iter().map(|p| p >> 8 & 0xFF).max().unwrap() - v.iter().map(|p| p >> 8 & 0xFF).min().unwrap()
    };
    assert!(unten(0) > 60 && unten(1) > 60 && unten(3) < 40, "{} {} {}", unten(0), unten(1), unten(3));

    // Titel 1: alles aus der Datei
    let p = knopf("musik", musik::K_TITEL);
    tippen(&mut g, &mut t, p);
    bis(10, || zustand().1 && angezeigt() == ("Wintermorgen über dem See".into(), "Das Testorchester".into()), "Angaben aus ID3");
    bis(5, || cover_nr() != 0, "Cover geladen");
    assert_eq!(gesamt(), 7, "Länge trotz grossem Kopf");
    let p = knopf("musik", musik::K_SPIELEN);
    tippen(&mut g, &mut t, p);
    bis(3, || !zustand().1, "Pause");
    let mit = foto("z137_cover");

    // Insel und Sperrbildschirm
    let pid = kern::liste().iter().find(|p| p.name == "musik").unwrap().pid;
    sys::minimieren(1, pid);
    bis(5, || desktop::ui::knopf_holen("@insel", K_OEFFNEN).is_some(), "Pille");
    std::thread::sleep(Duration::from_millis(500));
    let p = knopf("@insel", K_OEFFNEN);
    tippen(&mut g, &mut t, p);
    bis(5, || desktop::ui::knopf_holen("@inselkarte", K_ZEILE).is_some(), "Karte");
    foto("z137_insel");
    tippen(&mut g, &mut t, (100, 60));
    bis(5, || !da("@inselkarte"), "Karte zu");
    desktop::sperre::sperren();
    bis(5, || da("@sperre"), "gesperrt");
    std::thread::sleep(Duration::from_millis(700));
    foto("z137_sperre");
    let p = desktop::sperre::knopf_mitte(desktop::sperre::ENTSPERREN);
    tippen(&mut g, &mut t, p);
    bis(3, || !da("@sperre"), "entsperrt");
    sys::minimieren(3, pid);
    std::thread::sleep(Duration::from_millis(500));

    // Sofort angehalten: Das Cover kommt trotzdem, auch ohne Berührung
    for (k, name) in [(musik::K_TITEL + 3, "04.mp3"), (musik::K_TITEL, "01.mp3")] {
        let p = knopf("musik", k);
        tippen(&mut g, &mut t, p);
        bis(5, || zustand().0 == name, name);
    }
    let p = knopf("musik", musik::K_SPIELEN);
    tippen(&mut g, &mut t, p);
    bis(5, || !zustand().1 && cover_nr() != 0, "Cover in der Pause");

    // Titel 2: nur der Dateiname; das Cover von vorher ist weg
    let p = knopf("musik", musik::K_NAECHSTER);
    tippen(&mut g, &mut t, p);
    bis(5, || angezeigt() == ("Lied aus dem Namen".into(), "Band".into()), "aus dem Dateinamen");
    assert_eq!(cover_nr(), 0);
    let p = knopf("musik", musik::K_SPIELEN);
    tippen(&mut g, &mut t, p);
    bis(3, || !zustand().1, "Pause");
    let ohne = foto("z137_ohne_cover");
    assert_ne!(bereich(&mit, KACHEL), bereich(&ohne, KACHEL));

    // Titel 3: Bild kaputt, es spielt trotzdem; dieselbe Kachel mit Note
    let p = knopf("musik", musik::K_NAECHSTER);
    tippen(&mut g, &mut t, p);
    bis(5, || angezeigt().0 == "Kaputtes Bild" && zustand().1, "Titel 3");
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(cover_nr(), 0);
    assert!(bereich(&sys::foto().2, KACHEL) == bereich(&ohne, KACHEL), "Kachel mit Note");
    // schnell weiter und zurück: am Ende gehört das Cover zum Titel
    for k in [musik::K_NAECHSTER, musik::K_NAECHSTER] {
        let p = knopf("musik", k);
        tippen(&mut g, &mut t, p);
    }
    bis(5, || zustand().0 == "01.mp3" && cover_nr() != 0, "wieder Titel 1");
    std::thread::sleep(Duration::from_millis(300));
    assert!(bereich(&sys::foto().2, KACHEL) == bereich(&mit, KACHEL), "wieder das Cover");

    // Z144: Widget auf dem Desktop mit Cover und drei Tasten
    use desktop::widgets::{BREITE, Kachel, musik_taste};
    assert!(desktop::konfig::widgets_setzen(Kachel::Uhr.bit() | Kachel::Musik.bit()));
    sys::minimieren(1, pid);
    bis(5, || desktop::shell::widget_mitte(Kachel::Musik).is_some(), "Musik-Widget");
    let mitte = desktop::shell::widget_mitte(Kachel::Musik).unwrap();
    let ecke = (mitte.0 - BREITE / 2, mitte.1 - 76);
    if !zustand().1 {
        kern::fenster::knopf_druecken("musik", musik::K_SPIELEN);
        bis(3, || zustand().1, "spielt");
    }
    std::thread::sleep(Duration::from_millis(1200));
    foto("z144_widget");
    tippen(&mut g, &mut t, musik_taste(ecke, 1));
    bis(2, || !zustand().1, "Pause im Widget");
    let vorn = || sys::fenster_liste().iter().any(|f| f.pid == pid && !f.minimiert);
    assert!(!vorn(), "die Taste öffnet das Programm nicht");
    tippen(&mut g, &mut t, musik_taste(ecke, 2));
    bis(5, || zustand().0 == "02 - Band - Lied aus dem Namen.mp3" && zustand().1, "nächster Titel im Widget");
    tippen(&mut g, &mut t, musik_taste(ecke, 1));
    bis(2, || !zustand().1, "Pause");
    std::thread::sleep(Duration::from_millis(1200));
    foto("z144_pause");
    // langer Druck mitten ins Widget, dann „Öffnen“: Die Stelle im Menü liegt
    // über den Tasten – sie dürfen nicht wirken
    for (d, p) in [(0, Some(mitte)), (300, Some(mitte)), (750, Some(mitte)), (800, None), (900, None)] {
        g.schritt(t + d, [p, None]);
        std::thread::sleep(Duration::from_millis(40));
    }
    t += 1500;
    std::thread::sleep(Duration::from_millis(500));
    foto("z144_menue");
    tippen(&mut g, &mut t, (mitte.0 + 40, mitte.1 + 22));
    bis(3, vorn, "über das Menü geöffnet");
    assert!(!zustand().1 && zustand().0 == "02 - Band - Lied aus dem Namen.mp3", "{:?}", zustand());
    sys::minimieren(1, pid);
    bis(3, || !vorn(), "wieder klein");
    std::thread::sleep(Duration::from_millis(500));
    // aufs Cover: das Programm kommt nach vorn, es läuft kein zweites
    tippen(&mut g, &mut t, (ecke.0 + 48, ecke.1 + 48));
    bis(3, vorn, "Programm vorn");
    assert_eq!(kern::liste().iter().filter(|p| p.name == "musik" && !p.endet).count(), 1);
    let speicher = kern::liste().iter().find(|p| p.name == "musik").map(|p| (p.heap_belegt / 1024, p.heap_groesse / 1024));
    eprintln!("Musik belegt {speicher:?} KB");
    // beendet: das Widget lädt zum Öffnen ein
    kern::beende(pid);
    bis(5, || desktop::widgets::stand().musik.is_none(), "beendet");
    std::thread::sleep(Duration::from_millis(1500));
    foto("z144_leer");
    tippen(&mut g, &mut t, mitte);
    bis(5, || da("musik"), "Musik geöffnet");
    assert!(kern::neue_abstuerze().is_empty());
}
