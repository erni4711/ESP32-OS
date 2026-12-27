//! Solitär per Touch (PC): Karte ziehen und zurücknehmen, eine Karte
//! wählen (Rahmen in der Akzentfarbe im Bildschirmfoto) und auf eine andere Spalte
//! legen, ein Ass zweimal antippen (geht selbst auf den Zielstapel), den
//! Stapel durchziehen und die Ablage umdrehen, Neues Spiel.
//! Die Saat ist fest; welche Züge gehen, rechnet der Test mit derselben
//! Spiellogik aus.

use desktop::gesten::Gesten;
use desktop::solitaer::{FX, FY, KH, KW, K_NEU, K_ZURUECK, Ort, SAAT, Spiel, Wahl, ablage_mitte, farbe, spalte_karte, stapel_mitte, wert, zuletzt};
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

/// Mitte eines Knopfs im Arbeitsbereich.
fn knopf(id: u32) -> (i32, i32) {
    let (x, y) = desktop::ui::knopf_holen("solitaer", id).unwrap_or_else(|| panic!("Knopf {id}; zuletzt {:?}", zuletzt()));
    (x - AX, y - AY)
}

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
    let wurzel = std::env::temp_dir().join(format!("esp32os_solitaer_test_{}", std::process::id()));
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

    // „Zurück“ ist blass, solange es nichts zurückzunehmen gibt
    let dunkelstes = || {
        let ((x, y), (w, _, px)) = (knopf(K_ZURUECK), sys::foto());
        (0..40 * 40).map(|i| kern::dunkel::helligkeit(px[(AY + y - 20 + i / 40) as usize * w + (AX + x - 20 + i % 40) as usize])).min().unwrap()
    };
    let blass = dunkelstes();
    // ziehen und zurücknehmen
    tippen(&mut g, &mut t, stapel_mitte());
    bis(|| zahl("St ") == 23 && zahl("Ab ") == 1 && zahl("Zuege ") == 1, "eine Karte gezogen");
    bis(|| dunkelstes() < blass - 30, "„Zurück“ geht nach dem ersten Zug");
    // seine Schrift bleibt auf der runden Fläche (Radius 24)
    let ((x, y), (w, _, px)) = (knopf(K_ZURUECK), sys::foto());
    let daneben = (0..52 * 52).map(|i| (i % 52 - 26, i / 52 - 26)).filter(|&(dx, dy)| {
        let ecke = |d: i32| (d.abs() - 2).max(0).pow(2);
        ecke(dx) + ecke(dy) > 23 * 23 && kern::dunkel::helligkeit(px[(AY + y + dy) as usize * w + (AX + x + dx) as usize]) < 100
    });
    assert_eq!(daneben.count(), 0, "„Zurück“ ragt aus dem Knopf");
    tippen(&mut g, &mut t, knopf(K_ZURUECK));
    bis(|| zahl("St ") == 24 && zahl("Ab ") == 0 && zahl("Zuege ") == 0, "zurückgenommen");
    bis(|| dunkelstes() == blass, "„Zurück“ wieder ausgeschaltet");

    // oberste Karte von Spalte `von` wählen: Rahmen in der Akzentfarbe
    tippen(&mut g, &mut t, spalte_karte(&s, von, von));
    bis(|| zuletzt().contains(&format!("Wahl S{von}.{von}")), "Karte gewählt");
    std::thread::sleep(Duration::from_millis(100));
    let (w, _, px) = sys::foto();
    let ys = s.spalte_ys(von);
    let mx = spalte_karte(&s, von, von).0;
    // oberer Streifen der verdeckten Karte darunter: Rückseite (blau)
    let (vx, vy) = ((AX + mx) as usize, (AY + ys[von - 1] + 2) as usize);
    let blau = |p: u32| p & 255 > 0x90 && p >> 16 & 255 < 0x70;
    assert!(blau(px[vy * w + vx]), "verdeckt bei ({vx}, {vy}): {:06x}", px[vy * w + vx]);
    // Rahmen links und unter der gewählten Karte, bei den anderen nicht
    let bei = |x: i32, y: i32| px[(AY + y) as usize * w + (AX + x) as usize];
    let rahmen = |c: usize| blau(bei(spalte_karte(&s, c, c).0 - KW / 2 - 1, s.spalte_ys(c)[c] + 30)) && blau(bei(spalte_karte(&s, c, c).0, s.spalte_ys(c)[c] + KH + 1));
    assert_eq!((0..7).filter(|&c| rahmen(c)).collect::<Vec<_>>(), [von], "Rahmen nur um die gewählte Karte");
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
    tippen(&mut g, &mut t, knopf(K_NEU));
    bis(|| zuletzt().contains("Bereit") && zahl("Zuege ") == 0 && zahl("St ") == 24, "neues Spiel");
    eprintln!("Solitär: Saat {saat}, {von}→{nach}, Ass in {ass}: {}", zuletzt());

    // Z135: mit Animationen fliegt die Karte an ihren Platz: Zwischenbilder,
    // danach alles wie frisch gezeichnet
    for p in kern::liste().iter().filter(|p| p.name == "solitaer").map(|p| p.pid).collect::<Vec<_>>() {
        kern::zwangsbeenden(p, 2000);
    }
    SAAT.store(saat, Ordering::Relaxed);
    kern::starte_name("solitaer").unwrap();
    bis(|| zuletzt().contains("Bereit") && zahl("Zuege ") == 0 && zahl("St ") == 24, "Spiel offen");
    std::thread::sleep(Duration::from_millis(300));
    kern::fenster::BEWEGUNG.store(true, Ordering::Relaxed);
    let tisch = |px: &[u32]| -> Vec<u32> { (AY..AY + 253).flat_map(|y| (AX..AX + 538).map(move |x| (y * 640 + x) as usize)).map(|i| px[i]).collect() };
    let frisch = || {
        kern::fenster::BEWEGUNG.store(false, Ordering::Relaxed);
        kern::kern_abschnitt(|| kern::fenster::mit_welt(kern::fenster::Welt::alle_neu_zeichnen));
        std::thread::sleep(Duration::from_millis(300));
        let px = sys::foto().2;
        kern::fenster::BEWEGUNG.store(true, Ordering::Relaxed);
        px
    };
    let zuege: [(&str, Vec<(i32, i32)>); 5] = [
        ("ziehen", vec![stapel_mitte()]),
        ("Spalte zu Spalte", vec![spalte_karte(&s, von, von), spalte_karte(&s, nach, nach)]),
        ("Ass ablegen", vec![spalte_karte(&s, ass, ass), spalte_karte(&s, ass, ass)]),
        ("Ass zurück", vec![knopf(K_ZURUECK)]),
        ("zwei Karten zurück", vec![knopf(K_ZURUECK)]),
    ];
    let mut n = 0;
    for (was, tipps) in zuege {
        let vorher = zahl("Zuege ");
        for (i, &p) in tipps.iter().enumerate() {
            if i + 1 < tipps.len() {
                tippen(&mut g, &mut t, p);
            } else {
                // beim letzten Tipp zusehen
                for d in [0, 50] {
                    g.schritt(t + d, [Some((AX + p.0, AY + p.1)), None]);
                }
                g.schritt(t + 100, [None, None]);
                g.schritt(t + 200, [None, None]);
                t += 1000;
            }
        }
        let mut bilder: Vec<Vec<u32>> = Vec::new();
        // eine halbe Sekunde ab dem Zug (auf einem ausgelasteten PC kommt er
        // später)
        let (mut t0, mut gezogen) = (Instant::now(), false);
        while t0.elapsed() < Duration::from_millis(if gezogen { 500 } else { 10_000 }) {
            if !gezogen && zahl("Zuege ") != vorher {
                (t0, gezogen) = (Instant::now(), true);
            }
            let px = sys::foto().2;
            if bilder.last() != Some(&px) {
                bilder.push(px);
            }
            std::thread::sleep(Duration::from_millis(3));
        }
        assert_ne!(zahl("Zuege "), vorher, "{was}: {}", zuletzt());
        if std::env::var("BILDER").is_ok() {
            for px in &bilder {
                desktop::bild_schreiben(&Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("solitaer_{n:03}.png")), &spatz::image::encode_png(640, 360, px));
                n += 1;
            }
        }
        assert!(bilder.len() > 5, "{was}: {} Zwischenbilder", bilder.len());
        assert!(tisch(bilder.last().unwrap()) == tisch(&frisch()), "{was}: danach wie frisch gezeichnet");
    }
    kern::fenster::BEWEGUNG.store(false, Ordering::Relaxed);
}
