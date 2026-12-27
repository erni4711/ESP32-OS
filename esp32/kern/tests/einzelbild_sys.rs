use kern::{KernAlloc, ProgrammEintrag, fenster, grafik::Puffer, native, sys};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;
static STEP: AtomicU32 = AtomicU32::new(0);

fn panel() {
    sys::fenster(7, 5, 0x01000000, 0, Some("panel"));
    sys::einzelbild_anmelden().unwrap();
    unsafe {
        let mut table = core::ptr::null();
        assert_eq!((native::API.get_interface)(native::CAP_RGB565, 2, &mut table), 0);
        let rgb = &*table.cast::<native::Rgb565InterfaceV2>();
        assert_eq!((native::API.get_interface)(native::CAP_IMAGE_BUFFER, 1, &mut table), 0);
        let images = &*table.cast::<native::ImageBufferInterface>();
        let buffer = (images.allocate)(96);
        assert!(!buffer.is_null());
        assert_eq!((rgb.present)(8, 6, buffer.cast(), 96, 0, 0, 8, 6), native::UNSUPPORTED);
        assert_eq!((images.release)(buffer), 0);
    }
    STEP.store(1, Ordering::SeqCst);
    while STEP.load(Ordering::SeqCst) != 2 { sys::warte_ereignis_max(1); }
    sys::pixel(1, 2, 0xff0000);
    STEP.store(3, Ordering::SeqCst);
    while STEP.load(Ordering::SeqCst) != 4 { sys::warte_ereignis_max(1); }
}

static PROGRAMS: &[ProgrammEintrag] = &[
    ProgrammEintrag { name: "panel-test", heap_kb: 256, bild_kb: 0, stapel_kb: 128, start: panel },
];

fn wait_for(step: u32) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while STEP.load(Ordering::SeqCst) != step {
        assert!(Instant::now() < deadline, "timed out waiting for {step}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn angemeldetes_fenster_zeichnet_ohne_erneute_komposition() {
    kern::init(&kern::PC, PROGRAMS);
    fenster::bildschirm(8, 6);
    let mut pixels = vec![0u16; 8 * 6];
    // SAFETY: pixels stays alive, and all access while the guard is installed
    // happens inside einzelbild_ausgeben or kernel drawing under the world lock.
    let guard = unsafe { fenster::einzelbild_installieren(pixels.as_mut_ptr(), pixels.len(), false) }.unwrap();
    let pid = kern::starte_name("panel-test").unwrap();
    wait_for(1);
    let mut strip = Puffer::neu(8, 2, 0);
    assert_eq!(sys::einzelbild_ausgeben(&mut strip, false, |y, source, target| {
        for row in 0..source.h {
            for x in 0..8 {
                target[(7 - x) * 6 + y + row] = source.px[row * 8 + x];
            }
        }
        Ok::<(), ()>(())
    }, |_| Ok(())), Ok(true));
    STEP.store(2, Ordering::SeqCst);
    wait_for(3);
    assert_eq!(sys::einzelbild_aufrufe(), 1);
    let mut composed = false;
    assert_eq!(sys::einzelbild_ausgeben(&mut strip, false, |_, _, _| {
        composed = true;
        Ok::<(), ()>(())
    }, |target| {
        assert_eq!(target[(7 - 1) * 6 + 2], kern::grafik::zu565(0xff0000));
        Ok(())
    }), Ok(true));
    assert!(!composed, "a panel-only update must not recompose the screen");
    STEP.store(4, Ordering::SeqCst);
    kern::beende(pid);
    drop(guard);
}
