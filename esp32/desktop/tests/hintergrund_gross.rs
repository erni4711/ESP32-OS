//! Hintergrundbild aus einem grossen Handyfoto im kurzlebigen Helferprozess:
//! Settings selbst soll den grossen Heap nicht dauerhaft reservieren.

use kern::KernAlloc;
use std::path::Path;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

#[test]
fn hintergrundfoto_bekommt_grossen_heap_nur_waehrend_des_ladens() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_hg_gross_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/sd0/1", Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/gross"));
    let settings_heap_kb =
        desktop::PROGRAMME.iter().find(|e| e.name == "einstellungen").expect("einstellungen").heap_kb;
    let photo_heap_kb =
        desktop::PROGRAMME.iter().find(|e| e.name == "hintergrundfoto").expect("hintergrundfoto").heap_kb;
    assert!(settings_heap_kb < 1024, "ordinary Settings heap is {settings_heap_kb} KB");
    assert!(photo_heap_kb >= 6 * 1024, "photo helper heap is {photo_heap_kb} KB");
    let pid = kern::datei::starten("/sys/hintergrundfoto", "/sd0/1/foto_12mp.jpg");
    assert!(pid > 0, "could not start wallpaper photo helper: {pid}");
    let pid = pid as u32;
    let t = Instant::now();
    loop {
        kern::aufraeumen();
        if let Some(end) = kern::ende_von(pid) {
            assert_eq!(end, kern::Ende::Normal);
            break;
        }
        assert!(t.elapsed() < Duration::from_secs(30), "Zeitüberschreitung");
        std::thread::sleep(Duration::from_millis(20));
    }
    eprintln!("Settings heap {settings_heap_kb} KB; wallpaper helper heap {photo_heap_kb} KB");
    assert!(!kern::liste().iter().any(|process| process.pid == pid), "photo helper should release its heap on exit");
    assert_eq!(desktop::konfig::hintergrund(), desktop::konfig::Hintergrund::Bild("/sd0/1/foto_12mp.jpg".into()));
    assert!(desktop::konfig::hintergrund_lesen(640, 360).is_some());
    assert!(wurzel.join("settings/wallpaper.rgb").exists());
    std::fs::remove_dir_all(&wurzel).ok();
}
