use core::ffi::c_void;
use kern::{KernAlloc, Plattform, ProgrammEintrag, heap::Heap, native, native_image::MemoryRequirements, prozess, sys};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering::SeqCst};
use std::time::{Duration, Instant};

#[global_allocator]
static ALLOCATOR: KernAlloc = KernAlloc;
static PHASE: AtomicUsize = AtomicUsize::new(0);
static SAMPLES: AtomicUsize = AtomicUsize::new(0);
static STACKS: Mutex<Vec<(usize, usize, usize, usize)>> = Mutex::new(Vec::new());
static DEBUG_LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());
static LAUNCH_RESULT: AtomicI32 = AtomicI32::new(0);
static MISSING_RESULT: AtomicI32 = AtomicI32::new(0);
static INVALID_RESULT: AtomicI32 = AtomicI32::new(0);
static LAUNCH_MEMORY_FAILURE: AtomicBool = AtomicBool::new(false);
const KB: usize = 1024;

fn capture_debug(line: &str) {
    DEBUG_LINES.lock().unwrap().push(line.to_owned());
}

fn wait(phase: usize) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while PHASE.load(SeqCst) != phase {
        assert!(Instant::now() < deadline, "waiting for phase {phase}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn start(name: &str, size: usize, heap: &Heap, fd: usize) -> Option<usize> {
    let stack = unsafe { prozess::stapel_holen(fd, heap, size) };
    if stack.is_null() { return None; }
    let Some(handle) = (kern::PC.task_starten)(name, size, heap, fd) else {
        unsafe { prozess::stapel_frei(heap, stack) };
        return None;
    };
    STACKS.lock().unwrap().push((handle, stack as usize, heap as *const Heap as usize, size));
    Some(handle)
}

fn free(handle: usize) {
    (kern::PC.task_freigeben)(handle);
    let mut stacks = STACKS.lock().unwrap();
    let index = stacks.iter().position(|s| s.0 == handle).unwrap();
    let (_, pointer, heap, _) = stacks.remove(index);
    unsafe { prozess::stapel_frei(&*(heap as *const Heap), pointer as *mut u8) };
}

fn unused_stack(handle: usize) -> Option<usize> {
    SAMPLES.fetch_add(1, SeqCst);
    STACKS.lock().unwrap().iter().find(|s| s.0 == handle).map(|s| s.3 - 16 * KB)
}

static BOARD: Plattform = Plattform {
    task_starten: start, task_freigeben: free, task_stapel_frei: Some(unused_stack), ..kern::PC
};

fn app() {
    let live = vec![7u8; 8 * KB];
    let peak = vec![9u8; 24 * KB];
    std::hint::black_box(&peak);
    drop(peak);
    sys::fenster(39, 29, 0x01000000, 0, Some("memory"));
    let mut table: *const c_void = core::ptr::null();
    let images = unsafe {
        assert_eq!((native::API.get_interface)(native::CAP_IMAGE_BUFFER, 1, &mut table), 0);
        &*table.cast::<native::ImageBufferInterface>()
    };
    let buffer = (images.allocate)((4 * KB) as u32);
    assert!(!buffer.is_null());
    assert!((native::API.alloc)((512 * KB) as u32).is_null());
    let spill = vec![0u8; 256 * KB];
    std::hint::black_box((&spill, &live));
    PHASE.store(1, SeqCst);
    wait(2);
    drop(spill);
    drop(live);
}

static ENTRY: ProgrammEintrag = ProgrammEintrag {
    name: "memory-test", heap_kb: 512, bild_kb: 0, stapel_kb: 64, start: app
};

fn large_image_fixture() -> Vec<u8> {
    let mut bytes = vec![0u8; 384 * KB];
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
        (52, 1), (68, 160), (72, 176), (76, 5), (80, 16),
        (84, 4), (88, 128), (100, 24), (112, 4), (128, 8),
        (132, 4), (136, 1), (148, 1),
    ] {
        p32(&mut bytes, at, value);
    }
    bytes[140..148].copy_from_slice(b"ESP32OS\0");
    bytes[156..160].copy_from_slice(&[0x13, 0, 0, 0]);
    bytes
}

fn launch_from_small_app() {
    let mut capability = core::ptr::null();
    assert_eq!(unsafe { (native::API.get_interface)(native::CAP_PROCESS, 1, &mut capability) }, 0);
    let process = unsafe { &*capability.cast::<native::ProcessInterface>() };
    let launch = |path: &[u8]| unsafe {
        (process.launch)(path.as_ptr(), path.len() as u32, core::ptr::null(), 0)
    };
    MISSING_RESULT.store(launch(b"/launch/missing.eapp"), SeqCst);
    INVALID_RESULT.store(launch(b"/launch/invalid.eapp"), SeqCst);
    LAUNCH_RESULT.store(launch(b"/launch/large.eapp"), SeqCst);
    LAUNCH_MEMORY_FAILURE.store(prozess::ende_angefordert(), SeqCst);
    sys::warten(0);
}

static LAUNCHER: ProgrammEintrag = ProgrammEintrag {
    name: "small-launcher", heap_kb: 128, bild_kb: 0, stapel_kb: 64, start: launch_from_small_app
};

#[test]
fn reservations_diagnostics_and_external_memory_follow_the_process_lifetime() {
    kern::init(&BOARD, &[]);
    sys::debug_ausgabe_setzen(capture_debug);
    kern::fenster::bildschirm(80, 60);
    let memory = MemoryRequirements::new(96, 48).unwrap();
    let pid = prozess::starte_mit_reservierung(&ENTRY, "", memory).unwrap();
    wait(1);
    let samples_before_listing = SAMPLES.load(SeqCst);
    let ordinary = kern::liste().into_iter().find(|p| p.pid == pid).unwrap();
    assert_eq!(SAMPLES.load(SeqCst), samples_before_listing, "ordinary lists must not scan stacks");
    assert_eq!(ordinary.stapel_spitze, None);
    let info = prozess::speicher_liste().into_iter().find(|p| p.pid == pid).unwrap();
    let logs = DEBUG_LINES.lock().unwrap().join("\n");
    assert!(logs.contains(&format!("native allocation memory-test pid={pid}")), "{logs}");
    assert!(logs.contains("request=524288") && logs.contains("arena_largest="), "{logs}");
    assert_eq!((info.heap_vorgabe, info.stapel_vorgabe), (96 * KB, 48 * KB));
    assert_eq!(info.stapel_groesse, 48 * KB);
    assert_eq!(info.stapel_spitze, Some(16 * KB));
    assert!(info.heap_groesse >= 144 * KB && info.heap_groesse < 152 * KB);
    assert!(info.heap_spitze >= info.heap_belegt + 20 * KB, "freed allocations remain in the peak");
    assert_eq!(info.bildpuffer_groesse, 4 * KB);
    assert_eq!(info.fenster_groesse, 40 * 30 * 2);
    assert!(info.not_belegt >= 256 * KB);
    assert_eq!(info.ram_belegt(), info.heap_belegt + info.not_belegt + 4 * KB + 40 * 30 * 2);
    assert!(info.speicher_diagnose().contains("stack_peak=16384"));
    PHASE.store(2, SeqCst);
    let deadline = Instant::now() + Duration::from_secs(5);
    while kern::ende_von(pid).is_none() {
        assert!(Instant::now() < deadline, "process cleanup");
        kern::aufraeumen();
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(!prozess::speicher_liste().iter().any(|p| p.pid == pid));
    assert!(STACKS.lock().unwrap().is_empty());
    assert_eq!(kern::notbelegungen(), 0);

    let root = std::env::temp_dir().join(format!("esp32os-large-launch-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let large = large_image_fixture();
    assert!(kern::native_image::Image::parse(&large).is_ok());
    std::fs::write(root.join("large.eapp"), large).unwrap();
    std::fs::write(root.join("invalid.eapp"), b"invalid").unwrap();
    kern::datei::einhaengen("/launch", &root);
    let pid = prozess::starte_mit_reservierung(&LAUNCHER, "", MemoryRequirements::new(128, 64).unwrap()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let end = loop {
        kern::aufraeumen();
        if let Some(end) = kern::ende_von(pid) { break end; }
        assert!(Instant::now() < deadline, "small EApp launcher did not finish");
        std::thread::sleep(Duration::from_millis(1));
    };
    std::fs::remove_file(root.join("large.eapp")).unwrap();
    std::fs::remove_file(root.join("invalid.eapp")).unwrap();
    std::fs::remove_dir(&root).unwrap();
    assert_eq!(MISSING_RESULT.load(SeqCst), -5);
    assert_eq!(INVALID_RESULT.load(SeqCst), native::INVALID_APP);
    assert_eq!(LAUNCH_RESULT.load(SeqCst), native::UNSUPPORTED);
    assert!(!LAUNCH_MEMORY_FAILURE.load(SeqCst), "child validation exhausted the caller's heap");
    assert_eq!(end, kern::Ende::Normal, "a small caller must survive validating a larger EApp");
}
