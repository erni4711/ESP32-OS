//! W3-Nachweis (PC): WLAN in den Einstellungen per Touch – Netze suchen
//! (Liste mit Signal, Sicherheit, Wi-Fi 6, Blättern), unsicheres Netz
//! abgelehnt, falsches Passwort, Passwort über die Bildschirmtastatur,
//! verbunden und gemerkt, Vergessen, Trennen; W3b: Internetzeit in
//! „Datum & Zeit“ (Status nach NTP-Abgleich, ein/aus gespeichert); W6:
//! Antippen der WLAN-Anzeige öffnet die Schnelleinstellungen; U1: System-Seite
//! (Update suchen und installieren, Quelle simuliert). Treiber ist
//! `kern::wlan::Simulation`; die Rolle der Firmware (`wache` alle 100 ms)
//! übernimmt ein Faden.

use desktop::einstellungen::{self, Seite, seiten_knopf};
use desktop::gesten::Gesten;
use desktop::tastatur::tastenmitte;
use kern::wlan::{self, Netz, Sicherheit, Simulation};
use kern::{KernAlloc, sys};
use std::path::Path;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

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

fn netz(ssid: &str, rssi: i32, s: Sicherheit, ax: bool) -> Netz {
    Netz { ssid: ssid.into(), rssi, kanal: 6, sicherheit: s, ax }
}

#[test]
fn wlan_in_den_einstellungen_per_touch() {
    let wurzel = std::env::temp_dir().join("esp32os_w3_test");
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
        (netz("Buero", -86, Sicherheit::Wpa3, true), "y".into()),
    ]);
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
            wlan::wache(t0.elapsed().as_millis() as u64);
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
    let (x, y) = zeile(3);
    f.tippen(x, y);
    std::thread::sleep(Duration::from_millis(300));
    assert!(!da("Password for Altes WEP"), "WEP wird nicht angeboten");
    foto("w3_wep");

    // Falsches Passwort: nicht verbunden, Hinweis, nicht gemerkt
    let (x, y) = zeile(0);
    f.tippen(x, y);
    bis(|| da("Password for Heimnetz"), "Passwort-Dialog");
    tippe(&mut f, "falsch");
    f.tippen(OK.0, OK.1);
    bis(|| !da("Password for Heimnetz"), "Dialog zu");
    bis(|| wlan::zustand().grund == 15 && !wlan::zustand().verbindet, "Verbindung abgelehnt");
    std::thread::sleep(Duration::from_millis(300));
    foto("w3_falsch");
    assert!(!wlan::zustand().verbunden);
    assert!(wlan::bekannte().is_empty(), "falsches Passwort nicht gemerkt");

    // Richtiges Passwort über die Bildschirmtastatur → verbunden, gemerkt
    f.tippen(x, y);
    bis(|| da("Password for Heimnetz"), "Passwort-Dialog 2");
    tippe(&mut f, "sommerwind");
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

    // Vergessen („x“ in der Zeile)
    let (x, y) = knopf(einstellungen::WLAN + desktop::wlan::VERGESSEN);
    f.tippen(x, y);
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
    let (x, y) = knopf(einstellungen::UPDATE_SUCHEN);
    f.tippen(x, y);
    std::thread::sleep(Duration::from_millis(500));
    foto("u1_gefunden");
    let (x, y) = knopf(einstellungen::UPDATE_INSTALLIEREN);
    f.tippen(x, y);
    bis(|| UPDATE.get().is_some_and(|u| u.installiert.lock().unwrap().as_deref() == Some("v99.0")), "Update installiert");
    std::thread::sleep(Duration::from_millis(300));
    foto("u1_installiert");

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

/// Reicht an die Simulation weiter (bleibt für die Prüfung greifbar).
struct UpdateWeiter(&'static kern::aktualisierung::Simulation);
impl kern::aktualisierung::Quelle for UpdateWeiter {
    fn neueste(&self) -> Result<kern::aktualisierung::Freigabe, String> {
        self.0.neueste()
    }
    fn installieren(&self, f: &kern::aktualisierung::Freigabe, p: &mut dyn FnMut(u32)) -> Result<(), String> {
        self.0.installieren(f, p)
    }
}
