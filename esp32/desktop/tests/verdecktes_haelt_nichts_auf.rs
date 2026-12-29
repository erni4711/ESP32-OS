//! Was ganz verdeckt ist, hält das Bild davor nicht auf. (Waveshare 29.12.:
//! Packte das System das Bild des Schreibtischs, um Platz zu schaffen, stand
//! das Fenster davor bis 0,45 s still, und zeichnete er sich neu, während man
//! ein Fenster zog, hing es 0,2 s fest.) Massstab 2 (Waveshare).
mod rollen_gemeinsam;

use kern::KernAlloc;
use kern::fenster::{Fenster, mit_welt};
use kern::mass::Mass;
use rollen_gemeinsam::Geraet;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn schreibtisch<R>(f: impl FnOnce(&Fenster) -> R) -> R {
    mit_welt(|w| f(w.slots.iter().flatten().find(|f| f.name == "@icon").expect("Schreibtisch").fenster.as_ref().expect("Fenster")))
}

#[test]
fn verdecktes_haelt_nichts_auf() {
    let mut d = Geraet::neu("verdeckt", Mass::ZWEI, |w| {
        std::fs::write(w.join("settings/esp32os.ini"), "[system]\nsetup=1\nlanguage=de\nstyle=0\nwidgets=7\n").unwrap();
    });
    d.ohne_mitteilung();
    d.starten("einstellungen", "style");
    d.ruhe(1000);

    // Jemand hält das Bild des verdeckten Schreibtischs, wie beim Packen
    let bild = schreibtisch(|f| f.buf.clone());
    let ziel = desktop::ui::knopf_mitte("einstellungen", 203).expect("eine andere Seite");
    let vorher = d.a.bild().px.clone();
    let zu = bild.lock().unwrap();
    d.tippen(ziel);
    let (t, mut anders) = (Instant::now(), 0);
    while anders < 20_000 && t.elapsed() < Duration::from_secs(8) {
        if d.bild(None) {
            anders = d.a.bild().px.iter().zip(&vorher).filter(|(a, b)| a != b).count();
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    println!("{anders} Punkte neu nach {} ms", t.elapsed().as_millis());
    drop(zu);
    drop(bild);
    assert!(anders >= 20_000, "das Fenster davor stand still");
    d.ruhe(1000);

    // Der Schreibtisch liegt gepackt und möchte etwas Neues zeigen: erst, wenn
    // kein Fenster mehr am Finger hängt. (Wechselt gerade die Minute, zeichnet
    // er seine Uhr: Das darf er auch während eines Zugs)
    while kern::zeit::unix() % 60 > 45 {
        d.ruhe(200);
    }
    let t = Instant::now();
    while !schreibtisch(Fenster::abgelegt) && t.elapsed() < Duration::from_secs(20) {
        kern::ablegen::ablegen(false);
        d.ruhe(50);
    }
    assert!(schreibtisch(Fenster::abgelegt), "gepackt");
    let icon = kern::liste().into_iter().find(|p| p.name == "@icon").expect("Schreibtisch").pid;
    kern::fenster::neu_zeichnen(icon);
    d.ruhe(500);
    let gezeichnet = || desktop::widgets::GEZEICHNET.load(Relaxed);
    let (davor, oben) = (gezeichnet(), d.fenster().y0);
    for i in 0..90 {
        d.bild(Some((320, 12 + 2 * i)));
        std::thread::sleep(Duration::from_millis(15));
    }
    assert!(d.fenster().y0 > oben + 200, "das Fenster hängt am Finger");
    assert_eq!(gezeichnet(), davor, "der Schreibtisch wartet");
    let t = Instant::now();
    while gezeichnet() == davor && t.elapsed() < Duration::from_secs(20) {
        d.ruhe(50);
    }
    println!("neu gezeichnet {} ms nach dem Loslassen", t.elapsed().as_millis());
    assert_ne!(gezeichnet(), davor, "danach zeichnet er sich");
}
