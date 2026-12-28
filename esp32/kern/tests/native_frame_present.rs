use core::ffi::c_void;
use kern::{KernAlloc, ProgrammEintrag, fenster, native, sys};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

#[global_allocator]
static ALLOCATOR: KernAlloc = KernAlloc;
static PHASE: AtomicU32 = AtomicU32::new(0);

#[test]
fn physical_leases_bind_owner_generation_and_require_quiescent_exit() {
    use kern::native_scanout::Session;
    let mut session = Session::default();
    session.enter(2).unwrap();
    assert_eq!(session.enter(3), Err(-35));
    assert!(session.acquire(3, 0x1000).is_err());
    assert!(session.acquire(2, 3).is_err());
    let first = session.acquire(2, 0x1000).unwrap();
    assert_eq!(session.acquire(2, 0x2000).unwrap_err(), -35);
    assert_eq!(session.leave(2), Err(-35));
    assert!(session.complete(3, first).is_err());
    session.complete(2, first).unwrap();
    assert!(session.complete(2, first).is_err());
    session.leave(2).unwrap();
    session.enter(3).unwrap();
    let next = session.acquire(3, 0x2000).unwrap();
    assert_ne!(first.generation, next.generation);
    assert!(session.complete(3, first).is_err());
    session.writer_stopped(2);
    assert_eq!(session.leave(3), Err(-35));
    session.writer_stopped(3);
    session.leave(3).unwrap();
}

fn wait_phase(phase: u32) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while PHASE.load(Ordering::SeqCst) != phase {
        assert!(Instant::now() < deadline, "timed out waiting for phase {phase}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn panel() {
    sys::fenster(7, 5, 0x01000000, 0, Some("frame"));
    fenster::mit_welt(|world| {
        let slot = world.slot_von(kern::eigene_tid().unwrap()).unwrap();
        let window = world.slots[slot].as_ref().unwrap().fenster.as_ref().unwrap();
        assert_eq!((window.w, window.h), (8, 6));
        let retained = window.bild();
        assert_eq!((retained.w, retained.h, retained.px.len(), retained.mass),
            (0, 0, 0, kern::mass::Mass::EINS), "direct scanout has no retained window pixel buffer");
    });
    let mut table: *const c_void = core::ptr::null();
    unsafe {
        assert_eq!((native::API.get_interface)(native::CAP_RGB565, 1, &mut table), 0);
        assert_eq!((*table.cast::<native::Rgb565Interface>()).version, 1);
        assert_eq!((native::API.get_interface)(native::CAP_RGB565, 2, &mut table), 0);
        let rgb = &*table.cast::<native::Rgb565InterfaceV2>();
        assert_eq!((native::API.get_interface)(native::CAP_IMAGE_BUFFER, 1, &mut table), 0);
        let images = &*table.cast::<native::ImageBufferInterface>();
        let buffer = (images.allocate)(96).cast::<u8>();
        assert!(!buffer.is_null());
        let unregistered = [0u8; 96];
        assert_eq!((rgb.present)(8, 6, unregistered.as_ptr(), 96, 0, 0, 8, 6), -33);
        assert_eq!((rgb.present)(8, 6, buffer, 94, 0, 0, 8, 6), -33);
        assert_eq!((rgb.present)(8, 6, buffer, 96, 7, 0, 2, 6), -33);
        assert_eq!((rgb.present)(6, 8, buffer, 96, 0, 0, 6, 8), -33);
        for pixel in core::slice::from_raw_parts_mut(buffer.cast::<u16>(), 48) {
            *pixel = 0x07e0;
        }
        sys::zeichnen_messung_nehmen();
        assert_eq!((rgb.present)(8, 6, buffer, 96, 0, 0, 8, 6), 0);
        for pixel in core::slice::from_raw_parts_mut(buffer.cast::<u16>(), 48) {
            *pixel = 0x001f;
        }
        assert_eq!((rgb.present)(8, 6, buffer, 96, 2, 1, 3, 2), 0);
        assert_eq!(sys::zeichnen_messung_nehmen().2, 2, "one drawing operation per completed frame");
        assert_eq!((images.release)(buffer.cast()), 0);
        assert_eq!((rgb.present)(8, 6, buffer, 96, 0, 0, 8, 6), -33);
    }
    PHASE.store(1, Ordering::SeqCst);
    wait_phase(2);
    let mut table: *const c_void = core::ptr::null();
    unsafe {
        assert_eq!((native::API.get_interface)(native::CAP_PROCESS, 2, &mut table), 0);
        let process = &*table.cast::<native::ProcessInterfaceV2>();
        assert_eq!((process.close_window)(), 0);
        assert_eq!((process.close_window)(), 0);
    }
    PHASE.store(3, Ordering::SeqCst);
    wait_phase(4);
    sys::fenster(7, 5, 0x01000000, 0, Some("next client"));
    PHASE.store(5, Ordering::SeqCst);
    wait_phase(6);
}

static PROGRAMS: &[ProgrammEintrag] = &[
    ProgrammEintrag { name: "frame-test", heap_kb: 128, bild_kb: 0, stapel_kb: 64, start: panel },
];

#[test]
fn completed_frames_commit_once_and_preserve_pixels_outside_dirty_region() {
    kern::init(&kern::PC, PROGRAMS);
    fenster::bildschirm(8, 6);
    fenster::mit_welt(|world| world.direkt_redraw_einschalten(0));
    let mut pixels = vec![0u16; 8 * 6];
    let pid = fenster::mit_direkt_ziel(&mut pixels, false, |_| {
        let pid = kern::starte_name("frame-test").unwrap();
        wait_phase(1);
        pid
    }).unwrap();
    for y in 0..6 {
        for x in 0..8 {
            assert_eq!(pixels[(7 - x) * 6 + y],
                if (2..5).contains(&x) && (1..3).contains(&y) { 0x001f } else { 0x07e0 });
        }
    }
    PHASE.store(2, Ordering::SeqCst);
    wait_phase(3);
    let (window_remains, process_remains) = fenster::mit_welt(|world| (
        world.fenster_liste().iter().any(|entry| entry.pid == pid),
        world.slots.iter().flatten().any(|entry| entry.pid == pid),
    ));
    let reopened = fenster::mit_direkt_ziel(&mut pixels, false, |_| {
        PHASE.store(4, Ordering::SeqCst);
        wait_phase(5);
        fenster::mit_welt(|world| world.fenster_liste().iter()
            .any(|entry| entry.pid == pid && entry.titel == "next client"))
    }).unwrap();
    PHASE.store(6, Ordering::SeqCst);
    kern::beende(pid);
    assert!(!window_remains, "idle LVGL host must not leave the client's last frame over the OS desktop");
    assert!(process_remains, "closing the host window must not terminate the shared service");
    assert!(reopened, "the running shared host must be able to open the next client's window");
}
