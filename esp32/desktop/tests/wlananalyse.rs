//! Z45: WLAN-Analyse per Touch (PC, simulierter Funkteil): Kanäle mit
//! Tipp, Liste mit Rollen, Verlauf nach mehreren Suchen, Auto-Suche aus.

use desktop::gesten::Gesten;
use desktop::ui;
use desktop::wlananalyse::{K_AUTO, K_REITER, bester_kanal, zuletzt};
use kern::wlan::{Netz, Sicherheit, Simulation, Treiber};
use kern::{KernAlloc, sys};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering::Relaxed};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn bis(mut f: impl FnMut() -> bool, was: &str, sekunden: u64) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(sekunden), "Zeitüberschreitung: {was}; zuletzt {:?}", zuletzt());
        std::thread::sleep(Duration::from_millis(10));
    }
}

struct Finger {
    g: Gesten,
    t: u64,
}

/// Signal des verbundenen Netzes (Test-Treiber).
static SIGNAL: AtomicI32 = AtomicI32::new(-50);

/// So lange dauert eine Suche (ms).
static DAUER: AtomicI32 = AtomicI32::new(0);
/// Die Suche überhört das eigene Netz.
static UEBERHOERT: AtomicBool = AtomicBool::new(false);

/// Simulation, deren Signal der Test bestimmt.
struct MitSignal(Simulation);

impl Treiber for MitSignal {
    fn zustand(&self) -> kern::wlan::Zustand {
        let mut z = self.0.zustand();
        z.rssi = SIGNAL.load(Relaxed);
        z
    }
    fn suchen(&self) -> Result<Vec<Netz>, i32> {
        std::thread::sleep(Duration::from_millis(DAUER.load(Relaxed) as u64));
        let mut n = self.0.suchen()?;
        n.retain(|n| !UEBERHOERT.load(Relaxed) || n.ssid == "Nachbar");
        Ok(n)
    }
    fn verbinden(&self, ssid: &str, passwort: &str) -> Result<(), i32> {
        self.0.verbinden(ssid, passwort)
    }
    fn trennen(&self) {
        self.0.trennen();
    }
    fn laden(&self) -> Vec<(String, String)> {
        self.0.laden()
    }
    fn sichern(&self, netze: &[(String, String)]) -> bool {
        self.0.sichern(netze)
    }
}

impl Finger {
    fn ort(&mut self, p: (i32, i32)) {
        for (d, f) in [(0, Some(p)), (60, Some(p)), (120, None), (800, None)] {
            self.g.schritt(self.t + d, [f, None]);
            std::thread::sleep(Duration::from_millis(40));
        }
        self.t += 900;
    }

    fn ziehen(&mut self, von: (i32, i32), nach: (i32, i32)) {
        for i in 0..=12 {
            let p = (von.0 + (nach.0 - von.0) * i / 12, von.1 + (nach.1 - von.1) * i / 12);
            self.g.schritt(self.t, [Some(p), None]);
            self.t += 25;
            std::thread::sleep(Duration::from_millis(25));
        }
        self.g.schritt(self.t, [None, None]);
        self.t += 700;
        std::thread::sleep(Duration::from_millis(100));
    }

    /// Mit dem Finger ziehen.
    fn wischen(&mut self, x: i32, von: i32, nach: i32) {
        for i in 0..=10 {
            self.g.schritt(self.t, [Some((x, von + (nach - von) * i / 10)), None]);
            self.t += 25;
            std::thread::sleep(Duration::from_millis(8));
        }
        self.g.schritt(self.t, [None, None]);
        self.t += 700;
        std::thread::sleep(Duration::from_millis(60));
        self.g.schritt(self.t, [None, None]);
        std::thread::sleep(Duration::from_millis(150));
    }

    /// Tipp auf den Knopf `id`.
    fn tippen(&mut self, id: u32) {
        let p = ui::knopf_holen("wlananalyse", id).unwrap_or_else(|| panic!("kein Knopf {id}; {}", zuletzt()));
        self.g.schritt(self.t, [Some(p), None]);
        std::thread::sleep(Duration::from_millis(5));
        self.t += 80;
        self.g.schritt(self.t, [None, None]);
        std::thread::sleep(Duration::from_millis(40));
        self.t += 700;
        self.g.schritt(self.t, [None, None]);
        std::thread::sleep(Duration::from_millis(150));
    }
}

/// Punkt der Karte auf dem Bildschirm (Arbeitsbereich: Rand 5, Kopf 48).
fn karte(x: i32, y: i32) -> (i32, i32) {
    use desktop::{breites_fenster, wlananalyse::FY, wlankarte::flaeche};
    (breites_fenster().0 + 5 + flaeche().0 + x, FY + 48 + flaeche().1 + y)
}

fn foto(name: &str) {
    std::thread::sleep(Duration::from_millis(300));
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join(format!("{name}.png")), &spatz::image::encode_png(w, h, &px));
}

fn netz(ssid: &str, rssi: i32, kanal: u8, sicherheit: Sicherheit, ax: bool) -> Netz {
    Netz { ssid: ssid.into(), rssi, kanal, sicherheit, ax }
}

fn wert(feld: &str) -> String {
    let z = zuletzt();
    z.split(", ").find_map(|s| s.strip_prefix(feld).map(|v| v.trim().to_string())).unwrap_or_default()
}

#[test]
fn wlananalyse_per_touch() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_wlananalyse_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nlanguage=de\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    // Umgebung: zwei Zugangspunkte „Zuhause“, ein verstecktes Netz, ein
    // unsicheres (WPA) und ein offenes
    let netze = vec![
        netz("Zuhause", -48, 6, Sicherheit::Wpa3, true),
        netz("Drucker-4F2A", -60, 11, Sicherheit::Wpa2, false),
        netz("Nachbar", -67, 1, Sicherheit::Wpa2, true),
        netz("Zuhause", -70, 6, Sicherheit::Wpa3, true),
        netz("Café Gast", -72, 11, Sicherheit::Offen, false),
        netz("", -75, 3, Sicherheit::Wpa2, false),
        netz("Büro", -80, 6, Sicherheit::Wpa2Wpa3, false),
        netz("Laden", -88, 9, Sicherheit::Wpa, false),
    ];
    let tipp = bester_kanal(&netze);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    // Board (20.12.): gleich nach dem Start ist der Funkteil noch nicht da –
    // die App wartet und sucht, sobald er bereit ist
    kern::starte_name("wlananalyse").unwrap();
    bis(|| wert("Auto") == "an", "offen", 10);
    std::thread::sleep(Duration::from_millis(1000));
    assert_eq!(wert("Suchen"), "0", "ohne Funkteil keine Suche");
    assert_eq!(wert("Auto"), "an", "wartet weiter");
    assert!(kern::wlan::treiber_setzen(Box::new(MitSignal(Simulation::neu(netze.into_iter().map(|n| (n, "geheim".to_string())).collect())))));
    bis(|| wert("Suchen") == "1", "erste Suche, sobald der Funkteil da ist", 10);
    assert_eq!(wert("Netze"), "8", "alle Funde, auch versteckt und doppelt");
    assert_eq!(wert("Tipp"), tipp.to_string());
    assert_eq!(tipp, 1, "1 ist am ruhigsten (6 und 11 belegt)");
    foto("z45_kanaele");

    let mut f = Finger { g: Gesten::default(), t: 1000 };
    let reiter = |i: u32| K_REITER + i;
    f.tippen(reiter(1));
    bis(|| wert("Reiter") == "1", "Liste", 5);
    foto("z45_liste");
    assert_eq!(wert("oben"), "0");
    f.wischen(300, 270, 90);
    bis(|| wert("oben") == "3", "bis ans Ende gerollt (8 Netze, gut 4 Zeilen)", 5);
    f.wischen(300, 150, 300);
    bis(|| wert("oben") == "0", "zurück an den Anfang", 5);

    f.tippen(reiter(2));
    bis(|| wert("Reiter") == "2", "Verlauf", 5);
    bis(|| wert("Suchen").parse::<u32>().unwrap_or(0) >= 3, "Auto-Suche alle 5 s", 20);
    foto("z45_verlauf");

    f.tippen(K_AUTO);
    bis(|| wert("Auto") == "aus", "Auto-Suche aus", 5);
    let s = wert("Suchen");
    std::thread::sleep(Duration::from_millis(6000));
    assert_eq!(wert("Suchen"), s, "angehalten: keine weitere Suche");
    f.tippen(K_AUTO);
    bis(|| wert("Auto") == "an" && wert("Suchen") != s, "wieder an: sucht sofort", 10);
    // Am Gerät dauert eine Suche Sekunden: So lange bleibt alles bedienbar
    f.tippen(K_AUTO);
    bis(|| wert("Auto") == "aus", "Auto-Suche aus", 5);
    let s = wert("Suchen");
    DAUER.store(4000, Relaxed);
    f.tippen(K_AUTO);
    bis(|| wert("Auto") == "an", "sucht", 5);
    for r in [0, 1, 2] {
        f.tippen(reiter(r));
        bis(|| wert("Reiter") == r.to_string(), "Reiter während der Suche", 2);
    }
    assert_eq!(wert("Suchen"), s, "die Reiter wechselten während der Suche");
    DAUER.store(0, Relaxed);
    bis(|| wert("Suchen") != s, "Ergebnis kommt nach", 10);

    // Z88 Karte: Wände ziehen, antippen misst, „Zurück“ und „Neu“
    use desktop::wlankarte::{K_NEU, K_ZURUECK};
    let datei = wurzel.join("settings/wlankarte.txt");
    f.tippen(reiter(3));
    bis(|| wert("Reiter") == "3", "Karte", 5);
    let suchen = wert("Suchen");
    let ist = |p: u32, w: u32| desktop::wlankarte::gezeichnet() == (p, w);
    f.ort(karte(100, 80));
    std::thread::sleep(Duration::from_millis(400));
    assert!(ist(0, 0), "ohne WLAN keine Messung: {}", zuletzt());
    // Faden der Firmware: führt den Zustand nach
    std::thread::spawn(|| {
        let t = Instant::now();
        loop {
            kern::wlan::wache(t.elapsed().as_millis() as u64);
            std::thread::sleep(Duration::from_millis(100));
        }
    });
    kern::wlan::verbinden("Zuhause", "geheim", false).unwrap();
    bis(|| kern::wlan::zustand().verbunden, "verbunden", 10);
    // Das Farbfeld bleibt auch in der Ecke auf der runden Karte
    let ecke = || {
        std::thread::sleep(Duration::from_millis(300));
        let (w, _, px) = sys::foto();
        let (x, y) = karte(0, 0);
        let g = |v: i32| kern::mass::punkte(v) as usize;
        [(7, 1), (5, 2), (1, 7), (12, 12)].map(|(i, j)| px[g(y + j) * w + g(x + i)])
    };
    let leer = ecke();
    SIGNAL.store(-42, Relaxed);
    f.ort(karte(24, 24));
    bis(|| ist(1, 0), "in der Ecke gemessen", 20);
    let voll = ecke();
    assert!(voll[..3] == leer[..3] && voll[3] != leer[3], "Farbe neben der Karte: {leer:X?} {voll:X?}");
    f.tippen(K_ZURUECK);
    bis(|| ist(0, 0), "Ecke wieder leer", 5);
    for (i, (von, nach)) in [((20, 20), (540, 22)), ((540, 20), (541, 150)), ((300, 20), (300, 110)), ((20, 22), (21, 150)), ((20, 150), (540, 150))].into_iter().enumerate() {
        f.ziehen(karte(von.0, von.1), karte(nach.0, nach.1));
        bis(|| ist(0, i as u32 + 1), "Wand", 20);
    }
    for (i, (x, y, r)) in [(80, 60, -42), (200, 110, -55), (260, 50, -61), (350, 60, -70), (430, 120, -79), (500, 60, -86)].into_iter().enumerate() {
        SIGNAL.store(r, Relaxed);
        f.ort(karte(x, y));
        bis(|| ist(i as u32 + 1, 5), "gemessen", 20);
    }
    let text = std::fs::read_to_string(&datei).unwrap();
    assert!(text.contains("p 80 60 -42") && text.contains("p 500 60 -86"), "{text}");
    assert!(text.contains("w 20 21 540 21"), "gerade Wand: {text}");
    assert_eq!(wert("Suchen"), suchen, "keine Suche während der Karte");
    foto("z88_karte");
    f.tippen(K_ZURUECK);
    bis(|| ist(5, 5), "letzter Punkt weg", 5);
    f.tippen(K_NEU);
    bis(|| ist(0, 0), "leer", 5);
    f.tippen(K_ZURUECK);
    bis(|| ist(5, 5), "wieder da", 5);
    // schliessen und öffnen: gespeichert
    kern::liste().iter().filter(|p| p.name == "wlananalyse").for_each(|p| {
        kern::beende(p.pid);
    });
    std::thread::sleep(Duration::from_millis(500));
    kern::starte_name("wlananalyse").unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    f.tippen(reiter(3));
    bis(|| ist(5, 5), "gespeicherte Karte", 5);
    // Lange, krumme Wände: Die Datei wird nie länger, als die Karte liest –
    // der Rest wäre mit der nächsten Änderung weg
    kern::liste().iter().filter(|p| p.name == "wlananalyse").for_each(|p| {
        kern::beende(p.pid);
    });
    std::thread::sleep(Duration::from_millis(500));
    let wand: String = (0..145).map(|i| format!(" {} {}", 100 + i * 3, 100 + i % 7)).collect();
    std::fs::write(&datei, (0..26).map(|_| format!("w{wand}\n")).collect::<String>()).unwrap();
    kern::starte_name("wlananalyse").unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    f.tippen(reiter(3));
    bis(|| ist(0, 26), "lange Karte", 5);
    let vorher = std::fs::read_to_string(&datei).unwrap();
    f.ziehen(karte(20, 20), karte(540, 22));
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(std::fs::read_to_string(&datei).unwrap(), vorher, "voll: bleibt, wie sie ist");
    f.tippen(K_ZURUECK);
    bis(|| ist(0, 25), "eine Wand weg", 5);
    f.ziehen(karte(20, 20), karte(540, 22));
    bis(|| ist(0, 26), "Platz für eine", 5);
    let text = std::fs::read_to_string(&datei).unwrap();
    assert_eq!(text.lines().filter(|z| **z == format!("w{wand}")).count(), 25);
    // Das Netz, mit dem das Gerät verbunden ist, gibt es sicher
    UEBERHOERT.store(true, Relaxed);
    f.tippen(reiter(0));
    bis(|| wert("Netze") == "2", "das eigene Netz steht dabei", 10);
}
