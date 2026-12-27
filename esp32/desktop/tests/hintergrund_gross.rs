//! Hintergrundbild aus einem grossen Handyfoto im kurzlebigen Helferprozess:
//! Settings selbst soll den grossen Heap nicht dauerhaft reservieren.

use kern::KernAlloc;
use std::path::Path;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

static ERGEBNIS: OnceLock<[Result<(), String>; 2]> = OnceLock::new();

fn aus_einstellungen_laden() {
    let gut = desktop::shell::hintergrund_waehlen("/sd0/1/foto_12mp.jpg", &mut || ());
    let fehlt = desktop::shell::hintergrund_waehlen("/sd0/1/gibt_es_nicht.jpg", &mut || ());
    kern::kern_abschnitt(|| _ = ERGEBNIS.set([gut, fehlt]));
}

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
    assert!(settings_heap_kb < photo_heap_kb, "ordinary Settings heap is {settings_heap_kb} KB");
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
    let d = desktop::konfig::hintergrund_jpeg().expect("vorbereitetes Bild");
    assert_eq!(kolibri::dekoder::masse(&d), Some((640, 360)));

    // Auch der von Einstellungen verwendete Helfer muss unter dessen
    // Heap-Grenze funktionieren und Fehler melden, ohne das Bild zu ändern.
    let e = Box::leak(Box::new(kern::ProgrammEintrag {
        name: "hg_test", heap_kb: settings_heap_kb, bild_kb: 0, stapel_kb: 48, start: aus_einstellungen_laden,
    }));
    kern::starte(e).expect("Start mit dem Heap der Einstellungen");
    let t = Instant::now();
    while ERGEBNIS.get().is_none() {
        assert!(t.elapsed() < Duration::from_secs(30), "Zeitüberschreitung");
        std::thread::sleep(Duration::from_millis(20));
    }
    let [gut, fehlt] = ERGEBNIS.get().unwrap();
    assert_eq!(gut, &Ok(()), "Foto geladen und gespeichert");
    assert!(fehlt.as_ref().is_err_and(|f| !f.is_empty()), "fehlende Datei mit Grund: {fehlt:?}");
    assert_eq!(desktop::konfig::hintergrund(), desktop::konfig::Hintergrund::Bild("/sd0/1/foto_12mp.jpg".into()));
    std::fs::remove_dir_all(&wurzel).ok();
}
