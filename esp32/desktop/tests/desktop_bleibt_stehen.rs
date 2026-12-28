//! K304: Zeichnet sich der Schreibtisch neu und braucht dafür lange, waren
//! seine Widgets so lange weg (Rückmeldung vom 27.12.: „für 2 Sekunden“). Jetzt
//! bleibt jedes Teil stehen, bis das neue da ist. Massstab 2 (Waveshare).
mod rollen_gemeinsam;

use kern::KernAlloc;
use kern::mass::Mass;
use rollen_gemeinsam::Geraet;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

#[test]
fn nichts_verschwindet_beim_neuzeichnen() {
    let mut d = Geraet::neu("desktop_bleibt", Mass::ZWEI, |w| {
        std::fs::write(w.join("settings/esp32os.ini"), "[system]\nsetup=1\nlanguage=de\nstyle=0\nwidgets=7\n").unwrap();
    });
    d.ohne_mitteilung();
    d.ruhe(1000);
    let vorher = d.a.bild().px.clone();
    let (b, zahl) = (d.a.bild().gw(), desktop::widgets::GEZEICHNET.load(Relaxed));
    let icon = kern::liste().into_iter().find(|p| p.name == "@icon").expect("Schreibtisch").pid;
    // länger, als der Bildschirm ein halbes Bild zurückhält
    desktop::shell::TEST_BREMSE.store(150, Relaxed);
    kern::fenster::neu_zeichnen(icon);
    let (t, mut bilder, mut anders) = (Instant::now(), 0, 0);
    while (desktop::widgets::GEZEICHNET.load(Relaxed) < zahl + 2 || t.elapsed() < Duration::from_millis(1500)) && t.elapsed() < Duration::from_secs(20) {
        if d.bild(None) {
            bilder += 1;
            // (die Uhr in der Leiste darf weitergehen)
            let bis = b * d.m.kante(kern::fenster::hoehe() - 40) as usize;
            anders = anders.max(d.a.bild().px[..bis].iter().zip(&vorher).filter(|(a, b)| a != b).count());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    desktop::shell::TEST_BREMSE.store(0, Relaxed);
    println!("{} ms, {bilder} Bilder, höchstens {anders} Punkte anders", t.elapsed().as_millis());
    assert!(t.elapsed() < Duration::from_secs(20), "neu gezeichnet");
    // eine Minute kann umspringen: Das ist nur die Uhr
    assert!(anders < 20_000, "{anders} Punkte fehlten");
}
