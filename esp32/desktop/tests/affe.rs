//! Affentest: tippt, wischt, hält und tippt mit zwei Fingern zufällig in
//! allen Programmen, auf dem Desktop, in Menüs, Einstellungen und auf der
//! Tastatur. Nichts darf abstürzen oder stehen bleiben. Der Zufall ist fest
//! (`AFFE_SAAT`, Vorgabe 1; `AFFE_SCHRITTE`, Vorgabe 250); bei einem Fehler
//! stehen die letzten Schritte in der Meldung. `AFFE_BILDER=<Ordner>` legt
//! alle 40 Schritte ein Bild ab, zum Ansehen.
//!
//! Ohne Programme, die am PC ins Heimnetz griffen oder einen Port öffneten.

use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use desktop::gesten::Gesten;
use kern::{KernAlloc, sys};
use std::collections::{BTreeMap, VecDeque};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

type P2 = (i32, i32);

const OHNE: &[&str] = &["netzwerk", "wol", "fern", "dateiserver", "meshtastic", "http_tcp_demo", "netz_laden", "absturz_test", "endlostest", "browser"];

fn warten(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

struct Zufall(u64);

impl Zufall {
    fn n(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % n.max(1)
    }
    fn ort(&mut self) -> P2 {
        (self.n(640) as i32, self.n(360) as i32)
    }
}

struct Finger {
    g: Gesten,
    t: u64,
}

impl Finger {
    fn lage(&mut self, p: [Option<P2>; 2], ms: u64) {
        self.g.schritt(self.t, p);
        self.t += ms;
        warten(ms);
    }
    fn los(&mut self) {
        self.lage([None, None], 40);
        self.lage([None, None], 40);
    }
    fn wischen(&mut self, a: P2, b: P2, schritte: i32) {
        for i in 0..=schritte {
            self.lage([Some((a.0 + (b.0 - a.0) * i / schritte, a.1 + (b.1 - a.1) * i / schritte)), None], 16);
        }
        self.los();
    }
}

/// Mitten aller Knöpfe auf dem Bildschirm mit Programm und Kennung.
fn knoepfe() -> Vec<(u32, u32, P2)> {
    kern::kern_abschnitt(|| {
        kern::fenster::mit_welt(|w| {
            let mut v = Vec::new();
            for s in w.slots.iter().flatten() {
                for f in s.fenster.iter().filter(|f| !f.minimiert) {
                    v.extend(f.knoepfe.iter().map(|k| (s.pid, k.id, (f.x + k.x + k.w / 2, f.y + k.y + k.h / 2))));
                }
            }
            v
        })
    })
}

#[test]
fn affe() {
    let zahl = |n: &str, v: usize| std::env::var(n).ok().and_then(|s| s.parse().ok()).unwrap_or(v);
    let (saat, schritte) = (zahl("AFFE_SAAT", 1), zahl("AFFE_SCHRITTE", 250));
    let wurzel = std::env::temp_dir().join(format!("esp32os_affe_{}_{saat}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    for o in ["sys/settings", "sys/Notizen", "karte/Bilder"] {
        std::fs::create_dir_all(wurzel.join(o)).unwrap();
    }
    let stil = saat % 3;
    std::fs::write(wurzel.join("sys/settings/esp32os.ini"), format!("[system]\nsetup=1\nstyle={stil}\nlanguage={}\nwidgets=2047\ndark={}\n", if saat % 2 == 0 { "de" } else { "en" }, saat / 3 % 2)).unwrap();
    std::fs::write(wurzel.join("sys/Notizen/Einkauf.txt"), "Milch\nBrot\nÄpfel\n").unwrap();
    // eigene Kopie: Der Affe darf löschen und überschreiben
    for e in std::fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/bilder")).unwrap().flatten().filter(|e| e.path().is_file()) {
        std::fs::copy(e.path(), wurzel.join("karte/Bilder").join(e.file_name())).unwrap();
    }
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel.join("sys"));
    kern::datei::einhaengen("/rd/1", &wurzel.join("sys"));
    kern::datei::einhaengen("/sd0/1", &wurzel.join("karte"));
    kern::datei::speicher_info_setzen(|_| Some((30_000 << 20, 14_800 << 20)));
    let programme: Vec<_> = desktop::anwendungen().into_iter().filter(|a| !OHNE.contains(&a.programm)).collect();
    let namen: Vec<&'static str> = programme.iter().map(|a| a.programm).collect();
    desktop::shell::anwendungen_setzen(&programme);
    kern::zeit::unix_setzen(kern::zeit::tage_aus_datum(2026, 12, 22) * 86_400 + 13 * 3600);
    desktop::widgets::wetter_setzen_test(5.0, 61);
    kern::starte_name("@start").unwrap();
    warten(2500);

    // Wächter: bleibt ein Schritt 25 s stehen, die letzten Schritte zeigen
    let verlauf: Arc<Mutex<VecDeque<String>>> = Arc::default();
    static SCHRITT: AtomicU32 = AtomicU32::new(0);
    let v = verlauf.clone();
    std::thread::spawn(move || {
        let (mut alt, mut seit) = (0, Instant::now());
        loop {
            warten(500);
            let n = SCHRITT.load(Relaxed);
            if n == u32::MAX {
                return;
            }
            if n != alt {
                (alt, seit) = (n, Instant::now());
            } else if seit.elapsed() > Duration::from_secs(25) {
                eprintln!("STEHT bei Schritt {n} (Saat {saat}): {:#?}", v.lock().unwrap());
                std::process::exit(3);
            }
        }
    });

    let mut z = Zufall(0x9E37_79B9_7F4A_7C15 ^ (saat as u64).wrapping_mul(0xD134_2543_DE82_EF95));
    let mut f = Finger { g: Gesten::default(), t: 1000 };
    let mut gesperrt = 0;
    let bilder = std::env::var("AFFE_BILDER").ok();
    let mut benutzt: BTreeMap<&'static str, u32> = BTreeMap::new();
    for i in 1..=schritte {
        let was = match z.n(100) {
            0..=9 => {
                let n = namen[z.n(namen.len())];
                let offen = kern::liste().iter().filter(|p| !p.name.starts_with('@')).count();
                if offen < 5 {
                    desktop::shell::starten(n);
                    warten(250);
                    format!("starten {n}")
                } else {
                    // eines schliessen (Knopf 1 = Kreuz)
                    let k: Vec<_> = knoepfe().into_iter().filter(|k| k.1 == 1).collect();
                    let Some(k) = k.get(z.n(k.len())) else { continue };
                    f.lage([Some(k.2), None], 60);
                    f.los();
                    format!("schliessen {k:?}")
                }
            }
            10..=59 => {
                let k = knoepfe();
                let Some(&(pid, id, o)) = k.get(z.n(k.len())) else { continue };
                f.lage([Some(o), None], 60);
                f.los();
                let n = kern::liste().iter().find(|p| p.pid == pid).map_or("?", |p| p.name);
                *benutzt.entry(n).or_default() += 1;
                format!("Knopf {n} {id} {o:?}")
            }
            60..=74 => {
                let o = z.ort();
                f.lage([Some(o), None], 60);
                f.los();
                format!("tippen {o:?}")
            }
            75..=87 => {
                let (a, b, n) = (z.ort(), z.ort(), 2 + z.n(12) as i32);
                f.wischen(a, b, n);
                format!("wischen {a:?} {b:?} in {n}")
            }
            88..=93 => {
                let (o, ziel) = (z.ort(), z.ort());
                for _ in 0..12 {
                    f.lage([Some(o), None], 60);
                }
                let ziehen = z.n(2) == 0;
                if ziehen {
                    f.wischen(o, ziel, 8);
                } else {
                    f.los();
                }
                format!("halten {o:?}{}", if ziehen { format!(" und ziehen nach {ziel:?}") } else { String::new() })
            }
            94..=97 => {
                let (a, b) = (z.ort(), z.ort());
                f.lage([Some(a), None], 30);
                f.lage([Some(a), Some(b)], 60);
                f.lage([None, Some(b)], 30);
                f.los();
                format!("zwei Finger {a:?} {b:?}")
            }
            _ => {
                // schnell hintereinander am selben Ort
                let o = z.ort();
                for _ in 0..6 {
                    f.lage([Some(o), None], 30);
                    f.lage([None, None], 30);
                }
                format!("trommeln {o:?}")
            }
        };
        warten(z.n(120) as u64);
        SCHRITT.store(i as u32, Relaxed);
        {
            let mut v = verlauf.lock().unwrap();
            v.push_back(format!("{i}: {was}"));
            if v.len() > 25 {
                v.pop_front();
            }
        }
        if let Some(o) = bilder.as_ref().filter(|_| i % 40 == 0) {
            let (w, h, px) = sys::foto();
            desktop::bild_schreiben(&Path::new(o).join(format!("a{saat}_{i:04}.png")), &spatz::image::encode_png(w, h, &px));
        }
        // hinter einer zufällig gesetzten PIN käme er nicht mehr hervor
        gesperrt = if desktop::sperre::GESPERRT.load(Relaxed) { gesperrt + 1 } else { 0 };
        if gesperrt > 25 {
            desktop::sperre::PIN.store(0, Relaxed);
        }
        kern::aufraeumen();
        let a: Vec<String> = kern::neue_abstuerze().into_iter().map(|(n, e)| format!("{n}: {e:?}")).collect();
        assert!(a.is_empty(), "Schritt {i}, Saat {saat}: Abstürze {a:?}\n{:#?}", verlauf.lock().unwrap());
        for d in ["@icon", "@taskbar"] {
            assert!(kern::liste().iter().any(|p| p.name == d && !p.endet), "Schritt {i}, Saat {saat}: {d} fehlt\n{:#?}", verlauf.lock().unwrap());
        }
    }
    println!("Knöpfe getippt: {benutzt:?}");
    // Danach reagiert alles noch: ein Programm öffnet
    desktop::sperre::PIN.store(0, Relaxed);
    for p in kern::liste().iter().filter(|p| !p.name.starts_with('@')) {
        kern::zwangsbeenden(p.pid, 2000);
    }
    warten(500);
    desktop::shell::starten("rechner");
    let t = Instant::now();
    while !sys::fenster_liste().iter().any(|w| w.titel == "Calculator" || w.titel == "Rechner") {
        assert!(t.elapsed() < Duration::from_secs(10), "Saat {saat}: am Ende öffnet nichts mehr; {:?}", sys::fenster_liste().iter().map(|w| w.titel.clone()).collect::<Vec<_>>());
        warten(20);
    }
    SCHRITT.store(u32::MAX, Relaxed);
    let _ = std::fs::remove_dir_all(&wurzel);
}
