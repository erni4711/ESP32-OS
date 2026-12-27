//! Dateien übers WLAN ohne SD-Karte (PC, 640×360): Geteilt sind nur die Ordner
//! für eigene Dateien im internen Speicher. Einstellungen und Spielstände
//! liegen daneben und sind auf keinem Weg zu lesen, zu überschreiben oder zu
//! löschen; Hochladen lässt immer Platz für sie. Die Musik nennt den Weg und
//! zeigt, was ankommt.

use desktop::dateiserver::{self, K_AENDERN, Quelle, reserve};
use desktop::gesten::Gesten;
use kern::{KernAlloc, sys};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// Der interne Speicher des Guition
const GESAMT: u64 = 768 << 10;
static FREI: AtomicU64 = AtomicU64::new(500 << 10);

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

/// Anfrage mit Inhalt; (Status, Inhalt der Antwort).
fn http(port: u16, art: &str, pfad: &str, inhalt: &[u8]) -> (u32, String) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).expect("Verbindung");
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let mut a = format!("{art} {pfad} HTTP/1.1\r\nHost: x\r\nContent-Length: {}\r\n\r\n", inhalt.len()).into_bytes();
    a.extend_from_slice(inhalt);
    s.write_all(&a).unwrap();
    let mut v = Vec::new();
    s.read_to_end(&mut v).expect("die Antwort kommt ganz an");
    let v = String::from_utf8_lossy(&v).into_owned();
    let (kopf, inhalt) = v.split_once("\r\n\r\n").expect("Kopf");
    (kopf.split(' ').nth(1).and_then(|s| s.parse().ok()).unwrap_or(0), inhalt.to_string())
}

#[test]
fn ohne_karte_nur_eigene_ordner() {
    let intern = std::env::temp_dir().join(format!("esp32os_intern_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&intern);
    for o in ["settings", "doom", "netsurf", "Notizen"] {
        std::fs::create_dir_all(intern.join(o)).unwrap();
    }
    std::fs::write(intern.join("settings/esp32os.ini"), "[system]\nsetup=1\nwidgets=0\n").unwrap();
    let geheim = ["settings/geheim.ini", "welt.bin", "doom/stand.dsg", "netsurf/Cookies"];
    for g in geheim {
        std::fs::write(intern.join(g), "geheim").unwrap();
    }
    std::fs::write(intern.join("Notizen/Einkauf.txt"), "Brot").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    // wie am Board: dieselbe Partition unter beiden Namen, keine Karte
    kern::datei::einhaengen("/sys", &intern);
    kern::datei::einhaengen("/rd/1", &intern);
    kern::datei::speicher_info_setzen(|_| Some((GESAMT, FREI.load(Relaxed))));
    kern::starte_name("@taskbar").unwrap();

    // Die Musik ist leer und nennt den Weg, der ohne Karte geht
    kern::starte_name("musik").unwrap();
    bis(|| desktop::ui::knopf_mitte("musik", desktop::musik::K_WLAN).is_some(), "Knopf „WLAN-Dateien“ in der Musik");
    foto("intern_musik_leer");

    let port = std::net::TcpListener::bind("0.0.0.0:48082").or_else(|_| std::net::TcpListener::bind("127.0.0.1:0")).unwrap().local_addr().unwrap().port();
    dateiserver::FESTER_SCHLUESSEL.store(true, Relaxed);
    dateiserver::TEST_PORT.store(u32::from(port), Relaxed);
    dateiserver::TEST_IP.store(u32::from(std::net::Ipv4Addr::new(192, 168, 1, 50)), Relaxed);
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
    tippen(desktop::ui::knopf_holen("musik", desktop::musik::K_WLAN).unwrap());
    bis(|| !dateiserver::schluessel().is_empty() && desktop::ui::knopf_mitte("dateiserver", K_AENDERN).is_some(), "Server läuft");
    foto("intern_server");
    let k = dateiserver::schluessel();
    let holen = |was: &str| http(port, "GET", &format!("/{k}/{was}"), b"");
    let tu = |was: &str| http(port, "POST", &format!("/{k}/{was}"), b"").0;
    let hoch = |was: &str, inhalt: &[u8]| http(port, "PUT", &format!("/{k}/{was}"), inhalt);

    // Oben stehen nur die Ordner, auch die, die es noch nicht gibt; hochladen
    // lässt sich dort nichts
    let (st, s) = holen("");
    assert_eq!(st, 200);
    for (name, _) in dateiserver::ORDNER {
        assert!(s.contains(&format!("href=\"?d={name}\"")), "{name}: {s}");
    }
    assert!(s.contains("<h1>Internal</h1>") && s.contains(">Drawings</a>") && s.contains("Free for files: 368 KB"), "{s}");
    assert!(!["settings", "welt.bin", "doom", "netsurf", "type=file", "weg(this)"].iter().any(|w| s.contains(w)), "{s}");
    if let Ok(ziel) = std::env::var("INTERN_SEITE") {
        std::fs::write(format!("{ziel}_oben.html"), &s).unwrap();
        std::fs::write(format!("{ziel}_ordner.html"), holen("?d=Notizen").1).unwrap();
    }
    let (st, s) = holen("?d=Musik");
    assert!(st == 200 && s.contains("type=file"), "leer, aber offen: {s}");
    assert!(!intern.join("Musik").exists(), "Ansehen legt nichts an");
    assert_eq!(holen("f?p=Notizen/Einkauf.txt"), (200, "Brot".into()));

    // Alles andere gibt es nicht, auch auf Umwegen
    let umwege = |p: &str| [p.to_string(), format!("Musik/../{p}"), format!("./{p}"), format!("Musik/.. /{p}"), format!("/{p}"), format!("Musik\\..\\{p}")];
    for p in geheim.iter().flat_map(|g| umwege(g)) {
        let (p, ordner) = (dateiserver::url_kodieren(&p), dateiserver::url_kodieren(p.rsplit_once('/').map_or("", |p| p.0)));
        assert_eq!(holen(&format!("f?p={p}")).0, 400, "lesen {p}");
        assert_eq!((tu(&format!("n?p={p}&n=x")), tu(&format!("l?p={p}"))), (400, 400), "ändern {p}");
        let st = hoch(&format!("u?d={ordner}&n=neu.ini"), b"x").0;
        assert!(matches!(st, 400 | 403), "schreiben {ordner}: {st}");
    }
    assert_eq!((holen("?d=settings").0, holen("?d=Musik/..").0, holen("?d=SETTIN~1").0), (400, 400, 400));
    assert_eq!((tu("o?d=&n=neu"), tu("o?d=settings&n=neu"), hoch("u?d=&n=esp32os.ini", b"x").0), (403, 400, 403));
    assert_eq!(http(port, "GET", "/falsch/?d=Musik", b"").0, 403);

    // am Gerät erlaubt: Die Ordner selbst bleiben, ihr Inhalt lässt sich ändern
    tippen(desktop::ui::knopf_holen("dateiserver", K_AENDERN).unwrap());
    bis(|| holen("?d=Notizen").1.contains("weg(this)"), "erlaubt");
    assert!(!holen("").1.contains("weg(this)"));
    assert_eq!((tu("l?p=Notizen"), tu("n?p=notizen&n=x"), tu("l?p=settings"), tu("l?p=")), (403, 403, 400, 400));
    assert_eq!((tu("n?p=Notizen/Einkauf.txt&n=Liste.txt"), tu("l?p=Notizen/Liste.txt")), (200, 200));
    assert!(intern.join("Notizen").is_dir() && !intern.join("Notizen/Liste.txt").exists());

    // Hochladen legt den Ordner an, und die Musik zeigt die Titel
    let lied: Vec<u8> = (0..70_000u32).map(|i| (i * 7 % 251) as u8).collect();
    for n in ["Eins.wav", "Zwei.wav"] {
        assert_eq!(hoch(&format!("u?d=musik&n={n}"), &lied).0, 200);
        assert_eq!(std::fs::read(intern.join("Musik").join(n)).unwrap(), lied);
    }
    assert_eq!(tu("o?d=Dokumente&n=Handbuch"), 200);
    assert!(intern.join("Dokumente/Handbuch").is_dir());
    bis(|| desktop::ui::knopf_mitte("musik", desktop::musik::K_TITEL + 1).is_some(), "beide Titel in der Liste");

    // Die Grenze: Was in die Reserve reichte, kommt nicht an und lässt nichts
    // liegen. Die Seite sagt warum.
    let frei = 200 << 10;
    FREI.store(frei, Relaxed);
    let platz = (frei - reserve(GESAMT)) as usize;
    let (st, s) = hoch("u?d=Fotos&n=gross.jpg", &vec![1u8; platz]);
    assert_eq!((st, s.as_str()), (507, "Not enough space in internal storage. Free for files: 68 KB. Emptying the recycle bin on the device makes room."));
    assert!(!intern.join("Fotos").exists());
    foto("intern_kein_platz");
    // (weit mehr, als der Server noch entgegennimmt)
    let mut v = TcpStream::connect(("127.0.0.1", port)).unwrap();
    v.write_all(format!("PUT /{k}/u?d=Fotos&n=riesig.jpg HTTP/1.1\r\nContent-Length: {}\r\n\r\n", u64::MAX).as_bytes()).unwrap();
    let mut antwort = [0u8; 12];
    v.read_exact(&mut antwort).unwrap();
    assert_eq!(&antwort, b"HTTP/1.1 507");
    drop(v);
    assert_eq!(hoch("u?d=Fotos&n=passt.jpg", &vec![1u8; platz - 4096]).0, 200);
    FREI.store(reserve(GESAMT), Relaxed);
    assert_eq!((hoch("u?d=Notizen&n=leer.txt", b"").0, tu("o?d=Notizen&n=neu")), (507, 507));
    assert!(!intern.join("Notizen/leer.txt").exists() && !intern.join("Notizen/neu").exists());

    for g in geheim {
        assert_eq!(std::fs::read(intern.join(g)).unwrap(), b"geheim", "{g} unberührt");
    }
    assert!(!intern.join("settings/neu.ini").exists());
    assert_eq!(Quelle::Intern.wurzel(), "/rd/1");
    let _ = std::fs::remove_dir_all(&intern);
}
