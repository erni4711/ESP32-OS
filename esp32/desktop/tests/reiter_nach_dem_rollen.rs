//! K363: Rollt eine Seite der Einstellungen noch und der Finger tippt schon auf
//! einen Reiter daneben, kommt die Liste in Stücken ins Fenster. Zu sehen ist
//! davon nichts: Sie bleibt stehen, wo sie war, bis die neue Seite da ist.
//! (Am Stück stand die Anzeige am Waveshare dabei 25 ms.)

mod rollen_gemeinsam;

use kern::KernAlloc;
use kern::grafik::Clip;
use kern::mass::Mass;
use rollen_gemeinsam::{Geraet, MS, abstand, ausschnitt, sys_neu};
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;

#[global_allocator]
static A: KernAlloc = KernAlloc;

#[test]
fn die_liste_bleibt_stehen_bis_die_neue_seite_kommt() {
    let mut d = Geraet::neu("reiter_nach_dem_rollen", Mass::ZWEI, |_| {});
    kern::fenster::BEWEGUNG.store(true, Relaxed);
    let pid = d.starten("einstellungen", "style");
    d.ruhe(1500);
    // (rechts neben den Reitern, ohne Kopf und Rahmen; in Bildpunkten)
    let seite = Clip { x0: 2 * 200, y0: 2 * 60, x1: 2 * 600, y1: 2 * 300 };
    for (reiter, halten) in [(203, 40), (204, 3), (205, 12)] {
        // (zurück auf „Personalisieren“, die längste Seite)
        d.druecken("einstellungen", 202);
        d.ruhe(1200);
        let anfang = ausschnitt(d.a.bild(), seite);
        let bild = |d: &mut Geraet, f| {
            d.bild(f);
            std::thread::sleep(Duration::from_millis(MS));
        };
        for i in 0..8 {
            bild(&mut d, Some((400, 270 - 20 * i)));
        }
        for _ in 0..3 {
            bild(&mut d, None);
        }
        kern::rollflaeche::AM_STUECK.store(0, Relaxed);
        let auf = kern::fenster::knopf_mitte("einstellungen", reiter).unwrap();
        // (der Finger hält sie an: Das zeigt das nächste Bild)
        for _ in 0..3 {
            bild(&mut d, Some(auf));
        }
        let steht = ausschnitt(d.a.bild(), seite);
        assert!(steht != anfang, "{reiter}: nicht gerollt");
        for i in 0..halten {
            bild(&mut d, Some(auf));
            // (das Programm zeichnet halb Durchsichtiges noch einmal genau über
            // dem Glas, über dem es nun liegt: ein Hauch Farbe, keine Bewegung)
            let jetzt = ausschnitt(d.a.bild(), seite);
            assert!(jetzt.iter().zip(&steht).all(|(a, b)| abstand(*a, *b) <= 6), "{reiter}: bewegt sich noch, Bild {i}");
        }
        let reihen = kern::rollflaeche::AM_STUECK.load(Relaxed);
        for _ in 0..60 {
            bild(&mut d, None);
        }
        // (wer sofort wieder loslässt, wartet nicht länger als bisher)
        assert!(reihen <= 96, "{reiter}: {reihen} Reihen auf einmal");
        println!("{reiter}: {reihen}, danach {}", kern::rollflaeche::AM_STUECK.load(Relaxed));
        assert!(ausschnitt(d.a.bild(), seite) != steht, "{reiter}: keine neue Seite");
        // Was nun steht, ist, was das Programm frisch zeichnet
        d.ruhe(1200);
        d.ohne_mitteilung();
        let ist = ausschnitt(d.a.bild(), seite);
        sys_neu();
        d.ruhe(800);
        let soll = ausschnitt(d.a.bild(), seite);
        assert_eq!(ist.iter().zip(&soll).filter(|(a, b)| abstand(**a, **b) > 0).count(), 0, "{reiter}: anders als frisch gezeichnet");
    }
    d.beenden(pid);
}
