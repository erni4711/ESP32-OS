use core::sync::atomic::Ordering::Relaxed;
use desktop::{gesten::Gesten, konfig};
use kern::{KernAlloc, sys};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn unused_program() {}

static TEST_PROGRAMS: &[kern::ProgrammEintrag] = &[
    kern::ProgrammEintrag { name: "other", heap_kb: 128, bild_kb: 0, stapel_kb: 48, start: unused_program },
    kern::ProgrammEintrag { name: "browser", heap_kb: 128, bild_kb: 0, stapel_kb: 48, start: unused_program },
];

fn wait_for(mut condition: impl FnMut() -> bool) {
    let start = Instant::now();
    while !condition() {
        assert!(start.elapsed() < Duration::from_secs(5), "browser setting timed out");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn browser_setting_is_saved_and_applied_only_after_restart() {
    let root = std::env::temp_dir().join(format!("esp32os-browser-settings-{}", std::process::id()));
    std::fs::create_dir_all(root.join("settings")).unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::datei::einhaengen("/sys", &root);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    konfig::laden();
    assert!(konfig::BROWSER_AKTIV.load(Relaxed));
    assert!(konfig::BROWSER_NAECHSTER_START.load(Relaxed));

    let entry = desktop::PROGRAMME.iter().find(|p| p.name == "einstellungen").unwrap();
    let pid = kern::starte_mit(entry, "system").unwrap();
    wait_for(|| sys::fenster_liste().iter().any(|f| f.titel == "Settings"));
    std::thread::sleep(Duration::from_millis(300));
    let mut g = Gesten::default();
    for (time, enabled) in [(1000, false), (2000, true)] {
        g.schritt(time, [Some((480, 284)), None]);
        std::thread::sleep(Duration::from_millis(50));
        g.schritt(time + 50, [Some((480, 284)), None]);
        g.schritt(time + 100, [None, None]);
        std::thread::sleep(Duration::from_millis(100));
        g.schritt(time + 200, [None, None]);
        wait_for(|| konfig::BROWSER_NAECHSTER_START.load(Relaxed) == enabled);
        assert!(konfig::BROWSER_AKTIV.load(Relaxed));
        assert_eq!(
            kolibri::libini::lesen(konfig::DATEI, "system", "browser_enabled").as_deref(),
            Some(if enabled { "1" } else { "0" })
        );
        std::thread::sleep(Duration::from_millis(300));
    }
    kern::zwangsbeenden(pid, 2000);

    assert!(konfig::browser_setzen(false));
    assert!(konfig::BROWSER_AKTIV.load(Relaxed));
    konfig::laden();
    assert!(konfig::BROWSER_AKTIV.load(Relaxed));
    konfig::browser_beim_start_uebernehmen();
    assert!(!konfig::BROWSER_AKTIV.load(Relaxed));
    assert!(!konfig::BROWSER_NAECHSTER_START.load(Relaxed));
    assert!(!desktop::anwendungen().iter().any(|app| app.programm == "browser"));
    kern::datei::einhaengen("/sys", root.join("missing"));
    assert!(!konfig::browser_setzen(true));
    assert!(!konfig::BROWSER_NAECHSTER_START.load(Relaxed));
    kern::datei::einhaengen("/sys", &root);
    assert!(konfig::browser_setzen(true));
    assert!(!konfig::BROWSER_AKTIV.load(Relaxed));
    konfig::laden();
    assert!(!konfig::BROWSER_AKTIV.load(Relaxed));
    konfig::browser_beim_start_uebernehmen();
    assert!(konfig::BROWSER_AKTIV.load(Relaxed));
    #[cfg(target_pointer_width = "32")]
    assert!(desktop::anwendungen().iter().any(|app| app.programm == "browser"));

    kern::prozess::programme_setzen(&TEST_PROGRAMS[..1]);
    assert_eq!(kern::datei::starten("/sys/browser", ""), -(kern::datei::NICHT_GEFUNDEN as i32));
    assert_eq!(kern::starte_name("browser"), Err(kern::StartFehler::Unbekannt));
    assert!(kern::programme().iter().any(|entry| entry.name == "other"));
    kern::prozess::programme_setzen(TEST_PROGRAMS);
    assert!(kern::programme().iter().any(|entry| entry.name == "browser"));
    std::fs::remove_dir_all(root).unwrap();
}
