use kern::{KernAlloc, sys};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[global_allocator]
static A: KernAlloc = KernAlloc;
static PATTERN_READY: AtomicBool = AtomicBool::new(false);

fn pattern() {
    sys::neuzeichnen(1);
    sys::fenster(1279, 799, 0x41_000000, 0, None);
    let mut random = 0x6a09_e667u32;
    let mut pixels = vec![0u8; 1280 * 64 * 2];
    for y in (0..800).step_by(64) {
        let rows = (800 - y).min(64);
        for pair in pixels[..1280 * rows * 2].chunks_exact_mut(2) {
            random ^= random << 13;
            random ^= random >> 17;
            random ^= random << 5;
            pair.copy_from_slice(&(random as u16).to_le_bytes());
        }
        sys::palettenbild(&pixels[..1280 * rows * 2], (1280 << 16) | rows as u32, y as u32, 16, &[], 0);
    }
    sys::neuzeichnen(2);
    PATTERN_READY.store(true, Ordering::SeqCst);
    loop {
        sys::warte_ereignis();
    }
}

static PATTERN: kern::ProgrammEintrag = kern::ProgrammEintrag { name: "shot-pattern", heap_kb: 512, bild_kb: 0, stapel_kb: 48, start: pattern };

fn capture(root: &std::path::Path, expected_count: usize) -> (std::path::PathBuf, usize) {
    let (w, h, expected) = sys::foto();
    assert_eq!((w, h), (1280, 800));
    let screenshot = kern::starte_name("@screenshot").unwrap();
    let start = Instant::now();
    loop {
        if sys::fenster_liste().iter().any(|f| f.titel == "Screenshot") {
            break;
        }
        assert!(kern::liste().iter().any(|p| p.pid == screenshot && !p.endet), "screenshot program exited without a result");
        assert!(start.elapsed() < Duration::from_secs(30), "screenshot timed out");
        std::thread::sleep(Duration::from_millis(20));
    }
    let folder = root.join("Screenshots");
    let mut paths: Vec<_> = std::fs::read_dir(&folder).expect("screenshot directory missing").map(|e| e.unwrap().path()).collect();
    assert_eq!(paths.len(), expected_count);
    paths.sort();
    let path = paths.pop().unwrap();
    let png = std::fs::read(&path).unwrap();
    let (_, images) = kolibri::dekoder::dekodieren(&png).expect("invalid screenshot PNG");
    assert_eq!((images[0].w as usize, images[0].h as usize), (w, h));
    assert!(images[0].px.iter().zip(&expected).all(|(&a, &b)| a & 0xFF_FFFF == b));
    for message in sys::fenster_liste().into_iter().filter(|f| f.titel == "Screenshot") {
        assert!(kern::beende(message.pid));
    }
    let start = Instant::now();
    while sys::fenster_liste().iter().any(|f| f.titel == "Screenshot") {
        assert!(start.elapsed() < Duration::from_secs(8), "screenshot message did not close");
        std::thread::sleep(Duration::from_millis(10));
    }
    (path, png.len())
}

#[test]
fn screenshot_fits_program_heap_at_native_resolution() {
    let unique = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let root = std::env::temp_dir().join(format!("esp32os-native-shot-{}-{unique}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(1280, 800);
    {
        let mut wrong_size = kern::grafik::Puffer::neu(1, 1, 0);
        assert!(!sys::foto_in(&mut wrong_size));
        let mut snapshot = kern::grafik::Puffer::neu(1280, 800, 0);
        assert!(sys::foto_in(&mut snapshot));
        assert!(sys::komponieren(&mut snapshot, false), "snapshot consumed pending display updates");
    }
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/rd/1", &root);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    let icon = kern::starte_name("@icon").unwrap();
    let start = Instant::now();
    loop {
        let ready = kern::kern_abschnitt(|| {
            kern::fenster::mit_welt(|welt| {
                let info = welt.fenster_liste().into_iter().find(|f| f.pid == icon)?;
                let f = welt.slots[info.slot].as_ref()?.fenster.as_ref()?;
                Some(!f.knoepfe.is_empty())
            })
        });
        if ready == Some(true) {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(8), "desktop did not start");
        std::thread::sleep(Duration::from_millis(10));
    }
    let (first, size) = capture(&root, 1);
    assert!(size < 300_000, "desktop screenshot was not compressed: {size} bytes");
    let (w, h, expected) = sys::foto();
    kern::grafik::TEST_SYSTEM_FREI.store(448 * 1024, Ordering::SeqCst);
    kern::grafik::TEST_SYSTEM_GESAMT.store(1536 * 1024, Ordering::SeqCst);
    let snapshot = std::thread::scope(|scope| {
        std::thread::Builder::new().stack_size(256 * 1024).spawn_scoped(scope, || {
            desktop::bildschirmfoto::netz_aufnahme()
        }).unwrap().join().unwrap()
    });
    kern::grafik::TEST_SYSTEM_FREI.store(usize::MAX, Ordering::SeqCst);
    kern::grafik::TEST_SYSTEM_GESAMT.store(usize::MAX, Ordering::SeqCst);
    let snapshot = snapshot.expect("compressible screenshot should fit the low-memory budget");
    let mut png = Vec::new();
    desktop::bildschirmfoto::netz_png_ausgeben(&snapshot, |bytes| {
        png.extend_from_slice(bytes);
        Ok(())
    }).unwrap();
    let (_, images) = kolibri::dekoder::dekodieren(&png).expect("invalid low-memory screenshot PNG");
    assert_eq!((images[0].w as usize, images[0].h as usize), (w, h));
    assert!(images[0].px.iter().zip(&expected).all(|(&a, &b)| a & 0xFF_FFFF == b));
    drop((snapshot, png, images, expected));
    kern::starte(&PATTERN).unwrap();
    let start = Instant::now();
    while !PATTERN_READY.load(Ordering::SeqCst) {
        assert!(start.elapsed() < Duration::from_secs(8), "pattern did not render");
        std::thread::sleep(Duration::from_millis(10));
    }
    let (w, h, expected) = sys::foto();
    kern::grafik::TEST_SYSTEM_FREI.store(768 * 1024, Ordering::SeqCst);
    kern::grafik::TEST_SYSTEM_GESAMT.store(1536 * 1024, Ordering::SeqCst);
    let complex = desktop::bildschirmfoto::netz_aufnahme();
    kern::grafik::TEST_SYSTEM_FREI.store(usize::MAX, Ordering::SeqCst);
    kern::grafik::TEST_SYSTEM_GESAMT.store(usize::MAX, Ordering::SeqCst);
    assert!(matches!(complex, Err(ref error) if error.contains("complex")),
        "complex images must report bounded-capture exhaustion");
    kern::grafik::TEST_SYSTEM_FREI.store(448 * 1024, Ordering::SeqCst);
    kern::grafik::TEST_SYSTEM_GESAMT.store(1024 * 1024, Ordering::SeqCst);
    assert!(desktop::bildschirmfoto::netz_aufnahme().is_err(), "capture must preserve the system memory reserve");
    kern::grafik::TEST_SYSTEM_GESAMT.store(4 * 1024 * 1024, Ordering::SeqCst);
    let snapshot = desktop::bildschirmfoto::netz_aufnahme();
    kern::grafik::TEST_SYSTEM_FREI.store(usize::MAX, Ordering::SeqCst);
    kern::grafik::TEST_SYSTEM_GESAMT.store(usize::MAX, Ordering::SeqCst);
    let snapshot = snapshot.expect("network screenshot capture failed with fragmented memory");
    let png = std::thread::scope(|scope| {
        std::thread::Builder::new().stack_size(256 * 1024).spawn_scoped(scope, || {
            let mut png = Vec::new();
            desktop::bildschirmfoto::netz_png_ausgeben(&snapshot, |bytes| {
                png.extend_from_slice(bytes);
                Ok(())
            }).unwrap();
            png
        }).unwrap().join().unwrap()
    });
    let (_, images) = kolibri::dekoder::dekodieren(&png).expect("invalid streamed PNG");
    assert_eq!((images[0].w as usize, images[0].h as usize), (w, h));
    assert!(images[0].px.iter().zip(&expected).all(|(&a, &b)| a & 0xFF_FFFF == b));
    assert_eq!(
        desktop::bildschirmfoto::netz_png_ausgeben(&snapshot, |_| Err("write failed".into())),
        Err("write failed".into())
    );
    drop((snapshot, png, images, expected));
    kern::grafik::TEST_SYSTEM_FREI.store(0, Ordering::SeqCst);
    let low_memory = desktop::bildschirmfoto::netz_aufnahme();
    kern::grafik::TEST_SYSTEM_FREI.store(usize::MAX, Ordering::SeqCst);
    assert!(low_memory.is_err(), "network capture must reject insufficient memory");
    let (second, size) = capture(&root, 2);
    assert!(size > 1_000_000, "expected an incompressible image: {size} bytes");
    let folder = root.join("Screenshots");
    std::fs::remove_file(first).unwrap();
    std::fs::remove_file(second).unwrap();
    std::fs::remove_dir(folder).unwrap();
    let blocked = root.join("Screenshots");
    std::fs::write(&blocked, b"preserve").unwrap();
    assert!(desktop::bildschirmfoto::aufnehmen().is_err());
    assert_eq!(std::fs::read(&blocked).unwrap(), b"preserve");
    std::fs::remove_file(blocked).unwrap();
    std::fs::remove_dir(root).unwrap();
}
