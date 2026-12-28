//! Rasches Tippen im Massstab des Guition: Der zweite Tipp eines Doppeltipps
//! gilt nur dem, was schon beim ersten dort lag, und nach einem Wisch über
//! eine Seite, die nicht rollt, zählt der nächste Tipp sofort.
mod rollen_gemeinsam;

use desktop::dateimanager::K_EINTRAG;
use desktop::einstellungen::{Seite, WECKTON, WLAN, seiten_knopf};
use desktop::ui::knopf_mitte;
use kern::grafik::Clip;
use kern::mass::Mass;
use kern::wlan::{self, Netz, Sicherheit, Simulation};
use kern::{KernAlloc, sys};
use rollen_gemeinsam::{Geraet, ausschnitt};
use std::time::Duration;

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn da(ende: &str) -> bool {
    sys::fenster_liste().iter().any(|f| f.titel.ends_with(ende))
}

/// Zweimal tippen; der zweite Finger setzt `pause` Bilder nach dem ersten auf.
fn doppelt(d: &mut Geraet, p: (i32, i32), pause: u32) {
    d.tippen(p);
    for _ in 0..pause {
        d.bild(None);
        std::thread::sleep(Duration::from_millis(10));
    }
    d.tippen(p);
    d.ruhe(700);
}

/// Was die Bildschirmtastatur zeigt.
fn tasten(d: &Geraet) -> Vec<u16> {
    assert!(sys::tastatur_soll().0, "Tastatur");
    let (b, h) = (640, kern::fenster::hoehe());
    ausschnitt(d.a.bild(), d.m.clip(Clip { x0: 0, y0: desktop::tastatur::oben() + 4, x1: b, y1: h - 44 }))
}

#[test]
fn schnell_getippt() {
    let mut d = Geraet::neu("doppeltipp", Mass::FUENF_VIERTEL, |w| {
        std::fs::create_dir_all(w.join("karte/Ordner/innen")).unwrap();
        for n in ["a.txt", "b.txt"] {
            std::fs::write(w.join("karte/Ordner").join(n), n).unwrap();
        }
    });
    kern::datei::einhaengen("/sd0/1", &d.wurzel.join("karte"));
    let mut fehler: Vec<&str> = Vec::new();
    let mut pruefen = |gut: bool, was: &'static str| {
        if !gut {
            fehler.push(was);
        }
    };

    // Wisch über eine kurze Seite neben der rollenden Seitenleiste. Der Finger
    // tippt so rasch danach, dass die Einstellungen den Wisch oft erst lesen,
    // wenn er schon auf der Leiste liegt: Sie darf trotzdem nicht rollen.
    // (Vorher traf der Tipp in 10 von 25 Fällen einen anderen Eintrag.)
    for _ in 0..10 {
        let pid = d.starten("einstellungen", "display");
        for i in 0..6 {
            d.bild(Some((400, 300 - 30 * i)));
        }
        d.bild(None);
        d.bild(None);
        let ton = knopf_mitte("einstellungen", seiten_knopf(Seite::Ton)).expect("Ton");
        d.tippen(ton);
        d.ruhe(500);
        pruefen(knopf_mitte("einstellungen", seiten_knopf(Seite::Ton)) == Some(ton), "Wisch über eine kurze Seite rollt die Leiste daneben");
        pruefen(knopf_mitte("einstellungen", WECKTON).is_some(), "Tipp nach dem Wisch über eine kurze Seite");
        d.beenden(pid);
    }

    // Doppeltipp auf einen Ordner öffnet nur ihn
    for pause in [1, 8] {
        let pid = d.starten("dateimanager", "/sd0/1");
        doppelt(&mut d, knopf_mitte("dateimanager", K_EINTRAG).expect("Ordner"), pause);
        let drin = knopf_mitte("dateimanager", K_EINTRAG + 2).is_some();
        pruefen(drin, "Doppeltipp auf einen Ordner öffnet auch, was darin liegt");
        if drin {
            d.druecken("dateimanager", K_EINTRAG + 1);
            pruefen(da("a"), "danach gilt ein Tipp");
        }
        for p in kern::liste().iter().filter(|p| p.name == "notizen") {
            d.beenden(p.pid);
        }
        d.beenden(pid);
    }

    // Knopf, der ein Textfeld öffnet: Unter dem Finger steht nun eine Taste
    let bilder = [false, true].map(|zweimal| {
        let pid = d.starten("radio", "");
        let neu = knopf_mitte("radio", desktop::radio::K_NEU).expect("+ Sender");
        if zweimal {
            doppelt(&mut d, neu, 8);
        } else {
            d.tippen(neu);
            d.ruhe(700);
        }
        let b = tasten(&d);
        d.beenden(pid);
        b
    });
    pruefen(bilder[0] == bilder[1], "Doppeltipp auf „+ Sender“ trifft eine Taste");

    // Ersteinrichtung: „Weiter“ steht auf jeder Seite an derselben Stelle,
    // ein Doppeltipp geht trotzdem nur eine weiter
    for pause in [1, 6] {
        use desktop::ersteinrichtung as ein;
        let pid = d.starten("ersteinrichtung", "");
        doppelt(&mut d, ein::weiter_mitte(), pause);
        pruefen(knopf_mitte("ersteinrichtung", ein::STIL).is_some(), "Doppeltipp auf „Weiter“ überspringt „Wie soll es aussehen?“");
        d.tippen(ein::weiter_mitte());
        d.ruhe(500);
        pruefen(knopf_mitte("ersteinrichtung", ein::LAYOUT).is_some(), "danach geht „Weiter“ weiter");
        doppelt(&mut d, knopf_mitte("ersteinrichtung", ein::ZURUECK).expect("Zurück"), pause);
        pruefen(knopf_mitte("ersteinrichtung", ein::STIL).is_some(), "Doppeltipp auf „Zurück“ geht zwei Seiten zurück");
        d.beenden(pid);
    }

    // Info: Die Anleitung bleibt nach einem Doppeltipp offen
    let pid = d.starten("info", "");
    let bild = |d: &Geraet| ausschnitt(d.a.bild(), d.fenster());
    let angaben = bild(&d);
    doppelt(&mut d, knopf_mitte("info", 3).expect("Anleitung"), 4);
    // (die Laufzeit in den Angaben ändert sich auch von selbst)
    let anders = bild(&d).iter().zip(&angaben).filter(|(a, b)| a != b).count();
    pruefen(anders > angaben.len() / 20, "Doppeltipp auf „Anleitung“ schliesst sie wieder");
    d.beenden(pid);

    // Nachrichten: Ein Doppeltipp auf eine Quelle öffnet sie, nicht ihr Menü
    let pid = d.starten("rss", "");
    let fenster = || sys::fenster_liste().iter().filter(|f| f.pid == pid).count();
    let quelle = knopf_mitte("rss", desktop::rss::K_REITER + 1).expect("zweite Quelle");
    doppelt(&mut d, quelle, 4);
    pruefen(fenster() == 1, "Doppeltipp auf eine Quelle öffnet ihr Menü");
    if fenster() == 1 {
        d.tippen(quelle);
        d.ruhe(500);
        pruefen(fenster() == 2, "danach öffnet ein Tipp das Menü");
    }
    d.beenden(pid);

    // Doppeltipp auf ein gesichertes Netz: Das Feld behält die Tastatur
    let netz = Netz { ssid: "Heimnetz".into(), rssi: -40, kanal: 6, sicherheit: Sicherheit::Wpa2, ax: false };
    assert!(wlan::treiber_setzen(Box::new(Simulation::neu(vec![(netz, "geheim12".to_string())]))));
    std::thread::spawn(|| {
        for i in 0.. {
            wlan::wache(100 * i);
            std::thread::sleep(Duration::from_millis(100));
        }
    });
    for pause in [2, 4, 6, 9, 13] {
        let pid = d.starten("einstellungen", "wifi");
        doppelt(&mut d, knopf_mitte("einstellungen", WLAN + desktop::wlan::ZEILE).expect("Netz"), pause);
        assert!(da("Heimnetz"), "Passwort gefragt");
        pruefen(sys::tastatur_soll().0, "Doppeltipp auf ein Netz nimmt dem Passwort die Tastatur");
        d.beenden(pid);
    }

    assert!(kern::neue_abstuerze().is_empty());
    assert!(fehler.is_empty(), "{fehler:#?}");
    let _ = std::fs::remove_dir_all(&d.wurzel);
}
