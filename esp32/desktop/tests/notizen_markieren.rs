//! Notizen (PC): Text markieren wie auf dem Handy. Ein langer Druck markiert
//! das Wort und zeigt das Menü, an den Griffen lässt sich die Markierung
//! ziehen; Kopieren, Ausschneiden, Einfügen und Alles markieren.

use desktop::gesten::Gesten;
use desktop::konfig::{self, Design};
use desktop::notizen::{K_SPEICHERN, K_TEXT, zeichen_zuletzt};
use desktop::ui::Schrift;
use kern::{KernAlloc, sys};
use kolibri::dialog::kontextmenue_mitte;
use std::path::Path;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn titel() -> Vec<String> {
    sys::fenster_liste().iter().map(|f| f.titel.clone()).collect()
}

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(8), "Zeitüberschreitung: {was}; Fenster: {:?}; Ablage: {:?}; {} Zeichen", titel(), sys::ablage_text(), zeichen_zuletzt());
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn foto(name: &str) {
    std::thread::sleep(Duration::from_millis(300));
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join(format!("{name}.png")), &spatz::image::encode_png(w, h, &px));
}

/// Fenster dieses Programms: gezeichnete Knöpfe und Zeichenfläche.
fn mit_notizen<R>(f: impl Fn(&kern::fenster::Fenster) -> R) -> R {
    let pid = kern::liste().iter().find(|p| p.name == "notizen" && !p.endet).expect("Notizen").pid;
    kern::kern_abschnitt(|| kern::fenster::mit_welt(|w| f(w.slots.iter().flatten().filter(|s| s.pid == pid).find_map(|s| s.fenster.as_ref()).expect("Fenster"))))
}

/// Ist etwas markiert? (Dann gehört der Text dem Finger.)
fn markiert() -> bool {
    mit_notizen(|f| f.zeichenflaeche.is_some())
}

/// Punkt in Zeile `zeile`, hinter dem Text `davor` (und `dx` weiter).
fn ort(zeile: i32, davor: &str, dx: i32) -> (i32, i32) {
    let (x, y) = mit_notizen(|f| match f.zeichenflaeche {
        Some(l) => (f.x + l.0, f.y + l.1),
        None => {
            let k = f.knoepfe.iter().filter(|k| k.id == K_TEXT).max_by_key(|k| k.h).expect("Text");
            (f.x + k.x, f.y + k.y)
        }
    });
    let oben = if sys::tastatur_soll().0 { 4 } else { 8 };
    (x + 14 + kern::glatt::breite(Schrift::Text, davor) + dx, y + oben + zeile * 20 + 10)
}

struct Finger {
    g: Gesten,
    t: u64,
}

impl Finger {
    fn schritt(&mut self, dt: u64, p: Option<(i32, i32)>) {
        self.t += dt;
        self.g.schritt(self.t, [p, None]);
        std::thread::sleep(Duration::from_millis(8));
    }
    fn halten(&mut self, p: (i32, i32), ms: u64) {
        for _ in 0..=ms / 50 {
            self.schritt(50, Some(p));
        }
        self.los();
    }
    fn los(&mut self) {
        self.schritt(30, None);
        std::thread::sleep(Duration::from_millis(80));
        self.schritt(100, None);
        self.t += 600;
        std::thread::sleep(Duration::from_millis(250));
    }
    fn tippen(&mut self, p: (i32, i32)) {
        self.halten(p, 80);
    }
    fn ziehen(&mut self, a: (i32, i32), b: (i32, i32)) {
        self.schritt(20, Some(a));
        std::thread::sleep(Duration::from_millis(60));
        for i in 1..=12 {
            self.schritt(25, Some((a.0 + (b.0 - a.0) * i / 12, a.1 + (b.1 - a.1) * i / 12)));
        }
        std::thread::sleep(Duration::from_millis(80));
        self.los();
    }
    /// Eintrag `was` im Menü, das nach einem Druck bei `p` offen ist.
    fn waehlen(&mut self, p: (i32, i32), namen: &[&str], was: &str) {
        let i = namen.iter().position(|n| *n == was).expect("Eintrag");
        self.tippen(kontextmenue_mitte(p.0, p.1 + 16, namen, i));
    }
}

const WORT: [&str; 3] = ["Cut", "Copy", "Select all"];
const ALLE4: [&str; 4] = ["Cut", "Copy", "Paste", "Select all"];

#[test]
fn markieren_kopieren_einfuegen() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_markieren_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("sys/settings")).unwrap();
    std::fs::create_dir_all(wurzel.join("sd/Notizen")).unwrap();
    std::fs::write(wurzel.join("sys/settings/esp32os.ini"), "[system]\nsetup=1\n").unwrap();
    let datei = wurzel.join("sd/Notizen/Einkauf.txt");
    std::fs::write(&datei, "Milch, Brot und Käse\nZucker\n\nhttps://example.org/rezept?x=1.").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", wurzel.join("sys"));
    kern::datei::einhaengen("/sd0/1", wurzel.join("sd"));
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    assert!(kern::datei::starten("/sys/notizen", "/sd0/1/Notizen/Einkauf.txt") > 0);
    bis(|| titel().iter().any(|t| t == "Einkauf"), "Notiz offen");
    std::thread::sleep(Duration::from_millis(400));
    let mut f = Finger { g: Gesten::default(), t: 1000 };

    // Langer Druck auf „Brot“: Wort markiert, Menü; die Tastatur bleibt zu
    let brot = ort(0, "Milch, ", 12);
    f.halten(brot, 700);
    bis(markiert, "Wort markiert");
    foto("notizen_menue");
    assert!(!sys::tastatur_soll().0, "keine Tastatur zum Kopieren");
    f.waehlen(brot, &WORT, "Copy");
    bis(|| sys::ablage_text().as_deref() == Some("Brot"), "ohne das Komma und Leerzeichen");
    bis(|| !markiert(), "Markierung weg");

    // Nochmals, das Menü zu: Der hintere Griff lässt sich bis „und“ ziehen,
    // danach der vordere bis zum Anfang
    f.halten(brot, 700);
    bis(markiert, "wieder markiert");
    f.tippen((620, 200));
    std::thread::sleep(Duration::from_millis(300));
    assert!(markiert(), "Menü zu, die Markierung bleibt");
    foto("notizen_griffe");
    let (a, b) = (ort(0, "Milch, Brot", 2), ort(0, "Milch, Brot und", 1));
    f.ziehen((a.0, a.1 + 14), (b.0, b.1 + 14));
    std::thread::sleep(Duration::from_millis(300));
    foto("notizen_gezogen");
    f.waehlen((b.0, b.1 + 14), &ALLE4, "Copy");
    bis(|| sys::ablage_text().as_deref() == Some("Brot und"), "bis zum gezogenen Griff");

    // Eine Adresse bleibt ganz (ohne den Punkt am Satzende)
    let adresse = ort(3, "https://exa", 0);
    f.halten(adresse, 700);
    f.waehlen(adresse, &ALLE4, "Copy");
    bis(|| sys::ablage_text().as_deref() == Some("https://example.org/rezept?x=1"), "Adresse");

    // „Zucker“ durch Kopiertes ersetzen; Fremdes ohne Steuerzeichen
    sys::ablage_text_setzen("Mehl\r\n\u{7}2 kg");
    let zucker = ort(1, "Zu", 0);
    f.halten(zucker, 700);
    f.waehlen(zucker, &ALLE4, "Paste");
    bis(|| titel().iter().any(|t| t == "Einkauf *"), "eingefügt");
    f.halten(ort(0, "Milch, Brot und Käse", 80), 700);
    // (neben dem Text: kein Wort, nur Einfügen und Alles markieren)
    std::thread::sleep(Duration::from_millis(200));
    assert!(!markiert(), "neben dem Text ist kein Wort");
    f.tippen((620, 200));
    f.tippen(desktop::ui::knopf_holen("notizen", K_SPEICHERN).expect("Speichern"));
    let soll = "Milch, Brot und Käse\nMehl\n2 kg\n\nhttps://example.org/rezept?x=1.";
    bis(|| std::fs::read_to_string(&datei).unwrap() == soll, "gespeichert");

    // Alles markieren, ausschneiden, wieder einfügen
    let kaese = ort(0, "Milch, Brot und K", 0);
    f.halten(kaese, 700);
    f.waehlen(kaese, &ALLE4, "Select all");
    std::thread::sleep(Duration::from_millis(300));
    foto("notizen_alles");
    f.waehlen(kaese, &["Cut", "Copy", "Paste"], "Cut");
    bis(|| zeichen_zuletzt() == 0, "leer");
    assert_eq!(sys::ablage_text().as_deref(), Some(soll));
    let leer = ort(2, "", 60);
    f.halten(leer, 700);
    f.waehlen(leer, &["Paste"], "Paste");
    bis(|| zeichen_zuletzt() as usize == soll.chars().count(), "alles wieder da");

    // Im Schreibmodus: Tippen ersetzt, was markiert ist; ein Tipp daneben
    // hebt die Markierung auf
    f.tippen(ort(0, "Milch", 0));
    bis(|| sys::tastatur_soll().0, "Tastatur");
    std::thread::sleep(Duration::from_millis(500));
    let milch = ort(0, "Mi", 0);
    f.halten(milch, 700);
    bis(markiert, "Milch");
    foto("notizen_markiert_tippen");
    // (auf der Bildschirmtastatur, das Menü ist noch offen: es geht zu)
    let (_, x, y) = desktop::tastatur::tastenmitte('o', 640).unwrap();
    f.tippen((x, desktop::tastatur::oben() + y));
    bis(|| zeichen_zuletzt() as usize == soll.chars().count() - 4, "ein Zeichen statt fünf");
    bis(|| !markiert(), "nichts mehr markiert");
    let mehl = ort(1, "Me", 0);
    f.halten(mehl, 700);
    bis(markiert, "Mehl");
    f.tippen((620, 100));
    std::thread::sleep(Duration::from_millis(200));
    f.tippen(ort(0, "O, Brot und Käse", 150));
    bis(|| !markiert(), "ein Tipp daneben hebt auf");
    assert_eq!(zeichen_zuletzt() as usize, soll.chars().count() - 4, "der Text bleibt");

    // Was nicht mehr hineinpasst, ändert nichts
    sys::ablage_text_setzen(&"x".repeat(70_000));
    let daneben = ort(1, "Mehl", 100);
    f.halten(daneben, 700);
    f.waehlen(daneben, &["Paste", "Select all"], "Paste");
    bis(|| !sys::tastatur_soll().0, "Tastatur zu, die Meldung ist zu sehen");
    foto("notizen_zu_lang");
    assert!(titel().iter().any(|t| t == "Einkauf *"), "die Notiz ist noch offen");
    assert_eq!(zeichen_zuletzt() as usize, soll.chars().count() - 4, "nichts eingefügt");

    // dunkel und im Stil „KolibriOS“ (über die Einstellungen: Der Desktop
    // stellt sonst das Gespeicherte wieder her)
    for (name, dunkel) in [("dunkel", true), ("kolibrios", false)] {
        kern::beende(kern::liste().iter().find(|p| p.name == "notizen").unwrap().pid);
        sys::textfeld_fokus(false);
        if dunkel {
            assert!(konfig::design_setzen(Design::Dunkel));
        } else {
            assert!(konfig::design_setzen(Design::Hell) && konfig::stil_setzen(kern::thema::OLDSCHOOL));
        }
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!((kern::dunkel::AN.load(Relaxed), kern::thema::oldschool()), (dunkel, !dunkel), "{name}");
        assert!(kern::datei::starten("/sys/notizen", "/sd0/1/Notizen/Einkauf.txt") > 0);
        std::thread::sleep(Duration::from_millis(1200));
        let brot = ort(0, "Milch, ", 12);
        f.halten(brot, 700);
        bis(markiert, name);
        foto(&format!("notizen_menue_{name}"));
        f.tippen((620, 200));
        bis(markiert, "die Markierung bleibt");
        foto(&format!("notizen_griffe_{name}"));
    }
    assert!(kern::neue_abstuerze().is_empty());
    std::fs::remove_dir_all(&wurzel).ok();
}
