//! Z164: Dateien über WLAN – neuer Ordner, Umbenennen und Löschen im Browser.
//! Umbenennen und Löschen gehen erst, wenn es am Gerät erlaubt wurde;
//! Gelöschtes liegt im Papierkorb; der Papierkorb selbst, fremde Pfade und
//! belegte Namen werden abgewiesen.

use desktop::dateiserver::{self, K_AENDERN};
use desktop::gesten::Gesten;
use kern::{KernAlloc, sys};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(10), "Zeitüberschreitung: {was}; {}", dateiserver::stand());
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn foto(name: &str) {
    std::thread::sleep(Duration::from_millis(400));
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join(format!("{name}.png")), &spatz::image::encode_png(w, h, &px));
}

/// (Status, Inhalt)
fn http(port: u16, methode: &str, pfad: &str) -> (u32, String) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).expect("Verbindung");
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    s.write_all(format!("{methode} {pfad} HTTP/1.1\r\nHost: x\r\nContent-Length: 0\r\n\r\n").as_bytes()).unwrap();
    let mut v = Vec::new();
    let _ = s.read_to_end(&mut v);
    let v = String::from_utf8_lossy(&v).into_owned();
    let (kopf, inhalt) = v.split_once("\r\n\r\n").expect("Kopf");
    (kopf.split(' ').nth(1).and_then(|s| s.parse().ok()).unwrap_or(0), inhalt.to_string())
}

#[test]
fn anlegen_umbenennen_loeschen() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_z164_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    let sd = wurzel.join("sd");
    std::fs::create_dir_all(wurzel.join("sys/settings")).unwrap();
    std::fs::create_dir_all(sd.join("ESP32-OS")).unwrap();
    std::fs::create_dir_all(sd.join("Fotos/alt")).unwrap();
    std::fs::write(wurzel.join("sys/settings/esp32os.ini"), "[system]\nsetup=1\nwidgets=0\n").unwrap();
    for n in ["a.txt", "b.txt", "Fotos/alt/bild.jpg", "x \"y\" & <z>.txt"] {
        // (Windows kennt keine Anführungszeichen in Namen)
        let n = if cfg!(windows) { n.replace(['"', '<', '>'], "'") } else { n.to_string() };
        std::fs::write(sd.join(n), "Inhalt").unwrap();
    }
    // Z172: ein Ordner, wie ihn eine Kamera füllt
    std::fs::create_dir_all(sd.join("Viele")).unwrap();
    for i in 0..1500 {
        std::fs::write(sd.join(format!("Viele/IMG_20261224_{i:06}.jpg")), "x").unwrap();
    }
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel.join("sys"));
    kern::datei::einhaengen("/rd/1", &wurzel.join("sys"));
    kern::datei::einhaengen("/sd0/1", &sd);
    kern::starte_name("@taskbar").unwrap();
    let port = std::net::TcpListener::bind("0.0.0.0:48081").or_else(|_| std::net::TcpListener::bind("127.0.0.1:0")).unwrap().local_addr().unwrap().port();
    dateiserver::FESTER_SCHLUESSEL.store(true, Relaxed);
    dateiserver::TEST_PORT.store(u32::from(port), Relaxed);
    dateiserver::TEST_IP.store(u32::from(std::net::Ipv4Addr::new(192, 168, 1, 50)), Relaxed);
    kern::starte_name("dateiserver").unwrap();
    bis(|| !dateiserver::schluessel().is_empty() && desktop::ui::knopf_mitte("dateiserver", K_AENDERN).is_some(), "Server läuft");
    let k = dateiserver::schluessel();
    let tu = |was: &str| http(port, "POST", &format!("/{k}/{was}")).0;
    let seite = |d: &str| http(port, "GET", &format!("/{k}/?d={d}")).1;

    // aus: nichts davon auf der Seite, und der Server lehnt es ab
    foto("z164_aus");
    assert!(!seite("").contains("weg(this)"), "ohne Erlaubnis keine Knöpfe");
    assert_eq!((tu("n?p=a.txt&n=c.txt"), tu("l?p=a.txt")), (403, 403));
    assert!(sd.join("a.txt").exists());
    // neuer Ordner geht immer, wie das Hochladen
    assert_eq!((tu("o?d=Fotos&n=Sommer%20%C3%BC"), tu("o?d=Fotos&n=alt"), tu("o?d=&n=a/b"), tu("o?d=..&n=c")), (200, 409, 400, 400));
    assert!(sd.join("Fotos/Sommer ü").is_dir());

    // Der Papierkorb gehört dem Gerät, auch bevor es ihn gibt: nichts hinein
    // (eine gefälschte Herkunft führte beim Wiederherstellen nach /sys), nichts
    // an seine Stelle
    let hoch = |was: &str| http(port, "PUT", &format!("/{k}/{was}")).0;
    std::fs::write(sd.join("ESP32-OS/liesmich.txt"), "x").unwrap();
    assert_eq!((tu("o?d=ESP32-OS&n=Papierkorb"), tu("o?d=ESP32-OS&n=papierkorb."), hoch("u?d=ESP32-OS&n=Papierkorb"), hoch("u?d=ESP32-OS&n=Papierkorb.")), (403, 400, 403, 403));
    assert_eq!((hoch("u?d=ESP32-OS&n=foto.jpg"), hoch("u?d=ESP32-OS.&n=foto.jpg"), hoch("u?d=fehlt&n=foto.jpg")), (200, 404, 404));

    // am Gerät erlauben
    let mut g = Gesten::default();
    let mut t = 1000u64;
    let mut tippen = |(x, y): (i32, i32)| {
        for d in [0, 50] {
            g.schritt(t + d, [Some((x, y)), None]);
        }
        g.schritt(t + 130, [None, None]);
        g.schritt(t + 230, [None, None]);
        t += 900;
        std::thread::sleep(Duration::from_millis(200));
    };
    let schalter = || desktop::ui::knopf_holen("dateiserver", K_AENDERN).expect("Schalter");
    tippen(schalter());
    bis(|| seite("").contains("weg(this)"), "erlaubt");
    foto("z164_an");
    // Z172: die ganze Liste, auch wenn sie nicht in den Speicher des Programms passt
    let s = seite("Viele");
    assert_eq!((s.matches("weg(this)").count(), s.ends_with("</html>")), (1500, true), "{} Byte", s.len());
    let s = seite("");
    assert!(s.contains("data-n=\"a.txt\"") && s.contains("recycle bin"), "{s}");
    // solange etwas hochlädt, lädt kein Knopf die Seite neu (die übrigen Dateien
    // kämen nie an); ohne Auswahl öffnet „Upload“ die Auswahl
    assert!(s.contains("sperren(1)") && s.contains("k.disabled=a;onbeforeunload=") && s.contains("getElementById('f').click()"), "{s}");
    // Beim Rollen liegen Stift und Papierkorb der Zeilen unter dem Feld zum
    // Hochladen, nicht auf dessen Knöpfen
    let ebene = |regel: &str| {
        let r = s.split_once(regel).expect(regel).1.split_once('}').unwrap().0;
        r.split_once("z-index:").expect(regel).1.split(';').next().unwrap().parse::<u32>().unwrap()
    };
    assert!(ebene(".b{position:sticky") > ebene("li button{"));
    if let Ok(ziel) = std::env::var("Z164_SEITE") {
        std::fs::write(ziel, &s).unwrap();
    }

    // auch im alten Stil passt der Schalter ins Fenster
    let stil = kern::thema::STIL.swap(kern::thema::OLDSCHOOL, Relaxed);
    sys::alle_neu_zeichnen();
    foto("z164_alt");
    kern::thema::STIL.store(stil, Relaxed);
    sys::alle_neu_zeichnen();

    // Umbenennen
    assert_eq!((tu("n?p=ESP32-OS/liesmich.txt&n=Papierkorb"), tu("n?p=ESP32-OS/liesmich.txt&n=Papierkorb.")), (403, 400));
    assert_eq!((tu("n?p=a.txt&n=b.txt"), tu("n?p=a.txt&n=../c.txt"), tu("n?p=fehlt&n=c"), tu("n?p=&n=c"), tu("n?p=../sys/settings&n=c")), (409, 400, 404, 400, 400));
    assert_eq!((tu("n?p=a.txt&n=Neu%20%C3%BC.txt"), tu("n?p=Fotos/alt&n=neu")), (200, 200));
    assert!(sd.join("Neu ü.txt").exists() && !sd.join("a.txt").exists() && sd.join("Fotos/neu/bild.jpg").exists());
    // nur anders gross geschrieben: dieselbe Datei
    assert_eq!(tu("n?p=b.txt&n=B.txt"), 200);

    // Löschen: in den Papierkorb, mit Herkunft
    assert_eq!((tu("l?p=B.txt"), tu("l?p=Fotos/neu"), tu("l?p=B.txt")), (200, 200, 404));
    let korb = desktop::dateimanager::papierkorb_von("/sd0/1/x").unwrap();
    assert!(!sd.join("B.txt").exists() && sd.join("ESP32-OS").join(desktop::dateimanager::KORB).join("neu/bild.jpg").exists());
    assert_eq!(desktop::dateimanager::wiederherstellen(&korb, "neu").unwrap(), "/sd0/1/Fotos/neu");
    foto("z164_geloescht");
    // der Papierkorb und was ihn enthält bleibt, auch anders geschrieben
    for p in ["ESP32-OS", "esp32-os/papierkorb", "ESP32-OS/Papierkorb/B.txt", "./ESP32-OS//Papierkorb/.herkunft"] {
        assert_eq!((tu(&format!("l?p={p}")), tu(&format!("n?p={p}&n=q"))), (403, 403), "{p}");
    }
    assert_eq!((hoch("u?d=ESP32-OS/Papierkorb&n=.herkunft"), hoch("u?d=esp32-os/papierkorb&n=x")), (403, 403));
    // so findet das Dateisystem den Ordner auch, die Prüfung des Namens nicht
    for p in ["ESP32-OS.", "ESP32-OS./Papierkorb"] {
        assert_eq!((tu(&format!("l?p={p}")), tu(&format!("n?p={p}&n=q"))), (404, 404), "{p}");
    }
    assert!(sd.join("ESP32-OS").join(desktop::dateimanager::KORB).is_dir());
    assert!(!seite("ESP32-OS/Papierkorb").contains("weg(this)"));
    // GET ändert nie etwas (Vorschau eines Browsers), falscher Schlüssel auch nicht
    assert_eq!(http(port, "GET", &format!("/{k}/l?p=Neu%20%C3%BC.txt")).0, 404);
    assert_eq!(http(port, "POST", "/falsch/l?p=Neu%20%C3%BC.txt").0, 403);
    assert!(sd.join("Neu ü.txt").exists());

    // ohne den Ordner ESP32-OS gibt es keinen Papierkorb: Die Seite sagt es
    std::fs::remove_dir_all(sd.join("ESP32-OS")).unwrap();
    let s = seite("");
    assert!(s.contains("permanently") && !s.contains("recycle bin"), "{s}");
    assert_eq!(tu("l?p=Neu%20%C3%BC.txt"), 200);
    assert!(!sd.join("Neu ü.txt").exists());

    // wieder verbieten – auch während ein Browser eine Verbindung auf Vorrat
    // offen hält, ohne etwas zu fragen
    let still = TcpStream::connect(("127.0.0.1", port)).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let t0 = Instant::now();
    tippen(schalter());
    bis(|| tu("l?p=fehlt") == 403, "verboten");
    assert!(t0.elapsed() < Duration::from_secs(3), "der Tipp wirkt sofort: {:?}", t0.elapsed());
    drop(still);
    assert_eq!(tu("l?p=Fotos"), 403);
    assert!(sd.join("Fotos").exists());
    let _ = std::fs::remove_dir_all(&wurzel);
}
