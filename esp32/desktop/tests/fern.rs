//! Z75: Fernbedienung. Der Test spielt den Browser: WebSocket öffnen, Bilder
//! dekodieren und mit dem Bildschirm vergleichen, mit fernen Tipps das
//! Startmenü bedienen, mit der fernen Tastatur rechnen, zweiter Browser,
//! Abriss mit gehaltenem Finger, falscher Schlüssel, Beenden. Der Browser
//! sieht die Gerätepunkte des Displays; derselbe Ablauf läuft auch in den
//! Massstäben der Boards (H4).

use desktop::{fern, shell};
use kern::{KernAlloc, sys};
use konsole::Spiel;
use pudding_core::input::Input;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

const SCHLUESSEL: &str = "esp32test";

/// Massstab in Vierteln, in dem der Ablauf laufen soll (sonst 4 = 1).
const MASSSTAB: &str = "FERN_MASSSTAB";

/// Die Abläufe teilen sich den Anschluss des Rechners.
static NACHEINANDER: Mutex<()> = Mutex::new(());

/// Höhe des Bildschirms in logischen Punkten.
fn hoehe() -> i32 {
    if kern::mass::display() == kern::mass::Mass::FUENF_VIERTEL { 384 } else { 360 }
}

/// Zeichnet sein Fenster immer wieder neu und lässt dazwischen nur kurze
/// Pausen, wie der Browser beim Rollen am Waveshare.
static MALER: kern::ProgrammEintrag = kern::ProgrammEintrag { name: "maler", heap_kb: 256, bild_kb: 0, stapel_kb: 64, start: maler };
static MALT: AtomicBool = AtomicBool::new(true);

fn maler() {
    sys::fenster(100 << 16 | 299, 40 << 16 | 259, 0x01_00_00_00, 0, None);
    let mut n = 0;
    while MALT.load(Relaxed) {
        n = (n + 8) & 0xFF;
        sys::neuzeichnen(3);
        sys::rechteck(300, 260, n << 16 | n << 8 | n);
        std::thread::sleep(Duration::from_millis(30));
        sys::neuzeichnen(2);
        std::thread::sleep(Duration::from_millis(12));
    }
}

fn uhr() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_micros() as u64
}

/// Der Desktop läuft wie in der Firmware (holt die fernen Tipps ab).
struct Lauf(desktop::Desktop);

impl Lauf {
    fn takt(&mut self) {
        let _ = self.0.update(&Input::default(), 0.016);
        std::thread::sleep(Duration::from_millis(8));
    }

    fn warten(&mut self, ms: u64) {
        let t = Instant::now();
        while t.elapsed() < Duration::from_millis(ms) {
            self.takt();
        }
    }

    fn bis(&mut self, mut f: impl FnMut() -> bool, was: &str) {
        let t = Instant::now();
        while !f() {
            assert!(t.elapsed() < Duration::from_secs(10), "Zeitüberschreitung: {was}; {}; Fenster {:?}", fern::stand(), sys::fenster_liste().iter().map(|w| w.titel.clone()).collect::<Vec<_>>());
            self.takt();
        }
    }
}

fn offen(titel: &str) -> bool {
    sys::fenster_liste().iter().any(|w| w.titel.starts_with(titel))
}

fn foto(name: &str) {
    if std::env::var_os("FERN_SKIP_SCREENSHOTS").is_some() || !kern::mass::display().eins() {
        return;
    }
    std::thread::sleep(Duration::from_millis(300));
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join(format!("{name}.png")), &spatz::image::encode_png(w, h, &px));
}

fn http(port: u16, pfad: &str) -> String {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    s.write_all(format!("GET {pfad} HTTP/1.1\r\nHost: x\r\n\r\n").as_bytes()).unwrap();
    let mut v = Vec::new();
    let _ = s.read_to_end(&mut v);
    String::from_utf8_lossy(&v).into_owned()
}

/// Browser: liest in einem Faden Bilder und bestätigt sie.
struct Browser {
    s: Arc<Mutex<TcpStream>>,
    bild: Arc<Mutex<Vec<u16>>>,
    /// Zahl der Bilder und Bytes; Verbindung noch offen
    stand: Arc<Mutex<(u32, usize, bool)>>,
    /// Grund, mit dem das Gerät die Verbindung schloss
    grund: Arc<Mutex<u16>>,
}

fn maskiert(m: &str) -> Vec<u8> {
    let k = [0x12u8, 0x34, 0x56, 0x78];
    let mut b = vec![0x81, 0x80 | m.len() as u8];
    b.extend(k);
    b.extend(m.bytes().enumerate().map(|(i, x)| x ^ k[i % 4]));
    b
}

fn zeichnen(d: &[u8], breite: usize, bild: &mut [u16]) {
    let zahl = |i: usize| usize::from(u16::from_le_bytes([d[i], d[i + 1]]));
    let mut i = 1;
    while i < d.len() {
        let (x, y, b, h) = (zahl(i), zahl(i + 2), zahl(i + 4), zahl(i + 6));
        i += 8;
        let mut p: Vec<u16> = Vec::with_capacity(b * h);
        while p.len() < b * h {
            let o = d[i];
            i += 1;
            let (art, l) = if o >> 6 == 3 {
                i += 1;
                (o >> 5 & 1, (usize::from(o & 31) << 8 | usize::from(d[i - 1])) + 1)
            } else {
                (o >> 6, usize::from(o & 63) + 1)
            };
            for _ in 0..l {
                let v = match art {
                    0 => p.last().copied().unwrap_or(0),
                    1 => p[p.len() - b],
                    _ => {
                        i += 2;
                        zahl(i - 2) as u16
                    }
                };
                p.push(v);
            }
        }
        for (z, zeile) in p.chunks(b).enumerate() {
            bild[(y + z) * breite + x..][..b].copy_from_slice(zeile);
        }
    }
}

impl Browser {
    fn neu(port: u16) -> Browser {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.set_nodelay(true).unwrap();
        s.write_all(format!("GET /{SCHLUESSEL}/ws HTTP/1.1\r\nHost: x\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n").as_bytes()).unwrap();
        let mut kopf = Vec::new();
        let mut b = [0u8; 1];
        while !kopf.ends_with(b"\r\n\r\n") {
            s.read_exact(&mut b).unwrap();
            kopf.push(b[0]);
        }
        let kopf = String::from_utf8(kopf).unwrap();
        assert!(kopf.starts_with("HTTP/1.1 101 ") && kopf.contains("Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n"), "{kopf}");
        let mut lesen = s.try_clone().unwrap();
        let r = Browser { s: Arc::new(Mutex::new(s)), bild: Arc::new(Mutex::new(Vec::new())), stand: Arc::new(Mutex::new((0, 0, true))), grund: Arc::default() };
        let (s, bild, stand, grund) = (r.s.clone(), r.bild.clone(), r.stand.clone(), r.grund.clone());
        std::thread::spawn(move || {
            // ein Rahmen: letzter der Nachricht?, Inhalt
            let mut stueck = |erstes: bool| -> std::io::Result<(bool, Vec<u8>)> {
                let mut k = [0u8; 2];
                lesen.read_exact(&mut k)?;
                if k == [0x88, 2] {
                    lesen.read_exact(&mut k)?;
                    *grund.lock().unwrap() = u16::from_be_bytes(k);
                    return Err(std::io::ErrorKind::ConnectionAborted.into());
                }
                assert_eq!(k[0] & 0x7F, if erstes { 2 } else { 0 }, "Binärrahmen oder Fortsetzung");
                let ende = k[0] & 0x80 != 0;
                let n = match k[1] {
                    126 => {
                        let mut l = [0u8; 2];
                        lesen.read_exact(&mut l)?;
                        u64::from(u16::from_be_bytes(l))
                    }
                    127 => {
                        let mut l = [0u8; 8];
                        lesen.read_exact(&mut l)?;
                        u64::from_be_bytes(l)
                    }
                    n => u64::from(n),
                };
                let mut d = vec![0u8; n as usize];
                lesen.read_exact(&mut d)?;
                Ok((ende, d))
            };
            let mut rahmen = || -> std::io::Result<Vec<u8>> {
                let (mut ende, mut d) = stueck(true)?;
                while !ende {
                    let (e, mehr) = stueck(false)?;
                    ende = e;
                    d.extend(mehr);
                }
                Ok(d)
            };
            let (gw, gh) = (kern::mass::punkte(640) as usize, kern::mass::punkte(hoehe()) as usize);
            while let Ok(d) = rahmen() {
                if d[0] == 2 {
                    assert_eq!(d[1..], [gw as u8, (gw >> 8) as u8, gh as u8, (gh >> 8) as u8], "{gw} × {gh}");
                    *bild.lock().unwrap() = vec![0; gw * gh];
                    continue;
                }
                zeichnen(&d, gw, &mut bild.lock().unwrap());
                let mut z = stand.lock().unwrap();
                z.0 += 1;
                z.1 += d.len();
                drop(z);
                let _ = s.lock().unwrap().write_all(&maskiert("z"));
            }
            stand.lock().unwrap().2 = false;
        });
        r
    }

    fn sende(&self, m: &str) {
        self.s.lock().unwrap().write_all(&maskiert(m)).unwrap();
    }

    /// Finger auf eine Stelle des Bildschirms; der Browser zählt Gerätepunkte.
    fn aufsetzen(&self, (x, y): (i32, i32)) {
        self.sende(&format!("d{},{}", kern::mass::punkte(x), kern::mass::punkte(y)));
    }

    /// Klick wie mit der Maus (Aufsetzen und Loslassen gleich hintereinander)
    fn klick(&self, stelle: (i32, i32)) {
        self.aufsetzen(stelle);
        self.sende("u");
    }

    /// Zeigt der Browser dasselbe wie der Bildschirm? (ohne die Taskleiste:
    /// die Uhr kann dazwischen umspringen)
    fn wie_bildschirm(&self) -> bool {
        let (w, _, px) = sys::foto();
        let n = w * kern::mass::punkte(hoehe() - shell::LEISTE_H) as usize;
        self.bild.lock().unwrap().get(..n).is_some_and(|b| b.iter().zip(&px).all(|(&a, &b)| kern::grafik::von565(a) == b))
    }

    fn bilder(&self) -> u32 {
        self.stand.lock().unwrap().0
    }

    fn verbunden(&self) -> bool {
        self.stand.lock().unwrap().2
    }
}

fn aufbauen(name: &str) -> Lauf {
    let wurzel = std::env::temp_dir().join(format!("esp32os_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nwidgets=0\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::mass::display_setzen(match std::env::var(MASSSTAB).as_deref() {
        Ok("5") => kern::mass::Mass::FUENF_VIERTEL,
        Ok("8") => kern::mass::Mass::ZWEI,
        _ => kern::mass::Mass::EINS,
    });
    kern::fenster::bildschirm(640, hoehe());
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    shell::anwendungen_setzen(&desktop::anwendungen());
    desktop::dateiserver::FESTER_SCHLUESSEL.store(true, Relaxed);
    desktop::dateiserver::TEST_IP.store(u32::from(std::net::Ipv4Addr::new(192, 168, 1, 50)), Relaxed);
    let mut d = Lauf(desktop::Desktop::neu(uhr));
    kern::starte_name("@start").unwrap();
    d.warten(2500);
    d
}

/// Mitte des Knopfs `id` im Fenster, dessen Titel so beginnt.
fn knopf(titel: &str, id: u32) -> Option<(i32, i32)> {
    kern::kern_abschnitt(|| {
        kern::fenster::mit_welt(|w| {
            let fe = w.fenster_liste().into_iter().filter_map(|f| w.slots[f.slot].as_ref().and_then(|z| z.fenster.as_ref())).find(|fe| fe.titel.starts_with(titel))?;
            let k = fe.knoepfe.iter().find(|k| k.id == id)?;
            Some((fe.x + k.x + k.w / 2, fe.y + k.y + k.h / 2))
        })
    })
}

/// Derselbe Ablauf in den Massstäben der Boards, je in einem eigenen Prozess.
#[test]
fn fernbedienung_in_geraetepunkten() {
    let _nacheinander = NACHEINANDER.lock();
    for m in ["5", "8"] {
        let aus = std::process::Command::new(std::env::current_exe().unwrap()).args(["--exact", "fernbedienung", "--nocapture"]).env(MASSSTAB, m).output().unwrap();
        let text = String::from_utf8_lossy(&aus.stdout) + String::from_utf8_lossy(&aus.stderr);
        assert!(aus.status.success() && text.contains("1 passed"), "Massstab {m}/4: {text}");
    }
}

#[test]
fn fernbedienung() {
    let _nacheinander = NACHEINANDER.lock();
    let port = std::net::TcpListener::bind("0.0.0.0:48081").or_else(|_| std::net::TcpListener::bind("127.0.0.1:0")).unwrap().local_addr().unwrap().port();
    fern::TEST_PORT.store(u32::from(port), Relaxed);
    let mut d = aufbauen("z75");
    kern::starte_name("fern").unwrap();
    d.bis(|| offen("Remote control") && fern::schluessel() == SCHLUESSEL, "Fenster");
    foto("z75_wartet");

    // Seite nur mit Schlüssel; die Platzhalter sind ersetzt
    assert!(http(port, "/").starts_with("HTTP/1.1 403 "));
    assert!(http(port, "/falsch/ws").starts_with("HTTP/1.1 403 "));
    assert!(http(port, &format!("/{SCHLUESSEL}/x")).starts_with("HTTP/1.1 404 "));
    assert!(http(port, &format!("/{SCHLUESSEL}/ws")).starts_with("HTTP/1.1 400 "), "ohne WebSocket-Kopf");
    let seite = http(port, &format!("/{SCHLUESSEL}/"));
    assert!(seite.starts_with("HTTP/1.1 200 ") && seite.contains("new WebSocket(") && !seite.replace("@media", "").contains('@'), "Seite");

    // verbinden: der Browser zeigt denselben Bildschirm
    let b = Browser::neu(port);
    d.bis(|| offen("Remote control – connected"), "verbunden");
    d.bis(|| b.wie_bildschirm(), "gleiches Bild");
    foto("z75_verbunden");
    // Ruhe: ohne Änderung keine Bilder (die Uhr darf einmal umspringen)
    d.warten(300);
    let n = b.bilder();
    d.warten(1500);
    assert!(b.bilder() <= n + 1, "{} Bilder in Ruhe", b.bilder() - n);

    // Fernklick: minimieren (Knopf der Titelleiste), Startknopf, Rechner
    let mini = knopf("Remote control", 0xFFFF).or_else(|| {
        // Minimieren links neben dem Schliessen-Knopf
        knopf("Remote control", 1).map(|(x, y)| (x - 58, y))
    });
    b.klick(mini.expect("Minimieren"));
    d.bis(|| sys::fenster_liste().iter().any(|w| w.titel.starts_with("Remote control") && w.minimiert), "minimiert");
    b.klick((40, hoehe() - 20));
    d.bis(|| offen("ESP32-OS"), "Startmenü per Fernklick");
    d.bis(|| b.wie_bildschirm(), "Startmenü im Browser");
    b.klick(shell::menue_eintrag_mitte("rechner").expect("Rechner"));
    d.bis(|| offen("Calculator"), "Rechner");
    d.warten(300);
    // ferne Tastatur
    for m in ["t1", "t2", "t+", "t3", "kEnter"] {
        b.sende(m);
        d.warten(60);
    }
    d.bis(|| desktop::rechner::anzeige_zuletzt() == "15", "12+3=15");
    d.bis(|| b.wie_bildschirm(), "Rechner im Browser");
    // Solange ein Programm startet, liest sie nicht mit: Sonst kommt der Start
    // am Waveshare nicht an die Fenster (28.12.: Browser erst nach 4,4 s)
    let t = Instant::now();
    let uhr = kern::starte_name("uhr").unwrap();
    d.bis(|| offen("Clock"), "Uhr offen");
    d.warten(150);
    assert!(!b.wie_bildschirm() || t.elapsed() > Duration::from_millis(400), "liest während des Starts mit ({:?})", t.elapsed());
    d.bis(|| b.wie_bildschirm(), "danach wieder gleich");
    kern::beende(uhr);
    d.bis(|| !kern::liste().iter().any(|p| p.pid == uhr), "Uhr zu");
    d.bis(|| b.wie_bildschirm(), "ohne Uhr");

    // ein zweiter Browser löst den ersten ab
    let b2 = Browser::neu(port);
    d.bis(|| b2.wie_bildschirm(), "zweiter Browser");
    d.bis(|| !b.verbunden(), "erster getrennt");
    assert_eq!(*b.grund.lock().unwrap(), 4000, "und er erfährt, warum");
    // Review Z75: Der Browser verschwindet mit gehaltenem Finger, ohne die
    // Verbindung zu schliessen (WLAN weg) – nach 2,5 s ohne Lebenszeichen
    // ist der Finger los; mit Lebenszeichen bleibt er
    b2.aufsetzen((300, 200));
    d.bis(|| sys::eingabe::beruehrung().is_some(), "ferner Finger liegt auf");
    for _ in 0..7 {
        d.warten(500);
        b2.sende("p");
        assert!(sys::eingabe::beruehrung().is_some(), "gehalten mit Lebenszeichen");
    }
    let (t, n) = (Instant::now(), b2.bilder());
    d.bis(|| sys::eingabe::beruehrung().is_none(), "ohne Lebenszeichen losgelassen");
    // springt gerade die Uhr um, zählt das bestätigte Bild als Lebenszeichen
    let frist = if b2.bilder() == n { 4 } else { 7 };
    assert!((Duration::from_millis(1500)..Duration::from_secs(frist)).contains(&t.elapsed()), "{:?}", t.elapsed());
    b2.sende("u");
    d.warten(200);
    // Wer am Gerät tippt, hat Vorrang: danach liegt kein ferner Finger mehr
    b2.aufsetzen((300, 200));
    d.bis(|| sys::eingabe::beruehrung().is_some(), "ferner Finger liegt auf");
    let mut echt = Input::default();
    echt.touch[0] = Some((100, 100));
    let _ = d.0.update(&echt, 0.016);
    d.warten(100);
    assert!(sys::eingabe::beruehrung().is_none(), "Finger am Gerät beendet den fernen");
    b2.sende("u");
    d.warten(400);

    // Touchpad-Modus am Gerät: Fernklicks treffen trotzdem die Stelle
    sys::eingabe::touchpad_setzen(true);
    b2.klick((40, hoehe() - 20));
    d.bis(|| offen("ESP32-OS"), "Startmenü im Touchpad-Modus");
    // (gleich noch einmal wäre ein Doppeltipp: Der gilt einmal)
    d.warten(400);
    b2.klick((40, hoehe() - 20));
    d.bis(|| !offen("ESP32-OS"), "wieder zu");
    sys::eingabe::touchpad_setzen(false);

    // Langer eingefügter Text (300 Zeichen, die Tastenschlange fasst 120):
    // nichts geht verloren
    kern::starte_name("notizen").unwrap();
    d.bis(|| offen("New note"), "Notizen");
    d.warten(400);
    let text: String = (0..300).map(|i| char::from(b'a' + (i % 26) as u8)).collect();
    for c in text.chars() {
        b2.sende(&format!("t{c}"));
    }
    d.bis(|| desktop::notizen::zeichen_zuletzt() == 300, "300 Zeichen in den Notizen");
    // Notizen (samt Bildschirmtastatur) wieder weg
    let pid = kern::liste().iter().find(|p| p.name == "notizen").expect("Notizen").pid;
    kern::beende(pid);
    d.bis(|| !offen("New note") && !sys::tastatur_soll().0, "Notizen zu");

    // Foto über den ganzen Bildschirm (Rauschen), dann ein weiterer
    // Browser: beides passt in den Heap
    kern::kern_abschnitt(|| {
        kern::fenster::mit_welt(|w| {
            let mut r = 1u32;
            for f in w.slots.iter_mut().flatten().filter_map(|f| f.fenster.as_mut()) {
                for p in f.bild().px.iter_mut() {
                    r ^= r << 13;
                    r ^= r >> 17;
                    r ^= r << 5;
                    *p = r as u16;
                }
            }
            w.alles();
        })
    });
    d.bis(|| b2.stand.lock().unwrap().1 > 400_000, "Rauschen übertragen");
    let b5 = Browser::neu(port);
    d.bis(|| b5.stand.lock().unwrap().1 > 400_000 && b5.wie_bildschirm(), "neuer Browser mit Rauschen");
    d.bis(|| !b2.verbunden(), "voriger getrennt");
    assert!(kern::neue_abstuerze().is_empty(), "Heap reicht");
    let b2 = b5;

    // Stumme Verbindungen auf Vorrat halten das Bild nicht auf
    let vorrat: Vec<TcpStream> = (0..3).map(|_| TcpStream::connect(("127.0.0.1", port)).unwrap()).collect();
    d.warten(100);
    let t = Instant::now();
    b2.klick((40, hoehe() - 20));
    d.bis(|| offen("ESP32-OS") && b2.wie_bildschirm(), "bedienbar trotz stummer Verbindungen");
    assert!(t.elapsed() < Duration::from_millis(1500), "{:?}", t.elapsed());
    drop(vorrat);
    d.warten(400);
    b2.klick((40, hoehe() - 20));
    d.bis(|| !offen("ESP32-OS"), "Menü zu");

    // Ein Bild dauert am Waveshare fast eine halbe Sekunde. Ein Tipp bleibt
    // auch dann ein Tipp: Wer erst nach dem Bild liest, dass der Finger weg
    // ist, macht langes Drücken daraus (28.12.: Kontextmenü statt Browser)
    fern::TEST_STREIFEN_MS.store(30, Relaxed);
    let mut laengster = Duration::ZERO;
    for _ in 0..4 {
        b2.aufsetzen((40, hoehe() - 20));
        d.bis(|| sys::eingabe::beruehrung().is_some(), "ferner Finger liegt auf");
        let t = Instant::now();
        d.warten(60);
        b2.sende("u");
        d.bis(|| sys::eingabe::beruehrung().is_none(), "ferner Finger ist weg");
        laengster = laengster.max(t.elapsed());
        d.warten(900);
    }
    fern::TEST_STREIFEN_MS.store(0, Relaxed);
    println!("längster Tipp: {laengster:?}");
    assert!(laengster < Duration::from_millis(300), "aus dem Tipp wurde langes Drücken: {laengster:?}");
    d.bis(|| b2.wie_bildschirm(), "wieder gleiches Bild");

    // Auch während ein Bild durchs WLAN geht, das gerade stockt (29.12.: 1
    // von 795 Tipps). Das erste Bild einer Verbindung ist das grösste
    let mut b2 = b2;
    fern::TEST_SENDEN_MS.store(60, Relaxed);
    let mut laengster = Duration::ZERO;
    for _ in 0..4 {
        b2 = Browser::neu(port);
        b2.aufsetzen((40, hoehe() - 20));
        d.bis(|| sys::eingabe::beruehrung().is_some(), "ferner Finger liegt auf");
        let t = Instant::now();
        d.warten(60);
        b2.sende("u");
        d.bis(|| sys::eingabe::beruehrung().is_none(), "ferner Finger ist weg");
        laengster = laengster.max(t.elapsed());
        d.bis(|| b2.bilder() > 0, "das Bild kommt trotzdem ganz an");
        d.warten(600);
    }
    fern::TEST_SENDEN_MS.store(0, Relaxed);
    println!("längster Tipp beim Senden: {laengster:?}");
    assert!(laengster < Duration::from_millis(300), "aus dem Tipp wurde langes Drücken: {laengster:?}");
    d.bis(|| b2.wie_bildschirm(), "wieder gleiches Bild");

    // Stockt das WLAN gleich nach dem Aufsetzen, bleibt ein Wisch ein Wisch
    // (29.12.: Er galt als langes Drücken und startete am Waveshare ein Spiel).
    // Der Startknopf nähme beides an, Tipp und langes Drücken
    let menue = |d: &mut Lauf| {
        d.warten(700);
        offen("ESP32-OS")
    };
    let startknopf = (40, hoehe() - 20);
    let (x, y) = (kern::mass::punkte(200), kern::mass::punkte(60));
    if menue(&mut d) {
        b2.klick(startknopf);
        d.bis(|| !offen("ESP32-OS"), "Menü zu");
        d.warten(400);
    }
    b2.aufsetzen(startknopf);
    d.warten(900);
    b2.sende(&format!("m{x},{y},120"));
    b2.sende("u140");
    assert!(!menue(&mut d), "aus dem Wisch wurde ein Druck auf den Startknopf");
    // Bleibt der Browser ganz weg, gilt der Finger als weg, nicht als Tipp,
    // und was später doch noch kommt, setzt nicht neu auf
    b2.aufsetzen(startknopf);
    d.bis(|| sys::eingabe::beruehrung().is_some(), "ferner Finger liegt auf");
    d.bis(|| sys::eingabe::beruehrung().is_none(), "ohne Lebenszeichen gilt er als weg");
    b2.sende(&format!("m{x},{y},2600"));
    b2.sende("u2700");
    assert!(!menue(&mut d), "aus dem Abriss wurde ein Tipp");
    // Rechte Maustaste und Halten: langes Drücken, auch wenn alles auf
    // einmal ankommt
    b2.aufsetzen(startknopf);
    b2.sende("u700");
    assert!(menue(&mut d), "langes Drücken am Stück");
    b2.klick(startknopf);
    d.bis(|| !offen("ESP32-OS"), "Menü zu");
    d.warten(400);

    // Zeichnet ein Programm fast ohne Pause, geht es trotzdem überall weiter:
    // Wer nach jeder Unterbrechung wieder oben anfängt, kommt nie nach unten
    // (29.12.: Beim Rollen im Browser stand das Bild am Waveshare 1,2 s)
    let punkt = |y: i32| b2.bild.lock().unwrap()[kern::mass::punkte(y) as usize * kern::mass::punkte(640) as usize + kern::mass::punkte(250) as usize];
    kern::starte(&MALER).unwrap();
    d.bis(|| offen("maler"), "Maler");
    sys::eingabe::aktivieren(sys::fenster_liste().iter().find(|w| w.titel == "maler").unwrap().slot);
    d.warten(600);
    fern::TEST_STREIFEN_MS.store(3, Relaxed);
    let mut laengstes = Duration::ZERO;
    for y in [60, 170, 280] {
        for _ in 0..3 {
            let (alt, t) = (punkt(y), Instant::now());
            d.bis(|| punkt(y) != alt, "auch neben einem, der dauernd zeichnet, geht das Bild weiter");
            laengstes = laengstes.max(t.elapsed());
        }
    }
    println!("längstes Stehen: {laengstes:?}");
    MALT.store(false, Relaxed);
    fern::TEST_STREIFEN_MS.store(0, Relaxed);
    d.bis(|| b2.wie_bildschirm(), "wieder gleiches Bild");

    // Abriss mit gehaltenem Finger: Der Finger bleibt nicht liegen und hat
    // auch nichts angetippt
    b2.aufsetzen(startknopf);
    d.bis(|| sys::eingabe::beruehrung().is_some(), "ferner Finger liegt auf");
    b2.s.lock().unwrap().shutdown(std::net::Shutdown::Both).unwrap();
    d.bis(|| sys::eingabe::beruehrung().is_none() && !fern::aktiv(), "losgelassen");
    d.bis(|| fern::stand() == "wartet", "wieder frei");
    assert!(!menue(&mut d), "aus dem Abriss wurde ein Tipp");

    #[cfg(feature = "hati")]
    {
        use desktop::fern_admin::{AdminRemote, Error};
        let token = "0123456789abcdef0123456789abcdef";
        let mut remote = AdminRemote::default();
        let (width, height) = remote.start(token.into()).unwrap();
        let mut image = vec![0; width * height];
        let mut sequence = 0u32;
        let mut matched = false;
        for _ in 0..100 {
            sequence += 1;
            let body = format!("{token},{sequence}\n");
            let reply = remote.step(body.as_bytes()).unwrap();
            zeichnen(reply, width, &mut image);
            let (w, _, pixels) = sys::foto();
            let n = w * kern::mass::punkte(hoehe() - shell::LEISTE_H) as usize;
            if image[..n].iter().zip(&pixels[..n]).all(|(&a, &b)| kern::grafik::von565(a) == b) {
                matched = true;
                break;
            }
            d.takt();
        }
        assert!(matched, "Admin remote reproduces the screen");
        sequence += 1;
        let down = format!("{token},{sequence}\nd{},{}", kern::mass::punkte(300), kern::mass::punkte(200));
        let first = remote.step(down.as_bytes()).unwrap().to_vec();
        assert_eq!(remote.step(down.as_bytes()).unwrap(), first);
        assert!(matches!(remote.step(format!("{token},{sequence}\nu").as_bytes()), Err(Error::OutOfOrder)));
        d.bis(|| sys::eingabe::beruehrung().is_some(), "Admin remote input");
        sequence += 1;
        assert!(remote.step(format!("{token},{sequence}\nu").as_bytes()).is_ok());
        d.bis(|| sys::eingabe::beruehrung().is_none(), "Admin remote release");
        sequence += 1;
        assert!(remote.step(format!("{token},{sequence}\nd300,200").as_bytes()).is_ok());
        d.bis(|| sys::eingabe::beruehrung().is_some(), "Admin remote holds touch");
        assert!(matches!(remote.close("ffffffffffffffffffffffffffffffff"), Err(Error::Ended)));
        assert!(remote.close(token).is_ok());
        d.bis(|| sys::eingabe::beruehrung().is_none(), "Admin remote close releases touch");
        remote.start(token.into()).unwrap();
        let newer = fern::FernSitzung::beginnen();
        assert!(matches!(remote.step(format!("{token},1\n").as_bytes()), Err(Error::Ended)));
        drop(newer);
    }

    // Ein anderer Transport und der HTTP-Browser teilen dieselbe Sitzung.
    let mut andere = fern::FernSitzung::beginnen();
    assert_eq!(andere.nachricht(&format!("d{},{}", kern::mass::punkte(300), kern::mass::punkte(200))), Some(false));
    d.bis(|| sys::eingabe::beruehrung().is_some(), "anderer Transport beruehrt");
    let mut neuer = fern::FernSitzung::beginnen();
    assert!(!andere.ist_aktiv());
    assert_eq!(andere.nachricht("d1,1"), None);
    assert_eq!(andere.nachricht("tX"), None);
    assert!(!andere.tippen());
    d.bis(|| sys::eingabe::beruehrung().is_none(), "Uebernahme laesst alten Finger los");
    assert_eq!(neuer.nachricht(&format!("d{},{}", kern::mass::punkte(300), kern::mass::punkte(200))), Some(false));
    d.bis(|| sys::eingabe::beruehrung().is_some(), "neuer Transport beruehrt");
    drop(andere);
    d.warten(100);
    assert!(sys::eingabe::beruehrung().is_some(), "alte Sitzung laesst neuen Finger nicht los");

    let b_extern = Browser::neu(port);
    d.bis(|| !neuer.ist_aktiv() && sys::eingabe::beruehrung().is_none(), "HTTP uebernimmt anderen Transport");
    assert_eq!(neuer.nachricht("d1,1"), None);
    d.bis(|| b_extern.bilder() > 0, "HTTP nach Uebernahme verbunden");
    b_extern.aufsetzen((300, 200));
    d.bis(|| sys::eingabe::beruehrung().is_some(), "HTTP haelt Finger");
    let mut letzte = fern::FernSitzung::beginnen();
    d.bis(|| !b_extern.verbunden() && sys::eingabe::beruehrung().is_none(), "anderer Transport uebernimmt HTTP");
    assert_eq!(*b_extern.grund.lock().unwrap(), 4000);
    assert_eq!(letzte.nachricht(&format!("d{},{}", kern::mass::punkte(300), kern::mass::punkte(200))), Some(false));
    d.bis(|| sys::eingabe::beruehrung().is_some(), "letzte Sitzung beruehrt");
    drop(neuer);
    d.warten(100);
    assert!(sys::eingabe::beruehrung().is_some(), "abgeloeste Sitzung beeinflusst neue nicht");
    for _ in 0..64 {
        assert_eq!(letzte.nachricht("d10,10"), Some(false));
    }
    assert_eq!(letzte.nachricht("u"), Some(false));
    d.bis(|| sys::eingabe::beruehrung().is_none(), "Loslassen trotz vollem Ring");
    assert_eq!(letzte.nachricht(&format!("d{},{}", kern::mass::punkte(300), kern::mass::punkte(200))), Some(false));
    d.bis(|| sys::eingabe::beruehrung().is_some(), "erneut beruehrt");
    drop(letzte);
    d.bis(|| sys::eingabe::beruehrung().is_none(), "Ende der Sitzung laesst Finger los");

    // Unsinn statt eines Rahmens: Verbindung zu, das Programm läuft weiter
    let b3 = Browser::neu(port);
    d.bis(|| b3.bilder() > 0, "dritter Browser");
    b3.s.lock().unwrap().write_all(&[0x01, 0x02, 0xFF, 0xFF, 0xFF]).unwrap();
    d.bis(|| !b3.verbunden(), "Protokollfehler: getrennt");

    // Beenden, während ein Browser verbunden ist: Verbindung und Port zu
    let b4 = Browser::neu(port);
    d.bis(|| b4.bilder() > 0, "vierter Browser");
    let slot = sys::fenster_liste().iter().find(|w| w.titel.starts_with("Remote control")).expect("Fenster").slot;
    sys::eingabe::aktivieren(slot);
    d.warten(300);
    b4.klick(knopf("Remote control", 2).expect("Beenden"));
    d.bis(|| !offen("Remote control") && fern::schluessel().is_empty(), "beendet");
    d.bis(|| !b4.verbunden(), "Browser getrennt");
    d.warten(300);
    assert!(TcpStream::connect(("127.0.0.1", port)).is_err(), "Port zu");
    assert!(!fern::aktiv() && kern::neue_abstuerze().is_empty());
}

/// Zum Ansehen im Browser am PC: `cargo test --release -p desktop --test fern
/// -- --ignored`, dann `http://127.0.0.1:48081/esp32test/` öffnen
/// (`FERN_SEKUNDEN`, sonst 120).
#[test]
#[ignore = "läuft zum Ansehen"]
fn vorfuehren() {
    fern::TEST_PORT.store(48_081, Relaxed);
    let mut d = aufbauen("z75v");
    kern::starte_name("fern").unwrap();
    let s = std::env::var("FERN_SEKUNDEN").ok().and_then(|s| s.parse().ok()).unwrap_or(120);
    d.warten(s * 1000);
}
