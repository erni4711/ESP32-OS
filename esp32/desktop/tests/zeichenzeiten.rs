//! Messung am PC: Was kostet das Zeichnen der Programme, Zeile für Zeile im
//! Quelltext? Wie am Board mit `!zeiten`, dort aber mit Warten auf Anzeige und
//! Speicher. Jedes Programm zeichnet sich `ZEITEN_RUNDEN`-mal ganz neu.
//!
//! `ZEITEN_KALT=1` räumt vor jeder Runde das gemerkte Glas weg: So sieht ein
//! Programm beim Öffnen aus, wenn der Speicher knapp war.
//!
//! `ZEITEN_TIPP=einstellungen:203,204,202` tippt stattdessen reihum auf diese
//! Knöpfe (mit Übergängen) und misst vom Loslassen bis zum fertigen Fenster;
//! mehrere Programme mit Leerzeichen getrennt, Parameter nach `/`
//! (`einstellungen/style:203,204`).
//!
//! `ZEITEN_BILD=<Ordner>` legt dazu ab, was der Bildschirm danach zeigt
//! (RGB565, ohne Kopf): So lassen sich zwei Stände Punkt für Punkt
//! vergleichen, auch in anderem Aussehen (`ZEITEN_STIL=0`, `ZEITEN_DUNKEL=1`).
//!
//! cargo test --profile sim --test zeichenzeiten -- --ignored --nocapture

use core::sync::atomic::Ordering::Relaxed;
use kern::{KernAlloc, sys};
use std::path::Path;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn warten(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

/// Hat sich das Programm seit dem letzten Mal ganz gezeichnet? Liefert seine
/// Zeiten.
fn bis_fertig(name: &str) -> Option<Vec<String>> {
    let (t, mut da) = (Instant::now(), Vec::new());
    while t.elapsed() < Duration::from_secs(8) {
        da.extend(kern::fenster::zeiten_nehmen().into_iter().filter(|z| z.starts_with(&format!("{name} "))));
        if !da.is_empty() {
            return Some(da);
        }
        // (nicht schlafen: unter Windows dauert das eine halbe Millisekunde)
        std::thread::yield_now();
    }
    None
}

/// Ein Bild zusammensetzen lassen, bis nichts mehr in Bewegung ist.
fn ausklingen(p: &mut kern::grafik::Puffer) {
    let mut ruhig = 0;
    while ruhig < 12 {
        ruhig = if sys::komponieren(p, false) { 0 } else { ruhig + 1 };
        warten(3);
    }
}

/// `ZEITEN_TIPP`: ein Programm, seine Knöpfe reihum.
fn tippen(eintrag: &str, runden: u32) {
    let (wer, knoepfe) = eintrag.split_once(':').expect("programm:knopf,knopf");
    let (name, parameter) = wer.split_once('/').unwrap_or((wer, ""));
    let ids: Vec<u32> = knoepfe.split(',').map(|k| k.parse().expect("Kennung")).collect();
    let _ = kern::fenster::zeiten_nehmen();
    assert!(kern::datei::starten(&format!("/sys/{name}"), parameter) > 0, "{name}");
    bis_fertig(name).unwrap_or_else(|| panic!("{name} wird nicht fertig"));
    let mut p = kern::grafik::Puffer::neu(1, 1, 0);
    warten(500);
    ausklingen(&mut p);
    let mut je = vec![(Vec::new(), Vec::new()); ids.len()];
    for _ in 0..runden {
        for (i, &id) in ids.iter().enumerate() {
            let (x, y) = desktop::ui::knopf_mitte(name, id).unwrap_or_else(|| panic!("{name}: Knopf {id}"));
            let _ = (sys::profil_nehmen(), kern::fenster::zeiten_nehmen(), sys::gemalte_punkte_nehmen());
            // (der Finger liegt so lange auf wie bei einem gewöhnlichen Tipp)
            sys::eingabe::leuchten(Some((x, y)));
            warten(100);
            sys::eingabe::leuchten(None);
            let t = Instant::now();
            sys::eingabe::maus(x, y, 1);
            sys::eingabe::maus(x, y, 0);
            bis_fertig(name);
            je[i].0.push(t.elapsed().as_micros() as u32);
            je[i].1 = kern::sys::profil_us();
            ausklingen(&mut p);
        }
    }
    println!("== {eintrag}");
    for (id, (mut z, profil)) in ids.iter().zip(je) {
        z.sort_unstable();
        println!("Knopf {id}: Median {} µs, Zehntel {} µs, schnellster {} µs", z[z.len() / 2], z[z.len() / 10], z[0]);
        for (ort, n, malt, innen, davor) in profil.iter().take(12) {
            println!("   {ort} {n}x, malt {malt} µs, davon Zeichnen {innen}, davor {davor} µs");
        }
    }
    if let Some(pid) = kern::liste().iter().find(|p| p.name == name && !p.endet).map(|p| p.pid) {
        kern::zwangsbeenden(pid, 2000);
        ausklingen(&mut p);
    }
}

fn zahl(name: &str, sonst: u32) -> u32 {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(sonst)
}

#[test]
#[ignore = "Messung, kein Test"]
fn zeichenzeiten() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_zeiten_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::create_dir_all(wurzel.join("Notizen")).unwrap();
    let (stil, dunkel) = (std::env::var("ZEITEN_STIL").unwrap_or("glass".into()), zahl("ZEITEN_DUNKEL", 0));
    std::fs::write(wurzel.join("settings/esp32os.ini"), format!("[system]\nsetup=1\nlanguage=de\nwidgets=15\nstyle={stil}\ndark={dunkel}\n")).unwrap();
    std::fs::write(wurzel.join("Notizen/Einkauf.txt"), "Milch\nBrot\nÄpfel\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    let mass = if zahl("ZEITEN_MASS", 8) == 5 { kern::mass::Mass::FUENF_VIERTEL } else { kern::mass::Mass::ZWEI };
    kern::mass::display_setzen(mass);
    kern::fenster::bildschirm(640, if mass == kern::mass::Mass::ZWEI { 360 } else { 384 });
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    kern::datei::einhaengen("/sd0/1", &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/bilder"));
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::fenster::MESSEN.store(true, Relaxed);
    let bilder = std::env::var("ZEITEN_BILD").ok();
    if bilder.is_some() {
        // jedes Mal dasselbe Spiel
        [&desktop::paare::SAAT, &desktop::minenfeld::SAAT, &desktop::solitaer::SAAT, &desktop::sudoku::SAAT, &desktop::schlange::SAAT].into_iter().for_each(|s| s.store(7, Relaxed));
    }
    kern::starte_name("@start").unwrap();
    warten(2500);
    let runden = zahl("ZEITEN_RUNDEN", 40).max(1);
    let kalt = zahl("ZEITEN_KALT", 0) != 0;
    if let Ok(tipps) = std::env::var("ZEITEN_TIPP") {
        kern::fenster::BEWEGUNG.store(true, Relaxed);
        tipps.split_whitespace().for_each(|e| tippen(e, runden));
        let _ = std::fs::remove_dir_all(&wurzel);
        return;
    }
    let alle = "@taskbar @icon @menu @schnell einstellungen dateimanager notizen rechner uhr kalender wetter musik radio rss malen umrechner appstore info taskmanager netzwerk wlananalyse wol schach minenfeld sudoku vier schlange paare solitaer zahlenschieber passwordgen dateiserver fern meshtastic";
    let nur = std::env::var("ZEITEN_NUR").unwrap_or_else(|_| alle.into());
    for name in nur.split_whitespace() {
        let laeuft = name == "@taskbar" || name == "@icon";
        let _ = (sys::profil_nehmen(), kern::fenster::zeiten_nehmen());
        if kalt {
            kern::glas::gemerktes_weg();
        }
        if !laeuft && kern::datei::starten(&format!("/sys/{name}"), "") <= 0 {
            println!("{name}: startet nicht");
            continue;
        }
        if laeuft {
            println!("== {name}");
        } else if let Some(start) = bis_fertig(name) {
            println!("== {name} {}", start.join(" | "));
        } else {
            println!("== {name}: wird nicht fertig");
            continue;
        }
        warten(400);
        let Some(pid) = kern::liste().iter().find(|p| p.name == name && !p.endet).map(|p| p.pid) else { continue };
        let _ = (sys::profil_nehmen(), sys::gemalte_punkte_nehmen());
        let mut zeiten = Vec::new();
        for _ in 0..runden {
            if kalt {
                kern::glas::gemerktes_weg();
            }
            let _ = kern::fenster::zeiten_nehmen();
            let t = Instant::now();
            kern::fenster::neu_zeichnen(pid);
            bis_fertig(name);
            zeiten.push(t.elapsed().as_micros() as u32);
        }
        zeiten.sort_unstable();
        // (das schnellste Zehntel: was daneben auf dem PC läuft, stört nicht)
        println!("ganz: Median {} µs, Zehntel {} µs, {} Punkte je Runde", zeiten[zeiten.len() / 2], zeiten[zeiten.len() / 10], sys::gemalte_punkte_nehmen() / runden);
        for (ort, n, malt, innen, davor) in sys::profil_us().iter().take(14) {
            println!("   {ort} {}x, malt {} µs, davon Zeichnen {}, davor {} µs", n / runden, malt / runden, innen / runden, davor / runden);
        }
        if let Some(ordner) = &bilder {
            let mut p = kern::grafik::Puffer::neu(1, 1, 0);
            ausklingen(&mut p);
            sys::komponieren(&mut p, true);
            std::fs::write(Path::new(ordner).join(format!("{name}.565")), p.px.iter().flat_map(|p| p.to_le_bytes()).collect::<Vec<u8>>()).unwrap();
        }
        if !laeuft {
            kern::zwangsbeenden(pid, 2000);
            warten(200);
        }
    }
    let _ = std::fs::remove_dir_all(&wurzel);
}
