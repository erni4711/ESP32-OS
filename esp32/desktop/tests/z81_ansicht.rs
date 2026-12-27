//! Z81: Ansichten der Oberfläche in allen Stilen als Bilder (Ordner aus
//! `Z81_BILDER`, sonst nur Lauf ohne Bilder) – kein Vergleich, zum Ansehen.

use core::sync::atomic::Ordering::Relaxed;
use desktop::{einstellungen, konfig, symbole};
use kern::{KernAlloc, sys};
use std::path::Path;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn warten(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(8), "Zeitüberschreitung: {was}; Fenster: {:?}", sys::fenster_liste().iter().map(|f| f.titel.clone()).collect::<Vec<_>>());
        warten(10);
    }
}

fn foto(name: &str) {
    warten(350);
    // was wurde seit dem letzten Bild vergrössert statt scharf gezeichnet?
    let s = kern::grafik::unscharf_seither();
    if !s.is_empty() {
        println!("vergrössert: {name}: {}", s.join(", "));
    }
    let Ok(ordner) = std::env::var("Z81_BILDER") else { return };
    let (w, h, px) = sys::foto();
    desktop::bild_schreiben(&Path::new(&ordner).join(format!("{name}.png")), &spatz::image::encode_png(w, h, &px));
}

fn da(name: &str) -> bool {
    let pids: Vec<u32> = kern::liste().iter().filter(|p| p.name == name && !p.endet).map(|p| p.pid).collect();
    sys::fenster_liste().iter().any(|f| pids.contains(&f.pid))
}

fn zu(name: &str) {
    for p in kern::liste().iter().filter(|p| p.name == name).map(|p| p.pid).collect::<Vec<_>>() {
        kern::zwangsbeenden(p, 2000);
    }
    bis(|| !da(name), name);
    warten(150);
}

/// Die Reiter stehen in allen Programmen an derselben Stelle: Ecke des ersten
/// Felds (Schiene 8 vom Rand, gleich unter dem Titel) und Höhe.
fn reiter_pruefen(name: &str) {
    let id = match name {
        "uhr" => desktop::uhr::K_REITER,
        "umrechner" => desktop::umrechner::K_BEREICH,
        "netzwerk" | "wlananalyse" | "rss" | "meshtastic" => desktop::netzwerk::K_REITER,
        _ => return,
    };
    if kern::thema::oldschool() {
        return;
    }
    let pid = kern::liste().iter().find(|p| p.name == name && !p.endet).map(|p| p.pid).unwrap();
    let ort = kern::fenster::mit_welt(|w| {
        let f = w.slots.iter().flatten().filter(|s| s.pid == pid).find_map(|s| s.fenster.as_ref())?;
        f.knoepfe.iter().filter(|k| k.id & 0xFF_FFFF == id).map(|k| (f.x + k.x, f.y + k.y, k.h)).min()
    });
    let fx = if name == "uhr" { desktop::uhr::FX } else { 10 };
    assert_eq!(ort, Some((fx + 5 + 8 + 3, 4 + 48, 44)), "Reiter von {name}");
}

fn zeigen(name: &str, arg: &str, bild: &str) {
    let r = kern::datei::starten(&format!("/sys/{name}"), arg);
    assert!(r > 0, "{name}: {r}");
    bis(|| da(name), name);
    warten(300);
    foto(bild);
    reiter_pruefen(name);
}

#[test]
fn ansichten() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_z81_ansicht_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::create_dir_all(wurzel.join("Notizen")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nlanguage=de\nwidgets=15\nwetter_ort=Zürich\nwetter_lat=47.37\nwetter_lon=8.54\n").unwrap();
    std::fs::write(wurzel.join("Notizen/Einkauf.txt"), "Milch\nBrot\nÄpfel\n").unwrap();
    std::fs::write(wurzel.join("Notizen/Ideen.txt"), "Glas").unwrap();
    let bilder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/bilder");
    kern::init(&kern::PC, desktop::PROGRAMME);
    // H4: im Massstab eines Displays (Viertel: 5 = Guition, 8 = Waveshare)
    let mass = match std::env::var("Z81_MASS").as_deref() {
        Ok("5") => kern::mass::Mass::FUENF_VIERTEL,
        Ok("8") => kern::mass::Mass::ZWEI,
        _ => kern::mass::Mass::EINS,
    };
    kern::mass::display_setzen(mass);
    kern::fenster::bildschirm(640, if mass == kern::mass::Mass::FUENF_VIERTEL { 384 } else { 360 });
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    kern::datei::einhaengen("/sd0/1", &bilder);
    kern::datei::speicher_info_setzen(|_| Some((30_000 << 20, 14_800 << 20)));
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    konfig::AKKU.store(76, Relaxed);
    kern::zeit::unix_setzen(kern::zeit::tage_aus_datum(2026, 12, 22) * 86_400 + 13 * 3600 + 35 * 60);
    desktop::widgets::wetter_setzen_test(5.0, 61);
    kern::starte_name("@start").unwrap();
    bis(|| kern::glas::desktop().is_some(), "Hintergrund");
    warten(1500);
    let _ = konfig::wecker_setzen(6 * 60 + 45, true);
    warten(1200);
    println!("Programme: {:?}", kern::liste().iter().map(|p| (p.name, p.heap_belegt / 1024, p.heap_spitze / 1024)).collect::<Vec<_>>());
    println!("Fenster: {:?}", sys::fenster_liste().iter().map(|f| (f.titel.clone(), f.ebene, f.minimiert)).collect::<Vec<_>>());
    println!("Abstürze: {:?}", kern::neue_abstuerze());
    for (stil, dunkel, art, kurz) in [(0u8, false, 0u8, "a_glas_hell"), (0, true, 0, "b_glas_dunkel"), (0, false, 1, "c_neu"), (1, false, 2, "d_schlicht"), (2, false, 0, "e_old_hell"), (2, true, 3, "f_old_dunkel"), (0, false, 4, "g_klar_hell"), (0, true, 4, "h_klar_dunkel"), (2, false, 4, "i_klar_old")] {
        if std::env::var("Z81_NUR").is_ok_and(|n| !kurz.starts_with(&n)) {
            continue;
        }
        let _ = konfig::stil_setzen(stil);
        let _ = konfig::design_setzen(if dunkel { konfig::Design::Dunkel } else { konfig::Design::Hell });
        let _ = konfig::symbole_setzen(art);
        bis(|| kern::dunkel::AN.load(Relaxed) == dunkel, "Design");
        warten(900);
        assert_eq!(symbole::ART.load(Relaxed), art);
        let b = |n: &str| format!("{kurz}_{n}");
        foto(&b("01_desktop"));
        desktop::shell::starten("@menu");
        bis(|| da("@menu"), "Menü");
        warten(400);
        foto(&b("02_menue"));
        zu("@menu");
        zeigen("@menu", "mehr", &b("03_mehr"));
        zu("@menu");
        zeigen("@schnell", "", &b("04_schnell"));
        zu("@schnell");
        for (i, s) in ["", "style", "display", "power", "time", "storage", "wifi", "language"].iter().enumerate() {
            assert!(einstellungen::oeffnen(s) > 0);
            bis(|| da("einstellungen"), "Einstellungen");
            warten(450);
            foto(&b(&format!("05_einst_{i}{s}")));
        }
        zu("einstellungen");
        zeigen("dateimanager", "/sd0/1", &b("06_dateien"));
        zu("dateimanager");
        zeigen("rechner", "", &b("07_rechner"));
        zeigen("uhr", "", &b("08_uhr"));
        zu("rechner");
        zu("uhr");
        zeigen("kalender", "", &b("09_kalender"));
        zu("kalender");
        zeigen("notizen", "/rd/1/Notizen/Einkauf.txt", &b("10_notizen"));
        zu("notizen");
        zeigen("taskmanager", "", &b("11_tasks"));
        zu("taskmanager");
        zeigen("info", "", &b("12_info"));
        zu("info");
        zeigen("@meldung", "Titel der Meldung\nDas ist eine Meldung mit einem längeren Text, der über zwei Zeilen geht.", &b("13_meldung"));
        zu("@meldung");
        zeigen("@suche", "", &b("14_suche"));
        zu("@suche");
        warten(300);
        zeigen("ersteinrichtung", "", &b("15_einrichtung"));
        zu("ersteinrichtung");
        zeigen("@sperre", "", &b("16_sperre"));
        zu("@sperre");
        desktop::sperre::GESPERRT.store(false, Relaxed);
        zeigen("musik", "", &b("17_musik"));
        zu("musik");
        zeigen("umrechner", "", &b("18_umrechner"));
        zu("umrechner");
        zeigen("schach", "", &b("19_schach"));
        zu("schach");
        zeigen("radio", "", &b("20_radio"));
        zu("radio");
        let uebrige = [
            "bildbetrachter", "wetter", "pdfbetrachter", "malen", "zahlenschieber", "minenfeld", "sudoku", "vier", "schlange", "paare", "solitaer", "wlananalyse", "netzwerk", "wol", "rss",
            "dateiserver", "meshtastic", "fern", "appstore",
        ];
        for (i, n) in uebrige.iter().enumerate() {
            zeigen(n, "", &b(&format!("{}_{n}", 21 + i)));
            zu(n);
        }
        warten(200);
    }
}
