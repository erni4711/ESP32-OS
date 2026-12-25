//! Umrechner per Touch (PC): Ziffern tippen, Bereich wechseln, Einheiten
//! antippen, Tauschen, Vorzeichen, Rücktaste und Löschen. Ein Modell mit
//! derselben Logik rechnet den erwarteten Stand nach jedem Tipp mit; am
//! Ende ein Bildschirmfoto (`tests/erwartet/umrechner.png`). Das Kreuz
//! speichert Bereich und Einheiten; der nächste Start beginnt damit.

use desktop::gesten::Gesten;
use desktop::umrechner::{K_BEREICH, K_NACH, K_TAUSCHEN, K_VON, TEMPERATUR, Umrechner, taste_id, zuletzt};
use kern::KernAlloc;
use std::path::Path;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn bis(soll: &str) {
    let t = Instant::now();
    while zuletzt() != soll {
        assert!(t.elapsed() < Duration::from_secs(10), "erwartet {soll:?}, zuletzt {:?}", zuletzt());
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn tippen(g: &mut Gesten, t: &mut u64, id: u32) {
    let p = desktop::ui::knopf_holen("umrechner", id).unwrap_or_else(|| panic!("Knopf {id}"));
    tippen_bildschirm(g, t, p);
}

fn tippen_bildschirm(g: &mut Gesten, t: &mut u64, (x, y): (i32, i32)) {
    for d in [0, 50] {
        g.schritt(*t + d, [Some((x, y)), None]);
        std::thread::sleep(Duration::from_millis(5));
    }
    *t += 100;
    g.schritt(*t, [None, None]);
    std::thread::sleep(Duration::from_millis(60));
    *t += 100;
    g.schritt(*t, [None, None]);
    *t += 600;
    std::thread::sleep(Duration::from_millis(120));
}

#[derive(Clone, Copy)]
enum Tipp {
    Taste(char),
    Bereich(usize),
    Einheit(bool),
    Tauschen,
}

#[test]
fn umrechner_per_finger() {
    let wurzel = std::env::temp_dir().join("esp32os_umrechner_test");
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nlanguage=de\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    kern::starte_name("umrechner").unwrap();
    let mut modell = Umrechner::default();
    bis(&modell.text());
    assert_eq!(zuletzt(), "0 1 m = 3,280839895 ft");
    let mut g = Gesten::default();
    let mut t = 1000u64;

    use Tipp::*;
    let ablauf = [
        Taste('C'), Taste('1'), Taste('0'), Taste('0'),
        // 100 °C → °F, getauscht, negativ, nach Kelvin
        Bereich(TEMPERATUR), Tauschen, Taste('n'), Einheit(true),
        // Daten: 1,5 GB in MiB und weiter
        Bereich(6), Taste('C'), Taste('1'), Taste(','), Taste('5'), Einheit(false), Einheit(false), Einheit(true),
        // Länge: Rücktaste, Komma, Zeit
        Bereich(0), Taste('<'), Taste('<'), Taste('9'), Einheit(false), Bereich(7), Taste('8'), Taste('0'), Taste('0'), Taste('0'), Taste('0'),
    ];
    for schritt in ablauf {
        let wo = match schritt {
            Taste(c) => {
                modell.taste(c);
                taste_id(c).expect("Taste")
            }
            Bereich(b) => {
                modell.bereich_waehlen(b);
                K_BEREICH + b as u32
            }
            Einheit(nach) => {
                modell.einheit_weiter(nach);
                if nach { K_NACH } else { K_VON }
            }
            Tauschen => {
                modell.tauschen();
                K_TAUSCHEN
            }
        };
        tippen(&mut g, &mut t, wo);
        bis(&modell.text());
    }
    assert!(zuletzt().starts_with("7 "), "Zeit: {}", zuletzt());
    // Gegenprobe des Modells mit einem festen Wert (100 °F in °C)
    let mut probe = Umrechner::default();
    for c in "C100".chars() {
        probe.taste(c);
    }
    probe.bereich_waehlen(TEMPERATUR);
    probe.tauschen();
    assert_eq!(probe.text(), "2 100 °F = 37,7777777778 °C");

    std::thread::sleep(Duration::from_millis(200));
    let (w, h, px) = kern::sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join("umrechner.png"), &spatz::image::encode_png(w, h, &px));
    eprintln!("Umrechner: {}", zuletzt());

    // Kreuz: Auswahl gespeichert; neuer Start beginnt mit Bereich und
    // Einheiten von eben (Wert wieder 1)
    let kreuz = kern::fenster::mit_welt(|w| {
        w.stapel.iter().rev().find_map(|&s| {
            let f = w.slots[s].as_ref()?.fenster.as_ref()?;
            let k = f.knoepfe.iter().find(|k| k.system && k.id == 1)?;
            f.titel.starts_with("Umrechner").then(|| (f.x + k.x + k.w / 2, f.y + k.y + k.h / 2))
        })
    })
    .expect("Kreuz des Umrechners");
    tippen_bildschirm(&mut g, &mut t, kreuz);
    let ini = wurzel.join("settings/esp32os.ini");
    let soll = format!("converter={}", modell.als_text());
    let t0 = Instant::now();
    while !std::fs::read_to_string(&ini).unwrap_or_default().contains(&soll) {
        assert!(t0.elapsed() < Duration::from_secs(10), "{soll} fehlt in der ini");
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(300));
    kern::starte_name("umrechner").unwrap();
    let neu = Umrechner::aus_text(&modell.als_text());
    assert_eq!((neu.bereich, neu.wahl), (modell.bereich, modell.wahl));
    bis(&neu.text());
    assert!(zuletzt().starts_with("7 1 "), "{}", zuletzt());
}
