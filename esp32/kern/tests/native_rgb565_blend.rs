use core::ffi::c_void;
use kern::{KernAlloc, ProgrammEintrag, fenster, native, sys};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

#[global_allocator]
static ALLOCATOR: KernAlloc = KernAlloc;
static PHASE: AtomicU32 = AtomicU32::new(0);

fn wait_phase(phase: u32) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while PHASE.load(Ordering::SeqCst) != phase {
        assert!(Instant::now() < deadline, "timed out waiting for phase {phase}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn panel() {
    sys::fenster(7, 5, 0x01000000, 0, Some("blend"));
    let mut table: *const c_void = core::ptr::null();
    unsafe {
        assert_eq!((native::API.get_interface)(native::CAP_RGB565, 3, &mut table), 0);
        let rgb = &*table.cast::<native::Rgb565InterfaceV3>();
        assert_eq!(rgb.base.base.version, 3);
        for iteration in 0..2 {
            if iteration != 0 { wait_phase(2); }
            sys::rechteck(8, 6, 0x0000ff);
            let mask = [255u8, 128, 0, 0, 128, 255];
            let mut request = native::Rgb565Blend {
                x: 2, y: 1, width: 3, height: 2, format: 0, color: 0xf800, opacity: 128,
                pixels: core::ptr::null(), pixels_length: 0, pixels_stride: 0,
                mask: mask.as_ptr(), mask_length: mask.len() as u32, mask_stride: 3,
            };
            assert_eq!((rgb.blend)(&request), 0);
            request.mask_length = 5;
            assert_eq!((rgb.blend)(&request), -33);
            request.mask_length = 6;
            request.opacity = 256;
            assert_eq!((rgb.blend)(&request), -33);
            let image = [0x00u8, 0xf8, 0xe0, 0x07];
            request = native::Rgb565Blend {
                x: 5, y: 1, width: 2, height: 1, format: 1, color: 0, opacity: 255,
                pixels: image.as_ptr(), pixels_length: image.len() as u32, pixels_stride: 4,
                mask: core::ptr::null(), mask_length: 0, mask_stride: 0,
            };
            assert_eq!((rgb.blend)(&request), 0);
            request.pixels_stride = 3;
            assert_eq!((rgb.blend)(&request), -33);
            let xrgb = [0x45u8, 0xa2, 0xe7, 0].repeat(4);
            let xrgb_mask = [0u8, 3, 128, 255];
            request = native::Rgb565Blend {
                x: 0, y: 3, width: 4, height: 1, format: 2, color: 0, opacity: 255,
                pixels: xrgb.as_ptr(), pixels_length: xrgb.len() as u32, pixels_stride: 16,
                mask: xrgb_mask.as_ptr(), mask_length: xrgb_mask.len() as u32, mask_stride: 4,
            };
            assert_eq!((rgb.blend)(&request), 0);
            request.pixels_length = 15;
            assert_eq!((rgb.blend)(&request), -33);
            PHASE.store(if iteration == 0 { 1 } else { 3 }, Ordering::SeqCst);
        }
    }
    wait_phase(4);
}

static PROGRAMS: &[ProgrammEintrag] = &[
    ProgrammEintrag { name: "blend-test", heap_kb: 128, bild_kb: 0, stapel_kb: 64, start: panel },
];

#[test]
fn blend_is_clipped_and_applied_to_both_rotated_targets() {
    kern::init(&kern::PC, PROGRAMS);
    fenster::bildschirm(8, 6);
    fenster::mit_welt(|world| world.direkt_redraw_einschalten(0));
    let mut pixels = vec![0u16; 48];
    let mut pid = None;
    for (iteration, flip) in [false, true].into_iter().enumerate() {
        fenster::mit_direkt_ziel(&mut pixels, flip, |_| {
            if iteration == 0 {
                pid = Some(kern::starte_name("blend-test").unwrap());
            } else {
                PHASE.store(2, Ordering::SeqCst);
            }
            wait_phase(if iteration == 0 { 1 } else { 3 });
        }).unwrap();
        for y in 0..6 {
            for x in 0..8 {
                let expected = match (x, y) {
                    (2, 1) | (4, 2) => kern::grafik::mischen565(0x001f, 0xf800, 16),
                    (3, 1) | (3, 2) => kern::grafik::mischen565(0x001f, 0xf800, 8),
                    (5, 1) => 0xf800,
                    (6, 1) => 0x07e0,
                    (1, 3) => 0x001e,
                    (2, 3) => 0x7293,
                    (3, 3) => 0xe508,
                    _ => 0x001f,
                };
                let index = if flip { x * 6 + 5 - y } else { (7 - x) * 6 + y };
                assert_eq!(pixels[index], expected, "flip={flip}, x={x}, y={y}");
            }
        }
    }
    PHASE.store(4, Ordering::SeqCst);
    kern::beende(pid.unwrap());
}
