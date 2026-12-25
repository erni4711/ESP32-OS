//! Z115-Nachweis (PC): Wechselt das Aussehen, während ein grosses Fenster
//! offen ist, zeichnet der Schreibtisch dahinter erst nur sein Bild und die
//! Symbole nach dem Fenster davor. Danach steht er genauso da, als wäre kein
//! Fenster offen gewesen.

use desktop::konfig::{self, Design};
use kern::{KernAlloc, sys};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(20), "Zeitüberschreitung: {was}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Bild des Schreibtischs ohne Taskleiste (Uhr), sobald es ruhig steht.
fn bild() -> Vec<u32> {
    std::thread::sleep(Duration::from_millis(1500));
    let (w, h, px) = sys::foto();
    px[..(w * (h - 48)) as usize].iter().map(|&p| p & 0xFF_FFFF).collect()
}

fn hell(px: &[u32]) -> u32 {
    (px.iter().map(|&p| u64::from((p >> 16 & 255) + (p >> 8 & 255) + (p & 255))).sum::<u64>() / px.len() as u64 / 3) as u32
}

#[test]
fn hinten_kommt_nach() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_vorne_{}", std::process::id()));
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    konfig::laden();
    konfig::stil_setzen(0);
    konfig::widgets_setzen(0);
    for p in ["@icon", "@taskbar"] {
        kern::starte_name(p).unwrap();
    }
    bis(|| kern::glas::desktop().is_some(), "Schreibtisch");
    let vorher = bild();

    // ohne Fenster davor: dunkel und zurück
    konfig::design_setzen(Design::Dunkel);
    let dunkel = bild();
    assert!(hell(&dunkel) + 40 < hell(&vorher), "dunkel {} hell {}", hell(&dunkel), hell(&vorher));
    konfig::design_setzen(Design::Hell);
    assert!(bild() == vorher, "wieder hell");

    // mit Fenster davor: es deckt den Schreibtisch zu, danach dasselbe Bild
    assert!(kern::datei::starten("/sys/einstellungen", "style") > 0);
    let offen = || sys::fenster_liste().iter().any(|f| f.titel == "Settings");
    bis(offen, "Einstellungen");
    let davor_hell = bild();
    // solange der Vorhang steht, setzt die Anzeige nichts zusammen; danach
    // zeigen beide Puffer das neue Bild
    let mut schirm = sys::Schirm::default();
    while schirm.aktualisieren().expect("Bildpuffer").is_some() {}
    // (am PC sind die Übergänge sonst aus)
    kern::fenster::BEWEGUNG.store(true, std::sync::atomic::Ordering::Relaxed);
    konfig::design_setzen(Design::Dunkel);
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_millis(80) {
        assert!(schirm.aktualisieren().expect("Bildpuffer").is_none(), "hinter dem Vorhang");
    }
    // die Anzeige führt den Übergang weiter, bis er durch ist
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_millis(1500) {
        let _ = schirm.aktualisieren();
        std::thread::sleep(Duration::from_millis(5));
    }
    kern::fenster::BEWEGUNG.store(false, std::sync::atomic::Ordering::Relaxed);
    let davor_dunkel = bild();
    let mut zuletzt = 0;
    for _ in 0..4 {
        zuletzt = schirm.aktualisieren().expect("Bildpuffer").unwrap_or(zuletzt);
    }
    let angezeigt: Vec<u32> = schirm.puffer[zuletzt].px[..640 * 312].iter().map(|&p| kern::grafik::von565(p) & 0xFF_FFFF).collect();
    assert!(angezeigt == davor_dunkel, "Anzeige nach dem Vorhang");
    assert!(hell(&davor_dunkel) + 40 < hell(&davor_hell), "Fenster umgeschaltet");
    let pid = kern::liste().iter().find(|p| p.name == "einstellungen").unwrap().pid;
    kern::zwangsbeenden(pid, 2000);
    bis(|| !offen(), "Einstellungen zu");
    assert!(bild() == dunkel, "der Schreibtisch dahinter ist fertig");
    std::fs::remove_dir_all(&wurzel).ok();
}
