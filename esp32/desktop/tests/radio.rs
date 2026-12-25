//! Z72: Internetradio per Touch gegen einen eigenen Sender am PC –
//! Umleitung, Senderliste (.m3u), Titel im Strom, Abriss mit neuem
//! Verbinden, Fehler (AAC, 404), Sender hinzufügen und entfernen. Ein
//! Test-Faden holt den Ton in Echtzeit ab (wie der Audio-Faden der
//! Firmware) und misst, dass wirklich die Töne der MP3 ankommen.

use desktop::gesten::Gesten;
use desktop::radio;
use desktop::tastatur::tastenmitte;
use kern::{KernAlloc, sys};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// Verbindungen zu `/sender` und offene davon.
static VERBINDUNGEN: AtomicU32 = AtomicU32::new(0);
static OFFEN: AtomicU32 = AtomicU32::new(0);

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(20), "Zeitüberschreitung: {was}; {} / {}; Fenster {:?}; Abstürze {:?}", radio::stand(), radio::titel(), sys::fenster_liste().iter().map(|w| w.titel.clone()).collect::<Vec<_>>(), kern::neue_abstuerze().iter().map(|(n, e)| format!("{n}: {e:?}")).collect::<Vec<_>>());
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Der Sender: Metadaten alle 4096 Byte. Die erste Verbindung reisst nach
/// 48 KB (12 s Ton) ab, die weiteren laufen, bis die Gegenseite schliesst.
fn senden(mut s: TcpStream, mp3: &[u8]) {
    let nr = VERBINDUNGEN.fetch_add(1, SeqCst) + 1;
    OFFEN.fetch_add(1, SeqCst);
    let _ = s.write_all(b"HTTP/1.0 200 OK\r\nContent-Type: audio/mpeg\r\nicy-name: Testfunk\r\nicy-br: 32\r\nicy-metaint: 4096\r\n\r\n");
    let mut quelle = mp3.iter().copied().cycle();
    let mut gesendet = 0usize;
    for block in 0u32.. {
        let mut b: Vec<u8> = quelle.by_ref().take(4096).collect();
        if block % 4 == 0 {
            let mut m = format!("StreamTitle='Die Tester - Lied {nr}: Don't stop';StreamUrl='';").into_bytes();
            m.resize(m.len().next_multiple_of(16), 0);
            b.push((m.len() / 16) as u8);
            b.extend(m);
        } else {
            b.push(0);
        }
        if s.write_all(&b).is_err() {
            break;
        }
        gesendet += 4096;
        if nr == 1 && gesendet >= 48 * 1024 {
            break;
        }
        // Anlauf 64 KB am Stück, dann etwa vierfache Echtzeit (32 kbit/s)
        if gesendet > 64 * 1024 {
            std::thread::sleep(Duration::from_millis(250));
        }
    }
    OFFEN.fetch_sub(1, SeqCst);
}

fn server(mp3: Vec<u8>) -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            let mp3 = mp3.clone();
            std::thread::spawn(move || {
                let mut roh = Vec::new();
                let mut b = [0u8; 512];
                while !roh.windows(4).any(|w| w == b"\r\n\r\n") {
                    match s.read(&mut b) {
                        Ok(n @ 1..) => roh.extend_from_slice(&b[..n]),
                        _ => return,
                    }
                }
                let kopf = String::from_utf8(roh).unwrap();
                assert!(kopf.contains("Icy-MetaData: 1\r\n") && kopf.contains(&format!("Host: 127.0.0.1:{port}\r\n")), "{kopf}");
                if kopf.starts_with("GET /mp2 ") {
                    // MPEG-1 Layer II, 128 kbit/s, 48 kHz (384 Byte je Frame):
                    // heisst auch „audio/mpeg“, ist aber kein MP3
                    let _ = s.write_all(b"HTTP/1.0 200 OK\r\nContent-Type: audio/mpeg\r\n\r\n");
                    let mut frame = vec![0u8; 384];
                    frame[..4].copy_from_slice(&[0xFF, 0xFD, 0x84, 0x00]);
                    while s.write_all(&frame.repeat(10)).is_ok() {}
                    return;
                }
                let antwort = match kopf.split(' ').nth(1).unwrap() {
                    "/sender" => return senden(s, &mp3),
                    "/umleitung" => "HTTP/1.1 302 Found\r\nLocation: /sender\r\nContent-Length: 0\r\n\r\n".to_string(),
                    "/liste.m3u" => format!("HTTP/1.1 200 OK\r\nContent-Type: audio/x-mpegurl\r\n\r\n#EXTM3U\r\n#EXTINF:-1,Testfunk\r\nhttp://127.0.0.1:{port}/sender\r\n"),
                    "/kreis" => "HTTP/1.1 302 Found\r\nLocation: /kreis\r\n\r\n".to_string(),
                    "/aac" => "HTTP/1.1 200 OK\r\nContent-Type: audio/aacp\r\n\r\nxxxx".to_string(),
                    // Kopf ohne ein Byte Ton: darf nicht endlos neu verbinden
                    "/leer" => "HTTP/1.1 200 OK\r\nContent-Type: audio/mpeg\r\n\r\n".to_string(),
                    _ => "HTTP/1.1 404 Not Found\r\n\r\n".to_string(),
                };
                let _ = s.write_all(antwort.as_bytes());
            });
        }
    });
    port
}

type Mitschnitt = Arc<Mutex<Vec<i16>>>;

/// Audio-Faden: alle 11,6 ms 256 Frames abholen (wie die Firmware).
fn audio_faden(m: Mitschnitt) {
    std::thread::spawn(move || {
        let start = Instant::now();
        for bloecke in 1u64.. {
            let mut out = [0i16; 512];
            kern::ton::dazumischen(&mut out);
            m.lock().unwrap().extend(out.iter().step_by(2));
            let soll = Duration::from_micros(bloecke * 256 * 1_000_000 / u64::from(kern::ton::RATE));
            if let Some(w) = soll.checked_sub(start.elapsed()) {
                std::thread::sleep(w);
            }
        }
    });
}

/// Lautstärke (RMS) der letzten `ms`.
fn rms(m: &Mitschnitt, ms: u32) -> f64 {
    let v = m.lock().unwrap();
    let s = &v[v.len().saturating_sub((kern::ton::RATE * ms / 1000) as usize)..];
    (s.iter().map(|&x| f64::from(x) * f64::from(x)).sum::<f64>() / s.len().max(1) as f64).sqrt()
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

    fn wischen(&mut self, von: (i32, i32), nach: (i32, i32)) {
        for i in 0..=12 {
            let p = (von.0 + (nach.0 - von.0) * i / 12, von.1 + (nach.1 - von.1) * i / 12);
            self.g.schritt(self.t + 20 * i as u64, [Some(p), None]);
            std::thread::sleep(Duration::from_millis(8));
        }
        self.t += 260;
        self.g.schritt(self.t, [None, None]);
        self.t += 700;
        std::thread::sleep(Duration::from_millis(250));
        // Blättern malt nur die Liste neu: Schliessen und Minimieren bleiben
        let n = kern::fenster::mit_welt(|w| w.slots.iter().flatten().filter(|z| z.name == "radio").filter_map(|z| z.fenster.as_ref()).map(|f| f.knoepfe.iter().filter(|k| k.system).count()).max());
        assert_eq!(n, Some(2), "Knöpfe der Titelleiste");
    }

    fn knopf(&mut self, k: u32) {
        self.tippen(desktop::ui::knopf_holen("radio", k).unwrap_or_else(|| panic!("Knopf {k} fehlt; {}", radio::stand())));
    }
}

fn foto(name: &str) {
    std::thread::sleep(Duration::from_millis(300));
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join(format!("{name}.png")), &spatz::image::encode_png(w, h, &px));
}

fn offen(titel: &str) -> bool {
    sys::fenster_liste().iter().any(|w| w.titel == titel)
}

/// Oberkante der Bildschirmtastatur (sie weicht dem Eingabefeld aus).
fn tastatur_oben() -> i32 {
    desktop::tastatur::oben()
}

fn tippe(f: &mut Finger, text: &str) {
    bis(|| sys::tastatur_soll().0, "Tastatur erscheint");
    std::thread::sleep(Duration::from_millis(300));
    let oben = tastatur_oben();
    let sonder = |n: &str| {
        let (x, y) = desktop::tastatur::sondertaste(n, 640);
        (x, oben + y)
    };
    for c in text.chars() {
        let (ebene, x, y) = tastenmitte(c, 640).unwrap_or_else(|| panic!("keine Taste für {c}"));
        match ebene {
            // Umschalt gilt für eine Taste
            "gross" => {
                f.tippen(sonder("shift"));
                f.tippen((x, oben + y));
            }
            "sonder" => {
                f.tippen(sonder("123"));
                f.tippen((x, oben + y));
                f.tippen(sonder("123"));
            }
            _ => f.tippen((x, oben + y)),
        }
    }
}

const DIALOG_OK: (i32, i32) = (20 + 5 + 380 + 45, 48 + 3 + 21);

/// Eintrag `i` des offenen Kontextmenüs (seine Kennungen hat sonst kein
/// Knopf des Radios).
fn kontext_eintrag(i: u32) -> Option<(i32, i32)> {
    desktop::ui::knopf_mitte("radio", 10 + i)
}

#[test]
fn radio_per_touch() {
    let daten = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/daten");
    let port = server(std::fs::read(daten.join("Testton 1.mp3")).unwrap());
    let wurzel = std::env::temp_dir().join(format!("esp32os_z72_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    let u = format!("http://127.0.0.1:{port}");
    std::fs::write(wurzel.join("settings/esp32os.ini"), format!("[system]\nsetup=1\nwidgets=0\nvolume=6\nradio=Testfunk={u}/umleitung;Mit Liste={u}/liste.m3u;AAC-Sender={u}/aac;Weg={u}/weg;Kreis={u}/kreis;Leer={u}/leer;MP2-Sender={u}/mp2\n")).unwrap();
    let ini = || desktop::konfig::nachsehen(&wurzel.join("settings/esp32os.ini")).unwrap_or_default();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    desktop::konfig::laden();
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    let m: Mitschnitt = Arc::new(Mutex::new(Vec::new()));
    audio_faden(m.clone());
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    let mut f = Finger { g: Gesten::default(), t: 1000 };

    // Startmenü → Radio
    f.tippen((40, 340));
    std::thread::sleep(Duration::from_millis(600));
    foto("z72_menue");
    f.tippen(desktop::shell::menue_eintrag_mitte("radio").expect("Radio im Startmenü"));
    bis(|| offen("Radio"), "Fenster");
    foto("z72_leer");

    // Sender 1 (über eine Umleitung): puffert, spielt, Titel aus dem Strom
    f.knopf(radio::K_SENDER);
    bis(|| radio::stand() == "Testfunk|spielt", "Sender 1 spielt");
    bis(|| radio::titel() == "Die Tester - Lied 1: Don't stop", "Titel im Strom");
    std::thread::sleep(Duration::from_millis(500));
    assert!(rms(&m, 300) > 1000.0, "Ton kommt an: {:.0}", rms(&m, 300));
    foto("z72_spielt");

    // leiser: wirkt und wird gespeichert, ohne Probeton
    f.wischen(desktop::musik::regler_punkt(6), desktop::musik::regler_punkt(5));
    bis(|| ini().contains("volume=5"), "Lautstärke gespeichert");
    assert!(!desktop::konfig::TON_PROBE.load(SeqCst), "kein Probeton im Radio");

    // Der Sender riss nach 48 KB ab: Puffer ausspielen, neu verbinden
    bis(|| VERBINDUNGEN.load(SeqCst) == 2, "neu verbunden");
    bis(|| radio::titel().contains("Lied 2") && radio::stand() == "Testfunk|spielt", "spielt wieder");

    // Stopp: Verbindung zu, Ton weg
    f.knopf(radio::K_SPIELEN);
    bis(|| radio::stand() == "Testfunk|aus" && OFFEN.load(SeqCst) == 0, "gestoppt, Verbindung zu");
    std::thread::sleep(Duration::from_millis(400));
    assert!(rms(&m, 200) < 1.0, "still nach Stopp: {:.1}", rms(&m, 200));

    // nächster Sender: Adresse aus der .m3u-Liste
    f.knopf(radio::K_NAECHSTER);
    bis(|| radio::stand() == "Mit Liste|spielt", "Sender aus der Liste");
    // kein MP3, 404, Umleitung im Kreis, Kopf ohne Ton: verständliche
    // Fehler, kein endloses Verbinden
    f.knopf(radio::K_NAECHSTER);
    bis(|| radio::stand() == "AAC-Sender|Fehler: Only MP3 stations (audio/aacp)", "AAC abgelehnt");
    bis(|| OFFEN.load(SeqCst) == 0, "alter Sender geschlossen");
    foto("z72_fehler");
    f.knopf(radio::K_NAECHSTER);
    bis(|| radio::stand() == "Weg|Fehler: Station not available (HTTP 404)", "404");
    f.knopf(radio::K_NAECHSTER);
    bis(|| radio::stand() == "Kreis|Fehler: Too many redirects (HTTPS only?)", "Kreis");
    f.knopf(radio::K_NAECHSTER);
    bis(|| radio::stand() == "Leer|Fehler: Connection lost", "Kopf ohne Ton");

    // Review Z72: MP2 heisst auch audio/mpeg – Fehler statt ewig „Puffert“
    f.knopf(radio::K_NAECHSTER);
    bis(|| radio::stand() == "MP2-Sender|Fehler: No MP3 data from this station", "MP2 erkannt");
    // sieben Sender, gut vier Zeilen: der letzte ist sichtbar, der erste
    // nicht; Wischen nach unten schiebt die Liste wieder zum Anfang
    let zeile = |i: u32| desktop::ui::knopf_mitte("radio", radio::K_SENDER + i);
    assert!(zeile(0).is_none(), "Testfunk ist hinausgeschoben");
    let (x, y) = zeile(6).expect("der laufende Sender ist zu sehen");
    for _ in 0..2 {
        f.wischen((x, y - 120), (x, y));
    }
    f.tippen(zeile(0).expect("Testfunk nach dem Wischen zu sehen"));
    bis(|| radio::stand().starts_with("Testfunk|"), "nach oben gewischt");
    f.knopf(radio::K_SPIELEN);
    bis(|| radio::stand() == "Testfunk|aus", "wieder aus");
    assert!(zeile(5).is_none(), "Leer liegt noch ausserhalb");
    for _ in 0..3 {
        f.wischen((x, y), (x, y - 120));
    }
    f.tippen(zeile(5).expect("Leer nach dem Wischen zu sehen"));
    bis(|| radio::stand() == "Leer|Fehler: Connection lost", "nach unten gewischt");

    // Sender entfernen (mit Rückfrage)
    f.knopf(radio::K_ENTFERNEN);
    bis(|| kontext_eintrag(0).is_some(), "Rückfrage");
    f.tippen(kontext_eintrag(0).unwrap());
    bis(|| !ini().contains("Leer=") && ini().contains("Kreis="), "Leer entfernt");

    // Sender hinzufügen: Adresse und Name über die Bildschirmtastatur; der
    // neue Sender spielt gleich
    f.knopf(radio::K_NEU);
    bis(|| offen("Station address (MP3 stream or .m3u)"), "Dialog Adresse");
    tippe(&mut f, &format!("127.0.0.1:{port}/sender"));
    f.tippen(DIALOG_OK);
    bis(|| offen("Name of the station"), "Dialog Name");
    f.tippen(DIALOG_OK);
    bis(|| radio::stand() == "127.0.0.1|spielt", "neuer Sender spielt");
    bis(|| ini().contains(&format!(";127.0.0.1={u}/sender")), "neuer Sender gespeichert");

    // Fenster zu, während es spielt: Verbindung zu, Ton frei
    f.tippen({
        // Schliessen-Knopf der Titelleiste
        kern::kern_abschnitt(|| {
            kern::fenster::mit_welt(|w| {
                let fe = w
                    .fenster_liste()
                    .into_iter()
                    .filter_map(|f| w.slots[f.slot].as_ref().and_then(|z| z.fenster.as_ref()))
                    .find(|fe| fe.titel == "Radio")
                    .expect("Fenster");
                let k = fe.knoepfe.iter().find(|k| k.id == 1).expect("Schliessen");
                (fe.x + k.x + k.w / 2, fe.y + k.y + k.h / 2)
            })
        })
    });
    bis(|| !offen("Radio"), "Fenster zu");
    bis(|| OFFEN.load(SeqCst) == 0, "Verbindung zu");
    std::thread::sleep(Duration::from_millis(400));
    assert!(rms(&m, 200) < 1.0, "still nach dem Schliessen");
    assert!(kern::neue_abstuerze().is_empty());
}
