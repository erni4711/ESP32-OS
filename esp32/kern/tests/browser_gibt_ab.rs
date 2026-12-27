//! Waveshare 25.12.: Neben Uhr, Wetter, Notizen und dem Browser startete kein
//! Programm mehr („System-Heap unter 512 KB – kein Start“). `PSRAM frei 548 KB
//! (Block 240) Pool 445/16316 KB (Block 248) … browser 2601/9092 KB (Spitze
//! 3938)`: Der Browser hielt 9 MB und benutzte 2,6. Jetzt gibt er am Ende
//! seines Bereichs ab, was ein anderes Programm braucht, und bekommt es
//! zurück, solange es frei ist.
use kern::grafik::{TEST_SYSTEM_FREI, TEST_SYSTEM_GESAMT};
use kern::{KernAlloc, Plattform, ProgrammEintrag, StartFehler, bereichspool as pool, sys};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

const KB: usize = 1024;

/// So viele KB soll der Browser zusätzlich halten; `IST`, wenn es so weit ist.
static SOLL: AtomicUsize = AtomicUsize::new(0);
static IST: AtomicUsize = AtomicUsize::new(usize::MAX);
/// Er rechnet mit seinem Platz (`sys::speicher_behalten`), so viele ms.
static RECHNET: AtomicUsize = AtomicUsize::new(0);
static INHALT_OK: AtomicBool = AtomicBool::new(true);

fn stueck(i: usize, n: usize) -> Vec<u8> {
    (0..n).map(|k| (k * 7 + i) as u8).collect()
}

fn heil(i: usize, v: &[u8]) -> bool {
    v.iter().enumerate().all(|(k, &b)| b == (k * 7 + i) as u8)
}

fn browser() {
    sys::fenster(639, 415, 0x33_F0F0F0, 0, Some("Browser"));
    // Beim Laden 3,9 MB, danach bleiben 2,6 (mit Lücken dazwischen)
    let mut seite: Vec<Vec<u8>> = (0..112).map(|i| stueck(i, 32 * KB)).collect();
    let mut i = 0;
    seite.retain(|_| {
        i += 1;
        i % 3 != 0
    });
    let kennung: Vec<usize> = (0..112).filter(|i| (i + 1) % 3 != 0).collect();
    let mut dazu: Vec<Vec<u8>> = Vec::new();
    loop {
        sys::warte_ereignis_max(1);
        let ms = RECHNET.swap(0, SeqCst);
        if ms > 0 {
            sys::speicher_behalten(|| {
                let frei = sys::programm_speicher_groesster_block().unwrap();
                IST.store(0, SeqCst);
                std::thread::sleep(Duration::from_millis(ms as u64));
                // (was eben frei war, ist es noch)
                let v = stueck(1, frei);
                INHALT_OK.fetch_and(heil(1, &v), SeqCst);
            });
            continue;
        }
        let soll = SOLL.load(SeqCst);
        if IST.load(SeqCst) == soll {
            continue;
        }
        while dazu.len() * 64 < soll {
            // (wie NetSurf: `malloc` darf scheitern)
            let p = sys::speicher_holen(64 * KB);
            if p.is_null() {
                break;
            }
            // SAFETY: eben belegt.
            assert!(unsafe { sys::speicher_frei(p) });
            dazu.push(stueck(dazu.len(), 64 * KB - 64));
        }
        INHALT_OK.fetch_and(dazu.iter().enumerate().all(|(i, v)| heil(i, v)) && seite.iter().zip(&kennung).all(|(v, &i)| heil(i, v)), SeqCst);
        dazu.truncate(soll / 64);
        IST.store(soll, SeqCst);
    }
}

fn klein() {
    sys::fenster(299, 259, 0x33_F0F0F0, 0, Some("Klein"));
    // (rechnet fest mit seinem Heap)
    let v = stueck(3, 150 * KB);
    while sys::warte_ereignis() != 3 {
        assert!(heil(3, &v));
    }
}

static PROGRAMME: &[ProgrammEintrag] = &[
    ProgrammEintrag { name: "browser", heap_kb: 8704, bild_kb: 0, stapel_kb: 384, start: browser },
    ProgrammEintrag { name: "uhr", heap_kb: 256, bild_kb: 0, stapel_kb: 48, start: klein },
    ProgrammEintrag { name: "wetter", heap_kb: 512, bild_kb: 0, stapel_kb: 48, start: klein },
    ProgrammEintrag { name: "notizen", heap_kb: 1024, bild_kb: 0, stapel_kb: 48, start: klein },
    ProgrammEintrag { name: "rechner", heap_kb: 646, bild_kb: 0, stapel_kb: 48, start: klein },
    ProgrammEintrag { name: "taskmanager", heap_kb: 448, bild_kb: 0, stapel_kb: 48, start: klein },
    ProgrammEintrag { name: "@menu", heap_kb: 1300, bild_kb: 0, stapel_kb: 48, start: klein },
];

static BOARD: Plattform = Plattform {
    bereich_holen: |n| pool::bereich_holen(n).map_or(core::ptr::null_mut(), |a| a as *mut u8),
    bereich_frei: |p, n| assert!(pool::bereich_frei(p as usize, n), "Bereich nicht aus dem Pool"),
    ..kern::PC
};

fn bis(f: impl Fn() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(10), "Zeitüberschreitung: {was}; {:?}; {:?}; {:?}", pool::stand(), kern::liste(), kern::neue_abstuerze());
        std::thread::sleep(Duration::from_millis(3));
        kern::aufraeumen();
    }
}

fn offen(pid: u32) -> bool {
    sys::fenster_liste().iter().any(|f| f.pid == pid)
}

fn starten(name: &str) -> u32 {
    let pid = kern::starte_name(name).unwrap_or_else(|e| panic!("{name}: {e:?}, {:?}", pool::stand()));
    bis(|| offen(pid), name);
    pid
}

fn beenden(pid: u32) {
    kern::beende(pid);
    bis(|| kern::ende_von(pid).is_some(), "beendet");
    // (sein Bereich kommt mit der nächsten Runde zurück)
    kern::aufraeumen();
    kern::aufraeumen();
}

/// Heap des Browsers in Byte …
fn heap_genau(pid: u32) -> usize {
    kern::liste().iter().find(|p| p.pid == pid).expect("Browser läuft").heap_groesse
}

/// … und in KB.
fn heap(pid: u32) -> usize {
    heap_genau(pid) / KB
}

/// Lässt den Browser `kb` mehr halten und prüft alles, was er hat.
fn browser_haelt(kb: usize) {
    IST.store(usize::MAX, SeqCst);
    SOLL.store(kb, SeqCst);
    bis(|| IST.load(SeqCst) == kb, "Browser rechnet");
    assert!(INHALT_OK.load(SeqCst), "Inhalt des Browsers verändert");
}

#[test]
fn neben_dem_browser_startet_noch_etwas() {
    kern::init(&BOARD, PROGRAMME);
    kern::fenster::bildschirm(640, 480);
    let speicher = Vec::leak(vec![0u64; 16_316 * KB / 8]);
    pool::anlegen(speicher.as_ptr() as usize, 16_316 * KB);
    let anfang_pool = speicher.as_ptr() as usize;
    let leer = pool::stand().unwrap();
    // Dienste
    let dienste = pool::bereich_holen(2100 * KB).unwrap();
    let anfang = pool::stand().unwrap();
    let b = starten("browser");
    browser_haelt(0);
    let (genau, voll) = (heap_genau(b), heap(b));
    assert!(voll > 9000, "{voll} KB");
    let andere = ["uhr", "wetter", "notizen"].map(starten);
    // Bilder der Fenster und was sonst im Pool liegt
    TEST_SYSTEM_FREI.store(240 * KB, SeqCst);
    TEST_SYSTEM_GESAMT.store(548 * KB, SeqCst);
    let bilder = pool::stand().unwrap().0 - 248 * KB;
    let bilder = (pool::bereich_holen(bilder).unwrap(), bilder);
    let (_, block, _) = pool::stand().unwrap();
    assert!(block <= 248 * KB && kern::system_frei() < kern::prozess::START_RESERVE, "der Befund: {} KB", block / KB);
    let knapp = pool::stand().unwrap();

    // der Rechner, der Taskmanager und das Startmenü gehen auf
    for name in ["rechner", "taskmanager", "@menu"] {
        let t = Instant::now();
        let pid = starten(name);
        println!("{name}: {} ms, Browser {} von {voll} KB, Pool {:?}", t.elapsed().as_millis(), heap(b), pool::stand());
        let weg = voll - heap(b);
        assert!((512..4096).contains(&weg), "nur so viel wie nötig: {weg} KB");
        browser_haelt(0);
        beenden(pid);
    }
    assert!(kern::neue_abstuerze().is_empty());
    // Was das System vielleicht für immer behält, liegt nicht dort, wo der
    // Browser abgab: Ist er zu Ende, teilte es den Pool
    let ab = genau - heap_genau(b);
    let darueber = pool::stand().unwrap().0.saturating_sub(ab);
    let voller = (darueber > 0).then(|| pool::bereich_holen(darueber).unwrap());
    TEST_SYSTEM_GESAMT.store(300 * KB, SeqCst);
    let kruemel: Vec<Vec<u8>> = (0..8).map(|i| stueck(i, 9 * KB)).collect();
    let bild = stueck(9, 40 * KB);
    TEST_SYSTEM_GESAMT.store(548 * KB, SeqCst);
    let luecke = anfang_pool + heap_genau(b)..anfang_pool + genau;
    assert!(luecke.contains(&(bild.as_ptr() as usize)), "Grösseres darf in den Pool");
    assert!(kruemel.iter().all(|k| !luecke.contains(&(k.as_ptr() as usize))), "Krümel im Platz des Browsers");
    drop((kruemel, bild));
    assert!(voller.is_none_or(|a| pool::bereich_frei(a, darueber)));
    // Hat er zu tun, bekommt der Browser seinen Platz zurück …
    let vorher = heap(b);
    browser_haelt(6000);
    assert!(heap(b) > vorher + 512, "gewachsen: {vorher} → {} KB", heap(b));
    browser_haelt(0);

    // … und immer wieder: nichts bleibt liegen
    let (mut am_kleinsten, mut gewachsen) = (voll, 0);
    for i in 0..200 {
        let pid = starten(["rechner", "taskmanager"][i % 2]);
        am_kleinsten = am_kleinsten.min(heap(b));
        if i % 5 == 0 {
            browser_haelt(1500);
        }
        beenden(pid);
        if i % 2 == 0 {
            let vorher = heap(b);
            browser_haelt([6000, 5200][i / 2 % 2]);
            gewachsen += usize::from(heap(b) > vorher);
            browser_haelt(0);
        }
        let s = pool::stand().unwrap();
        assert_eq!(s.0 + heap_genau(b), knapp.0 + genau, "Runde {i}: nichts geht verloren");
    }
    println!("nach 200 Runden: Browser {} KB (am kleinsten {am_kleinsten}, {gewachsen}-mal gewachsen), Pool {:?}", heap(b), pool::stand());
    assert!(am_kleinsten >= 4096, "behält eine Reserve: {am_kleinsten} KB");
    assert!(gewachsen > 40, "{gewachsen}-mal gewachsen");

    // Er rechnet gerade mit seinem Platz: Wer etwas braucht, wartet kurz
    browser_haelt(6000);
    browser_haelt(0);
    let gross = heap(b);
    // (einmal reicht es fürs System, aber nicht für den Bereich, einmal für
    // beides nicht)
    for rest in [usize::MAX, 200 * KB] {
        let n = pool::stand().unwrap().0.saturating_sub(rest);
        println!("Pool {:?}, davon weg {n}", pool::stand());
        let voller = (n > 0).then(|| pool::bereich_holen(n).unwrap());
        IST.store(usize::MAX, SeqCst);
        RECHNET.store(250, SeqCst);
        bis(|| IST.load(SeqCst) == 0, "Browser rechnet");
        let pid = starten("rechner");
        browser_haelt(0);
        assert!(heap(b) < gross);
        beenden(pid);
        assert!(voller.is_none_or(|a| pool::bereich_frei(a, n)));
        browser_haelt(6000);
        browser_haelt(0);
    }

    // Braucht er alles selbst, geht wirklich nichts mehr – und er läuft weiter
    browser_haelt(9000);
    let r = kern::starte_name("rechner");
    assert_eq!(r, Err(StartFehler::KeinSpeicher), "{:?}", pool::stand());
    browser_haelt(0);
    assert!(kern::neue_abstuerze().is_empty());

    // Alles zu: der Pool ist wie am Anfang
    andere.into_iter().for_each(beenden);
    beenden(b);
    assert!(pool::bereich_frei(bilder.0, bilder.1));
    assert_eq!(pool::stand().unwrap(), anfang);
    assert!(pool::bereich_frei(dienste, 2100 * KB));
    assert_eq!(pool::stand().unwrap(), leer);
}
