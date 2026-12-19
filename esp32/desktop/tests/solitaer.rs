//! Solitär per Touch (PC): Karte ziehen und zurücknehmen, eine Karte
//! wählen (gelber Rahmen im Bildschirmfoto) und auf eine andere Spalte
//! legen, ein Ass zweimal antippen (geht selbst auf den Zielstapel), den
//! Stapel durchziehen und die Ablage umdrehen, Neues Spiel.
//! Die Saat ist fest; welche Züge gehen, rechnet der Test mit derselben
//! Spiellogik aus.

use desktop::gesten::Gesten;
use desktop::solitaer::{FX, FY, Ort, SAAT, Spiel, Wahl, ablage_mitte, farbe, neu_mitte, spalte_karte, stapel_mitte, wert, zurueck_mitte, zuletzt};
use kern::{KernAlloc, sys};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(10), "Zeitüberschreitung: {was}; zuletzt {:?}", zuletzt());
        std::thread::sleep(Duration::from_millis(10));
    }
}

const AX: i32 = FX + 5;
const AY: i32 = FY + 48;

fn tippen(g: &mut Gesten, t: &mut u64, (x, y): (i32, i32)) {
    for d in [0, 50] {
        g.schritt(*t + d, [Some((AX + x, AY + y)), None]);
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

fn zahl(wort: &str) -> u32 {
    zuletzt().split(", ").find_map(|t| t.strip_prefix(wort)).and_then(|n| n.trim().parse().ok()).unwrap_or(u32::MAX)
}

fn abgelegt() -> u32 {
    zuletzt().split(", ").find_map(|t| t.strip_prefix("Zi ")).map_or(u32::MAX, |z| z.split('/').filter_map(|n| n.parse::<u32>().ok()).sum())
}

/// Eine Saat mit einem Zug von Spalte zu Spalte (Quelle mit verdeckter
/// Karte darunter) und einem Ass oben auf einer dritten Spalte.
fn saat_suchen() -> (u32, usize, usize, usize) {
    for saat in 1..20_000u32 {
        let s = Spiel::neu(saat);
        let oben = |c: usize| s.st.spalten[c][c].0;
        let Some(ass) = (0..7).find(|&c| wert(oben(c)) == 1) else {
            continue;
        };
        for von in 1..7 {
            for nach in 0..7 {
                if von == nach || von == ass || nach == ass {
                    continue;
                }
                let mut probe = Spiel::neu(saat);
                if probe.bewegen(Wahl::Spalte(von, von), Ort::Spalte(nach, None)) {
                    return (saat, von, nach, ass);
                }
            }
        }
    }
    panic!("keine passende Saat");
}

#[test]
fn solitaer_per_finger() {
    let (saat, von, nach, ass) = saat_suchen();
    let s = Spiel::neu(saat);
    let wurzel = std::env::temp_dir().join("esp32os_solitaer_test");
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
    SAAT.store(saat, Ordering::Relaxed);
    kern::starte_name("solitaer").unwrap();
    bis(|| zuletzt().contains("Bereit"), "Spiel offen");
    let mut g = Gesten::default();
    let mut t = 1000u64;

    // ziehen und zurücknehmen
    tippen(&mut g, &mut t, stapel_mitte());
    bis(|| zahl("St ") == 23 && zahl("Ab ") == 1 && zahl("Zuege ") == 1, "eine Karte gezogen");
    tippen(&mut g, &mut t, zurueck_mitte());
    bis(|| zahl("St ") == 24 && zahl("Ab ") == 0 && zahl("Zuege ") == 0, "zurückgenommen");

    // oberste Karte von Spalte `von` wählen: gelber Rahmen
    tippen(&mut g, &mut t, spalte_karte(&s, von, von));
    bis(|| zuletzt().contains(&format!("Wahl S{von}.{von}")), "Karte gewählt");
    std::thread::sleep(Duration::from_millis(100));
    let (w, _, px) = sys::foto();
    let ys = s.spalte_ys(von);
    // oberer Streifen der verdeckten Karte darunter: Rückseite (blau)
    let (vx, vy) = ((AX + 6 + von as i32 * 54 + 48 - 6) as usize, (AY + ys[von - 1] + 3) as usize);
    let blau = |p: u32| p & 255 > 0x90 && p >> 16 & 255 < 0x70;
    assert!(blau(px[vy * w + vx]), "verdeckt bei ({vx}, {vy}): {:06x}", px[vy * w + vx]);
    let (rx, ry) = ((AX + 6 + von as i32 * 54 - 1) as usize, (AY + ys[von] + 20) as usize);
    let p = px[ry * w + rx];
    assert!(p >> 16 & 255 > 0xD0 && p >> 8 & 255 > 0x90 && p & 255 < 0x50, "gelber Rahmen bei ({rx}, {ry}): {p:06x}");
    // auf die Spalte `nach` legen; darunter wird die verdeckte Karte offen
    tippen(&mut g, &mut t, spalte_karte(&s, nach, nach));
    bis(|| zahl("Zuege ") == 1 && zuletzt().contains("Wahl -"), "Karte gelegt");
    std::thread::sleep(Duration::from_millis(100));
    let (w, _, px) = sys::foto();
    assert_eq!(px[vy * w + vx] & 0xFF_FFFF, 0xFF_FFFF, "aufgedeckt (weiss) bei ({vx}, {vy})");

    // Ass zweimal antippen → Zielstapel seiner Farbe
    let k = s.st.spalten[ass][ass].0;
    tippen(&mut g, &mut t, spalte_karte(&s, ass, ass));
    tippen(&mut g, &mut t, spalte_karte(&s, ass, ass));
    bis(|| abgelegt() == 1 && zahl("Zuege ") == 2, "Ass auf dem Zielstapel");
    let ziele: Vec<String> = zuletzt().split(", ").find_map(|t| t.strip_prefix("Zi ")).unwrap().split('/').map(String::from).collect();
    assert_eq!(ziele[farbe(k)], "1", "Farbe {} – {}", farbe(k), zuletzt());

    // Tipp auf die leere Ablage hebt eine Wahl auf (dort ist kein Zug möglich)
    tippen(&mut g, &mut t, spalte_karte(&s, nach, nach));
    bis(|| zuletzt().contains(&format!("Wahl S{nach}.")), "Karte in Spalte {nach} gewählt");
    assert_eq!(zahl("Ab "), 0);
    tippen(&mut g, &mut t, ablage_mitte());
    bis(|| zuletzt().contains("Wahl -"), "Wahl aufgehoben");
    assert_eq!(zahl("Zuege "), 2, "kein Zug");

    // ganzen Stapel durchziehen, dann die Ablage umdrehen
    for n in 1..=24 {
        tippen(&mut g, &mut t, stapel_mitte());
        bis(|| zahl("St ") == 24 - n, "gezogen");
    }
    assert_eq!(zahl("Ab "), 24);
    tippen(&mut g, &mut t, stapel_mitte());
    bis(|| zahl("St ") == 24 && zahl("Ab ") == 0, "Ablage umgedreht");
    for n in 1..=3 {
        tippen(&mut g, &mut t, stapel_mitte());
        bis(|| zahl("Ab ") == n, "gezogen");
    }
    tippen(&mut g, &mut t, ablage_mitte());
    bis(|| zuletzt().contains("Wahl A"), "Ablage gewählt");
    std::thread::sleep(Duration::from_millis(200));
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join("solitaer.png"), &spatz::image::encode_png(w, h, &px));

    // Neues Spiel
    tippen(&mut g, &mut t, neu_mitte());
    bis(|| zuletzt().contains("Bereit") && zahl("Zuege ") == 0 && zahl("St ") == 24, "neues Spiel");
    eprintln!("Solitär: Saat {saat}, {von}→{nach}, Ass in {ass}: {}", zuletzt());
}
