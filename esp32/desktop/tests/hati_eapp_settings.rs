#![cfg(feature = "hati")]

use kern::{KernAlloc, ProgrammEintrag, native};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[global_allocator]
static ALLOCATOR: KernAlloc = KernAlloc;
static FAILURES: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
static REBOOTS: AtomicUsize = AtomicUsize::new(0);

fn reboot() { REBOOTS.fetch_add(1, Ordering::SeqCst); }
fn game(_: u8) {}

fn check(ok: bool, message: &'static str) {
    if !ok { FAILURES.lock().unwrap().push(message); }
}

fn app() {
    unsafe {
        let mut table = core::ptr::null();
        check((native::API.get_interface)(native::CAP_NAMED_STORAGE, 1, &mut table) == 0, "storage discovery");
        if table.is_null() { return; }
        let storage = &*table.cast::<native::NamedStorageInterface>();
        let handle = (storage.claim)(b"hati".as_ptr(), 4);
        check(handle > 0, "claim");
        if handle <= 0 { return; }
        let name = b"t_f0.json";
        let mut document = [0; 16];
        check((storage.read)(handle as u32, name.as_ptr(), name.len() as u32, 0, document.as_mut_ptr(), 16) == 3
            && &document[..3] == b"old", "read existing document through mounted namespace");
        check((storage.replace)(handle as u32, name.as_ptr(), name.len() as u32, b"new".as_ptr(), 3) == 0,
            "replace document through mounted namespace");
        check((native::API.get_interface)(native::CAP_NAMED_SETTINGS, 1, &mut table) == 0, "settings discovery");
        if table.is_null() { return; }
        let settings = &*table.cast::<native::NamedSettingsInterface>();
        let handle = handle as u32;
        let mut out = [0; 128];
        let read = |key: &str, out: &mut [u8]| {
            (settings.read)(handle, key.as_ptr(), key.len() as u32, out.as_mut_ptr(), out.len() as u32)
        };
        let write = |key: &str, value: &[u8]| {
            (settings.write)(handle, key.as_ptr(), key.len() as u32, value.as_ptr(), value.len() as u32)
        };
        if cfg!(feature = "experimental-hati-eapps-no-autostart") {
            check(read("hati_autostart", &mut out) == native::UNSUPPORTED,
                "autostart setting unavailable in disabled build");
        }
        check(read("hati_admin_pin", &mut out) == -5, "missing PIN");
        check(write("hati_admin_pin", b"0123") == 0, "set PIN");
        check(read("hati_admin_pin", &mut out[..2]) == -37, "small output");
        let verifier_len = read("hati_admin_pin", &mut out);
        check(
            verifier_len == hati_core::admin::PIN_VERIFIER_LENGTH as i32
                && &out[..hati_core::admin::PIN_VERIFIER_LENGTH] != b"0123"
                && core::str::from_utf8(&out[..verifier_len.max(0) as usize]).is_ok_and(|value|
                    matches!(hati_core::admin::stored_pin(value), Some(hati_core::admin::StoredPin::Verifier { .. })))
                && !out[..verifier_len.max(0) as usize].windows(4).any(|window| window == b"0123"),
            "read salted PIN verifier, never plaintext PIN",
        );
        check(write("hati_admin_pin", b"12") == -33, "reject malformed PIN");
        check(write("hati_admin_pin", b"off") == 0, "disable PIN");
        check(read("hati_admin_pin", &mut out) == 3 && &out[..3] == b"off", "disabled PIN");
        check((native::API.get_interface)(native::CAP_DEVICE, 1, &mut table) == 0, "device discovery for missing autostart");
        if table.is_null() { return; }
        let device = &*table.cast::<native::DeviceInterface>();
        let mut initial = -1;
        if cfg!(feature = "experimental-hati-eapps-no-autostart") {
            check((device.read)(kern::native_device::HATI_ADMIN_AUTOSTART, &mut initial) == 0 && initial == 0,
                "panel-owned admin autostart remains available in no-boot-autostart build");
            check((device.write)(kern::native_device::HATI_ADMIN_AUTOSTART, 1) == 0,
                "panel-owned admin autostart can be enabled in no-boot-autostart build");
        } else {
            check((device.read)(kern::native_device::HATI_ADMIN_AUTOSTART, &mut initial) == 0 && initial == 0,
                "admin autostart defaults off");
            check((device.write)(kern::native_device::HATI_ADMIN_AUTOSTART, 1) == 0, "enable admin autostart");
            check((device.read)(kern::native_device::HATI_ADMIN_AUTOSTART, &mut initial) == 0 && initial == 1,
                "read enabled admin autostart");
            check((device.write)(kern::native_device::HATI_ADMIN_AUTOSTART, 2) == -33, "reject invalid admin autostart");
            check(kolibri::libini::schreiben(desktop::konfig::DATEI, "system", "hati_admin_autostart", "invalid"),
                "write malformed admin autostart");
            check((device.read)(kern::native_device::HATI_ADMIN_AUTOSTART, &mut initial) == -33,
                "reject malformed stored admin autostart");
            check((device.write)(kern::native_device::HATI_ADMIN_AUTOSTART, 1) == 0, "restore admin autostart");
        }
        check((device.read)(kern::native_device::HATI_ADMIN_PIN, &mut initial) == 0 && initial == 0, "admin PIN initially off");
        let pin = hati_core::admin::pin_code("0123").unwrap() as i32;
        check((device.write)(kern::native_device::HATI_ADMIN_PIN, pin) == 0, "set admin PIN with leading zero");
        check((device.read)(kern::native_device::HATI_ADMIN_PIN, &mut initial) == 0 && initial == 1, "read PIN presence only");
        let verifier_len = read("hati_admin_pin", &mut out);
        check(verifier_len == hati_core::admin::PIN_VERIFIER_LENGTH as i32
            && !out[..verifier_len.max(0) as usize].windows(4).any(|window| window == b"0123"),
            "admin PIN verifier preserved for service");
        check((device.write)(kern::native_device::HATI_ADMIN_PIN, 123) == -33, "reject invalid encoded PIN");
        let unchanged = read("hati_admin_pin", &mut out);
        check(unchanged == hati_core::admin::PIN_VERIFIER_LENGTH as i32,
            "invalid PIN does not change existing verifier");
        check((device.write)(kern::native_device::HATI_ADMIN_PIN, 0) == 0, "disable admin PIN");
        if cfg!(feature = "experimental-hati-eapps-no-autostart") {
            check((device.read)(kern::native_device::HATI_AUTOSTART, &mut initial) == native::UNSUPPORTED,
                "autostart device property unavailable in disabled build");
            check(write("hati_autostart", b"1") == native::UNSUPPORTED,
                "cannot enable autostart in disabled build");
        } else {
            check((device.read)(kern::native_device::HATI_AUTOSTART, &mut initial) == 0 && initial == 0, "missing autostart defaults off");
            check(write("hati_autostart", b"1") == 0, "set autostart");
            check(write("hati_autostart", b"2") == -33, "reject malformed autostart");
        }
        let ha = br#"["https://example.test","token"]"#;
        check(write("hati_home_assistant", ha) == 0, "set HA");
        check(read("hati_home_assistant", &mut out) == ha.len() as i32 && &out[..ha.len()] == ha, "read HA");
        check(write("hati_home_assistant", br#"["http://user@example.test","token"]"#) == -33, "reject HA userinfo");
        check(write("setup", b"1") == -33 && read("setup", &mut out) == -33, "reject unrelated settings");
        check((storage.release)(handle) == 0, "release");
        check(read("hati_autostart", &mut out) == -36, "released setting handle");
        check((native::API.get_interface)(native::CAP_DEVICE, 1, &mut table) == 0, "device discovery");
        if table.is_null() { return; }
        let device = &*table.cast::<native::DeviceInterface>();
        let mut value = -1;
        if cfg!(feature = "experimental-hati-eapps-no-autostart") {
            check((device.read)(kern::native_device::HATI_AUTOSTART, &mut value) == native::UNSUPPORTED,
                "autostart remains unavailable in disabled build");
            check((device.write)(kern::native_device::HATI_AUTOSTART, 1) == native::UNSUPPORTED,
                "device cannot enable autostart in disabled build");
        } else {
            check((device.read)(kern::native_device::HATI_AUTOSTART, &mut value) == 0 && value == 1, "read existing autostart");
            check((device.write)(kern::native_device::HATI_AUTOSTART, 0) == 0, "disable autostart");
            check((device.read)(kern::native_device::HATI_AUTOSTART, &mut value) == 0 && value == 0, "read disabled autostart");
            check((device.write)(kern::native_device::HATI_AUTOSTART, 2) == -33, "reject invalid device autostart");
            check((device.write)(kern::native_device::HATI_AUTOSTART, 1) == 0, "enable autostart");
            check(kolibri::libini::schreiben(desktop::konfig::DATEI, "system", "hati_autostart", "invalid"), "set malformed autostart");
            check((device.read)(kern::native_device::HATI_AUTOSTART, &mut value) == -33, "reject malformed persisted autostart");
            check((device.write)(kern::native_device::HATI_AUTOSTART, 1) == 0, "restore autostart");
        }
        check((device.read)(kern::native_device::BATTERY_PERCENT, &mut value) == 0 && value == 255, "unknown battery");
        check((device.read)(kern::native_device::BRIGHTNESS, &mut value) == 0 && value == 8, "default brightness");
        check((device.write)(kern::native_device::BRIGHTNESS, 4) == 0, "set brightness");
        check((device.write)(kern::native_device::BRIGHTNESS, 0) == -33, "reject invalid brightness");
        check((device.read)(kern::native_device::BRIGHTNESS, &mut value) == 0 && value == 4, "read brightness");
        check((device.write)(kern::native_device::SCREEN_TIMEOUT, 300) == 0, "set timeout");
        check((device.write)(kern::native_device::SCREEN_TIMEOUT, 301) == -33, "reject invalid timeout");
        check((device.write)(kern::native_device::LANGUAGE, 1) == 0, "set language");
        check((device.read)(kern::native_device::LANGUAGE, &mut value) == 0 && value == 1, "read language");
        check((device.write)(kern::native_device::BATTERY_PERCENT, 100) == -33, "battery is read only");
        check((device.read)(kern::native_device::INTERNAL_FREE_KIB, &mut value) == 0 && value == 12, "internal free memory");
        check((device.read)(kern::native_device::PSRAM_TOTAL_KIB, &mut value) == 0 && value == 128, "PSRAM total memory");
        check((device.write)(kern::native_device::INTERNAL_FREE_KIB, 1) == -33, "memory is read only");
        check((device.write)(kern::native_device::REBOOT, 0) == -33, "reject invalid reboot");
        check((device.write)(kern::native_device::REBOOT, 1) == 0, "request reboot");
        check((device.read)(999, &mut value) == -33, "unknown device property");
        check((device.read)(kern::native_device::LANGUAGE, core::ptr::null_mut()) == -33, "null device output");
    }
}

static PROGRAMS: &[ProgrammEintrag] = &[
    ProgrammEintrag { name: "settings-test", heap_kb: 128, bild_kb: 0, stapel_kb: 64, start: app },
];

#[test]
fn no_builtin_hati_panel_is_listed() {
    assert!(!desktop::PROGRAMME.iter().any(|entry| entry.name == "hati"));
    let apps = desktop::anwendungen();
    assert!(!apps.iter().any(|app| app.programm == "hati"));
    assert!(!apps.iter().any(|app| app.programm == "@hati-desktop"));
}

#[test]
fn legacy_settings_are_accessed_through_owned_namespace() {
    if !cfg!(feature = "experimental-hati-eapps") {
        assert_eq!(desktop::konfig::hati_eapp_storage_registrieren(), Err(kern::native::UNSUPPORTED));
        return;
    }
    let unique = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let root = std::env::temp_dir().join(format!("esp32os-hati-settings-{}-{unique}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    std::fs::create_dir(root.join("settings")).unwrap();
    std::fs::create_dir(root.join("hati")).unwrap();
    std::fs::write(root.join("hati").join("t_f0.json"), b"old").unwrap();
    kern::init(&kern::PC, PROGRAMS);
    kern::datei::einhaengen("/sys", &root);
    assert!(kolibri::libini::schreiben(desktop::konfig::DATEI, "system", "setup", "unchanged"));
    if cfg!(feature = "experimental-hati-eapps-no-autostart") {
        assert!(kolibri::libini::schreiben(desktop::konfig::DATEI, "system", "hati_autostart", "1"));
    }
    desktop::konfig::hati_eapp_storage_registrieren().unwrap();
    desktop::konfig::native_device_registrieren();
    desktop::taskmanager::speicher_quelle_setzen(|| [(12 * 1024, 32 * 1024), (64 * 1024, 128 * 1024)]);
    desktop::shell::haken_setzen(desktop::shell::Haken { neustart: reboot, werkszustand: || {}, spiel: game });
    let pid = kern::starte_name("settings-test").unwrap();
    let start = Instant::now();
    loop {
        kern::aufraeumen();
        if let Some(end) = kern::ende_von(pid) {
            assert_eq!(end, kern::Ende::Normal);
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "settings app did not finish");
        std::thread::sleep(Duration::from_millis(10));
    }
    {
        let failures = FAILURES.lock().unwrap();
        assert!(failures.is_empty(), "{failures:?}");
    }
    assert_eq!(desktop::konfig::hati_admin_pin(), Ok(None));
    assert_eq!(desktop::konfig::hati_autostart(), !cfg!(feature = "experimental-hati-eapps-no-autostart"));
    if cfg!(feature = "experimental-hati-eapps-no-autostart") {
        assert_eq!(kolibri::libini::lesen(desktop::konfig::DATEI, "system", "hati_autostart").as_deref(), Some("1"));
    }
    assert_eq!(desktop::konfig::HELLIGKEIT.load(std::sync::atomic::Ordering::Relaxed), 4);
    assert_eq!(desktop::konfig::BILDSCHIRM_AUS.load(std::sync::atomic::Ordering::Relaxed), 300);
    assert_eq!(REBOOTS.load(Ordering::SeqCst), 1);
    assert_eq!(kern::sprache::aktuell(), kern::sprache::Sprache::Deutsch);
    assert_eq!(desktop::konfig::hati_home_assistant().unwrap(), Some(("https://example.test".into(), "token".into())));
    assert_eq!(kolibri::libini::lesen(desktop::konfig::DATEI, "system", "setup").as_deref(), Some("unchanged"));
    assert!(kolibri::libini::schreiben(desktop::konfig::DATEI, "system", "hati_admin_pin", "0123"));
    desktop::konfig::laden();
    assert_eq!(desktop::konfig::hati_admin_pin(), Ok(Some(1)));
    let migrated = kolibri::libini::lesen(desktop::konfig::DATEI, "system", "hati_admin_pin").unwrap();
    assert_eq!(migrated.len(), hati_core::admin::PIN_VERIFIER_LENGTH);
    assert!(!migrated.contains("0123"));
    assert!(matches!(hati_core::admin::stored_pin(&migrated), Some(hati_core::admin::StoredPin::Verifier { .. })));
    assert_eq!(desktop::konfig::hati_admin_pin_setzen(None), Ok(()));
    assert_eq!(std::fs::read(root.join("hati").join("t_f0.json")).unwrap(), b"new");
    std::fs::remove_file(root.join("hati").join("t_f0.json")).unwrap();
    std::fs::remove_dir(root.join("hati")).unwrap();
    let settings = root.join("settings");
    for name in ["esp32os.ini", "esp32os.ini.bak", "esp32os.ini.neu"] {
        let path = settings.join(name);
        if path.exists() { std::fs::remove_file(path).unwrap(); }
    }
    std::fs::remove_dir(settings).unwrap();
    std::fs::remove_dir(root).unwrap();
}
