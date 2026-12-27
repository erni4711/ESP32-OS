//! Z119: Zerstückelter System-Heap. Dauerlauf 23.12. am Guition: Nach acht
//! Minuten waren 2,6 MB frei, der grösste Block aber nur 488 KB – ab da
//! startete kein Programm mehr („System-Heap unter 512 KB“), obwohl im Pool
//! der Programme 14 MB leer standen. Jetzt weichen grosse Blöcke des Systems
//! dorthin aus und kommen beim Schliessen zurück.
use kern::grafik::{TEST_SYSTEM_FREI, TEST_SYSTEM_GESAMT};
use kern::{KernAlloc, ProgrammEintrag, bereichspool as pool, sys};
use std::alloc::{GlobalAlloc, Layout};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

const MB: usize = 1024 * 1024;
static WEITER: AtomicBool = AtomicBool::new(false);
static OFFEN: AtomicUsize = AtomicUsize::new(0);

fn programm() {
    sys::fenster(639, 307, 0x34_FFFFFF, 0, Some("Probe"));
    OFFEN.fetch_add(1, Relaxed);
    while !WEITER.load(Relaxed) {
        sys::warte_ereignis_max(1);
    }
}

static PROGRAMME: &[ProgrammEintrag] = &[ProgrammEintrag { name: "probe", heap_kb: 128, bild_kb: 0, stapel_kb: 48, start: programm }];

fn im_system() -> usize {
    pool::stand().map_or(0, |s| s.2)
}

fn bis(f: impl Fn() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(5), "Zeitüberschreitung: {was}");
        std::thread::sleep(Duration::from_millis(5));
        kern::aufraeumen();
    }
}

#[test]
fn grosse_bloecke_weichen_aus() {
    kern::init(&kern::PC, PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    // die Werte aus dem Dauerlauf
    TEST_SYSTEM_FREI.store(488 * 1024, Relaxed);
    TEST_SYSTEM_GESAMT.store(2623 * 1024, Relaxed);
    assert!(kern::starte_name("probe").is_err(), "ohne Pool: kein Start");

    let speicher = Vec::leak(vec![0u8; 8 * MB]);
    pool::anlegen(speicher.as_ptr() as usize, speicher.len());
    let leer = pool::stand().unwrap();
    assert_eq!(leer.2, 0);

    // drei Fenster offen, ihre Bilder liegen im Pool
    let pids: Vec<u32> = (0..3).map(|_| kern::starte_name("probe").expect("Start")).collect();
    bis(|| OFFEN.load(Relaxed) == 3, "drei Fenster");
    assert!(im_system() >= 3 * 640 * 308 * 2, "Fensterbilder im Pool: {}", im_system());
    assert!(kern::neue_abstuerze().is_empty());
    WEITER.store(true, Relaxed);
    bis(|| pids.iter().all(|&p| kern::ende_von(p).is_some()) && im_system() == 0, "alles zurück");
    assert_eq!(pool::stand().unwrap(), leer, "wieder ein einziges freies Stück");

    // gesunder Heap: nichts weicht aus; kleine Blöcke erst, wenn der ganze
    // Heap knapp ist, Krümel nie
    let l = |n: usize| Layout::from_size_align(n, 8).unwrap();
    let probe = |n: usize| {
        // SAFETY: belegt, beschrieben und mit demselben Layout freigegeben.
        unsafe {
            let p = A.alloc_zeroed(l(n));
            assert!(!p.is_null() && *p == 0 && *p.add(n - 1) == 0);
            p.write_bytes(0xA5, n);
            let drin = im_system();
            A.dealloc(p, l(n));
            assert_eq!(im_system(), 0);
            drin
        }
    };
    assert_eq!([4096, 60 * 1024, 400 * 1024].map(probe), [0, 0, 400 * 1024], "zerstückelt");
    TEST_SYSTEM_GESAMT.store(400 * 1024, Relaxed);
    assert_eq!([4096, 60 * 1024, 400 * 1024].map(probe), [0, 60 * 1024, 400 * 1024], "knapp");
    TEST_SYSTEM_FREI.store(3 * MB, Relaxed);
    TEST_SYSTEM_GESAMT.store(4 * MB, Relaxed);
    assert_eq!([4096, 60 * 1024, 400 * 1024].map(probe), [0, 0, 0], "gesund");
    // grösser als der Pool: doch aus dem Heap
    TEST_SYSTEM_FREI.store(488 * 1024, Relaxed);
    assert_eq!(probe(9 * MB), 0);

    // doppelt freigegeben: abgelehnt, der Pool bleibt heil
    // SAFETY: Der Allokator prüft die Adresse, bevor er etwas anfasst.
    unsafe {
        let p = A.alloc(l(200 * 1024));
        A.dealloc(p, l(200 * 1024));
        A.dealloc(p, l(200 * 1024));
    }
    assert_eq!(pool::stand().unwrap(), leer);

    // viele Fäden zugleich
    std::thread::scope(|s| {
        for f in 0..8usize {
            s.spawn(move || {
                let mut da: Vec<Vec<u8>> = Vec::new();
                for i in 0..400usize {
                    let n = 130 * 1024 + (i * 7919 + f * 104_729) % (300 * 1024);
                    da.push(vec![(i + f) as u8; n]);
                    if da.len() > 3 {
                        let v = da.remove(i % 3);
                        assert!(v.iter().all(|&b| b == v[0]), "fremd beschrieben");
                    }
                }
            });
        }
    });
    assert_eq!(pool::stand().unwrap(), leer);

    // der eigene Heap des Systems fast leer: kein weiteres Programm, auch wenn
    // der Pool Platz hat
    TEST_SYSTEM_GESAMT.store(200 * 1024, Relaxed);
    assert!(kern::starte_name("probe").is_err(), "Reserve für kleine Belegungen");
}
