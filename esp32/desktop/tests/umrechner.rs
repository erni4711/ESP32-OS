//! Umrechner per Touch (PC): Ziffern tippen, Bereich wechseln, Einheiten
//! antippen, Tauschen, Vorzeichen, Rücktaste und Löschen. Ein Modell mit
//! derselben Logik rechnet den erwarteten Stand nach jedem Tipp mit; am
//! Ende ein Bildschirmfoto (`tests/erwartet/umrechner.png`). Das Kreuz
//! speichert Bereich und Einheiten; der nächste Start beginnt damit.

use desktop::gesten::Gesten;
use desktop::umrechner::{K_BEREICH, K_EINHEIT, K_ERGEBNIS, K_NACH, K_TAUSCHEN, K_VON, K_WERT, TEMPERATUR, Umrechner, taste_id, zuletzt};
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

/// Langer Druck auf Knopf `id`, dann Eintrag `i` von `n` im Menü.
fn halten(g: &mut Gesten, t: &mut u64, id: u32, i: usize, n: usize) {
    let (x, y) = desktop::ui::knopf_holen("umrechner", id).unwrap_or_else(|| panic!("Knopf {id}"));
    for d in (0..=900).step_by(50) {
        g.schritt(*t + d, [Some((x, y)), None]);
        std::thread::sleep(Duration::from_millis(5));
    }
    *t += 950;
    g.schritt(*t, [None, None]);
    *t += 600;
    std::thread::sleep(Duration::from_millis(400));
    let namen = [kern::sprache::t("Copy", "Kopieren"), kern::sprache::t("Paste", "Einfügen")];
    tippen_bildschirm(g, t, kolibri::dialog::kontextmenue_mitte(x, y, &namen[..n], i));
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
    /// Seite des Ergebnisses?, Einheit im Menü
    Einheit(bool, usize),
    Tauschen,
}

#[test]
fn umrechner_per_finger() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_umrechner_test_{}", std::process::id()));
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
        Bereich(TEMPERATUR), Tauschen, Taste('n'), Einheit(true, 2),
        // Daten: 1,5 GB in MiB und weiter
        Bereich(6), Taste('C'), Taste('1'), Taste(','), Taste('5'), Einheit(false, 5), Einheit(false, 0), Einheit(true, 6),
        // Länge: Rücktaste, Komma, Zeit
        Bereich(0), Taste('<'), Taste('<'), Taste('9'), Einheit(false, 7), Bereich(7), Taste('8'), Taste('0'), Taste('0'), Taste('0'), Taste('0'),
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
            Einheit(nach, i) => {
                modell.einheit_waehlen(nach, i);
                let id = if nach { K_NACH } else { K_VON };
                tippen(&mut g, &mut t, id);
                let t0 = Instant::now();
                while desktop::ui::knopf_holen("umrechner", K_EINHEIT + i as u32).is_none() {
                    assert!(t0.elapsed() < Duration::from_secs(5), "Einheiten zur Wahl");
                    std::thread::sleep(Duration::from_millis(10));
                }
                tippen(&mut g, &mut t, K_EINHEIT + i as u32);
                bis(&modell.text());
                continue;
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

    // Langer Druck auf den Wert: Einfügen nimmt Punkt und Komma, Kopieren
    // schreibt wie die Anzeige
    kern::sys::ablage_text_setzen("1234.5 kg");
    halten(&mut g, &mut t, K_WERT, 1, 2);
    modell.einfuegen("1234.5");
    bis(&modell.text());
    assert!(zuletzt().contains(" 1234,5 "), "{}", zuletzt());
    halten(&mut g, &mut t, K_ERGEBNIS, 0, 1);
    let t0 = Instant::now();
    while kern::sys::ablage_text() != Some(modell.ergebnis()) {
        assert!(t0.elapsed() < Duration::from_secs(5), "Ergebnis kopiert: {:?}", kern::sys::ablage_text());
        std::thread::sleep(Duration::from_millis(20));
    }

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
