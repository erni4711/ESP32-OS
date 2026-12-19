use kern::{KernAlloc, datei};
use std::time::{Duration, Instant};

#[global_allocator]
static ALLOCATOR: KernAlloc = KernAlloc;

#[test]
fn discovers_both_media_refreshes_and_opens_launcher() {
    let root = std::env::temp_dir().join(format!("esp32os-app-launcher-{}", std::process::id()));
    assert!(!root.exists());
    let internal = root.join("internal").join("apps");
    let sd = root.join("sd").join("ESP32-OS").join("apps");
    std::fs::create_dir_all(&internal).unwrap();
    std::fs::create_dir_all(&sd).unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    datei::einhaengen("/sys", root.join("internal"));
    datei::einhaengen("/sd0/1", root.join("sd"));
    std::fs::write(internal.join("Counter.eapp"), b"internal").unwrap();
    std::fs::write(sd.join("Counter.EAPP"), b"SD").unwrap();
    std::fs::write(sd.join("readme.txt"), b"ignored").unwrap();
    std::fs::create_dir(sd.join("directory.eapp")).unwrap();
    let apps = desktop::apps::discover().unwrap();
    assert_eq!(apps.len(), 2);
    assert_eq!(apps[0].path, "/sys/apps/Counter.eapp");
    assert!(!apps[0].sd && apps[1].sd);
    std::fs::remove_file(sd.join("Counter.EAPP")).unwrap();
    assert_eq!(desktop::apps::discover().unwrap().len(), 1);
    assert!(desktop::anwendungen().iter().any(|a| a.programm == "apps"));
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    let pid = kern::starte_name("apps").unwrap();
    let start = Instant::now();
    while !kern::sys::fenster_liste().iter().any(|f| f.pid == pid) {
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(5));
    }
    kern::beende(pid);
    let start = Instant::now();
    while kern::ende_von(pid).is_none() {
        kern::aufraeumen();
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(5));
    }
    for i in 0..64 {
        std::fs::write(internal.join(format!("extra-{i}.eapp")), b"test").unwrap();
    }
    assert!(desktop::apps::discover().unwrap_err().contains("64"));
    for i in 0..64 {
        std::fs::remove_file(internal.join(format!("extra-{i}.eapp"))).unwrap();
    }
    for i in 0..256 {
        std::fs::write(internal.join(format!("other-{i}.txt")), b"test").unwrap();
    }
    assert!(desktop::apps::discover().is_err(), "directory scan is bounded even for non-app entries");
    std::fs::remove_dir_all(&root).unwrap();
}
