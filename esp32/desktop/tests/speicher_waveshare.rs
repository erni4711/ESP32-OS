//! Passen die grossen Programme am Waveshare (Massstab 2) neben den Desktop?
//! Der Speicher ist nachgestellt: der Pool der Programme und daneben, was dem
//! System bleibt. Am 25.12. startete dort weder der Browser noch immer der
//! Betrachter für PDF.
#![cfg(target_pointer_width = "64")]
mod rollen_gemeinsam;

use kern::mass::Mass;
use kern::{KernAlloc, Plattform, ProgrammEintrag, sys};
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
/// So viel hält das System in seinem eigenen Heap frei.
const RESERVE: usize = 256 * KB;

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

/// Steht für den Browser (den gibt es nur mit 32 Bit): so viel Heap wie er,
/// ein Fenster über den ganzen Schirm bis zur Taskleiste.
static BROWSER: ProgrammEintrag = ProgrammEintrag { name: "browser", heap_kb: 10 * 1024 + 512, bild_kb: 0, stapel_kb: 384, start: browser };

/// Endet gleich wieder.
static KURZ: ProgrammEintrag = ProgrammEintrag { name: "kurz", heap_kb: 64, bild_kb: 0, stapel_kb: 48, start: || {} };

fn browser() {
    loop {
        sys::neuzeichnen(1);
        sys::fenster(639, 415, 0x33_F0F0F0, 0, Some("Browser"));
        sys::neuzeichnen(2);
        while sys::warte_ereignis() != 1 {}
    }
}

fn eintrag(name: &str) -> &'static ProgrammEintrag {
    desktop::PROGRAMME.iter().filter(|e| e.name != "browser").chain([&BROWSER]).find(|e| e.name == name).expect(name)
}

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

    /// Startet das Programm; seine Kennung und sein Heap in KB.
    fn starten(&mut self, name: &str) -> (u32, usize) {
        self.starten_mit(name, "")
    }

    /// Rollt die Liste bei (x, y) mit dem Finger: Steht sie im Ring?
    fn rollt(&mut self, (x, y): (i32, i32)) -> bool {
        let mut im_ring = false;
        for i in 0..60 {
            self.t += MS;
            self.g.schritt(self.t, [(i < 40).then_some((x, y - 4 * i)), None]);
            self.bild();
            im_ring |= kern::rollflaeche::stand().is_some_and(|s| s.zeigt);
            std::thread::sleep(Duration::from_millis(4));
        }
        im_ring
    }

    fn starten_mit(&mut self, name: &str, parameter: &str) -> (u32, usize) {
        // (wie nach dem Tipp darauf: Wer gerade vorzeichnet, hört auf)
        kern::fenster::BERUEHRT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let (beginn, mut fort) = (Instant::now(), Instant::now());
        while fort.elapsed() < Duration::from_millis(80) && beginn.elapsed() < Duration::from_secs(2) {
            if kern::liste().iter().any(|p| p.name == "@menubild") {
                fort = Instant::now();
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        let e = eintrag(name);
        let vorher = stand();
        let pid = kern::starte_mit(e, parameter).unwrap_or_else(|f| panic!("{name}: {f:?}, vorher {vorher}, jetzt {}, {}", stand(), kern::bereichspool::karte()));
        // (am ausgelasteten PC kommt es auch später)
        let da = || sys::fenster_liste().iter().any(|f| f.pid == pid);
        while !da() && beginn.elapsed() < Duration::from_secs(20) && kern::liste().iter().any(|p| p.pid == pid) {
            self.ruhe(20);
        }
        self.ruhe(700);
        assert!(frei_gesamt() >= RESERVE, "{name}: dem System bleibt zu wenig, {}", stand());
        let p = kern::liste().into_iter().find(|p| p.pid == pid).unwrap_or_else(|| panic!("{name} endete: {:?}", kern::neue_abstuerze()));
        assert!(da(), "{name}: Fenster");
        println!("{name}: {} von {} KB; vorher {vorher}; danach {} KARTE {}", p.heap_groesse / KB, e.heap(), stand(), kern::bereichspool::karte());
        (pid, p.heap_groesse / KB)
    }

    fn tippen(&mut self, x: i32, y: i32) {
        for i in 0..12 {
            self.t += MS;
            self.g.schritt(self.t, [(i < 6).then_some((x, y)), None]);
            self.bild();
            std::thread::sleep(Duration::from_millis(8));
        }
        self.ruhe(300);
    }

    /// Nur Zeit vergehen lassen, auch wenn sich dauernd etwas bewegt.
    fn warten(&mut self, ms: u64) {
        let t = Instant::now();
        while t.elapsed() < Duration::from_millis(ms) {
            self.ruhe(4);
        }
    }

    fn beenden(&mut self, pid: u32) {
        kern::beende(pid);
        let t = Instant::now();
        while kern::liste().iter().any(|p| p.pid == pid) && t.elapsed() < Duration::from_secs(5) {
            self.ruhe(20);
        }
        self.ruhe(300);
    }
}

fn stand() -> String {
    let p = kern::bereichspool::stand().unwrap();
    let grosse: Vec<String> = kern::grosse_bloecke().into_iter().take(12).map(|(kb, n)| format!("{kb}×{n}")).collect();
    format!("[System frei {} KB, Pool frei {} KB (Block {}, System {}), Kern-System {} KB, {}]", frei_gesamt() / KB, p.0 / KB, p.1 / KB, p.2 / KB, (kern::system_belegt() as usize - TEST) / KB, grosse.join(" "))
}

#[test]
fn grosse_programme_starten_neben_dem_desktop() {
    // Ohne `--nocapture` sammelt der Testrahmen die Ausgabe in einem wachsenden
    // Puffer. Der zählt hier zum System und lag am Ende mit 59 bis 112 KB
    // mitten im Pool: Der Browser bekam 7 statt 10,7 MB (26.12.)
    if !std::env::args().any(|a| a == "--nocapture") {
        let name = std::thread::current().name().unwrap().to_string();
        let r = std::process::Command::new(std::env::current_exe().unwrap()).args([&name, "--exact", "--nocapture"]).output().unwrap();
        assert!(r.status.success(), "{}{}", String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
        return;
    }
    let wurzel = std::env::temp_dir().join(format!("esp32os_speicher_waveshare_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nlanguage=de\nmotion=1\n").unwrap();
    kern::mass::display_setzen(Mass::ZWEI);
    let n = kern::bereichspool::groesse(PSRAM);
    // (am Kern vorbei: er zählte ihn sonst zum System)
    // SAFETY: gültige Grösse, lebt bis zum Ende des Tests.
    let pool = unsafe { System.alloc_zeroed(Layout::from_size_align(n, 64).unwrap()) };
    assert!(!pool.is_null());
    let programme = desktop::PROGRAMME.iter().filter(|e| e.name != "browser").chain([&BROWSER]).map(|e| ProgrammEintrag { heap_kb: if e.name == "@icon" { desktop::ICON_KB } else { e.heap_kb }, ..*e });
    kern::init(&GERAET, Box::leak(programme.collect::<Box<[_]>>()));
    kern::fenster::bildschirm(640, 360);
    // (ihre Bilder vor dem Pool, sonst lägen sie darin)
    let mut d = Lauf { a: Anzeige::neu(), g: Gesten::default(), t: 1000 };
    kern::bereichspool::anlegen(pool as usize, n);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    desktop::konfig::laden();
    // (den Browser gibt es nur mit 32 Bit; ins Menü gehört er hier immer)
    let mut im_menue = desktop::anwendungen();
    if !im_menue.iter().any(|a| a.programm == "browser") {
        im_menue.insert(3, desktop::shell::Anwendung { programm: "browser", titel: "Browser", titel_de: "Browser", symbol: 0, auf_desktop: true });
    }
    desktop::shell::anwendungen_setzen(&im_menue);
    desktop::startmenue::VORZEICHNEN.store(true, std::sync::atomic::Ordering::Relaxed);
    kern::starte_name("@start").unwrap();
    d.ruhe(2500);
    println!("Desktop bereit: {}", stand());
    // Ein kleines Programm nach dem anderen, während Startmenü und Übersicht
    // fertig im Pool liegen und der eigene Heap des Systems knapp ist: Sie
    // liegen trotzdem beisammen, und der Browser geht daneben noch auf
    // (Waveshare 26.12.: Zwischen ihnen lag ein Fensterbild. Als es wich, blieb
    // ein Loch von 1,6 MB, und der Browser startete nicht)
    d.ruhe(4000);
    SONST.store(frei_gesamt().saturating_sub(1150 * KB), Relaxed);
    // Beim Start der Notizen hält die Bildausgabe das Fenster des Wetters: Das
    // Loch entsteht trotzdem nicht. Ist doch eines da, startet der Browser auch
    // daneben, nur kleiner. Liegt ein gemerktes Stück Rahmen über dem Bild, das
    // den Notizen weichen soll, starten sie trotzdem darüber. Und zeichnet das
    // Wetter gerade, wartet der Browser auf sein Bild, statt mit weniger
    // auszukommen (am Waveshare braucht ein grosses Fenster dafür 230 ms)
    const LOCH: usize = 1586 * KB;
    const TEILER: usize = 300 * KB;
    for (halten, beim, stueck, loch, genug) in [(0, "", true, false, 9 * 1024), (0, "", false, false, 9 * 1024), (25, "notizen", false, false, 9 * 1024), (500, "browser", false, false, 9 * 1024), (0, "", false, true, 10752 / 2)] {
        let (mut wetter, mut teiler) = (0, core::ptr::null_mut::<u8>());
        let vier: Vec<(u32, usize)> = ["uhr", "wetter", "notizen", "browser"]
            .map(|n| {
                let hand = (n == beim).then(|| {
                    // (80 ms wartet `starten` vor dem Start)
                    std::thread::spawn(move || kern::fenster::test_halten(wetter, Duration::from_millis(80 + halten)))
                });
                if n == "notizen" && stueck {
                    assert!(kern::glas::test_stueck_dazwischen(), "{}", kern::bereichspool::karte());
                    println!("Stück dazwischen: KARTE {}", kern::bereichspool::karte());
                }
                if n == "browser" && loch {
                    // (der Teiler ist wie der Bereich eines Programms)
                    let mut weg: *mut u8 = core::ptr::null_mut();
                    while weg.is_null() {
                        weg = bereich_holen(LOCH);
                        assert!(!weg.is_null() || kern::ablegen::ablegen(true), "{}", kern::bereichspool::karte());
                    }
                    // (alles liegt dicht: Auch dafür weicht etwas, wie beim Start
                    // eines Programms)
                    while teiler.is_null() {
                        teiler = bereich_holen(TEILER);
                        assert!(!teiler.is_null() || kern::ablegen::platz_schaffen_test(TEILER), "{}", kern::bereichspool::karte());
                    }
                    bereich_frei(weg, LOCH);
                }
                let p = d.starten(n);
                if n == "wetter" {
                    wetter = p.0;
                }
                hand.map(|h| h.join());
                d.ruhe(1800);
                p
            })
            .into();
        println!("Browser neben drei Programmen unter Last ({halten} ms gehalten, Stück {stueck}, Loch {loch}): {} KB; {} KARTE {}", vier[3].1, stand(), kern::bereichspool::karte());
        assert!(vier[3].1 >= genug, "Browser neben drei Programmen unter Last ({halten} ms gehalten, Stück {stueck}, Loch {loch}): nur {} KB", vier[3].1);
        if !teiler.is_null() {
            bereich_frei(teiler, TEILER);
        }
        for (pid, _) in vier {
            d.beenden(pid);
        }
        d.ruhe(2500);
    }
    // Einstellungen über dem Browser: In Ruhe liegen beide Bilder ausgepackt
    // da, damit sich das vordere flüssig verschieben und schliessen lässt
    // (Waveshare 26.12.: 16 von 91 Bildern fielen aus)
    let gepackt = |pid: u32| kern::fenster::mit_welt(|w| w.slots.iter().flatten().any(|f| f.pid == pid && f.fenster.as_ref().is_some_and(|f| f.abgelegt())));
    let fuenf: Vec<u32> = ["uhr", "wetter", "notizen", "browser", "einstellungen"].map(|n| d.starten(n).0).into();
    println!("Einstellungen über dem Browser: gepackt {:?}; {}", fuenf.iter().map(|&p| gepackt(p)).collect::<Vec<_>>(), stand());
    d.warten(2500);
    println!("in Ruhe: gepackt {:?}; {}", fuenf.iter().map(|&p| gepackt(p)).collect::<Vec<_>>(), stand());
    assert!(!gepackt(fuenf[3]) && !gepackt(fuenf[4]), "in Ruhe noch gepackt: {}", stand());
    for pid in fuenf {
        d.beenden(pid);
    }
    d.ruhe(1500);
    SONST.store(0, Relaxed);
    d.ruhe(1500);
    // Neben drei Programmen ist es eng. Startmenü und Übersicht liegen fertig
    // bereit; ihr Start darf nichts räumen (am Board waren das 150 ms, und
    // die fertigen Bilder waren weg). Ist der Pool dafür zu zerstückelt, fehlt
    // das Bild des Menüs, dann zeichnet es sich selbst
    let drei: Vec<u32> = ["uhr", "rechner", "wetter"].map(|n| d.starten(n).0).into();
    let mut bereit = 0;
    d.ruhe(2500);
    for n in ["@menu", "@uebersicht", "@menu", "@uebersicht", "@schnell"] {
        let vorher = kern::bereichspool::stand().unwrap();
        println!("vor {n}: Bild des Menüs {}, {}", kern::glas::merkbild_kennung().is_some(), stand());
        bereit += u32::from(kern::glas::merkbild_kennung().is_some());
        let t = Instant::now();
        let pid = kern::starte_name(n).unwrap();
        let nachher = kern::bereichspool::stand().unwrap();
        println!("{n} gestartet nach {:?}", t.elapsed());
        assert!(nachher.2 + 200 * KB >= vorher.2, "{n} hat geräumt: System vorher {} KB, nachher {} KB", vorher.2 / KB, nachher.2 / KB);
        d.warten(1000);
        let p = kern::liste().into_iter().find(|p| p.pid == pid).expect("läuft nicht mehr");
        println!("{n}: Spitze {} von {} KB; {}", p.heap_spitze / KB, p.heap_groesse / KB, stand());
        assert!(p.heap_spitze * 10 < p.heap_groesse * 9, "{n}: Heap fast voll");
        // (schliesst wie von Hand: Sonst gilt das Menü weiter als offen, und
        // ohne Berührung zeichnet die Leiste nichts Neues vor)
        d.tippen(if n == "@menu" { 24 } else { 320 }, if n == "@menu" { 340 } else { 4 });
        d.beenden(pid);
        d.warten(2000);
    }
    assert!(bereit >= 3, "Das Startmenü war nur {bereit}-mal vorgezeichnet");
    for pid in drei {
        d.beenden(pid);
    }
    d.ruhe(1500);
    for name in ["einstellungen", "kalender"] {
        let (pid, _) = d.starten(name);
        d.beenden(pid);
    }
    // Die Bildschirmtastatur liegt fertig bereit, wenn sonst nichts zu tun
    // ist. Sie weicht, wenn eine Liste ihren Platz zum Rollen braucht (am
    // Board fiel das Rollen am 25.12. sonst von 80 auf 20 Bilder)
    let tastatur = || kern::fenster::mit_welt(|w| w.slots.iter().flatten().any(|f| f.name == "@tastatur" && f.fenster.is_some()));
    let t = Instant::now();
    while !tastatur() && t.elapsed() < Duration::from_secs(15) {
        d.ruhe(100);
    }
    assert!(tastatur(), "Die Tastatur liegt nicht bereit: {}", stand());
    let (pid, _) = d.starten_mit("einstellungen", "style");
    // … und schon vorher, sobald die Seite ruht (K302)
    d.warten(1500);
    let bereit = kern::rollflaeche::bereit();
    // (zwei Einheiten lässt der Ring frei, `rollflaeche::naechster`: Je nach
    // Höhe der Zeilen füllt der letzte Streifen sie mit)
    assert!(bereit.is_some_and(|b| b.1 + 2 >= b.0), "„Stil“ liegt vor dem ersten Wisch nicht bereit ({bereit:?}): {} {}", stand(), kern::bereichspool::karte());
    let im_ring = d.rollt((400, 280));
    println!("Rollt im Ring {im_ring}, Tastatur noch da {}; {}", tastatur(), stand());
    assert!(im_ring, "„Stil“ rollt ohne Ring");
    d.beenden(pid);
    d.ruhe(1500);
    // allein mit dem ganzen Heap, neben einem anderen mit mindestens 8 MB
    for name in ["browser", "bildbetrachter", "pdfbetrachter"] {
        let (pid, heap) = d.starten(name);
        assert!(heap >= eintrag(name).heap(), "{name} allein: nur {heap} KB");
        d.beenden(pid);
        for neben in ["dateimanager", "musik"] {
            d.ruhe(1500);
            let (andere, _) = d.starten(neben);
            let (pid, heap) = d.starten(name);
            // (rund 8 MB; ein paar KB schwankt, was das System selbst braucht)
            assert!(heap >= 8100, "{name} neben {neben}: nur {heap} KB");
            d.beenden(pid);
            d.beenden(andere);
        }
        d.ruhe(1500);
    }
    // Reicht es trotzdem nicht, steht das da
    let offen: Vec<u32> = ["musik", "browser"].map(|n| d.starten(n).0).into();
    desktop::shell::starten("pdfbetrachter");
    d.ruhe(700);
    let laeuft = |name: &str| kern::liste().into_iter().find(|p| p.name == name).filter(|p| sys::fenster_liste().iter().any(|f| f.pid == p.pid));
    println!("PDF als drittes: {}; {}", laeuft("pdfbetrachter").map_or("Meldung".into(), |p| format!("{} KB", p.heap_groesse / KB)), stand());
    assert!(laeuft("pdfbetrachter").is_some() || laeuft("@meldung").is_some(), "weder Programm noch Meldung");
    for pid in offen {
        d.beenden(pid);
    }
    for p in kern::liste().iter().filter(|p| ["pdfbetrachter", "@meldung"].contains(&p.name)) {
        d.beenden(p.pid);
    }
    d.ruhe(1500);
    // Aus dem offenen Startmenü (überall sonst startet hier der Test selbst):
    // Es hielt noch seine Kulisse und sein Fenster, zusammen 2,7 MB, und neben
    // Dateien und Uhr startete der Browser nicht (Waveshare 28.12.)
    // Mitten im freien Platz liegt dazu die Liste der Fenster (sie wuchs, als
    // der Heap des Systems knapp war): Sie weicht
    let offen: Vec<u32> = ["dateimanager", "uhr", "wetter", "notizen"].map(|n| d.starten(n).0).into();
    let slots = kern::fenster::mit_welt(|w| w.test_slots_im_pool()).unwrap();
    println!("Liste der Fenster im Pool: KARTE {}", kern::bereichspool::karte());
    kern::starte_name("@menu").unwrap();
    d.warten(2000);
    let (x, y) = desktop::startmenue::menue_eintrag_mitte("browser").expect("Browser im Startmenü");
    d.tippen(x, y);
    d.warten(3000);
    println!("Browser aus dem Menü: {:?} KB; {}", laeuft("browser").map(|p| p.heap_groesse / KB), stand());
    d.beenden(laeuft("browser").unwrap_or_else(|| panic!("Browser aus dem Menü startet nicht: {}", kern::bereichspool::karte())).pid);
    assert_ne!(kern::fenster::mit_welt(|w| w.slots.as_ptr() as usize), slots, "Liste der Fenster liegt noch im Pool");
    for pid in offen {
        d.beenden(pid);
    }
    d.ruhe(1500);
    // Das Hintergrundbild liegt mitten im Pool: Es entstand neu, während ein
    // Programm lief. Es rückt beiseite (ohne das startete der Browser gar
    // nicht). Eine Stufe weniger als der ganze Heap darf es sein: Fürs Fenster
    // fehlen je nach Zwischenspeichern insgesamt ein paar KB
    for (dunkel, nebenan) in [(true, "musik"), (false, "dateimanager")] {
        let (andere, _) = d.starten(nebenan);
        desktop::konfig::design_setzen(if dunkel { desktop::konfig::Design::Dunkel } else { desktop::konfig::Design::Hell });
        d.ruhe(1500);
        d.beenden(andere);
        d.ruhe(1500);
        for name in ["browser", "bildbetrachter"] {
            let (pid, heap) = d.starten(name);
            assert!(heap + 256 >= eintrag(name).heap(), "{name} nach neuem Hintergrund: nur {heap} KB");
            d.beenden(pid);
        }
    }
    // Der Browser hält, was er gar nicht benutzt; neben ihm gehen trotzdem
    // noch kleine Programme auf (Waveshare 25.12.: nach Uhr, Wetter und
    // Notizen keines mehr)
    let viele: Vec<(u32, usize)> = ["browser", "uhr", "wetter", "notizen", "rechner", "taskmanager", "kalender"].map(|n| d.starten(n)).into();
    let heap = |pid: u32| kern::liste().iter().find(|p| p.pid == pid).unwrap().heap_groesse / KB;
    println!("Browser: {} von {} KB; {}", heap(viele[0].0), viele[0].1, stand());
    assert!(heap(viele[0].0) >= 2560, "behält eine Reserve");
    for (pid, _) in viele {
        d.beenden(pid);
    }
    d.ruhe(1500);
    // Auch nacheinander, während die vier offen bleiben (Waveshare 25.12.: Bei
    // „Malen“ waren 3 MB frei, aber für sein Fenster kein Block)
    let vier: Vec<u32> = ["uhr", "wetter", "notizen", "browser"].map(|n| d.starten(n).0).into();
    let reihe = |d: &mut Lauf| {
        for name in ["einstellungen", "dateimanager", "taskmanager", "rechner", "malen", "kalender", "malen", "solitaer", "malen"] {
            let (pid, _) = d.starten(name);
            assert!(kern::neue_abstuerze().is_empty(), "{name} neben vier anderen: {}", stand());
            d.rollt((400, 280));
            assert!(frei_gesamt() >= RESERVE, "{name}: dem System bleibt zu wenig, {}", stand());
            d.beenden(pid);
        }
    };
    reihe(&mut d);
    // Dasselbe, wenn der eigene Heap des Systems knapp ist: Was beiseite
    // rückt, darf ihn nicht leeren (26.12.: Der freie Pool zählte mit, und
    // genau der Start, für den es Platz machte, ging nicht)
    SONST.store(frei_gesamt().saturating_sub(420 * KB), Relaxed);
    println!("eigener Heap knapp: {}", stand());
    // Seit dem Start endeten viele Programme, und die Liste darüber wuchs
    // einmal gerade jetzt: 12 KB mitten im Pool, für immer (am Gerät halb so
    // viel, das bleibt im Heap). Der Browser bekam danach je nach Zeitablauf
    // nur 6,5 bis 9 MB (26.12.)
    for _ in 0..130 {
        let pid = kern::starte(&KURZ).unwrap();
        while kern::liste().iter().any(|p| p.pid == pid) {
            kern::aufraeumen();
            std::thread::yield_now();
        }
    }
    reihe(&mut d);
    SONST.store(0, Relaxed);
    for pid in vier {
        d.beenden(pid);
    }
    d.ruhe(1500);
    // … und danach ist der Pool nicht zerteilt: Der Browser bekommt allein
    // wieder den ganzen Heap (oder wie oben eine Stufe weniger: Je nach
    // Zwischenspeichern fehlen im ganzen Pool ein paar KB fürs Fenster)
    let (_, heap) = d.starten("browser");
    assert!(heap + 256 >= eintrag("browser").heap(), "Browser danach: nur {heap} KB; {}", stand());
    let _ = std::fs::remove_dir_all(&wurzel);
}
