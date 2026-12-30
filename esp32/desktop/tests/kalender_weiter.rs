//! K363: Wer im Kalender den nächsten Monat antippt, während der vorige noch
//! hereinfährt, sieht nur die Seite, den Titel und den Knopf neu entstehen.
//! Früher ging dabei das ganze Fenster über, in jedem der drei Bildspeicher:
//! am Waveshare drei Bilder nacheinander 20 statt 13 ms, und eines fehlte.

mod rollen_gemeinsam;

use kern::KernAlloc;
use kern::mass::Mass;
use rollen_gemeinsam::{Geraet, MS, abstand, ausschnitt, sys_neu};
use std::time::Duration;

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// „Monat vor“ und „Monat zurück“ ([`desktop::kalender`]).
const VOR: u32 = 3;
const ZURUECK: u32 = 2;

#[test]
fn der_naechste_monat_zeichnet_nicht_das_ganze_fenster() {
    let mut d = Geraet::neu("kalender_weiter", Mass::ZWEI, |_| {});
    kern::fenster::BEWEGUNG.store(true, std::sync::atomic::Ordering::Relaxed);
    let pid = d.starten("kalender", "");
    d.ruhe(1500);
    let monat = || format!("{:?}", desktop::kalender::monat_zuletzt());
    for (id, bilder) in [(VOR, 43), (VOR, 43), (ZURUECK, 20), (ZURUECK, 43), (VOR, 43)] {
        let (p, vorher) = (kern::fenster::knopf_mitte("kalender", id).unwrap(), monat());
        d.a.arbeit.clear();
        for i in 0..bilder {
            d.bild((i < 9).then_some(p));
            std::thread::sleep(Duration::from_millis(MS));
        }
        assert_ne!(monat(), vorher, "Knopf {id}: kein anderer Monat");
        let stuecke: Vec<usize> = d.a.arbeit.iter().map(|a| a.1).collect();
        println!("Knopf {id}: {stuecke:?}");
        // (das ganze Fenster sind 130)
        assert!(stuecke.iter().all(|&n| n < 115), "Knopf {id}: zu viel auf einmal: {stuecke:?}");
    }
    // Was am Ende steht, ist, was das Programm frisch zeichnet
    d.ruhe(1500);
    d.ohne_mitteilung();
    let c = d.fenster();
    let ist = ausschnitt(d.a.bild(), c);
    sys_neu();
    d.ruhe(800);
    let soll = ausschnitt(d.a.bild(), c);
    let b = (c.x1 - c.x0) as usize;
    // (die runden Ecken mischen sich mit dem, was von ihnen schon da ist)
    let (ecke, h) = (d.m.kante(24) as usize, soll.len() / b);
    let darf = |i: usize| if (i % b).min(b - 1 - i % b) < ecke && (i / b).min(h - 1 - i / b) < ecke { 2 } else { 0 };
    let anders = (0..ist.len()).filter(|&i| abstand(ist[i], soll[i]) > darf(i)).count();
    assert_eq!(anders, 0, "Punkte anders als frisch gezeichnet");
    d.beenden(pid);
}
