//! Z61-Nachweis (PC, 640×360): Dateien über WLAN. Start → Mehr → Netzwerk
//! → Dateien über WLAN; ein HTTP-Gast (wie ein Browser) liest die
//! Ordnerseite, lädt eine Datei herunter und eine hoch (gleicher Name →
//! „ (1)“), falscher Schlüssel und „..“ werden abgewiesen, /sys ist nicht
//! erreichbar, ein abgebrochenes Hochladen hinterlässt nichts. „Beenden“
//! stoppt den Server.

use desktop::dateiserver;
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

struct Finger {
    g: Gesten,
    t: u64,
}

impl Finger {
    fn tippen(&mut self, (x, y): (i32, i32)) {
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
        std::thread::sleep(Duration::from_millis(150));
    }
}

fn foto(name: &str) {
    std::thread::sleep(Duration::from_millis(400));
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join(format!("{name}.png")), &spatz::image::encode_png(w, h, &px));
}

/// HTTP-Anfrage; (Status, Kopf, Inhalt).
fn http(port: u16, anfrage: &[u8]) -> (u32, String, Vec<u8>) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).expect("Verbindung");
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    s.write_all(anfrage).unwrap();
    let mut v = Vec::new();
    let _ = s.read_to_end(&mut v);
    let i = v.windows(4).position(|w| w == b"\r\n\r\n").expect("Kopf") + 4;
    let kopf = String::from_utf8_lossy(&v[..i]).into_owned();
    let status = kopf.split(' ').nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    (status, kopf, v[i..].to_vec())
}

fn get(port: u16, pfad: &str) -> (u32, String, Vec<u8>) {
    http(port, format!("GET {pfad} HTTP/1.1\r\nHost: x\r\n\r\n").as_bytes())
}

#[test]
fn dateien_ueber_wlan() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_z61_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    let sd = wurzel.join("sd");
    std::fs::create_dir_all(wurzel.join("sys/settings")).unwrap();
    std::fs::create_dir_all(sd.join("Musik")).unwrap();
    std::fs::write(wurzel.join("sys/settings/esp32os.ini"), "[system]\nsetup=1\nwidgets=0\n").unwrap();
    std::fs::write(wurzel.join("sys/settings/geheim.txt"), "passwort").unwrap();
    let inhalt: Vec<u8> = (0..70_000u32).map(|i| (i * 7 % 251) as u8).collect();
    std::fs::write(sd.join("Musik/Lied 1.mp3"), &inhalt).unwrap();
    std::fs::write(sd.join("notiz.txt"), "Hallo").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel.join("sys"));
    kern::datei::einhaengen("/rd/1", &wurzel.join("sys"));
    kern::datei::einhaengen("/sd0/1", &sd);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    // freien Port suchen
    // fester Port und Schlüssel, damit die Bilder (Adresse, QR-Code) gleich
    // bleiben; ist 48080 belegt, ein freier
    let port = std::net::TcpListener::bind("0.0.0.0:48080")
        .or_else(|_| std::net::TcpListener::bind("127.0.0.1:0"))
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    dateiserver::FESTER_SCHLUESSEL.store(true, Relaxed);
    dateiserver::TEST_PORT.store(u32::from(port), Relaxed);
    let mut f = Finger { g: Gesten::default(), t: 1000 };

    // Start → Netzwerk → Dateien über WLAN
    f.tippen((40, 340));
    std::thread::sleep(Duration::from_millis(500));
    for (ordner, eintrag) in desktop::shell::ordner_weg("netz") {
        f.tippen(desktop::shell::menue_eintrag_mitte_in(ordner, eintrag).expect(eintrag));
        std::thread::sleep(Duration::from_millis(600));
    }
    f.tippen(desktop::shell::menue_eintrag_mitte_in("netz", "dateiserver").expect("dateiserver"));
    bis(|| !dateiserver::schluessel().is_empty(), "Server läuft");
    let k = dateiserver::schluessel();
    // ohne WLAN: Weg zu den Einstellungen statt einer leeren Adresse
    bis(|| desktop::ui::knopf_mitte("dateiserver", dateiserver::K_WLAN).is_some(), "„WLAN einrichten“");
    assert!(desktop::ui::knopf_mitte("dateiserver", dateiserver::QR_KNOPF).is_none(), "keine Adresse, kein QR-Knopf");
    assert!(desktop::ui::knopf_mitte("dateiserver", dateiserver::K_STOPP).is_none(), "nichts zu beenden");
    foto("z61_server");
    // mit WLAN: Adresse und QR-Code
    dateiserver::TEST_IP.store(u32::from(std::net::Ipv4Addr::new(192, 168, 1, 50)), Relaxed);
    bis(|| desktop::ui::knopf_mitte("dateiserver", dateiserver::QR_KNOPF).is_some(), "Adresse erscheint von selbst");

    // Ordnerseite
    let (st, _, seite) = get(port, &format!("/{k}/"));
    assert_eq!(st, 200);
    let seite = String::from_utf8(seite).unwrap();
    assert!(seite.contains("Musik") && seite.contains("notiz.txt"), "{seite}");
    // so sucht `werkzeuge/board/dateiserver_pruefen.py` die Dateien
    assert!(seite.contains("href=\"f?p=notiz.txt\">notiz.txt</a><span class=g>5 B</span>"), "{seite}");
    let (st, kopf, _) = get(port, &format!("/{k}"));
    assert_eq!(st, 301, "ohne Schrägstrich: weiterleiten");
    assert!(kopf.contains(&format!("Location: /{k}/")));
    let (st, _, seite) = get(port, &format!("/{k}/?d=Musik"));
    assert_eq!(st, 200);
    assert!(String::from_utf8_lossy(&seite).contains("Lied%201.mp3"));

    // Herunterladen (70 KB, mehrere Blöcke)
    let (st, kopf, daten) = get(port, &format!("/{k}/f?p=Musik/Lied%201.mp3"));
    assert_eq!(st, 200);
    assert!(kopf.contains("Content-Length: 70000"), "{kopf}");
    assert_eq!(daten, inhalt);
    bis(|| dateiserver::stand().contains("Laden 1,"), "Zähler Laden");

    // Hochladen, zweimal derselbe Name
    let hoch: Vec<u8> = (0..40_000u32).map(|i| (i % 253) as u8).collect();
    for _ in 0..2 {
        let mut a = format!("PUT /{k}/u?d=Musik&n=Neu%20%C3%BC.bin HTTP/1.1\r\nHost: x\r\nContent-Length: {}\r\n\r\n", hoch.len()).into_bytes();
        a.extend_from_slice(&hoch);
        let (st, _, _) = http(port, &a);
        assert_eq!(st, 200);
    }
    assert_eq!(std::fs::read(sd.join("Musik/Neu ü.bin")).unwrap(), hoch);
    assert_eq!(std::fs::read(sd.join("Musik/Neu ü (1).bin")).unwrap(), hoch);
    bis(|| dateiserver::stand().contains("Hochladen 2,"), "Zähler Hochladen");
    foto("z61_uebertragen");

    // abgebrochenes Hochladen: nichts bleibt liegen
    {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.write_all(format!("PUT /{k}/u?d=&n=halb.bin HTTP/1.1\r\nContent-Length: 100000\r\n\r\n").as_bytes()).unwrap();
        s.write_all(&[1u8; 5000]).unwrap();
    }
    // der Server arbeitet der Reihe nach: Antwortet er wieder, ist der Abbruch
    // erledigt
    assert_eq!(http(port, format!("GET /{k}/ HTTP/1.1\r\nHost: x\r\n\r\n").as_bytes()).0, 200);
    assert!(dateiserver::stand().contains("Hochladen 2,") && !sd.join("halb.bin").exists(), "halbe Datei gelöscht");

    // Z66: Fortschritt beim Hochladen – im Fenster und auf der Seite
    let (_, _, seite) = get(port, &format!("/{k}/"));
    let seite = String::from_utf8_lossy(&seite).into_owned();
    assert!(seite.contains("upload.onprogress") && seite.contains("<progress"), "Balken auf der Seite");
    let gross: Vec<u8> = (0..400_000u32).map(|i| (i * 13 % 247) as u8).collect();
    let senden = {
        let gross = gross.clone();
        let k = k.clone();
        std::thread::spawn(move || {
            let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
            s.write_all(format!("PUT /{k}/u?d=&n=gross.bin HTTP/1.1\r\nContent-Length: {}\r\n\r\n", gross.len()).as_bytes()).unwrap();
            // langsam: 20 Stücke zu 20 KB mit Pausen
            for teil in gross.chunks(20_000) {
                s.write_all(teil).unwrap();
                std::thread::sleep(Duration::from_millis(150));
            }
            let mut v = Vec::new();
            let _ = s.read_to_end(&mut v);
            String::from_utf8_lossy(&v).into_owned()
        })
    };
    bis(
        || {
            let f = dateiserver::fortschritt();
            f.starts_with("hoch ") && f.trim_end_matches(" %").rsplit(' ').next().and_then(|p| p.parse::<u32>().ok()).is_some_and(|p| (30..=80).contains(&p))
        },
        "Fortschritt 30-80 %",
    );
    foto("z66_fortschritt");
    let antwort = senden.join().unwrap();
    assert!(antwort.starts_with("HTTP/1.1 200"), "{antwort}");
    assert_eq!(std::fs::read(sd.join("gross.bin")).unwrap(), gross);
    bis(|| dateiserver::fortschritt().is_empty(), "Fortschritt weg");
    // Z90: Mitteilung nur, wenn das Fenster nicht vorn ist
    assert!(desktop::notify::verlauf().is_empty(), "vorn: keine Mitteilung");
    let pid = kern::liste().iter().find(|p| p.name == "dateiserver").unwrap().pid;
    sys::minimieren(1, pid);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(http(port, format!("PUT /{k}/u?d=&n=klein.txt HTTP/1.1\r\nContent-Length: 3\r\n\r\nabc").as_bytes()).0, 200);
    bis(|| desktop::notify::verlauf().first().is_some_and(|m| m.text == "klein.txt" && m.symbol == Some('D')), "Mitteilung über die Datei");
    // mehrere nacheinander (die Seite schickt eine ganze Auswahl): eine
    // Mitteilung für alle, der Name an einem Stück
    let lang = "Familienfoto_Weihnachten_2026_Bern.jpg";
    let vorher = desktop::notify::verlauf().len();
    for n in ["klein2.txt", "klein3.txt", lang] {
        assert_eq!(http(port, format!("PUT /{k}/u?d=&n={n} HTTP/1.1\r\nContent-Length: 3\r\n\r\nabc").as_bytes()).0, 200);
    }
    bis(|| desktop::notify::verlauf().len() > vorher, "Mitteilung über drei Dateien");
    std::thread::sleep(Duration::from_millis(600));
    let v = desktop::notify::verlauf();
    assert_eq!(v.len(), vorher + 1, "eine für alle: {v:?}");
    assert_eq!((v[0].titel.as_str(), v[0].text.clone()), ("3 files received", format!("Last: {lang}")));
    for n in ["klein.txt", "klein2.txt", "klein3.txt", lang] {
        let _ = std::fs::remove_file(sd.join(n));
    }
    // Namen, die auf der Karte nicht gehen: angepasst statt abgelehnt
    assert_eq!(http(port, format!("PUT /{k}/u?d=&n=Warum%3F.txt HTTP/1.1\r\nContent-Length: 3\r\n\r\nabc").as_bytes()).0, 200);
    assert_eq!(http(port, format!("PUT /{k}/u?d=&n={}.txt HTTP/1.1\r\nContent-Length: 3\r\n\r\nabc", "y".repeat(200)).as_bytes()).0, 200);
    for n in ["Warum_.txt".to_string(), format!("{}.txt", "y".repeat(116))] {
        assert_eq!(std::fs::read(sd.join(&n)).expect(&n), b"abc");
        let _ = std::fs::remove_file(sd.join(n));
    }
    sys::minimieren(3, pid);
    bis(|| !kern::liste().iter().any(|p| p.name == "@notify" && !p.endet), "Mitteilung weg");

    // Schutz: falscher Schlüssel, „..“, kein /sys
    assert_eq!(get(port, "/falsch/").0, 403);
    assert_eq!(get(port, "/").0, 403);
    assert_eq!(get(port, &format!("/{k}/f?p=../sys/settings/geheim.txt")).0, 400);
    assert_eq!(get(port, &format!("/{k}/?d=..")).0, 400);
    assert_eq!(get(port, &format!("/{k}/f?p=Musik")).0, 404, "Ordner ist keine Datei");
    let weg = get(port, &format!("/{k}/f?p=geloescht.mp3"));
    assert_eq!((weg.0, String::from_utf8_lossy(&weg.2).as_ref()), (404, "Not found"), "gelöschte Datei: ein Satz statt einer leeren Seite");
    let mut a = format!("PUT /{k}/u?d=../sys&n=x.txt HTTP/1.1\r\nContent-Length: 1\r\n\r\nx").into_bytes();
    assert_eq!(http(port, &a).0, 400);
    a = format!("PUT /{k}/u?d=Musik&n=x.txt HTTP/1.1\r\n\r\n").into_bytes();
    assert_eq!(http(port, &a).0, 411);

    // Beenden: Server aus, Port zu
    // Knopf suchen (während eines Neuzeichnens ist die Liste kurz leer)
    let knopf = |id: u32| {
        kern::kern_abschnitt(|| {
            kern::fenster::mit_welt(|w| {
                let fe = w
                    .fenster_liste()
                    .into_iter()
                    .filter_map(|f| w.slots[f.slot].as_ref().and_then(|z| z.fenster.as_ref()))
                    .find(|fe| fe.titel == "Wi-Fi files")?;
                let k = fe.knoepfe.iter().find(|k| k.id == id)?;
                Some((fe.x + k.x + k.w / 2, fe.y + k.y + k.h / 2))
            })
        })
    };
    bis(|| knopf(dateiserver::K_STOPP).is_some(), "Knopf Beenden");

    // Z70: Der QR-Code im Bild entspricht Modul für Modul der Adresse;
    // „Gross zeigen“ zeigt statt seiner die Adresse gross
    let ursprung = || {
        kern::kern_abschnitt(|| {
            kern::fenster::mit_welt(|w| {
                let fe = w
                    .fenster_liste()
                    .into_iter()
                    .filter_map(|f| w.slots[f.slot].as_ref().and_then(|z| z.fenster.as_ref()))
                    .find(|fe| fe.titel == "Wi-Fi files")?;
                fe.knoepfe.iter().find(|k| k.id == dateiserver::QR_KNOPF)?;
                let k = fe.knoepfe.iter().find(|k| k.id == 2)?;
                Some((fe.x + k.x - dateiserver::stopp_lage().0, fe.y + k.y - dateiserver::stopp_lage().1))
            })
        })
    };
    bis(|| ursprung().is_some(), "Knopf QR-Code");
    let (ox, oy) = ursprung().unwrap();
    let (qx, qy, qw, qh) = dateiserver::qr_knopf_lage();
    f.tippen((ox + qx + qw / 2, oy + qy + qh / 2));
    std::thread::sleep(Duration::from_millis(500));
    foto("z70_adresse");
    f.tippen((ox + qx + qw / 2, oy + qy + qh / 2));
    std::thread::sleep(Duration::from_millis(500));
    foto("z70_qr");
    let url = format!("http://192.168.1.50:{port}/{k}/");
    let q = desktop::qr::kodieren(&url).unwrap();
    let (x0, y0, s) = dateiserver::qr_lage(q.groesse);
    // Zahl der Module im Bild, die nicht zur Adresse passen
    let falsche = || {
        let (w, _, px) = sys::foto();
        let mut n = 0;
        let hell = |x: i32, y: i32| px[(y * w as i32 + x) as usize] & 0xFF > 0x80;
        for my in -4..q.groesse as i32 + 4 {
            for mx in -4..q.groesse as i32 + 4 {
                let soll = (0..q.groesse as i32).contains(&mx) && (0..q.groesse as i32).contains(&my) && q.dunkel(mx as usize, my as usize);
                let (x, y) = (ox + x0 + mx * s + s / 2, oy + y0 + my * s + s / 2);
                n += usize::from(!hell(x, y) != soll);
            }
        }
        n
    };
    let qr_pruefen = |wann: &str| assert_eq!(falsche(), 0, "{wann}: Module stimmen nicht");
    qr_pruefen("hell");
    // Review Z70: auch im dunklen Design dunkel auf hell (viele Handys
    // lesen umgekehrte Codes nicht); zweimal umschalten zeichnet neu
    let design = |d: desktop::konfig::Design, dunkel: bool| {
        assert!(desktop::konfig::design_setzen(d));
        bis(|| kern::dunkel::AN.load(Relaxed) == dunkel, "Design");
        std::thread::sleep(Duration::from_millis(900));
    };
    design(desktop::konfig::Design::Dunkel, true);
    for _ in 0..2 {
        f.tippen((ox + qx + qw / 2, oy + qy + qh / 2));
        std::thread::sleep(Duration::from_millis(300));
    }
    foto("z70_qr_dunkel");
    qr_pruefen("dunkles Design");
    let (w, _, px) = sys::foto();
    let neben = px[((oy + 246) * w as i32 + ox + 290) as usize];
    assert!(kern::dunkel::helligkeit(neben) < 100, "Fenster ist dunkel: {neben:06x}");
    design(desktop::konfig::Design::Hell, false);
    // Während einer Übertragung bleibt der Code ganz (Fortschritt daneben),
    // und ein Tipp auf „Gross zeigen“ wirkt danach
    let hochladen = {
        let k = k.clone();
        std::thread::spawn(move || {
            let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
            s.write_all(format!("PUT /{k}/u?d=&n=neben.bin HTTP/1.1\r\nContent-Length: 200000\r\n\r\n").as_bytes()).unwrap();
            for _ in 0..20 {
                s.write_all(&[7u8; 10_000]).unwrap();
                std::thread::sleep(Duration::from_millis(150));
            }
            let mut v = Vec::new();
            let _ = s.read_to_end(&mut v);
        })
    };
    bis(|| dateiserver::fortschritt().starts_with("hoch ") && !dateiserver::fortschritt().ends_with(" 0 %"), "Übertragung läuft");
    foto("z70_qr_fortschritt");
    qr_pruefen("während der Übertragung");
    f.tippen((ox + qx + qw / 2, oy + qy + qh / 2));
    hochladen.join().unwrap();
    bis(|| dateiserver::fortschritt().is_empty(), "fertig");
    std::thread::sleep(Duration::from_millis(400));
    assert!(falsche() > 300, "nach der Übertragung die grosse Adresse statt des Codes");
    // und wieder zum Code
    f.tippen((ox + qx + qw / 2, oy + qy + qh / 2));
    std::thread::sleep(Duration::from_millis(400));
    qr_pruefen("zurück");
    // eine leere Verbindung auf Vorrat (Browser) hält die nächste Anfrage
    // nicht lange auf
    let leer = TcpStream::connect(("127.0.0.1", port)).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    let t = Instant::now();
    assert_ne!(get(port, "/").0, 0);
    assert!(t.elapsed() < Duration::from_secs(5), "leere Verbindung bremst: {:?}", t.elapsed());
    drop(leer);

    // WLAN weg: wieder die leere Seite, dort beendet das Kreuz
    dateiserver::TEST_IP.store(0, Relaxed);
    bis(|| desktop::ui::knopf_mitte("dateiserver", dateiserver::K_WLAN).is_some(), "WLAN weg");

    let (bx, by) = knopf(1).expect("Kreuz");
    // Review Z61: eine Gegenstelle, die den Kopf nur tröpfeln lässt, hält
    // das Beenden nicht auf (Server steckt mitten in der Anfrage)
    let mut troepfeln = TcpStream::connect(("127.0.0.1", port)).unwrap();
    troepfeln.write_all(b"GET /").unwrap();
    std::thread::sleep(Duration::from_millis(400));
    let t0 = std::time::Instant::now();
    f.tippen((bx, by));
    bis(|| dateiserver::schluessel().is_empty() && !sys::fenster_liste().iter().any(|w| w.titel == "Wi-Fi files"), "beendet");
    std::thread::sleep(Duration::from_millis(500));
    assert!(t0.elapsed() < Duration::from_secs(3), "Beenden trotz offener Anfrage: {:?}", t0.elapsed());
    assert!(TcpStream::connect(("127.0.0.1", port)).is_err(), "Port zu");
    drop(troepfeln);
}
