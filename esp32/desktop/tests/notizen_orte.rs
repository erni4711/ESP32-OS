//! Notizen auf der Karte und im internen Speicher stehen in einer Liste: Wer
//! erst später eine Karte einsteckt (oder sie herausnimmt), dem fehlt keine.
//! Geschrieben wird dorthin, wo die Notiz liegt, eine neue kommt auf die Karte.

use desktop::gesten::Gesten;
use desktop::notizen::{K_EINTRAG, K_NEU, K_SPEICHERN, K_TEXT};
use desktop::tastatur::{sondertaste, tastenmitte};
use kern::{KernAlloc, sys};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(10), "Zeitüberschreitung: {was}; Fenster: {:?}", titel());
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn titel() -> Vec<String> {
    sys::fenster_liste().iter().map(|f| f.titel.clone()).collect()
}

fn hat(t: &str) -> bool {
    titel().iter().any(|x| x == t)
}

struct Finger {
    g: Gesten,
    t: u64,
}

impl Finger {
    fn knopf(&mut self, id: u32) {
        // Geht die Tastatur gerade auf oder zu, wandert der Knopf noch
        let wo = || (desktop::ui::knopf_holen("notizen", id), sys::tastatur_soll().0);
        let (mut da, mut seit) = (wo(), Instant::now());
        bis(
            || {
                let jetzt = wo();
                if jetzt != da {
                    (da, seit) = (jetzt, Instant::now());
                }
                seit.elapsed() > Duration::from_millis(150)
            },
            "Knopf steht still",
        );
        let (x, y) = da.0.unwrap_or_else(|| panic!("Knopf {id}"));
        self.tippen(x, y);
    }
    fn tippen(&mut self, x: i32, y: i32) {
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
        std::thread::sleep(Duration::from_millis(120));
    }
}

/// Oberkante der Bildschirmtastatur – wie `tastatur::dienst` sie legt.
fn tastatur_oben() -> i32 {
    desktop::tastatur::oben()
}

fn tippe_text(f: &mut Finger, text: &str) {
    for c in text.chars() {
        let oben = tastatur_oben();
        if c == '\n' {
            let (x, y) = sondertaste("enter", 640);
            f.tippen(x, oben + y);
            continue;
        }
        let (ebene, x, y) = tastenmitte(c, 640).unwrap_or_else(|| panic!("keine Taste für {c}"));
        if ebene == "gross" {
            let (sx, sy) = sondertaste("shift", 640);
            f.tippen(sx, oben + sy);
        }
        f.tippen(x, oben + y);
        // Tastatur folgt der Zeile der Schreibmarke
        std::thread::sleep(Duration::from_millis(120));
    }
}

#[test]
fn beide_orte_in_einer_liste() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_orte_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    let (intern, karte) = (wurzel.join("sys/Notizen"), wurzel.join("sd/ESP32-OS/Notizen"));
    std::fs::create_dir_all(wurzel.join("sys/settings")).unwrap();
    std::fs::write(wurzel.join("sys/settings/esp32os.ini"), "[system]\nsetup=1\nstyle=0\nauto_caps=0\n").unwrap();
    for d in [&intern, &karte] {
        std::fs::create_dir_all(d).unwrap();
    }
    for (ordner, name) in [(&intern, "Alt"), (&karte, "Berge"), (&intern, "Clown"), (&intern, "Doppelt"), (&karte, "Doppelt")] {
        let datei = ordner.join(format!("{name}.txt"));
        std::fs::write(&datei, name).unwrap();
        // alle gleich alt, nur eine ist neuer
        let alter = Duration::from_secs(if name == "Clown" { 60 } else { 3600 });
        std::fs::File::options().write(true).open(&datei).unwrap().set_modified(std::time::UNIX_EPOCH + Duration::from_secs(1_790_000_000) - alter).unwrap();
    }
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", wurzel.join("sys"));
    kern::datei::einhaengen("/rd/1", wurzel.join("sys"));
    kern::datei::einhaengen("/sd0/1", wurzel.join("sd"));
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    assert!(kern::datei::starten("/sys/notizen", "") > 0);
    bis(|| hat("New note"), "Notizen offen");
    let mut f = Finger { g: Gesten::default(), t: 1000 };
    // in einer Reihe: die neueste zuerst, gleich alte nach Namen
    for (i, name) in ["Clown", "Alt", "Berge", "Doppelt"].iter().enumerate() {
        f.knopf(K_EINTRAG + i as u32);
        bis(|| hat(name), name);
    }
    // eine interne weiterschreiben: bleibt intern
    f.knopf(K_EINTRAG);
    bis(|| hat("Clown"), "interne Notiz");
    f.knopf(K_TEXT);
    bis(|| sys::tastatur_soll().0, "Tastatur");
    std::thread::sleep(Duration::from_millis(300));
    tippe_text(&mut f, "\nrot");
    bis(|| std::fs::read_to_string(intern.join("Clown.txt")).is_ok_and(|s| s.contains("rot")), "intern gespeichert");
    assert!(!karte.join("Clown.txt").exists());
    // eine neue danach: auf die Karte
    f.knopf(K_SPEICHERN);
    bis(|| !sys::tastatur_soll().0, "Tastatur zu");
    f.knopf(K_NEU);
    bis(|| hat("New note") && sys::tastatur_soll().0, "neue Notiz mit Tastatur");
    std::thread::sleep(Duration::from_millis(300));
    tippe_text(&mut f, "Zug\num acht");
    bis(|| karte.join("Zug.txt").exists(), "neue Notiz auf der Karte");
    assert!(!intern.join("Zug.txt").exists());
    assert_eq!(std::fs::read_to_string(intern.join("Doppelt.txt")).unwrap(), "Doppelt");
    let _ = std::fs::remove_dir_all(&wurzel);
}
