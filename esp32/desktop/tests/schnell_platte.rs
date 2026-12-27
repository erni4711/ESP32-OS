//! Z117-Nachweis (PC): Schnelleinstellungen auf einer Glasplatte über den
//! Widgets, per Finger bedient – Design umschalten, beide Regler ziehen,
//! daneben tippen schliesst.

mod massstab;

use core::sync::atomic::Ordering::Relaxed;
use desktop::{konfig, notify, schnell};
use kern::{KernAlloc, sys};
use massstab::Foto;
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
    Foto::jetzt().ablegen(name);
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
    massstab::setzen();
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
    let ecke = || Foto::jetzt().bei(390, 122);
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
    // „Automatisch“ bleibt eingestellt, der Tipp gilt bis zum nächsten Wechsel
    let mittag = kern::zeit::utc_aus_lokal(kern::zeit::tage_aus_datum(2026, 12, 21) * 86_400 + 12 * 3600);
    kern::zeit::unix_setzen(mittag);
    let _ = konfig::design_setzen(konfig::Design::Auto);
    assert!(!konfig::dunkel_soll());
    tippen(schnell::mitte("design").unwrap());
    bis(|| kern::dunkel::AN.load(Relaxed), "von Hand dunkel");
    assert!(konfig::design() == konfig::Design::Auto && konfig::dunkel_soll());
    kern::zeit::unix_setzen(mittag + 20 * 3600);
    assert!(!konfig::dunkel_soll(), "am Morgen wieder nach der Uhr");
    let _ = konfig::design_setzen(konfig::Design::Hell);
    bis(|| !kern::dunkel::AN.load(Relaxed), "hell");
    warten(600);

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

    // Aus dem offenen Startmenü geöffnet: Am Rand der Platte bleibt vom Menü
    // nichts stehen (TEST_MASS=5: zwei Bilder passen nicht in den Heap)
    let rand = || Foto::jetzt().teil((30, 121, 600, 2));
    let soll = rand();
    kern::starte_name("@schnell").unwrap();
    bis(|| !offen(), "zu");
    kern::starte_name("@menu").unwrap();
    bis(|| kern::liste().iter().any(|p| p.name == "@menu"), "Startmenü");
    warten(900);
    tippen((555, 336));
    bis(offen, "über die Leiste offen");
    warten(900);
    assert!(kern::liste().iter().all(|p| p.name != "@menu"), "Startmenü zu");
    let ist = rand();
    let falsch = soll.iter().zip(&ist).filter(|(a, b)| [0, 8, 16].iter().any(|&s| (kanal(**a, s) - kanal(**b, s)).abs() > 12)).count();
    assert_eq!(falsch, 0, "Reste des Startmenüs am Rand");
    let _ = std::fs::remove_dir_all(&wurzel);
}
