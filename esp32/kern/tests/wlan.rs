//! WLAN des Kerns (Block D, W3/W4) mit dem simulierten Treiber: Suchen,
//! Verbinden, Merken nach Erfolg, falsches Passwort, automatisches
//! Wiederverbinden mit dem stärksten bekannten Netz, „Trennen“ von Hand.
//! Ein Test, weil Treiber und Zustand prozessweit gelten.

use kern::wlan::{self, Ereignis, Netz, Sicherheit, Simulation};

fn netz(ssid: &str, rssi: i32, s: Sicherheit, ax: bool) -> Netz {
    Netz { ssid: ssid.into(), rssi, kanal: 6, sicherheit: s, ax }
}

#[test]
fn wlan_ablauf() {
    // Kein Treiber: nichts vorhanden, Zustand leer
    assert!(!wlan::vorhanden());
    assert_eq!(wlan::zustand(), wlan::Zustand::default());
    assert!(wlan::suchen().is_err());

    let sim: &'static Simulation = Box::leak(Box::new(
        Simulation::neu(vec![
            (netz("Wohnung", -48, Sicherheit::Wpa2Wpa3, true), "geheim-123".into()),
            (netz("Nachbar", -70, Sicherheit::Wpa2, false), "x".into()),
            (netz("Nachbar", -80, Sicherheit::Wpa2, false), "x".into()),
            (netz("Cafe", -82, Sicherheit::Offen, false), "".into()),
            (netz("Firma", -50, Sicherheit::Firma, false), "".into()),
        ])
        // nach einem Neustart: ein gemerktes Netz, das gerade nicht in Reichweite ist
        .mit_gespeicherten(vec![("Ferienhaus".into(), "alt".into())]),
    ));
    struct Weiter(&'static Simulation);
    impl wlan::Treiber for Weiter {
        fn zustand(&self) -> wlan::Zustand {
            self.0.zustand()
        }
        fn suchen(&self) -> Result<Vec<Netz>, i32> {
            self.0.suchen()
        }
        fn verbinden(&self, s: &str, p: &str) -> Result<(), i32> {
            self.0.verbinden(s, p)
        }
        fn trennen(&self) {
            self.0.trennen()
        }
        fn laden(&self) -> Vec<(String, String)> {
            self.0.laden()
        }
        fn sichern(&self, n: &[(String, String)]) -> bool {
            self.0.sichern(n)
        }
    }
    use wlan::Treiber;
    assert!(wlan::treiber_setzen(Box::new(Weiter(sim))));
    assert!(!wlan::treiber_setzen(Box::new(Weiter(sim))), "nur einmal");
    assert!(wlan::vorhanden());

    // Suchen: sortiert, doppelte SSID nur einmal (stärkster)
    let n = wlan::suchen().unwrap();
    let namen: Vec<&str> = n.iter().map(|x| x.ssid.as_str()).collect();
    assert_eq!(namen, ["Wohnung", "Firma", "Nachbar", "Cafe"]);
    assert_eq!(n[2].rssi, -70);
    assert_eq!(wlan::balken(-48), 4);
    assert_eq!(wlan::balken(-70), 2);
    assert_eq!(wlan::balken(-90), 0);
    assert!(Sicherheit::Wpa2Wpa3.unterstuetzt() && !Sicherheit::Firma.unterstuetzt());
    assert!(!Sicherheit::Wep.unterstuetzt() && !Sicherheit::Wpa.unterstuetzt(), "unsicher");
    // Ohne Testnetz: echte Namen
    assert_eq!(wlan::anzeigename("Nachbar"), "Nachbar");
    assert_eq!(wlan::test_passwort("Wohnung"), None);

    // Nach dem Einschalten: gleich mit dem zuletzt benutzten Netz, ohne Suche
    let mut t = 500u64;
    let suchen_vorher = sim.suchen_zahl();
    assert_eq!(wlan::wache(t), [Ereignis::Versuch { nr: 0 }]);
    assert_eq!(sim.suchen_zahl(), suchen_vorher, "keine Suche davor");
    t += 500;
    assert!(wlan::wache(t).is_empty(), "gescheitert");
    assert_eq!(wlan::grund_text(wlan::zustand().grund), "Network not found");

    // Wache ohne bekanntes Netz in Reichweite: ein Suchlauf, dann Pause
    t += 1_000;
    let e = wlan::wache(t);
    assert_eq!(e, [Ereignis::KeinBekanntesNetz]);
    let suchen_vorher = sim.suchen_zahl();
    t += 5_000;
    assert!(wlan::wache(t).is_empty(), "Pause nach dem Versuch");
    assert_eq!(sim.suchen_zahl(), suchen_vorher, "in der Pause wird nicht gesucht");

    // Bildschirm wieder an, WLAN-Seite geöffnet: gleich, danach wieder Pause
    wlan::jetzt_versuchen();
    assert_eq!(wlan::wache(t), [Ereignis::KeinBekanntesNetz]);
    t += 5_000;
    assert!(wlan::wache(t).is_empty(), "Pause danach");
    // Router lange weg: höchstens 60 s zwischen zwei Versuchen
    for _ in 0..6 {
        t += 60_000;
        assert_eq!(wlan::wache(t), [Ereignis::KeinBekanntesNetz], "nach 60 s");
    }

    // Falsches Passwort: nicht verbunden, Grund, nicht gemerkt
    wlan::verbinden("Wohnung", "falsch", true).unwrap();
    assert!(wlan::zustand().verbindet);
    t += 500;
    let e = wlan::wache(t);
    assert!(e.is_empty(), "{e:?}");
    let z = wlan::zustand();
    assert!(!z.verbunden && !z.verbindet);
    assert_eq!(wlan::grund_text(z.grund), "Wrong password?");
    assert_eq!(wlan::grund_text(wlan::KEINE_ADRESSE), "The router gives no address");
    assert!(!wlan::passwort_falsch(wlan::KEINE_ADRESSE), "keine neue Frage nach dem Passwort");
    assert_eq!(wlan::bekannte(), ["Ferienhaus"]);

    // Richtiges Passwort: verbunden (HE), danach gemerkt, vorne in der Liste
    wlan::verbinden("Wohnung", "geheim-123", true).unwrap();
    t += 500;
    let e = wlan::wache(t);
    assert_eq!(e, [Ereignis::Verbunden { ip: [192, 168, 1, 50], rssi: -48, kanal: 6, he: true }]);
    assert!(wlan::zustand().verbunden && wlan::zustand().he);
    assert_eq!(wlan::verbunden_mit().as_deref(), Some("Wohnung"));
    assert_eq!(wlan::bekannte(), ["Wohnung", "Ferienhaus"]);
    assert_eq!(sim.laden()[0], ("Wohnung".to_string(), "geheim-123".to_string()), "im Treiber gesichert");
    assert_eq!(wlan::passwort_von("Wohnung").as_deref(), Some("geheim-123"));

    // Verbunden: Wache sucht nicht
    let s0 = sim.suchen_zahl();
    t += 60_000;
    assert!(wlan::wache(t).is_empty());
    assert_eq!(sim.suchen_zahl(), s0);

    // Verbindung bricht ab (Zugangspunkt weg) → Getrennt, danach automatisch
    // wieder, gleich und ohne Suche
    sim.abbrechen(200);
    t += 500;
    let e = wlan::wache(t);
    assert_eq!(e, [Ereignis::Getrennt { grund: 200 }, Ereignis::Versuch { nr: 0 }]);
    assert_eq!(sim.suchen_zahl(), s0);
    let geschrieben = sim.sichern_zahl();
    t += 500;
    let e = wlan::wache(t);
    assert!(matches!(e[..], [Ereignis::Verbunden { .. }]), "{e:?}");
    assert_eq!(sim.sichern_zahl(), geschrieben, "unverändert: nicht neu schreiben");

    // Trennen von Hand: kein automatisches Wiederverbinden
    wlan::trennen();
    assert!(!wlan::zustand().verbunden);
    assert_eq!(wlan::verbunden_mit(), None);
    for _ in 0..5 {
        t += 400_000;
        assert!(wlan::wache(t).iter().all(|e| matches!(e, Ereignis::Getrennt { .. })));
    }
    assert!(!wlan::zustand().verbunden);

    // Offenes Netz von Hand (nicht merken), dann vergessen
    wlan::verbinden("Cafe", "", false).unwrap();
    t += 500;
    assert!(matches!(wlan::wache(t)[..], [Ereignis::Verbunden { .. }]));
    assert_eq!(wlan::bekannte(), ["Wohnung", "Ferienhaus"], "nicht gemerkt");
    assert!(wlan::vergessen("Ferienhaus"));
    assert_eq!(wlan::bekannte(), ["Wohnung"]);
    // gesichert wird erst in wache (Firmware-Faden mit internem Stapel)
    assert_eq!(sim.laden().len(), 2);
    t += 500;
    wlan::wache(t);
    assert_eq!(sim.laden().len(), 1);

    // Verstecktes Netz: Die Suche zeigt es nicht, mit dem Namen geht es
    sim.verstecken("Keller", "geheim-456");
    assert!(wlan::suchen().unwrap().iter().all(|n| !n.ssid.is_empty()));
    wlan::verbinden("Keller", "geheim-456", true).unwrap();
    t += 500;
    assert!(matches!(wlan::wache(t)[..], [Ereignis::Verbunden { rssi: -55, .. }]));
    assert_eq!(wlan::bekannte(), ["Keller", "Wohnung"]);
    // Danach kommt es von selbst wieder: Ist ein Netz ohne Namen da, versucht
    // die Wache die bekannten reihum
    assert!(wlan::vergessen("Wohnung") && wlan::merken("Weg", "geheim-789"));
    sim.abbrechen(200);
    t += 500;
    assert_eq!(wlan::wache(t), [Ereignis::Getrennt { grund: 200 }, Ereignis::Versuch { nr: 0 }], "ohne Suche");
    t += 500;
    assert!(wlan::wache(t).is_empty(), "„Weg“ ist nicht da");
    t += 1_000;
    assert_eq!(wlan::wache(t), [Ereignis::Versuch { nr: 0 }], "nach der Suche");
    t += 500;
    assert!(wlan::wache(t).is_empty());
    t += 60_000;
    assert_eq!(wlan::wache(t), [Ereignis::Versuch { nr: 1 }], "das nächste");
    t += 500;
    assert!(matches!(wlan::wache(t)[..], [Ereignis::Verbunden { .. }]));
    assert_eq!(wlan::verbunden_mit().as_deref(), Some("Keller"));
    // Vergessen, während es verbindet: nicht wieder merken
    wlan::verbinden("Keller", "geheim-456", true).unwrap();
    assert!(wlan::vergessen("Keller"));
    t += 500;
    wlan::wache(t);
    assert!(wlan::zustand().verbunden);
    assert_eq!(wlan::bekannte(), ["Weg"]);
    assert!(wlan::vergessen("Weg") && wlan::merken("Wohnung", "geheim-123"));
    // Vergessen, womit es verbunden ist: Gleich kommt das nächste bekannte
    assert_eq!(wlan::verbunden_mit().as_deref(), Some("Keller"));
    assert!(wlan::merken("Keller", "geheim-456") && wlan::trennen_und_vergessen("Keller"));
    assert!(!wlan::zustand().verbunden);
    for _ in 0..8 {
        t += 500;
        wlan::wache(t);
    }
    assert_eq!(wlan::verbunden_mit().as_deref(), Some("Wohnung"), "von selbst");
    assert_eq!(wlan::bekannte(), ["Wohnung"]);

    // Speicher voll: je Änderung einmal melden, nur alle 60 s wieder versuchen
    t += 500;
    assert!(wlan::wache(t).is_empty());
    sim.voll(true);
    let zahl = sim.sichern_zahl();
    assert!(wlan::merken("Neu", "geheim-000"));
    t += 500;
    assert_eq!(wlan::wache(t), [Ereignis::NichtGesichert { gemerkt: true }]);
    for _ in 1..120 {
        t += 500;
        assert!(wlan::wache(t).is_empty());
    }
    assert_eq!(sim.sichern_zahl(), zahl + 1, "59,5 s lang kein zweiter Versuch");
    t += 500;
    assert!(wlan::wache(t).is_empty(), "schon gemeldet");
    assert_eq!(sim.sichern_zahl(), zahl + 2);
    assert!(wlan::vergessen("Neu"));
    t += 500;
    assert_eq!(wlan::wache(t), [Ereignis::NichtGesichert { gemerkt: false }]);
    assert_eq!(sim.laden(), [("Wohnung".to_string(), "geheim-123".to_string())], "die alte Liste bleibt");
    sim.voll(false);
    assert!(wlan::merken("Neu", "geheim-000"));
    t += 500;
    assert!(wlan::wache(t).is_empty());
    assert_eq!(sim.laden().len(), 2);
    t += 60_000;
    wlan::wache(t);
    assert_eq!(sim.sichern_zahl(), zahl + 4, "gesichert: kein weiterer Versuch");

    // Test-Build: Testnetz oben, Namen anonymisiert, Passwort vorbelegt
    wlan::test_netz_setzen("Cafe", "");
    let n = wlan::suchen().unwrap();
    assert_eq!(n[0].ssid, "Cafe");
    assert_eq!(wlan::anzeigename("Cafe"), "Test network (wlan.local)");
    assert_eq!(wlan::anzeigename("Wohnung"), "Network 1");
    assert_eq!(wlan::anzeigename("Nachbar"), "Network 2");
    assert_eq!(wlan::anzeigename("Wohnung"), "Network 1", "gleichbleibend");
    assert_eq!(wlan::test_passwort("Cafe").as_deref(), Some(""));
    assert_eq!(wlan::test_passwort("Wohnung"), None);

    // Höchstens MAX_BEKANNT gemerkte Netze
    for i in 0..12 {
        wlan::merken(&format!("Netz{i}"), "p");
    }
    let b = wlan::bekannte();
    assert_eq!(b.len(), wlan::MAX_BEKANNT);
    assert_eq!(b[0], "Netz11");
}
