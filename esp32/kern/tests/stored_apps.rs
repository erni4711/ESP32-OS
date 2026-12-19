use kern::{KernAlloc, ProgrammEintrag, datei, native};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[global_allocator]
static ALLOCATOR: KernAlloc = KernAlloc;

static FAILURES: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn check(ok: bool, message: &str) {
    if !ok {
        FAILURES.lock().unwrap().push(message.into());
    }
}

fn fixture() -> Vec<u8> {
    let mut bytes = vec![0u8; 160];
    bytes[..7].copy_from_slice(b"\x7fELF\x01\x01\x01");
    let p16 = |b: &mut [u8], at: usize, n: u16| b[at..at + 2].copy_from_slice(&n.to_le_bytes());
    let p32 = |b: &mut [u8], at: usize, n: u32| b[at..at + 4].copy_from_slice(&n.to_le_bytes());
    p16(&mut bytes, 16, 3);
    p16(&mut bytes, 18, 243);
    p32(&mut bytes, 20, 1);
    p32(&mut bytes, 24, 156);
    p32(&mut bytes, 28, 52);
    p16(&mut bytes, 40, 52);
    p16(&mut bytes, 42, 32);
    p16(&mut bytes, 44, 2);
    for (at, value) in [
        (52, 1),
        (68, 160),
        (72, 176),
        (76, 5),
        (80, 16),
        (84, 4),
        (88, 128),
        (100, 24),
        (112, 4),
        (128, 8),
        (132, 4),
        (136, 1),
        (148, 1),
    ] {
        p32(&mut bytes, at, value);
    }
    bytes[140..148].copy_from_slice(b"ESP32OS\0");
    bytes[156..160].copy_from_slice(&[0x13, 0, 0, 0]);
    bytes
}

fn builtin() {}

fn exercise() {
    let title = b"Native fullscreen";
    // SAFETY: the title buffer is valid throughout each callback.
    unsafe {
        check(
            (native::API.window)(1, 0, 0, 0, title.as_ptr(), title.len() as u32) == native::INVALID_APP,
            "fullscreen rejects a nonzero origin",
        );
        check(
            (native::API.window)(0, 0, 0, 1, title.as_ptr(), title.len() as u32) == native::INVALID_APP,
            "one zero dimension is not a fullscreen request",
        );
        check(
            (native::API.window)(0, 0, 0, 0, title.as_ptr(), title.len() as u32) == (1280 << 16 | 800),
            "fullscreen returns the actual display size",
        );
    }
    let mut info = [0; 1024];
    kern::sys::faden_info(-1, &mut info);
    for (offset, expected) in [(34, 0u32), (38, 0), (42, 1279), (46, 799), (54, 0), (58, 0)] {
        check(
            u32::from_le_bytes(info[offset..offset + 4].try_into().unwrap()) == expected,
            "fullscreen has screen-sized bounds and no frame/client offset",
        );
    }
    check(kern::sys::fensterebene(1, u32::MAX, 0) == 1, "fullscreen is above the taskbar layer");
    kern::sys::fenster_entfernen();
    // SAFETY: the same title buffer remains valid.
    unsafe {
        check(
            (native::API.window)(24, 12, 380, 260, title.as_ptr(), title.len() as u32) == 0,
            "existing framed-window calls remain compatible",
        );
    }
    kern::sys::faden_info(-1, &mut info);
    check(u32::from_le_bytes(info[54..58].try_into().unwrap()) > 0, "normal windows retain their client border");
    check(datei::starten("/sys/BUILTIN", "") > 0, "built-in launch remains available");
    for root in ["/sys/apps", "/sd0/1/ESP32-OS/apps"] {
        check(datei::starten(&format!("{root}/missing.eapp"), "") == -5, "missing app is not found");
        check(datei::starten(&format!("{root}/invalid.eapp"), "") == native::INVALID_APP, "invalid ELF rejected");
        check(
            datei::starten(&format!("{root}/builtin.eapp"), "") == native::INVALID_APP,
            "app extension never selects built-in by basename",
        );
        check(
            datei::starten(&format!("{root}/valid.eapp"), "") == native::UNSUPPORTED,
            "both storage roots load and validate real files, but host never executes RISC-V",
        );
        check(
            datei::starten(&format!("{root}/valid.eapp"), &"a".repeat(256)) == native::INVALID_APP,
            "arguments rejected instead of truncated",
        );

        let data = format!("{root}/valid.eapp.data");
        datei::ordner_setzen(&data);
        let name = b"state.bin";
        let content = b"persistent app state";
        let mut output = [0u8; 32];
        // SAFETY: all buffers and lengths are valid for these synchronous calls.
        unsafe {
            check(
                (native::API.file_read)(name.as_ptr(), name.len() as u32, 0, output.as_mut_ptr(), 32) == -5,
                "absent state reports missing, not success",
            );
            check(
                (native::API.file_write)(name.as_ptr(), name.len() as u32, content.as_ptr(), content.len() as u32)
                    == content.len() as i32,
                "write creates app data directory",
            );
            check(
                (native::API.file_read)(name.as_ptr(), name.len() as u32, 11, output.as_mut_ptr(), 32) == 9
                    && &output[..9] == b"app state",
                "offset reads and EOF return actual byte count",
            );
            let bad = b"../escape.bin";
            check(
                (native::API.file_write)(bad.as_ptr(), bad.len() as u32, content.as_ptr(), 1) == native::INVALID_APP,
                "file interface rejects path traversal",
            );
            check(
                (native::API.file_write)(name.as_ptr(), name.len() as u32, content.as_ptr(), 65537)
                    == native::INVALID_APP,
                "oversized writes rejected before reading caller buffer",
            );
            check(
                (native::API.file_read)(name.as_ptr(), name.len() as u32, 0, core::ptr::null_mut(), 1)
                    == native::INVALID_APP,
                "null nonempty output rejected",
            );
        }
    }
}

static PROGRAMS: &[ProgrammEintrag] = &[
    ProgrammEintrag { name: "test", heap_kb: 512, stapel_kb: 64, start: exercise },
    ProgrammEintrag { name: "builtin", heap_kb: 64, stapel_kb: 64, start: builtin },
];

#[test]
fn stored_apps_and_persistent_files_on_both_media() {
    let root = std::env::temp_dir().join(format!("esp32os-native-{}", std::process::id()));
    assert!(!root.exists(), "test directory must be fresh");
    for sub in ["internal/apps", "sd/ESP32-OS/apps"] {
        let path = root.join(sub);
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(path.join("valid.eapp"), fixture()).unwrap();
        for name in ["invalid.eapp", "builtin.eapp"] {
            std::fs::write(path.join(name), b"not an executable").unwrap();
        }
    }
    kern::init(&kern::PC, PROGRAMS);
    kern::fenster::bildschirm(1280, 800);
    datei::einhaengen("/sys", root.join("internal"));
    datei::einhaengen("/sd0/1", root.join("sd"));
    let pid = kern::starte_name("test").unwrap();
    let started = Instant::now();
    loop {
        kern::aufraeumen();
        if let Some(end) = kern::ende_von(pid) {
            assert_eq!(end, kern::Ende::Normal);
            break;
        }
        assert!(started.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(FAILURES.lock().unwrap().is_empty(), "{:?}", FAILURES.lock().unwrap());
    for sub in ["internal/apps", "sd/ESP32-OS/apps"] {
        assert_eq!(
            std::fs::read(root.join(sub).join("valid.eapp.data").join("state.bin")).unwrap(),
            b"persistent app state"
        );
        assert!(!root.join(sub).join("escape.bin").exists());
    }
    std::fs::remove_dir_all(&root).unwrap();
}
