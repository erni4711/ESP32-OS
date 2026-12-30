use super::*;
use esp32os_app::raw::{self, DiscoveryExtension, FontExtension, IpcV1, IpcV2, IpcV3, IpcV4};
use std::collections::VecDeque;
use std::sync::Mutex;
use std::vec::Vec;

#[derive(Default)]
struct Mock {
    messages: VecDeque<(IpcMessage, Vec<u8>)>,
    replies: Vec<(u32, u32, i32)>,
    events: Vec<(u32, wire::ServiceEvent)>,
    clicks: VecDeque<Option<u32>>,
    ui_events: VecDeque<raw::Event>,
    watched: Vec<u32>,
    unwatched: Vec<u32>,
    screens: Vec<usize>,
    text: Vec<(usize, std::string::String)>,
    image_writes: Vec<(u32, Vec<u8>)>,
    image_screens: Vec<usize>,
    images_destroyed: Vec<usize>,
    image_owners: Vec<(usize, usize)>,
    screens_destroyed_with_images: Vec<usize>,
    widget_clears: Vec<usize>,
    scene_clears: Vec<usize>,
    rectangles: Vec<(usize, i32, i32, u32, u32, u32, u32)>,
    rect_batches: Vec<(usize, Vec<u8>)>,
    group_ops: Vec<(usize, u32, u32)>,
    label_updates: Vec<(usize, u32, i32, i32, std::string::String)>,
    control_updates: Vec<(usize, u32, i32, i32, i32)>,
    next_image: usize,
    active: usize,
    next_screen: usize,
    layers: Vec<u32>,
    layer_results: VecDeque<i32>,
    window_closes: u32,
    close_status: i32,
    create_status: i32,
    direct_creates: usize,
    native_creates: usize,
    expire_update_on_render: bool,
    expire_close_on_render: bool,
    update_timed_out: bool,
    render_calls: usize,
    render_status: i32,
    redraw_timeouts: Vec<u32>,
    timeout_results: VecDeque<i32>,
}

static TEST_LOCK: Mutex<()> = Mutex::new(());
static MOCK: Mutex<Mock> = Mutex::new(Mock {
    messages: VecDeque::new(),
    replies: Vec::new(),
    events: Vec::new(),
    clicks: VecDeque::new(),
    ui_events: VecDeque::new(),
    watched: Vec::new(),
    unwatched: Vec::new(),
    screens: Vec::new(),
    text: Vec::new(),
    image_writes: Vec::new(),
    image_screens: Vec::new(),
    images_destroyed: Vec::new(),
    image_owners: Vec::new(),
    screens_destroyed_with_images: Vec::new(),
    widget_clears: Vec::new(),
    scene_clears: Vec::new(),
    rectangles: Vec::new(),
    rect_batches: Vec::new(),
    group_ops: Vec::new(),
    label_updates: Vec::new(),
    control_updates: Vec::new(),
    next_image: 0,
    active: 0,
    next_screen: 0,
    layers: Vec::new(),
    layer_results: VecDeque::new(),
    window_closes: 0,
    close_status: 0,
    create_status: 0,
    direct_creates: 0,
    native_creates: 0,
    expire_update_on_render: false,
    expire_close_on_render: false,
    update_timed_out: false,
    render_calls: 0,
    render_status: 0,
    redraw_timeouts: Vec::new(),
    timeout_results: VecDeque::new(),
});

unsafe extern "C" fn publish(_: *const u8, _: u32, _: u32) -> i32 {
    0
}
unsafe extern "C" fn unpublish() -> i32 {
    0
}
unsafe extern "C" fn discover(_: *const u8, _: u32, _: u32, _: *mut u32) -> i32 {
    -36
}
unsafe extern "C" fn request(_: u32, _: u32, _: u32, _: *const u8, _: u32) -> i32 {
    0
}
unsafe extern "C" fn reply(peer: u32, id: u32, data: *const u8, len: u32) -> i32 {
    let bytes = unsafe { core::slice::from_raw_parts(data, len as usize) };
    MOCK.lock().unwrap().replies.push((peer, id, wire::decode_reply(bytes).unwrap()));
    0
}
unsafe extern "C" fn event(peer: u32, data: *const u8, len: u32) -> i32 {
    let bytes = unsafe { core::slice::from_raw_parts(data, len as usize) };
    MOCK.lock().unwrap().events.push((peer, wire::decode_event(bytes).unwrap()));
    0
}
unsafe extern "C" fn receive(out: *mut IpcMessage, data: *mut u8, capacity: u32) -> i32 {
    let mut mock = MOCK.lock().unwrap();
    let Some((message, payload)) = mock.messages.pop_front() else { return Error::EMPTY.0 };
    assert!(payload.len() <= capacity as usize);
    unsafe {
        out.write(message);
        core::ptr::copy_nonoverlapping(payload.as_ptr(), data, payload.len());
    }
    0
}
unsafe extern "C" fn cancel(_: u32) -> i32 {
    0
}
unsafe extern "C" fn watch(peer: u32) -> i32 {
    MOCK.lock().unwrap().watched.push(peer);
    0
}
unsafe extern "C" fn unwatch(peer: u32) -> i32 {
    MOCK.lock().unwrap().unwatched.push(peer);
    0
}
unsafe extern "C" fn wake() -> i32 {
    0
}
unsafe extern "C" fn wait(_: u32) -> i32 {
    i32::from(!MOCK.lock().unwrap().messages.is_empty())
}

static IPC: IpcV4 = IpcV4 {
    base: IpcV3 {
        base: IpcV2 {
            base: IpcV1 {
                version: 4,
                struct_size: core::mem::size_of::<IpcV4>() as u32,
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
            unwatch,
        },
        enable_event_wake: wake,
    },
    wait_ready: wait,
};

unsafe extern "C" fn interface(id: u32, version: u32, output: *mut *const c_void) -> i32 {
    let pointer = match (id, version) {
        (esp32os_app::CAP_IPC, 4) => core::ptr::from_ref(&IPC).cast(),
        (esp32os_app::CAP_PROCESS, 1) => core::ptr::from_ref(&PROCESS).cast(),
        (esp32os_app::CAP_PROCESS, 2) => core::ptr::from_ref(&PROCESS_V2).cast(),
        _ => return Error::UNSUPPORTED.0,
    };
    unsafe { output.write(pointer) };
    0
}
unsafe extern "C" fn launch(_: *const u8, _: u32, _: *const u8, _: u32) -> i32 { 0 }
unsafe extern "C" fn status(_: u32) -> i32 { 0 }
unsafe extern "C" fn window_layer(layer: u32) -> i32 {
    let mut mock = MOCK.lock().unwrap();
    mock.layers.push(layer);
    mock.layer_results.pop_front().unwrap_or(0)
}
static PROCESS: raw::ProcessV1 = raw::ProcessV1 {
    version: 1,
    struct_size: core::mem::size_of::<raw::ProcessV1>() as u32,
    launch,
    status,
    window_layer,
};
unsafe extern "C" fn close_window() -> i32 {
    let mut mock = MOCK.lock().unwrap();
    mock.window_closes += 1;
    mock.close_status
}
static PROCESS_V2: raw::ProcessV2 = raw::ProcessV2 {
    base: raw::ProcessV1 {
        version: 2,
        struct_size: core::mem::size_of::<raw::ProcessV2>() as u32,
        launch,
        status,
        window_layer,
    },
    close_window,
};
unsafe extern "C" fn window(_: i32, _: i32, _: u32, _: u32, _: *const u8, _: u32) -> i32 {
    0
}
unsafe extern "C" fn redraw(_: u32) -> i32 {
    0
}
unsafe extern "C" fn rect(_: i32, _: i32, _: u32, _: u32, _: u32) -> i32 {
    0
}
unsafe extern "C" fn text(_: i32, _: i32, _: u32, _: *const u8, _: u32) -> i32 {
    0
}
unsafe extern "C" fn button(_: i32, _: i32, _: u32, _: u32, _: u32, _: u32) -> i32 {
    0
}
unsafe extern "C" fn app_event(_: u32, _: *mut raw::Event) -> i32 {
    0
}
unsafe extern "C" fn read(_: *const u8, _: u32, _: u32, _: *mut u8, _: u32) -> i32 {
    0
}
unsafe extern "C" fn write(_: *const u8, _: u32, _: *const u8, _: u32) -> i32 {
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
unsafe extern "C" fn font_load(_: *const u8, _: u32, _: *mut *mut c_void) -> i32 {
    0
}
unsafe extern "C" fn font_draw(_: *const c_void, _: i32, _: i32, _: u32, _: *const u8, _: u32) -> i32 {
    0
}
unsafe extern "C" fn font_free(_: *mut c_void) {}

static API: DiscoveryExtension = DiscoveryExtension {
    font: FontExtension {
        base: raw::Api {
            abi_version: esp32os_app::ABI_VERSION,
            struct_size: core::mem::size_of::<DiscoveryExtension>() as u32,
            window,
            redraw,
            rectangle: rect,
            text,
            button,
            event: app_event,
            file_read: read,
            file_write: write,
            alloc,
            free,
            log,
        },
        font_load,
        font_draw,
        font_free,
    },
    get_interface: interface,
};

#[unsafe(no_mangle)]
unsafe extern "C" fn esp32os_lvgl_create(
    _: *const raw::Api,
    _: *const u8,
    _: u32,
    _: u32,
    output: *mut *mut c_void,
) -> i32 {
    let status = MOCK.lock().unwrap().create_status;
    if status != 0 {
        return status;
    }
    unsafe { output.write(1usize as *mut c_void) };
    0
}
#[unsafe(no_mangle)]
unsafe extern "C" fn esp32os_lvgl_create_direct(
    api: *const raw::Api,
    title: *const u8,
    title_len: u32,
    buffer_lines: u32,
    output: *mut *mut c_void,
) -> i32 {
    MOCK.lock().unwrap().direct_creates += 1;
    unsafe { esp32os_lvgl_create(api, title, title_len, buffer_lines, output) }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn esp32os_lvgl_destroy(_: *mut c_void) {}
#[unsafe(no_mangle)]
unsafe extern "C" fn esp32os_lvgl_dimensions(_: *const c_void) -> u32 {
    if cfg!(lvgl_native_direct) { 1280 << 16 | 800 } else { 640 << 16 | 400 }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn esp32os_lvgl_create_native(
    api: *const raw::Api, title: *const u8, title_len: u32, output: *mut *mut c_void,
) -> i32 {
    MOCK.lock().unwrap().native_creates += 1;
    unsafe { esp32os_lvgl_create(api, title, title_len, 0, output) }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn esp32os_lvgl_run_once(_: *mut c_void, _: u32, output: *mut raw::Event) -> i32 {
    let mut mock = MOCK.lock().unwrap();
    mock.render_calls += 1;
    if mock.expire_update_on_render
        && mock.messages.front().is_some_and(|(_, bytes)| matches!(wire::decode_request(bytes), Ok(Request::UpdateDart(_))))
    {
        mock.messages.pop_front();
        mock.update_timed_out = true;
    }
    if mock.expire_close_on_render
        && mock.messages.front().is_some_and(|(_, bytes)| matches!(wire::decode_request(bytes), Ok(Request::Close)))
    {
        mock.update_timed_out = true;
        mock.render_status = Error::TIMEOUT.0;
    }
    let event = mock.ui_events.pop_front().unwrap_or_default();
    unsafe { output.write(event) };
    mock.render_status
}
#[unsafe(no_mangle)]
unsafe extern "C" fn esp32os_lvgl_set_redraw_timeout(_: *mut c_void, timeout_ms: u32) -> i32 {
    let mut mock = MOCK.lock().unwrap();
    mock.redraw_timeouts.push(timeout_ms);
    mock.timeout_results.pop_front().unwrap_or(0)
}
#[unsafe(no_mangle)]
unsafe extern "C" fn esp32os_lvgl_screen_create(_: *mut c_void, output: *mut *mut c_void) -> i32 {
    let mut mock = MOCK.lock().unwrap();
    mock.next_screen += 1;
    unsafe { output.write(mock.next_screen as *mut c_void) };
    0
}
#[unsafe(no_mangle)]
unsafe extern "C" fn esp32os_lvgl_screen_show(_: *mut c_void, screen: *mut c_void) -> i32 {
    let mut mock = MOCK.lock().unwrap();
    mock.active = screen as usize;
    mock.screens.push(screen as usize);
    0
}
#[unsafe(no_mangle)]
unsafe extern "C" fn esp32os_lvgl_screen_destroy(_: *mut c_void, screen: *mut c_void) {
    let mut mock = MOCK.lock().unwrap();
    if mock.image_owners.iter().any(|(_, owner)| *owner == screen as usize) {
        mock.screens_destroyed_with_images.push(screen as usize);
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn esp32os_lvgl_largest_free(_: *mut c_void) -> u32 {
    256 * 1024
}
#[unsafe(no_mangle)]
unsafe extern "C" fn esp32os_lvgl_scene_clear(_: *mut c_void, screen: *mut c_void) -> i32 {
    MOCK.lock().unwrap().scene_clears.push(screen as usize);
    0
}
#[unsafe(no_mangle)]
unsafe extern "C" fn esp32os_lvgl_scene_clear_widgets(_: *mut c_void, screen: *mut c_void) -> i32 {
    MOCK.lock().unwrap().widget_clears.push(screen as usize);
    0
}
#[unsafe(no_mangle)]
unsafe extern "C" fn esp32os_lvgl_scene_rect(
    _: *mut c_void, screen: *mut c_void, x: i32, y: i32, width: u32, height: u32, radius: u32, color: u32,
) -> i32 {
    MOCK.lock().unwrap().rectangles.push((screen as usize, x, y, width, height, radius, color));
    0
}
#[unsafe(no_mangle)]
unsafe extern "C" fn esp32os_lvgl_scene_rect_batch(
    _: *mut c_void, screen: *mut c_void, rects: *const u8, length: u32,
) -> i32 {
    let bytes = unsafe { core::slice::from_raw_parts(rects, length as usize) };
    MOCK.lock().unwrap().rect_batches.push((screen as usize, bytes.to_vec()));
    0
}
#[unsafe(no_mangle)]
unsafe extern "C" fn esp32os_lvgl_scene_group_begin(
    _: *mut c_void, screen: *mut c_void, slot: u32, _: i32, _: i32, _: u32, _: u32,
) -> i32 {
    MOCK.lock().unwrap().group_ops.push((screen as usize, 0, slot));
    0
}
#[unsafe(no_mangle)]
unsafe extern "C" fn esp32os_lvgl_scene_group_present(_: *mut c_void, screen: *mut c_void) -> i32 {
    MOCK.lock().unwrap().group_ops.push((screen as usize, 1, 0));
    0
}
#[unsafe(no_mangle)]
unsafe extern "C" fn esp32os_lvgl_scene_group_abort(_: *mut c_void, screen: *mut c_void) -> i32 {
    MOCK.lock().unwrap().group_ops.push((screen as usize, 2, 0));
    0
}
#[unsafe(no_mangle)]
unsafe extern "C" fn esp32os_lvgl_scene_label(
    _: *mut c_void,
    screen: *mut c_void,
    _: i32,
    _: i32,
    _: u32,
    text: *const u8,
    len: u32,
) -> i32 {
    let text = unsafe { core::slice::from_raw_parts(text, len as usize) };
    MOCK.lock().unwrap().text.push((screen as usize, std::str::from_utf8(text).unwrap().into()));
    0
}
#[unsafe(no_mangle)]
unsafe extern "C" fn esp32os_lvgl_scene_label_box(
    _: *mut c_void, screen: *mut c_void, _: i32, _: i32, _: u32, _: u32, _: u32, _: u32,
    _: u32, _: u32, text: *const u8, len: u32,
) -> i32 {
    let text = unsafe { core::slice::from_raw_parts(text, len as usize) };
    MOCK.lock().unwrap().text.push((screen as usize, std::str::from_utf8(text).unwrap().into()));
    0
}
#[unsafe(no_mangle)]
unsafe extern "C" fn esp32os_lvgl_scene_label_text(
    _: *mut c_void, screen: *mut c_void, slot: u32, x: i32, y: i32, text: *const u8, len: u32,
) -> i32 {
    let text = unsafe { core::slice::from_raw_parts(text, len as usize) };
    MOCK.lock().unwrap().label_updates.push((screen as usize, slot, x, y, std::str::from_utf8(text).unwrap().into()));
    0
}
#[unsafe(no_mangle)]
unsafe extern "C" fn esp32os_lvgl_scene_value_control(
    _: *mut c_void, _: *mut c_void, _: u32, _: i32, _: i32, _: u32, _: u32, _: u32, _: u32, _: i32,
) -> i32 { 0 }
#[unsafe(no_mangle)]
unsafe extern "C" fn esp32os_lvgl_scene_feedback(
    _: *mut c_void, _: *mut c_void, _: u32, _: i32, _: i32, _: u32, _: u32,
) -> i32 { 0 }
#[unsafe(no_mangle)]
unsafe extern "C" fn esp32os_lvgl_scene_control_preview(
    context: *mut c_void, screen: *mut c_void, slot: u32, x: i32, y: i32, value: i32,
    label_x: i32, label_y: i32, text: *const u8, len: u32,
) -> i32 {
    MOCK.lock().unwrap().control_updates.push((screen as usize, slot, x, y, value));
    unsafe { esp32os_lvgl_scene_label_text(context, screen, slot, label_x, label_y, text, len) }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn esp32os_lvgl_scene_button(
    _: *mut c_void,
    _: *mut c_void,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
    _: u32,
    _: u32,
    _: *const u8,
    _: u32,
) -> i32 {
    0
}
#[unsafe(no_mangle)]
unsafe extern "C" fn esp32os_lvgl_image_create(_: *mut c_void, _: u32, _: u32, output: *mut *mut c_void) -> i32 {
    let mut mock = MOCK.lock().unwrap();
    mock.next_image += 1;
    unsafe { output.write(mock.next_image as *mut c_void) };
    0
}
#[unsafe(no_mangle)]
unsafe extern "C" fn esp32os_lvgl_image_write(_: *mut c_void, offset: u32, bytes: *const u8, len: u32) -> i32 {
    let bytes = unsafe { core::slice::from_raw_parts(bytes, len as usize) };
    MOCK.lock().unwrap().image_writes.push((offset, bytes.into()));
    0
}
#[unsafe(no_mangle)]
unsafe extern "C" fn esp32os_lvgl_image_show(
    _: *mut c_void,
    screen: *mut c_void,
    image: *mut c_void,
    _: i32,
    _: i32,
) -> i32 {
    let mut mock = MOCK.lock().unwrap();
    mock.image_screens.push(screen as usize);
    mock.image_owners.push((image as usize, screen as usize));
    0
}
#[unsafe(no_mangle)]
unsafe extern "C" fn esp32os_lvgl_image_destroy(image: *mut c_void) {
    let mut mock = MOCK.lock().unwrap();
    mock.images_destroyed.push(image as usize);
    mock.image_owners.retain(|(owner, _)| *owner != image as usize);
}
#[unsafe(no_mangle)]
unsafe extern "C" fn esp32os_lvgl_label_create(
    _: *mut c_void,
    _: i32,
    _: i32,
    _: *const u8,
    _: u32,
    output: *mut *mut c_void,
) -> i32 {
    unsafe { output.write(MOCK.lock().unwrap().active as *mut c_void) };
    0
}
#[unsafe(no_mangle)]
unsafe extern "C" fn esp32os_lvgl_label_set_text(_: *mut c_void, label: *mut c_void, text: *const u8, len: u32) -> i32 {
    let text = unsafe { core::slice::from_raw_parts(text, len as usize) };
    MOCK.lock().unwrap().text.push((label as usize, std::str::from_utf8(text).unwrap().into()));
    0
}
#[unsafe(no_mangle)]
unsafe extern "C" fn esp32os_lvgl_button_create(
    _: *mut c_void,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
    _: u32,
    _: *const u8,
    _: u32,
    output: *mut *mut c_void,
) -> i32 {
    unsafe { output.write(1usize as *mut c_void) };
    0
}
#[unsafe(no_mangle)]
unsafe extern "C" fn esp32os_lvgl_button_set_text(_: *mut c_void, _: *mut c_void, _: *const u8, _: u32) -> i32 {
    0
}
#[unsafe(no_mangle)]
unsafe extern "C" fn esp32os_lvgl_take_click(_: *mut c_void, output: *mut u32) -> i32 {
    match MOCK.lock().unwrap().clicks.pop_front().flatten() {
        Some(id) => {
            unsafe { output.write(id) };
            1
        }
        None => 0,
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn hatidart_ui_create(output: *mut *mut c_void) -> i32 {
    unsafe { output.write(1usize as *mut c_void) };
    0
}
#[unsafe(no_mangle)]
unsafe extern "C" fn hatidart_ui_destroy(_: *mut c_void) {}
#[unsafe(no_mangle)]
unsafe extern "C" fn hatidart_ui_update(_: *mut c_void, _: *const DartViewState) -> i32 {
    0
}
#[unsafe(no_mangle)]
unsafe extern "C" fn hatidart_ui_take_click(_: *mut c_void, _: *mut u32) -> i32 {
    0
}

fn message(peer: u32, request_id: u32, payload: &[u8]) -> (IpcMessage, Vec<u8>) {
    (IpcMessage { kind: IPC_REQUEST, peer, request_id, length: payload.len() as u32, status: 0 }, payload.into())
}

#[test]
fn pointer_stream_suppresses_idle_samples_and_never_transfers_a_held_gesture() {
    let mut tracker = PointerTracker::default();
    let sample = |x, buttons| raw::Event { kind: EVENT_POINTER, x, y: -7, buttons, ..raw::Event::default() };
    let expected = |phase, x, buttons| Some(ServiceEvent::Pointer { phase, x, y: -7, buttons });
    assert_eq!(tracker.next(sample(10, 0), Some(1)), None);
    assert_eq!(tracker.next(sample(10, 1), Some(1)), expected(wire::PointerPhase::Press, 10, 1));
    assert_eq!(tracker.next(sample(10, 1), Some(1)), None);
    assert_eq!(tracker.next(raw::Event::default(), Some(1)), None);
    assert_eq!(tracker.next(sample(20, 1), Some(1)), expected(wire::PointerPhase::Move, 20, 1));
    assert_eq!(tracker.next(sample(21, 0), Some(1)), expected(wire::PointerPhase::Release, 21, 0));
    assert_eq!(tracker.next(sample(21, 0), Some(1)), None);
    assert_eq!(tracker.next(sample(10, 1), Some(1)), expected(wire::PointerPhase::Press, 10, 1));
    assert_eq!(tracker.next(sample(20, 1), Some(2)), None);
    assert_eq!(tracker.next(sample(21, 0), Some(1)), None);
    assert_eq!(tracker.next(sample(30, 1), None), None);
    assert_eq!(tracker.next(sample(31, 1), Some(1)), None);
    assert_eq!(tracker.next(sample(32, 0), Some(1)), None);
    assert_eq!(tracker.next(sample(40, 1), Some(1)), expected(wire::PointerPhase::Press, 40, 1));
    assert_eq!(tracker.next(raw::Event::default(), None), None);
    assert_eq!(tracker.next(sample(41, 0), Some(1)), None);
}

#[test]
fn extended_redraw_is_scoped_to_active_screen_and_reset_after_errors() {
    let _guard = TEST_LOCK.lock().unwrap();
    *MOCK.lock().unwrap() = Mock::default();
    let app = unsafe { App::from_raw(&API.font.base) }.unwrap();
    let lvgl = Lvgl::new_direct(&app, "test", 0).unwrap();
    let mut unsupported = false;
    run_active(&lvgl, &app, None, &mut unsupported).unwrap();
    assert!(MOCK.lock().unwrap().redraw_timeouts.is_empty());
    run_active(&lvgl, &app, Some(500), &mut unsupported).unwrap();
    assert_eq!(MOCK.lock().unwrap().redraw_timeouts, [500, 0]);
    MOCK.lock().unwrap().redraw_timeouts.clear();
    run_active(&lvgl, &app, Some(60_000), &mut unsupported).unwrap();
    assert_eq!(MOCK.lock().unwrap().redraw_timeouts, [60_000, 0]);
    MOCK.lock().unwrap().render_status = -33;
    assert_eq!(run_active(&lvgl, &app, Some(60_000), &mut unsupported).err(), Some(Error::INVALID));
    assert_eq!(MOCK.lock().unwrap().redraw_timeouts, [60_000, 0, 60_000, 0]);

    *MOCK.lock().unwrap() = Mock::default();
    MOCK.lock().unwrap().timeout_results.extend([0, Error::INVALID.0]);
    assert_eq!(run_active(&lvgl, &app, Some(500), &mut unsupported).err(), Some(Error::INVALID));
    assert_eq!(MOCK.lock().unwrap().redraw_timeouts, [500, 0]);

    *MOCK.lock().unwrap() = Mock::default();
    MOCK.lock().unwrap().timeout_results.push_back(Error::UNSUPPORTED.0);
    let mut unsupported = false;
    run_active(&lvgl, &app, Some(500), &mut unsupported).unwrap();
    run_active(&lvgl, &app, Some(60_000), &mut unsupported).unwrap();
    assert!(unsupported);
    assert_eq!(MOCK.lock().unwrap().redraw_timeouts, [500]);
}

#[test]
fn scene_size_reports_the_service_display_and_rejects_unopened_peers() {
    let _guard = TEST_LOCK.lock().unwrap();
    *MOCK.lock().unwrap() = Mock::default();
    let app = unsafe { App::from_raw(&API.font.base) }.unwrap();
    let ipc = app.ipc_with_headless_wait().unwrap();
    let mut bytes = [0; 256];
    let panel = wire::encode_open_scene(&mut bytes, "HATi Panel").unwrap().to_vec();
    let size = wire::encode_scene_size(&mut bytes).unwrap().to_vec();
    let close = wire::encode_close(&mut bytes).unwrap().to_vec();
    MOCK.lock().unwrap().messages.extend([
        message(1, 2, &size), message(2, 1, &size), message(1, 3, &close),
    ]);
    serve_sessions(&app, &ipc, message(1, 1, &panel).0, scene_kind("HATi Panel"), "HATi Panel").unwrap();
    let mock = MOCK.lock().unwrap();
    let expected = if cfg!(lvgl_native_direct) { 1280 << 16 | 800 } else { 640 << 16 | 400 };
    assert!(mock.replies.contains(&(1, 2, expected)));
    assert!(mock.replies.contains(&(2, 1, INVALID)));
}

#[test]
fn nested_panel_uses_500ms_only_while_active() {
    let _guard = TEST_LOCK.lock().unwrap();
    *MOCK.lock().unwrap() = Mock::default();
    let app = unsafe { App::from_raw(&API.font.base) }.unwrap();
    let ipc = app.ipc_with_headless_wait().unwrap();
    let mut bytes = [0; 256];
    let demo = wire::encode_open(&mut bytes, false, "Demo").unwrap().to_vec();
    let panel = wire::encode_open_scene(&mut bytes, "HATi Panel").unwrap().to_vec();
    let close = wire::encode_close(&mut bytes).unwrap().to_vec();
    MOCK.lock().unwrap().messages.extend([
        message(2, 1, &panel), message(2, 2, &close), message(1, 2, &close),
    ]);
    serve_sessions(&app, &ipc, message(1, 1, &demo).0, UiKind::Demo, "Demo").unwrap();
    assert_eq!(MOCK.lock().unwrap().redraw_timeouts, [500, 0]);

    *MOCK.lock().unwrap() = Mock::default();
    MOCK.lock().unwrap().messages.push_back(message(1, 2, &close));
    serve_sessions(&app, &ipc, message(1, 1, &panel).0, scene_kind("HATi Panel"), "HATi Panel").unwrap();
    assert_eq!(MOCK.lock().unwrap().redraw_timeouts, [500, 0]);
}

#[test]
fn dart_initial_update_is_acknowledged_before_a_slow_first_render() {
    let _guard = TEST_LOCK.lock().unwrap();
    *MOCK.lock().unwrap() = Mock {
        expire_update_on_render: true,
        expire_close_on_render: true,
        ..Mock::default()
    };
    let app = unsafe { App::from_raw(&API.font.base) }.unwrap();
    let ipc = app.ipc_with_headless_wait().unwrap();
    let mut bytes = [0; 256];
    let open = wire::encode_open(&mut bytes, true, "Dart").unwrap().to_vec();
    let state = DartState {
        scores: [501; 6], players: 2, current: 0, multiplier: 1, dart_count: 0,
        double_out: false, over: false, darts: [0; 3], doubles: [false; 3],
        choosing: false, notice: "", warning: "",
    };
    let update = wire::encode_dart_state(&mut bytes, &state).unwrap().to_vec();
    let close = wire::encode_close(&mut bytes).unwrap().to_vec();
    MOCK.lock().unwrap().messages.extend([message(1, 2, &update), message(1, 3, &close)]);
    serve_sessions(&app, &ipc, message(1, 1, &open).0, UiKind::Dart, "Dart").unwrap();
    let mock = MOCK.lock().unwrap();
    assert_eq!(mock.direct_creates, usize::from(!cfg!(feature = "strip-renderer") && !cfg!(lvgl_native_direct)));
    assert_eq!(mock.native_creates, usize::from(cfg!(lvgl_native_direct)));
    assert!(!mock.update_timed_out, "initial update or close timed out during the first render");
    assert!(mock.replies.contains(&(1, 2, 0)));
    assert!(mock.replies.contains(&(1, 3, 0)));
    assert_eq!(mock.render_calls, 0, "queued IPC must be handled before a slow render");
    drop(mock);

    *MOCK.lock().unwrap() = Mock { expire_update_on_render: true, ..Mock::default() };
    let scene = wire::encode_open_scene(&mut bytes, "Panel").unwrap().to_vec();
    MOCK.lock().unwrap().messages.extend([
        message(2, 1, &open), message(2, 2, &update), message(2, 3, &close), message(1, 2, &close),
    ]);
    serve_sessions(&app, &ipc, message(1, 1, &scene).0, UiKind::Scene, "Panel").unwrap();
    let mock = MOCK.lock().unwrap();
    assert!(!mock.update_timed_out, "nested Dart update timed out during the first render");
    assert!(mock.replies.contains(&(2, 2, 0)));
    drop(mock);

    *MOCK.lock().unwrap() = Mock::default();
    MOCK.lock().unwrap().ui_events.push_back(raw::Event {
        kind: EVENT_BUTTON, value: BUTTON_CLOSE, ..raw::Event::default()
    });
    serve_sessions(&app, &ipc, message(1, 1, &open).0, UiKind::Dart, "Dart").unwrap();
    let mock = MOCK.lock().unwrap();
    assert_eq!(mock.render_calls, 1, "an idle client must not prevent rendering");
    assert_eq!(mock.events, [(1, ServiceEvent::Closed)]);
}

#[test]
fn clients_keep_independent_screens_and_restore_focus_after_exit() {
    let _guard = TEST_LOCK.lock().unwrap();
    *MOCK.lock().unwrap() = Mock::default();
    let app = unsafe { App::from_raw(&API.font.base) }.unwrap();
    let ipc = app.ipc_with_headless_wait().unwrap();
    let mut bytes = [0; 256];
    let open = wire::encode_open(&mut bytes, false, "Demo").unwrap().to_vec();
    let count1 = wire::encode_demo_count(&mut bytes, 42).unwrap().to_vec();
    let count2 = wire::encode_demo_count(&mut bytes, 77).unwrap().to_vec();
    let close = wire::encode_close(&mut bytes).unwrap().to_vec();
    let exit = IpcMessage { kind: IPC_PEER_EXIT, peer: 2, ..IpcMessage::default() };
    MOCK.lock().unwrap().messages.extend([
        message(2, 1, &open),
        message(1, 2, &count1),
        message(2, 2, &count2),
        message(3, 1, &count1),
        (exit, Vec::new()),
        message(1, 3, &close),
    ]);
    MOCK.lock().unwrap().clicks.extend([None, Some(99), None]);
    let first = message(1, 1, &open).0;
    serve_sessions(&app, &ipc, first, UiKind::Demo, "Demo").unwrap();
    let mock = MOCK.lock().unwrap();
    assert_eq!(mock.watched, [1, 2]);
    assert_eq!(mock.unwatched, [1]);
    assert_eq!(mock.screens, [1, 2, 1]);
    assert_eq!(mock.layers, [1, 1]);
    assert_eq!(mock.window_closes, 1);
    assert_eq!(mock.text, [(1, "42".into()), (2, "77".into())]);
    assert_eq!(mock.events, [(2, wire::ServiceEvent::Click(99))]);
    assert_eq!(mock.replies, [(1, 1, 0), (2, 1, 0), (1, 2, 0), (2, 2, 0), (3, 1, INVALID), (1, 3, 0)]);
    drop(mock);

    *MOCK.lock().unwrap() = Mock::default();
    MOCK.lock().unwrap().messages.push_back((
        IpcMessage { kind: IPC_PEER_EXIT, peer: 1, ..IpcMessage::default() }, Vec::new(),
    ));
    serve_sessions(&app, &ipc, first, UiKind::Demo, "Demo").unwrap();
    let mock = MOCK.lock().unwrap();
    assert_eq!(mock.window_closes, 1);
    assert!(mock.unwatched.is_empty());
    drop(mock);

    *MOCK.lock().unwrap() = Mock::default();
    MOCK.lock().unwrap().messages.extend([
        message(2, 1, &open),
        message(3, 1, &open),
        message(4, 1, &open),
        message(5, 1, &open),
        message(2, 2, &open),
        message(2, 3, &close),
        message(4, 2, &close),
        message(3, 2, &close),
        message(1, 2, &close),
    ]);
    serve_sessions(&app, &ipc, first, UiKind::Demo, "Demo").unwrap();
    let mock = MOCK.lock().unwrap();
    assert_eq!(mock.watched, [1, 2, 3, 4]);
    assert_eq!(mock.unwatched, [2, 4, 3, 1]);
    assert_eq!(mock.screens, [1, 2, 3, 4, 3, 1]);
    assert_eq!(
        mock.replies,
        [
            (1, 1, 0),
            (2, 1, 0),
            (3, 1, 0),
            (4, 1, 0),
            (5, 1, Error::BUSY.0),
            (2, 2, Error::BUSY.0),
            (2, 3, 0),
            (4, 2, 0),
            (3, 2, 0),
            (1, 2, 0),
        ]
    );
    drop(mock);

    *MOCK.lock().unwrap() = Mock::default();
    let scene = wire::encode_open_scene(&mut bytes, "Panel").unwrap().to_vec();
    let label = wire::encode_scene_label(&mut bytes, 2, 3, 0xffffff, "background").unwrap().to_vec();
    let boxed_label = wire::encode_scene_label_box(&mut bytes, wire::LabelBox {
        x: 2, y: 3, width: 80, height: 24, color: 0xffffff, font_size: 20, alignment: 1, center_y: true,
    }, "background").unwrap().to_vec();
    let rectangle = wire::encode_scene_rect(&mut bytes, -2, 4, 80, 40, 8, 0x123456).unwrap().to_vec();
    let rect_batch = wire::encode_scene_rect_batch(&mut bytes, &[wire::Rect {
        x: 2, y: 3, width: 4, height: 5, color: 0xabcdef,
    }]).unwrap().to_vec();
    let group_begin = wire::encode_scene_group_begin(&mut bytes, 0, 0, 0, 40, 40).unwrap().to_vec();
    let group_present = wire::encode_scene_group_present(&mut bytes).unwrap().to_vec();
    let group_abort = wire::encode_scene_group_abort(&mut bytes).unwrap().to_vec();
    let group_image = wire::encode_image_begin_slot(&mut bytes, 0, 0, 0, 1, 1).unwrap().to_vec();
    let group_write = wire::encode_image_write(&mut bytes, 0, &[0, 0xf8]).unwrap().to_vec();
    let group_commit = wire::encode_image_commit(&mut bytes).unwrap().to_vec();
    {
        let mut mock = MOCK.lock().unwrap();
        let press = raw::Event { kind: EVENT_POINTER, buttons: 1, ..raw::Event::default() };
        let release = raw::Event { kind: EVENT_POINTER, buttons: 0, ..raw::Event::default() };
        mock.ui_events.extend([raw::Event::default(), press, release, release]);
        mock.messages.extend([
            message(1, 2, &group_begin), message(1, 3, &group_present),
            message(1, 4, &group_abort), message(1, 5, &close),
        ]);
    }

    serve_sessions(&app, &ipc, first, UiKind::Scene, "Panel").unwrap();
    let mock = MOCK.lock().unwrap();
    assert_eq!(mock.replies, [(1, 1, 0), (1, 2, 0), (1, 3, Error::BUSY.0), (1, 4, 0), (1, 5, 0)]);
    assert_eq!(mock.group_ops, [(1, 0, 0), (1, 2, 0)]);
    drop(mock);
    *MOCK.lock().unwrap() = Mock::default();
    MOCK.lock().unwrap().messages.extend([
        message(1, 2, &group_begin), message(1, 3, &group_image), message(1, 4, &group_write),
        message(1, 5, &group_commit), message(1, 6, &group_present),
        message(1, 7, &group_begin), message(1, 8, &group_image), message(1, 9, &group_write),
        message(1, 10, &group_commit), message(1, 11, &group_abort),
        message(1, 12, &group_begin), message(1, 13, &group_present), message(1, 14, &close),
    ]);
    serve_sessions(&app, &ipc, first, UiKind::Scene, "Panel").unwrap();
    let mock = MOCK.lock().unwrap();
    assert!(mock.replies.iter().all(|(_, _, status)| *status == 0));
    assert_eq!(mock.group_ops, [(1, 0, 0), (1, 1, 0), (1, 0, 0), (1, 2, 0), (1, 0, 0), (1, 1, 0)]);
    assert_eq!(mock.images_destroyed, [2, 1]);
    assert!(mock.screens_destroyed_with_images.is_empty());
    drop(mock);
    *MOCK.lock().unwrap() = Mock::default();
    let clear_released = wire::encode_scene_clear_released(&mut bytes).unwrap().to_vec();
    {
        let mut mock = MOCK.lock().unwrap();
        let press = raw::Event { kind: EVENT_POINTER, buttons: 1, ..raw::Event::default() };
        let release = raw::Event { kind: EVENT_POINTER, buttons: 0, ..raw::Event::default() };
        mock.ui_events.extend([press, release, release]);
        mock.messages.extend([message(1, 2, &clear_released), message(1, 3, &clear_released), message(1, 4, &close)]);
    }
    serve_sessions(&app, &ipc, first, UiKind::Scene, "Panel").unwrap();
    let mock = MOCK.lock().unwrap();
    assert_eq!(mock.replies, [(1, 1, 0), (1, 2, Error::BUSY.0), (1, 3, 0), (1, 4, 0)]);
    assert_eq!(mock.scene_clears, [1, 1]);
    drop(mock);
    *MOCK.lock().unwrap() = Mock::default();
    let begin_frame = wire::encode_scene_begin_frame(&mut bytes).unwrap().to_vec();
    let present_frame = wire::encode_scene_present_frame(&mut bytes).unwrap().to_vec();
    let abort_frame = wire::encode_scene_abort_frame(&mut bytes).unwrap().to_vec();
    {
        let mut mock = MOCK.lock().unwrap();
        let press = raw::Event { kind: EVENT_POINTER, buttons: 1, ..raw::Event::default() };
        let release = raw::Event { kind: EVENT_POINTER, buttons: 0, ..raw::Event::default() };
        mock.ui_events.extend([raw::Event::default(), raw::Event::default(), press, press, press, release, release]);
        mock.messages.extend([
            message(1, 2, &begin_frame), message(1, 3, &begin_frame), message(1, 4, &label),
            message(1, 8, &rect_batch),
            message(1, 5, &present_frame), message(1, 6, &present_frame), message(1, 7, &close),
        ]);
    }
    serve_sessions(&app, &ipc, first, UiKind::Scene, "Panel").unwrap();
    let mock = MOCK.lock().unwrap();
    assert_eq!(mock.screens, [1, 2]);
    assert_eq!(mock.scene_clears, [1, 2]);
    assert_eq!(mock.text, [(2, "background".into())]);
    assert_eq!(mock.rect_batches, [(2, rect_batch[1..].to_vec())]);
    assert_eq!(
        mock.replies,
        [(1, 1, 0), (1, 2, 0), (1, 3, INVALID), (1, 4, 0), (1, 8, 0), (1, 5, Error::BUSY.0), (1, 6, 0), (1, 7, 0)]
    );
    drop(mock);
    *MOCK.lock().unwrap() = Mock::default();
    MOCK.lock().unwrap().messages.extend([
        message(1, 2, &begin_frame), message(1, 3, &abort_frame), message(1, 4, &present_frame),
        message(1, 5, &close),
    ]);
    serve_sessions(&app, &ipc, first, UiKind::Scene, "Panel").unwrap();
    let mock = MOCK.lock().unwrap();
    assert_eq!(mock.screens, [1]);
    assert_eq!(mock.replies, [(1, 1, 0), (1, 2, 0), (1, 3, 0), (1, 4, INVALID), (1, 5, 0)]);
    drop(mock);
    *MOCK.lock().unwrap() = Mock::default();
    MOCK.lock().unwrap().messages.extend([
        message(1, 2, &begin_frame), message(2, 1, &scene), message(1, 3, &boxed_label),
        message(1, 4, &present_frame), message(2, 2, &close), message(1, 5, &close),
    ]);
    serve_sessions(&app, &ipc, first, UiKind::Scene, "Panel").unwrap();
    let mock = MOCK.lock().unwrap();
    assert_eq!(mock.screens, [1, 3, 2]);
    assert_eq!(mock.text, [(2, "background".into())]);
    assert!(mock.replies.iter().all(|(_, _, status)| *status == 0));
    drop(mock);
    *MOCK.lock().unwrap() = Mock::default();
    MOCK.lock().unwrap().messages.extend([
        message(2, 1, &scene),
        message(1, 2, &label),
        message(2, 2, &label),
        message(1, 4, &rectangle),
        message(2, 4, &rectangle),
        message(2, 3, &close),
        message(1, 3, &close),
    ]);
    serve_sessions(&app, &ipc, first, UiKind::Demo, "Demo").unwrap();
    let mock = MOCK.lock().unwrap();
    assert_eq!(mock.rectangles, [(2, -2, 4, 80, 40, 8, 0x123456)]);
    assert_eq!(mock.text, [(2, "background".into())]);
    assert_eq!(mock.screens, [1, 2, 1]);
    assert_eq!(
        mock.replies,
        [(1, 1, 0), (2, 1, 0), (1, 2, INVALID), (2, 2, 0), (1, 4, INVALID), (2, 4, 0), (2, 3, 0), (1, 3, 0)]
    );
    drop(mock);

    *MOCK.lock().unwrap() = Mock::default();
    let begin = wire::encode_image_begin(&mut bytes, 0, 0, 2, 1).unwrap().to_vec();
    let write = wire::encode_image_write(&mut bytes, 0, &[0, 0xf8, 0xe0, 7]).unwrap().to_vec();
    let commit = wire::encode_image_commit(&mut bytes).unwrap().to_vec();
    MOCK.lock().unwrap().messages.extend([
        message(2, 1, &scene),
        message(2, 9, &begin_frame),
        message(2, 10, &begin),
        message(2, 11, &write),
        message(2, 12, &commit),
        message(2, 13, &abort_frame),
        message(2, 2, &commit),
        message(2, 3, &begin),
        message(2, 14, &begin_frame),
        message(1, 2, &write),
        message(2, 4, &write),
        message(2, 5, &commit),
        message(2, 8, &begin_frame),
        message(2, 15, &abort_frame),
        message(2, 6, &commit),
        message(2, 7, &close),
        message(1, 3, &close),
    ]);
    serve_sessions(&app, &ipc, first, UiKind::Demo, "Demo").unwrap();
    let mock = MOCK.lock().unwrap();
    assert_eq!(mock.image_writes, [(0, vec![0, 0xf8, 0xe0, 7]), (0, vec![0, 0xf8, 0xe0, 7])]);
    assert_eq!(mock.image_screens, [3, 2]);
    assert_eq!(mock.images_destroyed, [1, 2]);
    assert_eq!(
        mock.replies,
        [
            (1, 1, 0),
            (2, 1, 0),
            (2, 9, 0),
            (2, 10, 0),
            (2, 11, 0),
            (2, 12, 0),
            (2, 13, 0),
            (2, 2, INVALID),
            (2, 3, 0),
            (2, 14, INVALID),
            (1, 2, INVALID),
            (2, 4, 0),
            (2, 5, 0),
            (2, 8, 0),
            (2, 15, 0),
            (2, 6, INVALID),
            (2, 7, 0),
            (1, 3, 0)
        ]
    );
    drop(mock);

    *MOCK.lock().unwrap() = Mock::default();
    MOCK.lock().unwrap().messages.extend([
        message(2, 1, &scene),
        message(2, 2, &begin), message(2, 3, &write), message(2, 4, &commit),
        message(2, 5, &begin_frame),
        message(2, 6, &begin), message(2, 7, &present_frame),
        message(2, 8, &write), message(2, 9, &commit), message(2, 10, &present_frame),
        message(2, 11, &begin_frame),
        message(2, 12, &begin), message(2, 13, &write), message(2, 14, &commit),
        message(2, 15, &abort_frame),
        message(2, 16, &close), message(1, 2, &close),
    ]);
    serve_sessions(&app, &ipc, first, UiKind::Demo, "Demo").unwrap();
    let mock = MOCK.lock().unwrap();
    assert_eq!(mock.screens, [1, 2, 3, 1]);
    assert_eq!(mock.image_screens, [2, 3, 4]);
    assert_eq!(mock.images_destroyed, [1, 3, 2]);
    assert!(mock.screens_destroyed_with_images.is_empty());
    assert_eq!(mock.replies.iter().filter(|(_, _, status)| *status != 0).copied().collect::<Vec<_>>(), [(2, 7, INVALID)]);
    drop(mock);

    *MOCK.lock().unwrap() = Mock::default();
    MOCK.lock().unwrap().messages.extend([
        message(2, 1, &scene),
        message(2, 2, &begin), message(2, 3, &write), message(2, 4, &commit),
        message(2, 5, &begin_frame), message(2, 6, &begin),
        message(2, 7, &write), message(2, 8, &commit),
        (exit, Vec::new()), message(1, 2, &close),
    ]);
    serve_sessions(&app, &ipc, first, UiKind::Demo, "Demo").unwrap();
    let mock = MOCK.lock().unwrap();
    assert_eq!(mock.screens, [1, 2, 1]);
    assert_eq!(mock.images_destroyed, [1, 2]);
    assert!(mock.screens_destroyed_with_images.is_empty());
    assert!(mock.replies.iter().all(|(_, _, status)| *status == 0));
    drop(mock);

    *MOCK.lock().unwrap() = Mock::default();
    let second = wire::encode_image_begin_slot(&mut bytes, 1, 2, 0, 2, 1).unwrap().to_vec();
    let clear = wire::encode_scene_clear(&mut bytes).unwrap().to_vec();
    let clear_widgets = wire::encode_scene_clear_widgets(&mut bytes).unwrap().to_vec();
    MOCK.lock().unwrap().messages.extend([
        message(2, 1, &scene),
        message(2, 2, &begin), message(2, 3, &write), message(2, 4, &commit),
        message(2, 13, &clear_widgets),
        message(2, 5, &second), message(2, 6, &write), message(2, 7, &commit),
        message(2, 8, &begin), message(2, 9, &write), message(2, 10, &commit),
        message(2, 11, &clear), message(2, 12, &close), message(1, 2, &close),
    ]);
    serve_sessions(&app, &ipc, first, UiKind::Demo, "Demo").unwrap();
    let mock = MOCK.lock().unwrap();
    assert_eq!(mock.image_screens, [2, 2, 2]);
    assert_eq!(mock.widget_clears, [2]);
    assert_eq!(mock.images_destroyed, [1, 3, 2]);
    assert!(mock.replies.iter().all(|(_, _, status)| *status == 0));
    drop(mock);

    *MOCK.lock().unwrap() = Mock::default();
    {
        let mut mock = MOCK.lock().unwrap();
        mock.layer_results.extend([0, Error::INVALID.0, 0]);
        mock.messages.extend([message(2, 1, &open), message(1, 2, &close)]);
    }
    serve_sessions(&app, &ipc, first, UiKind::Demo, "Demo").unwrap();
    let mock = MOCK.lock().unwrap();
    assert_eq!(mock.layers, [1, 1]);
    assert_eq!(mock.window_closes, 1);
    assert_eq!(mock.screens, [1, 2, 1]);
    assert_eq!(mock.unwatched, [2, 1]);
    assert_eq!(mock.replies, [(1, 1, 0), (2, 1, Error::INVALID.0), (1, 2, 0)]);
    drop(mock);

    *MOCK.lock().unwrap() = Mock::default();
    MOCK.lock().unwrap().layer_results.extend([Error::INVALID.0, 0]);
    serve_sessions(&app, &ipc, first, UiKind::Demo, "Demo").unwrap();
    let mock = MOCK.lock().unwrap();
    assert_eq!(mock.layers, [1]);
    assert_eq!(mock.window_closes, 1);
    assert_eq!(mock.unwatched, [1]);
    assert_eq!(mock.replies, [(1, 1, Error::INVALID.0)]);
    drop(mock);

    *MOCK.lock().unwrap() = Mock::default();
    let enable_touch = wire::encode_scene_enable_touch(&mut bytes).unwrap().to_vec();
    {
        let mut mock = MOCK.lock().unwrap();
        let press = raw::Event { kind: EVENT_POINTER, buttons: 1, ..raw::Event::default() };
        let release = raw::Event { kind: EVENT_POINTER, buttons: 0, ..raw::Event::default() };
        mock.ui_events.extend([press, release, press, press, release, press, release]);
        mock.clicks.extend([None, None, None, None, Some(99), None, None]);
        mock.messages.extend([
            message(1, 2, &label), message(1, 3, &enable_touch), message(1, 4, &label),
            message(1, 5, &label), message(1, 6, &label), message(1, 7, &label), message(1, 8, &close),
        ]);
    }
    serve_sessions(&app, &ipc, first, UiKind::Scene, "Scene").unwrap();
    let mock = MOCK.lock().unwrap();
    assert_eq!(mock.events, [(1, wire::ServiceEvent::Click(99)), (1, wire::ServiceEvent::Touch), (1, wire::ServiceEvent::Touch)]);
    drop(mock);

    *MOCK.lock().unwrap() = Mock::default();
    {
        let mut mock = MOCK.lock().unwrap();
        let press = raw::Event { kind: EVENT_POINTER, buttons: 1, ..raw::Event::default() };
        let release = raw::Event { kind: EVENT_POINTER, buttons: 0, ..raw::Event::default() };
        mock.ui_events.extend([
            raw::Event::default(), raw::Event::default(), raw::Event::default(), press, release, press, release,
        ]);
        mock.messages.extend([
            message(1, 2, &enable_touch), message(2, 1, &scene), message(2, 2, &enable_touch),
            message(2, 3, &label), message(2, 4, &close), message(1, 3, &label), message(1, 4, &close),
        ]);
    }
    serve_sessions(&app, &ipc, first, UiKind::Scene, "Scene").unwrap();
    let mock = MOCK.lock().unwrap();
    assert_eq!(mock.events, [(2, wire::ServiceEvent::Touch), (1, wire::ServiceEvent::Touch)]);
    assert_eq!(mock.screens, [1, 2, 1]);
    drop(mock);

    *MOCK.lock().unwrap() = Mock::default();
    let enable_pointer = wire::encode_scene_pointer_events(&mut bytes, true).unwrap().to_vec();
    let disable_pointer = wire::encode_scene_pointer_events(&mut bytes, false).unwrap().to_vec();
    let update_control = wire::encode_scene_control_preview(&mut bytes, wire::ControlPreview {
        slot: wire::SCENE_ROOT, x: 40, y: 20, value: 500, label_x: 8, label_y: 150, text: "Preview 21",
    }).unwrap().to_vec();
    {
        let mut mock = MOCK.lock().unwrap();
        let sample = |x, buttons| raw::Event { kind: EVENT_POINTER, x, y: 80, buttons, ..raw::Event::default() };
        mock.ui_events.extend([
            raw::Event::default(), sample(10, 1), sample(20, 1), sample(20, 1), sample(30, 0),
            sample(40, 1), sample(40, 0),
        ]);
        mock.clicks.extend([None, None, None, None, Some(99), None, None, None]);
        mock.messages.extend([
            message(1, 2, &enable_pointer), message(1, 3, &update_control), message(1, 4, &label),
            message(1, 5, &label), message(1, 6, &disable_pointer), message(1, 7, &label), message(1, 8, &close),
        ]);
    }
    serve_sessions(&app, &ipc, first, UiKind::Scene, "Scene").unwrap();
    let mock = MOCK.lock().unwrap();
    assert_eq!(mock.events, [
        (1, ServiceEvent::Pointer { phase: wire::PointerPhase::Press, x: 10, y: 80, buttons: 1 }),
        (1, ServiceEvent::Pointer { phase: wire::PointerPhase::Move, x: 20, y: 80, buttons: 1 }),
        (1, ServiceEvent::Pointer { phase: wire::PointerPhase::Release, x: 30, y: 80, buttons: 0 }),
        (1, ServiceEvent::Click(99)),
    ]);
    assert!(mock.replies.iter().all(|(_, _, status)| *status == 0));
    assert_eq!(mock.label_updates, [(1, u32::from(wire::SCENE_ROOT), 8, 150, "Preview 21".into())]);
    assert_eq!(mock.control_updates, [(1, u32::from(wire::SCENE_ROOT), 40, 20, 500)]);
    drop(mock);

    *MOCK.lock().unwrap() = Mock::default();
    MOCK.lock().unwrap().create_status = Error::INVALID.0;
    serve_sessions(&app, &ipc, first, UiKind::Demo, "Demo").unwrap();
    let mock = MOCK.lock().unwrap();
    assert!(mock.layers.is_empty());
    assert_eq!(mock.window_closes, 1);
    assert_eq!(mock.replies, [(1, 1, Error::INVALID.0)]);
    drop(mock);

    *MOCK.lock().unwrap() = Mock::default();
    {
        let mut mock = MOCK.lock().unwrap();
        mock.close_status = Error::INVALID.0;
        mock.messages.push_back(message(1, 2, &close));
    }
    assert_eq!(serve_sessions(&app, &ipc, first, UiKind::Demo, "Demo"), Err(Error::INVALID));
    let mock = MOCK.lock().unwrap();
    assert_eq!(mock.layers, [1]);
    assert_eq!(mock.window_closes, 1);
}
