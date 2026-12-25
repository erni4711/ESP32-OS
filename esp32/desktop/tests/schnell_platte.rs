//! Z117-Nachweis (PC): Schnelleinstellungen auf einer Glasplatte über den
//! Widgets, per Finger bedient – Design umschalten, beide Regler ziehen,
//! daneben tippen schliesst.

use core::sync::atomic::Ordering::Relaxed;
use desktop::{konfig, notify, schnell};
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
        assert!(t.elapsed() < Duration::from_secs(10), "Zeitüberschreitung: {was}");
        warten(10);
    }
}

fn offen() -> bool {
    sys::fenster_liste().iter().any(|f| f.titel == "@schnell")
}

fn foto(name: &str) {
    warten(500);
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join(format!("{name}.png")), &spatz::image::encode_png(w, h, &px));
}

fn tippen((x, y): (i32, i32)) {
    sys::eingabe::maus(x, y, 1);
    warten(60);
    sys::eingabe::maus(x, y, 0);
    warten(200);
}

fn ziehen((x, y): (i32, i32), um: i32) {
    for i in 0..=10 {
        sys::eingabe::maus(x, y + um * i / 10, 1);
        warten(20);
    }
    sys::eingabe::maus(x, y + um, 0);
    warten(200);
}

#[test]
fn platte_kacheln_regler() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_schnell_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    desktop::konfig::laden();
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    konfig::AKKU.store(76, Relaxed);
    desktop::widgets::wetter_setzen_test(5.0, 61);
    let _ = konfig::widgets_setzen(15);
    kern::starte_name("@icon").unwrap();
    kern::starte_name("@taskbar").unwrap();
    bis(|| kern::glas::desktop().is_some(), "Hintergrund");
    warten(900);

    kern::starte_name("@schnell").unwrap();
    bis(offen, "offen");
    foto("z117_schnell_hell");
    // Design per Kachel
    tippen(schnell::mitte("design").unwrap());
    bis(|| kern::dunkel::AN.load(Relaxed), "dunkel");
    warten(900);
    foto("z117_schnell_dunkel");
    // rund um die Platte steht der neue Hintergrund, nicht mehr der helle
    let ecke = || {
        let (w, _, px) = sys::foto();
        px[122 * w + 390]
    };
    let mit = ecke();
    kern::starte_name("@schnell").unwrap();
    bis(|| !offen(), "zweiter Aufruf schliesst");
    warten(300);
    let ohne = ecke();
    let kanal = |c: u32, s: u32| (c >> s & 0xFF) as i32;
    assert!([0, 8, 16].iter().all(|&s| (kanal(mit, s) - kanal(ohne, s)).abs() < 40), "Ecke {mit:06X} statt {ohne:06X}");
    kern::starte_name("@schnell").unwrap();
    bis(offen, "wieder offen");
    warten(400);
    tippen(schnell::mitte("design").unwrap());
    bis(|| !kern::dunkel::AN.load(Relaxed), "hell");
    warten(600);
    assert!(offen(), "bleibt offen");

    // Regler: nach oben ziehen macht lauter und heller, ganz hinunter leise
    let (ton, hell) = (schnell::mitte("ton").unwrap(), schnell::mitte("hell").unwrap());
    ziehen(ton, -90);
    assert_eq!(konfig::LAUTSTAERKE.load(Relaxed), 10, "voll");
    ziehen(ton, 90);
    assert_eq!(konfig::LAUTSTAERKE.load(Relaxed), 0, "stumm");
    ziehen(hell, 90);
    assert_eq!(konfig::HELLIGKEIT.load(Relaxed), 1, "nie ganz dunkel");
    ziehen(hell, -90);
    assert_eq!(konfig::HELLIGKEIT.load(Relaxed), 10);

    // daneben: zu, und das Symbol darunter (Kalender) startet nicht
    tippen((200, 200));
    bis(|| !offen(), "zu");
    warten(500);
    assert!(!kern::liste().iter().any(|p| p.name == "kalender"), "der Tipp ging durch");

    // mit Mitteilungen steht links eine zweite Platte
    for (i, t) in ["Zahnarzt\\nUm 15:30", "WLAN\\nVerbunden", "Drawing saved\\nZeichnung_1.png"].iter().enumerate() {
        kern::datei::starten("/sys/@notify", &format!("\"{t}\" -tI"));
        bis(|| notify::verlauf().len() > i, "Mitteilung");
    }
    bis(|| !kern::liste().iter().any(|p| p.name == "@notify" && !p.endet), "Hinweise weg");
    kern::starte_name("@schnell").unwrap();
    bis(offen, "offen mit Liste");
    foto("z117_schnell_liste");
    let _ = std::fs::remove_dir_all(&wurzel);
}
