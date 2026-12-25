//! A1-Nachweis (PC): Notizen per Touch. Vorhandene Notiz antippen → Text
//! geladen; „Neu“, Text antippen → Bildschirmtastatur, „Hallo Welt“,
//! Eingabe, „Zeile 2“ über die Tasten der Bildschirmtastatur, „Speichern“ →
//! Datei mit genau diesem Inhalt im Notizen-Ordner (eingehängter Ordner =
//! SD-Karte).

use desktop::gesten::Gesten;
use desktop::notizen::{K_EINTRAG, K_LOESCHEN, K_NEU, K_SPEICHERN, K_TEXT, zeichen_zuletzt};
use desktop::tastatur::{sondertaste, tastenmitte};
use kern::{KernAlloc, sys};
use std::path::Path;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(10), "Zeitüberschreitung: {was}; Fenster: {:?}", titel());
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn titel() -> Vec<String> {
    sys::fenster_liste().iter().map(|f| f.titel.clone()).collect()
}

fn hat(t: &str) -> bool {
    titel().iter().any(|x| x == t)
}

struct Finger {
    g: Gesten,
    t: u64,
}

impl Finger {
    fn knopf(&mut self, id: u32) {
        let (x, y) = desktop::ui::knopf_holen("notizen", id).unwrap_or_else(|| panic!("Knopf {id}"));
        self.tippen(x, y);
    }
    fn tippen(&mut self, x: i32, y: i32) {
        let mut d = 0;
        while d <= 80 {
            self.g.schritt(self.t + d, [Some((x, y)), None]);
            d += 50;
            std::thread::sleep(Duration::from_millis(5));
        }
        self.t += 130;
        self.g.schritt(self.t, [None, None]);
        std::thread::sleep(Duration::from_millis(60));
        self.t += 100;
        self.g.schritt(self.t, [None, None]);
        self.t += 600;
        std::thread::sleep(Duration::from_millis(120));
    }

    /// Wischen von a nach b in 200 ms (10 Schritte), dann loslassen.
    fn wischen(&mut self, a: (i32, i32), b: (i32, i32)) {
        for i in 0..=10 {
            let p = (a.0 + (b.0 - a.0) * i / 10, a.1 + (b.1 - a.1) * i / 10);
            self.g.schritt(self.t, [Some(p), None]);
            self.t += 20;
            std::thread::sleep(Duration::from_millis(15));
        }
        self.g.schritt(self.t, [None, None]);
        self.t += 800;
        std::thread::sleep(Duration::from_millis(500));
    }
}

fn knopf_da(id: u32) -> bool {
    desktop::ui::knopf_mitte("notizen", id).is_some()
}

fn foto(name: &str) {
    std::thread::sleep(Duration::from_millis(300));
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join(format!("{name}.png")), &spatz::image::encode_png(w, h, &px));
}

/// Oberkante der Bildschirmtastatur – wie `tastatur::dienst` sie legt.
fn tastatur_oben() -> i32 {
    desktop::tastatur::oben()
}

fn tippe_text(f: &mut Finger, text: &str) {
    for c in text.chars() {
        let oben = tastatur_oben();
        if c == '\n' {
            let (x, y) = sondertaste("enter", 640);
            f.tippen(x, oben + y);
            continue;
        }
        let (ebene, x, y) = tastenmitte(c, 640).unwrap_or_else(|| panic!("keine Taste für {c}"));
        if ebene == "gross" {
            let (sx, sy) = sondertaste("shift", 640);
            f.tippen(sx, oben + sy);
        }
        f.tippen(x, oben + y);
        // Tastatur folgt der Zeile der Schreibmarke
        std::thread::sleep(Duration::from_millis(120));
    }
}

/// Kreuz des Fensters, dessen Titel so beginnt.
fn kreuz_von(titel: &str) -> (i32, i32) {
    kern::fenster::mit_welt(|w| {
        w.stapel.iter().rev().find_map(|&s| {
            let fe = w.slots[s].as_ref()?.fenster.as_ref()?;
            let k = fe.knoepfe.iter().find(|k| k.system && k.id == 1)?;
            fe.titel.starts_with(titel).then(|| (fe.x + k.x + k.w / 2, fe.y + k.y + k.h / 2))
        })
    })
    .expect("Kreuz")
}

#[test]
fn notizen_oeffnen_bearbeiten_speichern() {
    let wurzel = std::env::temp_dir().join("esp32os_a1_test");
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("sys/settings")).unwrap();
    std::fs::write(wurzel.join("sys/settings/esp32os.ini"), "[system]\nsetup=1\n").unwrap();
    std::fs::create_dir_all(wurzel.join("sd/Notizen")).unwrap();
    std::fs::write(wurzel.join("sd/Notizen/Einkauf.txt"), "Milch\nBrot").unwrap();
    // A-Review: zu grosse Datei (300 KB) und mehr Notizen als Listenzeilen
    let gross = "x".repeat(99) + "\n";
    std::fs::write(wurzel.join("sd/Notizen/Gross.txt"), gross.repeat(3000)).unwrap();
    for n in ["Z1", "Z2", "Z3"] {
        std::fs::write(wurzel.join(format!("sd/Notizen/{n}.txt")), n).unwrap();
    }
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", wurzel.join("sys"));
    kern::datei::einhaengen("/rd/1", wurzel.join("sys"));
    kern::datei::einhaengen("/sd0/1", wurzel.join("sd"));
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    assert!(kern::datei::starten("/sys/notizen", "/sd0/1/Notizen") > 0);
    bis(|| hat("New note"), "Notizen offen");
    let mut f = Finger { g: Gesten::default(), t: 1000 };

    // vorhandene Notiz öffnen
    f.knopf(K_EINTRAG);
    bis(|| hat("Einkauf"), "Notiz geöffnet");
    foto("a1_geoeffnet");

    // neue Notiz, Text antippen → Tastatur
    f.knopf(K_NEU);
    bis(|| hat("New note"), "neue Notiz");
    f.knopf(K_TEXT);
    bis(|| sys::tastatur_soll().0, "Tastatur bei Fokus");
    std::thread::sleep(Duration::from_millis(300));
    tippe_text(&mut f, "Hallo Welt\nZeile 2");
    bis(|| hat("New note *"), "Text geändert");
    // Schreibmodus: beide Zeilen über der Tastatur (vorher nur die mit
    // der Schreibmarke), die Tastatur steht unter dem Textbereich
    let unten = match sys::tastatur_soll().1 {
        Some(c) => c.y1,
        None => panic!("Lage des Textbereichs"),
    };
    assert!(tastatur_oben() >= unten, "Tastatur ab y {} verdeckt den Textbereich bis {unten}", tastatur_oben());
    foto("a1_getippt");

    // „Weg“ blendet die Tastatur aus; erneutes Antippen des Textes zeigt
    // sie wieder (Fokus war noch gesetzt – vorher blieb sie weg)
    let (wx, wy) = sondertaste("weg", 640);
    f.tippen(wx, tastatur_oben() + wy);
    bis(|| !sys::tastatur_soll().0, "Tastatur weg");
    // ohne Tastatur wieder die volle Ansicht (mit Liste)
    std::thread::sleep(Duration::from_millis(400));
    foto("a1_tastatur_weg");
    f.knopf(K_TEXT);
    bis(|| sys::tastatur_soll().0, "Tastatur nach erneutem Antippen wieder da");
    std::thread::sleep(Duration::from_millis(300));

    // speichern
    f.knopf(K_SPEICHERN);
    bis(|| hat("Hallo Welt"), "gespeichert");
    let inhalt = std::fs::read_to_string(wurzel.join("sd/Notizen/Hallo Welt.txt")).expect("Datei auf der SD-Karte");
    assert_eq!(inhalt, "Hallo Welt\nZeile 2");
    assert_eq!(std::fs::read_to_string(wurzel.join("sd/Notizen/Einkauf.txt")).unwrap(), "Milch\nBrot", "andere Notiz unverändert");
    assert!(!sys::tastatur_soll().0, "Tastatur nach dem Speichern zu");
    foto("a1_gespeichert");

    // A-Review: Ungespeichertes erst beim zweiten Antippen von „Neu“ weg
    f.knopf(K_TEXT);
    bis(|| sys::tastatur_soll().0, "Tastatur bei Fokus");
    std::thread::sleep(Duration::from_millis(300));
    tippe_text(&mut f, "!");
    bis(|| hat("Hallo Welt *"), "geändert");
    f.tippen(wx, tastatur_oben() + wy);
    bis(|| !sys::tastatur_soll().0, "Tastatur weg");
    std::thread::sleep(Duration::from_millis(400));
    f.knopf(K_NEU);
    std::thread::sleep(Duration::from_millis(300));
    assert!(hat("Hallo Welt *"), "erstes Antippen verwirft nicht: {:?}", titel());
    f.knopf(K_NEU);
    bis(|| hat("New note"), "zweites Antippen verwirft");
    assert_eq!(std::fs::read_to_string(wurzel.join("sd/Notizen/Hallo Welt.txt")).unwrap(), "Hallo Welt\nZeile 2", "Datei unverändert");

    // A-Review: Datei über 64 KB nur lesen – Tippen ändert nichts,
    // „Speichern“ schreibt sie nicht gekürzt zurück
    // Liste: Einkauf, Gross, Hallo Welt, Z1 (4 Zeilen sichtbar)
    f.knopf(K_EINTRAG + 1);
    bis(|| hat("Gross"), "grosse Datei geöffnet");
    f.knopf(K_TEXT);
    bis(|| sys::tastatur_soll().0, "Tastatur bei Fokus");
    std::thread::sleep(Duration::from_millis(300));
    tippe_text(&mut f, "a");
    std::thread::sleep(Duration::from_millis(300));
    assert!(hat("Gross"), "nur lesen, nicht geändert: {:?}", titel());
    f.knopf(K_SPEICHERN);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(std::fs::metadata(wurzel.join("sd/Notizen/Gross.txt")).unwrap().len(), 300_000, "grosse Datei unverändert");

    // A-Review: Wischen blättert die Liste (6 Notizen, 4 Zeilen) – danach ist
    // die vierte Zeile „Z3“
    let liste = desktop::ui::knopf_holen("notizen", K_EINTRAG + 2).unwrap();
    f.wischen((liste.0, liste.1 + 60), (liste.0, liste.1 - 60));
    f.knopf(K_EINTRAG + 5);
    bis(|| hat("Z3"), "nach dem Wischen: Z3 in der vierten Zeile");

    // Review 19.12. (Z16): Datei in Windows-1252 („Käse“, 0xE4) – nur
    // lesen, Speichern schreibt nichts zurück
    let latin1 = b"K\xE4se\r\n".to_vec();
    std::fs::write(wurzel.join("sd/Notizen/Z3.txt"), &latin1).unwrap();
    f.knopf(K_EINTRAG + 4);
    bis(|| hat("Z2"), "Z2 geöffnet");
    f.knopf(K_EINTRAG + 5);
    bis(|| hat("Z3"), "Windows-Datei geöffnet");
    f.knopf(K_TEXT);
    bis(|| sys::tastatur_soll().0, "Tastatur bei Fokus");
    std::thread::sleep(Duration::from_millis(300));
    tippe_text(&mut f, "a");
    std::thread::sleep(Duration::from_millis(300));
    assert!(hat("Z3"), "kein UTF-8: nur lesen: {:?}", titel());
    f.knopf(K_SPEICHERN);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(std::fs::read(wurzel.join("sd/Notizen/Z3.txt")).unwrap(), latin1, "Windows-Datei unverändert");

    // CRLF-Datei: bearbeiten und speichern behält die Zeilenenden
    std::fs::write(wurzel.join("sd/Notizen/Z2.txt"), "eins\r\nzwei").unwrap();
    f.knopf(K_EINTRAG + 4);
    bis(|| hat("Z2"), "CRLF-Datei geöffnet");
    f.knopf(K_TEXT);
    bis(|| sys::tastatur_soll().0, "Tastatur bei Fokus");
    std::thread::sleep(Duration::from_millis(300));
    tippe_text(&mut f, "\ndrei");
    bis(|| hat("Z2 *"), "CRLF-Datei geändert");
    f.knopf(K_SPEICHERN);
    bis(|| hat("Z2"), "CRLF-Datei gespeichert");
    assert_eq!(std::fs::read_to_string(wurzel.join("sd/Notizen/Z2.txt")).unwrap(), "eins\r\nzwei\r\ndrei");

    // Kreuz mit Ungespeichertem: erst warnen, beim zweiten Mal schliessen
    f.knopf(K_TEXT);
    bis(|| sys::tastatur_soll().0, "Tastatur bei Fokus");
    std::thread::sleep(Duration::from_millis(300));
    tippe_text(&mut f, "!");
    bis(|| hat("Z2 *"), "geändert");
    let kreuz = kreuz_von("Z2");
    f.tippen(kreuz.0, kreuz.1);
    std::thread::sleep(Duration::from_millis(500));
    assert!(hat("Z2 *"), "erstes Kreuz schliesst nicht: {:?}", titel());
    bis(|| !sys::tastatur_soll().0, "Tastatur zu, Warnung sichtbar");
    std::thread::sleep(Duration::from_millis(300));
    foto("z16_notizen_kreuz");
    f.tippen(kreuz.0, kreuz.1);
    bis(|| !titel().iter().any(|t| t.starts_with("Z2")), "zweites Kreuz schliesst");
    assert_eq!(std::fs::read_to_string(wurzel.join("sd/Notizen/Z2.txt")).unwrap(), "eins\r\nzwei\r\ndrei", "verworfen, Datei wie gespeichert");

    // Z41: Notiz löschen – erst beim zweiten Tipp, dann im Papierkorb der SD
    std::fs::create_dir_all(wurzel.join("sd/ESP32-OS")).unwrap();
    assert!(kern::datei::starten("/sys/notizen", "/sd0/1/Notizen/Z1.txt") > 0);
    bis(|| hat("Z1"), "Z1 geöffnet");
    std::thread::sleep(Duration::from_millis(300));
    f.knopf(K_LOESCHEN);
    std::thread::sleep(Duration::from_millis(500));
    assert!(wurzel.join("sd/Notizen/Z1.txt").exists(), "erster Tipp löscht nicht");
    assert!(hat("Z1"), "noch offen: {:?}", titel());
    foto("z41_notiz_loeschen");
    f.knopf(K_LOESCHEN);
    bis(|| !wurzel.join("sd/Notizen/Z1.txt").exists(), "zweiter Tipp löscht");
    assert_eq!(std::fs::read_to_string(wurzel.join("sd/ESP32-OS/Papierkorb/Z1.txt")).unwrap(), "Z1", "im Papierkorb");
    bis(|| hat("New note"), "danach leere neue Notiz");
    for p in kern::liste().iter().filter(|p| p.name == "notizen") {
        kern::beende(p.pid);
    }

    // Z141: Eigene Notizen speichern sich von selbst
    let eigene = wurzel.join("sd/ESP32-OS/Notizen");
    std::fs::create_dir_all(&eigene).unwrap();
    std::fs::write(eigene.join("Einkauf.txt"), "Einkauf\nMilch, Brot, Kaffee\n2 kg Mehl").unwrap();
    std::fs::write(eigene.join("Velo.txt"), "Velo\n").unwrap();
    std::fs::write(eigene.join("Werkstatt_ Licht.txt"), "Werkstatt: Licht\n\nLampe links flackert, Ersatz bestellen").unwrap();
    let lesen = |n: &str| std::fs::read_to_string(eigene.join(n)).unwrap_or_default();
    kern::starte_name("notizen").unwrap();
    bis(|| hat("New note"), "eigene Notizen offen");
    std::thread::sleep(Duration::from_millis(400));
    foto("z141_liste");
    // beim Ausblenden der Tastatur
    f.knopf(K_EINTRAG);
    bis(|| hat("Einkauf"), "Einkauf offen");
    f.knopf(K_TEXT);
    bis(|| sys::tastatur_soll().0, "Tastatur");
    std::thread::sleep(Duration::from_millis(300));
    tippe_text(&mut f, "\neier");
    foto("z141_schreiben");
    assert!(!lesen("Einkauf.txt").contains("eier"), "noch nicht: es wird gerade getippt");
    f.tippen(wx, tastatur_oben() + wy);
    bis(|| lesen("Einkauf.txt") == "Einkauf\nMilch, Brot, Kaffee\n2 kg Mehl\neier", "gespeichert mit der Tastatur zu");
    std::thread::sleep(Duration::from_millis(400));
    foto("z141_offen");
    // neue Notiz: der Haken speichert, der Name kommt aus der ersten Zeile
    f.knopf(K_NEU);
    bis(|| hat("New note"), "neue Notiz");
    f.knopf(K_TEXT);
    bis(|| sys::tastatur_soll().0, "Tastatur");
    std::thread::sleep(Duration::from_millis(300));
    tippe_text(&mut f, "ideen");
    f.knopf(K_SPEICHERN);
    bis(|| lesen("ideen.txt") == "ideen" && hat("ideen"), "neue Notiz gespeichert");
    // Pause beim Schreiben: gespeichert, die Tastatur bleibt
    f.knopf(K_TEXT);
    bis(|| sys::tastatur_soll().0, "Tastatur");
    std::thread::sleep(Duration::from_millis(300));
    tippe_text(&mut f, "\neins");
    bis(|| lesen("ideen.txt") == "ideen\neins", "nach der Pause gespeichert");
    assert!(sys::tastatur_soll().0, "Tastatur bleibt");
    tippe_text(&mut f, "!");
    assert_eq!(zeichen_zuletzt(), 11);
    // Z143: Ein anderes Fenster hat die Notiz geändert – beim nächsten Tipp
    // in den Text gilt der neue Stand, das eigene Speichern löscht ihn nicht
    f.tippen(wx, tastatur_oben() + wy);
    bis(|| lesen("ideen.txt") == "ideen\neins!", "gespeichert");
    std::fs::write(eigene.join("ideen.txt"), "ideen\neins!\nvom PC").unwrap();
    f.knopf(K_TEXT);
    bis(|| sys::tastatur_soll().0 && zeichen_zuletzt() == 18, "neuer Stand");
    std::thread::sleep(Duration::from_millis(300));
    tippe_text(&mut f, "x");
    // Kreuz: ein Tipp genügt, nichts geht verloren
    let kreuz = kreuz_von("ideen");
    f.tippen(kreuz.0, kreuz.1);
    bis(|| !hat("ideen"), "ein Tipp aufs Kreuz schliesst");
    let inhalt = lesen("ideen.txt");
    assert!(inhalt.len() == 19 && inhalt.replace('x', "") == "ideen\neins!\nvom PC", "{inhalt}");
    // leere neue Notiz: keine Datei
    kern::starte_name("notizen").unwrap();
    bis(|| hat("New note"), "wieder offen");
    std::thread::sleep(Duration::from_millis(300));
    f.knopf(K_TEXT);
    bis(|| sys::tastatur_soll().0, "Tastatur");
    std::thread::sleep(Duration::from_millis(300));
    tippe_text(&mut f, " ");
    let kreuz = kreuz_von("New note");
    f.tippen(kreuz.0, kreuz.1);
    bis(|| !hat("New note"), "zu");
    assert_eq!(std::fs::read_dir(&eigene).unwrap().count(), 4, "keine leere Notiz");

    // Achtes Review: mitten im Ersetzen Strom weg – beim Öffnen ist die Notiz
    // wieder da
    std::fs::write(eigene.join("Rest.txt~"), "Rest").unwrap();
    kern::starte_name("notizen").unwrap();
    bis(|| lesen("Rest.txt") == "Rest" && !eigene.join("Rest.txt~").exists(), "zu Ende gebracht");
    std::fs::remove_file(eigene.join("Rest.txt")).unwrap();
    bis(|| hat("New note"), "offen");
    std::thread::sleep(Duration::from_millis(400));
    // Tastatur über die Taskleiste geöffnet, nie in den Text getippt: beim
    // Ausblenden ist auch eine einzige Zeile gespeichert
    sys::tastatur_umschalten();
    bis(|| sys::tastatur_soll().0, "Tastatur aus der Taskleiste");
    std::thread::sleep(Duration::from_millis(500));
    tippe_text(&mut f, "abc");
    f.tippen(wx, tastatur_oben() + wy);
    bis(|| lesen("abc.txt") == "abc", "eine Zeile gespeichert");
    bis(|| !sys::tastatur_soll().0, "Tastatur zu");
    std::thread::sleep(Duration::from_millis(400));
    // Tasten ohne Bildschirmtastatur (Fernbedienung), dann ein Tipp in die
    // Liste: Die neue Notiz kommt vor die anderen, geöffnet wird trotzdem die
    // angetippte
    let tasten = |s: &str| s.bytes().for_each(|c| sys::eingabe::taste(u32::from(c) << 8));
    f.knopf(K_NEU);
    bis(|| hat("New note"), "neue Notiz");
    tasten("aaa");
    bis(|| zeichen_zuletzt() == 3, "getippt");
    f.knopf(K_EINTRAG + 1);
    bis(|| hat("Einkauf"), "die angetippte Notiz");
    assert_eq!(lesen("aaa.txt"), "aaa");
    // gleicher Anfang wie eine andere Notiz: „aaa 2“, keine „Kopie“
    f.knopf(K_NEU);
    bis(|| hat("New note"), "noch eine neue Notiz");
    tasten("aaa");
    bis(|| zeichen_zuletzt() == 3, "getippt");
    f.knopf(K_EINTRAG + 2);
    bis(|| hat("Einkauf"), "wieder die angetippte Notiz");
    assert_eq!(lesen("aaa 2.txt"), "aaa", "mit Zahl gespeichert");
    // hier geschrieben und zugleich anderswo geändert: beides bleibt
    tasten("+");
    bis(|| lesen("Einkauf.txt").ends_with("eier+"), "nach der Pause gespeichert");
    let vorher = zeichen_zuletzt();
    tasten("1");
    bis(|| zeichen_zuletzt() == vorher + 1, "Taste angekommen");
    std::fs::write(eigene.join("Einkauf.txt"), "Einkauf\nneu vom PC").unwrap();
    bis(|| lesen("Einkauf (Copy).txt").ends_with("eier+1") && hat("Einkauf (Copy)"), "eigener Stand daneben");
    assert_eq!(lesen("Einkauf.txt"), "Einkauf\nneu vom PC");
    foto("z141_doppelt");
    // unverändert, dann ändert ein anderes Fenster: Die erste Taste holt es
    std::fs::write(eigene.join("Einkauf (Copy).txt"), "Einkauf\nzweiter Stand").unwrap();
    tasten("2");
    bis(|| zeichen_zuletzt() == 22, "neuer Stand und die Taste");
    bis(|| lesen("Einkauf (Copy).txt").len() == 22, "gespeichert");
    // Speichern geht nicht: Der alte Stand bleibt, die Tastatur gibt die
    // Meldung frei – einmal
    let sperre = eigene.join("Einkauf (Copy).txt~");
    std::fs::create_dir_all(sperre.join("x")).unwrap();
    f.knopf(K_TEXT);
    bis(|| sys::tastatur_soll().0, "Tastatur");
    std::thread::sleep(Duration::from_millis(400));
    tippe_text(&mut f, "z");
    bis(|| !sys::tastatur_soll().0, "Tastatur zu wegen der Meldung");
    foto("z141_fehler");
    assert_eq!(lesen("Einkauf (Copy).txt").len(), 22, "alter Stand noch da");
    f.knopf(K_TEXT);
    bis(|| sys::tastatur_soll().0, "wieder offen");
    std::thread::sleep(Duration::from_millis(5000));
    assert!(sys::tastatur_soll().0, "kein zweites Mal");
    std::fs::remove_dir_all(&sperre).unwrap();
    bis(|| lesen("Einkauf (Copy).txt").len() == 23, "gespeichert, sobald es geht");
    // Z157: Nach „gar“ kam eine Pause – der Name folgt der ersten Zeile,
    // solange er aus ihr stammt; ein eigener („Einkauf (Copy)“) bleibt
    f.tippen(wx, tastatur_oben() + wy);
    bis(|| !sys::tastatur_soll().0, "Tastatur zu");
    std::thread::sleep(Duration::from_millis(400));
    f.knopf(K_NEU);
    bis(|| hat("New note"), "neue Notiz");
    let vorher = std::fs::read_dir(&eigene).unwrap().count();
    tasten("gar");
    // (eine neue Notiz ohne zweite Zeile wartet länger)
    std::thread::sleep(Duration::from_secs(8));
    bis(|| lesen("gar.txt") == "gar" && hat("gar"), "nach langer Pause gespeichert");
    tasten("ten");
    bis(|| lesen("garten.txt") == "garten" && hat("garten"), "Name folgt der ersten Zeile");
    tasten("\rhecke");
    bis(|| lesen("garten.txt") == "garten\nhecke", "zweite Zeile: gleicher Name");
    assert_eq!(std::fs::read_dir(&eigene).unwrap().count(), vorher + 1, "eine einzige Datei");
    // Z158: Die Liste rollt zu ihr (vorher stand sie unsichtbar weiter unten)
    let davor = std::fs::read_dir(&eigene).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().to_lowercase().as_str() < "garten.txt").count();
    assert!(davor >= 4, "weiter unten als die sichtbaren Zeilen: {davor}");
    // (während das Fenster neu zeichnet, fehlen die Knöpfe einen Augenblick)
    bis(|| knopf_da(K_EINTRAG + davor as u32), "die offene Notiz ist in der Liste zu sehen");
    std::thread::sleep(Duration::from_millis(400));
    foto("z158_liste");
    for p in kern::liste().iter().filter(|p| p.name == "notizen") {
        kern::beende(p.pid);
    }
    // fremde Datei, nichts geändert: Der Haken lässt sie, wie sie ist
    let ini = wurzel.join("sd/probe.ini");
    std::fs::write(&ini, "a=1\r\nb=2\n").unwrap();
    assert!(kern::datei::starten("/sys/notizen", "/sd0/1/probe.ini") > 0);
    bis(|| hat("probe.ini"), "ini offen");
    std::thread::sleep(Duration::from_millis(400));
    f.knopf(K_TEXT);
    bis(|| sys::tastatur_soll().0, "Tastatur");
    std::thread::sleep(Duration::from_millis(400));
    f.knopf(K_SPEICHERN);
    bis(|| !sys::tastatur_soll().0, "Haken");
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(std::fs::read(&ini).unwrap(), b"a=1\r\nb=2\n");
    assert!(kern::neue_abstuerze().is_empty());
}
