//! Z138-Nachweis (PC): Im Musikplayer am Balken ziehen spult – in WAV, MP3,
//! Ogg, MIDI und AAC, auch in der Pause. Ob es wirklich dort weitergeht, sagt der
//! Ton: In der WAV-Datei steigt er jede Sekunde um 100 Hz. Der
//! Lautstärkeregler im selben Fenster geht weiter.

use desktop::gesten::Gesten;
use desktop::musik::{self, balken_punkt, gesamt, regler_punkt, zustand};
use kern::{KernAlloc, sys};
use std::path::Path;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn bis(sekunden: u64, mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(sekunden), "Zeitüberschreitung: {was}; {:?} von {}; Abstürze {}", zustand(), gesamt(), kern::neue_abstuerze().len());
        std::thread::sleep(Duration::from_millis(5));
    }
}

struct Finger {
    g: Gesten,
    t: u64,
}

impl Finger {
    fn schritt(&mut self, p: Option<(i32, i32)>, ms: u64) {
        self.g.schritt(self.t, [p, None]);
        self.t += ms;
        std::thread::sleep(Duration::from_millis(ms));
    }

    fn tippen(&mut self, p: (i32, i32)) {
        self.schritt(Some(p), 60);
        self.schritt(None, 80);
        self.schritt(None, 300);
    }

    fn knopf(&mut self, k: u32) {
        let mut p = None;
        bis(5, || {
            p = desktop::ui::knopf_holen("musik", k);
            p.is_some()
        }, "Knopf");
        self.tippen(p.unwrap());
    }

    /// Ziehen und liegen lassen; losgelassen wird mit `los`.
    fn ziehen(&mut self, von: (i32, i32), nach: (i32, i32)) {
        for i in 0..=10 {
            self.schritt(Some((von.0 + (nach.0 - von.0) * i / 10, von.1 + (nach.1 - von.1) * i / 10)), 20);
        }
        self.schritt(Some(nach), 60);
    }

    fn los(&mut self) {
        self.schritt(None, 60);
        self.schritt(None, 60);
    }
}

fn wav(sekunden: u32) -> Vec<u8> {
    let rate = 22_050u32;
    let mut phase = 0f64;
    let pcm: Vec<u8> = (0..rate * sekunden)
        .flat_map(|i| {
            phase += f64::from(300 + 100 * (i / rate)) / f64::from(rate);
            (((phase * std::f64::consts::TAU).sin() * 9000.0) as i16).to_le_bytes()
        })
        .collect();
    let mut v = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0".to_vec();
    v.extend(rate.to_le_bytes());
    v.extend((rate * 2).to_le_bytes());
    v.extend([2, 0, 16, 0]);
    v.extend(b"data");
    v.extend((pcm.len() as u32).to_le_bytes());
    v.extend(pcm);
    v
}

fn foto(name: &str) {
    std::thread::sleep(Duration::from_millis(100));
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join(format!("{name}.png")), &spatz::image::encode_png(w, h, &px));
}

#[test]
fn spulen_in_allen_formaten() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_z138_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    let (sys_dir, sd) = (wurzel.join("sys"), wurzel.join("sd"));
    std::fs::create_dir_all(sys_dir.join("settings")).unwrap();
    std::fs::write(sys_dir.join("settings/esp32os.ini"), "[system]\nsetup=1\n").unwrap();
    let musik_dir = sd.join("ESP32-OS/Musik");
    std::fs::create_dir_all(&musik_dir).unwrap();
    let daten = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/daten");
    std::fs::write(musik_dir.join("01 Stufen.wav"), wav(20)).unwrap();
    for (von, nach) in [("Testton 1.mp3", "02 Ton.mp3"), ("cc0_daring_heart.ogg", "03 Herz.ogg"), ("Testmelodie.mid", "04 Melodie.mid")] {
        std::fs::copy(daten.join(von), musik_dir.join(nach)).unwrap();
    }

    std::fs::copy(daten.join("aac_mono.m4a"), sd.join("Takt.m4a")).unwrap();

    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &sys_dir);
    kern::datei::einhaengen("/rd/1", &sys_dir);
    kern::datei::einhaengen("/sd0/1", &sd);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    let ton: Arc<Mutex<Vec<i16>>> = Default::default();
    let ton2 = ton.clone();
    std::thread::spawn(move || {
        let t0 = Instant::now();
        for k in 1u32.. {
            let mut b = [0i16; 512];
            kern::ton::dazumischen(&mut b);
            ton2.lock().unwrap().extend(b.iter().step_by(2));
            let soll = t0 + k * Duration::from_nanos(256 * 1_000_000_000 / u64::from(kern::ton::RATE));
            std::thread::sleep(soll.saturating_duration_since(Instant::now()));
        }
    });
    // Tonhöhe der nächsten `ms`
    let hz = |ms: u32| {
        ton.lock().unwrap().clear();
        let n = (kern::ton::RATE * ms / 1000) as usize;
        bis(5, || ton.lock().unwrap().len() >= n, "Ton");
        let v = ton.lock().unwrap()[..n].to_vec();
        v.windows(2).filter(|p| (p[0] < 0) != (p[1] < 0)).count() as u32 * 500 / ms
    };
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    kern::starte_name("musik").unwrap();
    let mut f = Finger { g: Gesten::default(), t: 1000 };

    // WAV, 20 s: von 0 auf 15 ziehen; die Musik läuft dabei weiter
    f.knopf(musik::K_TITEL);
    bis(10, || zustand().1 && gesamt() == 20, "WAV spielt");
    std::thread::sleep(Duration::from_millis(300));
    let h = hz(200);
    assert!((290..420).contains(&h), "Anfang: {h} Hz");
    f.ziehen(balken_punkt(20), balken_punkt(750));
    foto("z138_ziehen");
    assert!(zustand().2 < 4, "vor dem Loslassen läuft es weiter: {:?}", zustand());
    f.los();
    bis(2, || zustand().2 == 15, "bei 0:15");
    std::thread::sleep(Duration::from_millis(100));
    let h = hz(200);
    assert!((1780..1920).contains(&h), "bei 0:15 klingen 1800 Hz, nicht {h}");
    // zurück mit einem Tipp, in der Pause: bleibt still, geht dort weiter
    f.knopf(musik::K_SPIELEN);
    bis(3, || !zustand().1, "Pause");
    f.tippen(balken_punkt(250));
    bis(2, || zustand().2 == 5, "bei 0:05");
    assert_eq!(hz(200), 0, "Pause ist still");
    assert!(!zustand().1);
    foto("z138_pause");
    f.knopf(musik::K_SPIELEN);
    bis(3, || zustand().1, "weiter");
    std::thread::sleep(Duration::from_millis(100));
    let h = hz(200);
    assert!((780..930).contains(&h), "bei 0:05 klingen 800 Hz, nicht {h}");
    // Lautstärke: der andere Regler
    f.ziehen(regler_punkt(5), regler_punkt(8));
    f.los();
    bis(3, || desktop::konfig::LAUTSTAERKE.load(Relaxed) == 8, "Lautstärke 80 %");
    assert!((5..12).contains(&zustand().2), "nicht gespult: {:?}", zustand());

    // Hinter einem anderen Fenster spielt es weiter: Ein Tipp an der Stelle
    // von Balken und Regler meint das Fenster davor
    assert!(kern::datei::starten("/sys/einstellungen", "") > 0);
    bis(5, || desktop::ui::knopf_mitte("einstellungen", desktop::einstellungen::SEITE).is_some(), "Einstellungen davor");
    std::thread::sleep(Duration::from_millis(600));
    let vorher = zustand().2;
    f.tippen(balken_punkt(900));
    f.tippen(regler_punkt(2));
    assert!(zustand().2 < vorher + 4, "unsichtbar gespult: {vorher} → {:?}", zustand());
    assert_eq!(desktop::konfig::LAUTSTAERKE.load(Relaxed), 8, "unsichtbar verstellt");
    for p in kern::liste().iter().filter(|p| p.name == "einstellungen") {
        kern::beende(p.pid);
    }
    bis(5, || !kern::liste().iter().any(|p| p.name == "einstellungen"), "Einstellungen zu");
    std::thread::sleep(Duration::from_millis(600));

    // Der Finger liegt noch auf dem Balken, wenn der nächste Titel beginnt:
    // der spielt von vorn
    f.tippen(balken_punkt(900));
    bis(2, || zustand().2 >= 18, "bei 0:18");
    f.ziehen(balken_punkt(500), balken_punkt(600));
    let t = Instant::now();
    while zustand().0 != "02 Ton.mp3" {
        assert!(t.elapsed() < Duration::from_secs(5), "nächster Titel");
        f.schritt(Some(balken_punkt(600)), 50);
    }
    f.schritt(Some(balken_punkt(620)), 100);
    f.los();
    assert!(zustand().2 < 2, "Titel 2 von vorn: {:?} von {}", zustand(), gesamt());

    // die anderen Formate: fast ans Ende, dann kommt bald der nächste Titel
    for (i, name) in [(1, "02 Ton.mp3"), (2, "03 Herz.ogg"), (3, "04 Melodie.mid")] {
        f.knopf(musik::K_TITEL + i);
        bis(10, || zustand().0 == name && zustand().1 && gesamt() > 1, name);
        let g = gesamt();
        f.tippen(balken_punkt(700));
        let soll = (g * 7 + 5) / 10;
        bis(2, || zustand().2 + 1 >= soll, "gespult");
        assert!(zustand().2 <= soll + 1, "{name}: {:?} von {g}", zustand());
        let laut = {
            ton.lock().unwrap().clear();
            bis(2, || ton.lock().unwrap().len() > 2000, "Ton");
            ton.lock().unwrap().iter().any(|&x| x.unsigned_abs() > 100)
        };
        assert!(laut, "{name}: Ton nach dem Spulen");
        let t = Instant::now();
        bis(20, || zustand().0 != name || !zustand().1, "Ende");
        let (rest, dauer) = (f64::from(g) * 0.3, t.elapsed().as_secs_f64());
        eprintln!("{name}: {g} s, nach dem Spulen noch {dauer:.1} s (erwartet {rest:.1})");
        assert!((dauer - rest).abs() < 1.6, "{name}: {dauer:.1} statt {rest:.1} s");
    }

    // AAC aus „Dateien“, 48 kHz mono: eine Sekunde 1000 Hz, Pause, Rauschen,
    // Anschläge mit 440 Hz
    assert_eq!(desktop::dateimanager::programm_fuer("Takt.m4a"), Some("musik"));
    assert!(kern::datei::starten("/sys/musik", "/sd0/1/Takt.m4a") > 0);
    bis(5, || zustand().0 == "Takt.m4a" && zustand().1 && gesamt() == 3, "AAC spielt");
    std::thread::sleep(Duration::from_millis(200));
    let h = hz(200);
    assert!((960..1040).contains(&h), "am Anfang klingen 1000 Hz, nicht {h}");
    f.tippen(balken_punkt(680));
    bis(2, || zustand().2 == 2, "bei 0:02");
    let h = hz(300);
    assert!((400..480).contains(&h), "bei 0:02 klingen 440 Hz, nicht {h}");
    assert!(kern::neue_abstuerze().is_empty());
}
