use kern::{KernAlloc, sys};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[global_allocator]
static A: KernAlloc = KernAlloc;

#[test]
fn native_screenshot_persists_display_pixels() {
    let unique = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let root = std::env::temp_dir().join(format!("esp32os-native-regression-{}-{unique}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(1280, 800);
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
        if ready == Some(true) { break; }
        assert!(start.elapsed() < Duration::from_secs(8), "desktop did not start");
        std::thread::sleep(Duration::from_millis(10));
    }

    let (w, h, expected) = sys::foto();
    assert_eq!((w, h), (1280, 800));
    let screenshot = kern::starte_name("@screenshot").unwrap();
    let start = Instant::now();
    while kern::liste().iter().any(|p| p.pid == screenshot && !p.endet) {
        assert!(start.elapsed() < Duration::from_secs(30), "screenshot timed out");
        std::thread::sleep(Duration::from_millis(20));
    }
    let folder = root.join("Screenshots");
    let paths: Vec<_> = std::fs::read_dir(&folder).expect("screenshot directory missing").map(|e| e.unwrap().path()).collect();
    assert_eq!(paths.len(), 1, "screenshot program did not save exactly one file");
    let png = std::fs::read(&paths[0]).unwrap();
    let (_, images) = kolibri::dekoder::dekodieren(&png).expect("invalid saved screenshot PNG");
    assert_eq!((images[0].w as usize, images[0].h as usize), (w, h));
    assert_eq!(images[0].px.len(), expected.len());
    assert!(images[0].px.iter().zip(&expected).all(|(&a, &b)| a & 0xFF_FFFF == b));
    std::fs::remove_file(&paths[0]).unwrap();
    std::fs::remove_dir(&folder).unwrap();
    kern::zwangsbeenden(icon, 2000);
    std::fs::remove_dir(&root).unwrap();
}
