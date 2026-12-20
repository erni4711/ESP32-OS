use super::*;
use alloc::{collections::VecDeque, format, vec::Vec};
use hati_core::{
    document_dispatch::{self, Fault},
    document_service::Service,
    document_wire,
    documents::Storage,
    ha_events::{Connection, Inbox},
    ha_subscriptions,
};
use core::ffi::c_void;
use esp32os_app::raw::Api;
use std::sync::Mutex;

struct Memory(Option<Vec<u8>>);

impl Storage for Memory {
    type Error = ();

    fn read_bounded(&self, name: &str, limit: usize) -> core::result::Result<Option<Vec<u8>>, ()> {
        assert_eq!(name, "t_f0.json");
        assert!(self.0.as_ref().is_none_or(|data| data.len() <= limit));
        Ok(self.0.clone())
    }

    fn replace(&self, _: &str, _: &[u8]) -> core::result::Result<(), ()> {
        panic!("preview must not write")
    }
}

struct LocalTransport {
    service: Service<Memory>,
    chunks: usize,
}

impl Transport for LocalTransport {
    type Error = ();

    fn exchange(&mut self, request: &[u8], response: &mut [u8]) -> core::result::Result<usize, ()> {
        if request[1] == 3 { self.chunks += 1; }
        match document_dispatch::dispatch(&mut self.service, 1, 0, request, response) {
            Ok(length) => Ok(length),
            Err(Fault::Service { op, error: hati_core::document_service::Error::NotFound }) =>
                Ok(document_wire::encode_response(response, op, Error::NOT_FOUND.0, &[]).unwrap()),
            Err(_) => Err(()),
        }
    }
}

fn transport(data: Option<Vec<u8>>) -> LocalTransport {
    LocalTransport { service: Service::new(Memory(data)), chunks: 0 }
}

#[test]
fn loads_root_grid_through_chunked_document_protocol() {
    let data = format!(r#"{{"tiles":[{{"type":10,"title":"Home","custom":"{}"}}]}}"#, "x".repeat(3000));
    let mut transport = transport(Some(data.into_bytes()));
    let grid = load_grid(&mut transport, 0).unwrap().unwrap();
    assert_eq!(grid.tiles()[0]["title"], "Home");
    assert!(transport.chunks > 1);
}

#[test]
fn missing_and_invalid_documents_are_distinct() {
    let mut missing = transport(None);
    assert!(load_grid(&mut missing, 0).unwrap().is_none());
    let mut invalid = transport(Some(b"not json".to_vec()));
    assert!(matches!(load_grid(&mut invalid, 0), Err(LoadError::InvalidGrid(_))));
}

#[test]
fn navigation_refuses_protected_missing_or_invalid_access_metadata() {
    let folders = FolderList::from_json(br#"[{"id":1},{"id":2,"pin_enabled":true}]"#).unwrap();
    let normal = serde_json::json!({"type":4,"navigate_target":"1"});
    let pinned = serde_json::json!({"type":4,"navigate_target":1,"folder_pin_enabled":true});
    let invalid = serde_json::json!({"type":4,"navigate_target":1,"folder_pin_enabled":"false"});
    assert_eq!(navigation_target(&normal), Some(1));
    assert!(navigation_allowed(&normal, 1, Some(&folders)));
    assert!(!navigation_allowed(&normal, 1, None));
    assert!(!navigation_allowed(&normal, 2, Some(&folders)));
    assert!(!navigation_allowed(&normal, 3, Some(&folders)));
    assert!(!navigation_allowed(&pinned, 1, Some(&folders)));
    assert!(!navigation_allowed(&invalid, 1, Some(&folders)));
    assert!(navigation_allowed(&normal, 0, None));
}

#[test]
fn close_during_transfer_requests_cancellation() {
    let mut events = PendingEvents {
        close: false, ui: VecDeque::new(), service_peer: 9, live_changed: false, wake_enabled: false,
        previews: gallery_preview::Previews::new(0), preview_changed: false,
        worker: None, gallery_notice: None, worker_exited: None, selection: None, fullscreen: None,
    };
    let event = Event { kind: EVENT_BUTTON, value: CLOSE_BUTTON, ..Event::default() };
    assert_eq!(events.ui(event), Err(Error::CANCELLED));
    assert!(events.close);
}

#[test]
fn desktop_preserves_ui_events_and_authenticates_live_notifications() {
    let mut events = PendingEvents {
        close: false, ui: VecDeque::new(), service_peer: 9, live_changed: false, wake_enabled: true,
        previews: gallery_preview::Previews::new(0), preview_changed: false,
        worker: None, gallery_notice: None, worker_exited: None, selection: None, fullscreen: None,
    };
    let button = Event { kind: EVENT_BUTTON, value: TILE_BUTTON_BASE, ..Event::default() };
    events.ui(button).unwrap();
    events.ui(Event { kind: EVENT_REDRAW, ..Event::default() }).unwrap();
    events.ui(Event { kind: EVENT_REDRAW, ..Event::default() }).unwrap();
    assert_eq!(events.ui.pop_front().unwrap().value, TILE_BUTTON_BASE);
    assert_eq!(events.ui.len(), 1);
    let message = |peer| IpcMessage { kind: esp32os_app::IPC_EVENT, peer, ..IpcMessage::default() };
    events.ipc(message(8), ha_events::NOTIFY).unwrap();
    assert!(!events.live_changed);
    events.ipc(message(9), ha_events::NOTIFY).unwrap();
    assert!(events.live_changed);
}

mod pending_ui_exchange {
    use super::*;
    use core::sync::atomic::{AtomicUsize, Ordering};
    use esp32os_app::raw::{ClockV2, IpcV1};

    static RECEIVES: AtomicUsize = AtomicUsize::new(0);
    unsafe extern "C" fn sleep(_: u32) -> i32 { 0 }
    static CLOCK: ClockV2 = ClockV2 {
        version: 2, struct_size: core::mem::size_of::<ClockV2>() as u32,
        monotonic_ns: live_monotonic_ns, sleep_ms: sleep,
    };
    unsafe extern "C" fn publish(_: *const u8, _: u32, _: u32) -> i32 { 0 }
    unsafe extern "C" fn unpublish() -> i32 { 0 }
    unsafe extern "C" fn discover(_: *const u8, _: u32, _: u32, _: *mut u32) -> i32 { Error::UNSUPPORTED.0 }
    unsafe extern "C" fn request(_: u32, _: u32, _: u32, _: *const u8, _: u32) -> i32 { 0 }
    unsafe extern "C" fn reply(_: u32, _: u32, _: *const u8, _: u32) -> i32 { 0 }
    unsafe extern "C" fn send(_: u32, _: *const u8, _: u32) -> i32 { 0 }
    unsafe extern "C" fn receive(out: *mut IpcMessage, _: *mut u8, _: u32) -> i32 {
        if RECEIVES.fetch_add(1, Ordering::SeqCst) == 0 { return Error::EMPTY.0; }
        unsafe {
            out.write(IpcMessage { kind: esp32os_app::IPC_REPLY, peer: 9, request_id: 1, ..IpcMessage::default() });
        }
        0
    }
    unsafe extern "C" fn cancel(_: u32) -> i32 { 0 }
    static IPC: IpcV1 = IpcV1 {
        version: 1, struct_size: core::mem::size_of::<IpcV1>() as u32,
        publish, unpublish, discover, request, reply, event: send, receive, cancel,
    };
    unsafe extern "C" fn interface(id: u32, version: u32, out: *mut *const c_void) -> i32 {
        let value = match (id, version) {
            (esp32os_app::CAP_IPC, 1) => core::ptr::from_ref(&IPC).cast(),
            (esp32os_app::CAP_CLOCK, 2) => core::ptr::from_ref(&CLOCK).cast(),
            _ => return Error::UNSUPPORTED.0,
        };
        unsafe { out.write(value); }
        0
    }

    #[test]
    fn touch_during_ipc_exchange_is_returned_to_desktop() {
        let _guard = DRAW_TEST.lock().unwrap();
        RECEIVES.store(0, Ordering::SeqCst);
        *DRAW.lock().unwrap() = DrawState {
            script: vec![
                Event { kind: EVENT_BUTTON, value: TILE_BUTTON_BASE, ..Event::default() },
                Event { kind: EVENT_BUTTON, value: CLOSE_BUTTON, ..Event::default() },
            ],
            ..DrawState::default()
        };
        let mut api = live_api();
        api.get_interface = interface;
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
        let mut transport = DocumentTransport::new(&app, 9, 1, 5_000, PendingEvents {
            close: false, ui: VecDeque::new(), service_peer: 9, live_changed: false, wake_enabled: true,
            previews: gallery_preview::Previews::new(0), preview_changed: false,
            worker: None, gallery_notice: None, worker_exited: None, selection: None, fullscreen: None,
        }).unwrap();
        let mut response = [0; esp32os_app::IPC_MAX_PAYLOAD];
        transport.exchange(&[0], &mut response).unwrap();
        assert_eq!(transport.next_ui_event(&app, 0).unwrap().value, TILE_BUTTON_BASE);
        assert_eq!(app.event(0).unwrap().value, CLOSE_BUTTON);
    }
}

#[test]
fn desktop_ipc_only_exposes_complete_owned_preview_frames() {
    use hati_core::gallery_frame::{self, Frame, Request};
    let mut events = PendingEvents {
        close: false, ui: VecDeque::new(), service_peer: 9, live_changed: false, wake_enabled: false,
        previews: gallery_preview::Previews::new(8), preview_changed: false,
        worker: Some(gallery_preview::Worker::new(7)), gallery_notice: None, worker_exited: None, selection: None, fullscreen: None,
    };
    events.previews.register(7, 0, 1, (2, 2), 8).unwrap();
    let frame = Frame { generation: 1, sequence: 1, width: 2, height: 1 };
    let mut bytes = [0; esp32os_app::IPC_MAX_PAYLOAD];
    let message = |peer, length| IpcMessage {
        kind: esp32os_app::IPC_EVENT, peer, request_id: 0, status: 0, length: length as u32,
    };
    let len = gallery_frame::encode(&Request::Begin(frame), &mut bytes).unwrap();
    assert_eq!(events.ipc(message(8, len), &bytes[..len]), Ok(()));
    assert!(!events.preview_changed);
    assert!(events.previews.image(0).is_none());
    events.ipc(message(7, len), &bytes[..len]).unwrap();
    let len = gallery_frame::encode(&Request::Write { frame, offset: 0, data: &[1, 2, 3, 4] }, &mut bytes).unwrap();
    events.ipc(message(7, len), &bytes[..len]).unwrap();
    assert!(events.previews.image(0).is_none());
    let len = gallery_frame::encode(&Request::Publish(frame), &mut bytes).unwrap();
    events.ipc(message(7, len), &bytes[..len]).unwrap();
    assert!(events.preview_changed);
    assert_eq!(events.previews.image(0).unwrap().pixels, [1, 2, 3, 4]);
    events.preview_changed = false;
    events.ipc(IpcMessage { kind: esp32os_app::IPC_PEER_EXIT, peer: 7, ..IpcMessage::default() }, &[]).unwrap();
    assert!(events.preview_changed);
    assert!(events.previews.image(0).is_none());
}

#[test]
fn desktop_authenticates_worker_control_and_displays_failures() {
    let mut events = PendingEvents {
        close: false, ui: VecDeque::new(), service_peer: 9, live_changed: false, wake_enabled: false,
        previews: gallery_preview::Previews::new(8), preview_changed: false,
        worker: Some(gallery_preview::Worker::new(7)), gallery_notice: None, worker_exited: None, selection: None, fullscreen: None,
    };
    events.previews.register(7, 0, 1, (2, 1), 8).unwrap();
    let mut bytes = [0; esp32os_app::IPC_MAX_PAYLOAD];
    let mut len = gallery_worker::encode(GalleryMessage::Ready, &mut bytes).unwrap();
    let message = |peer, length| IpcMessage {
        kind: esp32os_app::IPC_EVENT, peer, request_id: 0, status: 0, length: length as u32,
    };
    events.ipc(message(8, len), &bytes[..len]).unwrap();
    assert!(!events.worker.as_ref().unwrap().ready);
    events.ipc(message(7, len), &bytes[..len]).unwrap();
    assert!(events.worker.as_ref().unwrap().ready);
    len = gallery_worker::encode(GalleryMessage::Failure { generation: 1, error: Error::UNSUPPORTED.0 }, &mut bytes).unwrap();
    events.ipc(message(8, len), &bytes[..len]).unwrap();
    assert_eq!(events.previews.error(0), None);
    events.ipc(message(7, len), &bytes[..len]).unwrap();
    assert_eq!(events.previews.error(0), Some(Error::UNSUPPORTED.0));
    assert_eq!(events.gallery_notice, Some((1, Error::UNSUPPORTED.0)));
    assert!(events.preview_changed);
}

#[test]
fn preview_status_is_utf8_safe_and_bounded() {
    assert_eq!(fit_text("äbcdef", 40), "äbc");
    assert_eq!(fit_text("äbcdef", 16), "");
    assert_eq!(fit_text(&"🙂".repeat(2000), 32767).len(), 4096);
}

#[derive(Default)]
struct DrawState {
    texts: Vec<String>,
    text_positions: Vec<(i32, i32, String)>,
    rectangles: Vec<(i32, i32, u32, u32, u32)>,
    clipped: Vec<(String, i32, i32, i32, i32, u32, u32)>,
    logs: Vec<String>,
    buttons: Vec<u32>,
    images: Vec<(i32, i32, u32, u32, usize)>,
    events: usize,
    frames: usize,
    script: Vec<Event>,
}

static DRAW: Mutex<DrawState> = Mutex::new(DrawState {
    texts: Vec::new(), text_positions: Vec::new(), rectangles: Vec::new(), clipped: Vec::new(), logs: Vec::new(),
    buttons: Vec::new(), images: Vec::new(), events: 0, frames: 0, script: Vec::new(),
});
static DRAW_TEST: Mutex<()> = Mutex::new(());

#[derive(Default)]
struct DeviceState {
    brightness: i32,
    timeout: i32,
    autostart: i32,
    writes: Vec<(u32, i32)>,
    fail_write: bool,
    old_firmware: bool,
}

static DEVICE_STATE: Mutex<DeviceState> = Mutex::new(DeviceState {
    brightness: 8, timeout: 60, autostart: 0, writes: Vec::new(), fail_write: false, old_firmware: false,
});

unsafe extern "C" fn device_read(key: u32, output: *mut i32) -> i32 {
    let state = DEVICE_STATE.lock().unwrap();
    if state.old_firmware && key >= 7 { return -33; }
    let value = match key {
        2 => 1,
        3 => 42,
        4 => state.brightness,
        5 => state.timeout,
        6 => u32::from_be_bytes([192, 0, 2, 1]) as i32,
        7 => -58,
        8 => 6,
        9 => 256,
        10 => 1024,
        11 => 2048,
        12 => 8192,
        14 => state.autostart,
        _ => return -33,
    };
    unsafe { output.write(value); }
    0
}

unsafe extern "C" fn device_write(key: u32, value: i32) -> i32 {
    let mut state = DEVICE_STATE.lock().unwrap();
    state.writes.push((key, value));
    if state.old_firmware && key == 13 { return -33; }
    if state.fail_write { return -9; }
    match key {
        4 => state.brightness = value,
        5 => state.timeout = value,
        13 => {}
        14 if matches!(value, 0 | 1) => state.autostart = value,
        _ => return -33,
    }
    0
}

static DEVICE: esp32os_app::raw::DeviceV1 = esp32os_app::raw::DeviceV1 {
    version: 1, struct_size: core::mem::size_of::<esp32os_app::raw::DeviceV1>() as u32,
    read: device_read, write: device_write,
};

#[test]
fn settings_shows_autostart_and_return_to_os() {
    let _guard = DRAW_TEST.lock().unwrap();
    *DEVICE_STATE.lock().unwrap() = DeviceState { brightness: 8, timeout: 60, ..DeviceState::default() };
    *DRAW.lock().unwrap() = DrawState::default();
    let api = live_api();
    let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
    let device = app.device().unwrap();
    let popup = settings::Popup::new(&app, Some(&device)).unwrap();
    popup.draw(&app, "offline", settings_button_base(0).unwrap()).unwrap();
    let state = DRAW.lock().unwrap();
    let missing: Vec<_> = ["Autostart", "Return to OS"].into_iter()
        .filter(|label| !state.texts.iter().any(|text| text.starts_with(label)))
        .collect();
    assert!(missing.is_empty(), "missing settings controls: {missing:?}");
}

unsafe extern "C" fn small_window(_: i32, _: i32, _: u32, _: u32, _: *const u8, _: u32) -> i32 {
    (320 << 16) | 460
}

#[test]
fn narrow_settings_shows_complete_unavailable_and_exit_labels() {
    let _guard = DRAW_TEST.lock().unwrap();
    *DEVICE_STATE.lock().unwrap() = DeviceState { old_firmware: true, ..DeviceState::default() };
    *DRAW.lock().unwrap() = DrawState::default();
    let mut api = live_api();
    api.font.base.window = small_window;
    let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
    let device = app.device().unwrap();
    let popup = settings::Popup::new(&app, Some(&device)).unwrap();
    popup.draw(&app, "offline", settings_button_base(0).unwrap()).unwrap();
    let state = DRAW.lock().unwrap();
    assert!(state.texts.iter().any(|text| text == "Autostart: n/a"));
    assert!(state.texts.iter().any(|text| text == "Return to OS"));
}

#[test]
fn settings_autostart_toggles_and_reports_write_failure() {
    let _guard = DRAW_TEST.lock().unwrap();
    *DEVICE_STATE.lock().unwrap() = DeviceState { brightness: 8, timeout: 60, ..DeviceState::default() };
    *DRAW.lock().unwrap() = DrawState::default();
    let api = live_api();
    let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
    let device = app.device().unwrap();
    let mut popup = settings::Popup::new(&app, Some(&device)).unwrap();
    popup.action(&app, Some(&device), settings::AUTOSTART).unwrap();
    popup.draw(&app, "offline", settings_button_base(0).unwrap()).unwrap();
    assert!(DRAW.lock().unwrap().texts.iter().any(|text| text == "Autostart: on"));
    popup.action(&app, Some(&device), settings::AUTOSTART).unwrap();
    DEVICE_STATE.lock().unwrap().fail_write = true;
    popup.action(&app, Some(&device), settings::AUTOSTART).unwrap();
    popup.draw(&app, "offline", settings_button_base(0).unwrap()).unwrap();
    assert_eq!(DEVICE_STATE.lock().unwrap().writes, [(14, 1), (14, 0), (14, 1)]);
    let state = DRAW.lock().unwrap();
    assert!(state.texts.iter().any(|text| text == "Autostart: off"));
    assert!(state.texts.iter().any(|text| text == "Setting failed (-9); see log"));
}

#[test]
fn return_to_os_exits_settings_and_ignores_stale_exit() {
    let _guard = DRAW_TEST.lock().unwrap();
    *DEVICE_STATE.lock().unwrap() = DeviceState::default();
    *DRAW.lock().unwrap() = DrawState {
        script: vec![
            Event { kind: EVENT_BUTTON, value: TILE_BUTTON_BASE, ..Event::default() },
            Event { kind: EVENT_BUTTON, value: settings_button_base(0).unwrap() + settings::EXIT - settings::BACK, ..Event::default() },
            Event { kind: EVENT_BUTTON, value: settings_button_base(1).unwrap() + settings::EXIT - settings::BACK, ..Event::default() },
        ],
        ..DrawState::default()
    };
    let api = live_api();
    let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
    let grid = Grid::from_json(br#"[{"type":7}]"#).unwrap();
    let mut transport = LiveTransport::new();
    browse(&app, &mut transport, grid, true, |_| false).unwrap();
    assert_eq!(DRAW.lock().unwrap().events, 3);
}
unsafe extern "C" fn window(_: i32, _: i32, w: u32, h: u32, _: *const u8, _: u32) -> i32 {
    assert_eq!((w, h), (0, 0));
    (1280 << 16) | 800
}
unsafe extern "C" fn redraw(begin: u32) -> i32 {
    if begin == 0 { DRAW.lock().unwrap().frames += 1; }
    0
}
unsafe extern "C" fn rectangle(x: i32, y: i32, w: u32, h: u32, color: u32) -> i32 {
    DRAW.lock().unwrap().rectangles.push((x, y, w, h, color));
    0
}
unsafe extern "C" fn text(x: i32, y: i32, _: u32, value: *const u8, len: u32) -> i32 {
    let bytes = unsafe { core::slice::from_raw_parts(value, len as usize) };
    let text: String = core::str::from_utf8(bytes).unwrap().into();
    let mut state = DRAW.lock().unwrap();
    state.texts.push(text.clone());
    state.text_positions.push((x, y, text));
    0
}
unsafe extern "C" fn button(_: i32, _: i32, _: u32, _: u32, id: u32, _: u32) -> i32 {
    assert!((2..=0xFFFFFF).contains(&id));
    DRAW.lock().unwrap().buttons.push(id);
    0
}
unsafe extern "C" fn event(_: u32, out: *mut Event) -> i32 {
    let mut state = DRAW.lock().unwrap();
    state.events += 1;
    let value = if let Some(value) = state.script.get(state.events - 1) {
        *value
    } else if state.events == 1 {
        Event { kind: EVENT_REDRAW, ..Event::default() }
    } else {
        Event { kind: EVENT_BUTTON, value: BUTTON_CLOSE, ..Event::default() }
    };
    unsafe { out.write(value); }
    0
}
unsafe extern "C" fn read_file(_: *const u8, _: u32, _: u32, _: *mut u8, _: u32) -> i32 { -5 }
unsafe extern "C" fn write_file(_: *const u8, _: u32, _: *const u8, _: u32) -> i32 { -9 }
unsafe extern "C" fn alloc(_: u32) -> *mut c_void { core::ptr::null_mut() }
unsafe extern "C" fn free(_: *mut c_void) -> i32 { 0 }
unsafe extern "C" fn log(value: *const u8, len: u32) -> i32 {
    let bytes = unsafe { core::slice::from_raw_parts(value, len as usize) };
    DRAW.lock().unwrap().logs.push(core::str::from_utf8(bytes).unwrap().into());
    0
}

fn api() -> Api {
    Api {
        abi_version: esp32os_app::ABI_VERSION,
        struct_size: core::mem::size_of::<Api>() as u32,
        window, redraw, rectangle, text, button, event, file_read: read_file, file_write: write_file, alloc, free, log,
    }
}

unsafe extern "C" fn live_monotonic_ns() -> u64 { 0 }

static CLOCK: esp32os_app::raw::ClockV1 = esp32os_app::raw::ClockV1 {
    version: 1,
    struct_size: core::mem::size_of::<esp32os_app::raw::ClockV1>() as u32,
    monotonic_ns: live_monotonic_ns,
};

unsafe extern "C" fn image_draw(x: i32, y: i32, width: u32, height: u32, _: *const u8, len: u32) -> i32 {
    DRAW.lock().unwrap().images.push((x, y, width, height, len as usize));
    0
}
static RGB: esp32os_app::raw::Rgb565V1 = esp32os_app::raw::Rgb565V1 {
    version: 1, struct_size: core::mem::size_of::<esp32os_app::raw::Rgb565V1>() as u32, draw: image_draw,
};

unsafe extern "C" fn live_interface(id: u32, version: u32, out: *mut *const c_void) -> i32 {
    if version != 1 { return -34; }
    let value = match id {
        esp32os_app::CAP_CLOCK => core::ptr::from_ref(&CLOCK).cast(),
        esp32os_app::CAP_DEVICE => core::ptr::from_ref(&DEVICE).cast(),
        esp32os_app::CAP_RGB565 => core::ptr::from_ref(&RGB).cast(),
        _ => return -34,
    };
    unsafe { out.write(value); }
    0
}

#[test]
fn published_preview_is_centered_and_drawn_in_bounded_row_groups() {
    let _guard = DRAW_TEST.lock().unwrap();
    *DRAW.lock().unwrap() = DrawState::default();
    let api = live_api();
    let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
    let frame = hati_core::gallery_frame::Frame { generation: 1, sequence: 1, width: 200, height: 200 };
    let image = hati_core::gallery_frame::Image { frame, pixels: vec![0; 80_000] };
    let rect = TileRect { x: 5, y: 10, width: 220, height: 210 };
    draw_preview(&app, rect, &image).unwrap();
    assert_eq!(DRAW.lock().unwrap().images, [(15, 15, 200, 163, 65_200), (15, 178, 200, 37, 14_800)]);
    assert_eq!(draw_preview(&app, TileRect { width: 199, ..rect }, &image), Err(Error::INVALID));
}

unsafe extern "C" fn font_load(_: *const u8, _: u32, _: *mut *mut c_void) -> i32 { -34 }
unsafe extern "C" fn missing_font_load(_: *const u8, _: u32, _: *mut *mut c_void) -> i32 { -5 }
unsafe extern "C" fn font_draw(_: *const c_void, _: i32, _: i32, _: u32, _: *const u8, _: u32) -> i32 { -34 }
unsafe extern "C" fn font_free(_: *mut c_void) {}

fn live_api() -> esp32os_app::raw::DiscoveryExtension {
    let mut base = api();
    base.struct_size = core::mem::size_of::<esp32os_app::raw::DiscoveryExtension>() as u32;
    esp32os_app::raw::DiscoveryExtension {
        font: esp32os_app::raw::FontExtension { base, font_load, font_draw, font_free },
        get_interface: live_interface,
    }
}

unsafe extern "C" fn visual_font_load(name: *const u8, len: u32, out: *mut *mut c_void) -> i32 {
    let name = core::str::from_utf8(unsafe { core::slice::from_raw_parts(name, len as usize) }).unwrap();
    let handle = match name {
        "inter-14.hbf" => 1,
        "inter-28.hbf" => 2,
        "material-symbols-32.hbf" => 3,
        _ => return -5,
    };
    unsafe { out.write(handle as *mut c_void); }
    0
}

unsafe extern "C" fn visual_measure(font: *const c_void, text: *const u8, len: u32) -> i32 {
    let value = core::str::from_utf8(unsafe { core::slice::from_raw_parts(text, len as usize) }).unwrap();
    value.chars().count() as i32 * if font as usize == 2 { 12 } else { 7 }
}

unsafe extern "C" fn visual_info(font: *const c_void, out: *mut esp32os_app::raw::FontInfo) -> i32 {
    let size = match font as usize { 1 => 14, 2 => 28, 3 => 32, _ => return -33 };
    unsafe { out.write(esp32os_app::raw::FontInfo { size, height: size, format: if size == 32 { 1 } else { 2 } }); }
    0
}

unsafe extern "C" fn visual_draw(
    _: *const c_void, x: i32, y: i32, _: u32, text: *const u8, len: u32, cx: i32, cy: i32, w: u32, h: u32,
) -> i32 {
    let value = core::str::from_utf8(unsafe { core::slice::from_raw_parts(text, len as usize) }).unwrap();
    DRAW.lock().unwrap().clipped.push((value.into(), x, y, cx, cy, w, h));
    0
}

static METRICS: esp32os_app::raw::FontMetricsV1 = esp32os_app::raw::FontMetricsV1 {
    version: 1,
    struct_size: core::mem::size_of::<esp32os_app::raw::FontMetricsV1>() as u32,
    measure: visual_measure, draw_clipped: visual_draw, info: visual_info,
};

unsafe extern "C" fn visual_interface(id: u32, version: u32, out: *mut *const c_void) -> i32 {
    if id != esp32os_app::CAP_FONT_METRICS || version != 1 { return -34; }
    unsafe { out.write(core::ptr::from_ref(&METRICS).cast()); }
    0
}

fn visual_api() -> esp32os_app::raw::DiscoveryExtension {
    let mut base = api();
    base.struct_size = core::mem::size_of::<esp32os_app::raw::DiscoveryExtension>() as u32;
    esp32os_app::raw::DiscoveryExtension {
        font: esp32os_app::raw::FontExtension { base, font_load: visual_font_load, font_draw, font_free },
        get_interface: visual_interface,
    }
}

#[test]
fn styled_tiles_use_configured_colors_icons_and_clipped_state() {
    let _guard = DRAW_TEST.lock().unwrap();
    *DRAW.lock().unwrap() = DrawState::default();
    let api = visual_api();
    let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
    let fonts = visual::Fonts::load(&app).unwrap();
    let rect = TileRect { x: 10, y: 20, width: 140, height: 120 };
    let tile = serde_json::json!({"type":1,"title":"Temperature","bg_color":0x123456,"icon_name":"mdi:thermometer"});
    visual::tile(&app, &fonts, rect, &tile, None, Some(("23", Some("°C")))).unwrap();
    let state = DRAW.lock().unwrap();
    assert!(state.rectangles.iter().any(|rect| rect.4 == 0x123456));
    assert!(state.clipped.iter().any(|draw| draw.0 == "\u{e1ff}"));
    let value = state.clipped.iter().find(|draw| draw.0 == "23").unwrap();
    let unit = state.clipped.iter().find(|draw| draw.0 == "°C").unwrap();
    assert!(value.2 + 28 <= unit.2);
    for (_, x, y, cx, cy, width, height) in &state.clipped {
        assert!(*cx >= rect.x && *cy >= rect.y);
        assert!(*cx + *width as i32 <= rect.x + rect.width);
        assert!(*cy + *height as i32 <= rect.y + rect.height);
        assert!(*x >= *cx && *y >= *cy);
    }
}

#[test]
fn sensor_formats_live_value_and_bounds_its_gauge() {
    let _guard = DRAW_TEST.lock().unwrap();
    *DRAW.lock().unwrap() = DrawState::default();
    let api = visual_api();
    let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
    let fonts = visual::Fonts::load(&app).unwrap();
    let rect = TileRect { x: 10, y: 20, width: 140, height: 120 };
    let tile = serde_json::json!({"type":1,"sensor_decimals":"2","sensor_display_mode":1,
        "sensor_gauge_min":10,"sensor_gauge_max":30,"sensor_unit":"°C"});
    visual::tile(&app, &fonts, rect, &tile, None, Some(("25", Some("K")))).unwrap();
    let state = DRAW.lock().unwrap();
    assert!(state.clipped.iter().any(|draw| draw.0 == "25.00"));
    assert!(state.clipped.iter().any(|draw| draw.0 == "°C"));
    assert!(state.rectangles.iter().any(|draw| draw.4 == 0x26A69A));
    assert!(state.rectangles.iter().any(|draw| draw.4 == 0x333333));
    for (x, y, width, height, color) in &state.rectangles {
        if matches!(*color, 0x26A69A | 0x333333) {
            assert!(*x >= rect.x + 8 && *x + *width as i32 <= rect.x + 68);
            assert!(*y >= rect.y + rect.height - 68 && *y + *height as i32 <= rect.y + rect.height - 8);
        }
    }
}

#[test]
fn sensor_gauge_clamps_and_rejects_invalid_values_and_ranges() {
    let _guard = DRAW_TEST.lock().unwrap();
    let api = visual_api();
    let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
    let fonts = visual::Fonts::load(&app).unwrap();
    let rect = TileRect { x: 10, y: 20, width: 140, height: 120 };
    let mut previous = 0;
    for (value, min, max, expected_track, expect_fill) in [
        ("-1", 0, 100, true, false), ("unknown", 0, 100, true, false),
        ("25", 0, 100, true, true), ("50", 0, 100, true, true),
        ("200", 0, 100, false, true), ("20", 20, 20, false, false),
    ] {
        *DRAW.lock().unwrap() = DrawState::default();
        let tile = serde_json::json!({"type":1,"sensor_display_mode":1,
            "sensor_gauge_min":min,"sensor_gauge_max":max});
        visual::tile(&app, &fonts, rect, &tile, None, Some((value, None))).unwrap();
        let state = DRAW.lock().unwrap();
        let filled: u32 = state.rectangles.iter().filter(|draw| draw.4 == 0x26A69A).map(|draw| draw.2 * draw.3).sum();
        let track = state.rectangles.iter().any(|draw| draw.4 == 0x333333);
        assert_eq!(track, expected_track);
        assert_eq!(filled > 0, expect_fill);
        if expect_fill {
            assert!(filled > previous);
            previous = filled;
        }
    }
}

#[test]
fn sensor_arc_fills_clockwise_from_lower_left_and_stays_clear_of_text() {
    let _guard = DRAW_TEST.lock().unwrap();
    *DRAW.lock().unwrap() = DrawState::default();
    let api = visual_api();
    let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
    let fonts = visual::Fonts::load(&app).unwrap();
    let rect = TileRect { x: 10, y: 20, width: 140, height: 120 };
    let tile = serde_json::json!({"type":1,"sensor_display_mode":1,"sensor_unit":"W"});
    visual::tile(&app, &fonts, rect, &tile, None, Some(("50", None))).unwrap();
    let state = DRAW.lock().unwrap();
    let pixel = |x: i32, y: i32| state.rectangles.iter().rev()
        .find(|draw| x >= draw.0 && x < draw.0 + draw.2 as i32 && y >= draw.1 && y < draw.1 + draw.3 as i32)
        .map(|draw| draw.4);
    let (x, y) = (rect.x + 8, rect.y + rect.height - 68);
    assert_eq!(pixel(x + 10, y + 49), Some(0x26A69A));
    assert_eq!(pixel(x + 1, y + 29), Some(0x26A69A));
    assert_eq!(pixel(x + 58, y + 29), Some(0x333333));
    assert_eq!(pixel(x + 49, y + 49), Some(0x333333));
    let value = state.clipped.iter().find(|draw| draw.0 == "50").unwrap();
    let unit = state.clipped.iter().find(|draw| draw.0 == "W").unwrap();
    assert!(value.3 >= x + 60 && unit.3 >= x + 60);
}

#[test]
fn sensor_arc_falls_back_to_value_on_narrow_tiles_and_is_opt_in() {
    let _guard = DRAW_TEST.lock().unwrap();
    let api = visual_api();
    let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
    let fonts = visual::Fonts::load(&app).unwrap();
    for (width, mode) in [(50, 1), (140, 0)] {
        *DRAW.lock().unwrap() = DrawState::default();
        let rect = TileRect { x: 10, y: 20, width, height: 120 };
        let tile = serde_json::json!({"type":1,"sensor_display_mode":mode});
        visual::tile(&app, &fonts, rect, &tile, None, Some(("42", None))).unwrap();
        let state = DRAW.lock().unwrap();
        assert!(state.clipped.iter().any(|draw| draw.0 == "42"));
        assert!(!state.rectangles.iter().any(|draw| matches!(draw.4, 0x333333 | 0x26A69A)));
    }
}

#[test]
fn clock_uses_local_time_and_legacy_or_explicit_display_options() {
    let tile = serde_json::json!({"clock_flags":3,"clock_time_format":2,
        "clock_date_format":2,"clock_show_weekday":true});
    let (time, date) = visual::clock_values(&tile, 1_704_067_200).unwrap();
    assert_eq!(time.as_deref(), Some("12:00 AM"));
    assert_eq!(date.as_deref(), Some("Monday, 01/01/2024"));
    let date_only = serde_json::json!({"sensor_decimals":1,"clock_show_time":false,
        "clock_show_date":true,"clock_date_format":3});
    let (time, date) = visual::clock_values(&date_only, -1).unwrap();
    assert_eq!(time, None);
    assert_eq!(date.as_deref(), Some("1969/12/31"));
}

#[test]
fn clock_renders_legacy_on_off_options() {
    let tile = serde_json::json!({"sensor_decimals":0,"clock_show_time":"on","clock_show_date":"on",
        "clock_show_weekday":"off"});
    let (time, date) = visual::clock_values(&tile, 1_704_067_200).unwrap();
    assert_eq!(time.as_deref(), Some("00:00"));
    assert_eq!(date.as_deref(), Some("01.01.2024"));
    let tile = serde_json::json!({"sensor_decimals":3,"clock_show_time":"off","clock_show_date":"on"});
    let (time, date) = visual::clock_values(&tile, 1_704_067_200).unwrap();
    assert_eq!(time, None);
    assert_eq!(date.as_deref(), Some("01.01.2024"));
}

#[test]
fn clock_reports_unavailable_wall_clock() {
    let _guard = DRAW_TEST.lock().unwrap();
    *DRAW.lock().unwrap() = DrawState::default();
    let api = visual_api();
    let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
    let fonts = visual::Fonts::load(&app).unwrap();
    visual::clock(&app, &fonts, TileRect { x: 10, y: 20, width: 180, height: 100 },
        &serde_json::json!({"type":9}), None).unwrap();
    assert!(DRAW.lock().unwrap().clipped.iter().any(|draw| draw.0.starts_with("Time unavailable")));
}

#[test]
fn clock_refreshes_after_a_minute_even_with_continuous_events() {
    use core::sync::atomic::{AtomicI64, Ordering};
    static TIME: AtomicI64 = AtomicI64::new(1_704_067_200);
    unsafe extern "C" fn now() -> i64 { TIME.load(Ordering::SeqCst) }
    unsafe extern "C" fn local(value: i64, output: *mut i64) -> i32 {
        unsafe { output.write(value); }
        0
    }
    static WALL: esp32os_app::raw::WallClockV1 = esp32os_app::raw::WallClockV1 {
        version: 1, struct_size: core::mem::size_of::<esp32os_app::raw::WallClockV1>() as u32,
        unix_seconds: now, local_seconds: local,
    };
    unsafe extern "C" fn interface(id: u32, version: u32, output: *mut *const c_void) -> i32 {
        if id == esp32os_app::CAP_WALL_CLOCK && version == 1 {
            unsafe { output.write(core::ptr::from_ref(&WALL).cast()); }
            0
        } else {
            unsafe { visual_interface(id, version, output) }
        }
    }
    struct T(usize);
    impl Transport for T {
        type Error = ();
        fn exchange(&mut self, _: &[u8], _: &mut [u8]) -> core::result::Result<usize, ()> { Err(()) }
    }
    impl DesktopTransport for T {
        fn next_ui_event(&mut self, _: &App<'_>, _: u32) -> Result<Event> {
            self.0 += 1;
            if self.0 == 2 { TIME.fetch_add(60, Ordering::SeqCst); }
            if self.0 == 3 { Ok(Event { kind: EVENT_BUTTON, value: CLOSE_BUTTON, ..Event::default() }) }
            else { Ok(Event { kind: esp32os_app::EVENT_POINTER, ..Event::default() }) }
        }
    }
    let _guard = DRAW_TEST.lock().unwrap();
    TIME.store(1_704_067_200, Ordering::SeqCst);
    *DRAW.lock().unwrap() = DrawState::default();
    let mut api = visual_api();
    api.get_interface = interface;
    let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
    let grid = Grid::from_json(br#"[{"type":9}]"#).unwrap();
    browse(&app, &mut T(0), grid, false, |_| false).unwrap();
    let state = DRAW.lock().unwrap();
    assert!(state.clipped.iter().any(|draw| draw.0 == "00:00"));
    assert!(state.clipped.iter().any(|draw| draw.0 == "00:01"));
}

#[test]
fn switch_displays_distinct_live_states_without_adding_a_control() {
    let _guard = DRAW_TEST.lock().unwrap();
    let api = visual_api();
    let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
    let fonts = visual::Fonts::load(&app).unwrap();
    let rect = TileRect { x: 10, y: 20, width: 140, height: 120 };
    let tile = serde_json::json!({"type":5,"title":"Light"});
    for (value, label, color) in [("on", "ON", 0x3B82F6), ("off", "OFF", 0x2A2A2A)] {
        *DRAW.lock().unwrap() = DrawState::default();
        visual::tile(&app, &fonts, rect, &tile, None, Some((value, None))).unwrap();
        let state = DRAW.lock().unwrap();
        assert!(state.clipped.iter().any(|draw| draw.0 == label));
        assert!(state.rectangles.iter().any(|draw| draw.4 == color));
        assert!(state.buttons.is_empty());
    }
}

#[test]
fn missing_fonts_fall_back_and_small_tiles_keep_drawing_in_bounds() {
    let _guard = DRAW_TEST.lock().unwrap();
    *DRAW.lock().unwrap() = DrawState::default();
    let mut api = visual_api();
    api.font.font_load = missing_font_load;
    let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
    let fonts = visual::Fonts::load(&app).unwrap();
    let rect = TileRect { x: 10, y: 20, width: 48, height: 38 };
    let tile = serde_json::json!({"type":10,"title":"A very long title","text_value":"hello"});
    visual::tile(&app, &fonts, rect, &tile, None, None).unwrap();
    let state = DRAW.lock().unwrap();
    assert_eq!(state.logs.len(), 3);
    assert!(state.logs.iter().all(|message| message.contains("(-5)")));
    assert!(state.rectangles.iter().any(|rect| rect.4 == 0x353535));
    assert!(state.texts.iter().any(|text| text == "A ve"));
    for (x, y, text) in &state.text_positions {
        assert!(*x >= rect.x && *y >= rect.y);
        assert!(*x + text.chars().count() as i32 * 8 <= rect.x + rect.width);
        assert!(*y + 16 <= rect.y + rect.height);
    }
}

#[test]
fn navigation_remains_a_button_and_icons_can_be_disabled() {
    let _guard = DRAW_TEST.lock().unwrap();
    *DRAW.lock().unwrap() = DrawState::default();
    let api = visual_api();
    let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
    let fonts = visual::Fonts::load(&app).unwrap();
    let rect = TileRect { x: 10, y: 20, width: 140, height: 120 };
    let tile = serde_json::json!({"type":4,"title":"Room","navigate_target":1,"icon_name":"NONE"});
    visual::tile(&app, &fonts, rect, &tile, Some(TILE_BUTTON_BASE), None).unwrap();
    let state = DRAW.lock().unwrap();
    assert_eq!(state.buttons, [TILE_BUTTON_BASE]);
    assert!(state.rectangles.iter().any(|rect| rect.4 == 0x1A2A3A));
    assert!(state.clipped.iter().any(|draw| draw.0 == "Tap to open"));
    assert!(!state.clipped.iter().any(|draw| draw.0 == "\u{e2c7}"));
}

#[test]
fn text_tiles_show_values_and_unknown_icons_use_the_help_glyph() {
    let _guard = DRAW_TEST.lock().unwrap();
    *DRAW.lock().unwrap() = DrawState::default();
    let api = visual_api();
    let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
    let fonts = visual::Fonts::load(&app).unwrap();
    let rect = TileRect { x: 10, y: 20, width: 140, height: 120 };
    let tile = serde_json::json!({"type":10,"title":"Message","text_value":"Hello","icon_name":"mdi:unknown"});
    visual::tile(&app, &fonts, rect, &tile, None, None).unwrap();
    let state = DRAW.lock().unwrap();
    assert!(state.clipped.iter().any(|draw| draw.0 == "Hello"));
    assert!(state.clipped.iter().any(|draw| draw.0 == "\u{e8fd}"));
}

#[test]
fn text_tiles_wrap_words_and_preserve_explicit_lines() {
    let _guard = DRAW_TEST.lock().unwrap();
    *DRAW.lock().unwrap() = DrawState::default();
    let api = visual_api();
    let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
    let fonts = visual::Fonts::load(&app).unwrap();
    let rect = TileRect { x: 10, y: 20, width: 90, height: 120 };
    let tile = serde_json::json!({"type":10,"text_value":"hello world\nagain","icon_name":"none"});
    visual::tile(&app, &fonts, rect, &tile, None, None).unwrap();
    let state = DRAW.lock().unwrap();
    for expected in ["hello", "world", "again"] {
        assert!(state.clipped.iter().any(|draw| draw.0 == expected));
    }
    assert!(state.clipped.iter().all(|draw| draw.3 >= rect.x && draw.4 >= rect.y
        && draw.3 + draw.5 as i32 <= rect.x + rect.width
        && draw.4 + draw.6 as i32 <= rect.y + rect.height));
}

#[test]
fn climate_and_weather_tiles_render_live_detail() {
    let _guard = DRAW_TEST.lock().unwrap();
    let api = visual_api();
    let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
    let fonts = visual::Fonts::load(&app).unwrap();

    *DRAW.lock().unwrap() = DrawState::default();
    let climate = serde_json::json!({"type":17,"title":"Living room","entity_id":"climate.room"});
    let climate_state = hati_core::ha::EntityState {
        entity_id: "climate.room".into(),
        state: "heat".into(),
        unit: Some("°C".into()),
        brightness: None,
        color_temperature: None,
        rgb: None,
        climate: Some(hati_core::ha::ClimateState {
            current_temperature: Some(19.2),
            temperature: Some(21.5),
            target_temp_low: None,
            target_temp_high: None,
            min_temp: None,
            max_temp: None,
            target_temp_step: Some(0.5),
            action: Some("heating".into()),
            modes: Vec::new(),
        }),
        detail: None,
    };
    visual::tile_live(&app, &fonts, TileRect { x: 10, y: 20, width: 140, height: 120 },
        &climate, None, Some(&climate_state), None, None, None).unwrap();
    assert!(DRAW.lock().unwrap().clipped.iter().any(|draw| draw.0 == "19.2"));
    assert!(DRAW.lock().unwrap().clipped.iter().any(|draw| draw.0 == "Target 21.5°C"));

    *DRAW.lock().unwrap() = DrawState::default();
    let weather = serde_json::json!({"type":12,"title":"Outside"});
    let weather_state = hati_core::ha::EntityState {
        entity_id: "weather.home".into(),
        state: "sunny".into(),
        unit: Some("°C".into()),
        brightness: None,
        color_temperature: None,
        rgb: None,
        climate: None,
        detail: Some(hati_core::ha::EntityDetail::Weather {
            temperature: Some(12.5),
            condition: "sunny".into(),
        }),
    };
    visual::tile_live(&app, &fonts, TileRect { x: 10, y: 20, width: 140, height: 120 },
        &weather, None, Some(&weather_state), None, None, None).unwrap();
    assert!(DRAW.lock().unwrap().clipped.iter().any(|draw| draw.0 == "12.5°C"));
    assert!(DRAW.lock().unwrap().clipped.iter().any(|draw| draw.0 == "sunny"));
}

#[test]
fn weather_uses_forecast_and_reports_missing_forecast() {
    let _guard = DRAW_TEST.lock().unwrap();
    let api = visual_api();
    let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
    let fonts = visual::Fonts::load(&app).unwrap();
    let rect = TileRect { x: 10, y: 20, width: 300, height: 200 };
    let weather = hati_core::ha::EntityState {
        entity_id: "weather.home".into(), state: "sunny".into(), unit: Some("°C".into()),
        brightness: None, color_temperature: None, rgb: None, climate: None,
        detail: Some(hati_core::ha::EntityDetail::Weather { temperature: Some(12.5), condition: "sunny".into() }),
    };
    let forecast = hati_core::ha::EntityState {
        entity_id: "sensor.owm_onecall_daily".into(), state: "ok".into(), unit: None,
        brightness: None, color_temperature: None, rgb: None, climate: None,
        detail: Some(hati_core::ha::EntityDetail::DailyForecast(vec![hati_core::ha::ForecastDay {
            timestamp: 1_704_067_200, low: 2.0, high: 12.0, icon: "01d".into(),
            precipitation: None, probability: None,
        }])),
    };
    let tile = serde_json::json!({"type":12,"title":"Outside"});
    *DRAW.lock().unwrap() = DrawState::default();
    visual::tile_live(&app, &fonts, rect, &tile, None, Some(&weather), Some(&forecast), None, None).unwrap();
    {
        let state = DRAW.lock().unwrap();
        for expected in ["12.5°C", "sunny", "Day 1", "12°", "2°"] {
            assert!(state.clipped.iter().any(|draw| draw.0 == expected), "missing {expected}");
        }
        assert!(state.clipped.iter().all(|draw| draw.3 >= rect.x && draw.4 >= rect.y
            && draw.3 + draw.5 as i32 <= rect.x + rect.width
            && draw.4 + draw.6 as i32 <= rect.y + rect.height));
    }
    *DRAW.lock().unwrap() = DrawState::default();
    visual::tile_live(&app, &fonts, rect, &tile, None, Some(&weather), None, None, None).unwrap();
    assert!(DRAW.lock().unwrap().clipped.iter().any(|draw| draw.0 == "Forecast unavailable"));
}

#[test]
fn large_weather_displays_daily_conditions_and_precipitation_without_faking_missing_data() {
    let _guard = DRAW_TEST.lock().unwrap();
    *DRAW.lock().unwrap() = DrawState::default();
    let api = visual_api();
    let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
    let fonts = visual::Fonts::load(&app).unwrap();
    let rect = TileRect { x: 10, y: 20, width: 1000, height: 500 };
    let weather = hati_core::ha::EntityState {
        entity_id: "weather.home".into(), state: "sunny".into(), unit: Some("°C".into()),
        brightness: None, color_temperature: None, rgb: None, climate: None,
        detail: Some(hati_core::ha::EntityDetail::Weather { temperature: Some(12.5), condition: "sunny".into() }),
    };
    let forecast = hati_core::ha::EntityState {
        entity_id: "sensor.owm_onecall_daily".into(), state: "ok".into(), unit: None,
        brightness: None, color_temperature: None, rgb: None, climate: None,
        detail: Some(hati_core::ha::EntityDetail::DailyForecast(vec![
            hati_core::ha::ForecastDay { timestamp: 1_704_067_200, low: 2.0, high: 12.0,
                icon: "01d".into(), precipitation: Some(3.5), probability: Some(60.0) },
            hati_core::ha::ForecastDay { timestamp: 1_704_153_600, low: -1.0, high: 5.0,
                icon: "10d".into(), precipitation: None, probability: None },
        ])),
    };
    let hourly = hati_core::ha::EntityState {
        entity_id: "sensor.owm_onecall_hourly".into(), state: "ok".into(), unit: None,
        brightness: None, color_temperature: None, rgb: None, climate: None,
        detail: Some(hati_core::ha::EntityDetail::HourlyForecast(vec![
            hati_core::ha::ForecastHour { timestamp: 1_704_067_200, temperature: 2.0 },
            hati_core::ha::ForecastHour { timestamp: 1_704_070_800, temperature: 3.0 },
        ])),
    };
    visual::tile_live(&app, &fonts, rect, &serde_json::json!({"type":12,"title":"Outside"}), None,
        Some(&weather), Some(&forecast), Some(&hourly), None).unwrap();
    let state = DRAW.lock().unwrap();
    for expected in ["12.5 °C", "12.0 °C", "2.0 °C", "3.5 mm", "60 %", "-- mm", "-- %", "Hourly forecast unavailable"] {
        assert!(state.clipped.iter().any(|draw| draw.0 == expected), "missing {expected}");
    }
    let title = state.clipped.iter().find(|draw| draw.0 == "Outside").unwrap();
    assert!(title.1 >= rect.x + rect.width / 2);
    assert!(state.rectangles.iter().any(|(x, y, _, _, color)|
        *x >= rect.x + 8 && *x < rect.x + 56 && *y >= rect.y + 42 && *y < rect.y + 58 && *color == 0xFFFFFF));
    for offset in [108, 225, 355, 445] {
        assert!(state.rectangles.iter().any(|entry| entry.1 == rect.y + offset && entry.4 == 0x3A4A5A));
    }
    let icons: Vec<Vec<_>> = [8, 8 + (rect.width - 16) / 2].into_iter().map(|column| {
        let left = rect.x + column + ((rect.width - 16) / 2 - 48) / 2;
        state.rectangles.iter()
            .filter(|(x, y, _, _, _)| *x >= left && *x < left + 48
                && *y >= rect.y + 130 && *y < rect.y + 178)
            .map(|(x, y, width, height, color)| (*x - left, *y - rect.y, *width, *height, *color))
            .collect()
    }).collect();
    assert!(!icons[0].is_empty());
    assert!(!icons[1].is_empty());
    assert!(icons[0].iter().any(|(_, y, _, _, _)| *y >= 162));
    assert_ne!(icons[0], icons[1]);
    assert!(state.rectangles.iter().any(|entry| entry.4 == 0x2996F3));
    assert!(!state.rectangles.iter().any(|entry| entry.4 == 0xFFB73B));
    assert!(state.rectangles.iter().all(|(x, y, width, height, _)| *x >= rect.x && *y >= rect.y
        && *x + *width as i32 <= rect.x + rect.width
        && *y + *height as i32 <= rect.y + rect.height));
    drop(state);
    *DRAW.lock().unwrap() = DrawState::default();
    visual::tile_live(&app, &fonts, rect, &serde_json::json!({"type":12,"icon_name":"none"}), None,
        Some(&weather), Some(&forecast), None, None).unwrap();
    assert!(!DRAW.lock().unwrap().rectangles.iter().any(|(x, y, _, _, color)|
        *x >= rect.x + 8 && *x < rect.x + 56 && *y >= rect.y + 10 && *y < rect.y + 58 && *color == 0xFFFFFF));
    *DRAW.lock().unwrap() = DrawState::default();
    let compact = TileRect { x: 10, y: 20, width: 600, height: 320 };
    visual::tile_live(&app, &fonts, compact, &serde_json::json!({"type":12}), None,
        Some(&weather), Some(&forecast), None, None).unwrap();
    let state = DRAW.lock().unwrap();
    assert!(state.clipped.iter().any(|draw| draw.0 == "60%"));
    assert!(state.rectangles.iter().all(|(x, y, width, height, _)| *x >= compact.x && *y >= compact.y
        && *x + *width as i32 <= compact.x + compact.width
        && *y + *height as i32 <= compact.y + compact.height));
    drop(state);
    *DRAW.lock().unwrap() = DrawState::default();
    let small = TileRect { x: 10, y: 20, width: 300, height: 220 };
    visual::tile_live(&app, &fonts, small, &serde_json::json!({"type":12}), None,
        Some(&weather), Some(&forecast), None, None).unwrap();
    let state = DRAW.lock().unwrap();
    assert!(state.rectangles.iter().any(|(_, y, _, _, color)|
        *y >= small.y + small.height - 72 && *y < small.y + small.height - 56 && *color == 0xFFFFFF));
    for expected in ["12°", "2°"] {
        assert!(state.clipped.iter().any(|draw| draw.0 == expected), "missing {expected}");
    }
}

#[test]
fn desktop_subscribes_hourly_for_a_large_weather_tile() {
    let grid = Grid::from_json(br#"[{"type":12,"entity_id":"weather.home","col":0,"row":0,"span_w":7,"span_h":5}]"#).unwrap();
    assert_eq!(visible_entities(Some(&grid), 1280, 736),
        ["weather.home", "sensor.owm_onecall_daily", "sensor.owm_onecall_hourly"]);
    let grid = Grid::from_json(br#"[{"type":12,"entity_id":"weather.home","col":0,"row":0}]"#).unwrap();
    assert_eq!(visible_entities(Some(&grid), 1280, 736), ["weather.home", "sensor.owm_onecall_daily"]);
    let grid = Grid::from_json(br#"[
        {"type":12,"entity_id":"weather.home","col":0,"row":0,"span_w":7,"span_h":4},
        {"type":1,"entity_id":"sensor.owm_onecall_hourly","col":0,"row":4}
    ]"#).unwrap();
    assert!(visible_entities(Some(&grid), 1280, 736).iter().any(|id| id == "sensor.owm_onecall_hourly"));
}

#[test]
fn large_weather_tile_draws_hourly_forecast_and_keeps_live_updates() {
    unsafe extern "C" fn now() -> i64 { 1_704_067_200 }
    unsafe extern "C" fn local(value: i64, output: *mut i64) -> i32 {
        unsafe { output.write(value); }
        0
    }
    static WALL: esp32os_app::raw::WallClockV1 = esp32os_app::raw::WallClockV1 {
        version: 1, struct_size: core::mem::size_of::<esp32os_app::raw::WallClockV1>() as u32,
        unix_seconds: now, local_seconds: local,
    };
    unsafe extern "C" fn interface(id: u32, version: u32, output: *mut *const c_void) -> i32 {
        if id == esp32os_app::CAP_WALL_CLOCK && version == 1 {
            unsafe { output.write(core::ptr::from_ref(&WALL).cast()); }
            0
        } else {
            unsafe { live_interface(id, version, output) }
        }
    }
    struct WeatherTransport {
        inbox: Inbox,
        following: VecDeque<Vec<u8>>,
        entities: Vec<String>,
        ticks: usize,
    }
    impl Transport for WeatherTransport {
        type Error = ();
        fn exchange(&mut self, request: &[u8], response: &mut [u8]) -> core::result::Result<usize, ()> {
            let op = *request.get(1).ok_or(())?;
            if op == ha_subscriptions::SUBSCRIBE_FRESH {
                let Some(ha_subscriptions::Request::SubscribeFresh { entity, .. }) = ha_subscriptions::decode(request) else { return Err(()); };
                let id = self.entities.len() as u64 + 2;
                self.entities.push(entity.into());
                self.inbox.push(format!(r#"{{"id":{id},"type":"result","success":true}}"#).into_bytes()).map_err(|_| ())?;
                let attributes = match entity {
                    "weather.home" => String::from(r#"{"temperature":12.5,"temperature_unit":"°C"}"#),
                    "sensor.owm_onecall_daily" => String::from(r#"{"daily":[{"dt":1704067200,"temp":{"min":2,"max":12}}]}"#),
                    "sensor.owm_onecall_hourly" => {
                        let hours: Vec<_> = (0..48).map(|index| serde_json::json!({
                            "dt": 1_704_067_200i64 + index * 3600, "temp": 4.0 + index as f64 / 10.0,
                            "feels_like": 11.0, "pressure": 1012, "humidity": 82, "dew_point": 8.3,
                            "uvi": 0.1, "clouds": 64, "visibility": 10000, "wind_speed": 2.1,
                            "wind_deg": 185, "wind_gust": 3.5, "weather": [{"id": 804,
                                "main": "Clouds", "description": "overcast clouds", "icon": "04d"}],
                            "pop": 0.15, "rain": {"1h": 0.25}
                        })).collect();
                        serde_json::json!({"hourly": hours}).to_string()
                    }
                    _ => return Err(()),
                };
                self.following.push_back(format!(
                    r#"{{"id":{id},"type":"event","event":{{"a":{{"{entity}":{{"s":"sunny","a":{attributes}}}}}}}}}"#
                ).into_bytes());
                return Ok(document_wire::encode_response(response, op, 0, &id.to_le_bytes()).unwrap());
            }
            let size = self.inbox.dispatch(Some(1), 1, Connection::Ready, request, response).ok_or(())?;
            if op == ha_events::ACK && self.inbox.is_empty() {
                if let Some(message) = self.following.pop_front() { self.inbox.push(message).map_err(|_| ())?; }
            }
            Ok(size)
        }
    }
    impl DesktopTransport for WeatherTransport {
        fn next_ui_event(&mut self, _: &App<'_>, _: u32) -> Result<Event> {
            self.ticks += 1;
            Ok(if self.ticks == 20 { Event { kind: EVENT_BUTTON, value: CLOSE_BUTTON, ..Event::default() } }
                else { Event::default() })
        }
    }
    let _guard = DRAW_TEST.lock().unwrap();
    *DRAW.lock().unwrap() = DrawState::default();
    let mut api = live_api();
    api.get_interface = interface;
    let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
    let grid = Grid::from_json(br#"[{"type":12,"entity_id":"weather.home","col":0,"row":1,"span_w":7,"span_h":4}]"#).unwrap();
    let tile = layout_tiles(&grid, 1280, 800)[0].rect;
    let mut inbox = Inbox::default();
    inbox.clear().unwrap();
    let mut transport = WeatherTransport { inbox, following: VecDeque::new(), entities: Vec::new(), ticks: 0 };
    browse(&app, &mut transport, grid, true, |_| false).unwrap();
    assert_eq!(transport.entities, ["weather.home", "sensor.owm_onecall_daily", "sensor.owm_onecall_hourly"]);
    let state = DRAW.lock().unwrap();
    assert!(state.texts.iter().any(|text| text == "12.5 °C"), "drawn: {:?}; logs: {:?}", state.texts, state.logs);
    assert!(state.texts.iter().any(|text| text == "12.0 °C"), "drawn: {:?}; logs: {:?}", state.texts, state.logs);
    assert!(state.rectangles.iter().any(|rect| rect.4 == 0xFFB73B), "logs: {:?}", state.logs);
    assert!(state.texts.iter().any(|text| text == "Home Assistant live state connected"),
        "drawn: {:?}; logs: {:?}", state.texts, state.logs);
    assert!(state.rectangles.iter().filter(|rect| rect.4 == 0xFFB73B).all(|(x, y, width, height, _)|
        *x >= tile.x + 8 && *x + *width as i32 <= tile.x + tile.width - 8
        && *y >= tile.y + 264 && *y + *height as i32 <= tile.y + 324));
    assert!(!state.logs.iter().any(|message| message.contains("Cache(TooLarge)")));
}

#[test]
fn wled_displays_live_brightness_and_preset_without_controls() {
    let _guard = DRAW_TEST.lock().unwrap();
    *DRAW.lock().unwrap() = DrawState::default();
    let api = visual_api();
    let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
    let fonts = visual::Fonts::load(&app).unwrap();
    let rect = TileRect { x: 10, y: 20, width: 200, height: 140 };
    let light = hati_core::ha::EntityState {
        entity_id: "light.strip".into(), state: "on".into(), unit: None,
        brightness: Some(128), color_temperature: None, rgb: None, climate: None, detail: None,
    };
    let preset = hati_core::ha::EntityState {
        entity_id: "select.strip_preset".into(), state: "Relax".into(), unit: None,
        brightness: None, color_temperature: None, rgb: None, climate: None, detail: None,
    };
    let tile = serde_json::json!({"type":21,"entity_id":"light.strip"});
    visual::tile_live(&app, &fonts, rect, &tile, None, Some(&light), Some(&preset), None, None).unwrap();
    let state = DRAW.lock().unwrap();
    assert!(state.clipped.iter().any(|draw| draw.0 == "50%"));
    assert!(state.clipped.iter().any(|draw| draw.0 == "Preset: Relax"));
    assert!(state.rectangles.iter().any(|draw| draw.3 == 44 && draw.4 == 0xFFD54F));
    assert!(state.buttons.is_empty());
}

#[test]
fn media_displays_separate_title_artist_and_volume() {
    let _guard = DRAW_TEST.lock().unwrap();
    *DRAW.lock().unwrap() = DrawState::default();
    let api = visual_api();
    let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
    let fonts = visual::Fonts::load(&app).unwrap();
    let media = hati_core::ha::EntityState {
        entity_id: "media_player.room".into(), state: "playing".into(), unit: None,
        brightness: None, color_temperature: None, rgb: None, climate: None,
        detail: Some(hati_core::ha::EntityDetail::Media {
            title: "Track".into(), artist: "Artist".into(), volume: Some(0.42),
        }),
    };
    visual::tile_live(&app, &fonts, TileRect { x: 10, y: 20, width: 200, height: 170 },
        &serde_json::json!({"type":15,"title":"Music"}), None, Some(&media), None, None, None).unwrap();
    let state = DRAW.lock().unwrap();
    for expected in ["Track", "Artist", "playing", "Volume 42%"] {
        assert!(state.clipped.iter().any(|draw| draw.0 == expected));
    }
}

#[test]
fn desktop_subscribes_and_draws_the_wled_preset_entity() {
    struct T { inbox: Inbox, queued: VecDeque<Vec<u8>>, next_id: u64, ticks: usize }
    impl Transport for T {
        type Error = ();
        fn exchange(&mut self, request: &[u8], response: &mut [u8]) -> core::result::Result<usize, ()> {
            if request.get(1) == Some(&ha_subscriptions::SUBSCRIBE_FRESH) {
                let entity = match ha_subscriptions::decode(request) {
                    Some(ha_subscriptions::Request::SubscribeFresh { entity, .. }) => entity,
                    _ => return Err(()),
                };
                let (name, state, attrs) = match entity {
                    "light.strip" => (entity, "on", r#"{"brightness":128}"#),
                    "select.strip_preset" => (entity, "Relax", "{}"),
                    _ => return Err(()),
                };
                let id = self.next_id;
                self.next_id += 1;
                self.queued.push_back(format!(r#"{{"id":{id},"type":"result","success":true}}"#).into_bytes());
                self.queued.push_back(format!(
                    r#"{{"id":{id},"type":"event","event":{{"a":{{"{name}":{{"s":"{state}","a":{attrs}}}}}}}}}"#
                ).into_bytes());
                if self.inbox.is_empty() { self.inbox.push(self.queued.pop_front().unwrap()).map_err(|_| ())?; }
                return Ok(document_wire::encode_response(response, ha_subscriptions::SUBSCRIBE_FRESH, 0, &id.to_le_bytes()).unwrap());
            }
            let op = *request.get(1).ok_or(())?;
            let size = self.inbox.dispatch(Some(1), 1, Connection::Ready, request, response).ok_or(())?;
            if op == ha_events::ACK && self.inbox.is_empty()
                && let Some(message) = self.queued.pop_front()
            {
                self.inbox.push(message).map_err(|_| ())?;
            }
            Ok(size)
        }
    }
    impl DesktopTransport for T {
        fn next_ui_event(&mut self, _: &App<'_>, _: u32) -> Result<Event> {
            self.ticks += 1;
            Ok(if self.ticks == 16 {
                Event { kind: EVENT_BUTTON, value: CLOSE_BUTTON, ..Event::default() }
            } else { Event::default() })
        }
    }
    unsafe extern "C" fn interface(id: u32, version: u32, out: *mut *const c_void) -> i32 {
        if id == esp32os_app::CAP_CLOCK {
            unsafe { live_interface(id, version, out) }
        } else {
            unsafe { visual_interface(id, version, out) }
        }
    }
    let _guard = DRAW_TEST.lock().unwrap();
    *DRAW.lock().unwrap() = DrawState::default();
    let mut api = visual_api();
    api.get_interface = interface;
    let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
    let grid = Grid::from_json(br#"[{"type":21,"entity_id":"light.strip","span_w":2}]"#).unwrap();
    let mut inbox = Inbox::default();
    inbox.clear().unwrap();
    let mut transport = T { inbox, queued: VecDeque::new(), next_id: 2, ticks: 0 };
    browse(&app, &mut transport, grid, true, |_| false).unwrap();
    assert!(DRAW.lock().unwrap().clipped.iter().any(|draw| draw.0 == "Preset: Relax"));
}

#[test]
fn unavailable_data_is_explicit_for_data_dependent_tiles() {
    let _guard = DRAW_TEST.lock().unwrap();
    let api = visual_api();
    let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
    let fonts = visual::Fonts::load(&app).unwrap();
    let rect = TileRect { x: 10, y: 20, width: 280, height: 120 };
    for (kind, expected) in [(12, "Unavailable"), (14, "Energy statistics unavailable"),
        (18, "Camera preview unavailable")] {
        *DRAW.lock().unwrap() = DrawState::default();
        visual::tile_live(&app, &fonts, rect, &serde_json::json!({"type":kind}), None, None, None, None, None).unwrap();
        assert!(DRAW.lock().unwrap().clipped.iter().any(|draw| draw.0 == expected));
    }
}

#[test]
fn clock_and_full_width_weather_remain_visible_when_live_data_is_unavailable() {
    let _guard = DRAW_TEST.lock().unwrap();
    *DRAW.lock().unwrap() = DrawState::default();
    let api = visual_api();
    let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
    let fonts = visual::Fonts::load(&app).unwrap();
    let grid = Grid::from_json(br#"[
        {"type":9,"col":5,"row":0,"span_w":2},
        {"type":12,"title":"OpenWeatherMap","col":0,"row":1,"span_w":7,"span_h":4}
    ]"#).unwrap();
    draw_live(&app, Some(&grid), "Live updates stopped; see log", 0, None, &fonts, None, None, None).unwrap();
    let state = DRAW.lock().unwrap();
    assert!(state.clipped.iter().any(|draw| draw.0 == "Time unavailable"));
    assert!(state.clipped.iter().any(|draw| draw.0 == "Unavailable"));
}

#[test]
fn desktop_fetches_renders_and_releases_energy_statistics() {
    use core::sync::atomic::{AtomicU64, Ordering};
    static TICKS: AtomicU64 = AtomicU64::new(0);
    unsafe extern "C" fn monotonic() -> u64 { TICKS.load(Ordering::SeqCst) }
    unsafe extern "C" fn unix() -> i64 { 1_704_067_200 }
    unsafe extern "C" fn local(value: i64, out: *mut i64) -> i32 {
        unsafe { out.write(value); }
        0
    }
    static MONOTONIC: esp32os_app::raw::ClockV1 = esp32os_app::raw::ClockV1 {
        version: 1, struct_size: core::mem::size_of::<esp32os_app::raw::ClockV1>() as u32, monotonic_ns: monotonic,
    };
    static WALL: esp32os_app::raw::WallClockV1 = esp32os_app::raw::WallClockV1 {
        version: 1, struct_size: core::mem::size_of::<esp32os_app::raw::WallClockV1>() as u32,
        unix_seconds: unix, local_seconds: local,
    };
    unsafe extern "C" fn interface(id: u32, version: u32, out: *mut *const c_void) -> i32 {
        if version != 1 { return -34; }
        let value = match id {
            esp32os_app::CAP_CLOCK => core::ptr::from_ref(&MONOTONIC).cast(),
            esp32os_app::CAP_WALL_CLOCK => core::ptr::from_ref(&WALL).cast(),
            _ => return unsafe { visual_interface(id, version, out) },
        };
        unsafe { out.write(value); }
        0
    }
    struct T { inbox: Inbox, starts: usize, releases: usize, ticks: usize, running: bool }
    impl Transport for T {
        type Error = ();
        fn exchange(&mut self, request: &[u8], response: &mut [u8]) -> core::result::Result<usize, ()> {
            let op = *request.get(1).ok_or(())?;
            match op {
                hati_core::ha_energy::START_CYCLE => {
                    let (_, id, start, end) = hati_core::ha_energy::decode_cycle_start(request).ok_or(())?;
                    assert_eq!((id, start, end), ("sensor.energy", "2024-01-01T00:00:00Z", "2024-01-02T00:00:00Z"));
                    self.starts += 1;
                    Ok(document_wire::encode_response(response, op, 0, &7u32.to_le_bytes()).unwrap())
                }
                hati_core::ha_energy::CYCLE_STATUS => {
                    let mut body = [0; 13];
                    body[0] = if self.running { 1 } else { 2 };
                    if !self.running { body[5..].copy_from_slice(&12.345f64.to_le_bytes()); }
                    Ok(document_wire::encode_response(response, op, 0, &body).unwrap())
                }
                hati_core::ha_energy::RELEASE_CYCLE => {
                    self.releases += 1;
                    Ok(document_wire::encode_response(response, op, 0, &[]).unwrap())
                }
                _ => self.inbox.dispatch(Some(1), 1, Connection::Ready, request, response).ok_or(()),
            }
        }
    }
    impl DesktopTransport for T {
        fn next_ui_event(&mut self, _: &App<'_>, _: u32) -> Result<Event> {
            self.ticks += 1;
            TICKS.store(self.ticks as u64 * 1_000_000_000, Ordering::SeqCst);
            Ok(if self.ticks == 5 {
                Event { kind: EVENT_BUTTON, value: CLOSE_BUTTON, ..Event::default() }
            } else { Event::default() })
        }
    }
    let _guard = DRAW_TEST.lock().unwrap();
    TICKS.store(0, Ordering::SeqCst);
    *DRAW.lock().unwrap() = DrawState::default();
    let mut api = visual_api();
    api.get_interface = interface;
    let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
    let grid = Grid::from_json(br#"[{"type":14,"entity_id":"sensor.energy","sensor_decimals":2,"sensor_unit":"kWh"}]"#).unwrap();
    let mut inbox = Inbox::default();
    inbox.clear().unwrap();
    let mut transport = T { inbox, starts: 0, releases: 0, ticks: 0, running: false };
    browse(&app, &mut transport, grid, true, |_| false).unwrap();
    assert_eq!((transport.starts, transport.releases), (1, 1));
    let drawn = DRAW.lock().unwrap();
    assert!(drawn.clipped.iter().any(|draw| draw.0 == "12.35"));
    assert!(drawn.clipped.iter().any(|draw| draw.0 == "kWh"));
    drop(drawn);
    TICKS.store(0, Ordering::SeqCst);
    let mut inbox = Inbox::default();
    inbox.clear().unwrap();
    let mut transport = T { inbox, starts: 0, releases: 0, ticks: 0, running: true };
    let grid = Grid::from_json(br#"[{"type":14,"entity_id":"sensor.energy"}]"#).unwrap();
    browse(&app, &mut transport, grid, true, |_| false).unwrap();
    assert_eq!((transport.starts, transport.releases), (1, 1));
}

mod energy_lifecycle {
    use super::*;
    use core::sync::atomic::{AtomicI64, Ordering};
    use std::sync::Mutex;

    static LOCK: Mutex<()> = Mutex::new(());
    static NOW: AtomicI64 = AtomicI64::new(1_704_110_400);
    unsafe extern "C" fn unix() -> i64 { NOW.load(Ordering::SeqCst) }
    unsafe extern "C" fn local(value: i64, out: *mut i64) -> i32 {
        unsafe { out.write(value); }
        0
    }
    static WALL: esp32os_app::raw::WallClockV1 = esp32os_app::raw::WallClockV1 {
        version: 1, struct_size: core::mem::size_of::<esp32os_app::raw::WallClockV1>() as u32,
        unix_seconds: unix, local_seconds: local,
    };
    unsafe extern "C" fn interface(id: u32, version: u32, out: *mut *const c_void) -> i32 {
        if id == esp32os_app::CAP_WALL_CLOCK && version == 1 {
            unsafe { out.write(core::ptr::from_ref(&WALL).cast()); }
            0
        } else { unsafe { visual_interface(id, version, out) } }
    }
    #[derive(Default)]
    struct T { starts: Vec<String>, releases: usize, running: bool, busy: bool, failed: bool }
    impl Transport for T {
        type Error = ();
        fn exchange(&mut self, request: &[u8], response: &mut [u8]) -> core::result::Result<usize, ()> {
            let op = *request.get(1).ok_or(())?;
            let mut body = [0; 13];
            let (code, size) = match op {
                hati_core::ha_energy::START_CYCLE if self.busy => (Error::BUSY.0, 0),
                hati_core::ha_energy::START_CYCLE => {
                    let (_, id, _, _) = hati_core::ha_energy::decode_cycle_start(request).ok_or(())?;
                    self.starts.push(id.into());
                    body[..4].copy_from_slice(&7u32.to_le_bytes());
                    (0, 4)
                }
                hati_core::ha_energy::CYCLE_STATUS => {
                    body[0] = if self.running { 1 } else if self.failed { 3 } else { 2 };
                    if self.failed && !self.running {
                        body[1..5].copy_from_slice(&Error::IO.0.to_le_bytes());
                    } else if !self.running {
                        body[5..].copy_from_slice(&4.5f64.to_le_bytes());
                    }
                    (0, 13)
                }
                hati_core::ha_energy::RELEASE_CYCLE => { self.releases += 1; (0, 0) }
                _ => return Err(()),
            };
            Ok(document_wire::encode_response(response, op, code, &body[..size]).unwrap())
        }
    }
    fn grid() -> Grid {
        Grid::from_json(br#"[
            {"type":14,"entity_id":"sensor.a","col":0,"row":0},
            {"type":14,"energy_entity":"sensor.b","col":1,"row":0},
            {"type":14,"entity_id":"sensor.a","col":2,"row":0}
        ]"#).unwrap()
    }

    #[test]
    fn sequential_deduplicated_cycles_refresh_and_rollover_cancel() {
        let _guard = LOCK.lock().unwrap();
        NOW.store(1_704_110_400, Ordering::SeqCst);
        let mut api = visual_api();
        api.get_interface = interface;
        let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
        let wall = app.wall_clock().unwrap();
        let grid = grid();
        let mut energy = energy::Energy::new(&grid, 800, 600);
        let mut transport = T::default();
        for second in 0..=4 {
            energy.tick(&mut transport, 1, second * 1_000_000_000, Some(&wall)).unwrap();
        }
        assert_eq!(transport.starts, ["sensor.a", "sensor.b"]);
        assert_eq!(transport.releases, 2);
        let a = serde_json::json!({"entity_id":"sensor.a"});
        assert_eq!(energy.get(&a), Some(energy::Display::Value(4.5)));
        assert!(energy.tick(&mut transport, 1, 305_000_000_000, Some(&wall)).unwrap());
        assert_eq!(energy.get(&a), Some(energy::Display::Loading));
        assert_eq!(transport.starts.len(), 3);
        NOW.store(1_704_196_800, Ordering::SeqCst);
        assert!(energy.tick(&mut transport, 1, 306_000_000_000, Some(&wall)).unwrap());
        assert_eq!(transport.releases, 3);
        assert_eq!(transport.starts.len(), 4);
        energy.cancel(&mut transport).unwrap();
        assert_eq!(transport.releases, 4);
    }

    #[test]
    fn busy_timeout_failed_cycle_and_epoch_reset_are_explicit() {
        let _guard = LOCK.lock().unwrap();
        NOW.store(1_704_110_400, Ordering::SeqCst);
        let mut api = visual_api();
        api.get_interface = interface;
        let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
        let wall = app.wall_clock().unwrap();
        let mut energy = energy::Energy::new(&grid(), 800, 600);
        let mut transport = T { busy: true, ..T::default() };
        energy.tick(&mut transport, 1, 0, Some(&wall)).unwrap();
        assert!(matches!(energy.tick(&mut transport, 1, 30_000_000_000, Some(&wall)), Err(energy::TickError::Busy)));
        transport.busy = false;
        transport.running = true;
        energy.tick(&mut transport, 2, 31_000_000_000, Some(&wall)).unwrap();
        assert!(matches!(energy.tick(&mut transport, 2, 61_000_000_000, Some(&wall)), Err(energy::TickError::Timeout)));
        energy.cancel(&mut transport).unwrap();
        assert_eq!(transport.releases, 1);
        transport.running = false;
        transport.failed = true;
        energy.tick(&mut transport, 3, 62_000_000_000, Some(&wall)).unwrap();
        assert!(matches!(energy.tick(&mut transport, 3, 63_000_000_000, Some(&wall)), Err(energy::TickError::Client(_))));
        assert_eq!(transport.releases, 2);
        transport.failed = false;
        energy.tick(&mut transport, 4, 64_000_000_000, Some(&wall)).unwrap();
        energy.epoch(5);
        energy.cancel(&mut transport).unwrap();
        assert_eq!(transport.releases, 2);
    }
}

struct LiveTransport {
    inbox: Inbox,
    following: VecDeque<Vec<u8>>,
}
impl DesktopTransport for LiveTransport {}

impl LiveTransport {
    fn new() -> Self {
        let mut inbox = Inbox::default();
        inbox.clear().unwrap();
        inbox.push(br#"{"id":2,"type":"result","success":true}"#.to_vec()).unwrap();
        Self {
            inbox,
            following: VecDeque::from([br#"{"id":2,"type":"event","event":{"a":{"sensor.room":{"s":"23","a":{},"lc":1700000000.5,"c":"context-id"}}}}"#.to_vec()]),
        }
    }
}

impl Transport for LiveTransport {
    type Error = ();

    fn exchange(&mut self, request: &[u8], response: &mut [u8]) -> core::result::Result<usize, ()> {
        if request.get(1) == Some(&ha_subscriptions::SUBSCRIBE_FRESH) {
            assert!(matches!(
                ha_subscriptions::decode(request),
                Some(ha_subscriptions::Request::SubscribeFresh { epoch: 1, entity: "sensor.room" })
            ));
            return Ok(document_wire::encode_response(response, ha_subscriptions::SUBSCRIBE_FRESH, 0, &2u64.to_le_bytes()).unwrap());
        }
        let op = *request.get(1).ok_or(())?;
        let size = self.inbox.dispatch(Some(1), 1, Connection::Ready, request, response).ok_or(())?;
        if op == hati_core::ha_events::ACK && self.inbox.is_empty() {
            if let Some(message) = self.following.pop_front() {
                self.inbox.push(message).map_err(|_| ())?;
            }
        }
        Ok(size)
    }
}

#[test]
fn live_preview_subscribes_and_renders_entity_state() {
    let _guard = DRAW_TEST.lock().unwrap();
    *DRAW.lock().unwrap() = DrawState {
        script: vec![
            Event::default(),
            Event::default(),
            Event::default(),
            Event { kind: EVENT_BUTTON, value: CLOSE_BUTTON, ..Event::default() },
        ],
        ..DrawState::default()
    };
    let api = live_api();
    let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
    let grid = Grid::from_json(br#"[{"type":1,"title":"Room","sensor_entity":"sensor.room"}]"#).unwrap();
    let mut transport = LiveTransport::new();
    browse(&app, &mut transport, grid, true, |_| false).unwrap();
    let state = DRAW.lock().unwrap();
    assert!(state.texts.iter().any(|text| text == "23"));
}

#[test]
fn event_driven_live_stops_idle_status_polling_and_processes_a_wake() {
    struct WakeTransport {
        live: LiveTransport,
        step: usize,
        statuses: usize,
        idle_statuses: Vec<usize>,
        notified: bool,
    }
    impl DesktopTransport for WakeTransport {
        fn event_driven_live(&self) -> bool { true }
        fn take_live_notification(&mut self) -> bool { core::mem::take(&mut self.notified) }
        fn next_ui_event(&mut self, _: &App<'_>, _: u32) -> Result<Event> {
            let step = self.step;
            self.step += 1;
            if (3..=5).contains(&step) { self.idle_statuses.push(self.statuses); }
            if step == 5 {
                self.live.inbox.push(br#"{"id":2,"type":"event","event":{"c":{"sensor.room":{"+":{"s":"24"}}}}}"#.to_vec()).unwrap();
                self.notified = true;
                Ok(Event { kind: EVENT_IPC_READY, ..Event::default() })
            } else if step == 7 {
                Ok(Event { kind: EVENT_BUTTON, value: CLOSE_BUTTON, ..Event::default() })
            } else {
                Ok(Event::default())
            }
        }
    }
    impl Transport for WakeTransport {
        type Error = ();
        fn exchange(&mut self, request: &[u8], response: &mut [u8]) -> core::result::Result<usize, ()> {
            if request.get(1) == Some(&ha_events::STATUS) { self.statuses += 1; }
            self.live.exchange(request, response)
        }
    }
    let _guard = DRAW_TEST.lock().unwrap();
    *DRAW.lock().unwrap() = DrawState::default();
    let api = live_api();
    let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
    let grid = Grid::from_json(br#"[{"type":1,"title":"Room","sensor_entity":"sensor.room"}]"#).unwrap();
    let mut transport = WakeTransport { live: LiveTransport::new(), step: 0, statuses: 0, idle_statuses: Vec::new(), notified: false };
    browse(&app, &mut transport, grid, true, |_| false).unwrap();
    assert_eq!(transport.idle_statuses.len(), 3);
    assert!(transport.idle_statuses.windows(2).all(|pair| pair[0] == pair[1]));
    assert!(transport.statuses > transport.idle_statuses[2]);
    assert!(DRAW.lock().unwrap().texts.iter().any(|text| text == "24"));
}

#[test]
fn event_driven_live_retries_busy_subscriptions_on_timer() {
    struct BusyTransport {
        live: LiveTransport,
        attempts: usize,
        step: usize,
    }
    impl DesktopTransport for BusyTransport {
        fn event_driven_live(&self) -> bool { true }
        fn next_ui_event(&mut self, _: &App<'_>, timeout: u32) -> Result<Event> {
            let step = self.step;
            self.step += 1;
            if step == 1 { assert_eq!(timeout, 250); }
            if step == 5 {
                Ok(Event { kind: EVENT_BUTTON, value: CLOSE_BUTTON, ..Event::default() })
            } else {
                Ok(Event::default())
            }
        }
    }
    impl Transport for BusyTransport {
        type Error = ();
        fn exchange(&mut self, request: &[u8], response: &mut [u8]) -> core::result::Result<usize, ()> {
            if request.get(1) == Some(&ha_subscriptions::SUBSCRIBE_FRESH) {
                self.attempts += 1;
                if self.attempts == 1 {
                    return Ok(document_wire::encode_response(response, ha_subscriptions::SUBSCRIBE_FRESH, Error::BUSY.0, &[]).unwrap());
                }
                self.live.inbox.push(br#"{"id":2,"type":"result","success":true}"#.to_vec()).unwrap();
            }
            self.live.exchange(request, response)
        }
    }
    let _guard = DRAW_TEST.lock().unwrap();
    *DRAW.lock().unwrap() = DrawState::default();
    let api = live_api();
    let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
    let grid = Grid::from_json(br#"[{"type":1,"title":"Room","sensor_entity":"sensor.room"}]"#).unwrap();
    let mut live = LiveTransport::new();
    live.inbox = Inbox::default();
    live.inbox.clear().unwrap();
    let mut transport = BusyTransport { live, attempts: 0, step: 0 };
    browse(&app, &mut transport, grid, true, |_| false).unwrap();
    assert_eq!(transport.attempts, 2);
    assert!(DRAW.lock().unwrap().texts.iter().any(|text| text == "23"));
}

#[test]
fn settings_tile_controls_device_and_back_preserves_live_updates() {
    let _guard = DRAW_TEST.lock().unwrap();
    *DEVICE_STATE.lock().unwrap() = DeviceState { brightness: 8, timeout: 60, ..DeviceState::default() };
    *DRAW.lock().unwrap() = DrawState {
        script: vec![
            Event { kind: EVENT_BUTTON, value: TILE_BUTTON_BASE, ..Event::default() },
            Event { kind: EVENT_BUTTON, value: settings_button_base(1).unwrap() + settings::BRIGHTNESS_DOWN - settings::BACK, ..Event::default() },
            Event { kind: EVENT_BUTTON, value: settings_button_base(1).unwrap() + settings::TIMEOUT_UP - settings::BACK, ..Event::default() },
            Event { kind: EVENT_BUTTON, value: settings_button_base(1).unwrap(), ..Event::default() },
            Event::default(),
            Event { kind: EVENT_BUTTON, value: CLOSE_BUTTON, ..Event::default() },
        ],
        ..DrawState::default()
    };
    let api = live_api();
    let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
    let grid = Grid::from_json(br#"[{"type":7,"title":"Settings"},{"type":1,"title":"Room","sensor_entity":"sensor.room"}]"#).unwrap();
    let mut transport = LiveTransport::new();
    browse(&app, &mut transport, grid, true, |_| false).unwrap();
    let state = DRAW.lock().unwrap();
    assert!(state.buttons.contains(&TILE_BUTTON_BASE));
    assert!(state.texts.iter().any(|text| text == "Brightness: 80%"));
    assert!(state.texts.iter().any(|text| text == "Screen timeout: 120 s"));
    assert!(state.texts.iter().any(|text| text == "Internal RAM: 75% used (768 / 1024 KiB)"));
    assert!(state.texts.iter().any(|text| text == "IP: 192.0.2.1"));
    assert!(state.texts.iter().any(|text| text == "23"));
    assert_eq!(DEVICE_STATE.lock().unwrap().writes, [(4, 7), (5, 120)]);
}

#[test]
fn settings_reboot_requires_confirmation_and_write_errors_are_visible() {
    let _guard = DRAW_TEST.lock().unwrap();
    let api = live_api();
    let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
    let device = app.device().unwrap();
    *DEVICE_STATE.lock().unwrap() = DeviceState { brightness: 8, timeout: 60, ..DeviceState::default() };
    *DRAW.lock().unwrap() = DrawState::default();
    let mut popup = settings::Popup::new(&app, Some(&device)).unwrap();
    popup.action(&app, Some(&device), settings::REBOOT).unwrap();
    assert!(DEVICE_STATE.lock().unwrap().writes.is_empty());
    popup.draw(&app, "connected", settings_button_base(0).unwrap()).unwrap();
    assert!(DRAW.lock().unwrap().texts.iter().any(|text| text == "Confirm reboot"));
    popup.action(&app, Some(&device), settings::BRIGHTNESS_UP).unwrap();
    popup.action(&app, Some(&device), settings::REBOOT).unwrap();
    assert_eq!(DEVICE_STATE.lock().unwrap().writes, [(4, 9)]);
    popup.action(&app, Some(&device), settings::REBOOT).unwrap();
    assert_eq!(DEVICE_STATE.lock().unwrap().writes, [(4, 9), (13, 1)]);
    DEVICE_STATE.lock().unwrap().fail_write = true;
    popup.action(&app, Some(&device), settings::TIMEOUT_UP).unwrap();
    popup.draw(&app, "connected", settings_button_base(0).unwrap()).unwrap();
    let state = DRAW.lock().unwrap();
    assert!(state.texts.iter().any(|text| text == "Setting failed (-9); see log"));
    assert!(state.logs.iter().any(|message| message.contains("action 7 failed (-9)")));
}

#[test]
fn older_device_interface_shows_unsupported_information_and_reboot_failure() {
    let _guard = DRAW_TEST.lock().unwrap();
    let api = live_api();
    let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
    let device = app.device().unwrap();
    *DEVICE_STATE.lock().unwrap() = DeviceState { brightness: 8, timeout: 60, old_firmware: true, ..DeviceState::default() };
    *DRAW.lock().unwrap() = DrawState::default();
    let mut popup = settings::Popup::new(&app, Some(&device)).unwrap();
    popup.refresh(&app, Some(&device)).unwrap();
    popup.action(&app, Some(&device), settings::REBOOT).unwrap();
    popup.action(&app, Some(&device), settings::REBOOT).unwrap();
    popup.draw(&app, "offline", settings_button_base(0).unwrap()).unwrap();
    let state = DRAW.lock().unwrap();
    assert!(state.texts.iter().any(|text| text == "Internal RAM: unavailable"));
    assert!(state.texts.iter().any(|text| text == "Setting failed (-33); see log"));
    assert_eq!(state.logs.iter().filter(|text| text.contains("InternalFreeKib read failed")).count(), 1);
}

#[test]
fn settings_ignores_buttons_from_an_earlier_popup() {
    let _guard = DRAW_TEST.lock().unwrap();
    *DEVICE_STATE.lock().unwrap() = DeviceState { brightness: 8, timeout: 60, ..DeviceState::default() };
    *DRAW.lock().unwrap() = DrawState {
        script: vec![
            Event { kind: EVENT_BUTTON, value: TILE_BUTTON_BASE, ..Event::default() },
            Event { kind: EVENT_BUTTON, value: settings_button_base(1).unwrap(), ..Event::default() },
            Event { kind: EVENT_BUTTON, value: button_base(2).unwrap(), ..Event::default() },
            Event { kind: EVENT_BUTTON, value: settings_button_base(1).unwrap() + settings::REBOOT - settings::BACK, ..Event::default() },
            Event { kind: EVENT_BUTTON, value: settings_button_base(1).unwrap() + settings::REBOOT - settings::BACK, ..Event::default() },
            Event { kind: EVENT_BUTTON, value: CLOSE_BUTTON, ..Event::default() },
        ],
        ..DrawState::default()
    };
    let api = live_api();
    let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
    let grid = Grid::from_json(br#"[{"type":7}]"#).unwrap();
    let mut transport = FolderTransport(Service::new(FolderMemory { protected: false, nested: false }));
    browse(&app, &mut transport, grid, false, |_| false).unwrap();
    assert!(DEVICE_STATE.lock().unwrap().writes.is_empty());
}

#[test]
fn settings_tile_battery_is_colored_and_unknown_is_explicit() {
    let _guard = DRAW_TEST.lock().unwrap();
    let api = api();
    let app = unsafe { App::from_raw(&api) }.unwrap();
    let tile = serde_json::json!({"type":7});
    let rect = TileRect { x: 10, y: 20, width: 140, height: 120 };
    for (battery, color, label) in [
        (Some(81), 0x50D888, "81%"), (Some(30), 0xFFFFFF, "30%"),
        (Some(10), 0xF5C85B, "10%"), (Some(9), 0xE87070, "9%"),
        (Some(255), 0xFFFFFF, "--%"),
    ] {
        *DRAW.lock().unwrap() = DrawState::default();
        visual::settings_battery(&app, &visual::fallback(), rect, &tile, battery).unwrap();
        let state = DRAW.lock().unwrap();
        assert!(state.rectangles.iter().any(|rect| rect.4 == color));
        assert!(state.texts.iter().any(|text| text == label));
    }
}

#[test]
fn redraws_the_full_screen_grid_without_a_close_button() {
    let _guard = DRAW_TEST.lock().unwrap();
    *DRAW.lock().unwrap() = DrawState::default();
    let api = api();
    let app = unsafe { App::from_raw(&api) }.unwrap();
    let grid = Grid::from_json(br#"[{"type":10,"title":"Home","col":0,"row":0}]"#).unwrap();
    wait_for_close(&app, Some(&grid), "Read-only").unwrap();
    let state = DRAW.lock().unwrap();
    assert_eq!(state.frames, 2);
    assert!(state.buttons.is_empty());
    assert_eq!(state.texts.iter().filter(|text| *text == "Home").count(), 2);
    assert_eq!(state.rectangles.iter().filter(|rect| rect.0 == 8 && rect.1 == 8).count(), 2);
    assert!(!state.texts.iter().any(|text| text == "HATi Desktop - experimental live preview"));
}

#[test]
fn missing_ipc_is_visible_and_can_be_closed() {
    let _guard = DRAW_TEST.lock().unwrap();
    *DRAW.lock().unwrap() = DrawState::default();
    let api = api();
    let app = unsafe { App::from_raw(&api) }.unwrap();
    assert_eq!(run(&app, ""), Ok(()));
    let state = DRAW.lock().unwrap();
    assert!(state.texts.iter().any(|text| text == "IPC unavailable"));
    assert!(state.buttons.is_empty());
}

#[test]
fn status_overlay_expires_and_reappears_only_for_changes() {
    let mut overlay = StatusOverlay::new("Connecting", Some(1_000));
    assert!(!overlay.advance(Some(10_000_000_999), 0));
    assert_eq!(overlay.text(), "Connecting");
    assert!(!overlay.set("Connecting", Some(10_000_000_999)));
    assert!(overlay.advance(Some(10_000_001_000), 0));
    assert_eq!(overlay.text(), "");
    assert!(!overlay.set("Connecting", Some(11_000_000_000)));
    assert!(overlay.set("Connected", Some(11_000_000_000)));
    assert!(!overlay.advance(Some(20_999_999_999), 0));
    assert!(overlay.advance(Some(21_000_000_000), 0));
    let mut fallback = StatusOverlay::new("Unavailable", None);
    assert!(!fallback.advance(None, 9_999));
    assert!(fallback.advance(None, 1));
}

#[test]
fn desktop_redraws_without_status_at_ten_seconds() {
    use core::sync::atomic::{AtomicU64, Ordering};
    static TIME: AtomicU64 = AtomicU64::new(0);
    unsafe extern "C" fn now() -> u64 { TIME.load(Ordering::SeqCst) }
    static CLOCK: esp32os_app::raw::ClockV1 = esp32os_app::raw::ClockV1 {
        version: 1, struct_size: core::mem::size_of::<esp32os_app::raw::ClockV1>() as u32,
        monotonic_ns: now,
    };
    unsafe extern "C" fn interface(id: u32, version: u32, out: *mut *const c_void) -> i32 {
        if id == esp32os_app::CAP_CLOCK && version == 1 {
            unsafe { out.write(core::ptr::from_ref(&CLOCK).cast()); }
            0
        } else {
            unsafe { live_interface(id, version, out) }
        }
    }
    struct T(u8);
    impl Transport for T {
        type Error = ();
        fn exchange(&mut self, _: &[u8], _: &mut [u8]) -> core::result::Result<usize, ()> { Err(()) }
    }
    impl DesktopTransport for T {
        fn next_ui_event(&mut self, _: &App<'_>, _: u32) -> Result<Event> {
            self.0 += 1;
            match self.0 {
                1 => TIME.store(9_999_999_999, Ordering::SeqCst),
                2 => TIME.store(10_000_000_000, Ordering::SeqCst),
                _ => return Ok(Event { kind: EVENT_BUTTON, value: BUTTON_CLOSE, ..Event::default() }),
            }
            Ok(Event { kind: esp32os_app::EVENT_POINTER, ..Event::default() })
        }
    }
    let _guard = DRAW_TEST.lock().unwrap();
    TIME.store(0, Ordering::SeqCst);
    *DRAW.lock().unwrap() = DrawState::default();
    let mut api = live_api();
    api.get_interface = interface;
    let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
    let grid = Grid::from_json(br#"[{"type":10,"title":"Home","col":0,"row":0}]"#).unwrap();
    browse(&app, &mut T(0), grid, false, |_| false).unwrap();
    let state = DRAW.lock().unwrap();
    assert_eq!(state.frames, 2);
    assert_eq!(state.texts.iter().filter(|text| *text == "Live integration unavailable; navigation only").count(), 1);
    assert!(state.text_positions.iter().any(|(x, y, text)| *x == 8 && *y == 776
        && text == "Live integration unavailable; navigation only"));
    assert_eq!(state.texts.iter().filter(|text| *text == "Home").count(), 2);
    assert!(state.buttons.is_empty());
}

struct FolderMemory {
    protected: bool,
    nested: bool,
}

impl Storage for FolderMemory {
    type Error = ();

    fn read_bounded(&self, name: &str, _: usize) -> core::result::Result<Option<Vec<u8>>, ()> {
        let data: &[u8] = match name {
            "t_folders.json" if self.protected => br#"[{"id":1,"pin_enabled":true}]"#,
            "t_folders.json" => br#"[{"id":1},{"id":2}]"#,
            "t_f1.json" if self.nested => br#"[{"type":4,"title":"Child","navigate_target":2}]"#,
            "t_f1.json" => br#"[{"type":10,"title":"Child"}]"#,
            "t_f2.json" => br#"[{"type":10,"title":"Grandchild"}]"#,
            _ => return Ok(None),
        };
        Ok(Some(data.to_vec()))
    }
    fn replace(&self, _: &str, _: &[u8]) -> core::result::Result<(), ()> { panic!("preview must not write") }
}

struct FolderTransport(Service<FolderMemory>);
impl DesktopTransport for FolderTransport {}

impl Transport for FolderTransport {
    type Error = ();

    fn exchange(&mut self, request: &[u8], response: &mut [u8]) -> core::result::Result<usize, ()> {
        document_dispatch::dispatch(&mut self.0, 1, 0, request, response).map_err(|_| ())
    }
}

#[test]
fn event_driven_live_reconciles_after_folder_navigation() {
    struct LiveFolders {
        folders: FolderTransport,
        inbox: Inbox,
        statuses: usize,
    }
    impl DesktopTransport for LiveFolders {
        fn event_driven_live(&self) -> bool { true }
    }
    impl Transport for LiveFolders {
        type Error = ();
        fn exchange(&mut self, request: &[u8], response: &mut [u8]) -> core::result::Result<usize, ()> {
            if matches!(request.get(1), Some(&ha_events::STATUS | &ha_events::READ | &ha_events::ACK)) {
                if request[1] == ha_events::STATUS { self.statuses += 1; }
                self.inbox.dispatch(Some(1), 1, Connection::Ready, request, response).ok_or(())
            } else {
                self.folders.exchange(request, response)
            }
        }
    }
    let _guard = DRAW_TEST.lock().unwrap();
    *DRAW.lock().unwrap() = DrawState {
        script: vec![
            Event::default(),
            Event { kind: EVENT_BUTTON, value: TILE_BUTTON_BASE, ..Event::default() },
            Event { kind: EVENT_BUTTON, value: CLOSE_BUTTON, ..Event::default() },
        ],
        ..DrawState::default()
    };
    let api = live_api();
    let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
    let grid = Grid::from_json(br#"[{"type":4,"title":"Open","navigate_target":1}]"#).unwrap();
    let mut inbox = Inbox::default();
    inbox.clear().unwrap();
    let mut transport = LiveFolders {
        folders: FolderTransport(Service::new(FolderMemory { protected: false, nested: false })),
        inbox,
        statuses: 0,
    };
    browse(&app, &mut transport, grid, true, |_| false).unwrap();
    assert_eq!(transport.statuses, 4);
    assert!(DRAW.lock().unwrap().texts.iter().any(|text| text == "Child"));
}

#[test]
fn navigation_loads_unprotected_folders_and_rejects_protected_ones() {
    let _guard = DRAW_TEST.lock().unwrap();
    let api = api();
    let app = unsafe { App::from_raw(&api) }.unwrap();
    for protected in [false, true] {
        *DRAW.lock().unwrap() = DrawState {
            script: vec![
                Event { kind: EVENT_BUTTON, value: TILE_BUTTON_BASE, ..Event::default() },
                Event { kind: EVENT_BUTTON, value: CLOSE_BUTTON, ..Event::default() },
            ],
            ..DrawState::default()
        };
        let grid = Grid::from_json(br#"[{"type":4,"title":"Open","navigate_target":1}]"#).unwrap();
        let mut transport = FolderTransport(Service::new(FolderMemory { protected, nested: false }));
        browse(&app, &mut transport, grid, false, |_| false).unwrap();
        let state = DRAW.lock().unwrap();
        assert_eq!(state.texts.iter().any(|text| text == "Child"), !protected);
        assert_eq!(state.texts.iter().any(|text| text == "Protected or unknown folder; navigation unavailable"), protected);
    }
}

#[test]
fn navigation_starts_loading_without_redrawing_the_previous_grid() {
    struct TimedFolders {
        folders: FolderTransport,
        frames_at_tap: Option<usize>,
        frames_at_request: Option<usize>,
    }
    impl DesktopTransport for TimedFolders {
        fn next_ui_event(&mut self, _: &App<'_>, _: u32) -> Result<Event> {
            if self.frames_at_tap.is_none() {
                self.frames_at_tap = Some(DRAW.lock().unwrap().frames);
                Ok(Event { kind: EVENT_BUTTON, value: TILE_BUTTON_BASE, ..Event::default() })
            } else {
                Ok(Event { kind: EVENT_BUTTON, value: CLOSE_BUTTON, ..Event::default() })
            }
        }
    }
    impl Transport for TimedFolders {
        type Error = ();
        fn exchange(&mut self, request: &[u8], response: &mut [u8]) -> core::result::Result<usize, ()> {
            self.frames_at_request.get_or_insert_with(|| DRAW.lock().unwrap().frames);
            self.folders.exchange(request, response)
        }
    }
    let _guard = DRAW_TEST.lock().unwrap();
    *DRAW.lock().unwrap() = DrawState::default();
    let api = api();
    let app = unsafe { App::from_raw(&api) }.unwrap();
    let grid = Grid::from_json(br#"[{"type":4,"title":"Home","navigate_target":1},{"type":12,"col":0,"span_w":7,"span_h":4,"row":1}]"#).unwrap();
    let mut transport = TimedFolders {
        folders: FolderTransport(Service::new(FolderMemory { protected: false, nested: false })),
        frames_at_tap: None, frames_at_request: None,
    };
    browse(&app, &mut transport, grid, false, |_| false).unwrap();
    assert_eq!(transport.frames_at_tap, transport.frames_at_request,
        "navigation must not redraw the old grid before requesting the folder");
    assert!(DRAW.lock().unwrap().texts.iter().any(|text| text == "Child"));
}

#[test]
fn navigation_ignores_button_events_from_the_previous_grid() {
    let _guard = DRAW_TEST.lock().unwrap();
    *DRAW.lock().unwrap() = DrawState {
        script: vec![
            Event { kind: EVENT_BUTTON, value: TILE_BUTTON_BASE, ..Event::default() },
            Event { kind: EVENT_BUTTON, value: TILE_BUTTON_BASE, ..Event::default() },
            Event { kind: EVENT_BUTTON, value: CLOSE_BUTTON, ..Event::default() },
        ],
        ..DrawState::default()
    };
    let api = api();
    let app = unsafe { App::from_raw(&api) }.unwrap();
    let grid = Grid::from_json(br#"[{"type":4,"title":"Open","navigate_target":1}]"#).unwrap();
    let mut transport = FolderTransport(Service::new(FolderMemory { protected: false, nested: true }));
    browse(&app, &mut transport, grid, false, |_| false).unwrap();
    let state = DRAW.lock().unwrap();
    assert!(state.texts.iter().any(|text| text == "Child"));
    assert!(!state.texts.iter().any(|text| text == "Grandchild"));
    assert!(state.buttons.contains(&button_base(1).unwrap()));
}

mod gallery_lifecycle {
    use super::*;
    use esp32os_app::raw::{ClockV2, IpcV1, IpcV2, ProcessV1};
    use hati_core::gallery_frame::{self, Frame, Request};

    #[derive(Default)]
    struct State {
        incoming: VecDeque<(IpcMessage, Vec<u8>)>,
        outgoing: Vec<Vec<u8>>,
        launches: Vec<(String, String)>,
        watched: Vec<u32>,
        busy_once: bool,
        fullscreen_exited: bool,
        status_error: bool,
        fail_fullscreen_launch: bool,
        destinations: Vec<u32>,
        layers: Vec<u32>,
    }

    static STATE: Mutex<Option<State>> = Mutex::new(None);
    unsafe extern "C" fn launch(path: *const u8, path_len: u32, args: *const u8, args_len: u32) -> i32 {
        let path = unsafe { core::slice::from_raw_parts(path, path_len as usize) };
        let args = unsafe { core::slice::from_raw_parts(args, args_len as usize) };
        let args = core::str::from_utf8(args).unwrap();
        let mut state = STATE.lock().unwrap();
        let state = state.as_mut().unwrap();
        state.launches.push((core::str::from_utf8(path).unwrap().into(), args.into()));
        if args == "--fullscreen-worker" && state.fail_fullscreen_launch { return Error::IO.0; }
        if args == "--fullscreen-worker" { 43 } else { 42 }
    }
    unsafe extern "C" fn status(pid: u32) -> i32 {
        let state = STATE.lock().unwrap();
        let state = state.as_ref().unwrap();
        if pid == 43 && state.status_error { Error::IO.0 }
        else { i32::from(pid == 43 && state.fullscreen_exited) }
    }
    unsafe extern "C" fn layer(foreground: u32) -> i32 {
        STATE.lock().unwrap().as_mut().unwrap().layers.push(foreground);
        0
    }
    static PROCESS: ProcessV1 = ProcessV1 {
        version: 1, struct_size: core::mem::size_of::<ProcessV1>() as u32, launch, status, window_layer: layer,
    };
    unsafe extern "C" fn sleep(_: u32) -> i32 { 0 }
    static CLOCK_V2: ClockV2 = ClockV2 {
        version: 2, struct_size: core::mem::size_of::<ClockV2>() as u32, monotonic_ns: live_monotonic_ns, sleep_ms: sleep,
    };
    unsafe extern "C" fn publish(_: *const u8, _: u32, _: u32) -> i32 { 0 }
    unsafe extern "C" fn unpublish() -> i32 { 0 }
    unsafe extern "C" fn discover(_: *const u8, _: u32, _: u32, _: *mut u32) -> i32 { Error::UNSUPPORTED.0 }
    unsafe extern "C" fn request(_: u32, _: u32, _: u32, _: *const u8, _: u32) -> i32 { Error::UNSUPPORTED.0 }
    unsafe extern "C" fn reply(_: u32, _: u32, _: *const u8, _: u32) -> i32 { Error::UNSUPPORTED.0 }
    unsafe extern "C" fn send(peer: u32, data: *const u8, length: u32) -> i32 {
        let mut state = STATE.lock().unwrap();
        let state = state.as_mut().unwrap();
        if core::mem::take(&mut state.busy_once) { return Error::BUSY.0; }
        state.destinations.push(peer);
        state.outgoing.push(unsafe { core::slice::from_raw_parts(data, length as usize) }.to_vec());
        0
    }
    unsafe extern "C" fn receive(out: *mut IpcMessage, data: *mut u8, _: u32) -> i32 {
        let mut state = STATE.lock().unwrap();
        let Some((message, bytes)) = state.as_mut().unwrap().incoming.pop_front() else { return Error::EMPTY.0 };
        unsafe {
            out.write(message);
            core::ptr::copy_nonoverlapping(bytes.as_ptr(), data, bytes.len());
        }
        0
    }
    unsafe extern "C" fn cancel(_: u32) -> i32 { 0 }
    unsafe extern "C" fn watch(peer: u32) -> i32 {
        STATE.lock().unwrap().as_mut().unwrap().watched.push(peer);
        0
    }
    static IPC_V1: IpcV1 = IpcV1 {
        version: 1, struct_size: core::mem::size_of::<IpcV1>() as u32,
        publish, unpublish, discover, request, reply, event: send, receive, cancel,
    };
    static IPC_V2: IpcV2 = IpcV2 {
        base: IpcV1 {
            version: 2, struct_size: core::mem::size_of::<IpcV2>() as u32,
            publish, unpublish, discover, request, reply, event: send, receive, cancel,
        },
        watch, unwatch: watch,
    };
    unsafe extern "C" fn interface(id: u32, version: u32, out: *mut *const c_void) -> i32 {
        let value = match (id, version) {
            (esp32os_app::CAP_IPC, 1) => core::ptr::from_ref(&IPC_V1).cast(),
            (esp32os_app::CAP_IPC, 2) => core::ptr::from_ref(&IPC_V2).cast(),
            (esp32os_app::CAP_CLOCK, 2) => core::ptr::from_ref(&CLOCK_V2).cast(),
            (esp32os_app::CAP_PROCESS, 1) => core::ptr::from_ref(&PROCESS).cast(),
            _ => return Error::UNSUPPORTED.0,
        };
        unsafe { out.write(value); }
        0
    }

    fn incoming_from(peer: u32, data: Vec<u8>) {
        STATE.lock().unwrap().as_mut().unwrap().incoming.push_back((
            IpcMessage { kind: esp32os_app::IPC_EVENT, peer, length: data.len() as u32, ..IpcMessage::default() }, data,
        ));
    }

    fn incoming(data: Vec<u8>) { incoming_from(42, data); }

    #[test]
    fn launches_watches_configures_and_stops_the_worker() {
        let _guard = DRAW_TEST.lock().unwrap();
        *DRAW.lock().unwrap() = DrawState::default();
        *STATE.lock().unwrap() = Some(State { busy_once: true, ..State::default() });
        let mut api = live_api();
        api.get_interface = interface;
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
        let mut transport = DocumentTransport::new(&app, 9, 1, 5_000, PendingEvents {
            close: false, ui: VecDeque::new(), service_peer: 9, live_changed: false, wake_enabled: false,
            previews: gallery_preview::Previews::new(256 * 1024), preview_changed: false,
            worker: None, gallery_notice: None, worker_exited: None, selection: None, fullscreen: None,
        }).unwrap();
        let grid = Grid::from_json(br#"[{"type":22,"gallery_path":"photos","col":0,"row":0}]"#).unwrap();
        transport.configure_previews(&app, &grid, 1280, 728).unwrap();
        assert_eq!(STATE.lock().unwrap().as_ref().unwrap().launches,
            [("/sys/apps/hati-gallery.eapp".into(), "--preview-worker".into())]);
        incoming_from(99, vec![0xff]);
        transport.poll_previews(&app).unwrap();
        assert!(!transport.events().worker.as_ref().unwrap().ready);
        let mut bytes = vec![0; esp32os_app::IPC_MAX_PAYLOAD];
        let len = gallery_worker::encode(GalleryMessage::Ready, &mut bytes).unwrap();
        bytes.truncate(len);
        incoming(bytes);
        assert!(!transport.poll_previews(&app).unwrap());
        assert!(STATE.lock().unwrap().as_ref().unwrap().outgoing.is_empty());
        assert!(!transport.poll_previews(&app).unwrap());
        let sent = STATE.lock().unwrap().as_ref().unwrap().outgoing[0].clone();
        let GalleryMessage::StartSd { generation, folder, .. } = gallery_worker::decode(&sent).unwrap() else { panic!("missing start") };
        assert_eq!(folder, "photos");
        assert_eq!(STATE.lock().unwrap().as_ref().unwrap().watched, [42]);
        let frame = Frame { generation, sequence: 1, width: 2, height: 1 };
        for request in [Request::Begin(frame), Request::Write { frame, offset: 0, data: &[1, 2, 3, 4] }, Request::Publish(frame)] {
            let mut bytes = vec![0; esp32os_app::IPC_MAX_PAYLOAD];
            let len = gallery_frame::encode(&request, &mut bytes).unwrap();
            bytes.truncate(len);
            incoming(bytes);
        }
        assert!(transport.poll_previews(&app).unwrap());
        assert_eq!(transport.previews().unwrap().image(0).unwrap().pixels, [1, 2, 3, 4]);
        transport.open_preview(0).unwrap();
        transport.poll_previews(&app).unwrap();
        let sent = STATE.lock().unwrap().as_ref().unwrap().outgoing.last().unwrap().clone();
        assert_eq!(gallery_worker::decode(&sent), Some(GalleryMessage::Open { generation }));
        let mut bytes = vec![0; esp32os_app::IPC_MAX_PAYLOAD];
        let len = gallery_worker::encode(GalleryMessage::Failure { generation, error: Error::IO.0 }, &mut bytes).unwrap();
        bytes.truncate(len);
        incoming(bytes);
        transport.poll_previews(&app).unwrap();
        assert!(transport.events().worker.as_ref().unwrap().opening(generation));
        let mut bytes = vec![0; esp32os_app::IPC_MAX_PAYLOAD];
        let len = gallery_worker::encode(GalleryMessage::Selection { generation, index: 0 }, &mut bytes).unwrap();
        bytes.truncate(len);
        incoming(bytes);
        transport.poll_previews(&app).unwrap();
        assert!(transport.fullscreen_active());
        let mut bytes = vec![0; esp32os_app::IPC_MAX_PAYLOAD];
        let len = gallery_worker::encode(GalleryMessage::Ready, &mut bytes).unwrap();
        bytes.truncate(len);
        incoming_from(43, bytes);
        transport.poll_previews(&app).unwrap();
        STATE.lock().unwrap().as_mut().unwrap().busy_once = true;
        transport.poll_previews(&app).unwrap();
        assert!(!transport.events().fullscreen.as_ref().unwrap().started);
        transport.poll_previews(&app).unwrap();
        let sent = STATE.lock().unwrap().as_ref().unwrap().outgoing.last().unwrap().clone();
        assert!(matches!(gallery_worker::decode(&sent),
            Some(GalleryMessage::FullscreenStart { generation: actual, index: 0, folder: "photos", .. }) if actual == generation));
        let mut bytes = vec![0; esp32os_app::IPC_MAX_PAYLOAD];
        let len = gallery_worker::encode(GalleryMessage::Selection { generation, index: 1 }, &mut bytes).unwrap();
        bytes.truncate(len);
        incoming_from(43, bytes);
        STATE.lock().unwrap().as_mut().unwrap().busy_once = true;
        transport.poll_previews(&app).unwrap();
        assert!(transport.events().fullscreen.as_ref().unwrap().acknowledge);
        transport.poll_previews(&app).unwrap();
        let sent = STATE.lock().unwrap().as_ref().unwrap().outgoing.last().unwrap().clone();
        assert_eq!(gallery_worker::decode(&sent), Some(GalleryMessage::Acknowledge { generation }));
        STATE.lock().unwrap().as_mut().unwrap().fullscreen_exited = true;
        transport.poll_previews(&app).unwrap();
        assert!(!transport.fullscreen_active());
        {
            let state = STATE.lock().unwrap();
            let state = state.as_ref().unwrap();
            assert_eq!(state.layers, [0, 1]);
            assert_eq!(gallery_worker::decode(state.outgoing.last().unwrap()), Some(GalleryMessage::Resume { generation, index: 1 }));
        }
        STATE.lock().unwrap().as_mut().unwrap().fail_fullscreen_launch = true;
        transport.open_preview(0).unwrap();
        transport.poll_previews(&app).unwrap();
        let mut bytes = vec![0; esp32os_app::IPC_MAX_PAYLOAD];
        let len = gallery_worker::encode(GalleryMessage::Selection { generation, index: 1 }, &mut bytes).unwrap();
        bytes.truncate(len);
        incoming(bytes);
        transport.poll_previews(&app).unwrap();
        assert!(!transport.fullscreen_active());
        {
            let state = STATE.lock().unwrap();
            let state = state.as_ref().unwrap();
            assert_eq!(state.layers, [0, 1, 0, 1]);
            assert_eq!(gallery_worker::decode(state.outgoing.last().unwrap()), Some(GalleryMessage::Resume { generation, index: 1 }));
        }
        transport.open_preview(0).unwrap();
        transport.poll_previews(&app).unwrap();
        let mut queued_selection = vec![0; esp32os_app::IPC_MAX_PAYLOAD];
        let len = gallery_worker::encode(GalleryMessage::Selection { generation, index: 0 }, &mut queued_selection).unwrap();
        queued_selection.truncate(len);
        transport.events_mut().ipc(
            IpcMessage { kind: esp32os_app::IPC_EVENT, peer: 42, length: len as u32, ..IpcMessage::default() },
            &queued_selection,
        ).unwrap();
        assert!(transport.events().selection.is_some());
        let empty = Grid::from_json(br#"[]"#).unwrap();
        transport.configure_previews(&app, &empty, 1280, 728).unwrap();
        let mut stale_selection = vec![0; esp32os_app::IPC_MAX_PAYLOAD];
        let len = gallery_worker::encode(GalleryMessage::Selection { generation, index: 0 }, &mut stale_selection).unwrap();
        stale_selection.truncate(len);
        incoming(stale_selection);
        let mut stale = vec![0; esp32os_app::IPC_MAX_PAYLOAD];
        let len = gallery_frame::encode(&Request::Begin(Frame { sequence: 2, ..frame }), &mut stale).unwrap();
        stale.truncate(len);
        incoming(stale);
        transport.poll_previews(&app).unwrap();
        assert!(!transport.fullscreen_active());
        let state = STATE.lock().unwrap();
        let state = state.as_ref().unwrap();
        assert_eq!(gallery_worker::decode(state.outgoing.last().unwrap()), Some(GalleryMessage::Stop { generation }));
        assert!(transport.previews().unwrap().image(0).is_none());
    }

    #[test]
    fn fullscreen_start_survives_worker_exit_and_waits_for_confirmed_process_exit() {
        let _guard = DRAW_TEST.lock().unwrap();
        *DRAW.lock().unwrap() = DrawState::default();
        *STATE.lock().unwrap() = Some(State::default());
        let mut api = live_api();
        api.get_interface = interface;
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
        let mut transport = DocumentTransport::new(&app, 9, 1, 5_000, PendingEvents {
            close: false, ui: VecDeque::new(), service_peer: 9, live_changed: false, wake_enabled: false,
            previews: gallery_preview::Previews::new(256 * 1024), preview_changed: false,
            worker: None, gallery_notice: None, worker_exited: None, selection: None,
            fullscreen: Some(Fullscreen { pid: 43, generation: 1, index: 0, ready: true, watched: true,
                started: false, acknowledge: false, exited: false, failed: false, status_error: false }),
        }).unwrap();
        transport.poll_previews(&app).unwrap();
        assert!(transport.events().fullscreen.as_ref().unwrap().failed);
        {
            let mut state = STATE.lock().unwrap();
            let state = state.as_mut().unwrap();
            state.status_error = true;
            state.fullscreen_exited = true;
        }
        transport.poll_previews(&app).unwrap();
        assert!(transport.fullscreen_active());
        assert!(STATE.lock().unwrap().as_ref().unwrap().layers.is_empty());
        STATE.lock().unwrap().as_mut().unwrap().status_error = false;
        transport.poll_previews(&app).unwrap();
        assert!(!transport.fullscreen_active());
        assert_eq!(STATE.lock().unwrap().as_ref().unwrap().layers, [1]);
    }
}
