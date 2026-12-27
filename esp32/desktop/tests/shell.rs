//! D1-Nachweis (PC): Startbild → Desktop mit Symbolen und Taskleiste,
//! Startmenü und Info-Dialog per Touch.

use kern::{KernAlloc, sys};
use std::path::Path;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn fnv(px: &[u32]) -> u64 {
    px.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &p| (h ^ u64::from(p)).wrapping_mul(0x100_0000_01b3))
}

/// Uhrzeit in der Taskleiste ändert sich: Vergleich ohne die rechten 66 px der
/// Leiste … und im Info-Fenster ohne die Zahl der laufenden Programme (das
/// Startmenü oder das Startbild kann gerade noch enden).
fn maske(name: &str, px: &[u32]) -> Vec<u32> {
    let zahl = |x: usize, y: usize| name == "d1_info" && (500..530).contains(&x) && (200..222).contains(&y);
    px.iter().enumerate().map(|(i, &p)| if (i % 640 >= 574 && i / 640 >= 320) || zahl(i % 640, i / 640) { 0 } else { p }).collect()
}

/// Steht `vorher` wieder da? An den runden Ecken mischt sich der Rahmen mit
/// dem, was schon im Bild des Fensters stand: Nach einem Wechsel der Seite sind
/// sie bis zu zwei Farbstufen anders.
fn wieder_da(vorher: &[u32]) {
    let beginn = Instant::now();
    loop {
        std::thread::sleep(Duration::from_millis(300));
        let (a, b) = (maske("d1_info", vorher), maske("d1_info", &sys::foto().2));
        let anders = |(a, b): (&u32, &u32)| (0..3).any(|k| (a >> (8 * k) & 255).abs_diff(b >> (8 * k) & 255) > 17);
        let n = a.iter().zip(&b).filter(|p| anders(*p)).count();
        if n == 0 {
            return;
        }
        assert!(beginn.elapsed() < Duration::from_secs(3), "{n} Punkte anders als vorher");
    }
}

fn bild(name: &str) -> Vec<u32> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    std::fs::create_dir_all(&dir).unwrap();
    let neu = std::env::var_os("ERWARTET_NEU").is_some();
    let soll = if neu { String::new() } else { std::fs::read_to_string(dir.join(format!("{name}.fnv"))).expect("ERWARTET_NEU=1") };
    let beginn = Instant::now();
    loop {
        std::thread::sleep(Duration::from_millis(300));
        let (w, h, px) = sys::foto();
        let maske = maske(name, &px);
        let ist = format!("{:016x}", fnv(&maske));
        if neu {
            desktop::bild_schreiben(&dir.join(format!("{name}.png")), &spatz::image::encode_png(w, h, &px));
            std::fs::write(dir.join(format!("{name}.fnv")), &ist).unwrap();
        } else if soll.trim() != ist {
            // unter Last fehlt manchmal noch die Taskleiste
            if beginn.elapsed() < Duration::from_secs(3) {
                continue;
            }
            desktop::bild_schreiben(&dir.join(format!("{name}.ist.png")), &spatz::image::encode_png(w, h, &px));
            panic!("Bild {name} weicht ab");
        }
        return px;
    }
}

fn tippen(x: i32, y: i32) {
    sys::eingabe::maus(x, y, 1);
    std::thread::sleep(Duration::from_millis(50));
    sys::eingabe::maus(x, y, 0);
    std::thread::sleep(Duration::from_millis(100));
}

fn titel_da(t: &str) -> bool {
    kern::kern_abschnitt(|| kern::fenster::mit_welt(|w| w.fenster_liste().iter().any(|f| f.titel == t)))
}

#[test]
fn desktop_startet_mit_taskleiste_menue_und_info() {
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    // (ohne Ordner für die Einstellungen kam manchmal die Meldung ins Bild,
    // dass sie sich nicht speichern lassen)
    let wurzel = std::env::temp_dir().join(format!("esp32os_shell_{}", std::process::id()));
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\n").unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(0));
    bild("d1_startbild");
    let t = Instant::now();
    while !titel_da("") && kern::liste().iter().filter(|p| p.name.starts_with('@')).count() < 2 {
        assert!(t.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(1500));
    bild("d1_desktop");
    // Startknopf (links in der Leiste)
    tippen(40, 360 - 20);
    std::thread::sleep(Duration::from_millis(300));
    assert!(titel_da("ESP32-OS"), "Startmenü offen");
    bild("d1_menue");
    // „Über ESP32-OS“ ist vorletzter Eintrag; Menü-Fenster liegt über der Leiste
    let (my, n) = kern::kern_abschnitt(|| {
        kern::fenster::mit_welt(|w| {
            let s = w.fenster_liste().into_iter().find(|f| f.titel == "ESP32-OS").unwrap().slot;
            let f = w.slots[s].as_ref().unwrap().fenster.as_ref().unwrap();
            (f.y, f.knoepfe.iter().filter(|k| !k.system).count())
        })
    });
    // „Info“ steht nach „Suchen...“ (Z54) – Lage aus dem Startmenü
    let _ = (n, my);
    let (x, y) = desktop::shell::menue_eintrag_mitte("info").expect("Info im Menü");
    tippen(x, y);
    let t = Instant::now();
    while !titel_da("About ESP32-OS") {
        assert!(t.elapsed() < Duration::from_secs(5), "Info-Dialog erscheint nicht");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!titel_da("ESP32-OS"), "Menü schliesst nach Auswahl");
    let info = bild("d1_info");
    // Anleitung: QR-Code fürs Handy, und wieder zurück
    let (hx, hy, hb, hh) = desktop::shell::INFO_HILFE;
    let hilfe = || {
        let (x, y) = kern::kern_abschnitt(|| {
            kern::fenster::mit_welt(|w| {
                let s = w.fenster_liste().into_iter().find(|f| f.titel == "About ESP32-OS").unwrap().slot;
                let f = w.slots[s].as_ref().unwrap().fenster.as_ref().unwrap();
                let k = f.knoepfe.iter().find(|k| k.id == 3).expect("Knopf Anleitung");
                (f.x + k.x + k.w / 2, f.y + k.y + k.h / 2)
            })
        });
        tippen(x, y);
        std::thread::sleep(Duration::from_millis(400));
    };
    assert!(hb >= 100 && hh >= 40 && hx > 160 && hy > 0);
    hilfe();
    bild("d1_anleitung");
    hilfe();
    wieder_da(&info);
    // OK (Fenster 100,20; Arbeitsbereich +5,+48; Knopf bei 320,182 100×40)
    tippen(100 + 5 + 370, 20 + 48 + 200);
    let t = Instant::now();
    while titel_da("About ESP32-OS") {
        assert!(t.elapsed() < Duration::from_secs(5), "Info-Dialog schliesst nicht");
        std::thread::sleep(Duration::from_millis(20));
    }
    // Q1: Programm aus dem Menü startet nicht → sichtbare Meldung (vorher
    // nur im Log)
    desktop::shell::starten("gibt_es_nicht");
    let t = Instant::now();
    while !titel_da("Program not started") {
        assert!(t.elapsed() < Duration::from_secs(5), "keine Meldung bei Startfehler");
        std::thread::sleep(Duration::from_millis(20));
    }
}
