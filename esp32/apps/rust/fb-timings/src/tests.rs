use super::*;
use core::ffi::c_void;
use esp32os_app::{Event, raw};
use std::sync::Mutex;

struct State {
    supported: bool,
    fail: Option<u32>,
    step: u32,
    methods: Vec<u32>,
    labels: Vec<String>,
}

impl State {
    const fn new() -> Self {
        Self { supported: true, fail: None, step: 0, methods: Vec::new(), labels: Vec::new() }
    }
}

static STATE: Mutex<State> = Mutex::new(State::new());
static TEST_LOCK: Mutex<()> = Mutex::new(());

unsafe extern "C" fn measure(method: u32, output: *mut FrameCopyTimings) -> i32 {
    let mut state = STATE.lock().unwrap();
    state.methods.push(method);
    if state.fail == Some(method) { return Error::IO.0; }
    unsafe { output.write(FrameCopyTimings {
        width: 800, height: 1280, bytes: 2_048_000, samples: 32, verified_copies: 34,
        copy_us: [1001, 2022, 3033], cache_us: [9, 10, 11], ready_us: [1010, 2032, 3044],
    }) };
    0
}

unsafe extern "C" fn sleep(milliseconds: u32) -> i32 {
    assert_eq!(milliseconds, 100);
    0
}
unsafe extern "C" fn now() -> u64 { 0 }

static BENCHMARK: raw::FrameCopyBenchmarkV1 = raw::FrameCopyBenchmarkV1 {
    version: 1, struct_size: core::mem::size_of::<raw::FrameCopyBenchmarkV1>() as u32, measure,
};
static CLOCK: raw::ClockV2 = raw::ClockV2 {
    version: 2, struct_size: core::mem::size_of::<raw::ClockV2>() as u32, monotonic_ns: now, sleep_ms: sleep,
};

unsafe extern "C" fn interface(id: u32, version: u32, output: *mut *const c_void) -> i32 {
    unsafe { output.write(core::ptr::null()) };
    let pointer = match (id, version) {
        (esp32os_app::CAP_FRAME_COPY_BENCHMARK, 1) if STATE.lock().unwrap().supported =>
            core::ptr::from_ref(&BENCHMARK).cast(),
        (esp32os_app::CAP_CLOCK, 2) => core::ptr::from_ref(&CLOCK).cast(),
        _ => return Error::UNSUPPORTED.0,
    };
    unsafe { output.write(pointer) };
    0
}

unsafe extern "C" fn event(timeout: u32, output: *mut Event) -> i32 {
    let value = if timeout == 0 { Event::default() } else {
        assert_eq!(timeout, WAIT_FOREVER);
        let mut state = STATE.lock().unwrap();
        state.step += 1;
        assert!(state.step <= 2, "app must handle Close");
        Event { kind: EVENT_BUTTON, value: if state.step == 1 { 2 } else { BUTTON_CLOSE }, ..Event::default() }
    };
    unsafe { output.write(value) };
    0
}
unsafe extern "C" fn label(_: i32, _: i32, _: u32, pointer: *const u8, length: u32) -> i32 {
    let value = core::str::from_utf8(unsafe { core::slice::from_raw_parts(pointer, length as usize) }).unwrap();
    STATE.lock().unwrap().labels.push(value.to_owned());
    0
}
unsafe extern "C" fn window(_: i32, _: i32, _: u32, _: u32, _: *const u8, _: u32) -> i32 { 0 }
unsafe extern "C" fn redraw(_: u32) -> i32 { 0 }
unsafe extern "C" fn rectangle(_: i32, _: i32, _: u32, _: u32, _: u32) -> i32 { 0 }
unsafe extern "C" fn button(_: i32, _: i32, _: u32, _: u32, _: u32, _: u32) -> i32 { 0 }
unsafe extern "C" fn read(_: *const u8, _: u32, _: u32, _: *mut u8, _: u32) -> i32 { Error::UNSUPPORTED.0 }
unsafe extern "C" fn write(_: *const u8, _: u32, _: *const u8, _: u32) -> i32 { Error::UNSUPPORTED.0 }
unsafe extern "C" fn allocate(_: u32) -> *mut c_void { core::ptr::null_mut() }
unsafe extern "C" fn free(_: *mut c_void) -> i32 { 0 }
unsafe extern "C" fn log(_: *const u8, _: u32) -> i32 { 0 }
unsafe extern "C" fn font_load(_: *const u8, _: u32, _: *mut *mut c_void) -> i32 { Error::UNSUPPORTED.0 }
unsafe extern "C" fn font_draw(_: *const c_void, _: i32, _: i32, _: u32, _: *const u8, _: u32) -> i32 { Error::UNSUPPORTED.0 }
unsafe extern "C" fn font_free(_: *mut c_void) {}

static API: raw::DiscoveryExtension = raw::DiscoveryExtension {
    font: raw::FontExtension {
        base: raw::Api {
            abi_version: esp32os_app::ABI_VERSION,
            struct_size: core::mem::size_of::<raw::DiscoveryExtension>() as u32,
            window, redraw, rectangle, text: label, button, event, file_read: read, file_write: write,
            alloc: allocate, free, log,
        },
        font_load, font_draw, font_free,
    },
    get_interface: interface,
};

fn exercise(supported: bool, fail: Option<u32>) -> State {
    let _guard = TEST_LOCK.lock().unwrap();
    *STATE.lock().unwrap() = State { supported, fail, ..State::new() };
    let app = unsafe { App::from_raw(&API.font.base) }.unwrap();
    assert_eq!(run(&app, ""), Ok(()));
    std::mem::replace(&mut *STATE.lock().unwrap(), State::new())
}

#[test]
fn measures_all_methods_and_displays_fresh_copy_cache_and_combined_statistics() {
    let state = exercise(true, None);
    assert_eq!(state.methods, [0, 1, 2, 3]);
    for text in ["1.001 / 2.022 / 3.033", "0.009 / 0.010 / 0.011", "1.010 / 2.032 / 3.044"] {
        assert!(state.labels.iter().any(|label| label == text), "{text}");
    }
    assert!(state.labels.iter().any(|label| label.contains("2048000 bytes") && label.contains("34 full copies verified")));
}

#[test]
fn unsupported_firmware_shows_requirements_without_running_measurements() {
    let state = exercise(false, None);
    assert!(state.methods.is_empty());
    assert!(state.labels.iter().any(|label| label.contains("Benchmark unavailable (-34)")));
}

#[test]
fn method_failure_is_visible_and_does_not_hide_other_methods() {
    let state = exercise(true, Some(2));
    assert_eq!(state.methods, [0, 1, 2, 3]);
    assert!(state.labels.iter().any(|label| label.contains("Error -9")));
    assert!(state.labels.iter().any(|label| label == "1.010 / 2.032 / 3.044"));
}
