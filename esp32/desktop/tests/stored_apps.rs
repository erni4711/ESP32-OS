use kern::{KernAlloc, datei};
use std::time::{Duration, Instant};

#[global_allocator]
static ALLOCATOR: KernAlloc = KernAlloc;

fn with_desktop_icon(title: &str, icon: &[u8]) -> Vec<u8> {
    let mut image = b"\x7fELF test executable".to_vec();
    let payload_len = 2 + title.len() + icon.len();
    image.extend_from_slice(&(title.len() as u16).to_le_bytes());
    image.extend_from_slice(title.as_bytes());
    image.extend_from_slice(icon);
    image.extend_from_slice(b"EAPPDESK");
    image.extend_from_slice(&1u32.to_le_bytes());
    image.extend_from_slice(&(payload_len as u32).to_le_bytes());
    image
}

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
    assert!(desktop::apps::desktop_apps().unwrap().is_empty(), "old apps are not desktop shortcuts");
    let icon = include_bytes!("../daten/hati-icon.png");
    std::fs::write(internal.join("Counter.eapp"), with_desktop_icon("Counter", icon)).unwrap();
    std::fs::write(sd.join("Counter.EAPP"), with_desktop_icon("SD counter", icon)).unwrap();
    let shortcuts = desktop::apps::desktop_apps().unwrap();
    assert_eq!(shortcuts.len(), 2);
    assert_eq!((&shortcuts[0].path[..], &shortcuts[0].title[..]), ("/sys/apps/Counter.eapp", "Counter"));
    assert_eq!((&shortcuts[1].path[..], &shortcuts[1].title[..]), ("/sd0/1/ESP32-OS/apps/Counter.EAPP", "SD counter"));
    assert_eq!((shortcuts[0].icon.w, shortcuts[0].icon.h), (48, 48));
    assert!(shortcuts[0].icon.px.iter().any(|pixel| *pixel >> 24 != 0));
    std::fs::write(internal.join("hati-admin.eapp"), with_desktop_icon("HATi Admin", icon)).unwrap();
    std::fs::write(sd.join("LVGL-SERVICE.EAPP"), with_desktop_icon("Shared LVGL Service", icon)).unwrap();
    assert_eq!(desktop::apps::discover().unwrap().len(), 4, "apps remain available through storage");
    assert_eq!(desktop::apps::desktop_apps().unwrap().len(), 2, "service shortcuts stay hidden even with old metadata");
    std::fs::remove_file(internal.join("hati-admin.eapp")).unwrap();
    std::fs::remove_file(sd.join("LVGL-SERVICE.EAPP")).unwrap();
    let mut invalid = with_desktop_icon("broken", icon);
    let end = invalid.len();
    invalid[end - 4..].copy_from_slice(&u32::MAX.to_le_bytes());
    std::fs::write(internal.join("broken.eapp"), invalid).unwrap();
    assert_eq!(desktop::apps::desktop_apps().unwrap().len(), 2, "invalid metadata is not shown");
    let mut broken_icon = icon.to_vec();
    broken_icon[30] ^= 1;
    std::fs::write(internal.join("broken.eapp"), with_desktop_icon("broken", &broken_icon)).unwrap();
    assert_eq!(desktop::apps::desktop_apps().unwrap().len(), 2, "corrupt PNG is not shown");
    std::fs::remove_file(internal.join("broken.eapp")).unwrap();
    std::fs::remove_file(sd.join("Counter.EAPP")).unwrap();
    assert_eq!(desktop::apps::discover().unwrap().len(), 1);
    assert!(desktop::anwendungen().iter().any(|a| a.programm == "apps"));
    for i in 0..8 {
        std::fs::write(internal.join(format!("extra-{i}.eapp")), b"test").unwrap();
    }
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    let pid = kern::starte_name("apps").unwrap();
    let start = Instant::now();
    while !kern::sys::fenster_liste().iter().any(|f| f.pid == pid) {
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(5));
    }
    let wait_for_button = |id| {
        let start = Instant::now();
        while desktop::ui::knopf_mitte("apps", id).is_none() {
            assert!(start.elapsed() < Duration::from_secs(5), "Missing app button {id}");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    wait_for_button(100);
    assert!(desktop::ui::knopf_mitte("apps", 108).is_none());
    kern::fenster::mit_welt(|world| {
        world.maus(100, 130, 0);
        world.scroll(0, 1000);
    });
    wait_for_button(108);
    assert!(desktop::ui::knopf_mitte("apps", 100).is_none(), "offscreen rows must not remain clickable");
    let (x, y) = desktop::ui::knopf_mitte("apps", 108).unwrap();
    assert!((18..588).contains(&x) && (84..210).contains(&y), "row hit target outside list: {x}, {y}");
    assert!(kern::fenster::knopf_druecken("apps", 2));
    wait_for_button(100);
    assert!(desktop::ui::knopf_mitte("apps", 108).is_none(), "refresh must reset scroll position");
    kern::beende(pid);
    let start = Instant::now();
    while kern::ende_von(pid).is_none() {
        kern::aufraeumen();
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(5));
    }
    for i in 0..8 {
        std::fs::remove_file(internal.join(format!("extra-{i}.eapp"))).unwrap();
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
