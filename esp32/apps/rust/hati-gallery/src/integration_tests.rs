use super::*;
use core::ffi::c_void;
use esp32os_app::raw::{
    self, Api, ClockV1, ClockV2, DiscoveryExtension, FontExtension, IpcV1, IpcV2, Rgb565V1, SdMediaV1,
};
use std::{
    collections::VecDeque,
    string::String,
    sync::{Mutex, OnceLock},
    vec,
    vec::Vec,
};

const GIF: &[u8] = include_bytes!("../../../../kolibri/tests/bilder/gif_ein.gif");
const ANIMATED_GIF: &[u8] = include_bytes!("../../../../kolibri/tests/bilder/gif_anim.gif");
const PNG: &[u8] = include_bytes!("../../../../kolibri/tests/bilder/png_rgb8.png");
const JPEG: &[u8] = b"\xff\xd8\xff";
const BASELINE_JPEG: &[u8] = include_bytes!("../../../../kolibri/tests/bilder/jpg_420.jpg");
const PROGRESSIVE_JPEG: &[u8] = include_bytes!("../../../../kolibri/tests/bilder/jpg_prog_420.jpg");

static IMAGE_BUFFERS: Mutex<Vec<Box<[u32]>>> = Mutex::new(Vec::new());
static IMAGE_ALLOCATIONS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static HARDWARE_JPEG: Mutex<Option<(i32, usize, (u32, u32))>> = Mutex::new(None);
static DRAW_CAPTURE: Mutex<Option<Vec<(i32, i32, u32, u32, Vec<u8>)>>> = Mutex::new(None);
static DRAW_FAIL_NEXT: Mutex<bool> = Mutex::new(false);
static RECT_CAPTURE: Mutex<Option<Vec<(i32, i32, u32, u32, u32)>>> = Mutex::new(None);

unsafe extern "C" fn image_allocate(size: u32) -> *mut c_void {
    if size == 0 || size % 4 != 0 {
        return core::ptr::null_mut();
    }
    let mut buffer = vec![0u32; size as usize / 4].into_boxed_slice();
    let pointer = buffer.as_mut_ptr();
    IMAGE_ALLOCATIONS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    IMAGE_BUFFERS.lock().unwrap().push(buffer);
    pointer.cast()
}

unsafe extern "C" fn image_release(pointer: *mut c_void) -> i32 {
    let mut buffers = IMAGE_BUFFERS.lock().unwrap();
    if let Some(index) = buffers.iter().position(|buffer| core::ptr::eq(buffer.as_ptr(), pointer.cast())) {
        buffers.swap_remove(index);
        0
    } else {
        -33
    }
}

static IMAGE_BUFFER: raw::ImageBufferV1 = raw::ImageBufferV1 {
    version: 1,
    struct_size: core::mem::size_of::<raw::ImageBufferV1>() as u32,
    allocate: image_allocate,
    release: image_release,
};

unsafe extern "C" fn hardware_decode(
    bytes: *const u8,
    length: u32,
    output: *mut u32,
    count: u32,
    width: u32,
    height: u32,
) -> i32 {
    let mut state = HARDWARE_JPEG.lock().unwrap();
    let Some((result, calls, dimensions)) = state.as_mut() else { return Error::UNSUPPORTED.0 };
    *calls += 1;
    *dimensions = (width, height);
    assert_eq!(width * height, count);
    assert!(length > 2);
    assert_eq!(unsafe { core::slice::from_raw_parts(bytes, 2) }, b"\xff\xd8");
    if *result == 0 {
        unsafe { core::slice::from_raw_parts_mut(output, count as usize) }.fill(0xff12_3456);
    }
    *result
}

static JPEG_HARDWARE: raw::HardwareJpegV1 = raw::HardwareJpegV1 {
    version: 1,
    struct_size: core::mem::size_of::<raw::HardwareJpegV1>() as u32,
    decode: hardware_decode,
};

fn large_jpeg() -> &'static [u8] {
    static JPEG: OnceLock<Vec<u8>> = OnceLock::new();
    JPEG.get_or_init(|| {
        let mut bytes = vec![0xff, 0xd8, 0xff, 0xe2, 0x40, 0x02];
        bytes.resize(bytes.len() + 0x4000, 0);
        bytes.extend_from_slice(&BASELINE_JPEG[2..]);
        bytes
    })
}

fn rotated_jpeg() -> &'static [u8] {
    static JPEG: OnceLock<Vec<u8>> = OnceLock::new();
    JPEG.get_or_init(|| {
        let mut bytes = vec![0xff, 0xd8, 0xff, 0xe1, 0, 34, b'E', b'x', b'i', b'f', 0, 0];
        bytes.extend_from_slice(&[
            b'I', b'I', 42, 0, 8, 0, 0, 0, 1, 0, 0x12, 0x01, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0,
        ]);
        bytes.extend_from_slice(&BASELINE_JPEG[2..]);
        bytes
    })
}

struct State {
    events: VecDeque<(raw::Event, u64)>,
    images: Vec<&'static [u8]>,
    names: Vec<&'static str>,
    texts: Vec<String>,
    draws: usize,
    closes: usize,
    fail_next_read: bool,
    fail_next_count: bool,
    now_ms: u64,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static TEST_LOCK: Mutex<()> = Mutex::new(());
static LOGS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static SD_BROWSE_PATH: Mutex<String> = Mutex::new(String::new());
static SD_OPEN_PATHS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static BUTTON_DRAWS: Mutex<Vec<(u64, u32)>> = Mutex::new(Vec::new());

struct MediaState {
    incoming: VecDeque<(raw::IpcMessage, Vec<u8>)>,
    operations: Vec<u8>,
    bytes: &'static [u8],
    second_bytes: Option<&'static [u8]>,
    fetch_indices: Vec<u32>,
    fetch_names_visible: Vec<bool>,
    current_index: u32,
    root: &'static str,
    offset: usize,
    stops: usize,
    catalog_stops: usize,
    releases: usize,
    unpublishes: usize,
    fail_eof: bool,
    delay_read: bool,
    delay_eof: bool,
    eof_requested: bool,
    expose_event: bool,
    has_folders: bool,
    folder_depth: usize,
    rebased_to: Option<u32>,
    acquire_busy_once: bool,
    cameras: Option<Vec<&'static str>>,
    cancel_camera_scan: bool,
    camera_fetches: Vec<String>,
}

static MEDIA: Mutex<Option<MediaState>> = Mutex::new(None);
static LVGL_TOUCH_AT: Mutex<Option<u64>> = Mutex::new(None);

struct LvglCapture {
    requests: Vec<Vec<u8>>,
    service_closed: bool,
    picker_phase: Option<u8>,
    interrupt_after_write: bool,
    commits_until_close: usize,
    browse_phase: Option<u8>,
    desktop_exit_after_commit: bool,
}

static LVGL_CAPTURE: Mutex<Option<LvglCapture>> = Mutex::new(None);

struct TempState {
    bytes: Vec<u8>,
    maximum: u32,
    sealed: bool,
    closes: usize,
}
static TEMP: Mutex<Option<TempState>> = Mutex::new(None);

struct WorkerState {
    incoming: VecDeque<Vec<u8>>,
    outgoing: Vec<Vec<u8>>,
    busy_once: bool,
    published: usize,
    expected_published: usize,
    stop_on_failure: bool,
    fail_at_ms: Option<u64>,
    read_indices: Vec<u32>,
    read_limit: usize,
    open_handles: usize,
    peak_handles: usize,
}

static WORKER: Mutex<Option<WorkerState>> = Mutex::new(None);
static HANDOFF: Mutex<bool> = Mutex::new(false);
static FULLSCREEN_TEST: Mutex<bool> = Mutex::new(false);
static FOREIGN_MESSAGE: Mutex<bool> = Mutex::new(false);
static DISCONNECT_ON_EVENT: Mutex<bool> = Mutex::new(false);
static DESKTOP_DISCONNECTED: Mutex<bool> = Mutex::new(false);
static WATCHED_PEERS: Mutex<Vec<u32>> = Mutex::new(Vec::new());

unsafe extern "C" fn window(_: i32, _: i32, _: u32, _: u32, _: *const u8, _: u32) -> i32 {
    (320 << 16) | 240
}
unsafe extern "C" fn redraw(_: u32) -> i32 {
    0
}
unsafe extern "C" fn rectangle(x: i32, y: i32, width: u32, height: u32, color: u32) -> i32 {
    if let Some(rectangles) = RECT_CAPTURE.lock().unwrap().as_mut() {
        rectangles.push((x, y, width, height, color));
    }
    0
}
unsafe extern "C" fn text(_: i32, _: i32, _: u32, data: *const u8, len: u32) -> i32 {
    let bytes = unsafe { core::slice::from_raw_parts(data, len as usize) };
    STATE.lock().unwrap().as_mut().unwrap().texts.push(String::from_utf8_lossy(bytes).into_owned());
    0
}
unsafe extern "C" fn button(_: i32, _: i32, _: u32, _: u32, id: u32, _: u32) -> i32 {
    let now = STATE.lock().unwrap().as_ref().unwrap().now_ms;
    BUTTON_DRAWS.lock().unwrap().push((now, id));
    0
}
unsafe extern "C" fn event(timeout: u32, out: *mut raw::Event) -> i32 {
    let mut state = STATE.lock().unwrap();
    let state = state.as_mut().unwrap();
    if let Some(media) = MEDIA.lock().unwrap().as_ref() {
        if timeout == 0 && state.draws == 0 && !media.expose_event {
            unsafe {
                out.write(raw::Event::default());
            }
            return 0;
        }
    }
    if timeout == 0 && state.events.front().is_some_and(|(_, at)| *at > state.now_ms) {
        unsafe {
            out.write(raw::Event::default());
        }
        return 0;
    }
    let Some((event, now_ms)) = state.events.pop_front() else {
        return Error::INVALID.0;
    };
    state.now_ms = now_ms;
    if *FULLSCREEN_TEST.lock().unwrap() {
        *FOREIGN_MESSAGE.lock().unwrap() = true;
    }
    if *DISCONNECT_ON_EVENT.lock().unwrap() {
        *DESKTOP_DISCONNECTED.lock().unwrap() = true;
    }
    unsafe {
        out.write(event);
    }
    0
}
unsafe extern "C" fn file_read(_: *const u8, _: u32, _: u32, _: *mut u8, _: u32) -> i32 {
    Error::UNSUPPORTED.0
}
unsafe extern "C" fn file_write(_: *const u8, _: u32, _: *const u8, _: u32) -> i32 {
    Error::UNSUPPORTED.0
}
unsafe extern "C" fn alloc(_: u32) -> *mut c_void {
    core::ptr::null_mut()
}
unsafe extern "C" fn free(_: *mut c_void) -> i32 {
    0
}
unsafe extern "C" fn log(bytes: *const u8, length: u32) -> i32 {
    let text = unsafe { core::slice::from_raw_parts(bytes, length as usize) };
    LOGS.lock().unwrap().push(String::from_utf8_lossy(text).into_owned());
    0
}
unsafe extern "C" fn font_load(_: *const u8, _: u32, _: *mut *mut c_void) -> i32 {
    Error::UNSUPPORTED.0
}
unsafe extern "C" fn font_draw(_: *const c_void, _: i32, _: i32, _: u32, _: *const u8, _: u32) -> i32 {
    Error::UNSUPPORTED.0
}
unsafe extern "C" fn font_free(_: *mut c_void) {}
unsafe extern "C" fn monotonic_ns() -> u64 {
    STATE.lock().unwrap().as_ref().unwrap().now_ms * 1_000_000
}
unsafe extern "C" fn sleep_ms(ms: u32) -> i32 {
    let mut state = STATE.lock().unwrap();
    let state = state.as_mut().unwrap();
    state.now_ms += u64::from(ms);
    if let Some(worker) = WORKER.lock().unwrap().as_mut() {
        if worker.fail_at_ms.is_some_and(|at| state.now_ms >= at) {
            worker.fail_at_ms = None;
            state.fail_next_read = true;
        }
    }
    if state.now_ms > 100_000 { Error::TIMEOUT.0 } else { 0 }
}
unsafe extern "C" fn sd_open(path: *const u8, len: u32) -> i32 {
    let path = unsafe { core::slice::from_raw_parts(path, len as usize) };
    SD_OPEN_PATHS.lock().unwrap().push(String::from_utf8_lossy(path).into_owned());
    if let Some(worker) = WORKER.lock().unwrap().as_mut() {
        if worker.open_handles == 4 {
            return Error::BUSY.0;
        }
        worker.open_handles += 1;
        worker.peak_handles = worker.peak_handles.max(worker.open_handles);
    }
    1
}
unsafe extern "C" fn sd_count(handle: u32) -> i32 {
    if handle == 2 {
        return i32::from(SD_BROWSE_PATH.lock().unwrap().as_str() != "gallery/nested");
    }
    let mut state = STATE.lock().unwrap();
    let state = state.as_mut().unwrap();
    if core::mem::take(&mut state.fail_next_count) {
        return Error::IO.0;
    }
    state.images.len() as i32
}
unsafe extern "C" fn sd_name(handle: u32, index: u32, out: *mut u8, capacity: u32) -> i32 {
    if handle == 2 {
        let path = SD_BROWSE_PATH.lock().unwrap();
        let bytes: &[u8] = if path.is_empty() { b"gallery" } else { b"nested" };
        if index != 0 || bytes.len() > capacity as usize {
            return Error::INVALID.0;
        }
        unsafe {
            core::ptr::copy_nonoverlapping(bytes.as_ptr(), out, bytes.len());
        }
        return bytes.len() as i32;
    }
    let state = STATE.lock().unwrap();
    let bytes = state.as_ref().unwrap().names[index as usize].as_bytes();
    if bytes.len() > capacity as usize {
        return Error::INVALID.0;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(bytes.as_ptr(), out, bytes.len());
    }
    bytes.len() as i32
}
unsafe extern "C" fn sd_read(_: u32, index: u32, offset: u32, out: *mut u8, capacity: u32) -> i32 {
    let read_limit = if let Some(worker) = WORKER.lock().unwrap().as_mut() {
        worker.read_indices.push(index);
        worker.read_limit
    } else {
        usize::MAX
    };
    let mut state = STATE.lock().unwrap();
    let state = state.as_mut().unwrap();
    if core::mem::take(&mut state.fail_next_read) {
        return Error::INVALID.0;
    }
    let bytes = state.images[index as usize];
    let start = (offset as usize).min(bytes.len());
    let count = (bytes.len() - start).min(capacity as usize).min(read_limit);
    unsafe {
        core::ptr::copy_nonoverlapping(bytes[start..].as_ptr(), out, count);
    }
    count as i32
}
unsafe extern "C" fn sd_close(handle: u32) -> i32 {
    if handle == 2 {
        return 0;
    }
    if let Some(worker) = WORKER.lock().unwrap().as_mut() {
        worker.open_handles -= 1;
    }
    STATE.lock().unwrap().as_mut().unwrap().closes += 1;
    0
}
unsafe extern "C" fn draw(x: i32, y: i32, width: u32, height: u32, bytes: *const u8, length: u32) -> i32 {
    STATE.lock().unwrap().as_mut().unwrap().draws += 1;
    if core::mem::take(&mut *DRAW_FAIL_NEXT.lock().unwrap()) {
        return -9;
    }
    if let Some(capture) = DRAW_CAPTURE.lock().unwrap().as_mut() {
        capture.push((x, y, width, height, unsafe { core::slice::from_raw_parts(bytes, length as usize) }.to_vec()));
    }
    0
}

static CLOCK: ClockV1 = ClockV1 { version: 1, struct_size: core::mem::size_of::<ClockV1>() as u32, monotonic_ns };
static CLOCK_V2: ClockV2 =
    ClockV2 { version: 2, struct_size: core::mem::size_of::<ClockV2>() as u32, monotonic_ns, sleep_ms };
static SD: SdMediaV1 = SdMediaV1 {
    version: 1,
    struct_size: core::mem::size_of::<SdMediaV1>() as u32,
    open: sd_open,
    count: sd_count,
    name: sd_name,
    read: sd_read,
    close: sd_close,
};
unsafe extern "C" fn sd_open_directories(path: *const u8, len: u32) -> i32 {
    let path = unsafe { core::slice::from_raw_parts(path, len as usize) };
    *SD_BROWSE_PATH.lock().unwrap() = String::from_utf8_lossy(path).into_owned();
    2
}
static SD_V2: raw::SdMediaV2 = raw::SdMediaV2 {
    base: SdMediaV1 {
        version: 2,
        struct_size: core::mem::size_of::<raw::SdMediaV2>() as u32,
        open: sd_open,
        count: sd_count,
        name: sd_name,
        read: sd_read,
        close: sd_close,
    },
    open_directories: sd_open_directories,
};
unsafe extern "C" fn temp_create(maximum: u32) -> i32 {
    let mut temp = TEMP.lock().unwrap();
    if temp.is_some() {
        return Error::BUSY.0;
    }
    *temp = Some(TempState { bytes: Vec::new(), maximum, sealed: false, closes: 0 });
    1
}
unsafe extern "C" fn temp_append(_: u32, offset: u32, bytes: *const u8, len: u32) -> i32 {
    let mut temp = TEMP.lock().unwrap();
    let temp = temp.as_mut().unwrap();
    if temp.sealed || offset as usize != temp.bytes.len() {
        return Error::INVALID.0;
    }
    if temp.bytes.len().saturating_add(len as usize) > temp.maximum as usize {
        return Error::MEDIA_TOO_LARGE.0;
    }
    temp.bytes.extend_from_slice(unsafe { core::slice::from_raw_parts(bytes, len as usize) });
    0
}
unsafe extern "C" fn temp_seal(_: u32) -> i32 {
    TEMP.lock().unwrap().as_mut().unwrap().sealed = true;
    0
}
unsafe extern "C" fn temp_read(_: u32, offset: u32, out: *mut u8, capacity: u32) -> i32 {
    let temp = TEMP.lock().unwrap();
    let temp = temp.as_ref().unwrap();
    if !temp.sealed {
        return Error::INVALID.0;
    }
    let Some(remaining) = temp.bytes.get(offset as usize..) else { return Error::INVALID.0 };
    let count = remaining.len().min(capacity as usize);
    unsafe {
        core::ptr::copy_nonoverlapping(remaining.as_ptr(), out, count);
    }
    count as i32
}
unsafe extern "C" fn temp_close(_: u32) -> i32 {
    TEMP.lock().unwrap().as_mut().unwrap().closes += 1;
    0
}
static TEMP_MEDIA: raw::TempMediaV1 = raw::TempMediaV1 {
    version: 1,
    struct_size: core::mem::size_of::<raw::TempMediaV1>() as u32,
    create: temp_create,
    append: temp_append,
    seal: temp_seal,
    read: temp_read,
    close: temp_close,
};
static RGB: Rgb565V1 = Rgb565V1 { version: 1, struct_size: core::mem::size_of::<Rgb565V1>() as u32, draw };
unsafe extern "C" fn ipc_publish(_: *const u8, _: u32, _: u32) -> i32 {
    0
}
unsafe extern "C" fn ipc_unpublish() -> i32 {
    if let Some(media) = MEDIA.lock().unwrap().as_mut() {
        media.unpublishes += 1;
    }
    0
}
unsafe extern "C" fn ipc_discover(name: *const u8, len: u32, _: u32, peer: *mut u32) -> i32 {
    let name = unsafe { core::slice::from_raw_parts(name, len as usize) };
    unsafe {
        peer.write(if name == b"hati.documents.experimental" {
            43
        } else if name == b"esp32os.lvgl" {
            44
        } else {
            42
        });
    }
    0
}
unsafe extern "C" fn ipc_request(peer: u32, id: u32, _: u32, data: *const u8, length: u32) -> i32 {
    let mut media = MEDIA.lock().unwrap();
    let Some(media) = media.as_mut() else { return Error::UNSUPPORTED.0 };
    let request = unsafe { core::slice::from_raw_parts(data, length as usize) };
    if peer == 44 {
        use esp32os_lvgl_protocol::{self as wire, Request, ServiceEvent};
        let mut capture = LVGL_CAPTURE.lock().unwrap();
        let capture = capture.as_mut().unwrap();
        let decoded = wire::decode_request(request).unwrap();
        capture.requests.push(request.to_vec());
        let mut bytes = [0; 16];
        let response = wire::encode_reply(&mut bytes, 0).unwrap();
        media.incoming.push_back((
            raw::IpcMessage {
                kind: esp32os_app::IPC_REPLY, peer, request_id: id, status: 0, length: response.len() as u32,
            },
            response.to_vec(),
        ));
        if decoded == Request::ImageCommit && capture.desktop_exit_after_commit {
            media.incoming.push_back((
                raw::IpcMessage { kind: esp32os_app::IPC_PEER_EXIT, peer: 42, request_id: 0, status: 0, length: 0 },
                Vec::new(),
            ));
            return 0;
        }
        let event = if matches!(decoded, Request::ImageWrite { .. }) && capture.interrupt_after_write {
            capture.interrupt_after_write = false;
            Some(ServiceEvent::Click(CLOSE))
        } else if decoded == Request::ImageCommit {
            capture.commits_until_close -= 1;
            if capture.commits_until_close == 0 {
                Some(if capture.service_closed { ServiceEvent::Closed } else { ServiceEvent::Click(CLOSE) })
            } else {
                None
            }
        } else if matches!(decoded, Request::SceneButton { id: sd_browser::PAGE_NEXT, .. }) {
            capture.picker_phase.as_mut().map(|phase| {
                let id = match *phase {
                    0 => sd_browser::PAGE_NEXT,
                    1 => sd_browser::ENTRY,
                    _ => CLOSE,
                };
                *phase += 1;
                ServiceEvent::Click(id)
            })
        } else if matches!(decoded, Request::SceneButton { id: sd_browser::SELECT, .. }) {
            capture.browse_phase.as_mut().map(|phase| {
                let id = match *phase {
                    0 => sd_browser::ENTRY,
                    1 => sd_browser::SELECT,
                    _ => CLOSE,
                };
                *phase += 1;
                ServiceEvent::Click(id)
            })
        } else {
            None
        };
        if let Some(event) = event {
            let event = wire::encode_event(&mut bytes, event).unwrap();
            media.incoming.push_back((
                raw::IpcMessage { kind: esp32os_app::IPC_EVENT, peer, request_id: 0, status: 0, length: event.len() as u32 },
                event.to_vec(),
            ));
        }
        return 0;
    }
    let mut response = [0; esp32os_app::IPC_MAX_PAYLOAD];
    let op = request[1];
    media.operations.push(op);
    let mut status = 0;
    let mut body = Vec::new();
    match op {
        gallery::MEDIA_ACQUIRE => {
            if core::mem::take(&mut media.acquire_busy_once) {
                status = Error::BUSY.0;
            }
        }
        gallery::MEDIA_RELEASE => media.releases += 1,
        gallery::MEDIA_STATUS => {
            body.extend_from_slice(&[2]);
            body.extend_from_slice(&1u64.to_le_bytes());
            body.extend_from_slice(&[0; 8]);
        }
        gallery::CATALOG_START => {
            assert_eq!(gallery::decode_catalog_start_op(request), Some((op, 1, media.root)));
            body.extend_from_slice(&3u32.to_le_bytes());
        }
        gallery::CATALOG_BROWSE_START => {
            assert_eq!(gallery::decode_catalog_start_op(request), Some((op, 1, "media-source://")));
            body.extend_from_slice(&3u32.to_le_bytes());
        }
        gallery::CATALOG_CAMERA_START => {
            assert_eq!(gallery::decode_catalog_start_op(request), Some((op, 1, "")));
            if media.cancel_camera_scan {
                media.expose_event = true;
            }
            body.extend_from_slice(&3u32.to_le_bytes());
        }
        gallery::CATALOG_STATUS => body.extend_from_slice(&[
            1,
            media
                .cameras
                .as_ref()
                .map_or(if media.second_bytes.is_some() { 2 } else { 1 }, |cameras| cameras.len() as u8),
            0,
            0,
            0,
        ]),
        gallery::CATALOG_STOP => media.catalog_stops += 1,
        gallery::CATALOG_CHILD => {
            let (_, epoch, token, directory, index) = gallery::decode_catalog_directory(request).unwrap();
            assert_eq!((epoch, token), (1, 3));
            assert_eq!(directory, 0);
            if media.has_folders {
                let child = match media.folder_depth {
                    0 if index == 0 => Some((1u32, "Synology Photos")),
                    0 if index == 1 => Some((2u32, "My media")),
                    1 if index == 0 => Some((1u32, "Family")),
                    2 if index == 0 => Some((1u32, "Holiday")),
                    _ => None,
                };
                if let Some((id, title)) = child {
                    body.extend_from_slice(&id.to_le_bytes());
                    body.extend_from_slice(title.as_bytes());
                }
            }
        }
        gallery::CATALOG_ENTER => {
            assert_eq!(gallery::decode_catalog_directory(request), Some((op, 1, 3, 1, 0)));
            media.folder_depth += 1;
        }
        gallery::CATALOG_UP => {
            assert_eq!(gallery::decode_catalog_directory(request), Some((op, 1, 3, 0, 0)));
            media.folder_depth -= 1;
        }
        gallery::CATALOG_REBASE => {
            let (_, epoch, token, directory, _) = gallery::decode_catalog_directory(request).unwrap();
            assert_eq!((epoch, token), (1, 3));
            assert_eq!(directory, 0);
            media.rebased_to = Some(media.folder_depth as u32);
        }
        gallery::CATALOG_IMAGE_TITLE => {
            let (_, epoch, catalog, index) = gallery::decode_catalog_image_request(request).unwrap();
            assert_eq!((epoch, catalog), (1, 3));
            let name = if let Some(cameras) = &media.cameras {
                match cameras.get(index as usize) {
                    Some(name) => *name,
                    None => return Error::INVALID.0,
                }
            } else {
                match index {
                    0 => "first.jpg",
                    1 if media.second_bytes.is_some() => "second.png",
                    _ => return Error::INVALID.0,
                }
            };
            body.extend_from_slice(name.as_bytes());
        }
        gallery::FETCH_OPEN => {
            let (epoch, catalog, index) = gallery::decode_fetch_open(request).unwrap();
            assert_eq!((epoch, catalog), (1, 3));
            assert!(index == 0 || (index == 1 && media.second_bytes.is_some()));
            media.current_index = index;
            media.fetch_indices.push(index);
            let expected = if index == 0 { "first.jpg" } else { "second.png" };
            let state = STATE.lock().unwrap();
            let texts = &state.as_ref().unwrap().texts;
            media.fetch_names_visible.push(texts.iter().rev().take(7).any(|text| text == expected));
            media.offset = 0;
            body.extend_from_slice(&2u32.to_le_bytes());
        }
        gallery::ENTITY_FETCH_OPEN => {
            let (epoch, entity) = gallery::decode_entity_fetch_open(request).unwrap();
            assert_eq!(epoch, 1);
            assert!(matches!(entity, "camera.garden" | "media_player.room"));
            media.camera_fetches.push(String::from(entity));
            media.offset = 0;
            body.extend_from_slice(&2u32.to_le_bytes());
        }
        gallery::FETCH_READ => {
            let (_, epoch, token, offset, capacity) = gallery::decode_fetch_request(request).unwrap();
            assert_eq!((epoch, token, offset as usize), (1, 2, media.offset));
            let bytes = if media.current_index == 0 { media.bytes } else { media.second_bytes.unwrap() };
            if media.offset == bytes.len() && media.fail_eof {
                media.eof_requested = true;
                status = Error::IO.0;
            } else {
                let count = (bytes.len() - media.offset).min(usize::from(capacity)).min(128);
                body.extend_from_slice(&bytes[media.offset..media.offset + count]);
                media.offset += count;
            }
        }
        gallery::FETCH_STOP => media.stops += 1,
        _ => return Error::INVALID.0,
    }
    let size = hati_core::document_wire::encode_response(&mut response, op, status, &body).unwrap();
    media.incoming.push_back((
        raw::IpcMessage { kind: esp32os_app::IPC_REPLY, peer, request_id: id, status: 0, length: size as u32 },
        response[..size].to_vec(),
    ));
    0
}
unsafe extern "C" fn ipc_reply(_: u32, _: u32, _: *const u8, _: u32) -> i32 {
    Error::UNSUPPORTED.0
}
unsafe extern "C" fn ipc_event(_: u32, bytes: *const u8, length: u32) -> i32 {
    let mut worker = WORKER.lock().unwrap();
    let worker = worker.as_mut().unwrap();
    if core::mem::take(&mut worker.busy_once) {
        return Error::BUSY.0;
    }
    let data = unsafe { core::slice::from_raw_parts(bytes, length as usize) }.to_vec();
    if matches!(hati_core::gallery_frame::decode(&data), Some(hati_core::gallery_frame::Request::Publish(_))) {
        worker.published += 1;
        if worker.published == 1 && *HANDOFF.lock().unwrap() {
            let mut command = vec![0; esp32os_app::IPC_MAX_PAYLOAD];
            let length = hati_core::gallery_worker::encode(
                hati_core::gallery_worker::Message::Open { generation: 1 },
                &mut command,
            )
            .unwrap();
            command.truncate(length);
            worker.incoming.push_back(command);
        }
    }
    if matches!(hati_core::gallery_worker::decode(&data), Some(hati_core::gallery_worker::Message::Failure { .. }))
        && worker.published == 0
        && *HANDOFF.lock().unwrap()
    {
        let mut command = vec![0; esp32os_app::IPC_MAX_PAYLOAD];
        let length =
            hati_core::gallery_worker::encode(hati_core::gallery_worker::Message::Open { generation: 1 }, &mut command)
                .unwrap();
        command.truncate(length);
        worker.incoming.push_back(command);
    }
    if matches!(
        hati_core::gallery_worker::decode(&data),
        Some(hati_core::gallery_worker::Message::Selection { generation: 1, index: 0 })
    ) && core::mem::take(&mut *HANDOFF.lock().unwrap())
    {
        let mut command = vec![0; esp32os_app::IPC_MAX_PAYLOAD];
        let length = hati_core::gallery_worker::encode(
            hati_core::gallery_worker::Message::Resume { generation: 1, index: 1 },
            &mut command,
        )
        .unwrap();
        command.truncate(length);
        worker.incoming.push_back(command);
    }
    if let Some(hati_core::gallery_worker::Message::Selection { generation, .. }) =
        hati_core::gallery_worker::decode(&data)
    {
        if *FULLSCREEN_TEST.lock().unwrap() {
            let mut command = vec![0; esp32os_app::IPC_MAX_PAYLOAD];
            let length = hati_core::gallery_worker::encode(
                hati_core::gallery_worker::Message::Acknowledge { generation },
                &mut command,
            )
            .unwrap();
            command.truncate(length);
            worker.incoming.push_back(command);
        }
    }
    worker.outgoing.push(data);
    0
}
unsafe extern "C" fn ipc_receive(message: *mut raw::IpcMessage, data: *mut u8, _: u32) -> i32 {
    if let Some(media) = MEDIA.lock().unwrap().as_mut() {
        if (media.delay_read && media.offset != 0) || (media.delay_eof && media.eof_requested) {
            media.delay_read = false;
            media.delay_eof = false;
            media.expose_event = true;
            return Error::EMPTY.0;
        }
        if let Some((info, bytes)) = media.incoming.pop_front() {
            unsafe {
                core::ptr::copy_nonoverlapping(bytes.as_ptr(), data, bytes.len());
                message.write(info);
            }
            return 0;
        }
        if WORKER.lock().unwrap().is_none() {
            return Error::EMPTY.0;
        }
    }
    if core::mem::take(&mut *DESKTOP_DISCONNECTED.lock().unwrap()) {
        unsafe {
            message.write(raw::IpcMessage {
                kind: esp32os_app::IPC_PEER_EXIT,
                peer: 42,
                request_id: 0,
                status: 0,
                length: 0,
            });
        }
        return 0;
    }
    if core::mem::take(&mut *FOREIGN_MESSAGE.lock().unwrap()) {
        unsafe {
            data.write(0xff);
            message.write(raw::IpcMessage {
                kind: esp32os_app::IPC_EVENT,
                peer: 99,
                request_id: 0,
                status: 0,
                length: 1,
            });
        }
        return 0;
    }
    let mut worker = WORKER.lock().unwrap();
    let worker = worker.as_mut().unwrap();
    let bytes = if let Some(bytes) = worker.incoming.pop_front() {
        bytes
    } else if worker.published >= worker.expected_published
        || (worker.stop_on_failure
            && worker.outgoing.iter().any(|bytes| {
                matches!(
                    hati_core::gallery_worker::decode(bytes),
                    Some(hati_core::gallery_worker::Message::Failure { .. })
                )
            }))
    {
        let mut bytes = vec![0; esp32os_app::IPC_MAX_PAYLOAD];
        let size = hati_core::gallery_worker::encode(hati_core::gallery_worker::Message::StopAll, &mut bytes).unwrap();
        bytes.truncate(size);
        bytes
    } else {
        return Error::EMPTY.0;
    };
    unsafe {
        core::ptr::copy_nonoverlapping(bytes.as_ptr(), data, bytes.len());
        message.write(raw::IpcMessage {
            kind: esp32os_app::IPC_EVENT,
            peer: 42,
            request_id: 0,
            status: 0,
            length: bytes.len() as u32,
        });
    }
    0
}
unsafe extern "C" fn ipc_cancel(_: u32) -> i32 {
    0
}
unsafe extern "C" fn ipc_watch(peer: u32) -> i32 {
    let mut peers = WATCHED_PEERS.lock().unwrap();
    if peers.contains(&peer) {
        return Error::BUSY.0;
    }
    peers.push(peer);
    0
}
unsafe extern "C" fn ipc_unwatch(peer: u32) -> i32 {
    let mut peers = WATCHED_PEERS.lock().unwrap();
    let Some(index) = peers.iter().position(|watched| *watched == peer) else { return Error::NO_PEER.0 };
    peers.remove(index);
    0
}
static IPC_V1: IpcV1 = IpcV1 {
    version: 1,
    struct_size: core::mem::size_of::<IpcV1>() as u32,
    publish: ipc_publish,
    unpublish: ipc_unpublish,
    discover: ipc_discover,
    request: ipc_request,
    reply: ipc_reply,
    event: ipc_event,
    receive: ipc_receive,
    cancel: ipc_cancel,
};
static IPC: IpcV2 = IpcV2 {
    base: IpcV1 {
        version: 2,
        struct_size: core::mem::size_of::<IpcV2>() as u32,
        publish: ipc_publish,
        unpublish: ipc_unpublish,
        discover: ipc_discover,
        request: ipc_request,
        reply: ipc_reply,
        event: ipc_event,
        receive: ipc_receive,
        cancel: ipc_cancel,
    },
    watch: ipc_watch,
    unwatch: ipc_unwatch,
};
unsafe extern "C" fn ipc_enable_event_wake() -> i32 { 0 }
unsafe extern "C" fn ipc_wait_ready(timeout: u32) -> i32 {
    let now = STATE.lock().unwrap().as_ref().unwrap().now_ms;
    let mut touch = LVGL_TOUCH_AT.lock().unwrap();
    if touch.is_some_and(|at| now >= at) {
        let mut bytes = [0; 5];
        let payload = esp32os_lvgl_protocol::encode_event(&mut bytes, esp32os_lvgl_protocol::ServiceEvent::Touch).unwrap();
        MEDIA.lock().unwrap().as_mut().unwrap().incoming.push_back((
            raw::IpcMessage { kind: esp32os_app::IPC_EVENT, peer: 44, length: payload.len() as u32, ..raw::IpcMessage::default() },
            payload.to_vec(),
        ));
        *touch = None;
    }
    drop(touch);
    if MEDIA.lock().unwrap().as_ref().is_some_and(|media| !media.incoming.is_empty()) {
        1
    } else {
        unsafe { sleep_ms(timeout) };
        0
    }
}
static IPC_V4: raw::IpcV4 = raw::IpcV4 {
    base: raw::IpcV3 {
        base: IpcV2 {
            base: IpcV1 {
                version: 4, struct_size: core::mem::size_of::<raw::IpcV4>() as u32,
                publish: ipc_publish, unpublish: ipc_unpublish, discover: ipc_discover,
                request: ipc_request, reply: ipc_reply, event: ipc_event, receive: ipc_receive, cancel: ipc_cancel,
            },
            watch: ipc_watch, unwatch: ipc_unwatch,
        },
        enable_event_wake: ipc_enable_event_wake,
    },
    wait_ready: ipc_wait_ready,
};
unsafe extern "C" fn get_interface(id: u32, version: u32, out: *mut *const c_void) -> i32 {
    let pointer = match (id, version) {
        (esp32os_app::CAP_CLOCK, 1) => (&CLOCK as *const ClockV1).cast(),
        (esp32os_app::CAP_CLOCK, 2) => (&CLOCK_V2 as *const ClockV2).cast(),
        (esp32os_app::CAP_IPC, 1) => (&IPC_V1 as *const IpcV1).cast(),
        (esp32os_app::CAP_IPC, 2) => (&IPC as *const IpcV2).cast(),
        (esp32os_app::CAP_IPC, 4) if LVGL_CAPTURE.lock().unwrap().is_some() => (&IPC_V4 as *const raw::IpcV4).cast(),
        (esp32os_app::CAP_SD_MEDIA, 1) => (&SD as *const SdMediaV1).cast(),
        (esp32os_app::CAP_SD_MEDIA, 2) => (&SD_V2 as *const raw::SdMediaV2).cast(),
        (esp32os_app::CAP_TEMP_MEDIA, 1) => (&TEMP_MEDIA as *const raw::TempMediaV1).cast(),
        (esp32os_app::CAP_RGB565, 1) => (&RGB as *const Rgb565V1).cast(),
        (esp32os_app::CAP_IMAGE_BUFFER, 1) => (&IMAGE_BUFFER as *const raw::ImageBufferV1).cast(),
        (esp32os_app::CAP_HARDWARE_JPEG, 1) if HARDWARE_JPEG.lock().unwrap().is_some() => {
            (&JPEG_HARDWARE as *const raw::HardwareJpegV1).cast()
        }
        _ => return Error::UNSUPPORTED.0,
    };
    unsafe {
        out.write(pointer);
    }
    0
}

fn launch() -> i32 {
    launch_with_arguments("gallery")
}

fn launch_with_arguments(arguments: &str) -> i32 {
    launch_kind(arguments, false)
}

fn launch_kind(arguments: &str, camera: bool) -> i32 {
    WATCHED_PEERS.lock().unwrap().clear();
    let extension = DiscoveryExtension {
        font: FontExtension {
            base: Api {
                abi_version: esp32os_app::ABI_VERSION,
                struct_size: core::mem::size_of::<DiscoveryExtension>() as u32,
                window,
                redraw,
                rectangle,
                text,
                button,
                event,
                file_read,
                file_write,
                alloc,
                free,
                log,
            },
            font_load,
            font_draw,
            font_free,
        },
        get_interface,
    };
    if camera {
        let app = unsafe { App::from_raw(&extension.font.base) }.unwrap();
        run_camera(&app, arguments).map_or_else(|error| error.0, |()| 0)
    } else {
        unsafe { esp32os_app_main(&extension.font.base, arguments.as_ptr(), arguments.len() as u32) }
    }
}

fn button_event(value: u32) -> raw::Event {
    raw::Event { kind: EVENT_BUTTON, value, ..raw::Event::default() }
}

#[test]
fn fullscreen_image_draws_bounded_multiline_batches_with_correct_pixels() {
    let _guard = TEST_LOCK.lock().unwrap();
    *STATE.lock().unwrap() = Some(State {
        events: VecDeque::new(),
        images: vec![],
        names: vec![],
        texts: Vec::new(),
        draws: 0,
        closes: 0,
        fail_next_read: false,
        fail_next_count: false,
        now_ms: 0,
    });
    *DRAW_CAPTURE.lock().unwrap() = Some(Vec::new());
    let extension = DiscoveryExtension {
        font: FontExtension {
            base: Api {
                abi_version: esp32os_app::ABI_VERSION,
                struct_size: core::mem::size_of::<DiscoveryExtension>() as u32,
                window,
                redraw,
                rectangle,
                text,
                button,
                event,
                file_read,
                file_write,
                alloc,
                free,
                log,
            },
            font_load,
            font_draw,
            font_free,
        },
        get_interface,
    };
    let app = unsafe { App::from_raw(&extension.font.base) }.unwrap();
    let pixels: Vec<u32> = (0..320 * 240).map(|i| if i % 2 == 0 { 0xffff0000 } else { 0x00000000 }).collect();
    assert_eq!(draw_image(&app, (320, 240), (320, 240), &pixels, "test", "", false), Ok(()));
    let capture = DRAW_CAPTURE.lock().unwrap().take().unwrap();
    assert_eq!(capture.len(), 3);
    let mut next_y = 0;
    for (x, y, width, height, bytes) in capture {
        assert_eq!((x, y, width), (0, next_y, 320));
        assert!(bytes.len() <= 65536);
        assert_eq!(bytes.len(), width as usize * height as usize * 2);
        assert!(bytes.chunks_exact(4).all(|pair| pair == [0, 0xf8, 0, 0]));
        next_y += height as i32;
    }
    assert_eq!(next_y, 240);
    *DRAW_FAIL_NEXT.lock().unwrap() = true;
    assert_eq!(draw_image(&app, (320, 240), (320, 240), &pixels, "test", "", false), Err(Error(-9)));
    *RECT_CAPTURE.lock().unwrap() = Some(Vec::new());
    assert_eq!(draw_image(&app, (320, 240), (1, 1), &[0xffffffff], "test", "", false), Ok(()));
    assert_eq!(RECT_CAPTURE.lock().unwrap().take().unwrap(), [(0, 0, 40, 240, 0), (280, 0, 40, 240, 0)]);
}

#[test]
fn chooser_reports_unavailable_sources_and_returns_after_sd_playback() {
    let _guard = TEST_LOCK.lock().unwrap();
    *STATE.lock().unwrap() = Some(State {
        events: VecDeque::from(vec![
            (button_event(CHOOSE_ENTITY), 0),
            (button_event(CHOOSE_SD), 0),
            (button_event(200), 0),
            (button_event(100), 0),
            (button_event(CLOSE), 0),
            (button_event(CLOSE), 0),
            (button_event(CLOSE), 0),
        ]),
        images: vec![PNG],
        names: vec!["first.png"],
        texts: Vec::new(),
        draws: 0,
        closes: 0,
        fail_next_read: false,
        fail_next_count: false,
        now_ms: 0,
    });
    assert_eq!(launch_with_arguments(""), 0);
    let state = STATE.lock().unwrap();
    let state = state.as_ref().unwrap();
    assert_eq!(state.texts.iter().filter(|text| *text == "Home Assistant sources are not ready").count(), 1);
    assert!(state.texts.iter().any(|text| text == "first.png"));
    assert!(state.texts.iter().filter(|text| *text == "HATi Gallery - choose source").count() >= 3);
    assert_eq!(state.closes, 1);
}

#[test]
fn sd_browser_navigates_folders_and_plays_the_selected_folder() {
    let _guard = TEST_LOCK.lock().unwrap();
    SD_OPEN_PATHS.lock().unwrap().clear();
    *STATE.lock().unwrap() = Some(State {
        events: VecDeque::from(vec![
            (button_event(CHOOSE_SD), 0),
            (button_event(200), 0),
            (button_event(200), 0),
            (button_event(101), 0),
            (button_event(100), 0),
            (button_event(CLOSE), 0),
            (button_event(CLOSE), 0),
            (button_event(CLOSE), 0),
        ]),
        images: vec![PNG],
        names: vec!["first.png"],
        texts: Vec::new(),
        draws: 0,
        closes: 0,
        fail_next_read: false,
        fail_next_count: false,
        now_ms: 0,
    });
    assert_eq!(launch_with_arguments(""), 0);
    assert_eq!(&*SD_OPEN_PATHS.lock().unwrap(), &["gallery"]);
    let state = STATE.lock().unwrap();
    let state = state.as_ref().unwrap();
    assert!(state.texts.iter().any(|text| text == "SD: /gallery/nested"));
    assert!(state.texts.iter().any(|text| text == "SD: /gallery"));
    assert!(state.texts.iter().any(|text| text == "first.png"));
}

#[test]
fn slideshow_controls_hide_and_reappear_on_touch() {
    let _guard = TEST_LOCK.lock().unwrap();
    for image in [PNG, GIF] {
        BUTTON_DRAWS.lock().unwrap().clear();
        *STATE.lock().unwrap() = Some(State {
            events: VecDeque::from(vec![
                (raw::Event::default(), 5_000),
                (raw::Event { kind: EVENT_POINTER, ..raw::Event::default() }, 6_000),
                (raw::Event { kind: EVENT_POINTER, ..raw::Event::default() }, 7_000),
                (raw::Event::default(), 11_999),
                (raw::Event::default(), 12_000),
                (button_event(CLOSE), 12_001),
            ]),
            images: vec![image],
            names: vec!["first.png"],
            texts: Vec::new(),
            draws: 0,
            closes: 0,
            fail_next_read: false,
            fail_next_count: false,
            now_ms: 0,
        });
        assert_eq!(launch_with_arguments("Gallery"), 0);
        let draws = BUTTON_DRAWS.lock().unwrap();
        let next: Vec<_> = draws.iter().filter(|(_, id)| *id == NEXT).map(|(time, _)| *time).collect();
        assert_eq!(next, vec![0, 0, 6_000]);
        assert!(draws.iter().any(|&(time, id)| time == 5_000 && id == CLOSE));
        assert!(draws.iter().any(|&(time, id)| time == 12_000 && id == CLOSE));
        assert!(STATE.lock().unwrap().as_ref().unwrap().texts.iter().any(|text| text == "SD: /Gallery"));
    }
}

#[test]
fn empty_folder_error_identifies_the_selected_folder() {
    let _guard = TEST_LOCK.lock().unwrap();
    *STATE.lock().unwrap() = Some(State {
        events: VecDeque::from(vec![(button_event(CLOSE), 0)]),
        images: vec![],
        names: vec![],
        texts: Vec::new(),
        draws: 0,
        closes: 0,
        fail_next_read: false,
        fail_next_count: false,
        now_ms: 0,
    });
    assert_eq!(launch_with_arguments("Gallery"), 0);
    let state = STATE.lock().unwrap();
    let texts = &state.as_ref().unwrap().texts;
    assert!(texts.iter().any(|text| text == "SD: /Gallery"));
    assert!(texts.iter().any(|text| text == "Cannot display image: source not found"));
}

fn media_state(bytes: &'static [u8]) -> MediaState {
    MediaState {
        incoming: VecDeque::new(),
        operations: Vec::new(),
        bytes,
        second_bytes: None,
        fetch_indices: Vec::new(),
        fetch_names_visible: Vec::new(),
        current_index: 0,
        root: "media-source://media_source/local",
        offset: 0,
        stops: 0,
        catalog_stops: 0,
        releases: 0,
        unpublishes: 0,
        fail_eof: false,
        delay_read: false,
        delay_eof: false,
        eof_requested: false,
        expose_event: false,
        has_folders: false,
        folder_depth: 0,
        rebased_to: None,
        acquire_busy_once: false,
        cameras: None,
        cancel_camera_scan: false,
        camera_fetches: Vec::new(),
    }
}

fn media_ui_state() -> State {
    State {
        events: VecDeque::from(vec![
            (button_event(CHOOSE_MEDIA), 0),
            (button_event(100), 0),
            (button_event(CLOSE), 0),
            (button_event(CLOSE), 0),
        ]),
        images: vec![],
        names: vec![],
        texts: Vec::new(),
        draws: 0,
        closes: 0,
        fail_next_read: false,
        fail_next_count: false,
        now_ms: 0,
    }
}

#[test]
fn camera_picker_pages_selects_and_returns_to_the_list() {
    let _guard = TEST_LOCK.lock().unwrap();
    let mut state = media_ui_state();
    state.events = VecDeque::from(vec![
        (button_event(sd_browser::PAGE_NEXT), 1),
        (button_event(sd_browser::ENTRY), 2),
        (button_event(CLOSE), 100),
        (button_event(CLOSE), 200),
    ]);
    *STATE.lock().unwrap() = Some(state);
    let mut media = media_state(BASELINE_JPEG);
    media.cameras = Some(vec!["camera.one", "camera.two", "camera.three", "camera.four", "camera.garden"]);
    *MEDIA.lock().unwrap() = Some(media);
    assert_eq!(launch_kind("", true), 0);
    {
        let state = STATE.lock().unwrap();
        let texts = &state.as_ref().unwrap().texts;
        assert!(texts.iter().any(|text| text == "camera.one"));
        assert!(texts.iter().any(|text| text == "camera.garden"));
    }
    let media = MEDIA.lock().unwrap().take().unwrap();
    assert_eq!(media.camera_fetches, ["camera.garden"]);
    let catalog_stop = media.operations.iter().position(|&op| op == gallery::CATALOG_STOP).unwrap();
    let fetch_open = media.operations.iter().position(|&op| op == gallery::ENTITY_FETCH_OPEN).unwrap();
    assert!(catalog_stop < fetch_open);
    assert_eq!((media.stops, media.catalog_stops, media.releases, media.unpublishes), (1, 1, 1, 1));
}

#[test]
fn lvgl_camera_streams_an_image_and_cleans_up_on_both_close_paths() {
    use esp32os_lvgl_protocol::{self as wire, Request};
    let _guard = TEST_LOCK.lock().unwrap();
    for service_closed in [false, true] {
        let mut state = media_ui_state();
        state.events.clear();
        *STATE.lock().unwrap() = Some(state);
        *MEDIA.lock().unwrap() = Some(media_state(BASELINE_JPEG));
        *LVGL_CAPTURE.lock().unwrap() = Some(LvglCapture {
            requests: Vec::new(), service_closed, picker_phase: None, interrupt_after_write: false,
            commits_until_close: 1, browse_phase: None, desktop_exit_after_commit: false,
        });
        assert_eq!(launch_kind("--lvgl --entity camera.garden", true), 0);
        let capture = LVGL_CAPTURE.lock().unwrap().take().unwrap();
        let requests: Vec<_> = capture.requests.iter().map(|bytes| wire::decode_request(bytes).unwrap()).collect();
        assert!(matches!(requests.first(), Some(Request::OpenScene { .. })));
        assert!(requests.iter().any(|request| matches!(request, Request::SceneButton { id: CLOSE, .. })));
        let mut image_size = None;
        let mut offset = 0usize;
        for request in &requests {
            match request {
                Request::ImageBegin { width, height, .. } => image_size = Some(usize::from(*width) * usize::from(*height) * 2),
                Request::ImageWrite { offset: at, bytes } => {
                    assert_eq!(*at as usize, offset);
                    assert!(!bytes.is_empty() && bytes.len() <= wire::MAX_IMAGE_CHUNK_BYTES);
                    offset += bytes.len();
                }
                _ => {}
            }
        }
        assert_eq!(Some(offset), image_size);
        let writes: Vec<_> = requests.iter().filter_map(|request| match request {
            Request::ImageWrite { bytes, .. } => Some(bytes.len()),
            _ => None,
        }).collect();
        assert!(writes[..writes.len().saturating_sub(1)].iter().all(|length| *length == wire::MAX_IMAGE_CHUNK_BYTES));
        assert!(requests.iter().any(|request| matches!(request, Request::ImageCommit)));
        assert_eq!(requests.iter().any(|request| matches!(request, Request::Close)), !service_closed);
        let media = MEDIA.lock().unwrap().take().unwrap();
        assert_eq!(media.camera_fetches, ["camera.garden"]);
        assert_eq!((media.stops, media.releases, media.unpublishes), (1, 1, 1));
        assert!(!WATCHED_PEERS.lock().unwrap().contains(&44));
    }
}

#[test]
fn lvgl_camera_picker_pages_opens_a_camera_and_returns() {
    let _guard = TEST_LOCK.lock().unwrap();
    let mut state = media_ui_state();
    state.events.clear();
    *STATE.lock().unwrap() = Some(state);
    let mut media = media_state(BASELINE_JPEG);
    media.cameras = Some(vec!["camera.one", "camera.two", "camera.three", "camera.four", "camera.garden"]);
    *MEDIA.lock().unwrap() = Some(media);
    *LVGL_CAPTURE.lock().unwrap() =
        Some(LvglCapture {
            requests: Vec::new(), service_closed: false, picker_phase: Some(0), interrupt_after_write: false,
            commits_until_close: 1, browse_phase: None, desktop_exit_after_commit: false,
        });
    assert_eq!(launch_kind("--lvgl", true), 0);
    let capture = LVGL_CAPTURE.lock().unwrap().take().unwrap();
    assert_eq!(capture.picker_phase, Some(3));
    let media = MEDIA.lock().unwrap().take().unwrap();
    assert_eq!(media.camera_fetches, ["camera.garden"]);
    assert_eq!((media.stops, media.catalog_stops, media.releases, media.unpublishes), (1, 1, 1, 1));
}

#[test]
fn lvgl_camera_cancels_staged_image_when_closed_mid_transfer() {
    use esp32os_lvgl_protocol::{self as wire, Request};
    let _guard = TEST_LOCK.lock().unwrap();
    let mut state = media_ui_state();
    state.events.clear();
    *STATE.lock().unwrap() = Some(state);
    *MEDIA.lock().unwrap() = Some(media_state(BASELINE_JPEG));
    *LVGL_CAPTURE.lock().unwrap() = Some(LvglCapture {
        requests: Vec::new(), service_closed: false, picker_phase: None, interrupt_after_write: true,
        commits_until_close: 1, browse_phase: None, desktop_exit_after_commit: false,
    });
    assert_eq!(launch_kind("--lvgl --entity camera.garden", true), 0);
    let capture = LVGL_CAPTURE.lock().unwrap().take().unwrap();
    let requests: Vec<_> = capture.requests.iter().map(|bytes| wire::decode_request(bytes).unwrap()).collect();
    assert!(requests.iter().any(|request| matches!(request, Request::ImageWrite { .. })));
    assert!(!requests.iter().any(|request| matches!(request, Request::ImageCommit)));
    assert!(matches!(requests.last(), Some(Request::Close)));
    let media = MEDIA.lock().unwrap().take().unwrap();
    assert_eq!((media.stops, media.releases, media.unpublishes), (1, 1, 1));
}

#[test]
fn lvgl_camera_navigation_refreshes_without_waiting_for_the_timer() {
    let _guard = TEST_LOCK.lock().unwrap();
    let mut state = media_ui_state();
    state.events = VecDeque::from([(button_event(NEXT), 500), (button_event(CLOSE), 1_500)]);
    *STATE.lock().unwrap() = Some(state);
    let mut media = media_state(BASELINE_JPEG);
    media.expose_event = true;
    *MEDIA.lock().unwrap() = Some(media);
    *LVGL_CAPTURE.lock().unwrap() = Some(LvglCapture {
        requests: Vec::new(), service_closed: false, picker_phase: None, interrupt_after_write: false,
        commits_until_close: usize::MAX, browse_phase: None, desktop_exit_after_commit: false,
    });
    assert_eq!(launch_kind("--lvgl --entity camera.garden", true), 0);
    let media = MEDIA.lock().unwrap().take().unwrap();
    assert_eq!(media.camera_fetches, ["camera.garden", "camera.garden"]);
    assert!(STATE.lock().unwrap().as_ref().unwrap().now_ms < 2_000);
    LVGL_CAPTURE.lock().unwrap().take();
}

#[test]
fn lvgl_gallery_displays_entity_media_and_animated_gif() {
    use esp32os_lvgl_protocol::{self as wire, Request};
    let _guard = TEST_LOCK.lock().unwrap();
    for (arguments, bytes, gif) in [
        ("--lvgl --entity camera.garden", BASELINE_JPEG, false),
        ("--lvgl --media media-source://media_source/local", PNG, false),
        ("--lvgl --entity camera.garden", ANIMATED_GIF, true),
    ] {
        let mut state = media_ui_state();
        state.events.clear();
        *STATE.lock().unwrap() = Some(state);
        *MEDIA.lock().unwrap() = Some(media_state(bytes));
        *TEMP.lock().unwrap() = None;
        *LVGL_CAPTURE.lock().unwrap() = Some(LvglCapture {
            requests: Vec::new(), service_closed: false, picker_phase: None, interrupt_after_write: false,
            commits_until_close: if gif { 2 } else { 1 }, browse_phase: None, desktop_exit_after_commit: false,
        });
        assert_eq!(launch_with_arguments(arguments), 0);
        let capture = LVGL_CAPTURE.lock().unwrap().take().unwrap();
        let requests: Vec<_> = capture.requests.iter().map(|bytes| wire::decode_request(bytes).unwrap()).collect();
        assert!(requests.iter().any(|request| matches!(request, Request::ImageCommit)));
        assert_eq!(requests.iter().filter(|request| matches!(request, Request::ImageCommit)).count(), if gif { 2 } else { 1 });
        assert!(matches!(requests.last(), Some(Request::Close)));
        let media = MEDIA.lock().unwrap().take().unwrap();
        assert_eq!((media.stops, media.releases, media.unpublishes), (1, 1, 1));
        assert_eq!(media.catalog_stops, usize::from(arguments.contains("--media")));
        if gif {
            assert_eq!(TEMP.lock().unwrap().as_ref().unwrap().closes, 1);
        }
    }
}

#[test]
fn lvgl_gallery_retains_previous_image_when_refreshing_controls() {
    use esp32os_lvgl_protocol::{self as wire, Request};
    let _guard = TEST_LOCK.lock().unwrap();
    let mut state = media_ui_state();
    state.events.clear();
    *STATE.lock().unwrap() = Some(state);
    *MEDIA.lock().unwrap() = Some(media_state(BASELINE_JPEG));
    *LVGL_CAPTURE.lock().unwrap() = Some(LvglCapture {
        requests: Vec::new(), service_closed: false, picker_phase: None, interrupt_after_write: false,
        commits_until_close: 2, browse_phase: None, desktop_exit_after_commit: false,
    });
    assert_eq!(launch_with_arguments("--lvgl --entity camera.garden"), 0);
    let capture = LVGL_CAPTURE.lock().unwrap().take().unwrap();
    let requests: Vec<_> = capture.requests.iter().map(|bytes| wire::decode_request(bytes).unwrap()).collect();
    let commits: Vec<_> = requests.iter().enumerate()
        .filter_map(|(index, request)| (*request == Request::ImageCommit).then_some(index))
        .collect();
    assert_eq!(commits.len(), 2);
    let between = &requests[commits[0] + 1..commits[1]];
    assert!(between.contains(&Request::SceneClearWidgets));
    assert!(!between.contains(&Request::SceneClear));
    MEDIA.lock().unwrap().take();
}

#[test]
fn lvgl_image_errors_show_the_reason_and_log_the_entity() {
    use esp32os_lvgl_protocol::{self as wire, Request};
    let _guard = TEST_LOCK.lock().unwrap();
    for camera in [false, true] {
        LOGS.lock().unwrap().clear();
        let mut state = media_ui_state();
        state.events = VecDeque::from([(button_event(CLOSE), 500)]);
        *STATE.lock().unwrap() = Some(state);
        let mut media = media_state(BASELINE_JPEG);
        media.fail_eof = true;
        media.expose_event = true;
        *MEDIA.lock().unwrap() = Some(media);
        *LVGL_CAPTURE.lock().unwrap() = Some(LvglCapture {
            requests: Vec::new(), service_closed: false, picker_phase: None, interrupt_after_write: false,
            commits_until_close: usize::MAX, browse_phase: None, desktop_exit_after_commit: false,
        });
        assert_eq!(launch_kind("--lvgl --entity camera.garden", camera), 0);
        let capture = LVGL_CAPTURE.lock().unwrap().take().unwrap();
        assert!(capture.requests.iter().any(|bytes| matches!(
            wire::decode_request(bytes),
            Ok(Request::SceneLabel { text: "Cannot display image: read or connection failed", .. })
        )));
        assert!(LOGS.lock().unwrap().iter().any(|line| line.contains("camera.garden") && line.contains("code=-9")));
        MEDIA.lock().unwrap().take();
    }
}

#[test]
fn lvgl_media_controls_hide_and_reappear_on_service_touch() {
    use esp32os_lvgl_protocol::{self as wire, Request};
    let _guard = TEST_LOCK.lock().unwrap();
    for camera in [false, true] {
        let mut state = media_ui_state();
        state.events = VecDeque::from([(button_event(CLOSE), 6_000)]);
        *STATE.lock().unwrap() = Some(state);
        let mut media = media_state(BASELINE_JPEG);
        media.expose_event = true;
        *MEDIA.lock().unwrap() = Some(media);
        *LVGL_TOUCH_AT.lock().unwrap() = Some(5_500);
        *LVGL_CAPTURE.lock().unwrap() = Some(LvglCapture {
            requests: Vec::new(), service_closed: false, picker_phase: None, interrupt_after_write: false,
            commits_until_close: usize::MAX, browse_phase: None, desktop_exit_after_commit: false,
        });
        assert_eq!(launch_kind("--lvgl --entity camera.garden", camera), 0);
        let capture = LVGL_CAPTURE.lock().unwrap().take().unwrap();
        let requests: Vec<_> = capture.requests.iter().map(|bytes| wire::decode_request(bytes).unwrap()).collect();
        let first = requests.iter().position(|request| *request == Request::ImageCommit).unwrap();
        let clears: Vec<_> = requests.iter().enumerate().skip(first + 1)
            .filter_map(|(index, request)| (*request == Request::SceneClearWidgets).then_some(index))
            .collect();
        assert!(clears.len() >= 2);
        assert!(requests[clears[0] + 1..clears[1]].iter().any(|request| matches!(request, Request::SceneButton { id: CLOSE, .. })));
        assert!(!requests[clears[0] + 1..clears[1]].iter().any(|request| matches!(request, Request::SceneButton { id: NEXT, .. })));
        assert!(requests[clears[1] + 1..].iter().any(|request| matches!(request, Request::SceneButton { id: NEXT, .. })));
        assert_eq!(*LVGL_TOUCH_AT.lock().unwrap(), None);
        MEDIA.lock().unwrap().take();
    }
}

#[test]
fn lvgl_gallery_browses_home_assistant_folders() {
    let _guard = TEST_LOCK.lock().unwrap();
    let mut state = media_ui_state();
    state.events.clear();
    *STATE.lock().unwrap() = Some(state);
    let mut media = media_state(PNG);
    media.has_folders = true;
    *MEDIA.lock().unwrap() = Some(media);
    *LVGL_CAPTURE.lock().unwrap() = Some(LvglCapture {
        requests: Vec::new(), service_closed: false, picker_phase: None, interrupt_after_write: false,
        commits_until_close: 1, browse_phase: Some(0), desktop_exit_after_commit: false,
    });
    assert_eq!(launch_with_arguments("--lvgl --browse"), 0);
    let capture = LVGL_CAPTURE.lock().unwrap().take().unwrap();
    assert_eq!(capture.browse_phase, Some(2));
    let media = MEDIA.lock().unwrap().take().unwrap();
    assert_eq!(media.rebased_to, Some(1));
    assert_eq!((media.stops, media.catalog_stops, media.releases, media.unpublishes), (1, 1, 1, 1));
}

#[test]
fn lvgl_gallery_displays_sd_images_without_acquiring_media_service() {
    use esp32os_lvgl_protocol::{self as wire, Request};
    let _guard = TEST_LOCK.lock().unwrap();
    for (name, bytes) in [("photo.jpg", BASELINE_JPEG), ("photo.png", PNG), ("animation.gif", ANIMATED_GIF)] {
        let mut state = media_ui_state();
        state.events.clear();
        state.images = vec![bytes];
        state.names = vec![name];
        *STATE.lock().unwrap() = Some(state);
        *MEDIA.lock().unwrap() = Some(media_state(PNG));
        *LVGL_CAPTURE.lock().unwrap() = Some(LvglCapture {
            requests: Vec::new(), service_closed: false, picker_phase: None, interrupt_after_write: false,
            commits_until_close: 1, browse_phase: None, desktop_exit_after_commit: false,
        });
        assert_eq!(launch_with_arguments("--lvgl --sd gallery"), 0);
        let capture = LVGL_CAPTURE.lock().unwrap().take().unwrap();
        assert!(capture.requests.iter().any(|bytes| wire::decode_request(bytes) == Ok(Request::ImageCommit)));
        let media = MEDIA.lock().unwrap().take().unwrap();
        assert!(media.operations.is_empty());
        assert_eq!((media.releases, media.unpublishes), (0, 1));
        assert_eq!(STATE.lock().unwrap().as_ref().unwrap().closes, 1);
    }
}

#[test]
fn lvgl_gallery_browses_sd_folders_and_returns_after_playback() {
    let _guard = TEST_LOCK.lock().unwrap();
    let mut state = media_ui_state();
    state.events.clear();
    state.images = vec![PNG];
    state.names = vec!["photo.png"];
    *STATE.lock().unwrap() = Some(state);
    SD_OPEN_PATHS.lock().unwrap().clear();
    *MEDIA.lock().unwrap() = Some(media_state(PNG));
    *LVGL_CAPTURE.lock().unwrap() = Some(LvglCapture {
        requests: Vec::new(), service_closed: false, picker_phase: None, interrupt_after_write: false,
        commits_until_close: 1, browse_phase: Some(0), desktop_exit_after_commit: false,
    });
    assert_eq!(launch_with_arguments("--lvgl --sd-browse"), 0);
    assert_eq!(LVGL_CAPTURE.lock().unwrap().take().unwrap().browse_phase, Some(3));
    assert_eq!(*SD_OPEN_PATHS.lock().unwrap(), ["gallery"]);
    assert!(MEDIA.lock().unwrap().take().unwrap().operations.is_empty());
}

#[test]
fn camera_picker_handles_empty_catalog_and_cancellation_during_discovery() {
    let _guard = TEST_LOCK.lock().unwrap();
    for cancel in [false, true] {
        let mut state = media_ui_state();
        state.events = VecDeque::from(vec![(button_event(CLOSE), if cancel { 0 } else { 1 })]);
        *STATE.lock().unwrap() = Some(state);
        let mut media = media_state(BASELINE_JPEG);
        media.cameras = Some(vec![]);
        media.cancel_camera_scan = cancel;
        *MEDIA.lock().unwrap() = Some(media);
        assert_eq!(launch_kind("", true), 0);
        if !cancel {
            assert!(STATE.lock().unwrap().as_ref().unwrap().texts.iter().any(|text| text == "No cameras found"));
        }
        let media = MEDIA.lock().unwrap().take().unwrap();
        assert!(media.camera_fetches.is_empty());
        assert_eq!((media.catalog_stops, media.releases, media.unpublishes), (1, 1, 1));
    }
}

#[test]
fn ha_slideshow_controls_follow_touch_and_timeout() {
    let _guard = TEST_LOCK.lock().unwrap();
    BUTTON_DRAWS.lock().unwrap().clear();
    let mut state = media_ui_state();
    state.events = VecDeque::from(vec![
        (raw::Event::default(), 5_000),
        (raw::Event { kind: EVENT_POINTER, ..raw::Event::default() }, 6_000),
        (raw::Event::default(), 11_000),
        (button_event(CLOSE), 11_001),
    ]);
    *STATE.lock().unwrap() = Some(state);
    *MEDIA.lock().unwrap() = Some(media_state(PNG));
    assert_eq!(launch_with_arguments("--media media-source://media_source/local"), 0);
    let draws = BUTTON_DRAWS.lock().unwrap();
    let next: Vec<_> = draws.iter().filter(|(_, id)| *id == NEXT).map(|(time, _)| *time).collect();
    assert_eq!(next, vec![0, 0, 6_000]);
    assert!(draws.iter().any(|&(time, id)| time == 11_000 && id == CLOSE));
    *MEDIA.lock().unwrap() = None;
}

#[test]
fn ha_slideshow_keeps_the_image_while_loading_the_next() {
    let _guard = TEST_LOCK.lock().unwrap();
    let mut state = media_ui_state();
    state.events = VecDeque::from(vec![
        (raw::Event::default(), 5_000),
        (raw::Event { kind: EVENT_POINTER, ..raw::Event::default() }, 6_000),
        (button_event(NEXT), 6_001),
        (button_event(CLOSE), 7_000),
    ]);
    *STATE.lock().unwrap() = Some(state);
    let mut media = media_state(PNG);
    media.second_bytes = Some(PNG);
    *MEDIA.lock().unwrap() = Some(media);
    assert_eq!(launch_with_arguments("--media media-source://media_source/local"), 0);
    assert_eq!(
        STATE.lock().unwrap().as_ref().unwrap().texts.iter().filter(|text| *text == "Loading image...").count(),
        1
    );
    assert_eq!(MEDIA.lock().unwrap().take().unwrap().fetch_indices, [0, 1]);
}

#[test]
fn ha_next_after_unsupported_image_displays_next_picture() {
    let _guard = TEST_LOCK.lock().unwrap();
    let mut state = media_ui_state();
    state.events = VecDeque::from(vec![
        (raw::Event::default(), 5_000),
        (raw::Event { kind: EVENT_POINTER, ..raw::Event::default() }, 6_000),
        (button_event(NEXT), 6_001),
        (button_event(CLOSE), 7_000),
    ]);
    *STATE.lock().unwrap() = Some(state);
    let mut media = media_state(PROGRESSIVE_JPEG);
    media.second_bytes = Some(PNG);
    *MEDIA.lock().unwrap() = Some(media);
    assert_eq!(launch_with_arguments("--media media-source://media_source/local"), 0);
    let state = STATE.lock().unwrap();
    let texts = &state.as_ref().unwrap().texts;
    assert!(texts.iter().any(|text| text == "Unsupported image format"));
    assert!(texts.iter().any(|text| text == "second.png"));
    assert!(texts.iter().filter(|text| *text == "first.jpg").count() >= 2);
    let media = MEDIA.lock().unwrap().take().unwrap();
    assert_eq!(media.fetch_indices, [0, 1]);
    assert_eq!(media.fetch_names_visible, [true, true]);
}

#[test]
fn standalone_media_decodes_and_releases_services_resources() {
    let _guard = TEST_LOCK.lock().unwrap();
    *STATE.lock().unwrap() = Some(media_ui_state());
    *MEDIA.lock().unwrap() = Some(media_state(PNG));
    assert_eq!(launch_with_arguments(""), 0);
    let state = STATE.lock().unwrap();
    let state = state.as_ref().unwrap();
    assert!(
        state.draws > 0,
        "texts: {:?}; operations: {:?}",
        state.texts,
        MEDIA.lock().unwrap().as_ref().unwrap().operations
    );
    assert!(state.texts.iter().any(|text| text == "first.jpg"));
    let media = MEDIA.lock().unwrap().take().unwrap();
    assert_eq!((media.stops, media.catalog_stops, media.releases, media.unpublishes), (1, 1, 1, 1));
}

#[test]
fn ha_browser_navigates_folders_and_plays_the_selected_folder() {
    let _guard = TEST_LOCK.lock().unwrap();
    let mut state = media_ui_state();
    state.events = VecDeque::from(vec![
        (button_event(CHOOSE_MEDIA), 0),
        (button_event(200), 0),
        (button_event(200), 0),
        (button_event(101), 0),
        (button_event(100), 0),
        (button_event(CLOSE), 0),
        (button_event(CLOSE), 0),
    ]);
    *STATE.lock().unwrap() = Some(state);
    let mut media = media_state(PNG);
    media.has_folders = true;
    *MEDIA.lock().unwrap() = Some(media);
    assert_eq!(launch_with_arguments(""), 0);
    let state = STATE.lock().unwrap();
    let state = state.as_ref().unwrap();
    assert!(state.texts.iter().any(|text| text == "Synology Photos"));
    assert!(state.texts.iter().any(|text| text == "My media"));
    assert!(state.texts.iter().any(|text| text == "Family"));
    assert!(state.texts.iter().any(|text| text == "Holiday"));
    assert!(state.texts.iter().any(|text| text == "HA media: /Synology Photos"));
    assert!(state.texts.iter().any(|text| text == "first.jpg"));
    let media = MEDIA.lock().unwrap().take().unwrap();
    assert_eq!(media.rebased_to, Some(1));
    assert_eq!((media.stops, media.catalog_stops, media.releases), (1, 1, 1));
}

#[test]
fn media_argument_scans_the_requested_folder() {
    let _guard = TEST_LOCK.lock().unwrap();
    let mut state = media_ui_state();
    state.events = VecDeque::from(vec![(button_event(CLOSE), 0)]);
    *STATE.lock().unwrap() = Some(state);
    let mut media = media_state(BASELINE_JPEG);
    media.root = "media-source://media_source/local/photos";
    *MEDIA.lock().unwrap() = Some(media);
    assert_eq!(launch_with_arguments("--media media-source://media_source/local/photos"), 0);
    assert!(STATE.lock().unwrap().as_ref().unwrap().draws > 0);
    let media = MEDIA.lock().unwrap().take().unwrap();
    assert_eq!((media.stops, media.catalog_stops, media.releases, media.unpublishes), (1, 1, 1, 1));
}

#[test]
fn entity_argument_displays_stills_and_releases_resources() {
    let _guard = TEST_LOCK.lock().unwrap();
    for bytes in [PNG, BASELINE_JPEG] {
        let mut state = media_ui_state();
        state.events = VecDeque::from(vec![(button_event(CLOSE), 0)]);
        *STATE.lock().unwrap() = Some(state);
        *MEDIA.lock().unwrap() = Some(media_state(bytes));
        assert_eq!(launch_with_arguments("--entity camera.garden"), 0);
        let state = STATE.lock().unwrap();
        let state = state.as_ref().unwrap();
        assert!(state.draws > 0);
        assert!(state.texts.iter().any(|text| text == "camera.garden"));
        let media = MEDIA.lock().unwrap().take().unwrap();
        assert!(media.operations.contains(&gallery::ENTITY_FETCH_OPEN));
        assert!(!media.operations.contains(&gallery::CATALOG_START));
        assert_eq!((media.stops, media.catalog_stops, media.releases, media.unpublishes), (1, 0, 1, 1));
    }
}

#[test]
fn entity_argument_discards_image_after_eof_failure() {
    let _guard = TEST_LOCK.lock().unwrap();
    let mut state = media_ui_state();
    state.events = VecDeque::from(vec![(button_event(CLOSE), 0)]);
    *STATE.lock().unwrap() = Some(state);
    let mut media = media_state(PNG);
    media.fail_eof = true;
    *MEDIA.lock().unwrap() = Some(media);
    assert_eq!(launch_with_arguments("--entity camera.garden"), 0);
    assert_eq!(STATE.lock().unwrap().as_ref().unwrap().draws, 0);
    let media = MEDIA.lock().unwrap().take().unwrap();
    assert_eq!((media.stops, media.releases, media.unpublishes), (1, 1, 1));
}

#[test]
fn entity_artwork_is_fetched_again_after_refresh_interval() {
    let _guard = TEST_LOCK.lock().unwrap();
    let mut state = media_ui_state();
    state.events = VecDeque::from(vec![
        (
            raw::Event { kind: esp32os_app::EVENT_TIMEOUT, ..raw::Event::default() },
            u64::from(gallery::DEFAULT_INTERVAL_SECONDS) * 1_000,
        ),
        (button_event(CLOSE), u64::from(gallery::DEFAULT_INTERVAL_SECONDS) * 1_000),
    ]);
    *STATE.lock().unwrap() = Some(state);
    *MEDIA.lock().unwrap() = Some(media_state(PNG));
    assert_eq!(launch_with_arguments("--entity camera.garden"), 0);
    assert_eq!(
        STATE.lock().unwrap().as_ref().unwrap().texts.iter().filter(|text| *text == "Loading image...").count(),
        1
    );
    let media = MEDIA.lock().unwrap().take().unwrap();
    assert_eq!(media.operations.iter().filter(|&&op| op == gallery::ENTITY_FETCH_OPEN).count(), 2);
    assert_eq!((media.stops, media.releases, media.unpublishes), (2, 1, 1));
}

#[test]
fn media_gif_is_staged_and_validated_before_display() {
    let _guard = TEST_LOCK.lock().unwrap();
    for (bytes, fail_eof, expected_draw) in [
        (ANIMATED_GIF, false, true),
        (&ANIMATED_GIF[..ANIMATED_GIF.len() - 1], false, false),
        (ANIMATED_GIF, true, false),
    ] {
        let mut state = media_ui_state();
        state.events = VecDeque::from(vec![(button_event(CLOSE), 0)]);
        *STATE.lock().unwrap() = Some(state);
        let mut media = media_state(bytes);
        media.fail_eof = fail_eof;
        *MEDIA.lock().unwrap() = Some(media);
        *TEMP.lock().unwrap() = None;
        assert_eq!(launch_with_arguments("--media media-source://media_source/local"), 0);
        assert_eq!(STATE.lock().unwrap().as_ref().unwrap().draws > 0, expected_draw);
        let temp = TEMP.lock().unwrap().take().unwrap();
        assert_eq!(temp.closes, 1);
        assert_eq!(temp.sealed, !fail_eof);
        let media = MEDIA.lock().unwrap().take().unwrap();
        assert_eq!((media.stops, media.catalog_stops, media.releases, media.unpublishes), (1, 1, 1, 1));
    }
}

#[test]
fn entity_gif_uses_its_smaller_staging_limit() {
    let _guard = TEST_LOCK.lock().unwrap();
    let mut state = media_ui_state();
    state.events = VecDeque::from(vec![(button_event(CLOSE), 0)]);
    *STATE.lock().unwrap() = Some(state);
    *MEDIA.lock().unwrap() = Some(media_state(ANIMATED_GIF));
    *TEMP.lock().unwrap() = None;
    assert_eq!(launch_with_arguments("--entity camera.garden"), 0);
    assert!(STATE.lock().unwrap().as_ref().unwrap().draws > 0);
    let temp = TEMP.lock().unwrap().take().unwrap();
    assert_eq!((temp.maximum as usize, temp.closes), (gallery::MAX_IMAGE_ENTITY_BYTES, 1));
    let media = MEDIA.lock().unwrap().take().unwrap();
    assert_eq!((media.stops, media.releases, media.unpublishes), (1, 1, 1));
}

#[test]
fn media_gif_advances_beyond_the_first_frame() {
    let _guard = TEST_LOCK.lock().unwrap();
    let mut state = media_ui_state();
    state.events = VecDeque::from(vec![
        (raw::Event { kind: esp32os_app::EVENT_TIMEOUT, ..raw::Event::default() }, 1_000),
        (button_event(CLOSE), 2_000),
    ]);
    *STATE.lock().unwrap() = Some(state);
    *MEDIA.lock().unwrap() = Some(media_state(ANIMATED_GIF));
    *TEMP.lock().unwrap() = None;
    assert_eq!(launch_with_arguments("--media media-source://media_source/local"), 0);
    let state = STATE.lock().unwrap();
    let state = state.as_ref().unwrap();
    assert!(state.texts.iter().filter(|text| *text == "first.jpg").count() >= 2);
    let temp = TEMP.lock().unwrap().take().unwrap();
    assert_eq!(temp.closes, 1);
    MEDIA.lock().unwrap().take();
}

#[test]
fn standalone_media_does_not_draw_when_transport_fails_at_eof() {
    let _guard = TEST_LOCK.lock().unwrap();
    *STATE.lock().unwrap() = Some(media_ui_state());
    let mut media = media_state(PNG);
    media.fail_eof = true;
    *MEDIA.lock().unwrap() = Some(media);
    assert_eq!(launch_with_arguments(""), 0);
    let state = STATE.lock().unwrap();
    let state = state.as_ref().unwrap();
    assert_eq!(state.draws, 0);
    assert!(state.texts.iter().any(|text| text.contains("Cannot display image")));
    let media = MEDIA.lock().unwrap().take().unwrap();
    assert_eq!((media.stops, media.catalog_stops, media.releases, media.unpublishes), (1, 1, 1, 1));
}

#[test]
fn entity_io_error_is_understandable_and_logged_with_context() {
    let _guard = TEST_LOCK.lock().unwrap();
    LOGS.lock().unwrap().clear();
    let mut state = media_ui_state();
    state.events = VecDeque::from(vec![(button_event(CLOSE), 0)]);
    *STATE.lock().unwrap() = Some(state);
    let mut media = media_state(PNG);
    media.fail_eof = true;
    *MEDIA.lock().unwrap() = Some(media);
    assert_eq!(launch_with_arguments("--entity camera.garden"), 0);
    let state = STATE.lock().unwrap();
    let texts = &state.as_ref().unwrap().texts;
    assert!(texts.iter().any(|text| text == "Cannot display image: read or connection failed"), "{texts:?}");
    let logs = LOGS.lock().unwrap();
    assert!(logs.iter().any(|line| line.contains("camera.garden") && line.contains("code=-9")), "{logs:?}");
    MEDIA.lock().unwrap().take();
}

#[test]
fn standalone_media_keeps_close_touch_during_delayed_ipc() {
    let _guard = TEST_LOCK.lock().unwrap();
    *STATE.lock().unwrap() = Some(media_ui_state());
    let mut media = media_state(PNG);
    media.delay_read = true;
    *MEDIA.lock().unwrap() = Some(media);
    assert_eq!(launch_with_arguments(""), 0);
    assert_eq!(STATE.lock().unwrap().as_ref().unwrap().draws, 0);
    let media = MEDIA.lock().unwrap().take().unwrap();
    assert_eq!((media.stops, media.catalog_stops, media.releases, media.unpublishes), (1, 1, 1, 1));
}

#[test]
fn standalone_media_keeps_close_touch_when_a_delayed_fetch_fails() {
    let _guard = TEST_LOCK.lock().unwrap();
    *STATE.lock().unwrap() = Some(media_ui_state());
    let mut media = media_state(PNG);
    media.fail_eof = true;
    media.delay_eof = true;
    *MEDIA.lock().unwrap() = Some(media);
    assert_eq!(launch_with_arguments(""), 0);
    assert_eq!(STATE.lock().unwrap().as_ref().unwrap().draws, 0);
    let media = MEDIA.lock().unwrap().take().unwrap();
    assert_eq!((media.stops, media.catalog_stops, media.releases, media.unpublishes), (1, 1, 1, 1));
}

#[test]
fn displays_sd_gif_redraws_navigates_and_closes_folder() {
    let _guard = TEST_LOCK.lock().unwrap();
    *STATE.lock().unwrap() = Some(State {
        events: VecDeque::from(vec![
            (raw::Event { kind: EVENT_REDRAW, ..raw::Event::default() }, 0),
            (button_event(NEXT), 0),
            (button_event(CLOSE), 0),
        ]),
        images: vec![GIF, JPEG],
        names: vec!["first.gif", "second.jpg"],
        texts: Vec::new(),
        draws: 0,
        closes: 0,
        fail_next_read: false,
        fail_next_count: false,
        now_ms: 0,
    });
    assert_eq!(launch(), 0);
    let state = STATE.lock().unwrap();
    let state = state.as_ref().unwrap();
    assert!(state.draws > 3);
    assert!(state.texts.iter().filter(|text| *text == "first.gif").count() >= 2);
    assert_eq!(state.texts.iter().filter(|text| *text == "Loading image...").count(), 1);
    assert!(state.texts.iter().any(|text| text.contains("Cannot display image")));
    assert_eq!(state.closes, 1);
}

#[test]
fn displays_and_redraws_an_sd_png() {
    let _guard = TEST_LOCK.lock().unwrap();
    *STATE.lock().unwrap() = Some(State {
        events: VecDeque::from(vec![
            (raw::Event { kind: EVENT_REDRAW, ..raw::Event::default() }, 0),
            (button_event(CLOSE), 0),
        ]),
        images: vec![PNG],
        names: vec!["first.png"],
        texts: Vec::new(),
        draws: 0,
        closes: 0,
        fail_next_read: false,
        fail_next_count: false,
        now_ms: 0,
    });
    assert_eq!(launch(), 0);
    let state = STATE.lock().unwrap();
    let state = state.as_ref().unwrap();
    assert!(state.draws > 0);
    assert_eq!(state.texts.iter().filter(|text| *text == "first.png").count(), 3);
    assert_eq!(state.closes, 1);
}

#[test]
fn retries_after_sd_read_error_and_releases_folder() {
    let _guard = TEST_LOCK.lock().unwrap();
    *STATE.lock().unwrap() = Some(State {
        events: VecDeque::from(vec![(button_event(RETRY), 0), (button_event(CLOSE), 0)]),
        images: vec![GIF],
        names: vec!["first.gif"],
        texts: Vec::new(),
        draws: 0,
        closes: 0,
        fail_next_read: true,
        fail_next_count: false,
        now_ms: 0,
    });
    assert_eq!(launch(), 0);
    let state = STATE.lock().unwrap();
    let state = state.as_ref().unwrap();
    assert!(state.texts.iter().any(|text| text.contains("Cannot display image")));
    assert!(state.draws > 0);
    assert_eq!(state.closes, 1);
}

#[test]
fn retries_after_folder_count_error_and_reopens_folder() {
    let _guard = TEST_LOCK.lock().unwrap();
    *STATE.lock().unwrap() = Some(State {
        events: VecDeque::from(vec![(button_event(RETRY), 0), (button_event(CLOSE), 0)]),
        images: vec![PNG],
        names: vec!["first.png"],
        texts: Vec::new(),
        draws: 0,
        closes: 0,
        fail_next_read: false,
        fail_next_count: true,
        now_ms: 0,
    });
    assert_eq!(launch(), 0);
    let state = STATE.lock().unwrap();
    let state = state.as_ref().unwrap();
    assert!(state.texts.iter().any(|text| text.contains("Cannot display image")));
    assert!(state.draws > 0);
    assert_eq!(state.closes, 2);
}

#[test]
fn slideshow_advances_after_the_configured_interval() {
    let _guard = TEST_LOCK.lock().unwrap();
    *STATE.lock().unwrap() = Some(State {
        events: VecDeque::from(vec![(raw::Event::default(), 10_000), (button_event(CLOSE), 10_000)]),
        images: vec![GIF, GIF],
        names: vec!["first.gif", "second.gif"],
        texts: Vec::new(),
        draws: 0,
        closes: 0,
        fail_next_read: false,
        fail_next_count: false,
        now_ms: 0,
    });
    assert_eq!(launch(), 0);
    let state = STATE.lock().unwrap();
    let state = state.as_ref().unwrap();
    assert!(state.texts.iter().any(|text| text == "first.gif"));
    assert!(state.texts.iter().any(|text| text == "second.gif"));
    assert_eq!(state.closes, 1);
}

#[test]
fn worker_publishes_an_sd_png_after_ipc_backpressure() {
    use hati_core::{
        gallery_frame::{MemoryStage, Receiver},
        gallery_worker::{self, Message},
    };
    let _guard = TEST_LOCK.lock().unwrap();
    *STATE.lock().unwrap() = Some(State {
        events: VecDeque::new(),
        images: vec![PNG],
        names: vec!["first.png"],
        texts: Vec::new(),
        draws: 0,
        closes: 0,
        fail_next_read: false,
        fail_next_count: false,
        now_ms: 0,
    });
    let mut bytes = vec![0; esp32os_app::IPC_MAX_PAYLOAD];
    let length = gallery_worker::encode(
        Message::StartSd { generation: 1, width: 40, height: 40, interval: 10, folder: "gallery" },
        &mut bytes,
    )
    .unwrap();
    bytes.truncate(length);
    *WORKER.lock().unwrap() = Some(WorkerState {
        incoming: VecDeque::from(vec![bytes]),
        outgoing: Vec::new(),
        busy_once: true,
        published: 0,
        expected_published: 1,
        stop_on_failure: false,
        fail_at_ms: None,
        read_indices: Vec::new(),
        read_limit: 3,
        open_handles: 0,
        peak_handles: 0,
    });
    *FOREIGN_MESSAGE.lock().unwrap() = true;
    assert_eq!(launch_with_arguments("--preview-worker"), 0);
    let mut worker = WORKER.lock().unwrap();
    let worker = worker.take().unwrap();
    assert_eq!(gallery_worker::decode(&worker.outgoing[0]), Some(Message::Ready));
    let mut receiver = Receiver::new(MemoryStage::new(40 * 40 * 4), 7, 1, (40, 40)).unwrap();
    for data in &worker.outgoing[1..] {
        receiver.receive(7, data).unwrap();
    }
    let image = receiver.stage().visible().unwrap();
    assert!(!image.pixels.is_empty());
    assert_eq!(image.pixels.len(), usize::from(image.frame.width) * usize::from(image.frame.height) * 2);
    assert_eq!(STATE.lock().unwrap().as_ref().unwrap().closes, 1);
}

#[test]
fn worker_publishes_large_previews_with_psram_and_bounded_transfer_delays() {
    use hati_core::{
        gallery_frame::{self, MemoryStage, Receiver},
        gallery_worker::{self, Message},
    };
    let _guard = TEST_LOCK.lock().unwrap();
    for (bytes, name) in [(BASELINE_JPEG, "photo.jpg"), (PNG, "photo.png"), (GIF, "photo.gif")] {
        *STATE.lock().unwrap() = Some(State {
            events: VecDeque::new(),
            images: vec![bytes],
            names: vec![name],
            texts: Vec::new(),
            draws: 0,
            closes: 0,
            fail_next_read: false,
            fail_next_count: false,
            now_ms: 0,
        });
        let mut command = vec![0; esp32os_app::IPC_MAX_PAYLOAD];
        let length = gallery_worker::encode(
            Message::StartSd { generation: 1, width: 537, height: 468, interval: 60, folder: "gallery" },
            &mut command,
        )
        .unwrap();
        command.truncate(length);
        *WORKER.lock().unwrap() = Some(WorkerState {
            incoming: VecDeque::from(vec![command]),
            outgoing: Vec::new(),
            busy_once: true,
            published: 0,
            expected_published: 1,
            stop_on_failure: false,
            fail_at_ms: None,
            read_indices: Vec::new(),
            read_limit: 8192,
            open_handles: 0,
            peak_handles: 0,
        });
        let allocations = IMAGE_ALLOCATIONS.load(std::sync::atomic::Ordering::Relaxed);
        assert_eq!(launch_with_arguments("--preview-worker"), 0);
        assert!(IMAGE_ALLOCATIONS.load(std::sync::atomic::Ordering::Relaxed) > allocations, "{name}");
        assert!(IMAGE_BUFFERS.lock().unwrap().is_empty());
        let elapsed = STATE.lock().unwrap().as_ref().unwrap().now_ms;
        let worker = WORKER.lock().unwrap().take().unwrap();
        let mut receiver = Receiver::new(MemoryStage::new(537 * 468 * 4), 7, 1, (537, 468)).unwrap();
        for data in &worker.outgoing {
            if gallery_frame::decode(data).is_some() {
                receiver.receive(7, data).unwrap();
            }
        }
        let image = receiver.stage().visible().unwrap();
        assert!(image.frame.width == 537 || image.frame.height == 468);
        assert!(usize::from(image.frame.width) * usize::from(image.frame.height) > 40_000);
        let chunks = worker
            .outgoing
            .iter()
            .filter(|data| matches!(gallery_frame::decode(data), Some(gallery_frame::Request::Write { .. })))
            .count();
        assert!(chunks > 16);
        assert!(elapsed < chunks as u64 * 10, "transfer should batch chunks instead of sleeping after each one");
    }
}

#[test]
fn camera_worker_refreshes_jpeg_at_two_seconds_and_rejects_non_jpeg_without_pixels() {
    use hati_core::{
        gallery::Source,
        gallery_frame::{self, MemoryStage, Receiver},
        gallery_worker::{self, Message},
    };
    let _guard = TEST_LOCK.lock().unwrap();
    for (bytes, failure) in [(BASELINE_JPEG, false), (PNG, true)] {
        let mut state = media_ui_state();
        state.events.clear();
        *STATE.lock().unwrap() = Some(state);
        *MEDIA.lock().unwrap() = Some(media_state(bytes));
        let mut command = vec![0; esp32os_app::IPC_MAX_PAYLOAD];
        let length = gallery_worker::encode(
            Message::StartHa {
                generation: 1,
                width: 20,
                height: 20,
                interval: 2,
                source: Source::ImageEntity("camera.garden"),
            },
            &mut command,
        )
        .unwrap();
        command.truncate(length);
        *WORKER.lock().unwrap() = Some(WorkerState {
            incoming: VecDeque::from(vec![command]),
            outgoing: Vec::new(),
            busy_once: true,
            published: 0,
            expected_published: 2,
            stop_on_failure: failure,
            fail_at_ms: None,
            read_indices: Vec::new(),
            read_limit: 64,
            open_handles: 0,
            peak_handles: 0,
        });
        assert_eq!(launch_kind("--preview-worker", true), 0);
        let worker = WORKER.lock().unwrap().take().unwrap();
        let media = MEDIA.lock().unwrap().take().unwrap();
        assert_eq!(worker.published, if failure { 0 } else { 2 });
        assert_eq!(media.releases, if failure { 1 } else { 2 });
        assert_eq!(media.stops, media.releases);
        let state = STATE.lock().unwrap();
        assert_eq!(state.as_ref().unwrap().draws, 0);
        if !failure {
            assert!(state.as_ref().unwrap().now_ms >= 2_000);
        }
        let mut receiver = Receiver::new(MemoryStage::new(20 * 20 * 4), 7, 1, (20, 20)).unwrap();
        for wire in &worker.outgoing {
            if gallery_frame::decode(wire).is_some() {
                receiver.receive(7, wire).unwrap();
            }
        }
        assert_eq!(receiver.stage().visible().is_some(), !failure);
        if failure {
            assert!(worker.outgoing.iter().any(|wire| gallery_worker::decode(wire)
                == Some(Message::Failure { generation: 1, error: Error::UNSUPPORTED.0 })));
        }
    }
}

#[test]
fn camera_fullscreen_uses_a_camera_entity_and_closes_with_a_handoff_acknowledgement() {
    use hati_core::{
        gallery::Source,
        gallery_worker::{self, Message},
    };
    let _guard = TEST_LOCK.lock().unwrap();
    let mut state = media_ui_state();
    state.events = VecDeque::from(vec![(button_event(CLOSE), 0)]);
    *STATE.lock().unwrap() = Some(state);
    *MEDIA.lock().unwrap() = Some(media_state(BASELINE_JPEG));
    let mut command = vec![0; esp32os_app::IPC_MAX_PAYLOAD];
    let length = gallery_worker::encode(
        Message::FullscreenHa { generation: 7, index: 0, interval: 2, source: Source::ImageEntity("camera.garden") },
        &mut command,
    )
    .unwrap();
    command.truncate(length);
    *FULLSCREEN_TEST.lock().unwrap() = true;
    *WORKER.lock().unwrap() = Some(WorkerState {
        incoming: VecDeque::from(vec![command]),
        outgoing: Vec::new(),
        busy_once: false,
        published: 0,
        expected_published: usize::MAX,
        stop_on_failure: false,
        fail_at_ms: None,
        read_indices: Vec::new(),
        read_limit: 64,
        open_handles: 0,
        peak_handles: 0,
    });
    let result = launch_kind("--fullscreen-worker", true);
    *FULLSCREEN_TEST.lock().unwrap() = false;
    assert_eq!(result, 0);
    let worker = WORKER.lock().unwrap().take().unwrap();
    assert_eq!(
        gallery_worker::decode(worker.outgoing.last().unwrap()),
        Some(Message::Selection { generation: 7, index: 0 })
    );
    let media = MEDIA.lock().unwrap().take().unwrap();
    assert_eq!((media.stops, media.releases), (1, 1));
}

#[test]
fn lvgl_fullscreen_worker_shares_endpoint_and_acknowledges_selection() {
    use hati_core::{gallery::Source, gallery_worker::{self, Message}};
    let _guard = TEST_LOCK.lock().unwrap();
    for (camera, sd) in [(true, false), (false, false), (false, true)] {
        let mut state = media_ui_state();
        state.events.clear();
        state.images = vec![PNG, BASELINE_JPEG];
        state.names = vec!["first.png", "second.jpg"];
        *STATE.lock().unwrap() = Some(state);
        let mut media = media_state(BASELINE_JPEG);
        if !camera && !sd { media.second_bytes = Some(PNG); }
        *MEDIA.lock().unwrap() = Some(media);
        *LVGL_CAPTURE.lock().unwrap() = Some(LvglCapture {
            requests: Vec::new(), service_closed: false, picker_phase: None, interrupt_after_write: false,
            commits_until_close: 1, browse_phase: None, desktop_exit_after_commit: false,
        });
        let mut command = vec![0; esp32os_app::IPC_MAX_PAYLOAD];
        let start = if sd {
            Message::FullscreenStart { generation: 7, index: 1, interval: 10, folder: "gallery" }
        } else {
            Message::FullscreenHa {
                generation: 7,
                index: if camera { 0 } else { 1 },
                interval: if camera { 2 } else { 10 },
                source: if camera {
                    Source::ImageEntity("camera.garden")
                } else {
                    Source::MediaFolder("media-source://media_source/local")
                },
            }
        };
        let length = gallery_worker::encode(start, &mut command).unwrap();
        command.truncate(length);
        *FULLSCREEN_TEST.lock().unwrap() = true;
        *WORKER.lock().unwrap() = Some(WorkerState {
            incoming: VecDeque::from(vec![command]), outgoing: Vec::new(), busy_once: false,
            published: 0, expected_published: usize::MAX, stop_on_failure: false, fail_at_ms: None,
            read_indices: Vec::new(), read_limit: 64, open_handles: 0, peak_handles: 0,
        });
        let result = launch_kind("--lvgl-fullscreen-worker", camera);
        *FULLSCREEN_TEST.lock().unwrap() = false;
        assert_eq!(result, 0, "camera={camera}, sd={sd}");
        let worker = WORKER.lock().unwrap().take().unwrap();
        assert_eq!(
            gallery_worker::decode(worker.outgoing.last().unwrap()),
            Some(Message::Selection { generation: 7, index: if camera { 0 } else { 1 } })
        );
        assert_eq!(MEDIA.lock().unwrap().take().unwrap().unpublishes, 0);
        LVGL_CAPTURE.lock().unwrap().take();
    }
}

#[test]
fn lvgl_fullscreen_worker_closes_scene_when_panel_exits() {
    use hati_core::{gallery::Source, gallery_worker::{self, Message}};
    use esp32os_lvgl_protocol::{self as wire, Request};
    let _guard = TEST_LOCK.lock().unwrap();
    let mut state = media_ui_state();
    state.events.clear();
    *STATE.lock().unwrap() = Some(state);
    *MEDIA.lock().unwrap() = Some(media_state(BASELINE_JPEG));
    *LVGL_CAPTURE.lock().unwrap() = Some(LvglCapture {
        requests: Vec::new(), service_closed: false, picker_phase: None, interrupt_after_write: false,
        commits_until_close: 1, browse_phase: None, desktop_exit_after_commit: true,
    });
    let mut command = vec![0; esp32os_app::IPC_MAX_PAYLOAD];
    let length = gallery_worker::encode(
        Message::FullscreenHa { generation: 7, index: 0, interval: 2, source: Source::ImageEntity("camera.garden") },
        &mut command,
    ).unwrap();
    command.truncate(length);
    *WORKER.lock().unwrap() = Some(WorkerState {
        incoming: VecDeque::from(vec![command]), outgoing: Vec::new(), busy_once: false,
        published: 0, expected_published: usize::MAX, stop_on_failure: false, fail_at_ms: None,
        read_indices: Vec::new(), read_limit: 64, open_handles: 0, peak_handles: 0,
    });
    assert_eq!(launch_kind("--lvgl-fullscreen-worker", true), 0);
    let worker = WORKER.lock().unwrap().take().unwrap();
    assert_eq!(worker.outgoing.len(), 1);
    assert_eq!(gallery_worker::decode(&worker.outgoing[0]), Some(Message::Ready));
    let capture = LVGL_CAPTURE.lock().unwrap().take().unwrap();
    assert_eq!(wire::decode_request(capture.requests.last().unwrap()), Ok(Request::Close));
    assert_eq!(MEDIA.lock().unwrap().take().unwrap().releases, 1);
}

#[test]
fn worker_fetches_ha_sources_without_a_window_and_resumes_the_fullscreen_selection() {
    use hati_core::{
        gallery::Source,
        gallery_frame::{self, MemoryStage, Receiver},
        gallery_worker::{self, Message},
    };
    let _guard = TEST_LOCK.lock().unwrap();
    for (source, bytes, handoff, fail_eof) in [
        (Source::ImageEntity("camera.garden"), PNG, false, false),
        (Source::ImageEntity("media_player.room"), PNG, false, false),
        (Source::MediaFolder("media-source://media_source/local"), BASELINE_JPEG, true, false),
        (Source::ImageEntity("camera.garden"), ANIMATED_GIF, false, false),
        (Source::MediaFolder("media-source://media_source/local"), PNG, false, true),
    ] {
        let mut state = media_ui_state();
        state.events.clear();
        *STATE.lock().unwrap() = Some(state);
        let mut media = media_state(bytes);
        media.fail_eof = fail_eof;
        if handoff {
            media.second_bytes = Some(PNG);
        }
        *MEDIA.lock().unwrap() = Some(media);
        *TEMP.lock().unwrap() = None;
        let mut start = vec![0; esp32os_app::IPC_MAX_PAYLOAD];
        let size = gallery_worker::encode(
            Message::StartHa { generation: 1, width: 20, height: 20, interval: 60, source },
            &mut start,
        )
        .unwrap();
        start.truncate(size);
        *HANDOFF.lock().unwrap() = handoff;
        *WORKER.lock().unwrap() = Some(WorkerState {
            incoming: VecDeque::from(vec![start]),
            outgoing: Vec::new(),
            busy_once: true,
            published: 0,
            expected_published: if handoff || bytes == ANIMATED_GIF { 2 } else { 1 },
            stop_on_failure: fail_eof,
            fail_at_ms: None,
            read_indices: Vec::new(),
            read_limit: 64,
            open_handles: 0,
            peak_handles: 0,
        });
        assert_eq!(launch_with_arguments("--preview-worker"), 0);
        let worker = WORKER.lock().unwrap().take().unwrap();
        let media = MEDIA.lock().unwrap().take().unwrap();
        assert_eq!(STATE.lock().unwrap().as_ref().unwrap().draws, 0, "previews must not draw fullscreen");
        assert_eq!(media.releases, if handoff { 2 } else { 1 });
        assert_eq!(media.stops, media.releases);
        assert_eq!(media.catalog_stops, if matches!(source, Source::MediaFolder(_)) { media.releases } else { 0 });
        let mut receiver = Receiver::new(MemoryStage::new(20 * 20 * 4), 7, 1, (20, 20)).unwrap();
        for wire in &worker.outgoing {
            if gallery_frame::decode(wire).is_some() {
                receiver.receive(7, wire).unwrap();
            }
        }
        if fail_eof {
            assert!(receiver.stage().visible().is_none());
            assert_eq!(worker.published, 0);
        } else {
            assert!(receiver.stage().visible().is_some());
        }
        if handoff {
            assert_eq!(media.fetch_indices, [0, 1]);
            assert!(
                worker
                    .outgoing
                    .iter()
                    .any(|wire| gallery_worker::decode(wire) == Some(Message::Selection { generation: 1, index: 0 }))
            );
        }
        if bytes == ANIMATED_GIF {
            assert_eq!(TEMP.lock().unwrap().as_ref().unwrap().closes, 1);
        }
        *TEMP.lock().unwrap() = None;
    }
}

#[test]
fn worker_opens_a_busy_preview_and_retries_after_fullscreen() {
    use hati_core::{
        gallery::Source,
        gallery_worker::{self, Message},
    };
    let _guard = TEST_LOCK.lock().unwrap();
    let mut state = media_ui_state();
    state.events.clear();
    *STATE.lock().unwrap() = Some(state);
    let mut media = media_state(PNG);
    media.acquire_busy_once = true;
    media.second_bytes = Some(PNG);
    *MEDIA.lock().unwrap() = Some(media);
    let mut start = vec![0; esp32os_app::IPC_MAX_PAYLOAD];
    let size = gallery_worker::encode(
        Message::StartHa {
            generation: 1,
            width: 20,
            height: 20,
            interval: 60,
            source: Source::MediaFolder("media-source://media_source/local"),
        },
        &mut start,
    )
    .unwrap();
    start.truncate(size);
    *HANDOFF.lock().unwrap() = true;
    *WORKER.lock().unwrap() = Some(WorkerState {
        incoming: VecDeque::from(vec![start]),
        outgoing: Vec::new(),
        busy_once: false,
        published: 0,
        expected_published: 1,
        stop_on_failure: false,
        fail_at_ms: None,
        read_indices: Vec::new(),
        read_limit: 64,
        open_handles: 0,
        peak_handles: 0,
    });
    let result = launch_with_arguments("--preview-worker");
    let worker = WORKER.lock().unwrap().take().unwrap();
    let media = MEDIA.lock().unwrap().take().unwrap();
    *HANDOFF.lock().unwrap() = false;
    assert!(
        worker
            .outgoing
            .iter()
            .any(|wire| gallery_worker::decode(wire) == Some(Message::Failure { generation: 1, error: Error::BUSY.0 }))
    );
    assert!(
        worker
            .outgoing
            .iter()
            .any(|wire| gallery_worker::decode(wire) == Some(Message::Selection { generation: 1, index: 0 })),
        "touch must open fullscreen even when the preview has not loaded"
    );
    assert_eq!(result, 0);
    assert_eq!(worker.published, 1);
    assert_eq!(media.fetch_indices, [1]);
    assert_eq!(media.releases, 1);
}

#[test]
fn ha_fullscreen_opens_the_preview_selection_and_reports_the_final_selection() {
    use hati_core::{
        gallery::Source,
        gallery_worker::{self, Message},
    };
    let _guard = TEST_LOCK.lock().unwrap();
    let mut state = media_ui_state();
    state.events = VecDeque::from(vec![(button_event(NEXT), 0), (button_event(CLOSE), 0)]);
    *STATE.lock().unwrap() = Some(state);
    let mut media = media_state(BASELINE_JPEG);
    media.second_bytes = Some(PNG);
    *MEDIA.lock().unwrap() = Some(media);
    let mut start = vec![0; esp32os_app::IPC_MAX_PAYLOAD];
    let size = gallery_worker::encode(
        Message::FullscreenHa {
            generation: 7,
            index: 1,
            interval: 60,
            source: Source::MediaFolder("media-source://media_source/local"),
        },
        &mut start,
    )
    .unwrap();
    start.truncate(size);
    *FULLSCREEN_TEST.lock().unwrap() = true;
    *WORKER.lock().unwrap() = Some(WorkerState {
        incoming: VecDeque::from(vec![start]),
        outgoing: Vec::new(),
        busy_once: false,
        published: 0,
        expected_published: usize::MAX,
        stop_on_failure: false,
        fail_at_ms: None,
        read_indices: Vec::new(),
        read_limit: 64,
        open_handles: 0,
        peak_handles: 0,
    });
    assert_eq!(launch_with_arguments("--fullscreen-worker"), 0);
    *FULLSCREEN_TEST.lock().unwrap() = false;
    let worker = WORKER.lock().unwrap().take().unwrap();
    let media = MEDIA.lock().unwrap().take().unwrap();
    assert_eq!(media.fetch_indices, [1, 0]);
    assert_eq!(media.releases, 1);
    assert_eq!(media.catalog_stops, 1);
    assert_eq!(media.unpublishes, 0, "fullscreen IPC endpoint belongs to the handoff link");
    assert_eq!(
        gallery_worker::decode(worker.outgoing.last().unwrap()),
        Some(Message::Selection { generation: 7, index: 0 })
    );
}

#[test]
fn worker_shares_folder_handles_between_animated_previews() {
    use hati_core::gallery_worker::{self, Message};
    let _guard = TEST_LOCK.lock().unwrap();
    *STATE.lock().unwrap() = Some(State {
        events: VecDeque::new(),
        images: vec![GIF],
        names: vec!["first.gif"],
        texts: Vec::new(),
        draws: 0,
        closes: 0,
        fail_next_read: false,
        fail_next_count: false,
        now_ms: 0,
    });
    let mut incoming = VecDeque::new();
    for generation in 1..=5 {
        let mut bytes = vec![0; esp32os_app::IPC_MAX_PAYLOAD];
        let length = gallery_worker::encode(
            Message::StartSd { generation, width: 10, height: 10, interval: 10, folder: "gallery" },
            &mut bytes,
        )
        .unwrap();
        bytes.truncate(length);
        incoming.push_back(bytes);
    }
    *WORKER.lock().unwrap() = Some(WorkerState {
        incoming,
        outgoing: Vec::new(),
        busy_once: false,
        published: 0,
        expected_published: 5,
        stop_on_failure: false,
        fail_at_ms: None,
        read_indices: Vec::new(),
        read_limit: usize::MAX,
        open_handles: 0,
        peak_handles: 0,
    });
    assert_eq!(launch_with_arguments("--preview-worker"), 0);
    let worker = WORKER.lock().unwrap().take().unwrap();
    assert_eq!(worker.published, 5);
    assert_eq!(worker.peak_handles, 1);
    assert_eq!(worker.open_handles, 0);
    assert!(
        !worker.outgoing.iter().any(|bytes| matches!(gallery_worker::decode(bytes), Some(Message::Failure { .. })))
    );
}

#[test]
fn worker_advances_gif_after_releasing_its_folder_handle() {
    use hati_core::{
        gallery_frame,
        gallery_worker::{self, Message},
    };
    let _guard = TEST_LOCK.lock().unwrap();
    *STATE.lock().unwrap() = Some(State {
        events: VecDeque::new(),
        images: vec![ANIMATED_GIF],
        names: vec!["animated.gif"],
        texts: Vec::new(),
        draws: 0,
        closes: 0,
        fail_next_read: false,
        fail_next_count: false,
        now_ms: 0,
    });
    let mut bytes = vec![0; esp32os_app::IPC_MAX_PAYLOAD];
    let length = gallery_worker::encode(
        Message::StartSd { generation: 1, width: 20, height: 20, interval: 60, folder: "gallery" },
        &mut bytes,
    )
    .unwrap();
    bytes.truncate(length);
    *WORKER.lock().unwrap() = Some(WorkerState {
        incoming: VecDeque::from(vec![bytes]),
        outgoing: Vec::new(),
        busy_once: false,
        published: 0,
        expected_published: 4,
        stop_on_failure: false,
        fail_at_ms: None,
        read_indices: Vec::new(),
        read_limit: 64,
        open_handles: 0,
        peak_handles: 0,
    });
    assert_eq!(launch_with_arguments("--preview-worker"), 0);
    let worker = WORKER.lock().unwrap().take().unwrap();
    let sequences: Vec<_> = worker
        .outgoing
        .iter()
        .filter_map(|bytes| match gallery_frame::decode(bytes) {
            Some(gallery_frame::Request::Publish(frame)) => Some(frame.sequence),
            _ => None,
        })
        .collect();
    assert_eq!(sequences, [1, 2, 3, 4]);
    assert_eq!(worker.peak_handles, 1);
    assert_eq!(worker.open_handles, 0);
    assert!(STATE.lock().unwrap().as_ref().unwrap().closes >= 2);
}

#[test]
fn jpeg_uses_hardware_and_falls_back_to_software() {
    let _guard = TEST_LOCK.lock().unwrap();
    for result in [0, Error::UNSUPPORTED.0] {
        *HARDWARE_JPEG.lock().unwrap() = Some((result, 0, (0, 0)));
        *STATE.lock().unwrap() = Some(State {
            events: VecDeque::from(vec![(button_event(CLOSE), 0)]),
            images: vec![BASELINE_JPEG],
            names: vec!["photo.jpg"],
            texts: Vec::new(),
            draws: 0,
            closes: 0,
            fail_next_read: false,
            fail_next_count: false,
            now_ms: 0,
        });
        assert_eq!(launch(), 0);
        assert!(STATE.lock().unwrap().as_ref().unwrap().draws > 0);
        let (_, calls, (width, height)) = HARDWARE_JPEG.lock().unwrap().take().unwrap();
        assert_eq!(calls, 1);
        assert!(width * height > 40_000);
        assert!(IMAGE_BUFFERS.lock().unwrap().is_empty());
    }
    *HARDWARE_JPEG.lock().unwrap() = Some((0, 0, (0, 0)));
    *STATE.lock().unwrap() = Some(State {
        events: VecDeque::from(vec![(button_event(CLOSE), 0)]),
        images: vec![&BASELINE_JPEG[..BASELINE_JPEG.len() - 2]],
        names: vec!["photo.jpg"],
        texts: Vec::new(),
        draws: 0,
        closes: 0,
        fail_next_read: false,
        fail_next_count: false,
        now_ms: 0,
    });
    assert_eq!(launch(), 0);
    assert_eq!(STATE.lock().unwrap().as_ref().unwrap().draws, 0);
    assert_eq!(HARDWARE_JPEG.lock().unwrap().take().unwrap().1, 0);
    assert!(IMAGE_BUFFERS.lock().unwrap().is_empty());
}

#[test]
fn displays_baseline_jpeg_and_rejects_unsupported_or_truncated_images() {
    let _guard = TEST_LOCK.lock().unwrap();
    for (bytes, succeeds, message) in [
        (BASELINE_JPEG, true, ""),
        (PROGRESSIVE_JPEG, false, "Unsupported image format"),
        (&BASELINE_JPEG[..BASELINE_JPEG.len() - 2], false, "Cannot display image"),
    ] {
        *STATE.lock().unwrap() = Some(State {
            events: VecDeque::from(vec![(button_event(CLOSE), 0)]),
            images: vec![bytes],
            names: vec!["photo.jpg"],
            texts: Vec::new(),
            draws: 0,
            closes: 0,
            fail_next_read: false,
            fail_next_count: false,
            now_ms: 0,
        });
        assert_eq!(launch(), 0);
        let state = STATE.lock().unwrap();
        let state = state.as_ref().unwrap();
        if succeeds {
            assert!(state.draws > 0);
            assert!(state.texts.iter().any(|text| text == "photo.jpg"));
        } else {
            assert_eq!(state.draws, 0);
            assert!(state.texts.iter().any(|text| text.contains(message)));
        }
        assert_eq!(state.closes, 1);
    }
}

#[test]
fn progressive_jpeg_uses_firmware_fallback_before_eapp_decoder_rejects_it() {
    let _guard = TEST_LOCK.lock().unwrap();
    *HARDWARE_JPEG.lock().unwrap() = Some((0, 0, (0, 0)));
    *STATE.lock().unwrap() = Some(State {
        events: VecDeque::from(vec![(button_event(CLOSE), 0)]),
        images: vec![PROGRESSIVE_JPEG],
        names: vec!["cover.jpg"],
        texts: Vec::new(),
        draws: 0,
        closes: 0,
        fail_next_read: false,
        fail_next_count: false,
        now_ms: 0,
    });
    assert_eq!(launch(), 0);
    assert!(STATE.lock().unwrap().as_ref().unwrap().draws > 0);
    assert_eq!(HARDWARE_JPEG.lock().unwrap().take().unwrap().1, 1);
    assert!(IMAGE_BUFFERS.lock().unwrap().is_empty());
}

#[test]
fn worker_only_publishes_successfully_decoded_jpeg() {
    use hati_core::{
        gallery_frame::{MemoryStage, Receiver},
        gallery_worker::{self, Message},
    };
    let _guard = TEST_LOCK.lock().unwrap();
    for (bytes, expected_error) in [
        (BASELINE_JPEG, None),
        (large_jpeg(), None),
        (PROGRESSIVE_JPEG, Some(Error::UNSUPPORTED.0)),
        (&BASELINE_JPEG[..BASELINE_JPEG.len() - 2], Some(Error::INVALID.0)),
    ] {
        *STATE.lock().unwrap() = Some(State {
            events: VecDeque::new(),
            images: vec![bytes],
            names: vec!["photo.jpg"],
            texts: Vec::new(),
            draws: 0,
            closes: 0,
            fail_next_read: false,
            fail_next_count: false,
            now_ms: 0,
        });
        let mut start = vec![0; esp32os_app::IPC_MAX_PAYLOAD];
        let length = gallery_worker::encode(
            Message::StartSd { generation: 1, width: 20, height: 20, interval: 10, folder: "gallery" },
            &mut start,
        )
        .unwrap();
        start.truncate(length);
        *WORKER.lock().unwrap() = Some(WorkerState {
            incoming: VecDeque::from(vec![start]),
            outgoing: Vec::new(),
            busy_once: false,
            published: 0,
            expected_published: 1,
            stop_on_failure: true,
            fail_at_ms: None,
            read_indices: Vec::new(),
            read_limit: 7,
            open_handles: 0,
            peak_handles: 0,
        });
        assert_eq!(launch_with_arguments("--preview-worker"), 0);
        let worker = WORKER.lock().unwrap().take().unwrap();
        if let Some(error) = expected_error {
            assert_eq!(worker.published, 0);
            assert!(
                worker
                    .outgoing
                    .iter()
                    .any(|bytes| gallery_worker::decode(bytes) == Some(Message::Failure { generation: 1, error }))
            );
        } else {
            let mut receiver = Receiver::new(MemoryStage::new(20 * 20 * 4), 7, 1, (20, 20)).unwrap();
            for bytes in &worker.outgoing[1..] {
                receiver.receive(7, bytes).unwrap();
            }
            assert!(receiver.stage().visible().is_some());
        }
        assert_eq!(worker.open_handles, 0);
    }
}

#[test]
fn worker_reports_and_retries_a_transient_sd_error() {
    use hati_core::gallery_worker::{self, Message};
    let _guard = TEST_LOCK.lock().unwrap();
    *STATE.lock().unwrap() = Some(State {
        events: VecDeque::new(),
        images: vec![BASELINE_JPEG],
        names: vec!["photo.jpg"],
        texts: Vec::new(),
        draws: 0,
        closes: 0,
        fail_next_read: true,
        fail_next_count: false,
        now_ms: 0,
    });
    let mut start = vec![0; esp32os_app::IPC_MAX_PAYLOAD];
    let length = gallery_worker::encode(
        Message::StartSd { generation: 1, width: 20, height: 20, interval: 10, folder: "gallery" },
        &mut start,
    )
    .unwrap();
    start.truncate(length);
    *WORKER.lock().unwrap() = Some(WorkerState {
        incoming: VecDeque::from(vec![start]),
        outgoing: Vec::new(),
        busy_once: false,
        published: 0,
        expected_published: 1,
        stop_on_failure: false,
        fail_at_ms: None,
        read_indices: Vec::new(),
        read_limit: 64,
        open_handles: 0,
        peak_handles: 0,
    });
    assert_eq!(launch_with_arguments("--preview-worker"), 0);
    let worker = WORKER.lock().unwrap().take().unwrap();
    assert!(worker.outgoing.iter().any(
        |bytes| gallery_worker::decode(bytes) == Some(Message::Failure { generation: 1, error: Error::INVALID.0 })
    ));
    assert_eq!(worker.published, 1);
    assert_eq!(worker.open_handles, 0);
    assert!(STATE.lock().unwrap().as_ref().unwrap().now_ms >= 5_000);
}

#[test]
fn worker_retry_keeps_the_selected_image_and_increases_frame_sequence() {
    use hati_core::{
        gallery_frame,
        gallery_worker::{self, Message},
    };
    let _guard = TEST_LOCK.lock().unwrap();
    *STATE.lock().unwrap() = Some(State {
        events: VecDeque::new(),
        images: vec![BASELINE_JPEG, PNG],
        names: vec!["first.jpg", "second.png"],
        texts: Vec::new(),
        draws: 0,
        closes: 0,
        fail_next_read: false,
        fail_next_count: false,
        now_ms: 0,
    });
    let mut start = vec![0; esp32os_app::IPC_MAX_PAYLOAD];
    let length = gallery_worker::encode(
        Message::StartSd { generation: 1, width: 20, height: 20, interval: 1, folder: "gallery" },
        &mut start,
    )
    .unwrap();
    start.truncate(length);
    *WORKER.lock().unwrap() = Some(WorkerState {
        incoming: VecDeque::from(vec![start]),
        outgoing: Vec::new(),
        busy_once: false,
        published: 0,
        expected_published: 2,
        stop_on_failure: false,
        fail_at_ms: Some(1_000),
        read_indices: Vec::new(),
        read_limit: 64,
        open_handles: 0,
        peak_handles: 0,
    });
    assert_eq!(launch_with_arguments("--preview-worker"), 0);
    let worker = WORKER.lock().unwrap().take().unwrap();
    let sequences: Vec<_> = worker
        .outgoing
        .iter()
        .filter_map(|bytes| match gallery_frame::decode(bytes) {
            Some(gallery_frame::Request::Publish(frame)) => Some(frame.sequence),
            _ => None,
        })
        .collect();
    assert_eq!(sequences, [1, 2]);
    assert!(worker.outgoing.iter().any(
        |bytes| gallery_worker::decode(bytes) == Some(Message::Failure { generation: 1, error: Error::INVALID.0 })
    ));
    assert_eq!(worker.read_indices.last(), Some(&1));
    assert_eq!(worker.open_handles, 0);
}

#[test]
fn fullscreen_request_for_missing_slot_does_not_stop_other_previews() {
    use hati_core::gallery_worker::{self, Message};
    let _guard = TEST_LOCK.lock().unwrap();
    *STATE.lock().unwrap() = Some(State {
        events: VecDeque::new(),
        images: vec![PNG],
        names: vec!["photo.png"],
        texts: Vec::new(),
        draws: 0,
        closes: 0,
        fail_next_read: false,
        fail_next_count: false,
        now_ms: 0,
    });
    let mut incoming = VecDeque::new();
    for message in [
        Message::StartSd { generation: 1, width: 20, height: 20, interval: 10, folder: "gallery" },
        Message::Open { generation: 2 },
    ] {
        let mut bytes = vec![0; esp32os_app::IPC_MAX_PAYLOAD];
        let length = gallery_worker::encode(message, &mut bytes).unwrap();
        bytes.truncate(length);
        incoming.push_back(bytes);
    }
    *WORKER.lock().unwrap() = Some(WorkerState {
        incoming,
        outgoing: Vec::new(),
        busy_once: false,
        published: 0,
        expected_published: 1,
        stop_on_failure: false,
        fail_at_ms: None,
        read_indices: Vec::new(),
        read_limit: 64,
        open_handles: 0,
        peak_handles: 0,
    });
    assert_eq!(launch_with_arguments("--preview-worker"), 0);
    let worker = WORKER.lock().unwrap().take().unwrap();
    assert!(worker.outgoing.iter().any(|bytes| gallery_worker::decode(bytes)
        == Some(Message::OpenFailure { generation: 2, error: Error::NOT_FOUND.0 })));
    assert_eq!(worker.published, 1);
}

#[test]
fn standalone_detects_images_across_short_sd_reads() {
    let _guard = TEST_LOCK.lock().unwrap();
    *STATE.lock().unwrap() = Some(State {
        events: VecDeque::from(vec![(button_event(CLOSE), 0)]),
        images: vec![BASELINE_JPEG],
        names: vec!["photo.jpg"],
        texts: Vec::new(),
        draws: 0,
        closes: 0,
        fail_next_read: false,
        fail_next_count: false,
        now_ms: 0,
    });
    *WORKER.lock().unwrap() = Some(WorkerState {
        incoming: VecDeque::new(),
        outgoing: Vec::new(),
        busy_once: false,
        published: 0,
        expected_published: 1,
        stop_on_failure: false,
        fail_at_ms: None,
        read_indices: Vec::new(),
        read_limit: 3,
        open_handles: 0,
        peak_handles: 0,
    });
    assert_eq!(launch(), 0);
    let worker = WORKER.lock().unwrap().take().unwrap();
    assert_eq!(worker.open_handles, 0);
    assert!(STATE.lock().unwrap().as_ref().unwrap().draws > 0);
}

#[test]
fn standalone_decodes_jpeg_across_sd_buffer_boundaries() {
    let _guard = TEST_LOCK.lock().unwrap();
    *STATE.lock().unwrap() = Some(State {
        events: VecDeque::from(vec![(button_event(CLOSE), 0)]),
        images: vec![large_jpeg()],
        names: vec!["large.jpg"],
        texts: Vec::new(),
        draws: 0,
        closes: 0,
        fail_next_read: false,
        fail_next_count: false,
        now_ms: 0,
    });
    assert_eq!(launch(), 0);
    let state = STATE.lock().unwrap();
    let state = state.as_ref().unwrap();
    assert!(state.draws > 0);
    assert!(state.texts.iter().any(|text| text == "large.jpg"));
    assert_eq!(state.closes, 1);
}

#[test]
fn oriented_jpeg_displays_and_publishes_a_portrait_preview() {
    use hati_core::{
        gallery_frame::{MemoryStage, Receiver},
        gallery_worker::{self, Message},
    };
    let _guard = TEST_LOCK.lock().unwrap();
    *STATE.lock().unwrap() = Some(State {
        events: VecDeque::from(vec![(button_event(CLOSE), 0)]),
        images: vec![rotated_jpeg()],
        names: vec!["portrait.jpg"],
        texts: Vec::new(),
        draws: 0,
        closes: 0,
        fail_next_read: false,
        fail_next_count: false,
        now_ms: 0,
    });
    assert_eq!(launch(), 0);
    assert!(STATE.lock().unwrap().as_ref().unwrap().draws > 0);
    let mut start = vec![0; esp32os_app::IPC_MAX_PAYLOAD];
    let length = gallery_worker::encode(
        Message::StartSd { generation: 1, width: 20, height: 20, interval: 10, folder: "gallery" },
        &mut start,
    )
    .unwrap();
    start.truncate(length);
    *WORKER.lock().unwrap() = Some(WorkerState {
        incoming: VecDeque::from(vec![start]),
        outgoing: Vec::new(),
        busy_once: false,
        published: 0,
        expected_published: 1,
        stop_on_failure: false,
        fail_at_ms: None,
        read_indices: Vec::new(),
        read_limit: 7,
        open_handles: 0,
        peak_handles: 0,
    });
    assert_eq!(launch_with_arguments("--preview-worker"), 0);
    let worker = WORKER.lock().unwrap().take().unwrap();
    let mut receiver = Receiver::new(MemoryStage::new(20 * 20 * 4), 7, 1, (20, 20)).unwrap();
    for bytes in &worker.outgoing[1..] {
        receiver.receive(7, bytes).unwrap();
    }
    let image = receiver.stage().visible().unwrap();
    assert!(image.frame.height > image.frame.width);
    assert_eq!(worker.open_handles, 0);
}

#[test]
fn worker_pauses_at_a_complete_frame_and_resumes_the_selected_image() {
    use hati_core::{
        gallery_frame,
        gallery_worker::{self, Message},
    };
    let _guard = TEST_LOCK.lock().unwrap();
    *STATE.lock().unwrap() = Some(State {
        events: VecDeque::new(),
        images: vec![BASELINE_JPEG, PNG],
        names: vec!["first.jpg", "second.png"],
        texts: Vec::new(),
        draws: 0,
        closes: 0,
        fail_next_read: false,
        fail_next_count: false,
        now_ms: 0,
    });
    let mut start = vec![0; esp32os_app::IPC_MAX_PAYLOAD];
    let length = gallery_worker::encode(
        Message::StartSd { generation: 1, width: 20, height: 20, interval: 60, folder: "gallery" },
        &mut start,
    )
    .unwrap();
    start.truncate(length);
    *HANDOFF.lock().unwrap() = true;
    *WORKER.lock().unwrap() = Some(WorkerState {
        incoming: VecDeque::from(vec![start]),
        outgoing: Vec::new(),
        busy_once: false,
        published: 0,
        expected_published: 2,
        stop_on_failure: false,
        fail_at_ms: None,
        read_indices: Vec::new(),
        read_limit: 64,
        open_handles: 0,
        peak_handles: 0,
    });
    assert_eq!(launch_with_arguments("--preview-worker"), 0);
    let worker = WORKER.lock().unwrap().take().unwrap();
    let selection_position = worker
        .outgoing
        .iter()
        .position(|bytes| gallery_worker::decode(bytes) == Some(Message::Selection { generation: 1, index: 0 }))
        .unwrap();
    let published: Vec<_> = worker
        .outgoing
        .iter()
        .enumerate()
        .filter_map(|(index, bytes)| match gallery_frame::decode(bytes) {
            Some(gallery_frame::Request::Publish(frame)) => Some((index, frame.sequence)),
            _ => None,
        })
        .collect();
    assert_eq!(published.iter().map(|(_, sequence)| *sequence).collect::<Vec<_>>(), [1, 2]);
    assert!(published[0].0 < selection_position && selection_position < published[1].0);
    assert_eq!(worker.read_indices.last(), Some(&1));
    assert_eq!(worker.open_handles, 0);
}

#[test]
fn fullscreen_restores_selection_and_acknowledges_the_final_image() {
    use hati_core::gallery_worker::{self, Message};
    let _guard = TEST_LOCK.lock().unwrap();
    *STATE.lock().unwrap() = Some(State {
        events: VecDeque::from(vec![(button_event(NEXT), 0), (button_event(CLOSE), 0)]),
        images: vec![BASELINE_JPEG, PNG],
        names: vec!["first.jpg", "second.png"],
        texts: Vec::new(),
        draws: 0,
        closes: 0,
        fail_next_read: false,
        fail_next_count: false,
        now_ms: 0,
    });
    let mut start = vec![0; esp32os_app::IPC_MAX_PAYLOAD];
    let length = gallery_worker::encode(
        Message::FullscreenStart { generation: 7, index: 0, interval: 60, folder: "photos" },
        &mut start,
    )
    .unwrap();
    start.truncate(length);
    *FULLSCREEN_TEST.lock().unwrap() = true;
    *FOREIGN_MESSAGE.lock().unwrap() = true;
    *WORKER.lock().unwrap() = Some(WorkerState {
        incoming: VecDeque::from(vec![start]),
        outgoing: Vec::new(),
        busy_once: false,
        published: 0,
        expected_published: usize::MAX,
        stop_on_failure: false,
        fail_at_ms: None,
        read_indices: Vec::new(),
        read_limit: 64,
        open_handles: 0,
        peak_handles: 0,
    });
    assert_eq!(launch_with_arguments("--fullscreen-worker"), 0);
    *FULLSCREEN_TEST.lock().unwrap() = false;
    let worker = WORKER.lock().unwrap().take().unwrap();
    assert_eq!(gallery_worker::decode(&worker.outgoing[0]), Some(Message::Ready));
    assert_eq!(
        gallery_worker::decode(worker.outgoing.last().unwrap()),
        Some(Message::Selection { generation: 7, index: 1 })
    );
    assert_eq!(worker.open_handles, 0);
    let state = STATE.lock().unwrap();
    let state = state.as_ref().unwrap();
    assert!(state.texts.iter().any(|text| text == "first.jpg"));
    assert!(state.texts.iter().any(|text| text == "second.png"));
}

#[test]
fn fullscreen_releases_its_folder_when_desktop_exits() {
    use hati_core::gallery_worker::{self, Message};
    let _guard = TEST_LOCK.lock().unwrap();
    *STATE.lock().unwrap() = Some(State {
        events: VecDeque::from(vec![(button_event(NEXT), 0)]),
        images: vec![PNG],
        names: vec!["first.png"],
        texts: Vec::new(),
        draws: 0,
        closes: 0,
        fail_next_read: false,
        fail_next_count: false,
        now_ms: 0,
    });
    let mut start = vec![0; esp32os_app::IPC_MAX_PAYLOAD];
    let length = gallery_worker::encode(
        Message::FullscreenStart { generation: 7, index: 0, interval: 60, folder: "photos" },
        &mut start,
    )
    .unwrap();
    start.truncate(length);
    *DISCONNECT_ON_EVENT.lock().unwrap() = true;
    *WORKER.lock().unwrap() = Some(WorkerState {
        incoming: VecDeque::from(vec![start]),
        outgoing: Vec::new(),
        busy_once: false,
        published: 0,
        expected_published: usize::MAX,
        stop_on_failure: false,
        fail_at_ms: None,
        read_indices: Vec::new(),
        read_limit: 64,
        open_handles: 0,
        peak_handles: 0,
    });
    assert_eq!(launch_with_arguments("--fullscreen-worker"), 0);
    *DISCONNECT_ON_EVENT.lock().unwrap() = false;
    let worker = WORKER.lock().unwrap().take().unwrap();
    assert_eq!(worker.open_handles, 0);
    assert!(
        !worker.outgoing.iter().any(|bytes| matches!(gallery_worker::decode(bytes), Some(Message::Selection { .. })))
    );
}

#[test]
fn fullscreen_times_out_without_configuration_or_acknowledgement() {
    use hati_core::gallery_worker::{self, Message};
    let _guard = TEST_LOCK.lock().unwrap();
    for configured in [false, true] {
        *STATE.lock().unwrap() = Some(State {
            events: VecDeque::from(vec![(button_event(CLOSE), 0)]),
            images: vec![PNG],
            names: vec!["first.png"],
            texts: Vec::new(),
            draws: 0,
            closes: 0,
            fail_next_read: false,
            fail_next_count: false,
            now_ms: 0,
        });
        let mut incoming = VecDeque::new();
        if configured {
            let mut start = vec![0; esp32os_app::IPC_MAX_PAYLOAD];
            let length = gallery_worker::encode(
                Message::FullscreenStart { generation: 7, index: 0, interval: 60, folder: "photos" },
                &mut start,
            )
            .unwrap();
            start.truncate(length);
            incoming.push_back(start);
        }
        *WORKER.lock().unwrap() = Some(WorkerState {
            incoming,
            outgoing: Vec::new(),
            busy_once: false,
            published: 0,
            expected_published: usize::MAX,
            stop_on_failure: false,
            fail_at_ms: None,
            read_indices: Vec::new(),
            read_limit: 64,
            open_handles: 0,
            peak_handles: 0,
        });
        assert_eq!(launch_with_arguments("--fullscreen-worker"), Error::TIMEOUT.0);
        let worker = WORKER.lock().unwrap().take().unwrap();
        assert_eq!(worker.open_handles, 0);
        assert_eq!(
            worker.outgoing.iter().any(|bytes| matches!(
                gallery_worker::decode(bytes),
                Some(Message::Selection { generation: 7, index: 0 })
            )),
            configured
        );
        assert_eq!(STATE.lock().unwrap().as_ref().unwrap().now_ms, 5_000);
    }
}
