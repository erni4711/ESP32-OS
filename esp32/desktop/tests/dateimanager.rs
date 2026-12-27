//! P1-Nachweis (PC): Dateimanager per Touch – Ordner öffnen/Hoch, Kopieren
//! und Verschieben (SD → intern, innerhalb SD), Umbenennen und Neuer Ordner
//! über die Bildschirmtastatur, Löschen (auch Ordner mit Inhalt) mit
//! Rückfrage. Alles über die Gestenerkennung (Tippen, langer Druck =
//! Kontextmenü); geprüft wird das echte Dateisystem.

use desktop::dateimanager::{K_ABBRUCH, K_ABLAGE_WEG, K_ALLE, K_AUSSCHNEIDEN, K_EINFUEGEN, K_EINTRAG, K_GERAET, K_HOCH, K_HOLEN, K_KORB, K_LEEREN, K_LOESCHEN, K_NEU, TEST_BREMSE, ZEILE, info_zeile, liste};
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
    /// Kurzer Tipp, dem gleich der nächste folgen kann (wie ein Doppeltipp).
    fn kurz(&mut self, p: (i32, i32)) {
        for finger in [Some(p), Some(p), None, None] {
            self.g.schritt(self.t, [finger, None]);
            self.t += 40;
            std::thread::sleep(Duration::from_millis(15));
        }
        self.t += 600;
    }

    fn knopf(&mut self, id: u32) {
        if id == JA {
            // (gleich nach der Frage wäre es ein Doppeltipp und keine Antwort)
            std::thread::sleep(Duration::from_millis(400));
        }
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
const LX: i32 = 5 + 166 + 100;
fn zeile(i: i32) -> i32 {
    48 + liste().1 + i * ZEILE + ZEILE / 2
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
/// Ausschneiden 2, Umbenennen 3, Löschen 4, Auswählen 5).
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
    let wurzel = std::env::temp_dir().join(format!("esp32os_p1_test_{}", std::process::id()));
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
    bis(|| titel() == "Files - /rd/1", "Gerät intern");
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
    // Ein Name mit über 255 Bytes kommt ganz in das Feld: Die Endung bleibt
    let lang = "ж".repeat(135) + ".txt";
    std::fs::rename(intern.join("brief.txt"), intern.join(&lang)).unwrap();
    let (gx, gy) = geraet(1);
    f.tippen(gx, gy);
    std::thread::sleep(Duration::from_millis(400));
    let i = zeile_von("/rd/1", &lang);
    menue(&mut f, i, 3, None);
    tippe(&mut f, "brief");
    f.knopf(JA);
    bis(|| intern.join("brief.txt").exists() && !intern.join(&lang).exists(), "langer Name umbenannt");

    // Neuer Ordner
    f.knopf(K_NEU);
    tippe(&mut f, "bilder");
    foto("p1_neuer_ordner");
    // Ein Zeichen, das in Namen nicht geht (vorher „Datei ist beschädigt“):
    // Es wird nochmals gefragt, und das Getippte steht noch da
    tippe(&mut f, "<");
    f.knopf(JA);
    let fragt = || sys::fenster_liste().iter().any(|w| w.titel.starts_with("Name without"));
    bis(fragt, "nochmals gefragt");
    std::thread::sleep(Duration::from_millis(300));
    foto("dateien_name_zeichen");
    let (rx, ry) = sondertaste("rueck", 640);
    f.tippen(rx, desktop::tastatur::oben() + ry);
    f.knopf(JA);
    bis(|| intern.join("bilder").is_dir() && !fragt(), "Ordner angelegt");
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
    f.halten(LX, zeile(zeile_von("/rd/1", "notiz (Copy).txt")), 700);
    bis(|| desktop::ui::knopf_mitte("dateimanager", 14).is_some(), "Kontextmenü");
    std::thread::sleep(Duration::from_millis(100));
    f.kurz(knopf(14));
    bis(|| desktop::ui::knopf_mitte("dateimanager", JA).is_some(), "Rückfrage 2");
    f.kurz(knopf(JA));
    std::thread::sleep(Duration::from_millis(400));
    assert!(sys::fenster_liste().iter().any(|w| w.titel == "Delete"), "ein Doppeltipp beantwortet sie nicht");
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
    std::fs::create_dir(intern.join("Papierkorb/alt")).unwrap();
    f.tippen(kx, ky);
    bis(|| titel() == "Files - /rd/1/Papierkorb", "Papierkorb offen 3");
    // Auch in einem gelöschten Ordner ist man im Papierkorb: hervorgehoben
    // bleibt er, und einen neuen Ordner legt dort niemand an
    std::thread::sleep(Duration::from_millis(600));
    f.tippen(LX, zeile(0));
    bis(|| titel() == "Files - /rd/1/Papierkorb/alt", "gelöschter Ordner offen");
    foto("dateien_korb_ordner");
    assert!(desktop::ui::knopf_mitte("dateimanager", K_NEU).is_none(), "kein neuer Ordner im Papierkorb");
    f.knopf(K_HOCH);
    bis(|| titel() == "Files - /rd/1/Papierkorb", "zurück im Papierkorb");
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
    // (getippt war „bilder“: Namen beginnen von selbst gross)
    assert_eq!(namen, ["Bilder", "Papierkorb", "bild.png", "brief.txt"]);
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

    lange_kopie(&mut f, &sd, &intern);
    mehrere_auf_einmal(&mut f, &sd, &intern);
}

fn da(id: u32) -> bool {
    desktop::ui::knopf_mitte("dateimanager", id).is_some()
}

fn zu_geraet(f: &mut Finger, i: u32) {
    let (x, y) = geraet(i);
    f.tippen(x, y);
    let soll = ["Files - /sd0/1", "Files - /rd/1"].get(i as usize).copied();
    bis(|| soll.is_none_or(|s| titel() == s), "anderes Gerät");
    // (offene Listen lesen nach 0,5 s Ruhe neu)
    std::thread::sleep(Duration::from_millis(900));
}

/// Foto, während sich der Kopf noch bewegt (ohne Vergleich der Teilbilder).
fn schnappschuss(name: &str) {
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join(format!("{name}.png")), &spatz::image::encode_png(w, h, &px));
}

/// Eine grosse Datei: Der Kopf zeigt, wie weit es ist, weitere Tipps auf
/// „Einfügen“ zählen nicht, „Abbrechen“ lässt keine halbe Datei und nie eine
/// fehlende Quelle zurück.
fn lange_kopie(f: &mut Finger, sd: &Path, intern: &Path) {
    use std::sync::atomic::Ordering::Relaxed;
    let gross: Vec<u8> = (0..2_600_000u32).map(|i| (i * 31 % 253) as u8).collect();
    std::fs::write(sd.join("gross.bin"), &gross).unwrap();
    zu_geraet(f, 0);
    menue(f, zeile_von("/sd0/1", "gross.bin"), 1, None);
    zu_geraet(f, 1);
    foto("dateien_einfuegen_ziel");
    TEST_BREMSE.store(30, Relaxed);
    let (ex, ey) = knopf(K_EINFUEGEN);
    f.tippen(ex, ey);
    f.tippen(ex, ey);
    f.tippen(ex, ey);
    bis(|| da(K_ABBRUCH) && !da(K_EINFUEGEN), "Kopf zeigt den Stand");
    std::thread::sleep(Duration::from_millis(500));
    schnappschuss("dateien_einfuegen_laeuft");
    bis(|| da(K_EINFUEGEN), "fertig");
    assert_eq!(std::fs::read(intern.join("gross.bin")).unwrap(), gross);
    std::thread::sleep(Duration::from_millis(500));
    assert!(!intern.join("gross (Copy).bin").exists() && da(K_EINFUEGEN), "die ungeduldigen Tipps zählen nicht");

    // Abbrechen beim Kopieren und beim Verschieben
    for schneiden in [false, true] {
        if schneiden {
            zu_geraet(f, 0);
            menue(f, zeile_von("/sd0/1", "gross.bin"), 2, None);
            zu_geraet(f, 1);
        }
        f.knopf(K_EINFUEGEN);
        bis(|| da(K_ABBRUCH), "läuft");
        std::thread::sleep(Duration::from_millis(1000));
        assert!(intern.join("gross (Copy).bin").exists(), "mitten drin");
        // (hell und dunkel gewechselt: Das verdeckte früher jeden Knopf)
        sys::alle_neu_zeichnen();
        std::thread::sleep(Duration::from_millis(300));
        f.knopf(K_ABBRUCH);
        bis(|| da(K_EINFUEGEN), "angehalten, die Ablage bleibt");
        assert_eq!(info_zeile(), "Paste: cancelled");
        assert!(!intern.join("gross (Copy).bin").exists(), "keine halbe Datei");
        assert_eq!(std::fs::metadata(sd.join("gross.bin")).unwrap().len(), gross.len() as u64, "Quelle bleibt");
    }
    TEST_BREMSE.store(0, Relaxed);
    f.knopf(K_EINFUEGEN);
    bis(|| !sd.join("gross.bin").exists() && !da(K_EINFUEGEN), "jetzt ganz verschoben");
    assert_eq!(std::fs::read(intern.join("gross (Copy).bin")).unwrap(), gross);

    // Passt es nicht, steht das gleich da; die Ablage lässt sich leeren
    std::fs::File::create(sd.join("riesig.bin")).unwrap().set_len(4 << 20).unwrap();
    zu_geraet(f, 0);
    menue(f, zeile_von("/sd0/1", "riesig.bin"), 2, None);
    zu_geraet(f, 1);
    f.knopf(K_EINFUEGEN);
    bis(|| info_zeile().starts_with("Paste: storage full"), "zu gross");
    assert!(sd.join("riesig.bin").exists() && !intern.join("riesig.bin").exists());
    f.knopf(K_ABLAGE_WEG);
    bis(|| !da(K_EINFUEGEN), "Ablage leer");
    std::fs::remove_file(sd.join("riesig.bin")).unwrap();
    for n in ["gross.bin", "gross (Copy).bin"] {
        std::fs::remove_file(intern.join(n)).unwrap();
    }
}

/// Mehrere Einträge auswählen; Listen folgen, wenn ein anderes Programm etwas
/// ändert; der Papierkorb zeigt beide Geräte.
fn mehrere_auf_einmal(f: &mut Finger, sd: &Path, intern: &Path) {
    std::fs::create_dir_all(sd.join("ESP32-OS")).unwrap();
    std::fs::create_dir_all(intern.join("viel")).unwrap();
    zu_geraet(f, 1);
    f.tippen(LX, zeile(zeile_von("/rd/1", "viel")));
    bis(|| titel() == "Files - /rd/1/viel", "leerer Ordner");
    bis(|| info_zeile().starts_with("0 items"), "leer");
    // (über den Kern, wie es jedes Programm tut)
    for i in 1..=5 {
        kern::datei::erstellen(&format!("/rd/1/viel/bild{i}.txt"), b"x");
    }
    bis(|| info_zeile().starts_with("5 items"), "Neues erscheint von selbst");
    kern::datei::loeschen("/rd/1/viel/bild5.txt");
    bis(|| info_zeile().starts_with("4 items"), "Gelöschtes verschwindet von selbst");

    // drei von vieren auf die Karte
    menue(f, 0, 5, Some("dateien_menue_auswaehlen"));
    bis(|| info_zeile() == "1 selected", "Auswählen");
    f.tippen(LX, zeile(1));
    f.tippen(LX, zeile(2));
    f.tippen(LX, zeile(3));
    bis(|| info_zeile() == "4 selected", "vier gewählt");
    f.tippen(LX, zeile(1));
    bis(|| info_zeile() == "3 selected", "einer wieder weg");
    foto("dateien_auswahl");
    f.knopf(K_AUSSCHNEIDEN);
    bis(|| info_zeile() == "Cut: 3 items", "ausgeschnitten");
    zu_geraet(f, 0);
    f.knopf(K_EINFUEGEN);
    bis(|| info_zeile() == "3 pasted", "eingefügt");
    for (i, dort) in [(1, sd), (2, &intern.join("viel")), (3, sd), (4, sd)] {
        assert!(dort.join(format!("bild{i}.txt")).exists(), "bild{i}");
    }
    assert!(!intern.join("viel/bild1.txt").exists());

    // alle auf der Karte löschen – was dem System gehört, ist nicht dabei
    menue(f, zeile_von("/sd0/1", "bild1.txt"), 5, None);
    f.knopf(K_ALLE);
    bis(|| info_zeile() == "4 selected", "drei Dateien und der Ordner „kaputt“");
    f.knopf(K_LOESCHEN);
    bis(|| sys::fenster_liste().iter().any(|w| w.titel == "Delete"), "eine Rückfrage für alle");
    foto("dateien_auswahl_loeschen");
    f.knopf(JA);
    bis(|| info_zeile() == "In the recycle bin: 4 items", "im Papierkorb");
    assert!(sd.join("ESP32-OS/Papierkorb/bild1.txt").exists() && sd.join("ESP32-OS/Papierkorb/kaputt/a.txt").exists());

    // dazu eine Datei vom internen Speicher und eine, die jemand direkt in
    // den Papierkorb gelegt hat: alle in einer Liste
    zu_geraet(f, 1);
    menue(f, zeile_von("/rd/1", "brief.txt"), 4, None);
    bis(|| sys::fenster_liste().iter().any(|w| w.titel == "Delete"), "Rückfrage");
    f.knopf(JA);
    bis(|| intern.join("Papierkorb/brief.txt").exists(), "Brief im Papierkorb");
    std::fs::write(sd.join("ESP32-OS/Papierkorb/zugelaufen.txt"), "z").unwrap();
    std::fs::remove_dir_all(sd.join("ESP32-OS/Papierkorb/kaputt")).unwrap();
    menue(f, zeile_von("/rd/1", "bild.png"), 2, None);
    zu_geraet(f, 2);
    bis(|| titel() == "Files - /rd/1/Papierkorb" && info_zeile().starts_with("5 items"), "beide Geräte");
    assert!(!da(K_EINFUEGEN), "in den Papierkorb wird nichts eingefügt");
    foto("dateien_korb_beide");
    // (bild1, bild3, bild4, brief, zugelaufen)
    menue(f, 0, 2, None);
    for i in [3, 4] {
        f.tippen(LX, zeile(i));
    }
    bis(|| info_zeile() == "3 selected", "drei im Papierkorb gewählt");
    foto("dateien_korb_auswahl");
    f.knopf(K_HOLEN);
    bis(|| info_zeile() == "Restored: 3 items", "wiederhergestellt");
    assert!(sd.join("bild1.txt").exists() && intern.join("brief.txt").exists(), "jede an ihrem Ort");
    assert!(sd.join("zugelaufen.txt").exists(), "ohne Herkunft: zuoberst auf ihr Gerät");
    f.knopf(K_LEEREN);
    bis(|| sys::fenster_liste().iter().any(|w| w.titel == "Empty"), "Rückfrage Leeren");
    f.knopf(JA);
    bis(|| std::fs::read_dir(sd.join("ESP32-OS/Papierkorb")).unwrap().count() == 0, "beide leer");
    bis(|| !da(K_EINTRAG), "Liste leer");
    assert_eq!(std::fs::read_dir(intern.join("Papierkorb")).unwrap().count(), 0);

    // In einen vollen Ordner eingefügt: Die Liste rollt zur neuen Datei
    std::fs::create_dir(intern.join("voll")).unwrap();
    for i in 1..=12 {
        std::fs::write(intern.join(format!("voll/a{i:02}.txt")), "x").unwrap();
    }
    zu_geraet(f, 1);
    menue(f, zeile_von("/rd/1", "bild.png"), 1, None);
    f.tippen(LX, zeile(zeile_von("/rd/1", "voll")));
    bis(|| titel() == "Files - /rd/1/voll", "voller Ordner");
    f.knopf(K_EINFUEGEN);
    bis(|| info_zeile() == "1 pasted", "in den vollen eingefügt");
    std::thread::sleep(Duration::from_millis(400));
    let (_, y) = knopf(K_EINTRAG + 12);
    let (oben, hoch) = (48 + liste().1, liste().3);
    assert!((oben..=oben + hoch).contains(&(y - ZEILE / 2)) && y + ZEILE / 2 <= oben + hoch, "die neue Datei steht ganz in der Sicht: {y} in {oben} + {hoch}");
    assert!(intern.join("bild.png").exists() && kern::neue_abstuerze().is_empty());
}
