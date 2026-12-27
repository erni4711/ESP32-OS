//! P4-Nachweis (PC): Ohne gespeicherte Einstellungen startet `@start` die
//! Ersteinrichtung. Per Touch: Deutsch, US-Tastatur, WLAN (W3: Netz wählen,
//! Passwort über die Bildschirmtastatur, erst vertippt, dann verbunden und
//! gemerkt, beim Verbinden vor und zurück; Treiber simuliert), Jahr + 1, Uhr stellen, Fertig → Werte in der ini, `setup=1`,
//! danach kein Assistent mehr.

use desktop::ersteinrichtung as ein;
use desktop::gesten::Gesten;
use kern::{KernAlloc, sys};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(5), "Zeitüberschreitung: {was}; Fenster: {:?}", sys::fenster_liste().iter().map(|f| f.titel.clone()).collect::<Vec<_>>());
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
}

fn foto(name: &str) {
    std::thread::sleep(Duration::from_millis(250));
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join(format!("{name}.png")), &spatz::image::encode_png(w, h, &px));
}

fn da(titel: &str) -> bool {
    sys::fenster_liste().iter().any(|f| f.titel == titel)
}

fn netz(ssid: &str, rssi: i32, s: kern::wlan::Sicherheit, ax: bool) -> kern::wlan::Netz {
    kern::wlan::Netz { ssid: ssid.into(), rssi, kanal: 1, sicherheit: s, ax }
}

/// „Firmware“-Faden steht: Ein Verbindungsaufbau dauert an.
static HALT: AtomicBool = AtomicBool::new(false);
static SIM: std::sync::OnceLock<&'static kern::wlan::Simulation> = std::sync::OnceLock::new();

fn sim_suchen() -> u32 {
    SIM.get().map_or(0, |s| s.suchen_zahl())
}

/// Reicht an die Simulation weiter (sie bleibt für die Prüfungen greifbar).
struct Weiter(&'static kern::wlan::Simulation);
impl kern::wlan::Treiber for Weiter {
    fn zustand(&self) -> kern::wlan::Zustand {
        self.0.zustand()
    }
    fn suchen(&self) -> Result<Vec<kern::wlan::Netz>, i32> {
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

/// Text über die Bildschirmtastatur tippen (Kleinbuchstaben).
fn tippe(f: &mut Finger, text: &str) {
    use desktop::tastatur::tastenmitte;
    bis(|| sys::tastatur_soll().0, "Tastatur erscheint");
    std::thread::sleep(Duration::from_millis(300));
    let oben = desktop::tastatur::oben();
    for c in text.chars() {
        let (ebene, x, y) = tastenmitte(c, 640).unwrap_or_else(|| panic!("keine Taste für {c}"));
        assert_eq!(ebene, "normal", "{c}");
        f.tippen(x, oben + y);
    }
}

#[test]
fn ersteinrichtung_per_touch() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_p4_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(&wurzel).unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    // WLAN wie am Board (simuliert), „Firmware“-Faden mit wache()
    let sim: &'static kern::wlan::Simulation = Box::leak(Box::new(kern::wlan::Simulation::neu(vec![
        (netz("Heimnetz", -50, kern::wlan::Sicherheit::Wpa2Wpa3, true), "sommerwind".into()),
        (netz("Gast", -66, kern::wlan::Sicherheit::Offen, false), String::new()),
        (netz("Altes WEP", -80, kern::wlan::Sicherheit::Wep, false), String::new()),
    ])));
    SIM.set(sim).ok();
    assert!(kern::wlan::treiber_setzen(Box::new(Weiter(sim))));
    std::thread::spawn(|| {
        let t0 = Instant::now();
        loop {
            if !HALT.load(Relaxed) {
                kern::wlan::wache(t0.elapsed().as_millis() as u64);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    });
    assert!(desktop::konfig::einrichtung_noetig(), "frisches System braucht die Einrichtung");
    kern::starte_name("@start").unwrap();
    bis(|| da("Welcome to ESP32-OS"), "Assistent erscheint beim ersten Start");
    std::thread::sleep(Duration::from_millis(300));
    foto("p4_sprache");
    let mut f = Finger { g: Gesten::default(), t: 1000 };
    let weiter = ein::weiter_mitte();
    let knopf = |id: u32| desktop::ui::knopf_holen("ersteinrichtung", id).unwrap_or_else(|| panic!("Knopf {id}"));

    // 1 Sprache: Deutsch
    let (x, y) = knopf(ein::SPRACHE + 1);
    f.tippen(x, y);
    bis(|| da("Willkommen bei ESP32-OS"), "Deutsch");
    f.tippen(weiter.0, weiter.1);
    // 2 Aussehen: KolibriOS und dunkel, dann zurück auf Glas und hell
    std::thread::sleep(Duration::from_millis(300));
    foto("p4_aussehen");
    let (x, y) = knopf(ein::STIL + 2);
    f.tippen(x, y);
    bis(kern::thema::oldschool, "KolibriOS");
    let (x, y) = knopf(ein::DESIGN + 1);
    f.tippen(x, y);
    bis(|| kern::dunkel::AN.load(core::sync::atomic::Ordering::Relaxed), "dunkel");
    foto("p4_aussehen_alt");
    let (x, y) = knopf(ein::DESIGN);
    f.tippen(x, y);
    let (x, y) = knopf(ein::STIL);
    f.tippen(x, y);
    bis(|| !kern::thema::oldschool() && !kern::dunkel::AN.load(core::sync::atomic::Ordering::Relaxed), "Glas, hell");
    std::thread::sleep(Duration::from_millis(400));
    f.tippen(weiter.0, weiter.1);
    // 3 Tastatur: US
    std::thread::sleep(Duration::from_millis(200));
    let (x, y) = knopf(ein::LAYOUT + 1);
    f.tippen(x, y);
    bis(|| desktop::tastatur::layout() == desktop::tastatur::Layout::Us, "US");
    foto("p4_tastatur");
    f.tippen(weiter.0, weiter.1);
    // 3 WLAN (W3): Netz wählen, Passwort über die Bildschirmtastatur
    bis(|| sim_suchen() >= 1, "WLAN-Schritt sucht Netze");
    std::thread::sleep(Duration::from_millis(400));
    foto("p4_wlan");
    // Ein langer Satz unter der Liste steht ganz da, auf zwei Zeilen
    let (x, y) = knopf(ein::WLAN + desktop::wlan::ZEILE + 2);
    f.tippen(x, y);
    foto("p4_wlan_wep");
    let (b, _, px) = sys::foto();
    let dunkel = |p: u32| (p & 0xFF) + (p >> 8 & 0xFF) + (p >> 16 & 0xFF) < 240;
    let zeilen: Vec<bool> = (weiter.1 - 18..weiter.1 + 18).map(|y| (190..440).any(|x| dunkel(px[(y * b as i32 + x) as usize]))).collect();
    assert_eq!(zeilen.windows(2).filter(|w| !w[0] && w[1]).count(), 2, "Textzeilen der Meldung");
    let (x, y) = knopf(ein::WLAN + desktop::wlan::ZEILE);
    f.tippen(x, y);
    bis(|| da("Passwort für Heimnetz"), "Passwort-Dialog");
    // vertippt: Der Dialog kommt wieder, der Text steht noch da
    let ok = (20 + 5 + 380 + 45, 48 + 3 + 21);
    tippe(&mut f, "sommerwin");
    f.tippen(ok.0, ok.1);
    bis(|| da("Falsches Passwort? Heimnetz"), "Dialog kommt wieder");
    HALT.store(true, Relaxed);
    tippe(&mut f, "d");
    f.tippen(ok.0, ok.1);
    bis(|| kern::wlan::zustand().verbindet, "verbindet");
    // solange es verbindet: „Überspringen“ und „Zurück“ gehen (erst muss die
    // Bildschirmtastatur weg sein, sie liegt über den Knöpfen)
    std::thread::sleep(Duration::from_millis(700));
    f.tippen(weiter.0, weiter.1);
    bis(|| desktop::ui::knopf_mitte("ersteinrichtung", ein::ZONE).is_some(), "Zeitzone");
    let (x, y) = knopf(ein::ZURUECK);
    f.tippen(x, y);
    bis(|| desktop::ui::knopf_mitte("ersteinrichtung", ein::WLAN + desktop::wlan::ZEILE).is_some(), "zurück beim WLAN");
    assert!(kern::wlan::zustand().verbindet, "die Verbindung läuft weiter");
    HALT.store(false, Relaxed);
    bis(|| kern::wlan::zustand().verbunden, "verbunden");
    bis(|| kern::wlan::bekannte() == ["Heimnetz"], "gemerkt");
    std::thread::sleep(Duration::from_millis(600));
    foto("p4_wlan_verbunden");
    // Z18: das WLAN hat die Uhr per NTP gestellt (hier: 5.5.2031) – der
    // Uhr-Schritt zeigt diese Zeit, nicht die beim Start gelesene
    let ntp = kern::zeit::tage_aus_datum(2031, 5, 5) * 86_400 + 9 * 3600;
    kern::zeit::unix_setzen(ntp);
    f.tippen(weiter.0, weiter.1);
    // Zeitzone: eine nach Osten und zurück (Sommer in Zürich: UTC+2)
    std::thread::sleep(Duration::from_millis(300));
    let versatz = || kern::zeit::lokal(kern::zeit::unix()) - kern::zeit::unix();
    assert_eq!(versatz(), 7200, "Zürich vorgewählt");
    foto("p4_zone");
    let (x, y) = knopf(ein::ZONE + 1);
    f.tippen(x, y);
    bis(|| versatz() == 3600, "Lagos ohne Sommerzeit");
    let (x, y) = knopf(ein::ZONE);
    f.tippen(x, y);
    bis(|| versatz() == 7200, "wieder Zürich");
    f.tippen(weiter.0, weiter.1);
    std::thread::sleep(Duration::from_millis(300));
    let jahr = |u: i64| kern::zeit::datum_aus_tagen(kern::zeit::lokal(u).div_euclid(86_400)).0;
    assert_eq!(jahr(kern::zeit::unix()), 2031);
    // „Uhr stellen“ ohne Änderung lässt die NTP-Zeit stehen
    f.tippen(weiter.0, weiter.1);
    std::thread::sleep(Duration::from_millis(300));
    let jetzt = kern::zeit::unix();
    assert!((ntp..ntp + 60).contains(&jetzt), "NTP-Zeit bleibt: {jetzt} statt {ntp}");
    // zurück zum Uhr-Schritt
    let (x, y) = knopf(ein::ZURUECK);
    f.tippen(x, y);
    // 4 Uhr: Jahr + 1, „Uhr stellen“
    let vorher = jahr(kern::zeit::unix());
    std::thread::sleep(Duration::from_millis(200));
    let (x, y) = knopf(ein::PLUS + 2);
    f.tippen(x, y);
    foto("p4_uhr");
    f.tippen(weiter.0, weiter.1);
    bis(|| jahr(kern::zeit::unix()) == vorher + 1, "Uhr gestellt");
    assert_eq!(vorher, 2031, "Uhr-Schritt zeigte die NTP-Zeit");
    // 5 Fertig
    foto("p4_fertig");
    f.tippen(weiter.0, weiter.1);
    bis(|| !da("Willkommen bei ESP32-OS"), "Assistent geschlossen");
    let ini = desktop::konfig::nachsehen(&wurzel.join("settings/esp32os.ini")).unwrap();
    for k in ["setup=1", "language=de", "keyboard=us", "timezone=zurich", "clock="] {
        assert!(ini.contains(k), "{k} in {ini}");
    }
    assert!(!desktop::konfig::einrichtung_noetig(), "nach dem Abschluss kein Assistent mehr");
    foto("p4_desktop");
}
