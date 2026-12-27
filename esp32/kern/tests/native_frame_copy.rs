use core::ffi::c_void;
use kern::{KernAlloc, ProgrammEintrag, fenster, native, native_frame_copy::{self, Timings}, sys};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[global_allocator]
static ALLOCATOR: KernAlloc = KernAlloc;
static DONE: AtomicBool = AtomicBool::new(false);

fn runner(method: u32) -> Result<Timings, i32> {
    assert!(fenster::fensterpuffer().0 >= 8 * 6 * 2, "retained RGB565 window storage remains available");
    if method == 2 { return Err(-9); }
    Ok(Timings { samples: 32, verified_copies: 34, copy_us: [4, 5, 6], ..Timings::default() })
}

fn panel() {
    sys::fenster(7, 5, 0x01000000, 0, Some("timings"));
    let mut table: *const c_void = core::ptr::null();
    unsafe {
        assert_eq!((native::API.get_interface)(native::CAP_FRAME_COPY_BENCHMARK, 1, &mut table), 0);
        let benchmark = &*table.cast::<native::FrameCopyBenchmarkInterface>();
        let mut output = Timings::default();
        assert_eq!((benchmark.measure)(4, &mut output), native::INVALID_APP);
        assert_eq!((benchmark.measure)(0, core::ptr::null_mut()), native::INVALID_APP);
        assert_eq!((benchmark.measure)(0, &mut output), 0);
        assert_eq!(output, runner(0).unwrap());
        assert_eq!((benchmark.measure)(2, &mut output), -9);
        assert_eq!(output, runner(0).unwrap(), "failure must not publish incomplete timing data");
    }
    DONE.store(true, Ordering::SeqCst);
}

static PROGRAMS: &[ProgrammEintrag] = &[
    ProgrammEintrag { name: "frame-copy-test", heap_kb: 128, bild_kb: 0, stapel_kb: 64, start: panel },
];

#[test]
fn optional_benchmark_discovery_and_process_owned_calls_preserve_error_contract() {
    kern::init(&kern::PC, PROGRAMS);
    fenster::bildschirm(8, 6);
    let mut table: *const c_void = core::ptr::null();
    unsafe {
        assert_eq!((native::API.get_interface)(native::CAP_FRAME_COPY_BENCHMARK, 1, &mut table), native::UNSUPPORTED);
        assert!(table.is_null());
        assert!(native_frame_copy::register(runner));
        assert_eq!((native::API.get_interface)(native::CAP_FRAME_COPY_BENCHMARK, 2, &mut table), native::UNSUPPORTED);
        assert!(table.is_null());
        assert_eq!((native::API.get_interface)(native::CAP_FRAME_COPY_BENCHMARK, 1, &mut table), 0);
        let benchmark = &*table.cast::<native::FrameCopyBenchmarkInterface>();
        assert_eq!((benchmark.measure)(0, &mut Timings::default()), native::INVALID_APP, "requires calling process");
    }
    let pid = kern::starte_name("frame-copy-test").unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !DONE.load(Ordering::SeqCst) {
        assert!(Instant::now() < deadline, "benchmark app did not finish");
        std::thread::sleep(Duration::from_millis(1));
    }
    kern::beende(pid);
}
