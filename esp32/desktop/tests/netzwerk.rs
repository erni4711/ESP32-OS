//! Z46: Netzwerk-Werkzeuge per Touch (PC, nur 127.0.0.x – nie das echte
//! Netz): Info ohne und mit WLAN, Ping, Gerätesuche mit Rollen, Antippen
//! eines Geräts prüft seine Ports.

use desktop::gesten::Gesten;
use desktop::netzwerk::{K_GERAET, K_REITER, K_START, K_WLAN, K_ZIEL, PRUEF_PORT, ZUSATZ_PORT, test_bereich_setzen, zuletzt};
use desktop::ui;
use kern::wlan::{Netz, Sicherheit, Simulation, Treiber, Zustand};
use kern::{KernAlloc, sys};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// Wie die Simulation, auf Wunsch mit einem Router an anderer Adresse.
struct Anderswo(Simulation);
static ANDERSWO: AtomicBool = AtomicBool::new(false);

impl Treiber for Anderswo {
    fn zustand(&self) -> Zustand {
        let mut z = self.0.zustand();
        if z.verbunden && ANDERSWO.load(Ordering::Relaxed) {
            z.gateway = [192, 168, 178, 1];
        }
        z
    }
    fn suchen(&self) -> Result<Vec<Netz>, i32> {
        self.0.suchen()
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

impl Finger {
    /// Tipp auf den Knopf `id` (rollt dorthin).
    fn tippen(&mut self, id: u32) {
        let p = ui::knopf_holen("netzwerk", id).unwrap_or_else(|| panic!("kein Knopf {id}; {}", zuletzt()));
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

fn foto(name: &str) {
    std::thread::sleep(Duration::from_millis(300));
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join(format!("{name}.png")), &spatz::image::encode_png(w, h, &px));
}

fn wert(feld: &str) -> String {
    zuletzt().split(", ").find_map(|s| s.strip_prefix(feld).map(|v| v.trim().to_string())).unwrap_or_default()
}

#[test]
fn netzwerk_per_touch() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_netzwerk_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nlanguage=de\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    // eigener Dienst auf 127.0.0.1 (Ping, Gerät und offener Port)
    let dienst = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = dienst.local_addr().unwrap().port();
    PRUEF_PORT.store(port, Ordering::Relaxed);
    ZUSATZ_PORT.store(port, Ordering::Relaxed);
    test_bereich_setzen([127, 0, 0, 1], 3);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    assert!(kern::datei::starten("/sys/netzwerk", "127.0.0.1") > 0);
    bis(|| wert("Reiter") == "0", "offen", 10);
    assert_eq!(wert("Ziel"), "127.0.0.1", "Ziel aus dem Argument");
    // ohne WLAN: Weg zu den Einstellungen
    bis(|| ui::knopf_mitte("netzwerk", K_WLAN).is_some(), "„WLAN einrichten“", 5);
    assert!(ui::knopf_mitte("netzwerk", K_ZIEL).is_none(), "kein Ziel bei Info");
    foto("z46_info");
    // das WLAN kommt dazu: Die Seite zeigt es von selbst
    let netz = Netz { ssid: "Zuhause".into(), rssi: -48, kanal: 6, sicherheit: Sicherheit::Wpa3, ax: true };
    assert!(kern::wlan::treiber_setzen(Box::new(Anderswo(Simulation::neu(vec![(netz, "geheim".into())])))));
    kern::wlan::verbinden("Zuhause", "geheim", false).unwrap();
    let t0 = Instant::now();
    bis(
        || {
            let _ = kern::wlan::wache(t0.elapsed().as_millis() as u64);
            ui::knopf_mitte("netzwerk", K_WLAN).is_none() && ui::knopf_mitte("netzwerk", K_START).is_some()
        },
        "verbunden",
        10,
    );
    foto("z46_info_wlan");

    let mut f = Finger { g: Gesten::default(), t: 1000 };
    let reiter = |i: u32| K_REITER + i;
    f.tippen(reiter(1));
    bis(|| wert("Reiter") == "1", "Ping", 5);
    f.tippen(K_START);
    bis(|| wert("Ping") == "10/10", "zehn Antworten", 30);
    foto("z46_ping");

    f.tippen(reiter(2));
    bis(|| wert("Reiter") == "2", "Geräte", 5);
    f.tippen(K_START);
    bis(|| wert("Geräte") == "127.0.0.1", "ein Gerät (nur 127.0.0.1 lauscht)", 30);
    foto("z46_geraete");

    // Gerät antippen: Ports dieses Geräts
    f.tippen(K_GERAET);
    bis(|| wert("Reiter") == "3", "Ports", 5);
    bis(|| wert("Offen").split(' ').any(|p| p == port.to_string()), "eigener Port offen", 30);
    std::thread::sleep(Duration::from_millis(9000));
    foto("z46_ports");
    drop(dienst);

    // mehr Geräte als Platz: Die Liste rollt, auch die letzte Zeile geht
    let dienst = std::net::TcpListener::bind(("0.0.0.0", port)).unwrap();
    test_bereich_setzen([127, 0, 0, 1], 9);
    f.tippen(reiter(2));
    bis(|| wert("Reiter") == "2", "Geräte", 5);
    f.tippen(K_START);
    bis(|| ui::knopf_mitte("netzwerk", K_GERAET + 3).is_some(), "neun Geräte", 30);
    std::thread::sleep(Duration::from_millis(1000));
    assert!(ui::knopf_mitte("netzwerk", K_GERAET + 8).is_none(), "letzte Zeile noch nicht zu sehen");
    f.tippen(K_GERAET + 8);
    bis(|| wert("Reiter") == "3" && wert("Ziel") == "127.0.0.9", "Ports des letzten Geräts", 5);
    // „Stopp“ hält die Portprüfung an, die Eingabe ersetzt das ganze Ziel
    f.tippen(K_START);
    f.tippen(K_ZIEL);
    bis(|| sys::tastatur_soll().0, "Dialog mit Tastatur", 5);
    std::thread::sleep(Duration::from_millis(300));
    for c in "127.0.0.1".chars() {
        sys::eingabe::taste(u32::from(c as u8) << 8);
    }
    std::thread::sleep(Duration::from_millis(200));
    f.tippen(2);
    bis(|| wert("Ziel") == "127.0.0.1", "ganz ersetzt", 5);
    drop(dienst);

    // Eine Suche, bei der niemand antwortet: „Stopp“ und jeder andere Knopf
    // halten sie an, was gefunden ist, bleibt
    let dienst = std::net::TcpListener::bind(("127.0.0.1", port)).unwrap();
    test_bereich_setzen([127, 0, 0, 1], 200);
    f.tippen(reiter(2));
    bis(|| wert("Reiter") == "2", "Geräte", 5);
    f.tippen(K_START);
    bis(|| wert("Geräte") == "127.0.0.1", "das eigene gefunden", 5);
    foto("netzwerk_suche_stopp");
    f.tippen(K_START);
    std::thread::sleep(Duration::from_millis(500));
    f.tippen(K_START);
    bis(|| wert("Geräte") == "127.0.0.1", "nochmals gesucht", 5);
    f.tippen(reiter(0));
    bis(|| wert("Reiter") == "0", "ein anderer Reiter gilt sofort", 2);
    f.tippen(reiter(2));
    bis(|| wert("Reiter") == "2" && wert("Geräte") == "127.0.0.1", "der Fund ist noch da", 5);
    f.tippen(K_START);
    bis(|| wert("Geräte") == "127.0.0.1", "läuft wieder", 5);
    f.tippen(K_GERAET);
    bis(|| wert("Reiter") == "3" && wert("Ziel") == "127.0.0.1", "der Fund geht schon während der Suche", 2);
    drop(dienst);

    // Niemand da: kein „0 ms“, kein „zu“
    f.tippen(reiter(1));
    bis(|| wert("Reiter") == "1", "Ping", 5);
    f.tippen(K_START);
    bis(|| wert("Ping") == "0/10", "keine Antwort", 30);
    std::thread::sleep(Duration::from_millis(400));
    foto("netzwerk_ping_still");
    kern::wlan::trennen();
    bis(|| { let _ = kern::wlan::wache(t0.elapsed().as_millis() as u64); !kern::wlan::zustand().verbunden }, "ohne WLAN", 10);
    f.tippen(K_ZIEL);
    bis(|| sys::tastatur_soll().0, "Dialog mit Tastatur", 5);
    std::thread::sleep(Duration::from_millis(300));
    for c in "10.0.0.5".chars() {
        sys::eingabe::taste(u32::from(c as u8) << 8);
    }
    std::thread::sleep(Duration::from_millis(200));
    f.tippen(2);
    bis(|| wert("Ziel") == "10.0.0.5", "neues Ziel", 5);
    f.tippen(reiter(3));
    bis(|| wert("Reiter") == "3", "Ports", 5);
    f.tippen(K_START);
    std::thread::sleep(Duration::from_millis(500));
    foto("netzwerk_ports_ohne_wlan");

    // Ohne WLAN geöffnet und dann verbunden: Das Ziel ist der Router, und die
    // Meldung von vorhin geht weg
    let pid = kern::liste().iter().find(|p| p.name == "netzwerk").map(|p| p.pid).unwrap();
    kern::zwangsbeenden(pid, 2000);
    assert!(kern::datei::starten("/sys/netzwerk", "") > 0);
    bis(|| wert("Reiter") == "0" && wert("Ziel") == "192.168.1.1", "neu offen", 10);
    f.tippen(reiter(1));
    bis(|| wert("Reiter") == "1", "Ping", 5);
    let seite = || sys::foto().2[640 * 90..640 * 300].to_vec();
    let vorher = seite();
    f.tippen(K_START);
    std::thread::sleep(Duration::from_millis(500));
    assert!(seite() != vorher, "sagt, dass das WLAN fehlt");
    ANDERSWO.store(true, Ordering::Relaxed);
    kern::wlan::verbinden("Zuhause", "geheim", false).unwrap();
    bis(
        || {
            let _ = kern::wlan::wache(t0.elapsed().as_millis() as u64);
            wert("Ziel") == "192.168.178.1"
        },
        "der Router ist das Ziel",
        10,
    );
    std::thread::sleep(Duration::from_millis(300));
    // und steht ganz im Feld: rechts vor dem Stift ist noch Platz
    let breit = |s| kern::glatt::breite(kern::glatt::Stil::Klein, s);
    assert!(breit("192.168.178.255") <= 110, "{}", breit("192.168.178.255"));
}
