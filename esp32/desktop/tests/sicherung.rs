//! Z78-Nachweis (PC, 640×360): Sicherung auf die SD-Karte per Touch –
//! sichern, Einstellungen verlieren, in den Einstellungen und in der
//! Ersteinrichtung zurückholen; beschädigte Sicherungen ändern nichts, die
//! PIN bleibt am Gerät, automatisch wird nur bei Änderungen geschrieben.

use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use desktop::einstellungen::{AUTO_SICHERN, SICHERN, ZURUECKHOLEN};
use desktop::ersteinrichtung::HOLEN;
use desktop::gesten::Gesten;
use desktop::{konfig, sicherung};
use kern::{KernAlloc, sys};
use std::path::Path;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

static NEUSTARTS: AtomicU32 = AtomicU32::new(0);
static FREI_KB: AtomicU32 = AtomicU32::new(300 << 10);

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(10), "Zeitüberschreitung: {was}; Fenster: {:?}", sys::fenster_liste().iter().map(|f| f.titel.clone()).collect::<Vec<_>>());
        std::thread::sleep(Duration::from_millis(10));
    }
}

struct Finger {
    g: Gesten,
    t: u64,
}

impl Finger {
    /// Knopf `id` im Fenster von `programm` (rollt dorthin).
    fn doppelt(&mut self, programm: &str, id: u32) {
        let p = desktop::ui::knopf_holen(programm, id).unwrap_or_else(|| panic!("Knopf {id} in {programm}"));
        for finger in [Some(p), Some(p), None, None, Some(p), Some(p), None, None] {
            self.g.schritt(self.t, [finger, None]);
            self.t += 40;
            std::thread::sleep(Duration::from_millis(15));
        }
        self.t += 600;
        std::thread::sleep(Duration::from_millis(300));
    }

    fn knopf(&mut self, programm: &str, id: u32) {
        let p = desktop::ui::knopf_holen(programm, id).unwrap_or_else(|| panic!("Knopf {id} in {programm}"));
        let mut d = 0;
        while d <= 80 {
            self.g.schritt(self.t + d, [Some(p), None]);
            d += 50;
            std::thread::sleep(Duration::from_millis(5));
        }
        self.t += 130;
        self.g.schritt(self.t, [None, None]);
        std::thread::sleep(Duration::from_millis(60));
        self.t += 100;
        self.g.schritt(self.t, [None, None]);
        self.t += 600;
        std::thread::sleep(Duration::from_millis(220));
    }
}

fn foto(name: &str) {
    std::thread::sleep(Duration::from_millis(300));
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join(format!("{name}.png")), &spatz::image::encode_png(w, h, &px));
}

fn offen(titel: &str) -> bool {
    sys::fenster_liste().iter().any(|f| f.titel == titel)
}

#[test]
fn sichern_und_zurueckholen() {
    let basis = std::env::temp_dir().join(format!("esp32os_z78_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&basis);
    let (intern, karte) = (basis.join("intern"), basis.join("karte"));
    for d in ["settings", "Notizen", "netsurf", "doom/saves", "quake/id1"] {
        std::fs::create_dir_all(intern.join(d)).unwrap();
    }
    std::fs::create_dir_all(&karte).unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &intern);
    kern::datei::einhaengen("/rd/1", &intern);
    kern::datei::speicher_info_setzen(|_| Some((1024 << 20, u64::from(FREI_KB.load(Relaxed)) << 10)));
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    desktop::shell::haken_setzen(desktop::shell::Haken { neustart: || {
        NEUSTARTS.fetch_add(1, Relaxed);
        // (so lange steht die Meldung am Board mindestens)
        std::thread::sleep(Duration::from_millis(800));
    }, werkszustand: || {}, spiel: |_| {} });
    // feste Zeit für die Bilder: 22.12.2026 12:00 UTC
    kern::zeit::unix_setzen(1_797_940_800);

    // Ausgangslage: Einstellungen, PIN, Termin, Lesezeichen, Spielstände
    assert!(konfig::einrichtung_abschliessen());
    assert!(konfig::lautstaerke_still_setzen(3));
    assert!(konfig::wol_setzen("PC=00:11:22:33:44:55"));
    assert!(konfig::pin_setzen(Some("2468")));
    let pin = konfig_zeile(&intern, "pin").expect("PIN gespeichert");
    let spiel: Vec<u8> = (0..85_000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
    std::fs::write(intern.join("settings/termine.txt"), "2026-12-24;18:00;60;Essen\n").unwrap();
    std::fs::write(intern.join("netsurf/Lesezeichen"), "Seite\thttp://example.org/\n").unwrap();
    std::fs::write(intern.join("netsurf/Cookies"), "geheim=1").unwrap();
    std::fs::write(intern.join("netsurf/Adressen"), "Verlauf").unwrap();
    std::fs::write(intern.join("doom/saves/doomsav0.dsg"), &spiel).unwrap();
    std::fs::write(intern.join("quake/id1/s0.sav"), b"quake").unwrap();
    std::fs::write(intern.join("quake/id1/pak0.pak"), b"PACK").unwrap();
    std::fs::write(intern.join("Notizen/Einkauf.txt"), "Milch, Brot").unwrap();
    std::fs::write(intern.join("Notizen/Ideen.txt"), "alt").unwrap();
    std::fs::write(intern.join("settings/wlankarte.txt"), "x").unwrap();
    std::fs::write(intern.join("settings/sudoku.partie"), b"halbes Sudoku").unwrap();

    // (liegt im NVS der Firmware, nicht als Datei)
    assert!(sicherung::PUDDING.set(|| Some(b"Pudding, Stufe 7".to_vec())).is_ok());

    // ohne Karte: klare Fehler
    assert_eq!(sicherung::sichern(), Err(sicherung::Fehler::KeineKarte));
    assert_eq!(sicherung::zurueckholen(), Err(sicherung::Fehler::KeineKarte));
    kern::datei::einhaengen("/sd0/1", &karte);
    assert_eq!(sicherung::zurueckholen(), Err(sicherung::Fehler::KeineSicherung));

    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    let mut f = Finger { g: Gesten::default(), t: 1000 };
    kern::datei::starten("/sys/einstellungen", "storage");
    bis(|| offen("Settings"), "Einstellungen offen");
    foto("z78_leer");

    // Jetzt sichern
    let esb = karte.join("ESP32-OS/Sicherung/einstellungen.esb");
    f.doppelt("einstellungen", SICHERN);
    bis(|| esb.exists(), "Sicherung geschrieben");
    assert!(!karte.join("ESP32-OS/Sicherung/einstellungen.esb.alt").exists(), "ein Doppeltipp sichert einmal, die vorige bleibt");
    // die Meldung steht noch, statt der Zeile „Automatisch sichern“ dahinter
    std::thread::sleep(Duration::from_millis(400));
    let (w, _, px) = sys::foto();
    assert!((570..=600).all(|x| px[285 * w + x] & 0xFFFFFF != 0xFFFFFF), "„Gesichert.“ ist schon weg");
    foto("z78_gesichert");
    let d = std::fs::read(&esb).unwrap();
    let enthaelt = |n: &[u8]| d.windows(n.len()).any(|w| w == n);
    assert!(enthaelt(b"volume=3") && enthaelt(b"Essen") && enthaelt(b"example.org") && enthaelt(b"doom/saves/doomsav0.dsg"));
    for einmal in [&b"Essen"[..], b"halbes Sudoku", b"Pudding, Stufe 7"] {
        assert_eq!(d.windows(einmal.len()).filter(|w| *w == einmal).count(), 1, "{:?} genau einmal", String::from_utf8_lossy(einmal));
    }
    for geheim in [&b"pin="[..], b"geheim", b"Verlauf", b"PACK"] {
        assert!(!enthaelt(geheim), "{:?} gehört nicht in die Sicherung", String::from_utf8_lossy(geheim));
    }
    assert!(!karte.join("ESP32-OS/Sicherung/einstellungen.esb.neu").exists());

    // Verlust: andere Werte, Dateien weg, neue PIN
    let verlieren = || {
        assert!(konfig::lautstaerke_still_setzen(9) && konfig::wol_setzen(""));
        for n in ["settings/termine.txt", "netsurf/Lesezeichen", "doom/saves/doomsav0.dsg", "Notizen/Einkauf.txt"] {
            let _ = std::fs::remove_file(intern.join(n));
        }
        std::fs::write(intern.join("Notizen/Ideen.txt"), "neuer").unwrap();
        std::fs::write(intern.join("quake/id1/s0.sav"), b"anderer Stand").unwrap();
    };
    let zurueck = |was: &str| {
        assert_eq!(konfig_zeile(&intern, "volume").as_deref(), Some("volume=3"), "{was}");
        assert_eq!(konfig_zeile(&intern, "wol").as_deref(), Some("wol=PC=00:11:22:33:44:55"), "{was}");
        assert_eq!(konfig_zeile(&intern, "setup").as_deref(), Some("setup=1"), "{was}");
        assert!(std::fs::read(intern.join("doom/saves/doomsav0.dsg")).unwrap() == spiel, "{was}");
        assert_eq!(std::fs::read(intern.join("quake/id1/s0.sav")).unwrap(), b"quake", "{was}");
        assert_eq!(std::fs::read(intern.join(sicherung::PUDDING_DATEI)).unwrap(), b"Pudding, Stufe 7", "{was}");
        assert_eq!(std::fs::read(intern.join("Notizen/Einkauf.txt")).unwrap(), b"Milch, Brot", "{was}");
        assert_eq!(std::fs::read(intern.join("Notizen/Ideen.txt")).unwrap(), b"neuer", "{was}: weitergeschriebene Notiz bleibt");
        assert!(std::fs::read_to_string(intern.join("settings/termine.txt")).unwrap().contains("Essen"), "{was}");
        assert!(std::fs::read_to_string(intern.join("netsurf/Lesezeichen")).unwrap().contains("example.org"), "{was}");
        assert_eq!(std::fs::read(intern.join("netsurf/Cookies")).unwrap(), b"geheim=1", "{was}");
    };
    verlieren();
    // ein Tipp (auch ein Doppeltipp) fragt nur nach, der nächste holt zurück und
    // startet neu
    f.doppelt("einstellungen", ZURUECKHOLEN);
    foto("z78_frage");
    assert_eq!(konfig_zeile(&intern, "volume").as_deref(), Some("volume=9"), "erst fragen");
    assert_eq!(NEUSTARTS.load(Relaxed), 0);
    f.knopf("einstellungen", ZURUECKHOLEN);
    bis(|| NEUSTARTS.load(Relaxed) == 1, "Neustart");
    zurueck("Einstellungen");
    assert_eq!(konfig_zeile(&intern, "pin").as_deref(), Some(pin.as_str()), "PIN bleibt");
    // andere PIN am Gerät: die Sicherung setzt sie nicht zurück
    assert!(konfig::pin_setzen(Some("99999")));
    let pin2 = konfig_zeile(&intern, "pin").unwrap();
    // (beide Notizen gibt es noch, sie bleiben)
    assert_eq!(sicherung::zurueckholen(), Ok((8, 0)));
    assert_eq!(konfig_zeile(&intern, "pin"), Some(pin2));

    // Beschädigte Sicherung an jeder 997. Stelle: nichts wird geändert,
    // mit einer heilen `.alt` holt es diese
    let heil = std::fs::read(&esb).unwrap();
    verlieren();
    for i in (0..heil.len()).step_by(997).chain(heil.len() - 30..heil.len()) {
        let mut k = heil.clone();
        k[i] ^= 0x10;
        std::fs::write(&esb, &k).unwrap();
        assert!(sicherung::zurueckholen().is_err(), "Byte {i} von {}", heil.len());
    }
    for n in [0, 1, 25, 4000, heil.len() - 1] {
        std::fs::write(&esb, &heil[..n]).unwrap();
        assert!(sicherung::zurueckholen().is_err(), "nur {n} Byte");
    }
    assert_eq!(konfig_zeile(&intern, "volume").as_deref(), Some("volume=9"), "unverändert");
    assert!(!intern.join("settings/termine.txt").exists(), "unverändert");
    std::fs::write(karte.join("ESP32-OS/Sicherung/einstellungen.esb.alt"), &heil).unwrap();
    assert_eq!(sicherung::zurueckholen(), Ok((9, 0)));
    zurueck("aus .alt");

    // Eine Datei scheitert (an ihrer Stelle liegt ein Ordner): alles andere
    // kommt zurück, auch die Einstellungen
    verlieren();
    std::fs::remove_file(intern.join("quake/id1/s0.sav")).unwrap();
    std::fs::create_dir_all(intern.join("quake/id1/s0.sav/x")).unwrap();
    assert_eq!(sicherung::zurueckholen(), Ok((8, 1)));
    std::fs::remove_dir_all(intern.join("quake/id1/s0.sav")).unwrap();
    std::fs::write(intern.join("quake/id1/s0.sav"), b"quake").unwrap();
    zurueck("trotz einer gescheiterten Datei");
    let namen: Vec<_> = std::fs::read_dir(intern.join("doom/saves")).unwrap().flatten().map(|e| e.file_name()).collect();
    assert_eq!(namen, ["doomsav0.dsg"], "keine Zwischenfassungen übrig");
    // Zu wenig Platz: vorher absagen, nichts ändern
    verlieren();
    FREI_KB.store(100, Relaxed);
    assert_eq!(sicherung::zurueckholen(), Err(sicherung::Fehler::KeinPlatz));
    assert_eq!(konfig_zeile(&intern, "volume").as_deref(), Some("volume=9"), "unverändert");
    FREI_KB.store(300 << 10, Relaxed);
    assert_eq!(sicherung::zurueckholen(), Ok((9, 0)));
    // Ist die Einstellungsdatei nicht lesbar, verdrängt keine unvollständige
    // Sicherung die gute
    let vorher = std::fs::read(&esb).unwrap();
    let ini = std::fs::read(intern.join("settings/esp32os.ini")).unwrap();
    for n in ["", ".neu", ".bak"] {
        std::fs::write(intern.join(format!("settings/esp32os.ini{n}")), "[system]\r\nx=1\r\n; esp32os-pruefsumme=00000000 9\r\n").unwrap();
    }
    assert_eq!(sicherung::sichern(), Err(sicherung::Fehler::Lesen));
    assert!(std::fs::read(&esb).unwrap() == vorher);
    std::fs::write(intern.join("settings/esp32os.ini"), &ini).unwrap();
    // Eine beschädigte Sicherung rückt nicht an die Stelle der heilen
    // `.alt`, und eine ärmere (Spielstand weg) auch nicht
    let alt = karte.join("ESP32-OS/Sicherung/einstellungen.esb.alt");
    std::fs::write(&alt, &heil).unwrap();
    std::fs::write(&esb, b"kaputt").unwrap();
    std::fs::remove_file(intern.join("doom/saves/doomsav0.dsg")).unwrap();
    for _ in 0..2 {
        assert_eq!(sicherung::sichern().map(|(i, aus)| (i.dateien, aus)), Ok((9, 0)));
        assert!(std::fs::read(&alt).unwrap() == heil);
    }
    std::fs::write(intern.join("doom/saves/doomsav0.dsg"), &spiel).unwrap();

    // Automatisch: nur bei Änderungen
    std::fs::write(intern.join("Notizen/Ideen.txt"), "alt").unwrap();
    std::fs::remove_file(&alt).unwrap();
    std::fs::write(&esb, &heil).unwrap();
    kern::datei::starten("/sys/@sicherung", "");
    std::thread::sleep(Duration::from_millis(1500));
    assert!(!alt.exists(), "nichts geändert, nichts geschrieben");
    kern::datei::starten("/sys/einstellungen", "storage");
    bis(|| offen("Settings"), "Einstellungen offen");
    f.knopf("einstellungen", AUTO_SICHERN);
    bis(|| sicherung::AUTOMATISCH.load(Relaxed), "automatisch an");
    assert_eq!(konfig_zeile(&intern, "backup_auto").as_deref(), Some("backup_auto=1"));
    foto("z78_automatisch");
    sicherung::automatisch_in(0);
    bis(|| alt.exists() && esb.exists(), "automatisch gesichert");
    assert!(sicherung::info().is_some_and(|i| i.dateien == 10));

    // Alles verloren (auch jede Fassung der Einstellungen beschädigt): die
    // Ersteinrichtung bietet die Sicherung an
    for p in kern::liste() {
        if p.name == "einstellungen" {
            kern::beende(p.pid);
        }
    }
    bis(|| !offen("Settings"), "Einstellungen zu");
    verlieren();
    for n in ["", ".neu", ".bak"] {
        std::fs::write(intern.join(format!("settings/esp32os.ini{n}")), [0xFF; 600]).unwrap();
    }
    kern::starte_name("ersteinrichtung").unwrap();
    bis(|| offen("Welcome to ESP32-OS"), "Ersteinrichtung offen");
    foto("z78_einrichtung");
    f.knopf("ersteinrichtung", HOLEN);
    bis(|| NEUSTARTS.load(Relaxed) == 2, "Neustart nach dem Zurückholen");
    // Die Meldung, dass es geklappt hat, trägt kein Warnzeichen
    std::thread::sleep(Duration::from_millis(100));
    let (w, h, px) = sys::foto();
    let gelb = desktop::ui::farben().orange;
    let nah = |a: u32, b: u32| (0..3).all(|i| ((a >> (i * 8) & 0xFF) as i32 - (b >> (i * 8) & 0xFF) as i32).abs() < 12);
    assert!(offen("Welcome to ESP32-OS"), "die Meldung steht noch da");
    let n = (h * 3 / 4..h).flat_map(|y| (w / 4..w / 3).map(move |x| y * w + x)).filter(|&i| nah(px[i as usize], gelb)).count();
    assert_eq!(n, 0, "Warnzeichen");
    zurueck("Ersteinrichtung");
    assert!(konfig_zeile(&intern, "pin").is_none(), "keine PIN aus der Sicherung");

    // Eigene Dateien aus dem internen Speicher sind dabei, Downloads nicht.
    // Beim Zurückholen bleibt, was es noch gibt
    let (gross, klein) = (vec![7u8; 300_000], vec![9u8; 5_000]);
    for (n, d) in [("Musik/Lied.mp3", &gross), ("Zeichnungen/Haus.png", &klein), ("Screenshots/a.png", &klein), ("Downloads/x.zip", &klein)] {
        std::fs::create_dir_all(intern.join(n).parent().unwrap()).unwrap();
        std::fs::write(intern.join(n), d).unwrap();
    }
    assert_eq!(sicherung::sichern().map(|(i, aus)| (i.dateien, aus)), Ok((13, 0)));
    let weg = || {
        for n in ["Musik/Lied.mp3", "Zeichnungen/Haus.png"] {
            let _ = std::fs::remove_file(intern.join(n));
        }
        std::fs::write(intern.join("Screenshots/a.png"), b"neuer").unwrap();
    };
    weg();
    assert_eq!(sicherung::zurueckholen().map(|(_, gescheitert)| gescheitert), Ok(0));
    assert!(std::fs::read(intern.join("Musik/Lied.mp3")).unwrap() == gross && std::fs::read(intern.join("Zeichnungen/Haus.png")).unwrap() == klein);
    assert_eq!(std::fs::read(intern.join("Screenshots/a.png")).unwrap(), b"neuer");
    // Passt nicht alles hinein (Gerät mit weniger Speicher), bleiben die
    // grossen eigenen Dateien weg, Einstellungen und Spielstände nicht
    weg();
    verlieren();
    FREI_KB.store(250, Relaxed);
    assert_eq!(sicherung::zurueckholen().map(|(_, gescheitert)| gescheitert), Ok(1));
    zurueck("wenig Platz");
    assert!(!intern.join("Musik/Lied.mp3").exists() && intern.join("Zeichnungen/Haus.png").exists());
    // Seither gibt es auf der Karte einen Ordner für Notizen: Die, die noch
    // im internen Speicher liegt, kommt nicht als zweite dazu
    std::fs::create_dir_all(karte.join("ESP32-OS/Notizen")).unwrap();
    std::fs::write(intern.join("Notizen/Ideen.txt"), "neuer").unwrap();
    assert!(sicherung::zurueckholen().is_ok());
    assert_eq!(std::fs::read_to_string(intern.join("Notizen/Ideen.txt")).unwrap(), "neuer");
    assert!(!karte.join("ESP32-OS/Notizen/Ideen.txt").exists(), "steht zweimal da");
    let _ = std::fs::remove_dir_all(&basis);
}

/// Zeile `schluessel=…` der gespeicherten Einstellungen.
fn konfig_zeile(intern: &Path, schluessel: &str) -> Option<String> {
    let t = desktop::konfig::nachsehen(&intern.join("settings/esp32os.ini")).ok()?;
    t.lines().find(|z| z.starts_with(&format!("{schluessel}="))).map(String::from)
}
