//! W3-Nachweis (PC): WLAN in den Einstellungen per Touch – Netze suchen
//! (Liste mit Signal, Sicherheit, Wi-Fi 6, Blättern), unsicheres Netz
//! abgelehnt, falsches Passwort (vertippt und am Router geändert), „Trennen“
//! mitten im Verbinden, Passwort über die Bildschirmtastatur,
//! verbunden und gemerkt, verstecktes Netz von Hand, Vergessen mit
//! Rückfrage, Trennen; W3b: Internetzeit in
//! „Datum & Zeit“ (Status nach NTP-Abgleich, ein/aus gespeichert); W6:
//! Antippen der WLAN-Anzeige öffnet die Schnelleinstellungen; U1: System-Seite
//! (Update suchen, abbrechen und installieren, Quelle simuliert). Treiber ist
//! `kern::wlan::Simulation`; die Rolle der Firmware (`wache` alle 100 ms)
//! übernimmt ein Faden.

use desktop::einstellungen::{self, Seite, seiten_knopf};
use desktop::gesten::Gesten;
use desktop::tastatur::tastenmitte;
use kern::wlan::{self, Netz, Sicherheit, Simulation};
use kern::{KernAlloc, sys};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// „Firmware“-Faden steht: Ein Verbindungsaufbau dauert an.
static HALT: AtomicBool = AtomicBool::new(false);

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(8), "Zeitüberschreitung: {was}; Fenster: {:?}", sys::fenster_liste().iter().map(|f| f.titel.clone()).collect::<Vec<_>>());
        std::thread::sleep(Duration::from_millis(10));
    }
}

struct Finger {
    g: Gesten,
    t: u64,
}

impl Finger {
    fn tippen(&mut self, x: i32, y: i32) {
        let mut d = 0;
        while d <= 80 {
            self.g.schritt(self.t + d, [Some((x, y)), None]);
            d += 50;
            std::thread::sleep(Duration::from_millis(5));
        }
        self.t += 130;
        self.g.schritt(self.t, [None, None]);
        std::thread::sleep(Duration::from_millis(60));
        self.t += 100;
        self.g.schritt(self.t, [None, None]);
        self.t += 600;
        std::thread::sleep(Duration::from_millis(220));
    }
    /// Zweimal rasch nacheinander tippen.
    fn doppelt(&mut self, p: (i32, i32)) {
        for f in [Some(p), None, None, Some(p), None, None] {
            self.g.schritt(self.t, [f, None]);
            self.t += 50;
            std::thread::sleep(Duration::from_millis(25));
        }
        self.t += 600;
        std::thread::sleep(Duration::from_millis(500));
    }

    /// Langsam ziehen und stehen lassen (ohne Schwung).
    fn wischen(&mut self, von: (i32, i32), bis: (i32, i32)) {
        for i in 0..=16 {
            let p = (von.0 + (bis.0 - von.0) * i / 16, von.1 + (bis.1 - von.1) * i / 16);
            self.g.schritt(self.t, [Some(p), None]);
            self.t += 30;
            std::thread::sleep(Duration::from_millis(20));
        }
        for _ in 0..8 {
            self.g.schritt(self.t, [Some(bis), None]);
            self.t += 30;
            std::thread::sleep(Duration::from_millis(10));
        }
        self.g.schritt(self.t, [None, None]);
        self.t += 700;
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Mitte des Knopfs, wenn er gerade im Bild ist (rollt nicht).
fn sichtbar(id: u32) -> Option<(i32, i32)> {
    desktop::ui::knopf_mitte("einstellungen", id)
}

fn foto(name: &str) {
    std::thread::sleep(Duration::from_millis(300));
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join(format!("{name}.png")), &spatz::image::encode_png(w, h, &px));
}

fn da(titel: &str) -> bool {
    sys::fenster_liste().iter().any(|f| f.titel == titel)
}

/// Text über die Bildschirmtastatur tippen (Kleinbuchstaben).
fn tippe(f: &mut Finger, text: &str) {
    bis(|| sys::tastatur_soll().0, "Tastatur erscheint");
    std::thread::sleep(Duration::from_millis(300));
    let oben = desktop::tastatur::oben();
    for c in text.chars() {
        let (ebene, x, y) = tastenmitte(c, 640).unwrap_or_else(|| panic!("keine Taste für {c}"));
        assert_eq!(ebene, "normal", "{c}");
        f.tippen(x, oben + y);
    }
}

// Einstellungen: Fenster (0, 0), Arbeitsbereich ab (5, 48)
/// Knopf `id` im Fenster der Einstellungen (rollt dorthin).
fn knopf(id: u32) -> (i32, i32) {
    desktop::ui::knopf_holen("einstellungen", id).unwrap_or_else(|| panic!("Knopf {id}"))
}
/// Netzzeile k der WLAN-Seite.
fn zeile(k: i32) -> (i32, i32) {
    knopf(einstellungen::WLAN + desktop::wlan::ZEILE + k as u32)
}
/// Passwort-Dialog: Fenster bei x = 20, OK bei (380, 3) im Arbeitsbereich.
const OK: (i32, i32) = (20 + 5 + 380 + 45, 48 + 3 + 21);
const ABBRECHEN: (i32, i32) = (550, 72);

/// „Vergessen“ bzw. „Abbrechen“ in der Rückfrage (430 breit, mittig, bis zwei
/// Zeilen Text).
fn rueckfrage(f: &mut Finger, ja: bool) {
    bis(|| da("Forget network"), "Rückfrage");
    // (gleich danach wäre es ein Doppeltipp und keine Antwort)
    std::thread::sleep(Duration::from_millis(400));
    let (w, h) = (430, 48 + 5 + 8 + 44 + 10 + 42 + 10);
    let (x, y) = ((640 - w) / 2, (360 - 48 - h) / 2);
    f.tippen(x + w - 18 - 62 - if ja { 0 } else { 132 }, y + h - 10 - 21);
    bis(|| !da("Forget network"), "Rückfrage zu");
}

fn netz(ssid: &str, rssi: i32, s: Sicherheit, ax: bool) -> Netz {
    Netz { ssid: ssid.into(), rssi, kanal: 6, sicherheit: s, ax }
}

#[test]
fn wlan_in_den_einstellungen_per_touch() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_w3_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());

    // WLAN-Treiber wie am Board, „Firmware“-Faden mit wache()
    let sim = Simulation::neu(vec![
        (netz("Heimnetz", -45, Sicherheit::Wpa2Wpa3, true), "sommerwind".into()),
        (netz("Gast", -60, Sicherheit::Offen, false), String::new()),
        (netz("Nachbar", -71, Sicherheit::Wpa2, false), "x".into()),
        (netz("Altes WEP", -80, Sicherheit::Wep, false), String::new()),
        (netz("Buero", -86, Sicherheit::Wpa3, true), "neueswort".into()),
    ]);
    sim.verstecken("keller", "geheimnis");
    // ehe der Treiber da ist: startet noch oder startete nicht
    assert_eq!(desktop::wlan::zustand_text(), "Wi-Fi not available");
    wlan::start_melden(false);
    assert_eq!(desktop::wlan::zustand_text(), "Wi-Fi is starting...");
    wlan::start_melden(true);
    assert_eq!(desktop::wlan::zustand_text(), "Wi-Fi did not start. Restart the device.");
    assert!(wlan::treiber_setzen(Box::new(sim)));
    // Update-Quelle (U1) simuliert: neueste Freigabe v99.0 (immer neuer als VERSION)
    let upd: &'static kern::aktualisierung::Simulation = Box::leak(Box::new(kern::aktualisierung::Simulation {
        neueste: kern::aktualisierung::Freigabe {
            version: "v99.0".into(),
            bild_url: "https://example.org/esp32os.bin".into(),
            pruef_url: "https://example.org/esp32os.bin.sha256".into(),
        },
        installiert: std::sync::Mutex::new(None),
    }));
    UPDATE.set(upd).ok();

    assert!(kern::aktualisierung::quelle_setzen(Box::new(UpdateWeiter(upd))));
    std::thread::spawn(|| {
        let t0 = Instant::now();
        loop {
            if !HALT.load(Relaxed) {
                wlan::wache(t0.elapsed().as_millis() as u64);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    });

    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    kern::starte_name("einstellungen").unwrap();
    bis(|| da("Settings"), "Einstellungen offen");
    foto("w3_kacheln");
    let mut f = Finger { g: Gesten::default(), t: 1000 };

    // WLAN-Kachel (Nr. 10): sucht beim Öffnen; noch kein Netz gemerkt
    let (x, y) = knopf(seiten_knopf(Seite::Wlan));
    f.tippen(x, y);
    std::thread::sleep(Duration::from_millis(400));
    foto("w3_liste");
    assert!(wlan::bekannte().is_empty());

    // Unsicheres Netz (WEP, Zeile 3): abgelehnt, kein Passwort-Dialog
    let streifen = || {
        std::thread::sleep(Duration::from_millis(500));
        let (b, _, px) = sys::foto();
        px[270 * b as usize..300 * b as usize].to_vec()
    };
    let anders = |vorher: &[u32]| streifen().iter().zip(vorher).filter(|(a, b)| (*a & 0xFF).abs_diff(*b & 0xFF) > 40).count();
    let leer = streifen();
    let (x, y) = zeile(3);
    f.tippen(x, y);
    std::thread::sleep(Duration::from_millis(300));
    assert!(!da("Password for Altes WEP"), "WEP wird nicht angeboten");
    foto("w3_wep");
    assert!(anders(&leer) > 200, "Meldung zum WEP-Netz");
    // Sie gilt nur ihm: Wer ein anderes wählt und abbricht, liest sie nicht mehr
    let (x, y) = zeile(0);
    f.tippen(x, y);
    bis(|| da("Password for Heimnetz"), "Passwort-Dialog");
    f.tippen(ABBRECHEN.0, ABBRECHEN.1);
    bis(|| !da("Password for Heimnetz"), "Dialog zu");
    assert!(anders(&leer) < 20, "die Meldung zum Netz davor steht noch da");

    // Vertippt: nicht verbunden, nicht gemerkt; der Dialog kommt wieder
    let (x, y) = zeile(0);
    f.tippen(x, y);
    bis(|| da("Password for Heimnetz"), "Passwort-Dialog");
    // zu kurz: gleich nochmals, ohne Versuch
    tippe(&mut f, "sommer");
    f.tippen(OK.0, OK.1);
    bis(|| da("At least 8 characters for Heimnetz"), "zu kurz");
    assert!(!wlan::zustand().verbindet && wlan::zustand().grund == 0, "kein Versuch");
    tippe(&mut f, "win");
    f.tippen(OK.0, OK.1);
    bis(|| !da("At least 8 characters for Heimnetz"), "Dialog zu");
    bis(|| wlan::zustand().grund == 15 && !wlan::zustand().verbindet, "Verbindung abgelehnt");
    bis(|| da("Wrong password? Heimnetz"), "Dialog kommt wieder");
    foto("w3_falsch");
    assert!(!wlan::zustand().verbunden);
    assert!(wlan::bekannte().is_empty(), "falsches Passwort nicht gemerkt");

    // Der Text steht noch da: fehlendes Zeichen dazu → verbunden, gemerkt
    tippe(&mut f, "d");
    f.tippen(OK.0, OK.1);
    bis(|| wlan::zustand().verbunden, "verbunden");
    bis(|| wlan::bekannte() == ["Heimnetz"], "gemerkt");
    assert_eq!(wlan::verbunden_mit().as_deref(), Some("Heimnetz"));
    assert!(wlan::zustand().he, "802.11ax");
    std::thread::sleep(Duration::from_millis(600));
    foto("w3_verbunden");

    // Rollen mit dem Finger: das fünfte Netz erscheint und lässt sich antippen
    assert!(sichtbar(einstellungen::WLAN + desktop::wlan::ZEILE + 4).is_none_or(|p| p.1 > 290), "fünftes Netz erst nach dem Rollen ganz da");
    f.wischen((420, 260), (420, 100));
    std::thread::sleep(Duration::from_millis(900));
    let fuenftes = sichtbar(einstellungen::WLAN + desktop::wlan::ZEILE + 4).expect("fünftes Netz im Bild");
    assert!(sichtbar(einstellungen::WLAN + desktop::wlan::SUCHEN).is_none(), "Kopf aus dem Bild gerollt");
    foto("w3_geblaettert");
    f.tippen(fuenftes.0, fuenftes.1);
    bis(|| da("Password for Buero"), "Passwort-Dialog für das fünfte Netz");
    f.tippen(ABBRECHEN.0, ABBRECHEN.1);
    bis(|| !da("Password for Buero"), "Dialog zu");
    f.wischen((420, 100), (420, 260));
    std::thread::sleep(Duration::from_millis(900));

    // Trennen von Hand, dann gemerktes Netz ohne Dialog wieder verbinden
    let (x, y) = knopf(einstellungen::WLAN + desktop::wlan::TRENNEN);
    f.tippen(x, y);
    bis(|| !wlan::zustand().verbunden, "getrennt");
    std::thread::sleep(Duration::from_millis(300));
    let (x, y) = zeile(0);
    f.tippen(x, y);
    std::thread::sleep(Duration::from_millis(200));
    assert!(!da("Password for Heimnetz"), "gemerktes Netz braucht kein Passwort");
    bis(|| wlan::zustand().verbunden, "wieder verbunden");

    // Mitten im Verbinden bleibt die Seite bedienbar: andere Seite und
    // zurück, „Trennen“
    let (x, y) = knopf(einstellungen::WLAN + desktop::wlan::TRENNEN);
    f.tippen(x, y);
    bis(|| !wlan::zustand().verbunden, "getrennt");
    HALT.store(true, Relaxed);
    let (x, y) = zeile(0);
    f.tippen(x, y);
    bis(|| wlan::zustand().verbindet, "verbindet");
    let (x, y) = knopf(seiten_knopf(Seite::Anzeige));
    f.tippen(x, y);
    bis(|| sichtbar(einstellungen::WLAN + desktop::wlan::TRENNEN).is_none(), "andere Seite");
    assert!(wlan::zustand().verbindet, "die Verbindung läuft weiter");
    let (x, y) = knopf(seiten_knopf(Seite::Wlan));
    f.tippen(x, y);
    bis(|| sichtbar(einstellungen::WLAN + desktop::wlan::TRENNEN).is_some(), "zurück");
    let (x, y) = knopf(einstellungen::WLAN + desktop::wlan::TRENNEN);
    f.tippen(x, y);
    bis(|| !wlan::zustand().verbindet, "Verbinden abgebrochen");
    HALT.store(false, Relaxed);
    std::thread::sleep(Duration::from_millis(400));
    assert!(!wlan::zustand().verbunden, "bleibt getrennt");

    // Der Router hat ein neues Passwort: Das gemerkte Netz fragt danach, das
    // alte Passwort steht nicht im Feld
    assert!(wlan::merken("Buero", "alt"));
    f.wischen((420, 260), (420, 100));
    std::thread::sleep(Duration::from_millis(900));
    let buero = sichtbar(einstellungen::WLAN + desktop::wlan::ZEILE + 4).expect("fünftes Netz im Bild");
    f.tippen(buero.0, buero.1);
    bis(|| da("Wrong password? Buero"), "neues Passwort verlangt");
    tippe(&mut f, "neueswort");
    f.tippen(OK.0, OK.1);
    bis(|| wlan::zustand().verbunden, "mit neuem Passwort verbunden");
    bis(|| wlan::passwort_von("Buero").as_deref() == Some("neueswort"), "neues Passwort gemerkt");
    assert!(wlan::vergessen("Buero"));
    f.wischen((420, 100), (420, 260));
    std::thread::sleep(Duration::from_millis(900));

    // Verstecktes Netz: „Anderes Netz…“ am Ende der Liste, Name und Passwort
    // von Hand; danach steht es unter den gefundenen
    let anderes = knopf(einstellungen::WLAN + desktop::wlan::ANDERES);
    f.tippen(anderes.0, anderes.1);
    bis(|| da("Name of the network"), "Frage nach dem Namen");
    tippe(&mut f, "keller");
    f.tippen(OK.0, OK.1);
    bis(|| da("Password (empty if open) for keller"), "Frage nach dem Passwort");
    tippe(&mut f, "geheimnis");
    f.tippen(OK.0, OK.1);
    bis(|| wlan::verbunden_mit().as_deref() == Some("keller"), "mit dem versteckten Netz verbunden");
    bis(|| wlan::bekannte() == ["keller", "Heimnetz"], "gemerkt");
    std::thread::sleep(Duration::from_millis(600));
    f.wischen((420, 230), (420, 70));
    std::thread::sleep(Duration::from_millis(600));
    foto("w3_versteckt");

    // Vergessen („×“ in der Zeile) fragt nach; auch ein Netz, das die Suche
    // nicht fand. Ist es verbunden, trennt es
    let (x, y) = knopf(einstellungen::WLAN + desktop::wlan::VERGESSEN + 5);
    f.tippen(x, y);
    bis(|| da("Forget network"), "Rückfrage");
    foto("w3_vergessen_frage");
    rueckfrage(&mut f, false);
    assert_eq!(wlan::bekannte().len(), 2);
    f.tippen(x, y);
    rueckfrage(&mut f, true);
    bis(|| wlan::bekannte() == ["Heimnetz"], "vergessen");
    // (dann kommt gleich das nächste bekannte)
    bis(|| wlan::verbunden_mit().as_deref() == Some("Heimnetz"), "mit dem nächsten verbunden");
    let (x, y) = knopf(einstellungen::WLAN + desktop::wlan::VERGESSEN);
    f.tippen(x, y);
    rueckfrage(&mut f, true);
    bis(|| wlan::bekannte().is_empty(), "vergessen");
    std::thread::sleep(Duration::from_millis(300));
    foto("w3_vergessen");

    // W3b: Die Plattform meldet einen NTP-Abgleich; „Datum & Zeit“ zeigt ihn,
    // der Schalter „Internetzeit“ wird gespeichert
    assert!(kern::zeit::ntp_an(), "Standard: Internetzeit an");
    kern::zeit::ntp_gemeldet();
    assert!(kern::zeit::ntp_gestellt_um().is_some());
    let (x, y) = knopf(seiten_knopf(Seite::Zeit));
    f.tippen(x, y);
    std::thread::sleep(Duration::from_millis(400));
    foto("w3b_zeit");
    let ntp = knopf(einstellungen::NTP);
    let ini = || desktop::konfig::nachsehen(&wurzel.join("settings/esp32os.ini")).unwrap_or_default();
    f.tippen(ntp.0, ntp.1);
    bis(|| !kern::zeit::ntp_an(), "Internetzeit aus");
    // (die Datei folgt dem Schalter kurz danach)
    bis(|| ini().contains("ntp=0"), "ntp=0 in der Datei");
    foto("w3b_zeit_aus");
    f.tippen(ntp.0, ntp.1);
    bis(|| kern::zeit::ntp_an(), "Internetzeit wieder an");
    assert!(ini().contains("ntp=1"), "{}", ini());

    // U1: System-Seite – neuere Version gefunden, installiert (simuliert)
    let (x, y) = knopf(seiten_knopf(Seite::System));
    f.tippen(x, y);
    std::thread::sleep(Duration::from_millis(300));
    // (der Server antwortet lange nicht: Die Seiten gehen trotzdem, und ein
    // zweiter Tipp sucht nicht nochmals)
    HAENGT.store(true, Relaxed);
    let (x, y) = knopf(einstellungen::UPDATE_SUCHEN);
    f.tippen(x, y);
    bis(|| LAEDT.load(Relaxed), "Suche läuft");
    f.tippen(x, y);
    let zeit = knopf(seiten_knopf(Seite::Zeit));
    f.tippen(zeit.0, zeit.1);
    bis(|| sichtbar(einstellungen::NTP).is_some(), "andere Seite während der Suche");
    assert!(LAEDT.load(Relaxed), "sucht noch");
    HAENGT.store(false, Relaxed);
    bis(|| !LAEDT.load(Relaxed), "Suche fertig");
    let (x, y) = knopf(seiten_knopf(Seite::System));
    f.tippen(x, y);
    bis(|| sichtbar(einstellungen::UPDATE_INSTALLIEREN).is_some(), "Ergebnis der Suche");
    std::thread::sleep(Duration::from_millis(500));
    foto("u1_gefunden");
    // Der Server schweigt schon, ehe das Laden anfängt: „Abbrechen“ geht
    STUMM.store(true, Relaxed);
    let (x, y) = knopf(einstellungen::UPDATE_INSTALLIEREN);
    f.tippen(x, y);
    bis(|| LAEDT.load(Relaxed), "Verbindung zum Download");
    std::thread::sleep(Duration::from_millis(600));
    f.tippen(x, y);
    std::thread::sleep(Duration::from_millis(2500));
    f.tippen(zeit.0, zeit.1);
    bis(|| sichtbar(einstellungen::NTP).is_some(), "abgebrochen, obwohl der Server schweigt");
    STUMM.store(false, Relaxed);
    bis(|| !LAEDT.load(Relaxed), "auch der Download ist zu Ende");
    let (x, y) = knopf(seiten_knopf(Seite::System));
    f.tippen(x, y);
    // mitten im Download abbrechen, dann nochmals (ein Doppeltipp auf
    // „Installieren“ bricht nicht gleich wieder ab)
    HAENGT.store(true, Relaxed);
    f.doppelt(knopf(einstellungen::UPDATE_INSTALLIEREN));
    bis(|| LAEDT.load(Relaxed), "Download läuft");
    foto("u1_laedt");
    let (x, y) = knopf(einstellungen::UPDATE_INSTALLIEREN);
    f.tippen(x, y);
    bis(|| !LAEDT.load(Relaxed), "abgebrochen");
    HAENGT.store(false, Relaxed);
    std::thread::sleep(Duration::from_millis(300));
    foto("u1_abgebrochen");
    assert!(UPDATE.get().unwrap().installiert.lock().unwrap().is_none(), "nichts installiert");
    let (x, y) = knopf(einstellungen::UPDATE_INSTALLIEREN);
    f.tippen(x, y);
    bis(|| UPDATE.get().is_some_and(|u| u.installiert.lock().unwrap().as_deref() == Some("v99.0")), "Update installiert");
    std::thread::sleep(Duration::from_millis(300));
    foto("u1_installiert");
    // Fenster zu und wieder auf: Der Neustart steht gleich da, und geladen
    // wird es nicht nochmals
    let pid = |name: &str| kern::liste().iter().find(|p| p.name == name && !p.endet).map(|p| p.pid);
    kern::beende(pid("einstellungen").expect("Einstellungen"));
    bis(|| !da("Settings"), "Einstellungen zu");
    kern::datei::starten("/sys/einstellungen", "system");
    bis(|| sichtbar(einstellungen::UPDATE_SUCHEN).is_some(), "Seite System");
    std::thread::sleep(Duration::from_millis(500));
    foto("u1_wieder_offen");
    let geladen = GELADEN.load(Relaxed);
    let (x, y) = sichtbar(einstellungen::UPDATE_INSTALLIEREN).expect("„Neu starten“ steht gleich da");
    f.tippen(x, y);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(GELADEN.load(Relaxed), geladen, "kein zweiter Download");

    // Speicher voll: Die Mitteilung führt zu den gemerkten Netzen
    desktop::wlan::nicht_gesichert(true);
    bis(|| desktop::notify::verlauf().iter().any(|m| m.titel == "Network not saved: storage is full"), "Mitteilung");
    std::thread::sleep(Duration::from_millis(700));
    foto("w3_nicht_gemerkt");
    let (x, y) = desktop::ui::knopf_holen("@notify", 2).expect("Öffnen");
    f.tippen(x, y);
    bis(|| desktop::ui::knopf_mitte("einstellungen", einstellungen::WLAN + desktop::wlan::ZEILE).is_some(), "WLAN-Seite über die Mitteilung");
    let (x, y) = knopf(seiten_knopf(Seite::System));
    f.tippen(x, y);

    // W6: Antippen der Anzeige in der Taskleiste → Schnelleinstellungen mit
    // dem verbundenen Netz (Z81)
    let (x, y) = desktop::leiste::zustand_mitte().expect("Anzeige");
    f.tippen(x, y);
    bis(|| kern::liste().iter().any(|p| p.name == "@schnell" && !p.endet), "Schnelleinstellungen");
    std::thread::sleep(Duration::from_millis(500));
    foto("w6_wlan_aus_leiste");
    // Kachel „WLAN“ → Einstellungen, Seite WLAN (ein Fenster genügt)
    let (x, y) = desktop::schnell::mitte("wlan").expect("Kachel WLAN");
    f.tippen(x, y);
    bis(|| !kern::liste().iter().any(|p| p.name == "@schnell" && !p.endet), "Schnelleinstellungen zu");
    bis(|| desktop::ui::knopf_mitte("einstellungen", einstellungen::WLAN + desktop::wlan::ZEILE).is_some(), "WLAN-Seite über die Leiste");
}

static UPDATE: std::sync::OnceLock<&'static kern::aktualisierung::Simulation> = std::sync::OnceLock::new();

/// Die Suche wartet auf Antwort; der Download steht bei 40 %, bis ihn jemand
/// abbricht.
static HAENGT: AtomicBool = AtomicBool::new(false);
/// Der Download wartet auf Antwort und fragt nicht, ob er abbrechen soll.
static STUMM: AtomicBool = AtomicBool::new(false);
static LAEDT: AtomicBool = AtomicBool::new(false);
static GELADEN: AtomicU32 = AtomicU32::new(0);

fn warten(auf: &AtomicBool) {
    while auf.load(Relaxed) {
        LAEDT.store(true, Relaxed);
        std::thread::sleep(Duration::from_millis(5));
    }
    LAEDT.store(false, Relaxed);
}

/// Reicht an die Simulation weiter (bleibt für die Prüfung greifbar).
struct UpdateWeiter(&'static kern::aktualisierung::Simulation);
impl kern::aktualisierung::Quelle for UpdateWeiter {
    fn neueste(&self) -> Result<kern::aktualisierung::Freigabe, String> {
        warten(&HAENGT);
        self.0.neueste()
    }
    fn installieren(&self, f: &kern::aktualisierung::Freigabe, p: kern::aktualisierung::Fortschritt) -> Result<(), String> {
        warten(&STUMM);
        while HAENGT.load(Relaxed) {
            LAEDT.store(true, Relaxed);
            if p(40) {
                LAEDT.store(false, Relaxed);
                return Err(kern::aktualisierung::abgebrochen());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        GELADEN.fetch_add(1, Relaxed);
        self.0.installieren(f, p)
    }
}
