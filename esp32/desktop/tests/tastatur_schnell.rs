//! Q2.1 (PC): Schnelltippen auf der Bildschirmtastatur. 20 Tasten pro
//! Sekunde, dazwischen zwei Finger gleichzeitig und Tippen direkt nach dem
//! Wechsel auf Grossbuchstaben (Shift) oder Zahlen (123), während die
//! Tastatur noch neu zeichnet. Danach: kein Absturz, Tastatur und Editor
//! laufen noch, und ein langsam getippter Text kommt richtig an.

use desktop::gesten::Gesten;
use desktop::tastatur::{HOEHE, sondertaste, tastenmitte};
use kern::{KernAlloc, ProgrammEintrag, sys};
use kolibri::boxlib::{EditBox, edit_box_draw, edit_box_key, edit_box_mouse};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// Text im Editor (für die Prüfung am Ende).
static TEXT: Mutex<Vec<u8>> = Mutex::new(Vec::new());

fn editor() {
    let mut puffer = vec![0u8; 4096];
    let mut ed = EditBox {
        width: 400, left: 10, top: 10, color: 0xFFFFFF, shift_color: 0x94AECE, focus_border_color: 0x3A7AC0,
        blur_border_color: 0x8A8A8A, text_color: 0x3000_0000, max: 4000, text: puffer.as_mut_ptr(),
        mouse_variable: core::ptr::null_mut(), flags: 0, size: 0, pos: 0, offset: 0, cl_curs_x: 0, cl_curs_y: 0,
        shift: 0, shift_old: 0, height: 0, char_width: 0,
    };
    sys::maske(0x27);
    loop {
        match sys::warte_ereignis() {
            1 => {
                sys::neuzeichnen(1);
                sys::fenster(20 << 16 | 599, 10 << 16 | 99, 0x33 << 24 | 0xF0F0F0, 0, Some("Notiz"));
                edit_box_draw(&mut ed);
                sys::neuzeichnen(2);
            }
            2 => {
                edit_box_key(&mut ed, sys::taste());
                *TEXT.lock().unwrap() = puffer[..ed.size as usize].to_vec();
            }
            6 => edit_box_mouse(&mut ed),
            _ => {}
        }
    }
}

static P: &[ProgrammEintrag] = &[
    ProgrammEintrag { name: "editor", heap_kb: 256, bild_kb: 0, stapel_kb: 128, start: editor },
    ProgrammEintrag { name: "@tastatur", heap_kb: 512, bild_kb: 0, stapel_kb: 128, start: desktop::tastatur::dienst },
    ProgrammEintrag { name: "@taskbar", heap_kb: 512, bild_kb: 0, stapel_kb: 128, start: desktop::leiste::taskbar },
];

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(5), "Zeitüberschreitung: {was}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Einfacher Zufall (fest, damit der Lauf wiederholbar ist).
struct Zufall(u64);
impl Zufall {
    fn n(&mut self, m: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % m as u64) as usize
    }
}

fn laeuft(name: &str) -> bool {
    kern::liste().iter().any(|p| p.name == name && !p.endet)
}

#[test]
fn schnelltippen_ohne_absturz() {
    kern::init(&kern::PC, P);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    for p in ["@taskbar", "@tastatur", "editor"] {
        kern::starte_name(p).unwrap();
    }
    std::thread::sleep(Duration::from_millis(400));
    let mut g = Gesten::default();
    let mut t = 1000u64;
    // ins Textfeld tippen → Tastatur erscheint
    g.schritt(t, [Some((85, 78)), None]);
    t += 80;
    std::thread::sleep(Duration::from_millis(5));
    g.schritt(t, [None, None]);
    t += 200;
    bis(|| sys::tastatur_soll().0, "Tastatur erscheint");
    std::thread::sleep(Duration::from_millis(300));
    let oben = desktop::tastatur::oben();
    let auf = |(x, y): (i32, i32)| (x, oben + y);
    let buchstaben: Vec<(i32, i32)> =
        "qwertzuiopasdfghjklyxcvbnm1234567890".chars().filter_map(|c| tastenmitte(c, 640)).map(|(_, x, y)| auf((x, y))).collect();
    let shift = auf(sondertaste("shift", 640));
    let zahlen = auf(sondertaste("123", 640));
    let rueck = auf(sondertaste("rueck", 640));
    let enter = auf(sondertaste("enter", 640));
    let mut z = Zufall(0x9E37_79B9_7F4A_7C15);
    let start = Instant::now();
    let dauer = Duration::from_secs(std::env::var("Q21_SEKUNDEN").ok().and_then(|s| s.parse().ok()).unwrap_or(20));
    let mut tasten = 0u32;
    while start.elapsed() < dauer {
        let p1 = buchstaben[z.n(buchstaben.len())];
        let art = z.n(10);
        let finger = match art {
            // zwei Finger gleichzeitig
            0 => [Some(p1), Some(buchstaben[z.n(buchstaben.len())])],
            1 => [Some(shift), None],
            2 => [Some(zahlen), None],
            3 => [Some(rueck), None],
            4 => [Some(enter), None],
            5 => {
                // Rollover: B setzt auf, bevor A weg ist
                let b = buchstaben[z.n(buchstaben.len())];
                g.schritt(t, [Some(p1), None]);
                t += 20;
                std::thread::sleep(Duration::from_millis(20));
                g.schritt(t, [Some(p1), Some(b)]);
                t += 20;
                std::thread::sleep(Duration::from_millis(20));
                [Some(b), None]
            }
            _ => [Some(p1), None],
        };
        // 20 Tasten pro Sekunde: 25 ms drücken, 25 ms los
        g.schritt(t, finger);
        t += 25;
        std::thread::sleep(Duration::from_millis(25));
        g.schritt(t, [None, None]);
        t += 25;
        std::thread::sleep(Duration::from_millis(25));
        tasten += 1;
        // nach Shift/123 sofort (5 ms) weitertippen, während neu gezeichnet wird
        if art == 1 || art == 2 {
            g.schritt(t, [Some(p1), None]);
            t += 5;
            std::thread::sleep(Duration::from_millis(5));
            g.schritt(t, [None, None]);
            t += 25;
            std::thread::sleep(Duration::from_millis(25));
            tasten += 1;
        }
        assert!(kern::neue_abstuerze().is_empty(), "Absturz nach {tasten} Tasten");
    }
    eprintln!("{tasten} Tasten in {:?}", start.elapsed());
    g.schritt(t, [None, None]);
    t += 1000;
    std::thread::sleep(Duration::from_millis(500));
    assert!(laeuft("@tastatur"), "Tastatur läuft noch");
    assert!(laeuft("editor"), "Editor läuft noch");
    let soll = "hallo";
    // Zustand unbekannt (gross/123): so lange „a“ tippen und löschen, bis „a“ kommt
    let a = auf(tastenmitte('a', 640).map(|(_, x, y)| (x, y)).unwrap());
    let tippe = |g: &mut Gesten, t: &mut u64, p: (i32, i32)| {
        g.schritt(*t, [Some(p), None]);
        *t += 80;
        std::thread::sleep(Duration::from_millis(10));
        g.schritt(*t, [None, None]);
        *t += 200;
        std::thread::sleep(Duration::from_millis(30));
        // Klick loslassen (Gesten lässt ihn erst im nächsten Schritt los)
        g.schritt(*t, [None, None]);
        *t += 100;
        std::thread::sleep(Duration::from_millis(150));
    };
    for versuch in 0..4 {
        let vorher = TEXT.lock().unwrap().len();
        tippe(&mut g, &mut t, a);
        let nachher = TEXT.lock().unwrap().clone();
        if nachher.len() > vorher && *nachher.last().unwrap() == b'a' {
            break;
        }
        // falsche Ebene: weiterschalten (123 → abc, Gross → normal per Shift)
        tippe(&mut g, &mut t, if versuch % 2 == 0 { zahlen } else { shift });
    }
    // alles löschen (Rück halten, bis der Editor leer ist, Z129)
    g.schritt(t, [Some(rueck), None]);
    let ab = Instant::now();
    while !TEXT.lock().unwrap().is_empty() && ab.elapsed() < Duration::from_secs(40) {
        std::thread::sleep(Duration::from_millis(20));
    }
    t += 1000;
    g.schritt(t, [None, None]);
    std::thread::sleep(Duration::from_millis(200));
    assert!(TEXT.lock().unwrap().is_empty(), "Text gelöscht: {:?}", String::from_utf8_lossy(&TEXT.lock().unwrap()));
    for c in soll.chars() {
        tippe(&mut g, &mut t, auf(tastenmitte(c, 640).map(|(_, x, y)| (x, y)).unwrap()));
    }
    assert_eq!(String::from_utf8_lossy(&TEXT.lock().unwrap()), soll);
    assert!(kern::neue_abstuerze().is_empty());
}

/// Board-Autopilot für Q2.1 (`Q21_AUTOPILOT_NEU=1` schreibt
/// `werkzeuge/board/q21_autopilot.txt` und `q21_ende_ms.txt`):
/// Startmenü → Notizen (Lage wie im S3-Lauf), Textfeld antippen, dann ein
/// Block Schnelltippen (`Q21_BLOCK_SEKUNDEN`, Standard 60) wie im PC-Test,
/// `Q21_RUNDEN`-mal wiederholt (Standard 10, also 10 Minuten) – nur Zeichen,
/// Shift, 123, Rück und Enter (nie Layout: das schreibt die Einstellungen;
/// nie „Weg“ oder Speichern; die Notiz wird nicht gespeichert). Am Ende
/// langsam: Shift und „q“ (danach ist die Tastatur aus jeder Ebene auf
/// „normal“), Enter, „esp32 os test“ – das Schlussfoto zeigt diese Zeile.
#[test]
fn board_autopilot_schreiben() {
    if std::env::var_os("Q21_AUTOPILOT_NEU").is_none() {
        return;
    }
    let zahl = |n: &str, d: u64| std::env::var(n).ok().and_then(|s| s.parse().ok()).unwrap_or(d);
    let (block_s, runden) = (zahl("Q21_BLOCK_SEKUNDEN", 60), zahl("Q21_RUNDEN", 10));
    // Q21_ZIEL=browser: Adressleiste des Browsers (startet nach dem WLAN,
    // q21_lauf.ps1 -Browser) statt der Notizen; ohne Enter (das liesse den
    // Browser eine Seite laden, die Tastatur ginge zu)
    let ziel = std::env::var("Q21_ZIEL").unwrap_or_default();
    // „feld“: Textfeld einer Seite (q21_lauf.ps1 -Browser -Seite <data:-URL>,
    // Feld bei y 258–298, die Seite baut bei jeder Eingabe ihr DOM neu) –
    // die Tastatur liegt dann ganz oben (Feld unterhalb ihrer Höhe)
    let feld = ziel == "feld";
    let browser = ziel == "browser" || feld;
    // Tastatur in den Notizen: ganz unten über der Taskleiste (das Textfeld
    // reicht bis unter y_unten), wie im S3-Lauf; beim Browser liegt die
    // Adressleiste oben (y 49–75), die Tastatur über der Taskleiste
    let oben = if feld {
        0
    } else if browser {
        360 - desktop::shell::LEISTE_H - HOEHE
    } else {
        360 - HOEHE
    };
    assert_eq!(oben, if feld { 0 } else if browser { 78 } else { 126 }, "Lage der Tastatur");
    // Adressleiste (Pressefoto des Browsers, 640×360) bzw. Textfeld der Seite
    // (Feld laut Board-Foto 29.11.: x 5–173, y 259–285)
    let adressleiste = if feld { (80, 272) } else { (440, 62) };
    let auf = |(x, y): (i32, i32)| (x, oben + y);
    let taste = |c: char| auf(tastenmitte(c, 640).map(|(_, x, y)| (x, y)).unwrap_or_else(|| panic!("keine Taste für {c}")));
    let buchstaben: Vec<(i32, i32)> = "qwertzuiopasdfghjklyxcvbnm1234567890".chars().map(taste).collect();
    let shift = auf(sondertaste("shift", 640));
    let zahlen = auf(sondertaste("123", 640));
    let rueck = auf(sondertaste("rueck", 640));
    let enter = auf(sondertaste("enter", 640));
    let mut ev: Vec<String> = Vec::new();
    let tipp = |ev: &mut Vec<String>, t: u64, (x, y): (i32, i32), ms: u64| {
        ev.push(format!("{t}:{x}:{y}:1"));
        ev.push(format!("{}:{x}:{y}:0", t + ms));
    };
    let beginn = if browser {
        // Browser startet nach dem WLAN (~15 s) und lädt die Startseite
        tipp(&mut ev, 30_000, adressleiste, 120);
        33_000u64
    } else {
        // Startmenü, Notizen, Textfeld (Koordinaten aus s3_autopilot.txt)
        tipp(&mut ev, 4000, (40, 340), 120);
        tipp(&mut ev, 5500, (109, 231), 120);
        tipp(&mut ev, 8800, (401, 188), 120);
        11_000u64
    };
    let mut z = Zufall(0x9E37_79B9_7F4A_7C15);
    let mut t = beginn;
    let block_ende = beginn + block_s * 1000;
    while t < block_ende - 200 {
        let p1 = buchstaben[z.n(buchstaben.len())];
        let art = z.n(10);
        match art {
            0 => {
                let (a, b) = (p1, buchstaben[z.n(buchstaben.len())]);
                ev.push(format!("{t}:{}:{}:{}:{}", a.0, a.1, b.0, b.1));
                ev.push(format!("{}:{}:{}:0", t + 25, a.0, a.1));
            }
            1 => tipp(&mut ev, t, shift, 25),
            2 => tipp(&mut ev, t, zahlen, 25),
            3 => tipp(&mut ev, t, rueck, 25),
            // Enter: neue Zeile (Notizen rücken die Zeile nach oben, die
            // Tastatur kann die Lage wechseln)
            4 => tipp(&mut ev, t, if browser { rueck } else { enter }, 25),
            // Rollover wie beim schnellen Tippen: B setzt auf, bevor A weg ist
            5 => {
                let b = buchstaben[z.n(buchstaben.len())];
                ev.push(format!("{t}:{}:{}:1", p1.0, p1.1));
                ev.push(format!("{}:{}:{}:{}:{}", t + 20, p1.0, p1.1, b.0, b.1));
                ev.push(format!("{}:{}:{}:1", t + 40, b.0, b.1));
                ev.push(format!("{}:{}:{}:0", t + 60, b.0, b.1));
                t += 30;
            }
            _ => tipp(&mut ev, t, p1, 25),
        }
        t += 50;
        if art == 1 || art == 2 {
            tipp(&mut ev, t, p1, 5);
            t += 30;
        }
    }
    ev.push(format!("{beginn}:{block_ende}:{runden}:7"));
    // Schluss (Zeiten ohne die Wiederholung; der Autopilot schiebt sie nach hinten)
    let mut t = block_ende + 3000;
    if browser {
        // Adressleiste neu antippen (Tastatur bleibt), dann wie unten
        tipp(&mut ev, t, adressleiste, 120);
        t += 1500;
    }
    for p in [shift, taste('q'), if browser { taste(' ') } else { enter }] {
        tipp(&mut ev, t, p, 100);
        t += 600;
    }
    for c in "esp32 os test".chars() {
        tipp(&mut ev, t, taste(c), 100);
        t += 600;
    }
    let ende = t + (runden - 1) * block_s * 1000;
    eprintln!("Board-Autopilot: {} Ereignisse, Ende {ende} ms", ev.len());
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../werkzeuge/board");
    let name = if feld {
        "q21_feld"
    } else if browser {
        "q21_browser"
    } else {
        "q21"
    };
    std::fs::write(dir.join(format!("{name}_autopilot.txt")), ev.join(",")).unwrap();
    std::fs::write(dir.join(format!("{name}_ende_ms.txt")), ende.to_string()).unwrap();
}
