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

#[test]
fn opt_in_allocator_uses_process_heap_and_preserves_alignment() {
    use core::alloc::{GlobalAlloc, Layout};
    use std::sync::atomic::{AtomicUsize, Ordering};

    static LIVE: AtomicUsize = AtomicUsize::new(0);
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    unsafe extern "C" fn host_alloc(size: u32) -> *mut c_void {
        CALLS.fetch_add(1, Ordering::SeqCst);
        if size > 8192 {
            return core::ptr::null_mut();
        }
        let layout = Layout::from_size_align(8192, 8).unwrap();
        let pointer = unsafe { std::alloc::alloc(layout) };
        if !pointer.is_null() {
            LIVE.fetch_add(1, Ordering::SeqCst);
        }
        pointer.cast()
    }
    unsafe extern "C" fn host_free(pointer: *mut c_void) -> i32 {
        unsafe { std::alloc::dealloc(pointer.cast(), Layout::from_size_align(8192, 8).unwrap()) };
        LIVE.fetch_sub(1, Ordering::SeqCst);
        0
    }

    let allocator = esp32os_app::AppAllocator::new();
    let layout = Layout::from_size_align(37, 256).unwrap();
    assert!(unsafe { allocator.alloc(layout) }.is_null());
    let mut api = self::api();
    api.alloc = host_alloc;
    api.free = host_free;
    let app = unsafe { App::from_raw(&api) }.unwrap();
    unsafe { allocator.initialize(&app) }.unwrap();
    unsafe { allocator.initialize(&app) }.unwrap();

    for alignment in [1, 2, 8, 16, 256, 4096] {
        let layout = Layout::from_size_align(37, alignment).unwrap();
        let pointer = unsafe { allocator.alloc(layout) };
        assert!(!pointer.is_null());
        assert_eq!(pointer as usize % alignment, 0);
        unsafe {
            pointer.write_bytes(0xa5, layout.size());
            allocator.dealloc(pointer, layout);
        }
    }
    assert_eq!(LIVE.load(Ordering::SeqCst), 0);
    assert!(unsafe { allocator.alloc(Layout::from_size_align(8192, 16).unwrap()) }.is_null());
    #[cfg(target_pointer_width = "64")]
    {
        let calls = CALLS.load(Ordering::SeqCst);
        let too_large = Layout::from_size_align(u32::MAX as usize, 8).unwrap();
        assert!(unsafe { allocator.alloc(too_large) }.is_null());
        assert_eq!(CALLS.load(Ordering::SeqCst), calls);
    }
    let other = self::api();
    let other_app = unsafe { App::from_raw(&other) }.unwrap();
    assert_eq!(unsafe { allocator.initialize(&other_app) }, Err(Error::INVALID));
}

#[test]
fn optional_interfaces_are_size_checked_and_fonts_are_released() {
    use esp32os_app::raw::{
        AtomicStorageV1, AuthenticatedGetV1, ClockV1, ClockV2, DeviceV1, DiscoveryExtension, FontExtension, FontInfo,
        FontMetricsV1, IpcMessage, IpcV1, IpcV2, NamedSettingsV1, NamedStorageV1, ProcessV1, Rgb565V1, TextWebSocketV1,
        WallClockV1,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    static RELEASES: AtomicUsize = AtomicUsize::new(0);
    static STORAGE_RELEASES: AtomicUsize = AtomicUsize::new(0);
    static SOCKET_RELEASES: AtomicUsize = AtomicUsize::new(0);
    static HANDLE: u8 = 0;
    unsafe extern "C" fn font_load(_: *const u8, _: u32, output: *mut *mut c_void) -> i32 {
        unsafe { output.write(core::ptr::from_ref(&HANDLE).cast_mut().cast()) };
        0
    }
    unsafe extern "C" fn font_draw(_: *const c_void, _: i32, _: i32, _: u32, _: *const u8, len: u32) -> i32 {
        len as i32
    }
    unsafe extern "C" fn font_free(_: *mut c_void) {
        RELEASES.fetch_add(1, Ordering::SeqCst);
    }
    unsafe extern "C" fn monotonic_ns() -> u64 {
        123
    }
    static CLOCK: ClockV1 = ClockV1 { version: 1, struct_size: core::mem::size_of::<ClockV1>() as u32, monotonic_ns };
    unsafe extern "C" fn sleep_ms(ms: u32) -> i32 {
        if ms <= 1000 { 0 } else { -33 }
    }
    static CLOCK_V2: ClockV2 =
        ClockV2 { version: 2, struct_size: core::mem::size_of::<ClockV2>() as u32, monotonic_ns, sleep_ms };
    unsafe extern "C" fn unix_seconds() -> i64 {
        1_800_000_000
    }
    unsafe extern "C" fn local_seconds(utc: i64, output: *mut i64) -> i32 {
        if utc == i64::MAX {
            return -33;
        }
        unsafe { output.write(utc + 3600) };
        0
    }
    static WALL_CLOCK: WallClockV1 = WallClockV1 {
        version: 1,
        struct_size: core::mem::size_of::<WallClockV1>() as u32,
        unix_seconds,
        local_seconds,
    };
    unsafe extern "C" fn atomic_read(_: *const u8, _: u32, _: u32, buffer: *mut u8, capacity: u32) -> i32 {
        if capacity < 2 {
            return -33;
        }
        unsafe {
            buffer.write(b'o');
            buffer.add(1).write(b'k');
        }
        2
    }
    unsafe extern "C" fn atomic_replace(_: *const u8, _: u32, _: *const u8, length: u32) -> i32 {
        if length == 4 { 0 } else { -41 }
    }
    static ATOMIC_STORAGE: AtomicStorageV1 = AtomicStorageV1 {
        version: 1,
        struct_size: core::mem::size_of::<AtomicStorageV1>() as u32,
        read: atomic_read,
        replace: atomic_replace,
    };
    unsafe extern "C" fn named_claim(_: *const u8, len: u32) -> i32 {
        if len == 4 { 17 } else { -36 }
    }
    unsafe extern "C" fn named_release(handle: u32) -> i32 {
        assert_eq!(handle, 17);
        STORAGE_RELEASES.fetch_add(1, Ordering::SeqCst);
        0
    }
    unsafe extern "C" fn named_read(handle: u32, _: *const u8, _: u32, _: u32, buffer: *mut u8, capacity: u32) -> i32 {
        assert_eq!(handle, 17);
        unsafe { atomic_read(core::ptr::null(), 0, 0, buffer, capacity) }
    }
    unsafe extern "C" fn named_replace(handle: u32, _: *const u8, _: u32, _: *const u8, length: u32) -> i32 {
        assert_eq!(handle, 17);
        if length == 4 { 0 } else { -41 }
    }
    static NAMED_STORAGE: NamedStorageV1 = NamedStorageV1 {
        version: 1,
        struct_size: core::mem::size_of::<NamedStorageV1>() as u32,
        claim: named_claim,
        release: named_release,
        read: named_read,
        replace: named_replace,
    };
    unsafe extern "C" fn setting_read(handle: u32, _: *const u8, len: u32, output: *mut u8, capacity: u32) -> i32 {
        assert_eq!(handle, 17);
        if len != 3 {
            return -5;
        }
        unsafe { atomic_read(core::ptr::null(), 0, 0, output, capacity) }
    }
    unsafe extern "C" fn setting_write(handle: u32, _: *const u8, _: u32, _: *const u8, len: u32) -> i32 {
        assert_eq!(handle, 17);
        if len == 3 { 0 } else { -33 }
    }
    static NAMED_SETTINGS: NamedSettingsV1 = NamedSettingsV1 {
        version: 1,
        struct_size: core::mem::size_of::<NamedSettingsV1>() as u32,
        read: setting_read,
        write: setting_write,
    };
    unsafe extern "C" fn device_read(key: u32, output: *mut i32) -> i32 {
        if key != 4 {
            return -33;
        }
        unsafe {
            output.write(8);
        }
        0
    }
    unsafe extern "C" fn device_write(key: u32, value: i32) -> i32 {
        if key == 4 && (1..=10).contains(&value) { 0 } else { -33 }
    }
    static DEVICE: DeviceV1 = DeviceV1 {
        version: 1,
        struct_size: core::mem::size_of::<DeviceV1>() as u32,
        read: device_read,
        write: device_write,
    };
    unsafe extern "C" fn draw_rgb565(x: i32, y: i32, w: u32, h: u32, _: *const u8, len: u32) -> i32 {
        if (x, y, w, h, len) == (-1, 2, 2, 2, 8) { 0 } else { -33 }
    }
    static RGB565: Rgb565V1 =
        Rgb565V1 { version: 1, struct_size: core::mem::size_of::<Rgb565V1>() as u32, draw: draw_rgb565 };
    unsafe extern "C" fn launch(_: *const u8, path_len: u32, _: *const u8, _: u32) -> i32 {
        if path_len == 10 { 42 } else { -5 }
    }
    unsafe extern "C" fn process_status(pid: u32) -> i32 {
        match pid {
            42 => 0,
            43 => 3,
            44 => 99,
            _ => -36,
        }
    }
    unsafe extern "C" fn window_layer(layer: u32) -> i32 {
        if layer <= 1 { 0 } else { -33 }
    }
    static PROCESS: ProcessV1 = ProcessV1 {
        version: 1,
        struct_size: core::mem::size_of::<ProcessV1>() as u32,
        launch,
        status: process_status,
        window_layer,
    };
    unsafe extern "C" fn ws_connect(_: *const u8, len: u32, _: *const u8, _: u32) -> i32 {
        if len > 0 { 23 } else { -33 }
    }
    unsafe extern "C" fn ws_send(handle: u32, _: *const u8, len: u32) -> i32 {
        if handle == 23 && len == 4 { 0 } else { -33 }
    }
    unsafe extern "C" fn ws_receive(handle: u32, output: *mut u8, cap: u32) -> i32 {
        if handle != 23 || cap < 4 {
            return -37;
        }
        unsafe {
            core::ptr::copy_nonoverlapping(b"pong".as_ptr(), output, 4);
        }
        4
    }
    unsafe extern "C" fn ws_close(handle: u32) -> i32 {
        assert_eq!(handle, 23);
        SOCKET_RELEASES.fetch_add(1, Ordering::SeqCst);
        0
    }
    static WEBSOCKET: TextWebSocketV1 = TextWebSocketV1 {
        version: 1,
        struct_size: core::mem::size_of::<TextWebSocketV1>() as u32,
        connect: ws_connect,
        send: ws_send,
        receive: ws_receive,
        close: ws_close,
    };
    unsafe extern "C" fn http_get(
        _: *const u8,
        _: u32,
        _: *const u8,
        token_len: u32,
        _: *const u8,
        _: u32,
        _: u32,
        output: *mut u8,
        capacity: u32,
        status: *mut u32,
    ) -> i32 {
        if token_len == 0 {
            return -33;
        }
        if capacity < 3 {
            return -37;
        }
        unsafe {
            core::ptr::copy_nonoverlapping(b"ok".as_ptr(), output, 2);
            status.write(200);
        }
        2
    }
    static HTTP: AuthenticatedGetV1 = AuthenticatedGetV1 {
        version: 1,
        struct_size: core::mem::size_of::<AuthenticatedGetV1>() as u32,
        get: http_get,
    };
    unsafe extern "C" fn measure(_: *const c_void, _: *const u8, len: u32) -> i32 {
        len as i32
    }
    unsafe extern "C" fn draw_clipped(
        _: *const c_void,
        _: i32,
        _: i32,
        _: u32,
        _: *const u8,
        len: u32,
        _: i32,
        _: i32,
        w: u32,
        h: u32,
    ) -> i32 {
        assert_eq!((w, h), (10, 10));
        len as i32
    }
    unsafe extern "C" fn font_info(_: *const c_void, output: *mut FontInfo) -> i32 {
        unsafe { output.write(FontInfo { size: 16, height: 18, format: 2 }) };
        0
    }
    static METRICS: FontMetricsV1 = FontMetricsV1 {
        version: 1,
        struct_size: core::mem::size_of::<FontMetricsV1>() as u32,
        measure,
        draw_clipped,
        info: font_info,
    };
    unsafe extern "C" fn publish(_: *const u8, len: u32, version: u32) -> i32 {
        if len == 6 && version == 1 { 0 } else { -33 }
    }
    unsafe extern "C" fn unpublish() -> i32 {
        0
    }
    unsafe extern "C" fn discover(_: *const u8, _: u32, _: u32, output: *mut u32) -> i32 {
        unsafe { output.write(42) };
        0
    }
    unsafe extern "C" fn request(peer: u32, id: u32, timeout: u32, _: *const u8, len: u32) -> i32 {
        if (peer, id, timeout, len) == (42, 7, 100, 4) { 0 } else { -33 }
    }
    unsafe extern "C" fn reply(_: u32, _: u32, _: *const u8, _: u32) -> i32 {
        0
    }
    unsafe extern "C" fn event(_: u32, _: *const u8, _: u32) -> i32 {
        0
    }
    unsafe extern "C" fn receive(info: *mut IpcMessage, output: *mut u8, capacity: u32) -> i32 {
        if capacity < 2 {
            return -37;
        }
        unsafe {
            output.write(b'o');
            output.add(1).write(b'k');
            info.write(IpcMessage { kind: esp32os_app::IPC_REPLY, peer: 42, request_id: 7, status: 0, length: 2 });
        }
        0
    }
    unsafe extern "C" fn cancel(_: u32) -> i32 {
        0
    }
    static IPC: IpcV1 = IpcV1 {
        version: 1,
        struct_size: core::mem::size_of::<IpcV1>() as u32,
        publish,
        unpublish,
        discover,
        request,
        reply,
        event,
        receive,
        cancel,
    };
    unsafe extern "C" fn watch(peer: u32) -> i32 {
        if peer == 42 { 0 } else { -36 }
    }
    static IPC_V2: IpcV2 = IpcV2 {
        base: IpcV1 {
            version: 2,
            struct_size: core::mem::size_of::<IpcV2>() as u32,
            publish,
            unpublish,
            discover,
            request,
            reply,
            event,
            receive,
            cancel,
        },
        watch,
        unwatch: watch,
    };
    unsafe extern "C" fn query(id: u32, version: u32, output: *mut *const c_void) -> i32 {
        if id == esp32os_app::CAP_CLOCK && version == 2 {
            unsafe { output.write(core::ptr::from_ref(&CLOCK_V2).cast()) };
            return 0;
        }
        if id == esp32os_app::CAP_IPC && version == 2 {
            unsafe { output.write(core::ptr::from_ref(&IPC_V2).cast()) };
            return 0;
        }
        assert_eq!(version, 1);
        let pointer = match id {
            esp32os_app::CAP_CLOCK => core::ptr::from_ref(&CLOCK).cast(),
            esp32os_app::CAP_FONT_METRICS => core::ptr::from_ref(&METRICS).cast(),
            esp32os_app::CAP_IPC => core::ptr::from_ref(&IPC).cast(),
            esp32os_app::CAP_WALL_CLOCK => core::ptr::from_ref(&WALL_CLOCK).cast(),
            esp32os_app::CAP_ATOMIC_STORAGE => core::ptr::from_ref(&ATOMIC_STORAGE).cast(),
            esp32os_app::CAP_NAMED_STORAGE => core::ptr::from_ref(&NAMED_STORAGE).cast(),
            esp32os_app::CAP_NAMED_SETTINGS => core::ptr::from_ref(&NAMED_SETTINGS).cast(),
            esp32os_app::CAP_DEVICE => core::ptr::from_ref(&DEVICE).cast(),
            esp32os_app::CAP_RGB565 => core::ptr::from_ref(&RGB565).cast(),
            esp32os_app::CAP_PROCESS => core::ptr::from_ref(&PROCESS).cast(),
            esp32os_app::CAP_TEXT_WEBSOCKET => core::ptr::from_ref(&WEBSOCKET).cast(),
            esp32os_app::CAP_AUTHENTICATED_GET => core::ptr::from_ref(&HTTP).cast(),
            _ => return -34,
        };
        unsafe { output.write(pointer) };
        0
    }
    unsafe extern "C" fn short_clock(_: u32, _: u32, output: *mut *const c_void) -> i32 {
        #[repr(C, align(8))]
        struct Header([u32; 2]);
        static SHORT: Header = Header([1, 8]);
        unsafe { output.write(SHORT.0.as_ptr().cast()) };
        0
    }

    let base = api();
    let app = unsafe { App::from_raw(&base) }.unwrap();
    assert!(matches!(app.clock(), Err(Error::UNSUPPORTED)));
    assert!(matches!(app.clock_with_sleep(), Err(Error::UNSUPPORTED)));
    assert!(matches!(app.wall_clock(), Err(Error::UNSUPPORTED)));
    assert!(matches!(app.atomic_storage(), Err(Error::UNSUPPORTED)));
    assert!(matches!(app.claim_storage("hati"), Err(Error::UNSUPPORTED)));
    assert!(matches!(app.device(), Err(Error::UNSUPPORTED)));
    assert_eq!(app.draw_rgb565(0, 0, 1, 1, &[0; 2]), Err(Error::UNSUPPORTED));
    assert!(matches!(app.process(), Err(Error::UNSUPPORTED)));
    assert!(matches!(app.text_websocket("wss://example.test", &[]), Err(Error::UNSUPPORTED)));
    assert_eq!(
        app.authenticated_get("https://example.test", "token", &[], false, &mut [0; 8]),
        Err(Error::UNSUPPORTED)
    );
    assert!(matches!(app.load_font("font.hbf"), Err(Error::UNSUPPORTED)));
    assert!(matches!(app.ipc(), Err(Error::UNSUPPORTED)));

    let mut extended = DiscoveryExtension {
        font: FontExtension { base: api(), font_load, font_draw, font_free },
        get_interface: query,
    };
    extended.font.base.struct_size = core::mem::size_of::<DiscoveryExtension>() as u32;
    let app = unsafe { App::from_raw(core::ptr::from_ref(&extended).cast()) }.unwrap();
    assert_eq!(app.clock().unwrap().monotonic_ns(), 123);
    let clock = app.clock_with_sleep().unwrap();
    assert_eq!(clock.monotonic_ns(), 123);
    assert_eq!(clock.sleep_ms(10), Ok(()));
    assert_eq!(clock.sleep_ms(1001), Err(Error::INVALID));
    let wall = app.wall_clock().unwrap();
    assert_eq!(wall.unix_seconds(), 1_800_000_000);
    assert_eq!(wall.local_seconds(1_800_000_000), Ok(1_800_003_600));
    assert_eq!(wall.local_seconds(i64::MAX), Err(Error::INVALID));
    let storage = app.atomic_storage().unwrap();
    assert_eq!(storage.replace("state", b"data"), Ok(()));
    assert_eq!(storage.replace("state", b""), Err(Error::COMMITTED_CLEANUP));
    let mut stored = [0; 2];
    assert_eq!(storage.read("state", 0, &mut stored), Ok(2));
    assert_eq!(&stored, b"ok");
    {
        let named = app.claim_storage("hati").unwrap();
        assert_eq!(named.replace("state", b"data"), Ok(()));
        assert_eq!(named.replace("state", b""), Err(Error::COMMITTED_CLEANUP));
        assert_eq!(named.read("state", 0, &mut stored), Ok(2));
        assert_eq!(&stored, b"ok");
        let settings = named.settings().unwrap();
        assert_eq!(settings.read("pin", &mut stored), Ok(2));
        assert_eq!(&stored, b"ok");
        assert_eq!(settings.read("missing", &mut stored), Err(Error::NOT_FOUND));
        assert_eq!(settings.write("pin", b"off"), Ok(()));
        assert_eq!(settings.write("pin", b""), Err(Error::INVALID));
        named.close().unwrap();
    }
    assert_eq!(STORAGE_RELEASES.load(Ordering::SeqCst), 1);
    drop(app.claim_storage("hati").unwrap());
    assert_eq!(STORAGE_RELEASES.load(Ordering::SeqCst), 2);
    let device = app.device().unwrap();
    assert_eq!(device.read(esp32os_app::DeviceProperty::Brightness), Ok(8));
    assert_eq!(device.write(esp32os_app::DeviceProperty::Brightness, 4), Ok(()));
    assert_eq!(device.write(esp32os_app::DeviceProperty::Brightness, 11), Err(Error::INVALID));
    assert_eq!(app.draw_rgb565(-1, 2, 2, 2, &[0; 8]), Ok(()));
    assert_eq!(app.draw_rgb565(-1, 2, 2, 2, &[0; 7]), Err(Error::INVALID));
    let process = app.process().unwrap();
    assert_eq!(process.launch("/dart.eapp", ""), Ok(42));
    assert_eq!(process.launch("/missing.eapp", ""), Err(Error::NOT_FOUND));
    assert_eq!(process.status(42), Ok(esp32os_app::ProcessState::Running));
    assert_eq!(process.status(43), Ok(esp32os_app::ProcessState::Crashed));
    assert_eq!(process.status(44), Err(Error::INVALID));
    assert_eq!(process.status(45), Err(Error::NO_PEER));
    assert_eq!(process.window_layer(false), Ok(()));
    assert_eq!(process.window_layer(true), Ok(()));
    let socket = app.text_websocket("wss://example.test", b"ca").unwrap();
    assert_eq!(socket.send("ping"), Ok(()));
    let mut received = [0; 8];
    assert_eq!(socket.receive(&mut received), Ok(4));
    assert_eq!(&received[..4], b"pong");
    assert_eq!(socket.close(), Ok(()));
    drop(app.text_websocket("wss://example.test", b"").unwrap());
    assert_eq!(SOCKET_RELEASES.load(Ordering::SeqCst), 2);
    let mut response = [0; 8];
    assert_eq!(app.authenticated_get("https://example.test", "token", &[], false, &mut response), Ok((200, 2)));
    assert_eq!(&response[..2], b"ok");
    assert_eq!(app.authenticated_get("https://example.test", "", &[], false, &mut response), Err(Error::INVALID));
    let ipc = app.ipc().unwrap();
    assert_eq!(ipc.watch_peer(42), Err(Error::UNSUPPORTED));
    let ipc_v2 = app.ipc_with_peer_watch().unwrap();
    assert_eq!(ipc_v2.watch_peer(42), Ok(()));
    assert_eq!(ipc_v2.unwatch_peer(0), Err(Error::NO_PEER));
    assert_eq!(ipc_v2.unwatch_peer(42), Ok(()));
    ipc.publish("client", 1).unwrap();
    assert_eq!(ipc.discover("server", 1), Ok(42));
    ipc.request(42, 7, 100, b"ping").unwrap();
    assert_eq!(ipc.receive(&mut [0]), Err(Error::TOO_SMALL));
    let mut buffer = [0; 2];
    let message = ipc.receive(&mut buffer).unwrap();
    assert_eq!((message.kind, message.request_id, buffer), (esp32os_app::IPC_REPLY, 7, *b"ok"));
    ipc.cancel(7).unwrap();
    ipc.unpublish().unwrap();
    {
        let font = app.load_font("font.hbf").unwrap();
        assert_eq!(font.draw(0, 0, 0xffffff, "abc"), Ok(3));
        assert_eq!(font.measure("abc"), Ok(3));
        assert_eq!(font.info().unwrap(), FontInfo { size: 16, height: 18, format: 2 });
        assert_eq!(font.draw_clipped(0, 0, 0xffffff, "abc", (0, 0, 10, 10)), Ok(3));
    }
    assert_eq!(RELEASES.load(Ordering::SeqCst), 1);
    extended.get_interface = short_clock;
    let app = unsafe { App::from_raw(core::ptr::from_ref(&extended).cast()) }.unwrap();
    assert!(matches!(app.clock(), Err(Error::INVALID)));
}
