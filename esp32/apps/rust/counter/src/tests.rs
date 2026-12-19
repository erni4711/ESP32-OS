use super::*;
use core::ffi::c_void;
use esp32os_app::{Event, raw::Api};
use std::sync::Mutex;

struct State {
    saved: Option<[u8; 4]>,
    read_size: i32,
    save_result: i32,
    window_result: i32,
    event_result: i32,
    step: u32,
    frames: u32,
    numbers: Vec<u32>,
    statuses: Vec<String>,
}

impl State {
    const fn new() -> Self {
        Self {
            saved: None,
            read_size: 4,
            save_result: 4,
            window_result: 0,
            event_result: 0,
            step: 0,
            frames: 0,
            numbers: Vec::new(),
            statuses: Vec::new(),
        }
    }
}

static STATE: Mutex<State> = Mutex::new(State::new());
static TEST_LOCK: Mutex<()> = Mutex::new(());

unsafe fn string<'a>(pointer: *const u8, len: u32) -> &'a str {
    std::str::from_utf8(unsafe { core::slice::from_raw_parts(pointer, len as usize) }).unwrap()
}

unsafe extern "C" fn window(x: i32, y: i32, w: u32, h: u32, title: *const u8, len: u32) -> i32 {
    assert_eq!((x, y, w, h), (24, 12, 380, 260));
    assert_eq!(unsafe { string(title, len) }, "Rust counter");
    STATE.lock().unwrap().window_result
}

unsafe extern "C" fn redraw(begin: u32) -> i32 {
    if begin == 0 {
        STATE.lock().unwrap().frames += 1;
    }
    0
}

unsafe extern "C" fn text(x: i32, y: i32, _color: u32, value: *const u8, len: u32) -> i32 {
    let value = unsafe { string(value, len) };
    let mut state = STATE.lock().unwrap();
    if (x, y) == (14, 46) {
        state.numbers.push(value.parse().unwrap());
    }
    if (x, y) == (14, 148) {
        state.statuses.push(value.to_owned());
    }
    0
}

unsafe extern "C" fn button(_x: i32, _y: i32, w: u32, h: u32, id: u32, _color: u32) -> i32 {
    assert_eq!((w, h), (148, 48));
    assert!(matches!(id, 2 | 3));
    0
}

unsafe extern "C" fn event(timeout: u32, output: *mut Event) -> i32 {
    assert_eq!(timeout, WAIT_FOREVER);
    let mut state = STATE.lock().unwrap();
    if state.event_result < 0 {
        return state.event_result;
    }
    state.step += 1;
    let value = match state.step {
        1 => 2,
        2 => 3,
        3 => BUTTON_CLOSE,
        _ => panic!("missing Close handling"),
    };
    unsafe {
        output.write(Event { kind: EVENT_BUTTON, value, ..Event::default() });
    }
    0
}

unsafe extern "C" fn read_file(name: *const u8, len: u32, offset: u32, buffer: *mut u8, capacity: u32) -> i32 {
    assert_eq!(unsafe { string(name, len) }, "count.bin");
    assert_eq!((offset, capacity), (0, 4));
    let state = STATE.lock().unwrap();
    if state.read_size < 0 {
        return state.read_size;
    }
    let Some(bytes) = state.saved else { return Error::NOT_FOUND.0 };
    let count = (state.read_size as usize).min(capacity as usize);
    unsafe {
        core::ptr::copy_nonoverlapping(bytes.as_ptr(), buffer, count);
    }
    state.read_size
}

unsafe extern "C" fn write_file(name: *const u8, len: u32, buffer: *const u8, size: u32) -> i32 {
    assert_eq!(unsafe { string(name, len) }, "count.bin");
    assert_eq!(size, 4);
    let mut state = STATE.lock().unwrap();
    if state.save_result == 4 {
        let mut bytes = [0; 4];
        unsafe {
            core::ptr::copy_nonoverlapping(buffer, bytes.as_mut_ptr(), 4);
        }
        state.saved = Some(bytes);
    }
    state.save_result
}

unsafe extern "C" fn rectangle(_: i32, _: i32, _: u32, _: u32, _: u32) -> i32 {
    0
}
unsafe extern "C" fn alloc(_: u32) -> *mut c_void {
    core::ptr::null_mut()
}
unsafe extern "C" fn free(_: *mut c_void) -> i32 {
    0
}
unsafe extern "C" fn log(_: *const u8, _: u32) -> i32 {
    0
}

fn api() -> Api {
    Api {
        abi_version: esp32os_app::ABI_VERSION,
        struct_size: core::mem::size_of::<Api>() as u32,
        window,
        redraw,
        rectangle,
        text,
        button,
        event,
        file_read: read_file,
        file_write: write_file,
        alloc,
        free,
        log,
    }
}

fn launch(api: &Api) -> i32 {
    STATE.lock().unwrap().step = 0;
    unsafe { esp32os_app_main(api, core::ptr::null(), 0) }
}

#[test]
fn counter_gui_persistence_and_recoverable_storage_errors() {
    let _guard = TEST_LOCK.lock().unwrap();
    *STATE.lock().unwrap() = State::new();
    let api = api();
    for expected in [1u32, 2] {
        assert_eq!(launch(&api), 0);
        assert_eq!(STATE.lock().unwrap().saved, Some(expected.to_le_bytes()));
    }
    assert_eq!(STATE.lock().unwrap().frames, 6);
    STATE.lock().unwrap().save_result = -9;
    assert_eq!(launch(&api), 0);
    {
        let state = STATE.lock().unwrap();
        assert_eq!(state.saved, Some(2u32.to_le_bytes()));
        assert_eq!(state.numbers.last(), Some(&3));
        assert_eq!(state.statuses.last().unwrap(), "Save failed - check storage");
    }
    STATE.lock().unwrap().save_result = 2;
    assert_eq!(launch(&api), 0);
    assert_eq!(STATE.lock().unwrap().statuses.last().unwrap(), "Save failed - check storage");

    STATE.lock().unwrap().read_size = 2;
    assert_eq!(launch(&api), 0);
    assert!(STATE.lock().unwrap().statuses.iter().any(|status| status == "Saved count is incomplete"));
    STATE.lock().unwrap().read_size = -9;
    assert_eq!(launch(&api), 0);
    assert!(STATE.lock().unwrap().statuses.iter().any(|status| status == "Could not read saved count"));

    *STATE.lock().unwrap() = State { saved: Some(u32::MAX.to_le_bytes()), ..State::new() };
    assert_eq!(launch(&api), 0);
    let state = STATE.lock().unwrap();
    assert_eq!(state.numbers, [u32::MAX, 0, 0]);
    assert_eq!(state.saved, Some(0u32.to_le_bytes()));
}

#[test]
fn entry_rejects_invalid_interface_and_arguments_before_calling_app() {
    let _guard = TEST_LOCK.lock().unwrap();
    let mut api = api();
    assert_eq!(unsafe { esp32os_app_main(core::ptr::null(), core::ptr::null(), 0) }, Error::INVALID.0);
    api.abi_version += 1;
    assert_eq!(launch(&api), Error::INVALID.0);
    api.abi_version = esp32os_app::ABI_VERSION;
    api.struct_size -= 1;
    assert_eq!(launch(&api), Error::INVALID.0);

    #[repr(C, align(8))]
    struct Header([u32; 2]);
    let short = Header([esp32os_app::ABI_VERSION, 8]);
    assert!(matches!(unsafe { App::from_raw(core::ptr::from_ref(&short).cast()) }, Err(Error::INVALID)));

    let api = self::api();
    assert_eq!(unsafe { esp32os_app_main(&api, core::ptr::null(), 1) }, Error::INVALID.0);
    assert_eq!(unsafe { esp32os_app_main(&api, [0xFF].as_ptr(), 1) }, Error::INVALID.0);
    fn arguments(_app: &App<'_>, arguments: &str) -> Result<()> {
        assert_eq!(arguments, "hello");
        Err(Error::IO)
    }
    assert_eq!(unsafe { esp32os_app::start(&api, b"hello".as_ptr(), 5, arguments) }, Error::IO.0);
}

#[test]
fn sdk_propagates_host_failures_and_rejects_impossible_io_counts() {
    let _guard = TEST_LOCK.lock().unwrap();
    let api = api();
    *STATE.lock().unwrap() = State { window_result: -30, ..State::new() };
    assert_eq!(launch(&api), -30);
    *STATE.lock().unwrap() = State { event_result: -9, ..State::new() };
    assert_eq!(launch(&api), -9);
    *STATE.lock().unwrap() = State { saved: Some([0; 4]), read_size: 5, ..State::new() };
    let app = unsafe { App::from_raw(&api) }.unwrap();
    assert_eq!(app.file_read("count.bin", 0, &mut [0; 4]), Err(Error::INVALID));
    STATE.lock().unwrap().save_result = 5;
    assert_eq!(app.file_write("count.bin", &[0; 4]), Err(Error::INVALID));
}
