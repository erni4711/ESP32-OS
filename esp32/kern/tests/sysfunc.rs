//! K2-Nachweis: Systemfunktionen je Gruppe mit Testprogrammen.
//! Bildvergleich: `tests/erwartet/<name>.png` (zum Ansehen) + `.fnv`
//! (Prüfsumme der Pixel). Neu erzeugen mit `ERWARTET_NEU=1`.

use kern::{Ende, KernAlloc, ProgrammEintrag, sys};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

static SERIELL: Mutex<()> = Mutex::new(());
static BEREIT: AtomicBool = AtomicBool::new(false);
static KNOPF: AtomicU32 = AtomicU32::new(0);
static TASTE: AtomicU32 = AtomicU32::new(0);
static MAUS_EV: AtomicU32 = AtomicU32::new(0);
static WERT: AtomicU32 = AtomicU32::new(0);
static WERT2: AtomicU32 = AtomicU32::new(0);
static ZAHL: AtomicUsize = AtomicUsize::new(0);
static LATCH: AtomicU32 = AtomicU32::new(0);
/// Ergebnis von „reserve“: (Blöcke << 8) | letztes Byte der Rust-Belegung.
static RESERVE: AtomicU32 = AtomicU32::new(0);
/// Lage des letzten Drückens, wie „maus_spaet“ sie liest (x << 16 | y).
static DRUCK: AtomicU32 = AtomicU32::new(0);
static OBEN_BEREIT: AtomicBool = AtomicBool::new(false);

const BLAU: u32 = 0x3060A0;

// ------------------------------------------------------------ Programme

fn zeichnen_inhalt() {
    sys::neuzeichnen(1);
    // Fenster 20,10 400×300, Stil 3 mit Titel, Koordinaten relativ zum Arbeitsbereich
    sys::fenster(20 << 16 | 399, 10 << 16 | 299, 0x33_FFFFFF, 0, Some("Zeichnen – Grüezi"));
    sys::rechteck(10 << 16 | 60, 10 << 16 | 40, 0xFF0000);
    sys::rechteck(80 << 16 | 60, 10 << 16 | 40, 0x8000_80FF);
    sys::linie(10 << 16 | 200, 60 << 16 | 120, 0x000000);
    sys::linie(10 << 16 | 200, 120 << 16 | 60, 0x00A000);
    for i in 0..50 {
        sys::pixel(220 + i, 60 + i / 2, 0x0000FF);
    }
    // Bild 7: 16×8 Verlauf BGR
    let mut bgr = Vec::new();
    for y in 0..8u8 {
        for x in 0..16u8 {
            bgr.extend_from_slice(&[x * 16, y * 32, 200]);
        }
    }
    sys::bild(&bgr, 16 << 16 | 8, 290 << 16 | 10);
    // 65: 1 bpp Schachbrett mit Palette
    sys::palettenbild(&[0xAA, 0x55, 0xAA, 0x55, 0xAA, 0x55, 0xAA, 0x55], 8 << 16 | 8, 320 << 16 | 10, 1, &[0xFFFFFF, 0x000000], 0);
    // 73: 4×4 rot/grün 32 bpp
    let mut bgrx = Vec::new();
    for i in 0..16 {
        bgrx.extend_from_slice(if i % 2 == 0 { &[0, 0, 255, 255] } else { &[0, 255, 0, 255] });
    }
    sys::blit(0, [340, 10, 4, 4, 0, 0, 4, 4], &bgrx, 16);
    // Text: alle vier Schriften, Faktor 2, Hintergrund
    sys::text(10 << 16 | 130, 0x80_000000, b"6x9 cp866: KolibriOS\0", 0, 0);
    sys::text(10 << 16 | 142, 0x90_000080, b"8x16 cp866\0", 0, 0);
    let u16: Vec<u8> = "UTF-16: äöü".encode_utf16().flat_map(u16::to_le_bytes).chain([0, 0]).collect();
    sys::text(10 << 16 | 160, 0xA0_800000, &u16, 0, 0);
    sys::text(10 << 16 | 178, 0xB0_006000, "UTF-8: Grüezi ÄÖÜ ß €\0".as_bytes(), 0, 0);
    sys::text(10 << 16 | 198, 0xF1_FFFFFF, "Faktor 2\0".as_bytes(), 0, BLAU);
    sys::zahl(6 << 16 | 0x8000_0000, 4711, 250 << 16 | 130, 0x10_000000, 0);
    sys::zahl(4 << 16 | 1 << 8, 0xBEEF, 250 << 16 | 150, 0x10_C00000, 0);
    sys::knopf(250 << 16 | 99, 190 << 16 | 29, 10, 0x40A040);
    sys::text(262 << 16 | 197, 0xB0_FFFFFF, "Knopf\0".as_bytes(), 0, 0);
    sys::neuzeichnen(2);
}

fn prog_zeichnen() {
    loop {
        match sys::warte_ereignis() {
            1 => {
                zeichnen_inhalt();
                BEREIT.store(true, Ordering::SeqCst);
            }
            3 => {
                let id = sys::knopf_id() >> 8;
                KNOPF.store(id, Ordering::SeqCst);
                if id == 1 {
                    sys::ende();
                }
            }
            2 => TASTE.store(sys::taste(), Ordering::SeqCst),
            _ => {}
        }
    }
}

fn prog_maus() {
    sys::maske(0x27); // Redraw, Taste, Knopf, Maus
    loop {
        match sys::warte_ereignis() {
            1 => {
                sys::fenster(100 << 16 | 199, 100 << 16 | 149, 0x34_E0E0E0, 0, Some("Maus"));
                sys::knopf(20 << 16 | 59, 20 << 16 | 29, 7, 0x8080C0);
                BEREIT.store(true, Ordering::SeqCst);
            }
            3 => KNOPF.store(sys::knopf_id() >> 8, Ordering::SeqCst),
            6 => {
                MAUS_EV.fetch_add(1, Ordering::SeqCst);
                WERT.store(sys::maus(1), Ordering::SeqCst);
                WERT2.store(sys::maus(2), Ordering::SeqCst);
            }
            _ => {}
        }
    }
}

/// Liest die Maus erst 100 ms nach dem Ereignis (wie ein beschäftigtes
/// Programm, z. B. der Browser beim Layout) – über Funktion 37.3.
fn prog_maus_spaet() {
    sys::maske(0x27);
    loop {
        match sys::warte_ereignis() {
            1 => {
                sys::fenster(100 << 16 | 199, 100 << 16 | 149, 0x34_E0E0E0, 0, Some("Spät"));
                BEREIT.store(true, Ordering::SeqCst);
            }
            6 => {
                std::thread::sleep(Duration::from_millis(100));
                LATCH.fetch_or(sys::maus(3) & 0xFF_FF00, Ordering::SeqCst);
                if let Some((x, y)) = sys::druck_lage_holen() {
                    DRUCK.store((x as u32) << 16 | (y as u32 & 0xFFFF), Ordering::SeqCst);
                }
                MAUS_EV.fetch_add(1, Ordering::SeqCst);
            }
            _ => {}
        }
    }
}

/// Tipps ins Fenster „Karten“ (Lage und Bits von 37.3), und ob es noch
/// beschäftigt ist.
static TIPPS: std::sync::Mutex<Vec<(i32, i32, u32)>> = std::sync::Mutex::new(Vec::new());
static BESCHAEFTIGT: AtomicBool = AtomicBool::new(false);
/// Der nächste Tipp kommt, während es das Drücken (1) oder Loslassen (2) des
/// vorigen gerade liest.
static MITTEN: AtomicU32 = AtomicU32::new(0);

/// Dreht nach jedem Tipp eine Karte um, wie die Spiele.
fn prog_karten() {
    sys::maske(0x27);
    loop {
        match sys::warte_ereignis() {
            1 => {
                sys::fenster(100 << 16 | 199, 100 << 16 | 149, 0x34_E0E0E0, 0, Some("Karten"));
                BEREIT.store(true, Ordering::SeqCst);
            }
            6 => {
                let m = sys::maus(3);
                LATCH.fetch_or(m, Ordering::SeqCst);
                let teil = if m & 1 << 8 != 0 { 1 } else { m >> 15 & 2 };
                if teil != 0 && MITTEN.compare_exchange(teil, 0, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
                    sys::eingabe::maus(130, 140, 1);
                    sys::eingabe::maus(130, 140, 0);
                }
                // (mit der rechten Taste will es die Lage nicht wissen; sonst
                // fragt es immer danach, wie „Paare“)
                if m & 2 << 8 == 0
                    && let Some((x, y)) = sys::druck_lage_holen()
                {
                    kern::kern_abschnitt(|| TIPPS.lock().unwrap().push((x, y, m & 0x7_071F)));
                }
                while BESCHAEFTIGT.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
            _ => {}
        }
    }
}

/// System-Fenster der obersten Ebene (wie die Bildschirmtastatur)
fn prog_oben() {
    sys::fenster(110 << 16 | 59, 130 << 16 | 39, 0x01_000000, 0, None);
    sys::fensterebene(2, u32::MAX, 1);
    OBEN_BEREIT.store(true, Ordering::SeqCst);
    loop {
        sys::warte_ereignis_max(2);
    }
}

fn prog_grosses_fenster() {
    sys::fenster(1279, 799, 0x01_000000, 0, None);
    sys::pruefe_ereignis();
}

fn prog_zeit() {
    let t0 = sys::zeitzaehler();
    let n0 = sys::zeit_ns();
    let start = Instant::now();
    assert_eq!(sys::warte_ereignis_max(15), 0); // kein Fenster-Ereignis? Redraw kommt!
    let _ = start;
    let _ = (t0, n0);
}

/// B10: malloc (68.12) bis null, dann eine Rust-Belegung im selben Faden
fn prog_reserve() {
    let mut bloecke = 0u32;
    while !sys::speicher_holen(8 * 1024).is_null() {
        bloecke += 1;
    }
    let v = vec![7u8; 8 * 1024];
    RESERVE.store(bloecke << 8 | u32::from(v[8191]), Ordering::SeqCst);
}

fn prog_zeit2() {
    // Redraw-Ereignis zuerst abholen (neues Programm bekommt immer eins)
    assert_eq!(sys::pruefe_ereignis(), 1);
    sys::fenster(0, 0, 0x01_000000, 0, None);
    let t0 = sys::zeitzaehler();
    let n0 = sys::zeit_ns();
    let s = Instant::now();
    let e = sys::warte_ereignis_max(15);
    let d = s.elapsed();
    sys::warten(5);
    let t1 = sys::zeitzaehler();
    let n1 = sys::zeit_ns();
    let ok = e == 0 && d >= Duration::from_millis(140) && d < Duration::from_millis(400) && t1 >= t0 + 19 && n1 > n0;
    WERT.store(u32::from(ok), Ordering::SeqCst);
    let uhr = sys::uhrzeit();
    let datum = sys::datum();
    // BCD-Ziffern gültig
    let bcd_ok = |v: u32| (0..6).all(|i| (v >> (4 * i)) & 0xF <= 9);
    WERT2.store(u32::from(bcd_ok(uhr) && bcd_ok(datum) && uhr & 0xFF <= 0x23), Ordering::SeqCst);
}

fn prog_info() {
    sys::fenster(30 << 16 | 99, 40 << 16 | 79, 0x34_FFFFFF, 0, Some("Info"));
    let mut b = [0u8; 1024];
    let max = sys::faden_info(-1, &mut b);
    let name = String::from_utf8_lossy(&b[10..21]).to_string();
    let tid = u32::from_le_bytes(b[30..34].try_into().unwrap());
    let x = u32::from_le_bytes(b[34..38].try_into().unwrap());
    let w = u32::from_le_bytes(b[42..46].try_into().unwrap());
    let ok = name == "info       " && tid == kern::eigene_tid().unwrap() && x == 30 && w == 99 && max >= 2;
    WERT.store(u32::from(ok), Ordering::SeqCst);
    // Speicher 68
    let p = sys::speicher_holen(1000);
    let ok2 = !p.is_null() && unsafe {
        p.write_bytes(0x5A, 1000);
        let q = sys::speicher_neu(p, 1000, 5000);
        let gut = !q.is_null() && *q.add(999) == 0x5A;
        gut && sys::speicher_frei(q)
    };
    // Aus C (68.13) meldet eine zweite Freigabe „abgelehnt“ (2) und nicht
    // „fremder Block“ (0): Den gäbe die C-Bibliothek dem System zurück.
    #[cfg(target_pointer_width = "32")]
    let ok2 = ok2 && {
        let frei = |p: *mut u8| {
            let mut r = kern::abi::Regs { eax: 68, ebx: 13, ecx: p as usize as u32, ..Default::default() };
            // SAFETY: gültige Register; der Kern prüft den Block.
            unsafe { kern::abi::kos_syscall(&mut r) };
            r.eax
        };
        let q = sys::speicher_holen(1000);
        let mut fremd = 0u8;
        frei(q) == 1 && frei(q) == 2 && frei(&raw mut fremd) == 0
    };
    // Stil 48
    let mut f = [0u8; 40];
    sys::stil(3, 0, 40, &mut f);
    let arbeit = u32::from_le_bytes(f[20..24].try_into().unwrap());
    let (h, _) = sys::stil(4, 0, 0, &mut []);
    WERT2.store(u32::from(ok2 && arbeit == 0xE6E6E6 && h == 22), Ordering::SeqCst);
    // zweiter Faden mit eigenem Fenster
    let tid2 = sys::faden(64, Box::new(|| {
        sys::fenster(200 << 16 | 99, 40 << 16 | 79, 0x34_FFFFFF, 0, Some("Faden 2"));
        ZAHL.store(sys::system(7, 0) as usize, Ordering::SeqCst);
        loop {
            sys::warte_ereignis_max(2);
        }
    }));
    assert!(tid2 > 0);
    loop {
        sys::warte_ereignis_max(2);
    }
}

static PROGRAMME: &[ProgrammEintrag] = &[
    ProgrammEintrag { name: "zeichnen", heap_kb: 512, bild_kb: 0, stapel_kb: 128, start: prog_zeichnen },
    ProgrammEintrag { name: "maus", heap_kb: 256, bild_kb: 0, stapel_kb: 128, start: prog_maus },
    ProgrammEintrag { name: "maus_spaet", heap_kb: 256, bild_kb: 0, stapel_kb: 128, start: prog_maus_spaet },
    ProgrammEintrag { name: "karten", heap_kb: 256, bild_kb: 0, stapel_kb: 128, start: prog_karten },
    ProgrammEintrag { name: "oben", heap_kb: 64, bild_kb: 0, stapel_kb: 64, start: prog_oben },
    ProgrammEintrag { name: "grosses_fenster", heap_kb: 64, bild_kb: 0, stapel_kb: 64, start: prog_grosses_fenster },
    ProgrammEintrag { name: "zeit", heap_kb: 64, bild_kb: 0, stapel_kb: 64, start: prog_zeit },
    ProgrammEintrag { name: "zeit2", heap_kb: 64, bild_kb: 0, stapel_kb: 64, start: prog_zeit2 },
    ProgrammEintrag { name: "info", heap_kb: 256, bild_kb: 0, stapel_kb: 128, start: prog_info },
    ProgrammEintrag { name: "zeiger", heap_kb: 256, bild_kb: 0, stapel_kb: 128, start: prog_zeiger },
    ProgrammEintrag { name: "reserve", heap_kb: 256, bild_kb: 0, stapel_kb: 64, start: prog_reserve },
];

// ------------------------------------------------------------ Hilfen

fn init() -> std::sync::MutexGuard<'static, ()> {
    let g = SERIELL.lock().unwrap_or_else(|e| e.into_inner());
    kern::thema::STIL.store(kern::thema::OLDSCHOOL, std::sync::atomic::Ordering::Relaxed);
    kern::init(&kern::PC, PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    BEREIT.store(false, Ordering::SeqCst);
    KNOPF.store(0, Ordering::SeqCst);
    TASTE.store(0, Ordering::SeqCst);
    MAUS_EV.store(0, Ordering::SeqCst);
    WERT.store(0, Ordering::SeqCst);
    WERT2.store(0, Ordering::SeqCst);
    LATCH.store(0, Ordering::SeqCst);
    DRUCK.store(0, Ordering::SeqCst);
    OBEN_BEREIT.store(false, Ordering::SeqCst);
    g
}

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(5), "Zeitüberschreitung: {was}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn ende(pid: u32) -> Ende {
    let t = Instant::now();
    loop {
        kern::aufraeumen();
        if let Some(e) = kern::ende_von(pid) {
            return e;
        }
        assert!(t.elapsed() < Duration::from_secs(5), "Programm {pid} endet nicht");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn beenden(pid: u32) {
    kern::beende(pid);
    ende(pid);
}

fn fnv(px: &[u32]) -> u64 {
    px.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &p| (h ^ u64::from(p)).wrapping_mul(0x100_0000_01b3))
}

fn bildvergleich(name: &str) {
    let (w, h, px) = sys::foto();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    let png = dir.join(format!("{name}.png"));
    let sum = dir.join(format!("{name}.fnv"));
    let ist = format!("{:016x}", fnv(&px));
    if std::env::var_os("ERWARTET_NEU").is_some() {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&png, spatz::image::encode_png(w, h, &px)).unwrap();
        std::fs::write(&sum, &ist).unwrap();
        return;
    }
    let soll = std::fs::read_to_string(&sum).unwrap_or_else(|_| panic!("{sum:?} fehlt – ERWARTET_NEU=1"));
    if soll.trim() != ist {
        let neu = dir.join(format!("{name}.ist.png"));
        std::fs::write(&neu, spatz::image::encode_png(w, h, &px)).unwrap();
        panic!("Bild {name} weicht ab, siehe {neu:?}");
    }
}

// ------------------------------------------------------------ Tests

#[test]
fn grosses_fenster_bei_zerstueckeltem_system_heap() {
    let _g = init();
    kern::fenster::bildschirm(1280, 800);
    let bytes = 1280 * 800 * 2;
    let versuch = |block, gesamt| {
        kern::grafik::TEST_SYSTEM_FREI.store(block, Ordering::SeqCst);
        kern::grafik::TEST_SYSTEM_GESAMT.store(gesamt, Ordering::SeqCst);
        let pid = kern::starte_name("grosses_fenster").unwrap();
        let ergebnis = ende(pid);
        kern::grafik::TEST_SYSTEM_FREI.store(usize::MAX, Ordering::SeqCst);
        kern::grafik::TEST_SYSTEM_GESAMT.store(usize::MAX, Ordering::SeqCst);
        ergebnis
    };
    assert_eq!(versuch(2016 * 1024, 5506 * 1024), Ende::Normal);
    assert_eq!(versuch(bytes - 1, 5506 * 1024), Ende::SpeicherVoll);
    assert_eq!(
        versuch(bytes, bytes + kern::grafik::RESERVE + kern::grafik::VORBEHALT_DIENSTE - 1),
        Ende::SpeicherVoll
    );
    assert_eq!(
        versuch(bytes, bytes + kern::grafik::RESERVE + kern::grafik::VORBEHALT_DIENSTE),
        Ende::Normal
    );
}

#[test]
fn zeichnen_text_bilder_erwartungsbild() {
    let _g = init();
    let pid = kern::starte_name("zeichnen").unwrap();
    bis(|| BEREIT.load(Ordering::SeqCst), "Fenster gezeichnet");
    std::thread::sleep(Duration::from_millis(20));
    bildvergleich("k2_zeichnen");
    // Pixelproben: rotes Rechteck im Arbeitsbereich (Fenster 20,10; Arbeitsbereich +5,+22)
    let (w, _, px) = sys::foto();
    assert_eq!(px[(10 + 22 + 20) * w + 20 + 5 + 30], 0xFF0000);
    // Knopf 10 antippen (Arbeitsbereich-relativ 250,190 → Bildschirm 275,222)
    sys::eingabe::maus(300, 230, 1);
    sys::eingabe::maus(300, 230, 0);
    bis(|| KNOPF.load(Ordering::SeqCst) == 10, "Knopf 10");
    // Taste
    sys::eingabe::taste(u32::from(b'a') << 8);
    bis(|| TASTE.load(Ordering::SeqCst) == u32::from(b'a') << 8, "Taste a");
    // Schliessen-Knopf (Fenster rechts oben: x = 20+400-20+8, y = 10+3+8)
    sys::eingabe::maus(20 + 400 - 12, 10 + 11, 1);
    sys::eingabe::maus(20 + 400 - 12, 10 + 11, 0);
    assert_eq!(ende(pid), Ende::Normal);
    let (_, _, px) = sys::foto();
    assert!(px.iter().all(|&p| p == kern::grafik::von565(kern::grafik::zu565(0x3A6EA5))), "Fenster nicht weg");
}

/// 37.3 je Fenster: ein kurzes Tippen (Drücken und Loslassen, bevor das
/// Programm liest) kommt als „gedrückt + losgelassen“ an; Tippen auf ein
/// System-Fenster darüber (Bildschirmtastatur) kommt nicht an.
#[test]
fn maus_ereignisse_je_fenster() {
    let _g = init();
    let pid = kern::starte_name("maus_spaet").unwrap();
    bis(|| BEREIT.load(Ordering::SeqCst), "Fenster");
    // kurzes Tippen im Fenster (ausserhalb des späteren System-Fensters)
    sys::eingabe::maus(250, 220, 1);
    sys::eingabe::maus(250, 220, 0);
    bis(|| LATCH.load(Ordering::SeqCst) & (1 << 8 | 1 << 16) == 1 << 8 | 1 << 16, "Tippen trotz spätem Lesen");
    std::thread::sleep(Duration::from_millis(250));
    let oben = kern::starte_name("oben").unwrap();
    bis(|| OBEN_BEREIT.load(Ordering::SeqCst), "System-Fenster");
    std::thread::sleep(Duration::from_millis(50));
    LATCH.store(0, Ordering::SeqCst);
    // Tippen auf das System-Fenster: das Fenster darunter merkt nichts
    sys::eingabe::maus(130, 150, 1);
    sys::eingabe::maus(130, 150, 0);
    std::thread::sleep(Duration::from_millis(300));
    // Zeiger ohne Drücken ins eigene Fenster: das Programm liest 37.3 – ein
    // gemeinsamer (globaler) Speicher hätte hier noch das Tippen von oben
    let n = MAUS_EV.load(Ordering::SeqCst);
    sys::eingabe::maus(260, 225, 0);
    bis(|| MAUS_EV.load(Ordering::SeqCst) > n, "Bewegung kommt an");
    assert_eq!(LATCH.load(Ordering::SeqCst), 0, "Tippen aufs System-Fenster darf nicht ankommen");
    // danach wieder im eigenen Fenster: kommt an (Programm lebt noch)
    sys::eingabe::maus(250, 220, 1);
    sys::eingabe::maus(250, 220, 0);
    bis(|| LATCH.load(Ordering::SeqCst) & (1 << 8 | 1 << 16) == 1 << 8 | 1 << 16, "Tippen danach");
    beenden(oben);
    beenden(pid);
}

/// B8: Drücken, Ziehen, Loslassen, bevor das Programm liest – die Lage des
/// Drückens (relativ zum Arbeitsbereich) bleibt abholbar, die jetzige Lage
/// ist schon woanders.
#[test]
fn druck_lage_beim_ziehen() {
    let _g = init();
    let pid = kern::starte_name("maus_spaet").unwrap();
    bis(|| BEREIT.load(Ordering::SeqCst), "Fenster");
    sys::eingabe::maus(150, 160, 1);
    sys::eingabe::maus(170, 165, 1);
    sys::eingabe::maus(190, 170, 1);
    sys::eingabe::maus(190, 170, 0);
    // Arbeitsbereich ab (100+5, 100+22)
    bis(|| DRUCK.load(Ordering::SeqCst) == (45 << 16 | 38), "Lage des Drückens");
    beenden(pid);
}

/// Wer schneller tippt, als das Programm zeichnet: Jeder Tipp kommt an, der
/// Reihe nach und an seiner Stelle. (Vorher galt nur der letzte: Bei „Paare“
/// blieb die erste von zwei schnell angetippten Karten liegen.)
#[test]
fn schnelle_tipps_gelten_alle() {
    let _g = init();
    let pid = kern::starte_name("karten").unwrap();
    bis(|| BEREIT.load(Ordering::SeqCst), "Fenster");
    let tipps = || TIPPS.lock().unwrap().clone();
    let tippen = |x: i32, y: i32| {
        sys::eingabe::maus(x, y, 1);
        sys::eingabe::maus(x, y, 0);
    };
    // Arbeitsbereich ab (100+5, 100+22); gedrückt und schon wieder los
    const TIPP: u32 = 1 << 8 | 1 << 16;
    BESCHAEFTIGT.store(true, Ordering::SeqCst);
    tippen(150, 160);
    bis(|| tipps().len() == 1, "erster Tipp");
    // Das Programm zeichnet noch
    tippen(160, 170);
    tippen(170, 180);
    sys::eingabe::maus(180, 190, 1);
    BESCHAEFTIGT.store(false, Ordering::SeqCst);
    bis(|| tipps().len() == 4, "alle vier Tipps");
    // (den ersten las es vielleicht schon vor dem Loslassen)
    assert_eq!((tipps()[0].0, tipps()[0].1), (45, 38));
    assert_eq!(tipps()[1..3], [(55, 48, TIPP | 1), (65, 58, TIPP | 1)], "Lage und Tasten");
    assert_eq!(tipps()[3], (75, 68, 1 << 8 | 1), "Der Finger liegt noch");
    sys::eingabe::maus(180, 190, 0);
    // Was es gelesen, aber nicht abgeholt hat, kommt später nicht nach
    sys::eingabe::maus(150, 200, 2);
    sys::eingabe::maus(150, 200, 0);
    bis(|| LATCH.load(Ordering::SeqCst) & 1 << 17 != 0, "rechte Taste gelesen");
    tippen(200, 210);
    bis(|| tipps().len() == 5, "Tipp danach");
    assert_eq!((tipps()[4].0, tipps()[4].1), (95, 88));
    // Einer kommt genau zwischen Lesen und Abholen
    MITTEN.store(1, Ordering::SeqCst);
    tippen(140, 150);
    bis(|| tipps().len() == 7, "Tipp beim Lesen");
    // und einer, während es nur das Loslassen liest
    sys::eingabe::maus(140, 150, 1);
    bis(|| tipps().len() == 8, "Finger liegt");
    MITTEN.store(2, Ordering::SeqCst);
    sys::eingabe::maus(140, 150, 0);
    bis(|| tipps().len() == 9, "Tipp beim Loslassen");
    assert_eq!(tipps()[5..].iter().map(|t| (t.0, t.1)).collect::<Vec<_>>(), [(35, 28), (25, 18), (35, 28), (25, 18)]);
    assert!(tipps().iter().all(|t| t.2 & 1 << 8 != 0), "Jede Lage kommt mit ihrem Drücken: {:?}", tipps());
    beenden(pid);
}

/// B10: Ist der Heap eines Programms für malloc (68.12) erschöpft, bleibt
/// eine Reserve für Rust-Code im selben Faden – das Programm endet normal
/// statt mit „Speicher voll“.
#[test]
fn heap_reserve_fuer_rust() {
    let _g = init();
    RESERVE.store(0, Ordering::SeqCst);
    let pid = kern::starte_name("reserve").unwrap();
    assert_eq!(ende(pid), Ende::Normal);
    let r = RESERVE.load(Ordering::SeqCst);
    let bloecke = r >> 8;
    assert_eq!(r & 0xFF, 7, "Rust-Belegung nach vollem malloc");
    // malloc hat den Heap wirklich bis zur Reserve gefüllt
    assert!(bloecke >= 16, "malloc lieferte nur {bloecke} Blöcke");
}

#[test]
fn maus_knopf_und_maske() {
    let _g = init();
    let pid = kern::starte_name("maus").unwrap();
    bis(|| BEREIT.load(Ordering::SeqCst), "Fenster");
    sys::eingabe::maus(150, 160, 0);
    bis(|| MAUS_EV.load(Ordering::SeqCst) > 0, "Mausereignis");
    // relativ zum Arbeitsbereich (100+5, 100+22) wie KolibriOS gui/mouse.inc
    bis(|| WERT.load(Ordering::SeqCst) == (45 << 16 | 38), "relative Mauskoordinaten");
    // Knopf 7 im Arbeitsbereich (Fenster 100,100 + 5,22 + 20,20)
    sys::eingabe::maus(140, 150, 1);
    bis(|| WERT2.load(Ordering::SeqCst) == 1, "Taste gehalten");
    sys::eingabe::maus(140, 150, 0);
    bis(|| KNOPF.load(Ordering::SeqCst) == 7, "Knopf 7");
    // Drücken auf Knopf, Loslassen daneben → kein Knopfereignis
    KNOPF.store(0, Ordering::SeqCst);
    sys::eingabe::maus(140, 150, 1);
    sys::eingabe::maus(250, 200, 0);
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(KNOPF.load(Ordering::SeqCst), 0);
    // Minimieren (0xFFFF) behandelt das System
    sys::eingabe::maus(100 + 200 - 38 + 8, 100 + 11, 1);
    sys::eingabe::maus(100 + 200 - 38 + 8, 100 + 11, 0);
    std::thread::sleep(Duration::from_millis(20));
    let (_, _, px) = sys::foto();
    assert!(px.iter().all(|&p| p == kern::grafik::von565(kern::grafik::zu565(0x3A6EA5))), "nicht minimiert");
    assert_eq!(KNOPF.load(Ordering::SeqCst), 0);
    beenden(pid);
}

#[test]
fn zeit_und_warten() {
    let _g = init();
    let pid = kern::starte_name("zeit2").unwrap();
    assert_eq!(ende(pid), Ende::Normal);
    assert_eq!(WERT.load(Ordering::SeqCst), 1, "Zeitzähler/Wartezeiten");
    assert_eq!(WERT2.load(Ordering::SeqCst), 1, "Uhrzeit/Datum BCD");
    let _ = prog_zeit;
}

#[test]
fn info_speicher_stil_faeden() {
    let _g = init();
    ZAHL.store(0, Ordering::SeqCst);
    let pid = kern::starte_name("info").unwrap();
    bis(|| ZAHL.load(Ordering::SeqCst) != 0, "zweiter Faden");
    assert_eq!(WERT.load(Ordering::SeqCst), 1, "Funktion 9");
    assert_eq!(WERT2.load(Ordering::SeqCst), 1, "Funktion 68/48");
    std::thread::sleep(Duration::from_millis(20));
    bildvergleich("k2_zwei_fenster");
    // 18.7: aktives Fenster ist das des zweiten Fadens; 18.3 aktiviert das erste
    let aktiv = ZAHL.load(Ordering::SeqCst) as u32;
    let erster = sys::system(21, pid);
    assert_ne!(aktiv, erster);
    sys::system(3, erster);
    assert_eq!(sys::system(7, 0), erster);
    // 18.2: Programm über Slot beenden – beide Fäden enden
    assert_eq!(sys::system(2, erster), 0);
    assert_eq!(ende(pid), Ende::Beendet);
    assert!(kern::liste().iter().all(|p| p.pid != pid));
}

static ZEIGER_OK: AtomicU32 = AtomicU32::new(0);

fn prog_zeiger() {
    sys::pruefe_ereignis();
    sys::fenster(300 << 16 | 199, 100 << 16 | 149, 0x34_FFFFFF, 0, Some("Zeiger"));
    // 37.4 (ARGB, Hotspot 0,0): grünes Quadrat; 37.5 setzen
    let gruen: Vec<u8> = (0..1024).flat_map(|_| 0xFF00_C000u32.to_le_bytes()).collect();
    let griff = sys::zeiger_laden(kern::zeiger::argb(&gruen, (0, 0)));
    let alt = sys::zeiger_setzen(griff);
    ZEIGER_OK.store(u32::from(griff > 0 && alt == 0), Ordering::SeqCst);
    loop {
        sys::warte_ereignis_max(5);
    }
}

#[test]
fn eigener_zeiger_37_4_37_5() {
    let _g = init();
    ZEIGER_OK.store(0, Ordering::SeqCst);
    let pid = kern::starte_name("zeiger").unwrap();
    bis(|| ZEIGER_OK.load(Ordering::SeqCst) == 1, "Zeiger geladen und gesetzt");
    sys::eingabe::touchpad_setzen(true);
    // über dem Fenster: grüner Zeiger; daneben: Pfeil (Spitze schwarz/weiss)
    sys::eingabe::maus(400, 200, 0);
    std::thread::sleep(Duration::from_millis(30));
    let (w, _, px) = sys::foto();
    assert_eq!(px[200 * w + 400 + 5], kern::grafik::von565(kern::grafik::zu565(0x00C000)), "eigener Zeiger über dem Fenster");
    sys::eingabe::maus(50, 50, 0);
    std::thread::sleep(Duration::from_millis(30));
    let (w, _, px) = sys::foto();
    assert_ne!(px[50 * w + 50 + 5], kern::grafik::von565(kern::grafik::zu565(0x00C000)), "Pfeil ausserhalb");
    sys::eingabe::touchpad_setzen(false);
    beenden(pid);
}
