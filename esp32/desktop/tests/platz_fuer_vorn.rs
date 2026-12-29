//! Hat das Fenster vorn am Waveshare genug Platz, um flüssig zu sein, wenn der
//! Speicher schon anderem gehört? Am 28.12. nicht:
//! * Kalender neben Startmenü, Übersicht und Tastatur, alle vorgezeichnet: 4 MB
//!   frei, am Stück 1,5; das zweite Bild des Fensters braucht 1,7. Der Monat
//!   sprang um, 3 bis 4 Bilder nach dem Finger.
//! * Einstellungen, Dateien, Taskmanager über drei offenen Programmen: kein
//!   Platz für die Rollfläche, 14 statt 80 Bilder in 1,3 s.
#![cfg(target_pointer_width = "64")]
mod rollen_gemeinsam;

use kern::mass::Mass;
use kern::{KernAlloc, Plattform, ProgrammEintrag, blaettern};
use desktop::gesten::Gesten;
use rollen_gemeinsam::{Anzeige, MS};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

const KB: usize = 1024;
/// Freier PSRAM am Stück, wenn die Anzeige steht (Log k10: 20992 KB).
const PSRAM: usize = 20_992 * KB;
/// Was die Firmware selbst belegt und es am PC nicht gibt: Ausgabe, Funk,
/// Dateisysteme (k10 nach 20 s, verglichen mit diesem Test).
const FIRMWARE: usize = 1100 * KB;
/// Bilder dieses Tests, die am Gerät nicht im Heap liegen.
const TEST: usize = 3 * 1280 * 720 * 2 + 16 * KB;

/// Was sonst noch im Heap des Systems liegt (WLAN, offene Verbindungen).
static SONST: AtomicUsize = AtomicUsize::new(0);

fn frei_gesamt() -> usize {
    let belegt = kern::bereichspool::system_ausserhalb().saturating_sub(TEST);
    (PSRAM - kern::bereichspool::groesse(PSRAM) - FIRMWARE).saturating_sub(belegt + SONST.load(Relaxed))
}

/// Log k11 beim Fehlstart des Browsers: 3608 KB frei, am Stück 1824.
fn frei_block() -> usize {
    frei_gesamt() * 1824 / 3608
}

fn bereich_holen(n: usize) -> *mut u8 {
    kern::bereichspool::bereich_holen(n).map_or(std::ptr::null_mut(), |a| a as *mut u8)
}

fn bereich_frei(p: *mut u8, n: usize) {
    assert!(kern::bereichspool::bereich_frei(p as usize, n));
}

static GERAET: Plattform = Plattform { system_frei: frei_block, system_frei_gesamt: frei_gesamt, bereich_holen, bereich_frei, ..kern::PC };

struct Lauf {
    a: Anzeige,
    g: Gesten,
    t: u64,
}

impl Lauf {
    /// Ein Bild; true, wenn es etwas Neues zeigte.
    fn bild(&mut self) -> bool {
        // (die Messwerte wüchsen sonst mitten im Pool)
        self.a.arbeit.clear();
        self.a.schritt()
    }

    fn ruhe(&mut self, ms: u64) {
        let (beginn, mut seit) = (Instant::now(), Instant::now());
        while seit.elapsed() < Duration::from_millis(ms) && beginn.elapsed() < Duration::from_secs(20) {
            self.t += MS;
            self.g.schritt(self.t, [None, None]);
            if self.bild() {
                seit = Instant::now();
            }
            std::thread::sleep(Duration::from_millis(4));
        }
    }

    /// Wischt einmal quer durch den Kalender (`nach` = -1: zum nächsten
    /// Monat): In wie vielen Bildern hing die Seite am Finger, in wie vielen
    /// davon lag fertiges Glas darunter?
    fn wischt(&mut self, nach: i32) -> (u32, u32) {
        let (mut haengt, mut glas) = (0, 0);
        for i in 0..16 {
            self.t += MS;
            self.g.schritt(self.t, [(i < 12).then_some((400 + (nach * 20 * i).clamp(-200, 200), 200)), None]);
            self.bild();
            haengt += u32::from(blaettern::lage().is_some());
            glas += u32::from(blaettern::glas_fertig() == Some(true));
            std::thread::sleep(Duration::from_millis(8));
        }
        self.ruhe(600);
        (haengt, glas)
    }

    /// Rollt die Liste bei (x, y) mit dem Finger: Steht sie im Ring, und liegt
    /// darunter fertiges Glas?
    fn rollt(&mut self, (x, y): (i32, i32)) -> bool {
        let mut im_ring = false;
        // (sonst hielte das System das Gerät mitten im Wischen für unbenutzt)
        let vorher = kern::fenster::BERUEHRT.load(Relaxed);
        for i in 0..60 {
            self.t += MS;
            self.g.schritt(self.t, [(i < 40).then_some((x, y - 4 * i)), None]);
            self.bild();
            im_ring |= kern::rollflaeche::stand().is_some_and(|s| s.zeigt) && kern::rollflaeche::grund_fertig() == Some(true);
            std::thread::sleep(Duration::from_millis(4));
        }
        assert_eq!(kern::fenster::BERUEHRT.load(Relaxed), vorher + 2, "Ein Wisch zählt als Aufsetzen und Loslassen");
        im_ring
    }

    /// Nur Zeit vergehen lassen, auch wenn sich dauernd etwas bewegt.
    fn warten(&mut self, ms: u64) {
        let t = Instant::now();
        while t.elapsed() < Duration::from_millis(ms) {
            self.ruhe(4);
        }
    }
}

fn stand() -> String {
    let p = kern::bereichspool::stand().unwrap();
    let grosse: Vec<String> = kern::grosse_bloecke().into_iter().take(12).map(|(kb, n)| format!("{kb}×{n}")).collect();
    format!("[System frei {} KB, Pool frei {} KB (Block {}, System {}), Kern-System {} KB, {}]", frei_gesamt() / KB, p.0 / KB, p.1 / KB, p.2 / KB, (kern::system_belegt() as usize - TEST) / KB, grosse.join(" "))
}

#[test]
fn vorn_ist_immer_platz() {
    // Ohne `--nocapture` sammelt der Testrahmen die Ausgabe in einem wachsenden
    // Puffer. Der zählt hier zum System und lag am Ende mit 59 bis 112 KB
    // mitten im Pool: Der Browser bekam 7 statt 10,7 MB (26.12.)
    if !std::env::args().any(|a| a == "--nocapture") {
        let name = std::thread::current().name().unwrap().to_string();
        let r = std::process::Command::new(std::env::current_exe().unwrap()).args([&name, "--exact", "--nocapture"]).output().unwrap();
        assert!(r.status.success(), "{}{}", String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
        return;
    }
    let wurzel = std::env::temp_dir().join(format!("esp32os_platz_fuer_vorn_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::create_dir_all(wurzel.join("viele")).unwrap();
    for i in 0..60 {
        std::fs::write(wurzel.join(format!("viele/datei_{i:02}.txt")), "x").unwrap();
    }
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nlanguage=de\nmotion=1\n").unwrap();
    kern::mass::display_setzen(Mass::ZWEI);
    let n = kern::bereichspool::groesse(PSRAM);
    // (am Kern vorbei: er zählte ihn sonst zum System)
    // SAFETY: gültige Grösse, lebt bis zum Ende des Tests.
    let pool = unsafe { System.alloc_zeroed(Layout::from_size_align(n, 64).unwrap()) };
    assert!(!pool.is_null());
    let programme = desktop::PROGRAMME.iter().map(|e| ProgrammEintrag { heap_kb: if e.name == "@icon" { desktop::ICON_KB } else { e.heap_kb }, ..*e });
    kern::init(&GERAET, Box::leak(programme.collect::<Box<[_]>>()));
    kern::fenster::bildschirm(640, 360);
    // (ihre Bilder vor dem Pool, sonst lägen sie darin)
    let mut d = Lauf { a: Anzeige::neu(), g: Gesten::default(), t: 1000 };
    kern::bereichspool::anlegen(pool as usize, n);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    desktop::konfig::laden();
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    desktop::startmenue::VORZEICHNEN.store(true, std::sync::atomic::Ordering::Relaxed);
    kern::starte_name("@start").unwrap();
    d.ruhe(2500);
    println!("Desktop bereit: {}", stand());
    d.ruhe(4000);
    SONST.store(frei_gesamt().saturating_sub(1150 * KB), Relaxed);
    let tastatur = || kern::fenster::mit_welt(|w| w.slots.iter().flatten().any(|f| f.name == "@tastatur" && f.fenster.is_some()));
    let t = Instant::now();
    while !tastatur() && t.elapsed() < Duration::from_secs(15) {
        d.ruhe(100);
    }
    println!("alles vorgezeichnet: Tastatur {}, {} KARTE {}", tastatur(), stand(), kern::bereichspool::karte());
    // Wie nach dem Tipp auf sein Symbol
    kern::fenster::BERUEHRT.fetch_add(1, Relaxed);
    let kalender = kern::starte_name("kalender").unwrap();
    let mut ohne = Vec::new();
    for runde in 0..4 {
        // (so lange, bis alles wieder daliegt, was in Ruhe entsteht)
        d.warten(3500);
        let vorher = (desktop::kalender::monat_zuletzt(), blaettern::GEBLAETTERT.load(Relaxed));
        println!("Runde {runde}: Bild des Menüs {}, Tastatur {}, {}", kern::glas::merkbild_kennung().is_some(), tastatur(), stand());
        let (haengt, glas) = d.wischt(if runde % 2 == 0 { -1 } else { 1 });
        assert_ne!(format!("{:?}", desktop::kalender::monat_zuletzt()), format!("{:?}", vorher.0), "Runde {runde}: kein anderer Monat");
        if haengt < 8 || glas < haengt || blaettern::GEBLAETTERT.load(Relaxed) != vorher.1 + 1 {
            ohne.push(format!("Runde {runde}: {haengt} Bilder am Finger, {glas} mit Glas, {} KARTE {}", stand(), kern::bereichspool::karte()));
        }
    }
    assert!(ohne.is_empty(), "Der Monat hängt nicht am Finger:\n{}", ohne.join("\n"));
    kern::beende(kalender);
    d.warten(1500);

    // Drei Programme offen, darüber eines, das rollt
    let starten = |d: &mut Lauf, n: &str, parameter: &str, ms| {
        kern::fenster::BERUEHRT.fetch_add(1, Relaxed);
        let pid = kern::starte_mit(desktop::PROGRAMME.iter().find(|e| e.name == n).unwrap(), parameter).unwrap();
        d.warten(ms);
        pid
    };
    for n in ["uhr", "wetter", "notizen"] {
        starten(&mut d, n, "", 2000);
    }
    // Beim zweiten Mal ist schon geräumt, bevor die Rollfläche entsteht (das Glas
    // des Fensters brauchte es): Das Bild des Startmenüs liegt dann mitten im
    // freien Platz. In drei von 58 Läufen blieb der Taskmanager so ohne
    const VIER: [(&str, &str, (i32, i32)); 4] = [("einstellungen", "style", (400, 280)), ("dateimanager", "/sys/viele", (300, 280)), ("taskmanager", "", (300, 260)), ("appstore", "", (400, 280))];
    for ((n, parameter, p), geraeumt) in VIER.map(|v| (v, false)).into_iter().chain(VIER.map(|v| (v, true))) {
        kern::fenster::BERUEHRT.fetch_add(1, Relaxed);
        if geraeumt {
            kern::rollflaeche::test_geraeumt();
        }
        let menue = kern::glas::merkbild_kennung().is_some();
        let pid = kern::starte_mit(desktop::PROGRAMME.iter().find(|e| e.name == n).unwrap(), parameter).unwrap();
        d.warten(2500);
        println!("{n} (geräumt {geraeumt}, Menü lag da {menue}): bereit {:?}, {} KARTE {}", kern::rollflaeche::bereit(), stand(), kern::bereichspool::karte());
        let bereit = kern::rollflaeche::bereit().is_some();
        if !(d.rollt(p) && bereit) {
            ohne.push(format!("{n} (geräumt {geraeumt}): {} KARTE {}", stand(), kern::bereichspool::karte()));
        }
        kern::beende(pid);
        d.warten(1500);
    }
    starten(&mut d, "kalender", "", 2500);
    for runde in 0..4 {
        println!("Kalender darüber, Runde {runde}: {} KARTE {}", stand(), kern::bereichspool::karte());
        let (haengt, glas) = d.wischt(if runde % 2 == 0 { -1 } else { 1 });
        if haengt < 8 || glas < haengt {
            ohne.push(format!("Kalender, Runde {runde}: {haengt} Bilder am Finger, {glas} mit Glas, {} KARTE {}", stand(), kern::bereichspool::karte()));
        }
        d.warten(1500);
    }
    let _ = std::fs::remove_dir_all(&wurzel);
    assert!(ohne.is_empty(), "Rollt ohne Rollfläche oder ohne fertiges Glas:\n{}", ohne.join("\n"));
}
