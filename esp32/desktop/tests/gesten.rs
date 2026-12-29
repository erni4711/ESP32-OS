//! D3–D7-Nachweis (PC): Gesten über die Gestenerkennung (wie am Board vom
//! Touch-Treiber bzw. Autopiloten), Wirkung beim Programm geprüft, Fotos.

use desktop::gesten::Gesten;
use kern::{KernAlloc, ProgrammEintrag, sys};
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

static KNOPF: AtomicU32 = AtomicU32::new(0);
static SCROLL: AtomicI32 = AtomicI32::new(0);
static ZOOM: AtomicU32 = AtomicU32::new(1000);
/// So oft hat „ziel“ sein Fenster gezeichnet.
static GEMALT: AtomicU32 = AtomicU32::new(0);
static SERIELL: Mutex<()> = Mutex::new(());
/// Zeigt „ziel“ eine Liste mit Bildlauf?
static LISTE: AtomicBool = AtomicBool::new(false);

fn ziel() {
    sys::maske(0x27);
    loop {
        match sys::warte_ereignis() {
            1 => {
                sys::neuzeichnen(1);
                sys::fenster(100 << 16 | 299, 60 << 16 | 199, 0x33 << 24 | 0xE6E6E6, 0, Some("Gesten"));
                sys::knopf(20 << 16 | 99, 20 << 16 | 39, 7, 0x3A7AC0);
                if LISTE.load(Ordering::SeqCst) {
                    sys::malen(|z| desktop::ui::z_bildlauf(z, desktop::ui::farben(), (280, 4, 3, 130), 1000, 130, 0));
                }
                sys::neuzeichnen(2);
                GEMALT.fetch_add(1, Ordering::SeqCst);
            }
            3 => KNOPF.store(sys::knopf_id(), Ordering::SeqCst),
            6 => {
                let s = sys::maus(7) as i16 as i32;
                SCROLL.fetch_add(s, Ordering::SeqCst);
                let (z, _, _) = sys::zoom_holen();
                if z != 1000 {
                    ZOOM.store(ZOOM.load(Ordering::SeqCst) * z / 1000, Ordering::SeqCst);
                }
            }
            _ => {}
        }
    }
}

/// Eine Liste unter einer Werkzeugleiste mit einem Knopf (9), wie der Browser
fn leiste() {
    use kern::rollflaeche::{Grenzen, Sicht, anmelden};
    sys::maske(0x27);
    loop {
        match sys::warte_ereignis() {
            1 => {
                sys::neuzeichnen(1);
                sys::fenster(100 << 16 | 299, 60 << 16 | 199, 0x33 << 24 | 0xE6E6E6, 0, Some("Leiste"));
                sys::knopf(20 << 16 | 99, 2 << 16 | 25, 9, 0x3A7AC0);
                let bahn = (280, 44, 3, 100);
                sys::malen(|z| desktop::ui::z_bildlauf(z, desktop::ui::farben(), bahn, 1000, 100, 0));
                let l = (0, 40, 290, 110);
                anmelden(Sicht { nr: 0, seite: 1, l, inhalt: 1000, zeilen: (0, 0), grenzen: Grenzen::KEINE, leiste: bahn, leiste_rand: 0, leiste_alt: None, eigener_grund: false, kanten: false, deckend: None }, 0);
                sys::neuzeichnen(2);
            }
            _ => {}
        }
    }
}

/// Eine Seite wie im Browser: Sie rollt selbst und meldet das immer. Passt sie
/// ganz ins Fenster, bewegt ein Wisch nichts.
static SEITE_LANG: AtomicBool = AtomicBool::new(false);

fn seite() {
    sys::maske(0x27);
    sys::schwung(true);
    loop {
        match sys::warte_ereignis() {
            1 => {
                sys::neuzeichnen(1);
                sys::fenster(100 << 16 | 299, 60 << 16 | 199, 0x33 << 24 | 0xE6E6E6, 0, Some("Seite"));
                sys::knopf(20 << 16 | 99, 20 << 16 | 39, 8, 0x3A7AC0);
                sys::neuzeichnen(2);
            }
            3 => KNOPF.store(sys::knopf_id(), Ordering::SeqCst),
            6 => {
                let s = sys::maus(7) as i16 as i32;
                if s != 0 && SEITE_LANG.load(Ordering::SeqCst) {
                    sys::rechteck(150 << 16 | 100, 20 << 16 | 100, (SCROLL.load(Ordering::SeqCst) as u32 & 0xFF) | 0x204000);
                }
                SCROLL.fetch_add(s, Ordering::SeqCst);
            }
            _ => {}
        }
    }
}

/// Z130: Rechner mit zwei Ziffern
static GETIPPT: Mutex<Vec<u32>> = Mutex::new(Vec::new());

fn ziffern() {
    loop {
        match sys::warte_ereignis() {
            1 => {
                sys::neuzeichnen(1);
                sys::fenster(100 << 16 | 299, 60 << 16 | 199, 0x33 << 24 | 0xE6E6E6, 0, Some("Ziffern"));
                for i in 0..2 {
                    sys::knopf((20 + i * 120) << 16 | 79, 20 << 16 | 39, i + 1, 0x3A7AC0);
                }
                sys::neuzeichnen(2);
            }
            3 => {
                let id = sys::knopf_id();
                kern::kern_abschnitt(|| GETIPPT.lock().unwrap().push(id >> 8));
            }
            _ => {}
        }
    }
}

/// Eine Tastatur, die gerade umzeichnet: Der Buchstabe (9) kommt erst nach
/// 200 ms.
fn langsam() {
    sys::finger_selbst();
    loop {
        if sys::warte_ereignis_max(5) == 1 {
            sys::neuzeichnen(1);
            sys::fenster(639, 300 << 16 | 59, 0x33 << 24 | 0xE6E6E6, 0, Some("Langsam"));
            sys::neuzeichnen(2);
        }
        while let Some(f) = sys::finger_holen() {
            if f.was == kern::fenster::FingerArt::Zu {
                std::thread::sleep(Duration::from_millis(200));
                kern::kern_abschnitt(|| GETIPPT.lock().unwrap().push(9));
            }
        }
    }
}

fn liste() {
    let _ = kolibri::dialog::datei_dialog(kolibri::dialog::Modus::Oeffnen, "/sys", "", (420, 330), (10, 10));
}

/// Schwebt, reicht aber bis fast an den unteren Rand (wie die Uhr).
fn hoch() {
    loop {
        if sys::warte_ereignis() == 1 {
            sys::neuzeichnen(1);
            sys::fenster(100 << 16 | 299, 2 << 16 | 355, 0x33 << 24 | 0xE6E6E6, 0, Some("Hoch"));
            sys::neuzeichnen(2);
        }
    }
}

static P: &[ProgrammEintrag] = &[
    ProgrammEintrag { name: "hoch", heap_kb: 256, bild_kb: 0, stapel_kb: 128, start: hoch },
    ProgrammEintrag { name: "ziel", heap_kb: 256, bild_kb: 0, stapel_kb: 128, start: ziel },
    ProgrammEintrag { name: "leiste", heap_kb: 256, bild_kb: 0, stapel_kb: 128, start: leiste },
    ProgrammEintrag { name: "seite", heap_kb: 256, bild_kb: 0, stapel_kb: 128, start: seite },
    ProgrammEintrag { name: "ziffern", heap_kb: 256, bild_kb: 0, stapel_kb: 128, start: ziffern },
    ProgrammEintrag { name: "@tastatur", heap_kb: 256, bild_kb: 0, stapel_kb: 128, start: langsam },
    ProgrammEintrag { name: "liste", heap_kb: 512, bild_kb: 0, stapel_kb: 128, start: liste },
    ProgrammEintrag { name: "@icon", heap_kb: 1792, bild_kb: 0, stapel_kb: 128, start: desktop::shell::icon },
    ProgrammEintrag { name: "info", heap_kb: 256, bild_kb: 0, stapel_kb: 128, start: desktop::shell::info },
];

fn init() -> std::sync::MutexGuard<'static, ()> {
    let g = SERIELL.lock().unwrap_or_else(|e| e.into_inner());
    kern::init(&kern::PC, P);
    // Programme des vorigen Tests (gleicher Prozess) beenden
    for p in kern::liste() {
        kern::zwangsbeenden(p.pid, 2000);
    }
    // auch den Glas-Hintergrund ihres Schreibtischs (die Reihenfolge der
    // Tests ist zufällig)
    kern::glas::desktop_setzen(None);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    g
}

fn fnv(px: &[u32]) -> u64 {
    px.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &p| (h ^ u64::from(p)).wrapping_mul(0x100_0000_01b3))
}

fn bild(name: &str) {
    std::thread::sleep(Duration::from_millis(200));
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    std::fs::create_dir_all(&dir).unwrap();
    let ist = format!("{:016x}", fnv(&px));
    if std::env::var_os("ERWARTET_NEU").is_some() {
        desktop::bild_schreiben(&dir.join(format!("{name}.png")), &spatz::image::encode_png(w, h, &px));
        std::fs::write(dir.join(format!("{name}.fnv")), &ist).unwrap();
    } else {
        let soll = std::fs::read_to_string(dir.join(format!("{name}.fnv"))).expect("ERWARTET_NEU=1");
        if soll.trim() != ist {
            desktop::bild_schreiben(&dir.join(format!("{name}.ist.png")), &spatz::image::encode_png(w, h, &px));
            panic!("Bild {name} weicht ab");
        }
    }
}

/// Finger-Folge abspielen: (ms, Finger), dazwischen kurz warten.
fn folge(g: &mut Gesten, t0: &mut u64, schritte: &[(u64, [Option<(i32, i32)>; 2])]) {
    for &(dt, f) in schritte {
        *t0 += dt;
        g.schritt(*t0, f);
        std::thread::sleep(Duration::from_millis(5));
    }
    // Leerlaufschritt: offenen Klick loslassen (am Board kommt jedes Bild einer)
    *t0 += 100;
    g.schritt(*t0, LOS);
    std::thread::sleep(Duration::from_millis(80));
}

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(5), "Zeitüberschreitung: {was}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn fenster(titel: &str) -> Option<(i32, i32, i32, i32)> {
    kern::kern_abschnitt(|| {
        kern::fenster::mit_welt(|w| {
            let s = w.fenster_liste().into_iter().find(|f| f.titel == titel)?.slot;
            let f = w.slots[s].as_ref()?.fenster.as_ref()?;
            Some((f.x, f.y, f.w, f.h))
        })
    })
}

const AUF: fn(i32, i32) -> [Option<(i32, i32)>; 2] = |x, y| [Some((x, y)), None];
const LOS: [Option<(i32, i32)>; 2] = [None, None];

#[test]
fn tippen_halten_wischen_zoomen_ziehen() {
    let _g = init();
    let pid = kern::starte_name("ziel").unwrap();
    bis(|| fenster("Gesten").is_some(), "Fenster");
    std::thread::sleep(Duration::from_millis(100));
    let mut g = Gesten::default();
    let mut t = 1000u64;
    // Knopf 7: Arbeitsbereich (105, 108) + (20, 20) → Mitte (175, 148)
    // D3: Tippen = Linksklick
    folge(&mut g, &mut t, &[(0, AUF(175, 148)), (80, AUF(176, 149)), (60, LOS)]);
    bis(|| KNOPF.load(Ordering::SeqCst) == 7 << 8, "Tippen → Knopf 7 links");
    // D4: Halten = Rechtsklick (al Bit 1)
    KNOPF.store(0, Ordering::SeqCst);
    let mut s = vec![(0, AUF(175, 148))];
    s.extend((0..14).map(|_| (50, AUF(175, 148))));
    s.push((50, LOS));
    folge(&mut g, &mut t, &s);
    bis(|| KNOPF.load(Ordering::SeqCst) == (7 << 8 | 2), "Halten → Knopf 7 rechts");
    // D5: Wischen nach oben 120 px in 150 ms → +10 Scrollschritte
    SCROLL.store(0, Ordering::SeqCst);
    let mut s = vec![(0, AUF(300, 280))];
    s.extend((1..=6).map(|i| (25, AUF(300, 280 - 20 * i))));
    s.push((20, LOS));
    folge(&mut g, &mut t, &s);
    bis(|| SCROLL.load(Ordering::SeqCst) == 10, "Wischen → Scroll +10");
    // D6: zwei Finger 100 → 200 px auseinander → Zoom ×2
    ZOOM.store(1000, Ordering::SeqCst);
    let mut s = vec![(0, [Some((250, 200)), Some((350, 200))])];
    s.extend((1..=10).map(|i| (30, [Some((250 - 5 * i, 200)), Some((350 + 5 * i, 200))])));
    s.push((30, LOS));
    folge(&mut g, &mut t, &s);
    bis(|| (1900..=2100).contains(&ZOOM.load(Ordering::SeqCst)), "Zoom ×2");
    // D7: Titelleiste ziehen um (+120, +40)
    let (x0, y0, w0, h0) = fenster("Gesten").unwrap();
    let mut s = vec![(0, AUF(x0 + 60, y0 + 20))];
    s.extend((1..=8).map(|i| (30, AUF(x0 + 60 + 15 * i, y0 + 20 + 5 * i))));
    s.push((30, LOS));
    folge(&mut g, &mut t, &s);
    let (x1, y1, _, _) = fenster("Gesten").unwrap();
    assert_eq!((x1 - x0, y1 - y0), (120, 40), "verschoben");
    bild("d7_verschoben");
    // H6: Das Fenster folgt schon ab dem zweiten Punkt; zittert der Finger beim
    // Tippen, liegt es danach wieder am alten Platz
    t += 2000;
    for (p, soll, was) in [((0, 0), (0, 0), "aufgesetzt"), ((1, 0), (0, 0), "ein Punkt ist Zittern"), ((3, 1), (3, 1), "folgt sofort")] {
        t += 16;
        g.schritt(t, AUF(x1 + 60 + p.0, y1 + 20 + p.1));
        assert_eq!(fenster("Gesten").unwrap(), (x1 + soll.0, y1 + soll.1, w0, h0), "{was}");
    }
    folge(&mut g, &mut t, &[(16, LOS)]);
    assert_eq!(fenster("Gesten").unwrap(), (x1, y1, w0, h0), "war ein Tipp");
    // Es hängt nicht mehr am Finger: Sein Programm malt gleich wieder
    let (n, ab) = (GEMALT.load(Ordering::SeqCst), Instant::now());
    sys::alle_neu_zeichnen();
    bis(|| GEMALT.load(Ordering::SeqCst) > n, "malt wieder");
    assert!(ab.elapsed() < Duration::from_millis(500), "malt erst nach {:?}", ab.elapsed());
    t += 2000;
    // D7: Doppeltipp auf die Titelleiste → maximiert (Arbeitsfläche), nochmal → zurück
    folge(&mut g, &mut t, &[(0, AUF(x1 + 60, y1 + 20)), (60, LOS), (120, AUF(x1 + 60, y1 + 20)), (60, LOS)]);
    bis(|| fenster("Gesten").is_some_and(|f| f.2 == 640), "maximiert");
    bild("d7_maximiert");
    folge(&mut g, &mut t, &[(1000, AUF(200, 20)), (60, LOS), (120, AUF(200, 20)), (60, LOS)]);
    bis(|| fenster("Gesten") == Some((x1, y1, w0, h0)), "wiederhergestellt");
    // Weit nach links und unten geschoben bleibt neben den Knöpfen und über
    // der Taskleiste genug Titel, um es zurückzuholen
    let flaeche = |u| kern::kern_abschnitt(|| kern::fenster::mit_welt(|w| w.arbeitsflaeche.3 = u));
    flaeche(311);
    for ziel in [(-300, 200), (300, 350)] {
        let (x, y, ..) = fenster("Gesten").unwrap();
        let von = (x.max(0) + 30, y + 20);
        assert!(sys::eingabe::kopf_bei(von.0, von.1).is_some(), "Titel nicht zu fassen: {:?}", (x, y));
        t += 1000;
        folge(&mut g, &mut t, &[(0, AUF(von.0, von.1)), (30, AUF(von.0 + 20, von.1)), (30, AUF(ziel.0, ziel.1)), (30, LOS)]);
        let (x, y, ..) = fenster("Gesten").unwrap();
        assert!(sys::eingabe::kopf_bei(x.max(0) + 50, y + 20).is_some(), "nach {ziel:?} nicht mehr zu fassen: {:?}", (x, y));
        assert!(y + kern::fenster::mit_welt(|w| w.skin.hoehe) <= 312, "hinter der Taskleiste: {y}");
    }
    flaeche(359);
    kern::beende(pid);
}

/// Z130: Zwei Daumen tippen abwechselnd, der nächste setzt auf, bevor der
/// vorige weg ist – jeder Tipp zählt, in der Reihenfolge; ebenso zwei Finger
/// zugleich. Wer zoomt, tippt nicht.
/// Der zweite von zwei schnellen Tipps trifft nicht das Fenster, das eben
/// dazwischen aufging.
#[test]
fn doppelt_getippt_trifft_kein_neues_fenster() {
    let _g = init();
    let mut g = Gesten::default();
    let mut t = 1000u64;
    kern::starte_name("ziel").unwrap();
    bis(|| fenster("Gesten").is_some(), "Fenster");
    std::thread::sleep(Duration::from_millis(100));
    KNOPF.store(0, Ordering::SeqCst);
    let tipp = [(0, AUF(175, 148)), (60, LOS)];
    folge(&mut g, &mut t, &tipp);
    bis(|| KNOPF.load(Ordering::SeqCst) == 7 << 8, "erster Tipp");
    kern::starte_name("ziffern").unwrap();
    bis(|| fenster("Ziffern").is_some(), "neues Fenster darüber");
    std::thread::sleep(Duration::from_millis(100));
    GETIPPT.lock().unwrap().clear();
    folge(&mut g, &mut t, &tipp);
    folge(&mut g, &mut t, &tipp);
    assert!(GETIPPT.lock().unwrap().is_empty(), "schnell hintereinander: nichts");
    t += 400;
    folge(&mut g, &mut t, &tipp);
    bis(|| *GETIPPT.lock().unwrap() == [1], "danach gilt der Tipp");
    GETIPPT.lock().unwrap().clear();
}

/// Auch ein Fenster bis zur Taskleiste hat seitlich einen Rand: ein schmaler
/// Schatten, der unten vor ihr ausläuft.
#[test]
fn hohes_fenster_hat_einen_schatten() {
    let _g = init();
    kern::starte_name("hoch").unwrap();
    bis(|| fenster("Hoch") == Some((100, 2, 300, 356)), "Fenster");
    std::thread::sleep(Duration::from_millis(400));
    let (w, _, px) = sys::foto();
    let hell = |x: u32, y: u32| (px[(y * w as u32 + x) as usize] & 0xFFFFFF).to_be_bytes().iter().map(|&b| u32::from(b)).sum::<u32>();
    let grund = hell(500, 180);
    assert!(hell(401, 180) + 15 < grund && hell(98, 180) + 15 < grund, "{} {} {grund}", hell(401, 180), hell(98, 180));
    assert_eq!((hell(410, 180), hell(250, 359)), (grund, grund), "schmal, und unten keiner");
}

/// Ein Tipp überholt den Buchstaben davor nicht, auch wenn die Tastatur noch
/// zeichnet; wartet sie zu lange, gilt er trotzdem.
#[test]
fn tipp_wartet_auf_die_tastatur() {
    let _g = init();
    kern::starte_name("ziffern").unwrap();
    bis(|| fenster("Ziffern").is_some(), "Fenster");
    kern::starte_name("@tastatur").unwrap();
    bis(|| fenster("Langsam").is_some(), "Tastatur");
    std::thread::sleep(Duration::from_millis(100));
    GETIPPT.lock().unwrap().clear();
    let (mut g, mut t) = (Gesten::default(), 1000u64);
    let taste = [(100, AUF(300, 330)), (40, LOS)];
    for (dt, p) in taste.into_iter().chain([(60, AUF(165, 148)), (40, LOS)]) {
        t += dt;
        g.schritt(t, p);
    }
    let bilder = |g: &mut Gesten, t: &mut u64, n: usize| {
        let ab = Instant::now();
        while GETIPPT.lock().unwrap().len() < n && ab.elapsed() < Duration::from_secs(5) {
            *t += 16;
            g.schritt(*t, LOS);
            std::thread::sleep(Duration::from_millis(16));
        }
        core::mem::take(&mut *GETIPPT.lock().unwrap())
    };
    assert_eq!(bilder(&mut g, &mut t, 2), [9, 1], "erst der Buchstabe");
    // drei Buchstaben auf einmal (600 ms): So lange wartet kein Tipp
    for (dt, p) in [taste, taste, taste].into_iter().flatten().chain([(60, AUF(165, 148)), (40, LOS)]) {
        t += dt;
        g.schritt(t, p);
    }
    let v = bilder(&mut g, &mut t, 4);
    assert!(v.contains(&1) && v[3] == 9, "{v:?}");
    // zwei Tipps warten, der erste traf keinen Knopf und ist noch gedrückt:
    // Der zweite zählt trotzdem
    for (dt, p) in taste.into_iter().chain([(60, AUF(300, 200)), (40, LOS)]) {
        t += dt;
        g.schritt(t, p);
    }
    std::thread::sleep(Duration::from_millis(160));
    for (dt, p) in [(60, AUF(165, 148)), (40, LOS)] {
        t += dt;
        g.schritt(t, p);
    }
    assert_eq!(bilder(&mut g, &mut t, 2), [9, 1], "beide Tipps");
    // der Buchstabe schliesst das Fenster unter dem Tipp (Eingabetaste im
    // Dialog): Er trifft nicht das dahinter
    let pid = kern::starte_name("ziel").unwrap();
    bis(|| fenster("Gesten").is_some(), "Fenster davor");
    std::thread::sleep(Duration::from_millis(100));
    for (dt, p) in taste.into_iter().chain([(60, AUF(165, 148)), (40, LOS)]) {
        t += dt;
        g.schritt(t, p);
    }
    kern::beende(pid);
    bis(|| fenster("Gesten").is_none(), "Fenster davor zu");
    assert_eq!(bilder(&mut g, &mut t, 1), [9]);
    for _ in 0..40 {
        t += 16;
        g.schritt(t, LOS);
        std::thread::sleep(Duration::from_millis(16));
    }
    assert!(GETIPPT.lock().unwrap().is_empty(), "dahinter kommt nichts an");
}

#[test]
fn zwei_finger_tippen_nacheinander() {
    let _g = init();
    let pid = kern::starte_name("ziffern").unwrap();
    bis(|| fenster("Ziffern").is_some(), "Fenster");
    std::thread::sleep(Duration::from_millis(100));
    let (mut g, mut t) = (Gesten::default(), 1000u64);
    let p = |i: u32| (100 + 5 + 20 + 40 + (i as i32 - 1) * 120, 60 + 48 + 40);
    let geholt = |n: usize| {
        let ab = Instant::now();
        while GETIPPT.lock().unwrap().len() < n && ab.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(10));
        }
        std::thread::sleep(Duration::from_millis(100));
        core::mem::take(&mut *GETIPPT.lock().unwrap())
    };
    // 1 2 1 2 1, je 30 ms zusammen
    let f = |i: u32| Some(p(i));
    let s = [(0, [f(1), None]), (50, [f(1), f(2)]), (30, [None, f(2)]), (50, [f(1), f(2)]), (30, [f(1), None]), (50, [f(1), f(2)]), (30, [None, f(2)]), (50, [f(1), f(2)]), (30, [f(1), None]), (50, LOS)];
    folge(&mut g, &mut t, &s);
    assert_eq!(geholt(5), [1, 2, 1, 2, 1]);
    // der zweite ist zuerst weg, dann beide zugleich
    folge(&mut g, &mut t, &[(500, [f(1), None]), (40, [f(1), f(2)]), (60, [f(1), None]), (60, LOS)]);
    assert_eq!(geholt(2), [2, 1]);
    folge(&mut g, &mut t, &[(500, [f(1), f(2)]), (80, LOS)]);
    assert_eq!(geholt(2), [1, 2]);
    // zwei Finger ruhen lange (zum Zoomen angesetzt), dann hebt einer nach
    // dem anderen ab: weder Tipp noch langer Druck
    folge(&mut g, &mut t, &[(500, [f(1), f(2)]), (400, [f(1), f(2)]), (400, [f(1), f(2)]), (16, [f(1), None]), (16, [f(1), None]), (16, LOS)]);
    assert_eq!(geholt(1), [0; 0], "ruhende Finger");
    // ein Daumen ruht am Rand (lange gedrückt), der andere tippt weiter
    let daumen = Some((630, 200));
    folge(&mut g, &mut t, &[(500, [daumen, None]), (400, [daumen, None]), (400, [daumen, None])]);
    let s = [(0, [daumen, None]), (100, [daumen, f(1)]), (60, [daumen, None]), (100, [daumen, f(2)]), (60, [daumen, None]), (900, [daumen, None])];
    for (dt, f) in s {
        t += dt;
        g.schritt(t, f);
    }
    assert_eq!(geholt(2), [1, 2], "neben dem ruhenden Daumen");
    folge(&mut g, &mut t, &[(50, LOS)]);
    // auseinanderziehen: kein Tipp, auch nicht vom letzten Finger
    let zieh = |i: i32| [Some((p(1).0 - 4 * i, p(1).1)), Some((p(2).0 + 4 * i, p(2).1))];
    folge(&mut g, &mut t, &[(500, zieh(0)), (20, zieh(2)), (20, zieh(5)), (20, zieh(8)), (20, [zieh(8)[0], None]), (30, LOS)]);
    assert_eq!(geholt(1), [0; 0]);
    kern::beende(pid);
}

#[test]
fn wischen_blaettert_liste_und_kontextmenue() {
    let _g = init();
    let dir = std::env::temp_dir().join(format!("esp32os_d5_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for i in 0..30 {
        std::fs::write(dir.join(format!("datei_{i:02}.txt")), b"x").unwrap();
    }
    kern::datei::einhaengen("/sys", &dir);
    let pid = kern::starte_name("liste").unwrap();
    bis(|| fenster("Open file").is_some(), "Dateidialog");
    // zu ihm gehört ein Programm: Verkleinern gibt es nur dort. (Die Knöpfe
    // kommen erst, wenn der Rahmen steht; geprüft wird ohne die Welt in der
    // Hand, sonst sperrt ein Fehler hier alle anderen aus)
    let kreuze = || {
        kern::kern_abschnitt(|| {
            kern::fenster::mit_welt(|w| {
                let d = w.slots.iter().flatten().filter_map(|s| s.fenster.as_ref()).find(|f| f.titel == "Open file");
                d.map_or(0, |d| d.knoepfe.iter().filter(|k| k.system).count())
            })
        })
    };
    bis(|| kreuze() > 0, "Kreuz");
    assert_eq!(kreuze(), 1, "nur das Kreuz");
    bild("d5_liste_vorher");
    let mut g = Gesten::default();
    let mut t = 50_000u64;
    let mut s = vec![(0, AUF(200, 300))];
    s.extend((1..=8).map(|i| (20, AUF(200, 300 - 20 * i))));
    s.push((20, LOS));
    folge(&mut g, &mut t, &s);
    bild("d5_liste_nachher");
    kern::beende(pid);

    // D4: langer Druck auf ein Desktop-Symbol → Kontextmenü → „Öffnen“
    desktop::shell::anwendungen_setzen(&[desktop::shell::Anwendung { programm: "info", titel: "Info", titel_de: "Info", symbol: 113, auf_desktop: true }]);
    // Z50: ohne Widgets (sie zeigen die echte Uhrzeit, das Bild wird per
    // Prüfsumme verglichen)
    desktop::widgets::AN.store(0, core::sync::atomic::Ordering::Relaxed);
    let icon = kern::starte_name("@icon").unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let mut s = vec![(0, AUF(50, 40))];
    s.extend((0..14).map(|_| (50, AUF(50, 40))));
    s.push((50, LOS));
    folge(&mut g, &mut t, &s);
    std::thread::sleep(Duration::from_millis(200));
    bild("d4_kontextmenue");
    // erster Eintrag „Öffnen“
    let (mx, my) = desktop::ui::knopf_holen("@icon", 10).expect("Kontextmenü");
    folge(&mut g, &mut t, &[(500, AUF(mx, my)), (60, LOS)]);
    bis(|| fenster("About ESP32-OS").is_some(), "Info über Kontextmenü geöffnet");
    kern::beende(icon);
    // Info wieder schließen: sonst steht das Fenster im Bild des anderen
    // Tests (gleicher Prozess, Reihenfolge der Tests nicht fest)
    for p in kern::liste().into_iter().filter(|p| p.name == "info") {
        kern::beende(p.pid);
    }
    bis(|| fenster("About ESP32-OS").is_none(), "Info geschlossen");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Z81: Nach schnellem Wischen rollt eine Liste aus, ein Tipp hält sie an und
/// klickt nicht; langsam losgelassen bleibt sie stehen. Ohne Bildlauf
/// (Wischen als Geste: Blättern, Lenken, Entsperren) rollt nichts nach.
#[test]
fn ausrollen_nach_dem_wischen() {
    let _g = init();
    let mut g = Gesten::default();
    g.mit_schwung = true;
    let mut t = 1000u64;
    kern::starte_name("ziel").unwrap();
    bis(|| fenster("Gesten").is_some(), "Fenster");
    std::thread::sleep(Duration::from_millis(200));
    // Rest des vorigen Tests (die Reihenfolge ist zufällig)
    SCROLL.store(0, Ordering::SeqCst);
    let (x, y0) = (300, 230);
    for i in 0..8 {
        t += 16;
        g.schritt(t, AUF(x, y0 - i * 10));
    }
    for _ in 0..40 {
        t += 16;
        g.schritt(t, LOS);
    }
    bis(|| SCROLL.load(Ordering::SeqCst).abs() >= 4, "Weg des Fingers");
    std::thread::sleep(Duration::from_millis(100));
    let weg = SCROLL.swap(0, Ordering::SeqCst);
    assert!((4..=7).contains(&weg.abs()), "ohne Liste nur der Weg des Fingers: {weg}");
    LISTE.store(true, Ordering::SeqCst);
    kern::fenster::neu_zeichnen(kern::liste().iter().find(|p| p.name == "ziel").unwrap().pid);
    std::thread::sleep(Duration::from_millis(200));
    let wischen = |g: &mut Gesten, t: &mut u64, dt: u64, warten: u64| {
        for i in 0..8 {
            *t += dt;
            g.schritt(*t, AUF(x, y0 - i * 10));
        }
        *t += warten;
        if warten > 60 {
            g.schritt(*t, AUF(x, y0 - 70));
            *t += 10;
        }
        g.schritt(*t, LOS);
        std::thread::sleep(Duration::from_millis(120));
        SCROLL.swap(0, Ordering::SeqCst)
    };
    // schnell (10 px je 16 ms): etwa 5 Schritte mit dem Finger, dann rollt es
    let mit_finger = wischen(&mut g, &mut t, 16, 10);
    assert!((4..=7).contains(&mit_finger.abs()), "{mit_finger}");
    let mut stand = Vec::new();
    for _ in 0..200 {
        t += 16;
        g.schritt(t, LOS);
        if t % 160 < 16 {
            std::thread::sleep(Duration::from_millis(15));
            stand.push(SCROLL.load(Ordering::SeqCst));
        }
    }
    std::thread::sleep(Duration::from_millis(100));
    let gerollt = SCROLL.swap(0, Ordering::SeqCst);
    // Weg = Tempo mal Abklingzeit: 0,625 px/ms * 325 ms = 200 px = 16 Schritte
    assert!(gerollt.signum() == mit_finger.signum() && (12..=18).contains(&gerollt.abs()), "ausgerollt {gerollt}, Verlauf {stand:?}");
    // langsam losgelassen (Finger lag still): kein Ausrollen
    let _ = wischen(&mut g, &mut t, 16, 200);
    for _ in 0..30 {
        t += 16;
        g.schritt(t, LOS);
    }
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(SCROLL.swap(0, Ordering::SeqCst), 0, "steht");
    // anhalten: Tipp auf den Knopf während des Rollens klickt nicht
    let _ = wischen(&mut g, &mut t, 16, 10);
    for _ in 0..5 {
        t += 16;
        g.schritt(t, LOS);
    }
    KNOPF.store(0, Ordering::SeqCst);
    let (fx, fy, _, _) = fenster("Gesten").unwrap();
    let knopf = (fx + 5 + 60, fy + 48 + 30);
    t += 16;
    g.schritt(t, AUF(knopf.0, knopf.1));
    t += 80;
    g.schritt(t, LOS);
    t += 100;
    g.schritt(t, LOS);
    std::thread::sleep(Duration::from_millis(150));
    SCROLL.store(0, Ordering::SeqCst);
    for _ in 0..30 {
        t += 16;
        g.schritt(t, LOS);
    }
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!((KNOPF.load(Ordering::SeqCst), SCROLL.load(Ordering::SeqCst)), (0, 0), "angehalten, nicht geklickt");
    // der nächste Tipp klickt wieder
    folge(&mut g, &mut t, &[(300, AUF(knopf.0, knopf.1)), (80, LOS)]);
    bis(|| KNOPF.load(Ordering::SeqCst) != 0, "Klick danach");
    LISTE.store(false, Ordering::SeqCst);
}

/// Suchrunde 29.12.: Auf einer Seite, die ganz ins Fenster passt, bewegt ein
/// Wisch nichts. Der Schwung lief trotzdem unsichtbar weiter, und der nächste
/// Tipp hielt nur ihn an (Browser, Startseite: bis 1,5 s lang ging jeder Tipp
/// verloren). Bewegt sich etwas, hält der Finger es weiter an.
#[test]
fn tipp_gilt_wenn_der_wisch_nichts_bewegt() {
    let _g = init();
    let mut g = Gesten::default();
    g.mit_schwung = true;
    let mut t = 1000u64;
    kern::starte_name("seite").unwrap();
    bis(|| fenster("Seite").is_some(), "Fenster");
    std::thread::sleep(Duration::from_millis(200));
    let (fx, fy, _, _) = fenster("Seite").unwrap();
    let knopf = (fx + 5 + 60, fy + 48 + 30);
    for lang in [false, true] {
        SEITE_LANG.store(lang, Ordering::SeqCst);
        SCROLL.store(0, Ordering::SeqCst);
        for i in 0..8 {
            t += 16;
            g.schritt(t, AUF(300, 230 - i * 10));
        }
        t += 10;
        g.schritt(t, LOS);
        // 0,3 s später, der Schwung liefe noch
        for _ in 0..18 {
            t += 16;
            g.schritt(t, LOS);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_ne!(SCROLL.load(Ordering::SeqCst), 0, "Schritte kommen an");
        KNOPF.store(0, Ordering::SeqCst);
        folge(&mut g, &mut t, &[(16, AUF(knopf.0, knopf.1)), (80, LOS), (100, LOS)]);
        if lang {
            std::thread::sleep(Duration::from_millis(200));
            assert_eq!(KNOPF.load(Ordering::SeqCst), 0, "angehalten, nicht geklickt");
        } else {
            bis(|| KNOPF.load(Ordering::SeqCst) != 0, "Klick auf der Seite, die nicht rollt");
        }
        folge(&mut g, &mut t, &[(900, LOS), (900, LOS)]);
    }
}

/// Rollt der Inhalt noch aus, gilt ein Tipp auf das Kreuz und auf die
/// Werkzeugleiste gleich; nur auf dem Inhalt hält er ihn an. (Waveshare
/// 28.12.: Der Browser ging nach einem Wisch erst beim zweiten Tipp zu.)
#[test]
fn tipp_neben_dem_rollenden_inhalt_gilt() {
    let _g = init();
    let kreuz = |titel: &str| {
        let ort = fenster(titel).unwrap();
        let k = kern::fenster::mit_welt(|w| {
            let f = w.slots.iter().flatten().filter_map(|s| s.fenster.as_ref()).find(|f| (f.x, f.y, f.w, f.h) == ort)?;
            let k = f.knoepfe.iter().find(|k| k.system && k.id == 1)?;
            Some((f.x + k.x + k.w / 2, f.y + k.y + k.h / 2))
        });
        k.expect("Kreuz")
    };
    let kopf = kern::fenster::mit_welt(|w| w.skin.hoehe);
    // Fenster mit Werkzeugleiste: Was hält ein Finger an?
    kern::starte_name("leiste").unwrap();
    bis(|| fenster("Leiste").is_some(), "Fenster");
    std::thread::sleep(Duration::from_millis(200));
    let (fx, fy, _, _) = fenster("Leiste").unwrap();
    let orte = [(fx + 65, fy + kopf + 90), (fx + 65, fy + kopf + 14), kreuz("Leiste")];
    assert_eq!(orte.map(|(x, y)| sys::eingabe::im_aktiven(x, y)), [true, false, false], "Inhalt, Werkzeugleiste, Kreuz");
    for p in kern::liste() {
        kern::zwangsbeenden(p.pid, 2000);
    }
    // Ganzer Ablauf: wischen, und beim Ausrollen auf das Kreuz tippen
    let mut g = Gesten::default();
    g.mit_schwung = true;
    let mut t = 1000u64;
    LISTE.store(true, Ordering::SeqCst);
    kern::starte_name("ziel").unwrap();
    bis(|| fenster("Gesten").is_some(), "Fenster");
    std::thread::sleep(Duration::from_millis(200));
    for i in 0..8 {
        t += 16;
        g.schritt(t, AUF(300, 230 - i * 10));
    }
    t += 10;
    g.schritt(t, LOS);
    std::thread::sleep(Duration::from_millis(120));
    SCROLL.store(0, Ordering::SeqCst);
    KNOPF.store(0, Ordering::SeqCst);
    for _ in 0..8 {
        t += 16;
        g.schritt(t, LOS);
    }
    std::thread::sleep(Duration::from_millis(60));
    let (rollt, k) = (SCROLL.load(Ordering::SeqCst), kreuz("Gesten"));
    folge(&mut g, &mut t, &[(16, AUF(k.0, k.1)), (80, LOS), (100, LOS)]);
    LISTE.store(false, Ordering::SeqCst);
    assert_ne!(rollt, 0, "rollt aus");
    bis(|| KNOPF.load(Ordering::SeqCst) >> 8 == 1, "Kreuz gedrückt");
}

/// Z81: Ein Knopf leuchtet, solange der Finger liegt; beim Loslassen klingt er
/// gleich sichtbar aus (das ist die Antwort, bis die neue Seite steht). Beim
/// Wischen nicht.
#[test]
fn knopf_leuchtet_beim_druecken() {
    let _g = init();
    let mut g = Gesten::default();
    let mut t = 1000u64;
    kern::starte_name("ziel").unwrap();
    bis(|| fenster("Gesten").is_some(), "Fenster");
    std::thread::sleep(Duration::from_millis(300));
    let (fx, fy, _, _) = fenster("Gesten").unwrap();
    let knopf = (fx + 5 + 60, fy + 48 + 30);
    let punkt = |(x, y): (i32, i32)| {
        let (w, _, px) = sys::foto();
        px[y as usize * w + x as usize]
    };
    let probe = (knopf.0 + 20, knopf.1);
    let ruhig = punkt(probe);
    let daneben = punkt((knopf.0 + 90, knopf.1));
    t += 16;
    g.schritt(t, AUF(knopf.0, knopf.1));
    let gedrueckt = punkt(probe);
    assert_ne!(gedrueckt, ruhig, "leuchtet beim Aufsetzen");
    assert_eq!(punkt((knopf.0 + 90, knopf.1)), daneben, "nur der Knopf");
    // wischen: aus
    t += 30;
    g.schritt(t, AUF(knopf.0, knopf.1 + 30));
    std::thread::sleep(Duration::from_millis(130));
    assert_eq!(punkt(probe), ruhig, "beim Wischen aus");
    t += 16;
    g.schritt(t, LOS);
    // Tipp: klingt gleich ab und geht von selbst aus
    t += 300;
    g.schritt(t, AUF(knopf.0, knopf.1));
    t += 40;
    g.schritt(t, LOS);
    let danach = punkt(probe);
    assert!(danach != gedrueckt && danach != ruhig, "das Loslassen ist gleich zu sehen, der Knopf leuchtet noch nach");
    std::thread::sleep(Duration::from_millis(250));
    assert_eq!(punkt(probe), ruhig, "danach aus");
}
