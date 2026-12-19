#![cfg(feature = "hati")]

use kern::{KernAlloc, sys};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[global_allocator]
static A: KernAlloc = KernAlloc;
static REBOOTS: AtomicUsize = AtomicUsize::new(0);

fn wait_for(what: &str, mut condition: impl FnMut() -> bool) {
    let start = Instant::now();
    while !condition() {
        assert!(start.elapsed() < Duration::from_secs(10), "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn button(pid: u32, id: u32) -> Option<(i32, i32)> {
    kern::fenster::mit_welt(|world| {
        let info = world.fenster_liste().into_iter().find(|f| f.pid == pid)?;
        let window = world.slots[info.slot].as_ref()?.fenster.as_ref()?;
        let button = window.knoepfe.iter().find(|b| !b.system && b.id == id)?;
        Some((window.x + button.x + button.w / 2, window.y + button.y + button.h / 2))
    })
}

fn tap(pid: u32, id: u32) {
    let (x, y) = button(pid, id).expect("preview button");
    tap_at(x, y);
}

fn tap_at(x: i32, y: i32) {
    sys::eingabe::maus(x, y, 0);
    sys::eingabe::maus(x, y, 1);
    std::thread::sleep(Duration::from_millis(60));
    sys::eingabe::maus(x, y, 0);
}

fn alive(pid: u32) -> bool {
    kern::liste().iter().any(|p| p.pid == pid && !p.endet)
}

fn settled_system_usage() -> isize {
    for _ in 0..4 {
        kern::aufraeumen();
        std::thread::sleep(Duration::from_millis(60));
    }
    kern::system_belegt() - kern::pc_plattform_belegt()
}

fn preview() -> Option<u32> {
    kern::liste().into_iter().find(|p| p.name == "hati" && !p.endet).map(|p| p.pid)
}

fn wait_for_preview(width: i32, height: i32) -> u32 {
    wait_for("preview window", || {
        let Some(pid) = preview() else { return false };
        kern::fenster::mit_welt(|world| {
            let Some(info) = world.fenster_liste().into_iter().find(|f| f.pid == pid) else { return false };
            let Some(window) = world.slots[info.slot].as_ref().and_then(|s| s.fenster.as_ref()) else { return false };
            window.w == width
                && window.h == height
                && window.ebene == 1
                && window.knoepfe.iter().any(|b| !b.system && b.id == 6)
        })
    });
    preview().unwrap()
}

fn stop_desktop() {
    for service in ["@icon", "@taskbar", "@tastatur"] {
        for process in kern::liste().into_iter().filter(|p| p.name == service) {
            assert!(kern::beende(process.pid));
        }
    }
    wait_for("desktop cleanup", || kern::liste().iter().all(|p| !["@icon", "@taskbar", "@tastatur"].contains(&p.name)));
}

#[test]
fn preview_autostarts_and_releases_its_window() {
    let unique = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let root = std::env::temp_dir().join(format!("esp32os-hati-{}-{unique}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::TEST_OHNE_ABWICKELN.store(true, std::sync::atomic::Ordering::Relaxed);
    kern::datei::einhaengen("/sys", &root);
    kern::fenster::bildschirm(1280, 800);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    desktop::shell::haken_setzen(desktop::shell::Haken {
        neustart: || {
            REBOOTS.fetch_add(1, Ordering::SeqCst);
        },
        spiel: |_| {},
    });
    assert!(!desktop::konfig::hati_autostart());
    assert!(desktop::konfig::einrichtung_abschliessen());
    assert_eq!(desktop::konfig::hati_admin_pin(), Ok(None));
    assert!(desktop::konfig::hati_admin_pin_setzen(Some("0123")).is_ok());
    let pin = desktop::konfig::hati_admin_pin_code("0123");
    assert_eq!(desktop::konfig::hati_admin_pin(), Ok(pin));
    assert_eq!(kolibri::libini::lesen(desktop::konfig::DATEI, "system", "hati_admin_pin").as_deref(), Some("0123"));
    assert!(desktop::konfig::hati_admin_pin_setzen(Some("123")).is_err());
    kern::datei::einhaengen("/sys", root.join("missing"));
    assert!(desktop::konfig::hati_admin_pin_setzen(None).is_err());
    assert_eq!(desktop::konfig::hati_admin_pin(), Ok(pin));
    kern::datei::einhaengen("/sys", &root);
    assert!(desktop::konfig::hati_admin_pin_setzen(None).is_ok());
    assert_eq!(desktop::konfig::hati_admin_pin(), Ok(None));
    assert_eq!(kolibri::libini::lesen(desktop::konfig::DATEI, "system", "hati_admin_pin").as_deref(), Some("off"));
    assert!(desktop::konfig::hati_autostart_setzen(true));
    kern::starte_name("@start").unwrap();

    let pid = wait_for_preview(1280, 800);
    let calculator = kern::starte_name("rechner").unwrap();
    wait_for("calculator", || sys::fenster_liste().iter().any(|f| f.pid == calculator));
    std::thread::sleep(Duration::from_millis(300));
    kern::fenster::mit_welt(|world| {
        let slot = world.fenster_bei(640, 790).expect("window at taskbar position");
        assert_eq!(world.slots[slot].as_ref().unwrap().pid, pid, "preview must cover the taskbar");
    });

    kern::datei::einhaengen("/sys", root.join("missing"));
    tap(pid, 6);
    wait_for("settings dialog", || button(pid, 3).is_some());
    assert!(button(pid, 18).is_some(), "admin PIN control is missing");
    tap(pid, 3);
    std::thread::sleep(Duration::from_millis(200));
    assert!(alive(pid), "preview must remain usable after a storage error");
    kern::datei::einhaengen("/sys", &root);
    assert!(desktop::konfig::hati_autostart(), "failed write changed the saved setting");
    tap(pid, 3);
    wait_for("autostart disabled", || !desktop::konfig::hati_autostart());
    tap(pid, 9);
    wait_for("brightness changed", || desktop::konfig::HELLIGKEIT.load(std::sync::atomic::Ordering::Relaxed) == 9);
    tap(pid, 10);
    wait_for("timeout changed", || desktop::konfig::BILDSCHIRM_AUS.load(std::sync::atomic::Ordering::Relaxed) == 300);
    tap(pid, 11);
    tap(pid, 7);
    wait_for("settings closed", || button(pid, 6).is_some() && button(pid, 2).is_none());
    tap(pid, 6);
    wait_for("settings reopened", || button(pid, 2).is_some());
    tap(pid, 11);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(REBOOTS.load(Ordering::SeqCst), 0, "reboot must require a fresh confirmation");
    tap(pid, 11);
    wait_for("confirmed reboot", || REBOOTS.load(Ordering::SeqCst) == 1);
    tap(pid, 2);
    wait_for("preview exit", || !alive(pid) && sys::fenster_liste().iter().all(|f| f.pid != pid));
    assert!(alive(calculator), "exiting preview must not stop other apps");

    let taskbar = kern::liste().into_iter().find(|p| p.name == "@taskbar").unwrap().pid;
    tap(taskbar, 2);
    wait_for("start menu", || kern::liste().iter().any(|p| p.name == "@menu" && button(p.pid, 10).is_some()));
    let menu = kern::liste().into_iter().find(|p| p.name == "@menu").unwrap().pid;
    let (x, y) = desktop::shell::menue_eintrag_mitte("@mehr").expect("More programs menu entry");
    tap_at(x, y);
    wait_for("More programs menu", || {
        kern::liste().iter().any(|p| p.name == "@menu" && p.pid != menu && button(p.pid, 10).is_some())
    });
    let (x, y) = desktop::shell::menue_eintrag_mitte_in("mehr", "hati").expect("HATi menu entry");
    tap_at(x, y);
    let menu_pid = wait_for_preview(1280, 800);
    tap(menu_pid, 6);
    wait_for("menu settings dialog", || button(menu_pid, 2).is_some());
    tap(menu_pid, 2);
    wait_for("menu-launched preview exit", || !alive(menu_pid));

    let before = settled_system_usage();
    for iteration in 0..3 {
        let pid = kern::starte_name("hati").unwrap();
        assert_eq!(wait_for_preview(1280, 800), pid);
        assert!(!desktop::konfig::hati_autostart());
        if iteration == 2 {
            assert!(kern::beende(pid));
        } else {
            tap(pid, 6);
            wait_for("settings dialog", || button(pid, 2).is_some());
            tap(pid, 2);
        }
        wait_for("preview cleanup", || !alive(pid) && sys::fenster_liste().iter().all(|f| f.pid != pid));
        kern::aufraeumen();
    }
    let after = settled_system_usage();
    assert!(after - before <= 4096, "system memory grew by {} bytes after repeated preview exits", after - before);
    assert!(alive(calculator));
    assert!(kern::beende(calculator));
    wait_for("startup completion", || kern::liste().iter().all(|p| p.name != "@start"));
    stop_desktop();

    let startup = kern::starte_name("@start").unwrap();
    wait_for("startup with autostart disabled", || !alive(startup));
    assert!(preview().is_none(), "disabled autostart launched the preview");
    stop_desktop();

    assert!(desktop::konfig::hati_autostart_setzen(true));
    assert!(kolibri::libini::schreiben(desktop::konfig::DATEI, "system", "setup", "0"));
    let startup = kern::starte_name("@start").unwrap();
    wait_for("first-time setup", || kern::liste().iter().any(|p| p.name == "ersteinrichtung" && !p.endet));
    wait_for("startup with setup pending", || !alive(startup));
    assert!(preview().is_none(), "preview must not cover first-time setup");
    for process in kern::liste().into_iter().filter(|p| p.name == "ersteinrichtung") {
        assert!(kern::beende(process.pid));
    }
    wait_for("setup cleanup", || kern::liste().iter().all(|p| p.name != "ersteinrichtung"));
    stop_desktop();

    kern::fenster::bildschirm(640, 360);
    let pid = kern::starte_name("hati").unwrap();
    assert_eq!(wait_for_preview(640, 360), pid);
    tap(pid, 6);
    wait_for("small settings dialog", || button(pid, 2).is_some());
    tap(pid, 2);
    wait_for("non-native preview exit", || !alive(pid) && sys::fenster_liste().iter().all(|f| f.pid != pid));

    let settings = root.join("settings");
    for name in ["esp32os.ini", "esp32os.ini.bak"] {
        let path = settings.join(name);
        if path.exists() {
            std::fs::remove_file(path).unwrap();
        }
    }
    std::fs::remove_dir(settings).unwrap();
    std::fs::remove_dir(root).unwrap();
}
