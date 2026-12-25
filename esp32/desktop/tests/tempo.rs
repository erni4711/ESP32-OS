//! Z126: Tempotest der Netzwerk-Werkzeuge per Touch. Der Messdienst läuft
//! hier am PC auf 127.0.0.1 und bremst (nie im Internet): eine ganze Messung,
//! „Stopp“ mittendrin, abgelehnte Messung, Dienst nicht da.

use desktop::gesten::Gesten;
use desktop::netzwerk::{K_REITER, K_START};
use desktop::tempo::{self, Schritt};
use kern::{KernAlloc, sys};
use kolibri::ui;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddrV4, TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// Antwort-Status des Messdienstes.
static STATUS: AtomicU32 = AtomicU32::new(200);

fn bis(mut f: impl FnMut() -> bool, was: &str, sekunden: u64) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(sekunden), "Zeitüberschreitung: {was}; {:?}", tempo::zuletzt());
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Laden und Senden mit rund 24 bzw. 8 Mbit/s.
fn dienst(mut s: TcpStream) {
    let mut kopf = [0u8; 1024];
    let n = s.read(&mut kopf).unwrap_or(0);
    let kopf = String::from_utf8_lossy(&kopf[..n]).into_owned();
    if kopf.starts_with("GET /__down?bytes=") {
        assert!(kopf.contains("Host: speed.cloudflare.com") && !kopf.contains("User-Agent"));
        let st = STATUS.load(Relaxed);
        if s.write_all(format!("HTTP/1.1 {st} X\r\nContent-Length: 40000000\r\n\r\n").as_bytes()).is_err() || st != 200 {
            return;
        }
        for i in 0..4000u32 {
            // langsamer Anlauf wie bei TCP
            if s.write_all(&vec![0; if i < 40 { 10_000 } else { 30_000 }]).is_err() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    } else if kopf.starts_with("POST /__up ") {
        let mut b = vec![0u8; 10_000];
        while matches!(s.read_exact(&mut b), Ok(())) {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

struct Finger {
    g: Gesten,
    t: u64,
}

impl Finger {
    fn tippen(&mut self, id: u32) {
        let p = ui::knopf_holen("netzwerk", id).unwrap_or_else(|| panic!("kein Knopf {id}"));
        self.antippen(p);
    }
    fn antippen(&mut self, p: (i32, i32)) {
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
    std::thread::sleep(Duration::from_millis(100));
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join(format!("{name}.png")), &spatz::image::encode_png(w, h, &px));
}

fn schritt(s: Schritt) -> bool {
    tempo::zuletzt()[0] == s as u32
}

#[test]
fn tempo_per_touch() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_z126_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nstyle=glass\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    let _ = desktop::konfig::stil_setzen(0);

    let lauscher = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = lauscher.local_addr().unwrap().port();
    tempo::test_ziel_setzen(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port));
    std::thread::spawn(move || {
        for s in lauscher.incoming().flatten() {
            std::thread::spawn(move || dienst(s));
        }
    });
    assert!(kern::datei::starten("/sys/netzwerk", "") > 0);
    bis(|| ui::knopf_mitte("netzwerk", K_REITER + 4).is_some(), "Reiter Tempo", 10);
    let mut f = Finger { g: Gesten::default(), t: 1000 };
    f.tippen(K_REITER + 4);
    std::thread::sleep(Duration::from_millis(300));
    foto("z126_bereit");

    // ganze Messung
    f.tippen(K_START);
    bis(|| schritt(Schritt::Laden), "Laden", 10);
    std::thread::sleep(Duration::from_millis(4000));
    foto("z126_laedt");
    bis(|| schritt(Schritt::Senden), "Senden", 10);
    bis(|| schritt(Schritt::Fertig), "fertig", 12);
    foto("z126_fertig");
    let [_, laden, senden, ms] = tempo::zuletzt();
    // (die Pausen des Dienstes dauern unter Last länger)
    assert!((4000..26_000).contains(&laden), "Laden {laden} kbit/s");
    assert!((1500..10_000).contains(&senden), "Senden {senden} kbit/s");
    assert!((1..500).contains(&ms), "Reaktion {ms} ms");

    // im Stil „KolibriOS“
    let _ = desktop::konfig::stil_setzen(2);
    std::thread::sleep(Duration::from_millis(1200));
    foto("z126_kolibrios");
    let _ = desktop::konfig::stil_setzen(0);
    std::thread::sleep(Duration::from_millis(1200));

    // „Stopp“ beim Laden: schnell zu Ende, der Reiter bleibt bedienbar
    f.tippen(K_START);
    bis(|| schritt(Schritt::Laden), "Laden (2)", 10);
    f.tippen(K_START);
    bis(|| schritt(Schritt::Ruhe), "gestoppt", 3);

    // der Dienst lehnt ab
    STATUS.store(429, Relaxed);
    f.tippen(K_START);
    bis(|| tempo::zuletzt()[3] > 0 && schritt(Schritt::Ruhe), "abgelehnt", 10);
    std::thread::sleep(Duration::from_millis(300));
    foto("z126_abgelehnt");
    STATUS.store(200, Relaxed);

    // Kreuz während der Messung beendet das Programm
    f.tippen(K_START);
    bis(|| schritt(Schritt::Laden), "Laden (3)", 10);
    let kreuz = kern::fenster::mit_welt(|w| {
        let f = w.slots.iter().flatten().find(|s| s.name.starts_with("netzwerk"))?.fenster.as_ref()?;
        let k = f.knoepfe.iter().find(|k| k.system && k.id == 1)?;
        Some((f.x + k.x + k.w / 2, f.y + k.y + k.h / 2))
    });
    f.antippen(kreuz.expect("Kreuz"));
    bis(|| !kern::liste().iter().any(|p| p.name == "netzwerk" && !p.endet), "beendet", 5);
    assert!(kern::neue_abstuerze().is_empty());
    assert_eq!(kern::netz::anzahl(), 0, "alle Verbindungen zu");
    let _ = std::fs::remove_dir_all(&wurzel);
}
