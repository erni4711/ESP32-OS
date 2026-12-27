//! Bewegung im Takt des Displays: Für jedes ausgegebene Bild zeichnet ein
//! Programm genau einmal, mit gleichmässig fortschreitender Zeit; ohne Ausgabe
//! geht es trotzdem weiter, und ein Ereignis unterbricht das Warten.
use kern::grafik::Puffer;
use kern::kacheln::{Kachelschirm, kachel};
use kern::{KernAlloc, ProgrammEintrag, fenster, sys};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::SeqCst};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// Zeiten der gezeichneten Bilder (µs).
static ZEITEN: Mutex<Vec<u64>> = Mutex::new(Vec::new());
static LAEUFT: AtomicBool = AtomicBool::new(false);
/// So viele davon sind fertig.
static FERTIG: AtomicU32 = AtomicU32::new(0);
/// So lange zeichnet das Programm (ms).
static ARBEIT: AtomicU32 = AtomicU32::new(0);
static TASTEN: AtomicU32 = AtomicU32::new(0);

fn prog() {
    loop {
        let ereignis = if LAEUFT.load(SeqCst) { sys::warte_bild() } else { sys::warte_ereignis_max(1) };
        match ereignis {
            1 => {
                sys::neuzeichnen(1);
                sys::fenster(40 << 16 | 299, 40 << 16 | 199, 0x33_DDEEFF, 0, Some("Takt"));
                sys::neuzeichnen(2);
            }
            2 => {
                let _ = sys::taste();
                TASTEN.fetch_add(1, SeqCst);
            }
            0 if LAEUFT.load(SeqCst) => {
                let t = sys::bild_zeit() / 1000;
                let n = {
                    let mut z = ZEITEN.lock().unwrap();
                    assert!(z.len() < z.capacity());
                    z.push(t);
                    z.len()
                };
                std::thread::sleep(Duration::from_millis(ARBEIT.load(SeqCst).into()));
                sys::malen(|z| z.rechteck(20 + (n % 200) as i32, 60, 30, 30, 0x3366CC));
                FERTIG.fetch_add(1, SeqCst);
            }
            _ => {}
        }
    }
}

static P: &[ProgrammEintrag] = &[ProgrammEintrag { name: "takt", heap_kb: 256, bild_kb: 0, stapel_kb: 128, start: prog }];

/// Vor anderem rechnen, was der PC nebenher baut: Sonst kommt ein Faden unter
/// Last nur alle 100 ms dran, und von einem Takt ist nichts mehr zu sehen.
fn vorrang() {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentProcess() -> *mut core::ffi::c_void;
            fn SetPriorityClass(prozess: *mut core::ffi::c_void, klasse: u32) -> i32;
        }
        // SAFETY: Beides sind einfache Aufrufe für den eigenen Prozess;
        // 0x80 = HIGH_PRIORITY_CLASS.
        assert!(unsafe { SetPriorityClass(GetCurrentProcess(), 0x80) } != 0);
    }
}

/// Wartet auf das Programm; auf einem ausgelasteten PC dauert das auch länger.
fn bis(was: &str, f: impl Fn() -> bool) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(10), "Zeitüberschreitung: {was}");
        std::thread::sleep(Duration::from_micros(200));
    }
}

fn gezeichnet() -> usize {
    ZEITEN.lock().unwrap().len()
}

fn us() -> u64 {
    kern::zeit::nanos() / 1000
}

/// Die Anzeige: ein Bild im Takt von 66 Hz.
struct Schirm {
    kacheln: Kachelschirm<1>,
    bild: Puffer,
}

impl Schirm {
    fn aktualisieren(&mut self) -> bool {
        let bild = &mut self.bild;
        self.kacheln.aktualisieren(0, &mut |a| (0..a.anzahl()).for_each(|i| a.zeichnen(i, bild)))
    }

    /// Das nächste Bild mit etwas Neuem; liefert, von wann bis wann es
    /// entstand (µs).
    fn naechstes(&mut self) -> (u64, u64) {
        let t = Instant::now();
        loop {
            let ab = us();
            if self.aktualisieren() {
                return (ab, us());
            }
            assert!(t.elapsed() < Duration::from_secs(10), "das Programm zeichnet nichts Neues");
            std::thread::sleep(Duration::from_micros(200));
        }
    }
}

#[test]
fn ein_bild_je_bildwechsel() {
    vorrang();
    kern::init(&kern::PC, P);
    fenster::bildschirm(640, 360);
    *ZEITEN.lock().unwrap() = Vec::with_capacity(4096);
    let (kw, kh) = kachel();
    let mut s = Schirm { kacheln: Kachelschirm::default(), bild: Puffer::fuer_display(kw as usize, kh as usize, 0) };
    kern::starte_name("takt").unwrap();
    bis("Fenster", || sys::fenster_liste().iter().any(|f| f.titel == "Takt"));
    s.naechstes();

    // Nach jedem Bild zeichnet das Programm genau einmal, mit der Zeit dieses
    // Bilds – auch wenn es dafür einmal länger braucht. Gegen die Uhr geprüft
    // wird nichts: Der PC baut nebenher oft noch anderes. Nur wo 100 ms lang
    // kein Bild kam (da macht das Programm von selbst weiter), zählt es nicht.
    LAEUFT.store(true, SeqCst);
    let mut vorigen = s.naechstes().0;
    let mut geprueft = 0;
    let t0 = Instant::now();
    while geprueft < 200 {
        assert!(t0.elapsed() < Duration::from_secs(60), "erst {geprueft} Bilder rechtzeitig");
        ARBEIT.store([0, 6][geprueft / 100], SeqCst);
        let vorher = gezeichnet();
        let (ab, um) = s.naechstes();
        // (davor kann es noch am vorigen Bild gewesen sein)
        bis("gezeichnet", || {
            let z = ZEITEN.lock().unwrap();
            z.iter().skip(vorher).any(|t| *t >= ab) && FERTIG.load(SeqCst) as usize == z.len()
        });
        std::thread::sleep(Duration::from_micros((ab + 15_140).saturating_sub(us())));
        let dazu: Vec<u64> = ZEITEN.lock().unwrap()[vorher..].iter().copied().filter(|t| *t >= ab).collect();
        if us() - vorigen < 90_000 {
            assert!(dazu.len() == 1 && (ab..=um).contains(&dazu[0]), "Bild {geprueft} von {ab} bis {um}: gezeichnet für {dazu:?}");
            geprueft += 1;
        }
        vorigen = ab;
    }
    ARBEIT.store(0, SeqCst);

    // Niemand gibt etwas aus: weiter nach der Uhr, nie schneller als 16 ms
    std::thread::sleep(Duration::from_millis(1100));
    let ab = gezeichnet();
    bis("ohne Ausgabe", || gezeichnet() > ab + 20);
    let zeiten = ZEITEN.lock().unwrap()[ab..].to_vec();
    let schritte: Vec<u64> = zeiten.windows(2).map(|w| w[1] - w[0]).collect();
    assert!(schritte.iter().all(|s| *s >= 14_000), "ohne Ausgabe: {schritte:?}");

    // eine Taste kommt an, ohne dass es ein Bild gibt
    for i in 1..=10 {
        sys::eingabe::taste(0x1E61);
        bis("Taste", || TASTEN.load(SeqCst) == i);
    }
}
