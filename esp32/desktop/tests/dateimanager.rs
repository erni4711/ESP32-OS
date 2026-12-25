//! P1-Nachweis (PC): Dateimanager per Touch – Ordner öffnen/Hoch, Kopieren
//! und Verschieben (SD → intern, innerhalb SD), Umbenennen und Neuer Ordner
//! über die Bildschirmtastatur, Löschen (auch Ordner mit Inhalt) mit
//! Rückfrage. Alles über die Gestenerkennung (Tippen, langer Druck =
//! Kontextmenü); geprüft wird das echte Dateisystem.

use desktop::dateimanager::{K_EINFUEGEN, K_GERAET, K_HOCH, K_KORB, K_LEEREN, K_NEU, LISTE, ZEILE};
use desktop::gesten::Gesten;
use desktop::tastatur::{sondertaste, tastenmitte};
use kern::{KernAlloc, sys};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

#[track_caller]
fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(5), "Zeitüberschreitung: {was}; Fenster: {:?}", sys::fenster_liste().iter().map(|f| f.titel.clone()).collect::<Vec<_>>());
        std::thread::sleep(Duration::from_millis(10));
    }
}

struct Finger {
    g: Gesten,
    t: u64,
}

impl Finger {
    fn halten(&mut self, x: i32, y: i32, ms: u64) {
        let mut d = 0;
        while d <= ms {
            self.g.schritt(self.t + d, [Some((x, y)), None]);
            d += 50;
            std::thread::sleep(Duration::from_millis(5));
            anzeigen();
        }
        self.t += ms + 50;
        self.g.schritt(self.t, [None, None]);
        std::thread::sleep(Duration::from_millis(60));
        self.t += 100;
        self.g.schritt(self.t, [None, None]);
        self.t += 600;
        std::thread::sleep(Duration::from_millis(200));
        anzeigen();
    }
    fn tippen(&mut self, x: i32, y: i32) {
        self.halten(x, y, 80);
    }
    fn knopf(&mut self, id: u32) {
        let (x, y) = knopf(id);
        self.tippen(x, y);
    }
}

/// Anzeige wie am Board: Dirty-Rects in einen Doppelpuffer (Schirm). Jedes
/// Foto prüft, dass das Teilbild dem Vollbild entspricht.
static SCHIRM: std::sync::Mutex<Option<kern::sys::Schirm>> = std::sync::Mutex::new(None);

fn anzeigen() {
    let mut g = SCHIRM.lock().unwrap();
    let s = g.get_or_insert_with(kern::sys::Schirm::default);
    s.aktualisieren().expect("Bildpuffer");
}

fn foto(name: &str) {
    std::thread::sleep(Duration::from_millis(200));
    for _ in 0..2 {
        let mut g = SCHIRM.lock().unwrap();
        let s = g.get_or_insert_with(kern::sys::Schirm::default);
        if let Some(i) = s.aktualisieren().expect("Bildpuffer") {
            let (w, h, voll) = sys::foto();
            let teil: Vec<u32> = s.puffer[i].px.iter().map(|&c| kern::grafik::von565(c)).collect();
            if teil != voll {
                let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
                desktop::bild_schreiben(&dir.join(format!("{name}.teil.png")), &spatz::image::encode_png(w, h, &teil));
                desktop::bild_schreiben(&dir.join(format!("{name}.voll.png")), &spatz::image::encode_png(w, h, &voll));
                panic!("{name}: Teilbild (Dirty-Rects) weicht vom Vollbild ab");
            }
        }
    }
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join(format!("{name}.png")), &spatz::image::encode_png(w, h, &px));
}

fn titel() -> String {
    sys::fenster_liste().into_iter().find(|f| f.titel == "Files").map(|_| format!("Files - {}", desktop::dateimanager::pfad_zuletzt())).unwrap_or_default()
}

// Fenster (0, 0), Arbeitsbereich ab (5, 48)
const LX: i32 = 5 + LISTE.0 + 100;
fn zeile(i: i32) -> i32 {
    48 + LISTE.1 + i * ZEILE + ZEILE / 2
}
/// Knopf im obersten Fenster des Dateimanagers (auch in seinen Dialogen).
fn knopf(id: u32) -> (i32, i32) {
    desktop::ui::knopf_mitte("dateimanager", id).unwrap_or_else(|| panic!("Knopf {id}"))
}
/// Seitenleiste: 0 SD-Karte, 1 intern, 2 Papierkorb.
fn geraet(i: u32) -> (i32, i32) {
    knopf(if i == 2 { K_KORB } else { K_GERAET + i })
}
/// Bestätigen in den Dialogen: Name (OK), Rückfrage (Löschen).
const JA: u32 = 2;

/// Langer Druck auf Zeile `i`, dann Menüeintrag `k` (Öffnen 0, Kopieren 1,
/// Ausschneiden 2, Umbenennen 3, Löschen 4).
#[track_caller]
fn menue(f: &mut Finger, i: i32, k: i32, bild: Option<&str>) {
    let vorher = sys::fenster_liste().len();
    f.halten(LX, zeile(i), 700);
    bis(|| sys::fenster_liste().len() > vorher, "Kontextmenü");
    std::thread::sleep(Duration::from_millis(100));
    if let Some(b) = bild {
        foto(b);
    }
    let (x, y) = knopf(10 + k as u32);
    f.tippen(x, y);
}

/// Zeile eines Namens in der Liste des Dateimanagers (gleiche Sortierung).
fn zeile_von(ordner: &str, name: &str) -> i32 {
    let l = desktop::dateimanager::lesen(ordner).expect("Liste");
    l.iter().filter(|e| e.name != ".herkunft" && e.name != "Papierkorb").position(|e| e.name == name).unwrap_or_else(|| panic!("{name} in {ordner}")) as i32
}

/// Text über die Bildschirmtastatur tippen (nur Kleinbuchstaben).
fn tippe(f: &mut Finger, text: &str) {
    bis(|| sys::tastatur_soll().0, "Tastatur erscheint");
    std::thread::sleep(Duration::from_millis(300));
    let oben = desktop::tastatur::oben();
    for c in text.chars() {
        let (ebene, x, y) = tastenmitte(c, 640).unwrap_or_else(|| panic!("keine Taste für {c}"));
        assert_eq!(ebene, "normal", "{c}");
        f.tippen(x, oben + y);
    }
}

fn baum(wurzel: &Path) -> (PathBuf, PathBuf) {
    let _ = std::fs::remove_dir_all(wurzel);
    let (sd, intern) = (wurzel.join("sd"), wurzel.join("intern"));
    std::fs::create_dir_all(sd.join("ordner/tief")).unwrap();
    std::fs::create_dir_all(&intern).unwrap();
    std::fs::write(sd.join("notiz.txt"), "Hallo vom Dateimanager").unwrap();
    // grösser als ein Kopierblock (32 KB)
    let bild: Vec<u8> = (0..100_000u32).map(|i| (i * 7 % 251) as u8).collect();
    std::fs::write(sd.join("bild.png"), &bild).unwrap();
    std::fs::write(sd.join("ordner/a.txt"), "a").unwrap();
    std::fs::write(sd.join("ordner/tief/b.txt"), "b").unwrap();
    (sd, intern)
}

#[test]
fn dateimanager_per_touch() {
    let wurzel = std::env::temp_dir().join("esp32os_p1_test");
    let (sd, intern) = baum(&wurzel);
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sd0/1", &sd);
    kern::datei::einhaengen("/rd/1", &intern);
    // Z38: Speicherplatz kommt am Board aus FatFs; hier feste Werte je Gerät
    kern::datei::speicher_info_setzen(|p| Some(if p.ends_with("sd") { (32 << 30, 15_892_000_000) } else { (8 << 20, 3 << 20) }));
    for p in ["@taskbar", "@tastatur", "dateimanager"] {
        kern::starte_name(p).unwrap();
    }
    bis(|| titel() == "Files - /sd0/1", "Start auf der SD-Karte");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(desktop::dateimanager::info_zeile(), "3 items, 14.8 GB free", "Z38: freier Speicher der SD-Karte");
    foto("p1_liste");
    let mut f = Finger { g: Gesten::default(), t: 1000 };

    // Liste: ordner/, bild.png, notiz.txt – Ordner öffnen und zurück
    f.tippen(LX, zeile(0));
    bis(|| titel() == "Files - /sd0/1/ordner", "Ordner geöffnet");
    f.knopf(K_HOCH);
    bis(|| titel() == "Files - /sd0/1", "Hoch");
    // Z38: anderes Gerät – dessen freier Speicher
    let (gx, gy) = geraet(1);
    f.tippen(gx, gy);
    bis(|| desktop::dateimanager::info_zeile() == "0 items, 3072 KB free", "Z38: freier Speicher intern");
    let (gx, gy) = geraet(0);
    f.tippen(gx, gy);
    bis(|| titel() == "Files - /sd0/1", "zurück auf die SD-Karte");

    // Kopieren SD → intern
    menue(&mut f, 2, 1, Some("p1_kontextmenue"));
    let (gx, gy) = geraet(1);
    f.tippen(gx, gy);
    bis(|| titel() == "Files - /rd/1", "Gerät intern");
    bis(|| desktop::dateimanager::info_zeile() == "Clipboard: 1", "Ablage statt Objekte");
    f.knopf(K_EINFUEGEN);
    bis(|| intern.join("notiz.txt").exists(), "kopiert");
    assert_eq!(std::fs::read(intern.join("notiz.txt")).unwrap(), b"Hallo vom Dateimanager");
    assert!(sd.join("notiz.txt").exists(), "Quelle bleibt beim Kopieren");
    // nochmals einfügen → freier Name
    f.knopf(K_EINFUEGEN);
    bis(|| intern.join("notiz (Copy).txt").exists(), "Kopie mit freiem Namen");

    // Verschieben SD → intern (andere Partition: kopieren + löschen)
    let (gx, gy) = geraet(0);
    f.tippen(gx, gy);
    bis(|| titel() == "Files - /sd0/1", "Gerät SD");
    menue(&mut f, 1, 2, None);
    let (gx, gy) = geraet(1);
    f.tippen(gx, gy);
    f.knopf(K_EINFUEGEN);
    bis(|| intern.join("bild.png").exists() && !sd.join("bild.png").exists(), "verschoben");
    assert_eq!(std::fs::metadata(intern.join("bild.png")).unwrap().len(), 100_000);
    assert_eq!(std::fs::read(intern.join("bild.png")).unwrap()[99_999], (99_999u32 * 7 % 251) as u8);

    // Verschieben innerhalb der SD: notiz.txt → ordner/
    let (gx, gy) = geraet(0);
    f.tippen(gx, gy);
    bis(|| titel() == "Files - /sd0/1", "Gerät SD");
    // Liste jetzt: ordner/, notiz.txt
    menue(&mut f, 1, 2, None);
    f.tippen(LX, zeile(0));
    bis(|| titel() == "Files - /sd0/1/ordner", "Zielordner");
    f.knopf(K_EINFUEGEN);
    bis(|| sd.join("ordner/notiz.txt").exists() && !sd.join("notiz.txt").exists(), "innerhalb verschoben");
    f.knopf(K_HOCH);
    bis(|| titel() == "Files - /sd0/1", "Hoch");

    // Umbenennen (intern: bild.png, notiz (Copy).txt, notiz.txt)
    let (gx, gy) = geraet(1);
    f.tippen(gx, gy);
    bis(|| titel() == "Files - /rd/1", "Gerät intern");
    menue(&mut f, 2, 3, None);
    tippe(&mut f, "brief");
    foto("p1_umbenennen");
    // boxlib-Feld: „Weg“ blendet die Tastatur aus, ein Tipp ins Feld zeigt
    // sie wieder (vorher blieb sie weg, das Feld hatte den Fokus schon)
    let feld = sys::tastatur_soll().1.expect("Lage des Namensfelds");
    let oben = desktop::tastatur::oben();
    let (wx, wy) = sondertaste("weg", 640);
    f.tippen(wx, oben + wy);
    bis(|| !sys::tastatur_soll().0, "Tastatur weg");
    f.tippen((feld.x0 + feld.x1) / 2, (feld.y0 + feld.y1) / 2);
    bis(|| sys::tastatur_soll().0, "Tastatur nach Tipp ins Feld wieder da");
    f.knopf(JA);
    bis(|| intern.join("brief.txt").exists() && !intern.join("notiz.txt").exists(), "umbenannt");

    // Neuer Ordner
    f.knopf(K_NEU);
    tippe(&mut f, "bilder");
    foto("p1_neuer_ordner");
    f.knopf(JA);
    bis(|| intern.join("bilder").is_dir(), "Ordner angelegt");
    bis(|| !sys::tastatur_soll().0, "Tastatur weg nach OK");

    // Löschen einer Datei (intern: bilder/, bild.png, brief.txt, notiz (Copy).txt)
    // – D4: in den Papierkorb
    menue(&mut f, 3, 4, None);
    bis(|| sys::fenster_liste().iter().any(|w| w.titel == "Delete"), "Rückfrage");
    foto("p1_loeschen");
    f.knopf(JA);
    bis(|| !intern.join("notiz (Copy).txt").exists(), "Datei gelöscht");
    assert!(intern.join("Papierkorb/notiz (Copy).txt").exists(), "im Papierkorb");

    // D4: Papierkorb öffnen (links unter den Geräten), wiederherstellen
    let (kx, ky) = geraet(2);
    f.tippen(kx, ky);
    bis(|| titel() == "Files - /rd/1/Papierkorb", "Papierkorb offen");
    foto("d4_papierkorb");
    menue(&mut f, 0, 0, None);
    bis(|| intern.join("notiz (Copy).txt").exists(), "wiederhergestellt");
    assert!(!intern.join("Papierkorb/notiz (Copy).txt").exists());
    // wieder löschen und im Papierkorb endgültig löschen
    let (gx, gy) = geraet(1);
    f.tippen(gx, gy);
    bis(|| titel() == "Files - /rd/1", "Gerät intern");
    menue(&mut f, zeile_von("/rd/1", "notiz (Copy).txt"), 4, None);
    bis(|| sys::fenster_liste().iter().any(|w| w.titel == "Delete"), "Rückfrage 2");
    f.knopf(JA);
    bis(|| intern.join("Papierkorb/notiz (Copy).txt").exists(), "wieder im Papierkorb");
    f.tippen(kx, ky);
    bis(|| titel() == "Files - /rd/1/Papierkorb", "Papierkorb offen 2");
    menue(&mut f, 0, 1, None);
    bis(|| sys::fenster_liste().iter().any(|w| w.titel == "Delete"), "Rückfrage endgültig");
    f.knopf(JA);
    bis(|| !intern.join("Papierkorb/notiz (Copy).txt").exists(), "endgültig gelöscht");
    // Leeren: brief.txt in den Papierkorb, dann „Leeren“
    f.tippen(gx, gy);
    bis(|| titel() == "Files - /rd/1", "Gerät intern 2");
    std::fs::copy(intern.join("brief.txt"), intern.join("weg.txt")).unwrap();
    // Gerät erneut antippen: Liste neu lesen
    f.tippen(gx, gy);
    std::thread::sleep(Duration::from_millis(300));
    menue(&mut f, zeile_von("/rd/1", "weg.txt"), 4, None);
    bis(|| sys::fenster_liste().iter().any(|w| w.titel == "Delete"), "Rückfrage 3");
    f.knopf(JA);
    bis(|| intern.join("Papierkorb/weg.txt").exists(), "weg.txt im Papierkorb");
    f.tippen(kx, ky);
    bis(|| titel() == "Files - /rd/1/Papierkorb", "Papierkorb offen 3");
    f.knopf(K_LEEREN);
    bis(|| sys::fenster_liste().iter().any(|w| w.titel == "Empty"), "Rückfrage Leeren");
    f.knopf(JA);
    bis(|| std::fs::read_dir(intern.join("Papierkorb")).unwrap().count() == 0, "Papierkorb leer");

    // Löschen eines Ordners mit Inhalt (SD: ordner/ mit a.txt, notiz.txt, tief/b.txt)
    let (gx, gy) = geraet(0);
    f.tippen(gx, gy);
    bis(|| titel() == "Files - /sd0/1", "Gerät SD");
    menue(&mut f, 0, 4, None);
    bis(|| sys::fenster_liste().iter().any(|w| w.titel == "Delete"), "Rückfrage Ordner");
    f.knopf(JA);
    bis(|| !sd.join("ordner").exists(), "Ordner mit Inhalt gelöscht");

    // Ergebnis
    let (gx, gy) = geraet(1);
    f.tippen(gx, gy);
    bis(|| titel() == "Files - /rd/1", "Gerät intern");
    foto("p1_ergebnis");
    let mut namen: Vec<String> = std::fs::read_dir(&intern).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    namen.sort();
    assert_eq!(namen, ["Papierkorb", "bild.png", "bilder", "brief.txt"]);
    assert_eq!(std::fs::read_dir(&sd).unwrap().count(), 0, "SD leer");

    // Review 19.12. (Z17): Kopieren schlägt mitten im Ordner fehl (zweite
    // Datei gesperrt, wie ein Lesefehler) → keine halbe Kopie bleibt stehen
    std::fs::create_dir_all(sd.join("kaputt")).unwrap();
    std::fs::write(sd.join("kaputt/a.txt"), "a").unwrap();
    std::fs::write(sd.join("kaputt/b.txt"), "b").unwrap();
    let sperre = std::fs::File::open(sd.join("kaputt/b.txt")).unwrap();
    sperre.lock().unwrap();
    let (gx, gy) = geraet(0);
    f.tippen(gx, gy);
    bis(|| titel() == "Files - /sd0/1", "Gerät SD");
    f.tippen(gx, gy);
    std::thread::sleep(Duration::from_millis(300));
    menue(&mut f, 0, 1, None);
    let (gx, gy) = geraet(1);
    f.tippen(gx, gy);
    bis(|| titel() == "Files - /rd/1", "Gerät intern");
    f.knopf(K_EINFUEGEN);
    std::thread::sleep(Duration::from_millis(1500));
    foto("z17_kopie_fehler");
    assert!(!intern.join("kaputt").exists(), "halbe Kopie entfernt");
    assert!(sd.join("kaputt/a.txt").exists() && sd.join("kaputt/b.txt").exists(), "Quelle unverändert");
    // ohne Sperre: dieselbe Ablage nochmals einfügen → vollständig, unter
    // dem freien Namen „kaputt“ (nicht „kaputt (Copy)“)
    sperre.unlock().unwrap();
    drop(sperre);
    f.knopf(K_EINFUEGEN);
    bis(|| intern.join("kaputt/b.txt").exists(), "Kopie vollständig");
    assert_eq!(std::fs::read(intern.join("kaputt/b.txt")).unwrap(), b"b");
    assert!(!intern.join("kaputt (Copy)").exists());
}
