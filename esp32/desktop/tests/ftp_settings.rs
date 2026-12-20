use core::sync::atomic::Ordering;
use desktop::gesten::Gesten;
use kern::{KernAlloc, sys};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn wait_for(mut condition: impl FnMut() -> bool) {
    let start = Instant::now();
    while !condition() {
        assert!(start.elapsed() < Duration::from_secs(5), "settings update timed out");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn storage_toggle_enables_and_disables_ftp() {
    let root = std::env::temp_dir().join(format!("esp32os-ftp-settings-{}", std::process::id()));
    std::fs::create_dir_all(root.join("settings")).unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::datei::einhaengen("/sys", &root);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    assert!(!desktop::ftp::ENABLED.load(Ordering::Relaxed));
    let entry = desktop::PROGRAMME.iter().find(|p| p.name == "einstellungen").unwrap();
    let pid = kern::starte_mit(entry, "storage").unwrap();
    wait_for(|| sys::fenster_liste().iter().any(|f| f.titel == "Settings"));
    std::thread::sleep(Duration::from_millis(300));
    let mut g = Gesten::default();
    for (time, enabled) in [(1000, true), (2000, false)] {
        g.schritt(time, [Some((125, 283)), None]);
        std::thread::sleep(Duration::from_millis(50));
        g.schritt(time + 50, [Some((125, 283)), None]);
        g.schritt(time + 100, [None, None]);
        std::thread::sleep(Duration::from_millis(100));
        g.schritt(time + 200, [None, None]);
        wait_for(|| desktop::ftp::ENABLED.load(Ordering::Relaxed) == enabled);
        assert_eq!(desktop::konfig::ftp_aktiv(), enabled);
        std::thread::sleep(Duration::from_millis(300));
    }
    kern::zwangsbeenden(pid, 2000);
    std::fs::remove_dir_all(root).unwrap();
}
