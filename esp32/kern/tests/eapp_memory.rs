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

#[cfg(all(feature = "hati-memory-stats", not(feature = "native-global-heap")))]
#[test]
fn heap_peak_excludes_stack_blocks_and_tracks_reallocation() {
    let mut region = vec![0u64; 128 * KB / 8];
    let heap = unsafe { &*Heap::anlegen(region.as_mut_ptr().cast(), 128 * KB) };
    let first = heap.alloc(KB, 16);
    let before_stack = heap.heap_belegt();
    let stack = unsafe { prozess::stapel_holen(0, heap, 32 * KB) };
    assert!(!first.is_null() && !stack.is_null());
    assert_eq!(heap.heap_belegt(), before_stack);
    assert_eq!(heap.heap_spitze(), before_stack);
    let second = heap.alloc(2 * KB, 8);
    let both = heap.heap_belegt();
    assert!(both >= before_stack + 2 * KB);
    assert_eq!(heap.heap_spitze(), both);
    assert!(unsafe { prozess::stapel_frei(heap, stack) });
    assert_eq!(heap.heap_belegt(), both);
    assert!(unsafe { heap.free(second) });
    assert_eq!(heap.heap_belegt(), before_stack);
    assert_eq!(heap.heap_spitze(), both);
    assert!(unsafe { heap.vergroessern(first, 4 * KB) });
    assert!(heap.heap_belegt() >= 4 * KB);
    assert_eq!(heap.heap_spitze(), both.max(heap.heap_belegt()));
    assert!(unsafe { heap.free(first) });
    assert_eq!(heap.heap_belegt(), 0);
}

#[cfg(all(feature = "hati-memory-stats", not(feature = "native-global-heap")))]
#[test]
fn heap_peak_includes_temporary_blocks_during_shrink() {
    let mut region = vec![0u64; 128 * KB / 8];
    let heap = unsafe { &*Heap::anlegen(region.as_mut_ptr().cast(), 128 * KB) };
    let block = heap.alloc(8 * KB, 16);
    assert!(!block.is_null());
    let initial = heap.heap_belegt();
    let shrunk = unsafe { heap.verkleinern(block, 4 * KB) };
    assert!(heap.heap_spitze() >= initial + 4 * KB);
    assert!(unsafe { heap.free(shrunk) });
    assert_eq!(heap.heap_belegt(), 0);
}

#[cfg(all(feature = "hati-memory-stats", not(feature = "native-global-heap")))]
#[test]
fn heap_accounting_remains_consistent_during_concurrent_stack_changes() {
    let mut region = vec![0u64; 512 * KB / 8];
    let heap = unsafe { &*Heap::anlegen(region.as_mut_ptr().cast(), 512 * KB) };
    std::thread::scope(|scope| {
        scope.spawn(|| {
            for _ in 0..500 {
                let stack = unsafe { prozess::stapel_holen(0, heap, 16 * KB) };
                assert!(!stack.is_null());
                assert!(unsafe { prozess::stapel_frei(heap, stack) });
            }
        });
        scope.spawn(|| {
            for _ in 0..500 {
                let block = heap.alloc(KB, 16);
                assert!(!block.is_null());
                assert!(unsafe { heap.free(block) });
            }
        });
    });
    assert_eq!(heap.belegt(), 0);
    assert_eq!(heap.heap_belegt(), 0);
    assert!(heap.heap_spitze() >= KB && heap.heap_spitze() < 2 * KB);
}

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
    #[cfg(feature = "hati-memory-stats")]
    {
        let mut process_table: *const c_void = core::ptr::null();
        assert_eq!(unsafe { (native::API.get_interface)(native::CAP_PROCESS, 3, &mut process_table) }, 0);
        let process = unsafe { &*process_table.cast::<native::ProcessInterfaceV3>() };
        assert_eq!(unsafe { (process.memory)(core::ptr::null_mut()) }, native::INVALID_APP);
        kern::grafik::TEST_SYSTEM_GESAMT.store(7 * 1024 * KB, SeqCst);
        kern::netz::TEST_INTERN_FREI.store(256 * KB, SeqCst);
        let mut memory = native::ProcessMemory::default();
        assert_eq!(unsafe { (process.memory)(&mut memory) }, 0);
        assert_eq!(memory.system_psram_free_bytes, 7 * 1024 * KB as u32);
        assert_eq!(memory.system_internal_free_bytes, 256 * KB as u32);
        assert_eq!(memory.private_heap_reserve_uses, kern::sys::notreserve_benutzt() as u32);
        assert_eq!(memory.websocket_receive_current_bytes, 0);
        assert_eq!(memory.websocket_receive_peak_bytes, 0);
        assert_eq!(memory.stack_bytes, 48 * KB as u32);
        assert!(memory.current_bytes >= 8 * KB as u32);
        assert!(memory.peak_bytes >= memory.current_bytes + 20 * KB as u32);
        assert!(memory.private_heap_current_bytes >= 8 * KB as u32);
        assert!(memory.private_heap_peak_bytes >= memory.private_heap_current_bytes + 20 * KB as u32);
        assert!(memory.current_bytes >= memory.stack_bytes);
        assert!(memory.private_heap_current_bytes > memory.current_bytes - memory.stack_bytes);
        assert!(memory.private_heap_current_bytes < memory.current_bytes);
        assert_eq!(memory.global_heap, 0);
        let sdk = unsafe { esp32os_app::App::from_raw(core::ptr::from_ref(&native::API).cast()) }.unwrap();
        let sdk_memory = sdk.process().unwrap().memory().unwrap();
        assert_eq!(sdk_memory.current_bytes, memory.current_bytes);
        assert_eq!(sdk_memory.peak_bytes, memory.peak_bytes);
        assert_eq!(sdk_memory.stack_bytes, memory.stack_bytes);
        assert_eq!(sdk_memory.global_heap, memory.global_heap);
        assert_eq!(sdk_memory.private_heap_current_bytes, memory.private_heap_current_bytes);
        assert_eq!(sdk_memory.private_heap_peak_bytes, memory.private_heap_peak_bytes);
        assert_eq!(sdk_memory.system_psram_free_bytes, memory.system_psram_free_bytes);
        assert_eq!(sdk_memory.system_internal_free_bytes, memory.system_internal_free_bytes);
        assert_eq!(sdk_memory.private_heap_reserve_uses, memory.private_heap_reserve_uses);
        assert_eq!(sdk_memory.websocket_receive_current_bytes, memory.websocket_receive_current_bytes);
        assert_eq!(sdk_memory.websocket_receive_peak_bytes, memory.websocket_receive_peak_bytes);
        assert!(sys::notreserve_anlegen(KB));
        let deadline = Instant::now() + Duration::from_secs(5);
        let heap_address = loop {
            if let Some(address) = STACKS.lock().unwrap().first().map(|stack| stack.2) {
                break address;
            }
            assert!(Instant::now() < deadline, "waiting for process heap");
            std::thread::yield_now();
        };
        assert!(unsafe { &*(heap_address as *const Heap) }.notreserve_freigeben());
        assert_eq!(sdk.process().unwrap().memory().unwrap().private_heap_reserve_uses, 1);
        kern::grafik::TEST_SYSTEM_GESAMT.store(usize::MAX, SeqCst);
        kern::netz::TEST_INTERN_FREI.store(usize::MAX, SeqCst);
    }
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
    let sdk = unsafe { esp32os_app::App::from_raw(core::ptr::from_ref(&native::API).cast()) }.unwrap();
    let mut process_v4 = core::ptr::null();
    assert_eq!(unsafe { (native::API.get_interface)(native::CAP_PROCESS, 4, &mut process_v4) }, 0);
    let process_v4 = unsafe { &*process_v4.cast::<native::ProcessInterfaceV4>() };
    assert_eq!(process_v4.base.base.version, 4);
    assert_eq!(process_v4.base.base.struct_size as usize, core::mem::size_of::<native::ProcessInterfaceV4>());
    #[cfg(feature = "hati-memory-stats")]
    assert_eq!(sdk.process().unwrap().memory(), Err(esp32os_app::Error::INVALID));
    #[cfg(not(feature = "hati-memory-stats"))]
    assert_eq!(sdk.process().unwrap().memory(), Err(esp32os_app::Error::UNSUPPORTED));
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
