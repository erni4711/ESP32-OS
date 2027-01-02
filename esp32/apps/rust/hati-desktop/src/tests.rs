use super::*;
use alloc::{collections::VecDeque, format, vec::Vec};
use core::ffi::c_void;
use esp32os_app::raw::Api;
use hati_core::{
    document_dispatch::{self, Fault},
    document_service::Service,
    document_wire,
    documents::Storage,
    ha_events::{Connection, Inbox},
    ha_subscriptions,
};
use std::sync::Mutex;

mod lvgl_settings {
    use super::*;
    use esp32os_app::raw::{ClockV2, IpcV1, IpcV2, IpcV3, IpcV4};
    use esp32os_lvgl_protocol as wire;

    #[derive(Default)]
    struct State {
        queue: VecDeque<(IpcMessage, Vec<u8>)>,
        requests: Vec<Vec<u8>>,
        request_timeouts: Vec<u32>,
        watched: bool,
        present_busy_once: bool,
        group_busy_once: bool,
        clear_busy_once: bool,
        group_error_once: Option<Error>,
        click_after_present: Option<u32>,
        close_on_group_begin: bool,
        open_error: Option<Error>,
        redraw_latched: bool,
        redraw_events: usize,
        window_calls: usize,
        delayed_group_reply: bool,
        restore_scene_before_ack: bool,
        dart_launch_fails: bool,
        scene_size: Option<(u16, u16)>,
        scene_size_error: Option<i32>,
        documents: Option<Service<FolderMemory>>,
        live_inbox: Option<Inbox>,
        live_source: Option<LiveTransport>,
        live_requests_at: Vec<usize>,
    }
    static STATE: Mutex<Option<State>> = Mutex::new(None);

    unsafe extern "C" fn publish(_: *const u8, _: u32, _: u32) -> i32 { 0 }
    unsafe extern "C" fn unpublish() -> i32 { 0 }
    unsafe extern "C" fn discover(_: *const u8, _: u32, _: u32, out: *mut u32) -> i32 {
        unsafe { out.write(73) };
        0
    }
    unsafe extern "C" fn request(peer: u32, id: u32, timeout_ms: u32, data: *const u8, len: u32) -> i32 {
        let frame = unsafe { core::slice::from_raw_parts(data, len as usize) };
        if peer == 9 {
            let mut state = STATE.lock().unwrap();
            let state = state.as_mut().unwrap();
            let mut reply = [0; esp32os_app::IPC_MAX_PAYLOAD];
            let size = if let Some(live) = state.live_source.as_mut() {
                live.exchange(frame, &mut reply).unwrap()
            } else if let Some(inbox) = state.live_inbox.as_mut() {
                state.live_requests_at.push(state.requests.len());
                inbox.dispatch(Some(1), 1, Connection::Offline, frame, &mut reply).unwrap()
            } else {
                let service = state.documents.as_mut().expect("unexpected document request");
                document_dispatch::dispatch(service, 1, 0, frame, &mut reply).unwrap()
            };
            state.queue.push_back((IpcMessage {
                kind: esp32os_app::IPC_REPLY, peer, request_id: id, status: 0, length: size as u32,
            }, reply[..size].to_vec()));
            return 0;
        }
        assert_eq!(peer, 73);
        let decoded = wire::decode_request(frame).unwrap();
        let mut state = STATE.lock().unwrap();
        let state = state.as_mut().unwrap();
        if matches!(decoded, wire::Request::OpenScene { .. }) && state.redraw_latched {
            state.restore_scene_before_ack = true;
        }
        state.requests.push(frame.to_vec());
        state.request_timeouts.push(timeout_ms);
        let mut reply = [0; 4];
        let status = if decoded == wire::Request::SceneSize {
            let (width, height) = state.scene_size.unwrap_or((1280, 800));
            state.scene_size_error.unwrap_or(i32::from(width) << 16 | i32::from(height))
        } else if matches!(decoded, wire::Request::OpenScene { .. }) && state.open_error.is_some() {
            state.open_error.unwrap().0
        } else if decoded == wire::Request::ScenePresentFrame && core::mem::take(&mut state.present_busy_once)
            || decoded == wire::Request::SceneClearReleased && core::mem::take(&mut state.clear_busy_once)
            || decoded == wire::Request::SceneGroupPresent && core::mem::take(&mut state.group_busy_once) {
            Error::BUSY.0
        } else if decoded == wire::Request::SceneGroupPresent && state.group_error_once.is_some() {
            state.group_error_once.take().unwrap().0
        } else {
            0
        };
        let reply = wire::encode_reply(&mut reply, status).unwrap();
        if matches!(decoded, wire::Request::SceneGroupBegin { .. }) && core::mem::take(&mut state.close_on_group_begin) {
            let mut bytes = [0; 5];
            let event = wire::encode_event(&mut bytes, wire::ServiceEvent::Closed).unwrap();
            state.queue.push_back((IpcMessage {
                kind: esp32os_app::IPC_EVENT, peer, request_id: 0, status: 0, length: event.len() as u32,
            }, event.to_vec()));
        }
        state.queue.push_back((IpcMessage {
            kind: esp32os_app::IPC_REPLY, peer, request_id: id, status: 0, length: reply.len() as u32,
        }, reply.to_vec()));
        if decoded == wire::Request::SceneGroupPresent && state.redraw_latched {
            state.delayed_group_reply = true;
        }
        if decoded == wire::Request::SceneGroupPresent && status == 0
            && let Some(id) = state.click_after_present.take()
        {
            let mut bytes = [0; 5];
            let event = wire::encode_event(&mut bytes, wire::ServiceEvent::Click(id)).unwrap();
            state.queue.push_back((IpcMessage {
                kind: esp32os_app::IPC_EVENT, peer, request_id: 0, status: 0, length: event.len() as u32,
            }, event.to_vec()));
        }
        0
    }
    unsafe extern "C" fn reply(_: u32, _: u32, _: *const u8, _: u32) -> i32 { 0 }
    unsafe extern "C" fn send(_: u32, _: *const u8, _: u32) -> i32 { 0 }
    unsafe extern "C" fn receive(out: *mut IpcMessage, data: *mut u8, cap: u32) -> i32 {
        let mut state = STATE.lock().unwrap();
        if core::mem::take(&mut state.as_mut().unwrap().delayed_group_reply) {
            return Error::EMPTY.0;
        }
        let Some((message, bytes)) = state.as_mut().unwrap().queue.pop_front() else { return Error::EMPTY.0 };
        assert!(bytes.len() <= cap as usize);
        unsafe { out.write(message); core::ptr::copy_nonoverlapping(bytes.as_ptr(), data, bytes.len()); }
        0
    }
    unsafe extern "C" fn cancel(_: u32) -> i32 { 0 }
    unsafe extern "C" fn watch(_: u32) -> i32 { STATE.lock().unwrap().as_mut().unwrap().watched = true; 0 }
    unsafe extern "C" fn unwatch(_: u32) -> i32 { STATE.lock().unwrap().as_mut().unwrap().watched = false; 0 }
    unsafe extern "C" fn wake() -> i32 { 0 }
    unsafe extern "C" fn wait(_: u32) -> i32 { 1 }
    unsafe extern "C" fn sleep(_: u32) -> i32 { 0 }
    static CLOCK_V2: ClockV2 = ClockV2 {
        version: 2, struct_size: core::mem::size_of::<ClockV2>() as u32, monotonic_ns: live_monotonic_ns, sleep_ms: sleep,
    };
    static IPC1: IpcV1 = IpcV1 {
        version: 1, struct_size: core::mem::size_of::<IpcV1>() as u32, publish, unpublish,
        discover, request, reply, event: send, receive, cancel,
    };
    static IPC: IpcV4 = IpcV4 {
        base: IpcV3 {
            base: IpcV2 {
                base: IpcV1 {
                    version: 4, struct_size: core::mem::size_of::<IpcV4>() as u32, publish, unpublish,
                    discover, request, reply, event: send, receive, cancel,
                },
                watch, unwatch,
            },
            enable_event_wake: wake,
        },
        wait_ready: wait,
    };
    unsafe extern "C" fn interface(id: u32, version: u32, out: *mut *const c_void) -> i32 {
        if id == esp32os_app::CAP_CLOCK && version == 2 {
            unsafe { out.write(core::ptr::from_ref(&CLOCK_V2).cast()) };
            0
        } else if id == esp32os_app::CAP_IPC && version == 1 {
            unsafe { out.write(core::ptr::from_ref(&IPC1).cast()) };
            0
        } else if id == esp32os_app::CAP_IPC && version == 4 {
            unsafe { out.write(core::ptr::from_ref(&IPC).cast()) };
            0
        } else if id == esp32os_app::CAP_FONT_METRICS && version == 1 {
            unsafe { out.write(core::ptr::from_ref(&METRICS).cast()) };
            0
        } else {
            unsafe { live_interface(id, version, out) }
        }
    }

    pub(super) fn render_energy(popup: &energy_popup::Popup) -> Vec<Vec<u8>> {
        *STATE.lock().unwrap() = Some(State::default());
        let mut api = live_api();
        api.get_interface = interface;
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
        let mut transport = DocumentTransport::new(&app, 9, 1, 5_000, PendingEvents {
            close: false, ui: VecDeque::new(), service_peer: 9, lvgl_peer: None, popup_scene: None,
            live_changed: false, wake_enabled: false, previews: gallery_preview::Previews::new(0),
            preview_changed: false, worker: None, camera_worker: None, gallery_notice: None,
            worker_exited: None, selection: None, fullscreen: None,
        }).unwrap();
        transport.draw_energy(&app, popup, (1280, 800), &visual::fallback(), 200).unwrap();
        transport.close_popup_scene(&app).unwrap();
        STATE.lock().unwrap().as_ref().unwrap().requests.clone()
    }

    #[test]
    fn panel_exits_when_lvgl_service_cannot_open_a_scene() {
        let _guard = DRAW_TEST.lock().unwrap();
        for error in [Error::NO_PEER, Error(-12)] {
            *DRAW.lock().unwrap() = DrawState::default();
            *STATE.lock().unwrap() = Some(State { open_error: Some(error), ..State::default() });
            let mut api = live_api();
            api.get_interface = interface;
            let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
            assert_eq!(run(&app, ""), Err(error));
            let draw = DRAW.lock().unwrap();
            assert!(draw.logs.iter().any(|message| message.contains("LVGL service unavailable")));
            assert_eq!(draw.events, 0, "failed startup must not wait for the user to close the panel");
            let state = STATE.lock().unwrap();
            let state = state.as_ref().unwrap();
            assert!(!state.watched, "service watch must be released");
            assert_eq!(state.request_timeouts, [60_000]);
        }
    }

    #[test]
    fn climate_drag_preview_updates_the_knob_and_label_without_replacing_the_frame() {
        let _guard = DRAW_TEST.lock().unwrap();
        *STATE.lock().unwrap() = Some(State::default());
        let mut api = live_api();
        api.get_interface = interface;
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
        let mut transport = DocumentTransport::new(&app, 9, 1, 5_000, PendingEvents {
            close: false, ui: VecDeque::new(), service_peer: 9, lvgl_peer: None, popup_scene: None,
            live_changed: false, wake_enabled: false, previews: gallery_preview::Previews::new(0),
            preview_changed: false, worker: None, camera_worker: None, gallery_notice: None,
            worker_exited: None, selection: None, fullscreen: None,
        }).unwrap();
        let tile = serde_json::json!({"type":17,"title":"Room","entity_id":"climate.room"});
        let mut popup = climate::Popup::new(0, &tile);
        transport.draw_climate(&app, &mut popup, (1280, 800), &visual::fallback(), None, 200).unwrap();
        let unchanged = STATE.lock().unwrap().as_ref().unwrap().requests.len();
        transport.draw_climate(&app, &mut popup, (1280, 800), &visual::fallback(), None, 200).unwrap();
        assert_eq!(STATE.lock().unwrap().as_ref().unwrap().requests.len(), unchanged,
            "unrelated live updates must not repaint the climate editor");
        let layout = climate::Popup::layout((1280, 800));
        let (x, y) = layout.target();
        let before = STATE.lock().unwrap().as_ref().unwrap().requests.len();
        transport.preview_climate(&app, climate::BODY_SLOT, layout, 21.5, 550).unwrap();
        popup.invalidate_preview();
        {
            let state = STATE.lock().unwrap();
            let requests: Vec<_> = state.as_ref().unwrap().requests.iter().map(|bytes| wire::decode_request(bytes).unwrap()).collect();
            assert!(requests[before..].iter().any(|request| matches!(request,
                wire::Request::SceneControlPreview(_))), "held moves must update knob geometry, not only its label");
            assert!(requests.iter().any(|request| matches!(request, wire::Request::ScenePointerEvents { enabled:true })));
            assert!(requests[..before].iter().any(|request| matches!(request,
                wire::Request::SceneLabelBox { bounds, .. }
                    if (i32::from(bounds.x),i32::from(bounds.y)) == (x-layout.rect.x,y-layout.rect.y))));
            assert!(requests[..before].iter().any(|request| matches!(request,
                wire::Request::SceneValueControl(control) if control.kind == wire::CONTROL_ARC)));
            assert!(requests[..before].iter().any(|request| matches!(request,
                wire::Request::SceneFeedback { kind: wire::FEEDBACK_ARC, .. })));
            let arc = layout.arc();
            assert_eq!(requests[before..], [wire::Request::SceneControlPreview(wire::ControlPreview {
                slot:climate::BODY_SLOT, x:(arc.x-layout.rect.x) as i16, y:(arc.y-layout.rect.y) as i16,
                value:550, label_x:(x-layout.rect.x) as i16, label_y:(y-layout.rect.y) as i16, text:"Preview 21.50",
            })]);
        }
        let before = STATE.lock().unwrap().as_ref().unwrap().requests.len();
        transport.draw_climate(&app, &mut popup, (1280, 800), &visual::fallback(), None, 200).unwrap();
        {
            let state = STATE.lock().unwrap();
            let requests: Vec<_> = state.as_ref().unwrap().requests[before..].iter()
                .map(|bytes| wire::decode_request(bytes).unwrap()).collect();
            assert!(!requests.iter().any(|request| matches!(request,
                wire::Request::SceneBeginFrame | wire::Request::ScenePresentFrame)));
            assert!(requests.iter().any(|request| matches!(request,
                wire::Request::SceneGroupBegin { slot:climate::BODY_SLOT, .. })));
            assert!(requests.iter().filter_map(|request|
                if let wire::Request::SceneGroupBegin { width, height, .. } = request {
                    Some(u32::from(*width) * u32::from(*height))
                } else { None }).all(|pixels| pixels < 400_000),
                "restoring the authoritative target must never replace a full-screen frame");
        }
        popup.message("Command queued");
        STATE.lock().unwrap().as_mut().unwrap().group_busy_once = true;
        assert_eq!(transport.draw_climate(&app, &mut popup, (1280, 800), &visual::fallback(), None, 200),
            Err(Error::BUSY));
        let before = STATE.lock().unwrap().as_ref().unwrap().requests.len();
        transport.draw_climate(&app, &mut popup, (1280, 800), &visual::fallback(), None, 200).unwrap();
        {
            let state = STATE.lock().unwrap();
            let requests: Vec<_> = state.as_ref().unwrap().requests[before..].iter()
                .map(|bytes| wire::decode_request(bytes).unwrap()).collect();
            assert!(!requests.iter().any(|request| matches!(request,
                wire::Request::SceneBeginFrame | wire::Request::ScenePresentFrame)));
            let groups: Vec<_> = requests.iter().filter_map(|request|
                if let wire::Request::SceneGroupBegin { slot, width, height, .. } = request {
                    Some((*slot, *width, *height))
                } else { None }).collect();
            assert_eq!(groups, [(2, 1280, 30)], "a command notice must update only the status strip");
        }
        transport.close_popup_scene(&app).unwrap();
    }

    #[test]
    fn media_popup_previews_volume_in_its_own_group_and_restores_live_state() {
        let _guard = DRAW_TEST.lock().unwrap();
        *STATE.lock().unwrap() = Some(State::default());
        let mut api = live_api();
        api.get_interface = interface;
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
        let mut transport = DocumentTransport::new(&app, 9, 1, 5_000, PendingEvents {
            close: false, ui: VecDeque::new(), service_peer: 9, lvgl_peer: None, popup_scene: None,
            live_changed: false, wake_enabled: false, previews: gallery_preview::Previews::new(0),
            preview_changed: false, worker: None, camera_worker: None, gallery_notice: None,
            worker_exited: None, selection: None, fullscreen: None,
        }).unwrap();
        let tile = serde_json::json!({"type":15,"title":"Media","entity_id":"media_player.room"});
        let mut popup = media::Popup::new(0, &tile);
        let state = hati_core::ha::parse_initial_state(br#"{"entity_id":"media_player.room","state":"playing","attributes":{"volume_level":0.5}}"#, "media_player.room").unwrap();
        transport.draw_media(&app, &mut popup, (1280, 800), &visual::fallback(), Some(&state), 200).unwrap();
        {
            let state = STATE.lock().unwrap();
            let requests: Vec<_> = state.as_ref().unwrap().requests.iter()
                .map(|bytes| wire::decode_request(bytes).unwrap()).collect();
            assert!(requests.iter().any(|request| matches!(request, wire::Request::SceneFeedback {
                kind: wire::FEEDBACK_SLIDER, x: 72, width: 372, height: 12, ..
            })));
            assert_eq!(requests.iter().filter(|request| matches!(request, wire::Request::SceneFeedback {
                kind: wire::FEEDBACK_RECT, ..
            })).count(), 4);
        }
        let before = STATE.lock().unwrap().as_ref().unwrap().requests.len();
        transport.draw_media(&app, &mut popup, (1280, 800), &visual::fallback(), Some(&state), 200).unwrap();
        assert_eq!(STATE.lock().unwrap().as_ref().unwrap().requests.len(), before);
        let rect = media::Popup::layout((1280, 800));
        transport.preview_media(&app, 0, rect, 75).unwrap();
        popup.invalidate_preview();
        transport.draw_media(&app, &mut popup, (1280, 800), &visual::fallback(), Some(&state), 200).unwrap();
        let state = STATE.lock().unwrap();
        let requests: Vec<_> = state.as_ref().unwrap().requests[before..].iter()
            .map(|bytes| wire::decode_request(bytes).unwrap()).collect();
        assert!(requests.iter().any(|request| matches!(request, wire::Request::SceneControlPreview(preview)
            if preview.slot == 0 && preview.value == 750)));
        assert!(requests.iter().any(|request| matches!(request, wire::Request::SceneGroupBegin { slot:0, .. })));
        assert!(!requests.iter().any(|request| matches!(request, wire::Request::SceneBeginFrame | wire::Request::ScenePresentFrame)));
    }

    #[test]
    fn panel_marks_read_only_tiles_as_passive_without_removing_their_click_target() {
        let _guard = DRAW_TEST.lock().unwrap();
        *STATE.lock().unwrap() = Some(State::default());
        let mut api = live_api();
        api.get_interface = interface;
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
        let mut transport = DocumentTransport::new(&app, 9, 1, 5_000, PendingEvents {
            close: false, ui: VecDeque::new(), service_peer: 9, lvgl_peer: None, popup_scene: None,
            live_changed: false, wake_enabled: false, previews: gallery_preview::Previews::new(0),
            preview_changed: false, worker: None, camera_worker: None, gallery_notice: None,
            worker_exited: None, selection: None, fullscreen: None,
        }).unwrap();
        let grid = Grid::from_json(br#"[{"type":10,"col":0,"row":0},{"type":7,"col":1,"row":0}]"#).unwrap();
        let mut renderer = render::Renderer::new();
        transport.draw_panel(&mut renderer, &app, Some(&grid), "", 0, None, &visual::fallback(), None, None, None).unwrap();
        let state = STATE.lock().unwrap();
        let requests: Vec<_> = state.as_ref().unwrap().requests.iter()
            .map(|bytes| wire::decode_request(bytes).unwrap()).collect();
        assert_eq!(requests.iter().filter(|request| matches!(request,
            wire::Request::SceneFeedback { kind: wire::FEEDBACK_IGNORE, .. })).count(), 1);
        assert_eq!(requests.iter().filter(|request| matches!(request, wire::Request::SceneButton { .. })).count(), 2);
    }

    #[test]
    fn media_artwork_is_bounded_and_updates_tile_and_popup_without_stale_images() {
        use hati_core::gallery_frame::{self, Frame, Request};
        let _guard = DRAW_TEST.lock().unwrap();
        *DRAW.lock().unwrap() = DrawState::default();
        *STATE.lock().unwrap() = Some(State::default());
        let mut api = live_api();
        api.get_interface = interface;
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
        let mut previews = gallery_preview::Previews::new(8);
        previews.register(7, 0, 1, (2, 1), 8).unwrap();
        let mut transport = DocumentTransport::new(&app, 9, 1, 5_000, PendingEvents {
            close: false, ui: VecDeque::new(), service_peer: 9, lvgl_peer: None, popup_scene: None,
            live_changed: false, wake_enabled: false, previews,
            preview_changed: false, worker: None, camera_worker: None, gallery_notice: None,
            worker_exited: None, selection: None, fullscreen: None,
        }).unwrap();
        let grid = Grid::from_json(br#"[{"type":15,"title":"Media","entity_id":"media_player.room","span_w":3,"span_h":2}]"#).unwrap();
        let mut renderer = render::Renderer::new();
        transport.draw_panel(&mut renderer, &app, Some(&grid), "", 0, None, &visual::fallback(), None, None, None).unwrap();
        let frame = Frame { generation: 1, sequence: 1, width: 2, height: 1 };
        for request in [Request::Begin(frame), Request::Write { frame, offset: 0, data: &[0, 0xf8, 0xe0, 7] }, Request::Publish(frame)] {
            let mut bytes = [0; 128];
            let len = gallery_frame::encode(&request, &mut bytes).unwrap();
            transport.events_mut().previews.receive(7, &bytes[..len]).unwrap();
        }
        let before = STATE.lock().unwrap().as_ref().unwrap().requests.len();
        transport.draw_panel(&mut renderer, &app, Some(&grid), "", 0, None, &visual::fallback(), None, None, None).unwrap();
        {
            let state = STATE.lock().unwrap();
            let requests: Vec<_> = state.as_ref().unwrap().requests[before..].iter()
                .map(|bytes| wire::decode_request(bytes).unwrap()).collect();
            let rect = layout_tiles(&grid, 1280, 800)[0].rect;
            let target = preview_bounds(media::artwork(rect).unwrap(), frame).unwrap();
            assert!(requests.iter().any(|request| matches!(request, wire::Request::ImageBeginSlot { slot:0,x,y,width,height }
                if i32::from(*x) == target.x - rect.x && i32::from(*y) == target.y - rect.y
                    && i32::from(*width) == target.width && i32::from(*height) == target.height)));
        }
        transport.close_popup_scene(&app).unwrap();
        let mut popup = media::Popup::new(0, &grid.tiles()[0]);
        let before = STATE.lock().unwrap().as_ref().unwrap().requests.len();
        transport.draw_media(&app, &mut popup, (1280, 800), &visual::fallback(), None, 200).unwrap();
        {
            let state = STATE.lock().unwrap();
            let requests: Vec<_> = state.as_ref().unwrap().requests[before..].iter()
                .map(|bytes| wire::decode_request(bytes).unwrap()).collect();
            assert!(requests.iter().any(|request| matches!(request, wire::Request::ImageBeginSlot { slot:0, .. })));
        }
        transport.events_mut().previews.fail(7, 1, -9).unwrap();
        let before = STATE.lock().unwrap().as_ref().unwrap().requests.len();
        transport.draw_media(&app, &mut popup, (1280, 800), &visual::fallback(), None, 200).unwrap();
        {
            let state = STATE.lock().unwrap();
            let requests: Vec<_> = state.as_ref().unwrap().requests[before..].iter()
                .map(|bytes| wire::decode_request(bytes).unwrap()).collect();
            assert!(requests.iter().any(|request| matches!(request, wire::Request::SceneGroupPresent)));
            assert!(!requests.iter().any(|request| matches!(request, wire::Request::ImageBeginSlot { .. })),
                "failed artwork must not keep showing the previous image");
        }
        let next = Frame { sequence: 2, ..frame };
        for request in [Request::Begin(next), Request::Write { frame: next, offset: 0, data: &[0x1f, 0, 0, 0] }, Request::Publish(next)] {
            let mut bytes = [0; 128];
            let len = gallery_frame::encode(&request, &mut bytes).unwrap();
            transport.events_mut().previews.receive(7, &bytes[..len]).unwrap();
        }
        let before = STATE.lock().unwrap().as_ref().unwrap().requests.len();
        transport.draw_media(&app, &mut popup, (1280, 800), &visual::fallback(), None, 200).unwrap();
        let state = STATE.lock().unwrap();
        assert!(state.as_ref().unwrap().requests[before..].iter().any(|bytes|
            matches!(wire::decode_request(bytes), Ok(wire::Request::ImageBeginSlot { slot:0, .. }))));
    }

    #[test]
    fn tile_visuals_emit_lvgl_objects_without_row_by_row_rounded_rectangles() {
        let _guard = DRAW_TEST.lock().unwrap();
        *STATE.lock().unwrap() = Some(State::default());
        let mut api = live_api();
        api.get_interface = interface;
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
        let mut transport = DocumentTransport::new(&app, 9, 1, 5_000, PendingEvents {
            close: false, ui: VecDeque::new(), service_peer: 9, lvgl_peer: None, popup_scene: None,
            live_changed: false, wake_enabled: false, previews: gallery_preview::Previews::new(0),
            preview_changed: false, worker: None, camera_worker: None, gallery_notice: None,
            worker_exited: None, selection: None, fullscreen: None,
        }).unwrap();
        let scene = LvglScene::open(&mut transport, 73, "Panel").unwrap();
        {
            let surface = visual::LvglSurface::new(&app, &scene, &mut transport);
            let tile = serde_json::json!({"type": TILE_SWITCH, "title": "Lamp"});
            visual::tile(&surface, &visual::fallback(), TileRect {
                x: 10, y: 20, width: 120, height: 100,
            }, &tile, Some(222), Some(("on", None))).unwrap();
            surface.finish().unwrap();
        }
        scene.close(&mut transport).unwrap();
        let state = STATE.lock().unwrap();
        let requests: Vec<_> = state.as_ref().unwrap().requests.iter().map(|bytes| wire::decode_request(bytes).unwrap()).collect();
        assert!(requests.iter().any(|request| matches!(request, wire::Request::SceneButton { id: 222, .. })));
        assert!(requests.iter().any(|request| matches!(request, wire::Request::SceneLabel { text: "Lamp", .. })));
        assert!(requests.iter().any(|request| matches!(request, wire::Request::SceneLabel { text: "ON", .. })));
        assert_eq!(requests.iter().filter(|request| matches!(request, wire::Request::SceneRect { .. })).count(), 2);
        assert!(requests.iter().any(|request| matches!(request, wire::Request::SceneRectBatch(_))));
    }

    #[test]
    fn lvgl_surface_batches_and_orders_rectangles() {
        use visual::Surface;
        let _guard = DRAW_TEST.lock().unwrap();
        *STATE.lock().unwrap() = Some(State::default());
        let mut api = live_api();
        api.get_interface = interface;
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
        let mut transport = DocumentTransport::new(&app, 9, 1, 5_000, PendingEvents {
            close: false, ui: VecDeque::new(), service_peer: 9, lvgl_peer: None, popup_scene: None,
            live_changed: false, wake_enabled: false, previews: gallery_preview::Previews::new(0),
            preview_changed: false, worker: None, camera_worker: None, gallery_notice: None,
            worker_exited: None, selection: None, fullscreen: None,
        }).unwrap();
        let scene = LvglScene::open(&mut transport, 73, "Panel").unwrap();
        {
            let surface = visual::LvglSurface::new(&app, &scene, &mut transport);
            for y in 0..200 { surface.rectangle(2, y, 4, 1, 0x123456).unwrap(); }
            surface.text(0, 0, 0xffffff, "above").unwrap();
            for y in 0..129 { surface.rectangle(y, y, 1, 1, 0xffffff).unwrap(); }
            surface.finish().unwrap();
        }
        let state = STATE.lock().unwrap();
        let requests: Vec<_> = state.as_ref().unwrap().requests.iter().map(|bytes| wire::decode_request(bytes).unwrap()).collect();
        let batches: Vec<_> = requests.iter().filter_map(|request| match request {
            wire::Request::SceneRectBatch(bytes) => Some(*bytes),
            _ => None,
        }).collect();
        assert_eq!(batches.iter().map(|bytes| bytes.len() / wire::RECT_BYTES).collect::<Vec<_>>(), [1, 128, 1]);
        assert_eq!(&batches[0][6..8], &200u16.to_le_bytes());
        let first = requests.iter().position(|request| matches!(request, wire::Request::SceneRectBatch(_))).unwrap();
        let label = requests.iter().position(|request| matches!(request, wire::Request::SceneLabel { text: "above", .. })).unwrap();
        let second = requests.iter().rposition(|request| matches!(request, wire::Request::SceneRectBatch(_))).unwrap();
        assert!(first < label && label < second);
    }

    #[test]
    fn sensor_gauge_uses_bounded_lvgl_rectangle_batches() {
        let _guard = DRAW_TEST.lock().unwrap();
        *STATE.lock().unwrap() = Some(State::default());
        let mut api = live_api();
        api.get_interface = interface;
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
        let mut transport = DocumentTransport::new(&app, 9, 1, 5_000, PendingEvents {
            close: false, ui: VecDeque::new(), service_peer: 9, lvgl_peer: None, popup_scene: None,
            live_changed: false, wake_enabled: false, previews: gallery_preview::Previews::new(0),
            preview_changed: false, worker: None, camera_worker: None, gallery_notice: None,
            worker_exited: None, selection: None, fullscreen: None,
        }).unwrap();
        let scene = LvglScene::open(&mut transport, 73, "Panel").unwrap();
        {
            let surface = visual::LvglSurface::new(&app, &scene, &mut transport);
            let tile = serde_json::json!({"type": hati_core::tile::TILE_SENSOR, "title": "Temperature", "sensor_display_mode": 1});
            visual::tile(&surface, &visual::fallback(), TileRect {
                x: 10, y: 20, width: 200, height: 200,
            }, &tile, Some(222), Some(("50", None))).unwrap();
            surface.finish().unwrap();
        }
        let state = STATE.lock().unwrap();
        let requests: Vec<_> = state.as_ref().unwrap().requests.iter().map(|bytes| wire::decode_request(bytes).unwrap()).collect();
        let batches: Vec<_> = requests.iter().filter_map(|request| match request {
            wire::Request::SceneRectBatch(bytes) => Some(bytes.len() / wire::RECT_BYTES),
            _ => None,
        }).collect();
        assert!(batches.iter().sum::<usize>() > 20);
        assert!(batches.len() <= 5, "unexpectedly many LVGL objects: {batches:?}");
    }

    #[test]
    fn lvgl_surface_places_and_scales_preview_inside_tile_group() {
        use visual::Surface;
        let _guard = DRAW_TEST.lock().unwrap();
        *STATE.lock().unwrap() = Some(State::default());
        let mut api = live_api();
        api.get_interface = interface;
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
        let mut transport = DocumentTransport::new(&app, 9, 1, 5_000, PendingEvents {
            close: false, ui: VecDeque::new(), service_peer: 9, lvgl_peer: None, popup_scene: None,
            live_changed: false, wake_enabled: false, previews: gallery_preview::Previews::new(0),
            preview_changed: false, worker: None, camera_worker: None, gallery_notice: None,
            worker_exited: None, selection: None, fullscreen: None,
        }).unwrap();
        let scene = LvglScene::open(&mut transport, 73, "Panel").unwrap();
        let frame = hati_core::gallery_frame::Frame { generation: 1, sequence: 1, width: 2, height: 1 };
        let image = hati_core::gallery_frame::Image { frame, pixels: &[0, 0xf8, 0xe0, 7][..] };
        {
            let surface = visual::LvglSurface::at(&app, &scene, &mut transport, 10, 20);
            surface.image(TileRect { x: 10, y: 20, width: 4, height: 4 }, 3, &image).unwrap();
        }
        let state = STATE.lock().unwrap();
        let requests: Vec<_> = state.as_ref().unwrap().requests.iter().map(|bytes| wire::decode_request(bytes).unwrap()).collect();
        assert!(requests.iter().any(|request| matches!(request,
            wire::Request::ImageBeginSlot { slot: 3, x: 0, y: 1, width: 4, height: 2 })));
        assert!(requests.iter().any(|request| matches!(request,
            wire::Request::ImageWrite { offset: 0, bytes } if *bytes ==
                [0, 0xf8, 0, 0xf8, 0xe0, 7, 0xe0, 7, 0, 0xf8, 0, 0xf8, 0xe0, 7, 0xe0, 7])));
        assert!(requests.iter().any(|request| matches!(request, wire::Request::ImageCommit)));
    }

    #[test]
    fn lvgl_surface_splits_utf8_hati_font_labels_on_character_boundaries() {
        use visual::Surface;
        let _guard = DRAW_TEST.lock().unwrap();
        *STATE.lock().unwrap() = Some(State::default());
        let mut api = live_api();
        api.get_interface = interface;
        api.font.font_load = visual_font_load;
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
        let font = app.load_font("inter-14.hbf").unwrap();
        let mut transport = DocumentTransport::new(&app, 9, 1, 5_000, PendingEvents {
            close: false, ui: VecDeque::new(), service_peer: 9, lvgl_peer: None, popup_scene: None,
            live_changed: false, wake_enabled: false, previews: gallery_preview::Previews::new(0),
            preview_changed: false, worker: None, camera_worker: None, gallery_notice: None,
            worker_exited: None, selection: None, fullscreen: None,
        }).unwrap();
        let scene = LvglScene::open(&mut transport, 73, "Panel").unwrap();
        let text = "é".repeat(200);
        {
            let surface = visual::LvglSurface::at(&app, &scene, &mut transport, 100, 50);
            assert_eq!(surface.font_text(&font, 110, 55, 0xffffff, &text, (100, 50, 3000, 40)).unwrap(), 1400);
        }
        let state = STATE.lock().unwrap();
        let labels: Vec<_> = state.as_ref().unwrap().requests.iter().filter_map(|bytes| match wire::decode_request(bytes).unwrap() {
            wire::Request::SceneLabelBox { bounds, text } => Some((bounds, text)),
            _ => None,
        }).collect();
        assert_eq!(labels.len(), 2);
        assert_eq!((labels[0].0.x, labels[1].0.x), (10, 899));
        assert_eq!((labels[0].1.len(), labels[1].1.len()), (254, 146));
        assert!(labels.iter().all(|(bounds, _)| bounds.font_size == wire::HATI_FONT | 14));
    }

    #[test]
    fn panel_uses_incremental_lvgl_groups_and_retries_pointer_busy() {
        let _guard = DRAW_TEST.lock().unwrap();
        *DRAW.lock().unwrap() = DrawState::default();
        *STATE.lock().unwrap() = Some(State { group_busy_once: true, ..State::default() });
        let mut api = live_api();
        api.get_interface = interface;
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
        let mut transport = DocumentTransport::new(&app, 9, 1, 5_000, PendingEvents {
            close: false, ui: VecDeque::new(), service_peer: 9, lvgl_peer: None, popup_scene: None,
            live_changed: false, wake_enabled: false, previews: gallery_preview::Previews::new(0),
            preview_changed: false, worker: None, camera_worker: None, gallery_notice: None,
            worker_exited: None, selection: None, fullscreen: None,
        }).unwrap();
        let grid = Grid::from_json(br#"[{"type":10,"title":"First","col":0,"row":0},{"type":10,"title":"Second","col":1,"row":0}]"#).unwrap();
        let mut renderer = render::Renderer::new();
        transport.draw_panel(&mut renderer, &app, Some(&grid), "Offline", 0, None, &visual::fallback(), None, None, None).unwrap();
        assert!(renderer.has_pending());
        assert_eq!(renderer.pending_wait_ms(), 50);
        transport.draw_panel(&mut renderer, &app, Some(&grid), "Offline", 0, None, &visual::fallback(), None, None, None).unwrap();
        assert!(!renderer.has_pending());
        assert_eq!(renderer.pending_wait_ms(), 0);
        let count = STATE.lock().unwrap().as_ref().unwrap().requests.len();
        transport.draw_panel(&mut renderer, &app, Some(&grid), "Offline", 0, None, &visual::fallback(), None, None, None).unwrap();
        assert_eq!(STATE.lock().unwrap().as_ref().unwrap().requests.len(), count);
        transport.draw_panel(&mut renderer, &app, Some(&grid), "Online", 0, None, &visual::fallback(), None, None, None).unwrap();
        let state = STATE.lock().unwrap();
        let requests: Vec<_> = state.as_ref().unwrap().requests.iter().map(|bytes| wire::decode_request(bytes).unwrap()).collect();
        assert_eq!(requests.iter().filter(|request| matches!(request, wire::Request::SceneGroupAbort)).count(), 1);
        let slots: Vec<_> = requests.iter().filter_map(|request| match request {
            wire::Request::SceneGroupBegin { slot, .. } => Some(*slot),
            _ => None,
        }).collect();
        assert_eq!(slots, [0, 0, 1, 35, 35]);
        assert_eq!(DRAW.lock().unwrap().rectangles.len(), 0, "Panel must not use native drawing");
    }

    #[test]
    fn loading_scene_uses_service_dimensions_instead_of_scaled_native_window() {
        unsafe extern "C" fn scaled_window(_: i32, _: i32, _: u32, _: u32, _: *const u8, _: u32) -> i32 {
            640 << 16 | 400
        }
        let _guard = DRAW_TEST.lock().unwrap();
        *DRAW.lock().unwrap() = DrawState::default();
        *STATE.lock().unwrap() = Some(State::default());
        let mut api = live_api();
        api.get_interface = interface;
        api.font.base.window = scaled_window;
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
        assert_eq!(app.fullscreen("HATi Panel").unwrap(), (640, 400));
        let mut transport = DocumentTransport::new(&app, 9, 1, 5_000, PendingEvents {
            close: false, ui: VecDeque::new(), service_peer: 9, lvgl_peer: None, popup_scene: None,
            live_changed: false, wake_enabled: false, previews: gallery_preview::Previews::new(0),
            preview_changed: false, worker: None, camera_worker: None, gallery_notice: None,
            worker_exited: None, selection: None, fullscreen: None,
        }).unwrap();
        assert_eq!(draw_loading_splash(&app, &mut transport).unwrap(), (1280, 800));
        let state = STATE.lock().unwrap();
        let requests: Vec<_> = state.as_ref().unwrap().requests.iter()
            .map(|bytes| wire::decode_request(bytes).unwrap()).collect();
        assert!(requests.iter().any(|request| matches!(request,
            wire::Request::SceneRect { x: 0, y: 0, width: 1280, height: 800, .. })),
            "Panel must fill the native LVGL scene, not its scaled OS splash window");
        assert!(DRAW.lock().unwrap().rectangles.is_empty());
        drop(state);

        *STATE.lock().unwrap() = Some(State { scene_size: Some((640, 400)), ..State::default() });
        assert_eq!(draw_loading_splash(&app, &mut transport).unwrap(), (640, 400));
        let state = STATE.lock().unwrap();
        assert!(state.as_ref().unwrap().requests.iter().any(|bytes| matches!(wire::decode_request(bytes),
            Ok(wire::Request::SceneRect { x: 0, y: 0, width: 640, height: 400, .. }))));
        drop(state);

        for error in [None, Some(Error::UNSUPPORTED.0)] {
            *STATE.lock().unwrap() = Some(State {
                scene_size: Some((0, 800)), scene_size_error: error, ..State::default()
            });
            assert_eq!(draw_loading_splash(&app, &mut transport), Err(if error.is_some() {
                Error::UNSUPPORTED
            } else { Error::INVALID }));
        }
    }

    #[test]
    fn startup_stages_the_folder_and_retries_busy_groups_before_presenting() {
        let _guard = DRAW_TEST.lock().unwrap();
        *DRAW.lock().unwrap() = DrawState::default();
        *STATE.lock().unwrap() = Some(State::default());
        let mut api = live_api();
        api.get_interface = interface;
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
        let mut transport = DocumentTransport::new(&app, 9, 1, 5_000, PendingEvents {
            close: false, ui: VecDeque::new(), service_peer: 9, lvgl_peer: None, popup_scene: None,
            live_changed: false, wake_enabled: false, previews: gallery_preview::Previews::new(0),
            preview_changed: false, worker: None, camera_worker: None, gallery_notice: None,
            worker_exited: None, selection: None, fullscreen: None,
        }).unwrap();
        draw_loading_splash(&app, &mut transport).unwrap();
        {
            let mut state = STATE.lock().unwrap();
            let state = state.as_mut().unwrap();
            state.group_busy_once = true;
            state.present_busy_once = true;
        }
        let grid = Grid::from_json(br#"[{"type":10,"title":"First","col":0,"row":0},{"type":10,"title":"Second","col":1,"row":0}]"#).unwrap();
        let mut renderer = render::Renderer::new();
        renderer.start_initial_panel((1280, 800));
        transport.draw_panel(&mut renderer, &app, Some(&grid), "Offline", 0, None, &visual::fallback(), None, None, None).unwrap();
        assert!(renderer.initial_panel_pending());
        assert_eq!(renderer.pending_wait_ms(), 50);
        transport.draw_panel(&mut renderer, &app, Some(&grid), "Offline", 0, None, &visual::fallback(), None, None, None).unwrap();
        assert!(renderer.has_pending());
        assert_eq!(renderer.pending_wait_ms(), 0);
        {
            let state = STATE.lock().unwrap();
            let requests: Vec<_> = state.as_ref().unwrap().requests.iter().map(|bytes| wire::decode_request(bytes).unwrap()).collect();
            assert!(requests.contains(&wire::Request::SceneBeginFrame));
            assert!(!requests.contains(&wire::Request::ScenePresentFrame));
            let slots: Vec<_> = requests.iter().filter_map(|request| match request {
                wire::Request::SceneGroupBegin { slot, .. } => Some(*slot),
                _ => None,
            }).collect();
            assert_eq!(slots, [0, 0], "second tile must wait until the next drawing turn");
            assert_eq!(requests.iter().filter(|request| **request == wire::Request::SceneGroupPresent).count(), 2);
        }
        transport.draw_panel(&mut renderer, &app, Some(&grid), "Offline", 0, None, &visual::fallback(), None, None, None).unwrap();
        assert!(renderer.initial_panel_pending());
        transport.draw_panel(&mut renderer, &app, Some(&grid), "Offline", 0, None, &visual::fallback(), None, None, None).unwrap();
        assert!(renderer.initial_panel_pending(), "busy frame presentation must be retried");
        assert_eq!(renderer.pending_wait_ms(), 50);
        transport.draw_panel(&mut renderer, &app, Some(&grid), "Offline", 0, None, &visual::fallback(), None, None, None).unwrap();
        assert!(!renderer.initial_panel_pending());
        assert!(!renderer.has_pending());
        let state = STATE.lock().unwrap();
        let requests: Vec<_> = state.as_ref().unwrap().requests.iter().map(|bytes| wire::decode_request(bytes).unwrap()).collect();
        let title = requests.iter().position(|request| matches!(request, wire::Request::SceneLabelBox { text: "HATi Panel", .. })).unwrap();
        let loading = requests.iter().position(|request| matches!(request, wire::Request::SceneLabelBox { text: "Loading...", .. })).unwrap();
        let first_tile = requests.iter().position(|request| matches!(request, wire::Request::SceneGroupBegin { slot: 0, .. })).unwrap();
        assert!(title < first_tile && loading < first_tile);
        let slots: Vec<_> = requests.iter().filter_map(|request| match request {
            wire::Request::SceneGroupBegin { slot, .. } => Some(*slot),
            _ => None,
        }).collect();
        assert_eq!(slots, [0, 0, 1, 35]);
        assert_eq!(requests.iter().filter(|request| **request == wire::Request::SceneBeginFrame).count(), 1);
        assert_eq!(requests.iter().filter(|request| **request == wire::Request::ScenePresentFrame).count(), 2);
    }

    #[test]
    fn startup_preserves_lvgl_focus_and_ignores_touches_until_panel_is_visible() {
        unsafe extern "C" fn no_window(_: i32, _: i32, _: u32, _: u32, _: *const u8, _: u32) -> i32 {
            Error::INVALID.0
        }
        let _guard = DRAW_TEST.lock().unwrap();
        *DRAW.lock().unwrap() = DrawState {
            script: vec![
                Event { kind: EVENT_BUTTON, value: button_base(0).unwrap(), ..Event::default() },
                Event { kind: EVENT_BUTTON, value: CLOSE_BUTTON, ..Event::default() },
            ],
            ..DrawState::default()
        };
        *STATE.lock().unwrap() = Some(State::default());
        let mut api = live_api();
        api.get_interface = interface;
        api.font.base.window = no_window;
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
        let mut transport = DocumentTransport::new(&app, 9, 1, 5_000, PendingEvents {
            close: false, ui: VecDeque::new(), service_peer: 9, lvgl_peer: None, popup_scene: None,
            live_changed: false, wake_enabled: false, previews: gallery_preview::Previews::new(0),
            preview_changed: false, worker: None, camera_worker: None, gallery_notice: None,
            worker_exited: None, selection: None, fullscreen: None,
        }).unwrap();
        draw_loading_splash(&app, &mut transport).unwrap();
        STATE.lock().unwrap().as_mut().unwrap().group_busy_once = true;
        let grid = Grid::from_json(br#"[{"type":7,"title":"Settings"}]"#).unwrap();
        browse_with_size(&app, &mut transport, grid, false, |_| false, (1280, 800), true).unwrap();
        let state = STATE.lock().unwrap();
        let requests: Vec<_> = state.as_ref().unwrap().requests.iter().map(|bytes| wire::decode_request(bytes).unwrap()).collect();
        assert!(requests.contains(&wire::Request::SceneBeginFrame));
        assert!(!requests.contains(&wire::Request::ScenePresentFrame));
        assert!(requests.contains(&wire::Request::SceneGroupPresent));
    }

    #[test]
    fn navigation_works_once_the_folder_is_presented() {
        let _guard = DRAW_TEST.lock().unwrap();
        *DRAW.lock().unwrap() = DrawState {
            script: vec![
                Event::default(), Event::default(),
                Event { kind: EVENT_BUTTON, value: button_base(0).unwrap(), ..Event::default() },
                Event::default(), Event::default(), Event::default(),
                Event { kind: EVENT_BUTTON, value: CLOSE_BUTTON, ..Event::default() },
            ],
            ..DrawState::default()
        };
        *STATE.lock().unwrap() = Some(State {
            documents: Some(Service::new(FolderMemory { protected: false, nested: false })),
            clear_busy_once: true,
            ..State::default()
        });
        let mut api = live_api();
        api.get_interface = interface;
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
        let mut transport = DocumentTransport::new(&app, 9, 1, 5_000, PendingEvents {
            close: false, ui: VecDeque::new(), service_peer: 9, lvgl_peer: None, popup_scene: None,
            live_changed: false, wake_enabled: false, previews: gallery_preview::Previews::new(0),
            preview_changed: false, worker: None, camera_worker: None, gallery_notice: None,
            worker_exited: None, selection: None, fullscreen: None,
        }).unwrap();
        draw_loading_splash(&app, &mut transport).unwrap();
        let grid = Grid::from_json(br#"[
            {"type":4,"title":"Next","navigate_target":1,"col":0,"row":0},
            {"type":10,"title":"Must not paint","col":1,"row":0}
        ]"#).unwrap();
        browse_with_size(&app, &mut transport, grid, false, |_| false, (1280, 800), true).unwrap();
        let state = STATE.lock().unwrap();
        let requests: Vec<_> = state.as_ref().unwrap().requests.iter()
            .map(|bytes| wire::decode_request(bytes).unwrap()).collect();
        assert!(requests.iter().any(|request| matches!(request,
            wire::Request::SceneLabel { text: "Child", .. })), "navigation must show the destination");
        let next = requests.iter().position(|request| matches!(request,
            wire::Request::SceneLabel { text: "Next", .. })).unwrap();
        let loading = requests.iter().enumerate().find(|(index, request)| *index > next && matches!(request,
            wire::Request::SceneLabelBox { text: "Loading...", .. })).map(|(index, _)| index)
            .expect("folder navigation must show the loading screen");
        let child = requests.iter().position(|request| matches!(request,
            wire::Request::SceneLabel { text: "Child", .. })).unwrap();
        assert!(loading < child);
        assert_eq!(requests.iter().filter(|request| **request == wire::Request::ScenePresentFrame).count(), 2);
        assert_eq!(requests.iter().filter(|request| **request == wire::Request::SceneClearReleased).count(), 2);
    }

    #[test]
    fn startup_ignores_navigation_for_an_unpresented_tile() {
        let _guard = DRAW_TEST.lock().unwrap();
        *DRAW.lock().unwrap() = DrawState {
            script: vec![
                Event { kind: EVENT_BUTTON, value: button_base(0).unwrap() + 1, ..Event::default() },
                Event { kind: EVENT_BUTTON, value: CLOSE_BUTTON, ..Event::default() },
            ],
            ..DrawState::default()
        };
        *STATE.lock().unwrap() = Some(State::default());
        let mut api = live_api();
        api.get_interface = interface;
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
        let mut transport = DocumentTransport::new(&app, 9, 1, 5_000, PendingEvents {
            close: false, ui: VecDeque::new(), service_peer: 9, lvgl_peer: None, popup_scene: None,
            live_changed: false, wake_enabled: false, previews: gallery_preview::Previews::new(0),
            preview_changed: false, worker: None, camera_worker: None, gallery_notice: None,
            worker_exited: None, selection: None, fullscreen: None,
        }).unwrap();
        draw_loading_splash(&app, &mut transport).unwrap();
        let grid = Grid::from_json(br#"[
            {"type":10,"title":"First","col":0,"row":0},
            {"type":4,"title":"Not yet visible","navigate_target":1,"col":1,"row":0}
        ]"#).unwrap();
        browse_with_size(&app, &mut transport, grid, false, |_| false, (1280, 800), true).unwrap();
        let state = STATE.lock().unwrap();
        let requests: Vec<_> = state.as_ref().unwrap().requests.iter()
            .map(|bytes| wire::decode_request(bytes).unwrap()).collect();
        assert!(requests.iter().any(|request| matches!(request,
            wire::Request::SceneLabel { text: "Not yet visible", .. })));
        assert_eq!(requests.iter().filter(|request| matches!(request,
            wire::Request::SceneLabelBox { text: "Loading...", .. })).count(), 1);
    }

    #[test]
    fn startup_paints_tiles_before_requesting_live_status() {
        let _guard = DRAW_TEST.lock().unwrap();
        *DRAW.lock().unwrap() = DrawState {
            script: vec![
                Event::default(), Event::default(), Event::default(),
                Event { kind: EVENT_BUTTON, value: CLOSE_BUTTON, ..Event::default() },
            ],
            ..DrawState::default()
        };
        let mut inbox = Inbox::default();
        inbox.clear().unwrap();
        *STATE.lock().unwrap() = Some(State { live_inbox: Some(inbox), ..State::default() });
        let mut api = live_api();
        api.get_interface = interface;
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
        let mut transport = DocumentTransport::new(&app, 9, 1, 5_000, PendingEvents {
            close: false, ui: VecDeque::new(), service_peer: 9, lvgl_peer: None, popup_scene: None,
            live_changed: false, wake_enabled: false, previews: gallery_preview::Previews::new(0),
            preview_changed: false, worker: None, camera_worker: None, gallery_notice: None,
            worker_exited: None, selection: None, fullscreen: None,
        }).unwrap();
        draw_loading_splash(&app, &mut transport).unwrap();
        let grid = Grid::from_json(br#"[
            {"type":10,"title":"First","entity_id":"sensor.first","col":0,"row":0},
            {"type":10,"title":"Second","entity_id":"sensor.second","col":1,"row":0}
        ]"#).unwrap();
        browse_with_size(&app, &mut transport, grid, true, |_| false, (1280, 800), true).unwrap();
        let state = STATE.lock().unwrap();
        let state = state.as_ref().unwrap();
        let second = state.requests.iter().position(|bytes| matches!(
            wire::decode_request(bytes), Ok(wire::Request::SceneLabel { text: "Second", .. })
        )).unwrap();
        let first_live_request = *state.live_requests_at.first().expect("live polling must resume");
        assert!(second < first_live_request, "tiles must paint before requesting live status");
    }

    #[test]
    fn startup_subscribes_and_displays_live_state_in_the_lvgl_scene() {
        let _guard = DRAW_TEST.lock().unwrap();
        *DRAW.lock().unwrap() = DrawState {
            script: [vec![Event::default(); 20], vec![
                Event { kind: EVENT_BUTTON, value: CLOSE_BUTTON, ..Event::default() },
            ]].concat(),
            ..DrawState::default()
        };
        *STATE.lock().unwrap() = Some(State { live_source: Some(LiveTransport::new()), ..State::default() });
        let mut api = live_api();
        api.get_interface = interface;
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
        let mut transport = DocumentTransport::new(&app, 9, 1, 5_000, PendingEvents {
            close: false, ui: VecDeque::new(), service_peer: 9, lvgl_peer: None, popup_scene: None,
            live_changed: false, wake_enabled: true, previews: gallery_preview::Previews::new(0),
            preview_changed: false, worker: None, camera_worker: None, gallery_notice: None,
            worker_exited: None, selection: None, fullscreen: None,
        }).unwrap();
        draw_loading_splash(&app, &mut transport).unwrap();
        let grid = Grid::from_json(br#"[{"type":1,"title":"Room","sensor_entity":"sensor.room"}]"#).unwrap();
        browse_with_size(&app, &mut transport, grid, true, |_| false, (1280, 800), true).unwrap();
        let state = STATE.lock().unwrap();
        assert!(state.as_ref().unwrap().requests.iter().any(|bytes| matches!(
            wire::decode_request(bytes), Ok(wire::Request::SceneLabel { text: "23", .. })
        )), "live entity state must appear after startup");
    }

    #[test]
    fn startup_finishes_when_native_redraw_remains_latched() {
        unsafe extern "C" fn latched_window(x: i32, y: i32, w: u32, h: u32, title: *const u8, len: u32) -> i32 {
            let mut state = STATE.lock().unwrap();
            let state = state.as_mut().unwrap();
            state.redraw_latched = state.window_calls == 0;
            state.window_calls += 1;
            unsafe { window(x, y, w, h, title, len) }
        }
        unsafe extern "C" fn latched_event(timeout: u32, out: *mut Event) -> i32 {
            {
                let mut state = STATE.lock().unwrap();
                let state = state.as_mut().unwrap();
                if state.redraw_latched {
                    state.redraw_events += 1;
                    let kind = if state.redraw_events > 30 { EVENT_BUTTON } else { EVENT_REDRAW };
                    unsafe { out.write(Event { kind, value: CLOSE_BUTTON, ..Event::default() }) };
                    return 0;
                }
            }
            unsafe { event(timeout, out) }
        }
        let _guard = DRAW_TEST.lock().unwrap();
        *DRAW.lock().unwrap() = DrawState {
            script: vec![Event { kind: EVENT_BUTTON, value: CLOSE_BUTTON, ..Event::default() }],
            ..DrawState::default()
        };
        *STATE.lock().unwrap() = Some(State::default());
        let mut api = live_api();
        api.get_interface = interface;
        api.font.base.window = latched_window;
        api.font.base.event = latched_event;
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
        draw_native_splash(&app).unwrap();
        let mut transport = DocumentTransport::new(&app, 9, 1, 5_000, PendingEvents {
            close: false, ui: VecDeque::new(), service_peer: 9, lvgl_peer: None, popup_scene: None,
            live_changed: false, wake_enabled: false, previews: gallery_preview::Previews::new(0),
            preview_changed: false, worker: None, camera_worker: None, gallery_notice: None,
            worker_exited: None, selection: None, fullscreen: None,
        }).unwrap();
        let size = draw_loading_splash(&app, &mut transport).unwrap();
        let grid = Grid::from_json(br#"[{"type":10,"title":"First","col":0,"row":0},{"type":10,"title":"Second","col":1,"row":0}]"#).unwrap();
        browse_with_size(&app, &mut transport, grid, false, |transport| transport.events().close, size, true).unwrap();
        let state = STATE.lock().unwrap();
        let state = state.as_ref().unwrap();
        let requests: Vec<_> = state.requests.iter().map(|bytes| wire::decode_request(bytes).unwrap()).collect();
        assert!(requests.contains(&wire::Request::SceneGroupPresent),
            "splash was never replaced after {} redraw events", state.redraw_events);
        assert_eq!(state.window_calls, 2, "native window must not be raised after LVGL opens");
        assert!(!state.redraw_latched, "startup redraw must be acknowledged");
    }

    #[test]
    fn startup_load_error_replaces_splash_without_raising_native_window() {
        unsafe extern "C" fn no_window(_: i32, _: i32, _: u32, _: u32, _: *const u8, _: u32) -> i32 {
            Error::INVALID.0
        }
        let _guard = DRAW_TEST.lock().unwrap();
        *DRAW.lock().unwrap() = DrawState {
            script: vec![Event { kind: EVENT_BUTTON, value: CLOSE_BUTTON, ..Event::default() }],
            ..DrawState::default()
        };
        *STATE.lock().unwrap() = Some(State::default());
        let mut api = live_api();
        api.get_interface = interface;
        api.font.base.window = no_window;
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
        let mut transport = DocumentTransport::new(&app, 9, 1, 5_000, PendingEvents {
            close: false, ui: VecDeque::new(), service_peer: 9, lvgl_peer: None, popup_scene: None,
            live_changed: false, wake_enabled: false, previews: gallery_preview::Previews::new(0),
            preview_changed: false, worker: None, camera_worker: None, gallery_notice: None,
            worker_exited: None, selection: None, fullscreen: None,
        }).unwrap();
        draw_loading_splash(&app, &mut transport).unwrap();
        let mut renderer = render::Renderer::with_size((1280, 800));
        wait_for_close_scene(&app, &mut transport, &mut renderer, "Could not load root grid; see log").unwrap();
        let state = STATE.lock().unwrap();
        assert!(state.as_ref().unwrap().requests.iter().any(|bytes| matches!(
            wire::decode_request(bytes).unwrap(),
            wire::Request::SceneLabel { text: "Could not load root grid; see log", .. }
        )));
    }

    #[test]
    fn startup_tile_aborts_on_render_error_and_close_does_not_present() {
        let _guard = DRAW_TEST.lock().unwrap();
        for close in [false, true] {
            *DRAW.lock().unwrap() = DrawState::default();
            *STATE.lock().unwrap() = Some(State::default());
            let mut api = live_api();
            api.get_interface = interface;
            let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
            let mut transport = DocumentTransport::new(&app, 9, 1, 5_000, PendingEvents {
                close: false, ui: VecDeque::new(), service_peer: 9, lvgl_peer: None, popup_scene: None,
                live_changed: false, wake_enabled: false, previews: gallery_preview::Previews::new(0),
                preview_changed: false, worker: None, camera_worker: None, gallery_notice: None,
                worker_exited: None, selection: None, fullscreen: None,
            }).unwrap();
            draw_loading_splash(&app, &mut transport).unwrap();
            {
                let mut state = STATE.lock().unwrap();
                let state = state.as_mut().unwrap();
                if close { state.close_on_group_begin = true; } else { state.group_error_once = Some(Error::INVALID); }
            }
            let grid = Grid::from_json(br#"[{"type":10,"title":"First"}]"#).unwrap();
            let mut renderer = render::Renderer::new();
            renderer.start_initial_panel((1280, 800));
            let result = transport.draw_panel(&mut renderer, &app, Some(&grid), "", 0, None, &visual::fallback(), None, None, None);
            assert_eq!(result, if close { Ok(()) } else { Err(Error::INVALID) });
            let state = STATE.lock().unwrap();
            let requests: Vec<_> = state.as_ref().unwrap().requests.iter().map(|bytes| wire::decode_request(bytes).unwrap()).collect();
            assert!(!requests.contains(&wire::Request::ScenePresentFrame));
            assert_eq!(requests.contains(&wire::Request::SceneGroupAbort), !close);
            assert_eq!(requests.contains(&wire::Request::SceneAbortFrame), !close);
            assert_eq!(requests.iter().filter(|request| **request == wire::Request::SceneGroupPresent).count(), usize::from(!close));
        }
    }

    #[test]
    fn panel_and_settings_share_one_session_and_restore_panel() {
        let _guard = DRAW_TEST.lock().unwrap();
        *DRAW.lock().unwrap() = DrawState::default();
        *STATE.lock().unwrap() = Some(State::default());
        let mut api = live_api();
        api.get_interface = interface;
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
        let mut transport = DocumentTransport::new(&app, 9, 1, 5_000, PendingEvents {
            close: false, ui: VecDeque::new(), service_peer: 9, lvgl_peer: None, popup_scene: None,
            live_changed: false, wake_enabled: false, previews: gallery_preview::Previews::new(0),
            preview_changed: false, worker: None, camera_worker: None, gallery_notice: None,
            worker_exited: None, selection: None, fullscreen: None,
        }).unwrap();
        let grid = Grid::from_json(br#"[{"type":10,"title":"Home"}]"#).unwrap();
        let mut renderer = render::Renderer::new();
        transport.draw_panel(&mut renderer, &app, Some(&grid), "", 0, None, &visual::fallback(), None, None, None).unwrap();
        let mut popup = settings::Popup::new(&app, None).unwrap();
        transport.draw_settings(&app, &mut popup, (1280, 800), "", settings_button_base(1).unwrap()).unwrap();
        {
            let state = STATE.lock().unwrap();
            let requests: Vec<_> = state.as_ref().unwrap().requests.iter().map(|bytes| wire::decode_request(bytes).unwrap()).collect();
            assert_eq!(requests.iter().filter(|request| matches!(request, wire::Request::OpenScene { .. })).count(), 1);
            assert!(requests.iter().any(|request| matches!(request, wire::Request::ScenePresentFrame)));
        }
        let presents_before_restore = STATE.lock().unwrap().as_ref().unwrap().requests.iter()
            .filter(|request| matches!(wire::decode_request(request).unwrap(), wire::Request::ScenePresentFrame))
            .count();
        transport.close_popup_scene(&app).unwrap();
        renderer.restore_cached_panel((1280, 800));
        for _ in 0..4 {
            transport.draw_panel(&mut renderer, &app, Some(&grid), "", 2, None, &visual::fallback(), None, None, None).unwrap();
            if !renderer.has_pending() { break; }
        }
        assert!(!renderer.has_pending());
        let state = STATE.lock().unwrap();
        let requests: Vec<_> = state.as_ref().unwrap().requests.iter().map(|bytes| wire::decode_request(bytes).unwrap()).collect();
        assert_eq!(requests.iter().filter(|request| matches!(request, wire::Request::OpenScene { .. })).count(), 2);
        assert!(requests.iter().any(|request| matches!(request, wire::Request::SceneButton { id, .. } if *id == button_base(2).unwrap())));
        assert_eq!(
            requests.iter().filter(|request| matches!(request, wire::Request::ScenePresentFrame)).count(),
            presents_before_restore + 1,
            "restoring cached panel state must use exactly one LVGL flush",
        );
    }

    #[test]
    fn admin_pin_keypad_is_rendered_in_the_shared_scene_without_digits() {
        let _guard = DRAW_TEST.lock().unwrap();
        *DRAW.lock().unwrap() = DrawState::default();
        *DEVICE_STATE.lock().unwrap() = DeviceState::default();
        *STATE.lock().unwrap() = Some(State::default());
        let mut api = live_api();
        api.get_interface = interface;
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
        let device = app.device().unwrap();
        let mut transport = DocumentTransport::new(&app, 9, 1, 5_000, PendingEvents {
            close: false, ui: VecDeque::new(), service_peer: 9, lvgl_peer: None, popup_scene: None,
            live_changed: false, wake_enabled: false, previews: gallery_preview::Previews::new(0),
            preview_changed: false, worker: None, camera_worker: None, gallery_notice: None,
            worker_exited: None, selection: None, fullscreen: None,
        }).unwrap();
        let mut popup = settings::Popup::new(&app, Some(&device)).unwrap();
        let base = settings_button_base(1).unwrap();
        popup.action(&app, Some(&device), settings::ADMIN_PIN).unwrap();
        for digit in [0, 1, 2, 3] { popup.action(&app, Some(&device), 13 + digit).unwrap(); }
        transport.draw_settings(&app, &mut popup, (640, 360), "", base).unwrap();
        let state = STATE.lock().unwrap();
        let requests: Vec<_> = state.as_ref().unwrap().requests.iter().map(|bytes| wire::decode_request(bytes).unwrap()).collect();
        assert!(requests.iter().any(|request| matches!(request, wire::Request::SceneLabel { text: "****", .. })));
        assert!(!requests.iter().any(|request| matches!(request, wire::Request::SceneLabel { text: "0123", .. })));
        assert!(requests.iter().any(|request| matches!(request, wire::Request::SceneButton { text: "OK", .. })));
        for request in requests {
            if let wire::Request::SceneButton { x, y, width, height, .. } = request {
                assert!(x >= 0 && y >= 0 && i32::from(x) + i32::from(width) <= 640 && i32::from(y) + i32::from(height) <= 360);
            }
        }
    }

    #[test]
    fn panel_acknowledges_latched_redraw_and_restores_every_tile_after_dart() {
        unsafe extern "C" fn launch(_: *const u8, _: u32, _: *const u8, _: u32) -> i32 {
            if STATE.lock().unwrap().as_ref().unwrap().dart_launch_fails { Error::NOT_FOUND.0 } else { 42 }
        }
        unsafe extern "C" fn status(_: u32) -> i32 { 1 }
        unsafe extern "C" fn layer(foreground: u32) -> i32 {
            if foreground == 1 {
                STATE.lock().unwrap().as_mut().unwrap().redraw_latched = true;
            }
            0
        }
        static PROCESS: esp32os_app::raw::ProcessV1 = esp32os_app::raw::ProcessV1 {
            version: 1, struct_size: core::mem::size_of::<esp32os_app::raw::ProcessV1>() as u32,
            launch, status, window_layer: layer,
        };
        unsafe extern "C" fn dart_interface(id: u32, version: u32, out: *mut *const c_void) -> i32 {
            if id == esp32os_app::CAP_PROCESS && version == 1 {
                unsafe { out.write(core::ptr::from_ref(&PROCESS).cast()) };
                0
            } else {
                unsafe { interface(id, version, out) }
            }
        }
        unsafe extern "C" fn latched_window(x: i32, y: i32, w: u32, h: u32, title: *const u8, len: u32) -> i32 {
            STATE.lock().unwrap().as_mut().unwrap().redraw_latched = false;
            unsafe { window(x, y, w, h, title, len) }
        }
        unsafe extern "C" fn latched_event(timeout: u32, out: *mut Event) -> i32 {
            {
                let mut state = STATE.lock().unwrap();
                let state = state.as_mut().unwrap();
                if state.redraw_latched {
                    state.redraw_events += 1;
                    let kind = if state.redraw_events > 30 { EVENT_BUTTON } else { EVENT_REDRAW };
                    unsafe { out.write(Event { kind, value: CLOSE_BUTTON, ..Event::default() }) };
                    return 0;
                }
            }
            unsafe { event(timeout, out) }
        }
        let _guard = DRAW_TEST.lock().unwrap();
        for dart_launch_fails in [false, true] {
            *DRAW.lock().unwrap() = DrawState {
                script: vec![
                    Event { kind: EVENT_BUTTON, value: button_base(0).unwrap(), ..Event::default() },
                    Event::default(), Event::default(),
                    Event { kind: EVENT_BUTTON, value: CLOSE_BUTTON, ..Event::default() },
                ],
                ..DrawState::default()
            };
            *STATE.lock().unwrap() = Some(State { dart_launch_fails, ..State::default() });
            let mut api = live_api();
            api.get_interface = dart_interface;
            api.font.base.window = latched_window;
            api.font.base.event = latched_event;
            let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
            let mut transport = DocumentTransport::new(&app, 9, 1, 5_000, PendingEvents {
                close: false, ui: VecDeque::new(), service_peer: 9, lvgl_peer: None, popup_scene: None,
                live_changed: false, wake_enabled: false, previews: gallery_preview::Previews::new(0),
                preview_changed: false, worker: None, camera_worker: None, gallery_notice: None,
                worker_exited: None, selection: None, fullscreen: None,
            }).unwrap();
            let grid = Grid::from_json(br#"[
                {"type":20,"title":"Darts","col":0,"row":0},
                {"type":10,"title":"Home","col":1,"row":0},
                {"type":7,"title":"Settings","col":6,"row":0}
            ]"#).unwrap();
            browse(&app, &mut transport, grid, false, |_| false).unwrap();
            let state = STATE.lock().unwrap();
            let state = state.as_ref().unwrap();
            let requests: Vec<_> = state.requests.iter().map(|bytes| wire::decode_request(bytes).unwrap()).collect();
            let clear = requests.iter().rposition(|request| matches!(request, wire::Request::SceneClearReleased)).unwrap();
            let slots: Vec<_> = requests[clear..].iter().filter_map(|request| match request {
                wire::Request::SceneGroupBegin { slot, .. } => Some(*slot),
                _ => None,
            }).collect();
            assert!(slots.contains(&0) && slots.contains(&1) && slots.contains(&2), "restored slots: {slots:?}");
            assert!(!state.redraw_latched, "the native redraw request remained unacknowledged");
            assert!(!state.restore_scene_before_ack, "LVGL scene was opened before native redraw acknowledgement");
        }
    }

    #[test]
    fn panel_preview_updates_only_its_lvgl_tile_group() {
        use hati_core::gallery_frame::{self, Frame, Request};
        let _guard = DRAW_TEST.lock().unwrap();
        *DRAW.lock().unwrap() = DrawState::default();
        *STATE.lock().unwrap() = Some(State::default());
        let mut api = live_api();
        api.get_interface = interface;
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
        let mut previews = gallery_preview::Previews::new(8);
        previews.register(7, 0, 1, (2, 1), 8).unwrap();
        let mut transport = DocumentTransport::new(&app, 9, 1, 5_000, PendingEvents {
            close: false, ui: VecDeque::new(), service_peer: 9, lvgl_peer: None, popup_scene: None,
            live_changed: false, wake_enabled: false, previews,
            preview_changed: false, worker: None, camera_worker: None, gallery_notice: None,
            worker_exited: None, selection: None, fullscreen: None,
        }).unwrap();
        let data = serde_json::json!([
            {"type":gallery::TILE_GALLERY,"col":0,"row":0},
            {"type":10,"title":"Unchanged","col":1,"row":0}
        ]);
        let grid = Grid::from_json(data.to_string().as_bytes()).unwrap();
        let mut renderer = render::Renderer::new();
        transport.draw_panel(&mut renderer, &app, Some(&grid), "", 0, None, &visual::fallback(), None, None, None).unwrap();
        let before = STATE.lock().unwrap().as_ref().unwrap().requests.len();
        let frame = Frame { generation: 1, sequence: 1, width: 2, height: 1 };
        for request in [Request::Begin(frame), Request::Write { frame, offset: 0, data: &[0, 0xf8, 0xe0, 7] }, Request::Publish(frame)] {
            let mut bytes = [0; 128];
            let len = gallery_frame::encode(&request, &mut bytes).unwrap();
            transport.events_mut().previews.receive(7, &bytes[..len]).unwrap();
        }
        transport.draw_panel(&mut renderer, &app, Some(&grid), "", 0, None, &visual::fallback(), None, None, None).unwrap();
        let state = STATE.lock().unwrap();
        let requests: Vec<_> = state.as_ref().unwrap().requests[before..].iter().map(|bytes| wire::decode_request(bytes).unwrap()).collect();
        let slots: Vec<_> = requests.iter().filter_map(|request| match request {
            wire::Request::SceneGroupBegin { slot, .. } => Some(*slot),
            _ => None,
        }).collect();
        assert_eq!(slots, [0]);
        assert!(requests.iter().any(|request| matches!(request, wire::Request::ImageBeginSlot { slot: 0, .. })));
        assert!(requests.iter().any(|request| matches!(request, wire::Request::ImageCommit)));
        assert!(requests.iter().any(|request| matches!(request, wire::Request::SceneGroupPresent)));
        assert!(DRAW.lock().unwrap().images.is_empty());
    }

    #[test]
    fn panel_updates_only_the_battery_tile_and_handles_lvgl_close() {
        let _guard = DRAW_TEST.lock().unwrap();
        *DRAW.lock().unwrap() = DrawState::default();
        *STATE.lock().unwrap() = Some(State::default());
        let mut api = live_api();
        api.get_interface = interface;
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
        let mut transport = DocumentTransport::new(&app, 9, 1, 5_000, PendingEvents {
            close: false, ui: VecDeque::new(), service_peer: 9, lvgl_peer: None, popup_scene: None,
            live_changed: false, wake_enabled: false, previews: gallery_preview::Previews::new(0),
            preview_changed: false, worker: None, camera_worker: None, gallery_notice: None,
            worker_exited: None, selection: None, fullscreen: None,
        }).unwrap();
        let grid = Grid::from_json(br#"[{"type":7,"col":0,"row":0},{"type":10,"col":1,"row":0}]"#).unwrap();
        let mut renderer = render::Renderer::new();
        transport.draw_panel(&mut renderer, &app, Some(&grid), "", 0, None, &visual::fallback(), Some(50), None, None).unwrap();
        let before = STATE.lock().unwrap().as_ref().unwrap().requests.len();
        transport.draw_panel(&mut renderer, &app, Some(&grid), "", 0, None, &visual::fallback(), Some(51), None, None).unwrap();
        {
            let state = STATE.lock().unwrap();
            let slots: Vec<_> = state.as_ref().unwrap().requests[before..].iter()
                .filter_map(|bytes| match wire::decode_request(bytes).unwrap() {
                    wire::Request::SceneGroupBegin { slot, .. } => Some(slot),
                    _ => None,
                }).collect();
            assert_eq!(slots, [0]);
        }
        let mut bytes = [0; 5];
        let event = wire::encode_event(&mut bytes, wire::ServiceEvent::Closed).unwrap().to_vec();
        STATE.lock().unwrap().as_mut().unwrap().queue.push_back((IpcMessage {
            kind: esp32os_app::IPC_EVENT, peer: 73, request_id: 0, status: 0, length: event.len() as u32,
        }, event));
        assert!(!transport.poll_previews(&app).unwrap());
        assert!(transport.events().close);
    }

    #[test]
    fn panel_event_loop_routes_lvgl_clicks_to_settings() {
        let _guard = DRAW_TEST.lock().unwrap();
        *DRAW.lock().unwrap() = DrawState::default();
        *STATE.lock().unwrap() = Some(State { click_after_present: Some(button_base(0).unwrap()), ..State::default() });
        let mut api = live_api();
        api.get_interface = interface;
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
        let mut transport = DocumentTransport::new(&app, 9, 1, 5_000, PendingEvents {
            close: false, ui: VecDeque::new(), service_peer: 9, lvgl_peer: None, popup_scene: None,
            live_changed: false, wake_enabled: false, previews: gallery_preview::Previews::new(0),
            preview_changed: false, worker: None, camera_worker: None, gallery_notice: None,
            worker_exited: None, selection: None, fullscreen: None,
        }).unwrap();
        let grid = Grid::from_json(br#"[{"type":7,"col":0,"row":0}]"#).unwrap();
        browse(&app, &mut transport, grid, false, |transport| transport.events().close).unwrap();
        let state = STATE.lock().unwrap();
        let requests: Vec<_> = state.as_ref().unwrap().requests.iter().map(|bytes| wire::decode_request(bytes).unwrap()).collect();
        assert!(requests.iter().any(|request| matches!(request, wire::Request::ScenePresentFrame)));
        assert_eq!(requests.iter().filter(|request| matches!(request, wire::Request::OpenScene { .. })).count(), 1);
        assert!(DRAW.lock().unwrap().rectangles.is_empty());
    }

    #[test]
    fn panel_live_entity_changes_rebuild_only_its_lvgl_tile() {
        let _guard = DRAW_TEST.lock().unwrap();
        *DRAW.lock().unwrap() = DrawState::default();
        *STATE.lock().unwrap() = Some(State::default());
        let mut api = live_api();
        api.get_interface = interface;
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
        let mut transport = DocumentTransport::new(&app, 9, 1, 5_000, PendingEvents {
            close: false, ui: VecDeque::new(), service_peer: 9, lvgl_peer: None, popup_scene: None,
            live_changed: false, wake_enabled: false, previews: gallery_preview::Previews::new(0),
            preview_changed: false, worker: None, camera_worker: None, gallery_notice: None,
            worker_exited: None, selection: None, fullscreen: None,
        }).unwrap();
        let grid = Grid::from_json(br#"[{"type":1,"sensor_entity":"sensor.room","col":0,"row":0},{"type":10,"title":"Other","col":1,"row":0}]"#).unwrap();
        let mut source = LiveTransport::new();
        let mut driver = EntityDriver::new(1, 30_000_000_000).unwrap();
        driver.reconcile(&mut source, &[String::from("sensor.room")], &mut || 0).unwrap();
        let mut renderer = render::Renderer::new();
        transport.draw_panel(&mut renderer, &app, Some(&grid), "", 0, Some(&driver), &visual::fallback(), None, None, None).unwrap();
        driver.poll(&mut source, &mut || 0).unwrap();
        let before = STATE.lock().unwrap().as_ref().unwrap().requests.len();
        driver.poll(&mut source, &mut || 0).unwrap();
        transport.draw_panel(&mut renderer, &app, Some(&grid), "", 0, Some(&driver), &visual::fallback(), None, None, None).unwrap();
        let state = STATE.lock().unwrap();
        let requests: Vec<_> = state.as_ref().unwrap().requests[before..].iter().map(|bytes| wire::decode_request(bytes).unwrap()).collect();
        let slots: Vec<_> = requests.iter().filter_map(|request| match request {
            wire::Request::SceneGroupBegin { slot, .. } => Some(*slot),
            _ => None,
        }).collect();
        assert_eq!(slots, [0]);
        assert!(requests.iter().any(|request| matches!(request, wire::Request::SceneLabel { text: "23", .. })));
    }

    #[test]
    fn panel_closes_cleanly_during_group_exchange() {
        let _guard = DRAW_TEST.lock().unwrap();
        *DRAW.lock().unwrap() = DrawState::default();
        *STATE.lock().unwrap() = Some(State { close_on_group_begin: true, ..State::default() });
        let mut api = live_api();
        api.get_interface = interface;
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
        let mut transport = DocumentTransport::new(&app, 9, 1, 5_000, PendingEvents {
            close: false, ui: VecDeque::new(), service_peer: 9, lvgl_peer: None, popup_scene: None,
            live_changed: false, wake_enabled: false, previews: gallery_preview::Previews::new(0),
            preview_changed: false, worker: None, camera_worker: None, gallery_notice: None,
            worker_exited: None, selection: None, fullscreen: None,
        }).unwrap();
        let grid = Grid::from_json(br#"[{"type":10,"title":"Home"}]"#).unwrap();
        let mut renderer = render::Renderer::new();
        transport.draw_panel(&mut renderer, &app, Some(&grid), "", 0, None, &visual::fallback(), None, None, None).unwrap();
        assert!(transport.events().close);
        transport.close_popup_scene(&app).unwrap();
        let state = STATE.lock().unwrap();
        let requests: Vec<_> = state.as_ref().unwrap().requests.iter().map(|bytes| wire::decode_request(bytes).unwrap()).collect();
        assert!(!requests.iter().any(|request| matches!(request, wire::Request::SceneGroupAbort | wire::Request::Close)));
    }

    #[test]
    fn settings_uses_shared_scene_and_closes_it_on_return() {
        let _guard = DRAW_TEST.lock().unwrap();
        *DRAW.lock().unwrap() = DrawState::default();
        *STATE.lock().unwrap() = Some(State { present_busy_once: true, ..State::default() });
        let mut api = live_api();
        api.get_interface = interface;
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
        let mut transport = DocumentTransport::new(&app, 9, 1, 5_000, PendingEvents {
            close: false, ui: VecDeque::new(), service_peer: 9, lvgl_peer: None, popup_scene: None,
            live_changed: false, wake_enabled: false, previews: gallery_preview::Previews::new(0),
            preview_changed: false, worker: None, camera_worker: None, gallery_notice: None,
            worker_exited: None, selection: None, fullscreen: None,
        }).unwrap();
        let mut popup = settings::Popup::new(&app, None).unwrap();
        assert_eq!(transport.draw_settings(&app, &mut popup, (640, 360), "Offline", 200), Err(Error::BUSY));
        transport.draw_settings(&app, &mut popup, (640, 360), "Offline", 200).unwrap();
        let before = STATE.lock().unwrap().as_ref().unwrap().requests.len();
        transport.draw_settings(&app, &mut popup, (640, 360), "Offline", 200).unwrap();
        assert_eq!(STATE.lock().unwrap().as_ref().unwrap().requests.len(), before);
        assert!(matches!(popup.action(&app, None, settings::REBOOT), Ok(settings::Action::Stay)));
        transport.draw_settings(&app, &mut popup, (640, 360), "Offline", 200).unwrap();
        popup.action(&app, None, settings::BRIGHTNESS_UP).unwrap();
        transport.draw_settings(&app, &mut popup, (640, 360), "Offline", 200).unwrap();
        let mut click = [0; 5];
        let click = wire::encode_event(&mut click, wire::ServiceEvent::Click(200)).unwrap();
        transport.events_mut().ipc(
            IpcMessage { kind: esp32os_app::IPC_EVENT, peer: 73, length: click.len() as u32, ..IpcMessage::default() },
            click,
        ).unwrap();
        assert_eq!(transport.next_ui_event(&app, 0).unwrap().value, 200);
        transport.close_popup_scene(&app).unwrap();
        let state = STATE.lock().unwrap();
        let state = state.as_ref().unwrap();
        let requests: Vec<_> = state.requests.iter().map(|request| wire::decode_request(request).unwrap()).collect();
        assert!(matches!(requests.first(), Some(wire::Request::OpenScene { title: "Settings" })));
        assert!(requests.iter().any(|request| matches!(request, wire::Request::SceneAbortFrame)));
        assert!(requests.iter().filter(|request| matches!(request, wire::Request::ScenePresentFrame)).count() >= 2);
        assert!(requests.iter().any(|request| matches!(request, wire::Request::SceneLabel { text: "Home Assistant: Offline", .. })));
        assert!(requests.iter().any(|request| matches!(request, wire::Request::SceneButton { id: 200, text: "Back", .. })));
        assert!(requests.iter().any(|request| matches!(request, wire::Request::SceneButton { id: 207, text: "Return to OS", .. })));
        assert!(!requests.iter().any(|request| matches!(request, wire::Request::SceneLabel { text: "Screen too small", .. })));
        for request in &requests {
            if let wire::Request::SceneButton { x, y, width, height, .. } = request {
                assert!(*x >= 0 && *y >= 0 && i32::from(*x) + i32::from(*width) <= 640 && i32::from(*y) + i32::from(*height) <= 360);
            }
        }
        let reboot_buttons: Vec<_> = requests.iter().filter_map(|request| match request {
            wire::Request::SceneButton { id: 205, color, text, .. } => Some((*text, *color)),
            _ => None,
        }).collect();
        assert_eq!(reboot_buttons, [
            ("Reboot", 0x536579), ("Reboot", 0x536579),
            ("Confirm reboot", 0xA83232), ("Reboot", 0x536579),
        ]);
        assert_eq!(requests.last(), Some(&wire::Request::Close));
        assert!(!state.watched);
    }

    #[test]
    fn settings_brightness_label_does_not_overlap_status_lines() {
        let _guard = DRAW_TEST.lock().unwrap();
        *DRAW.lock().unwrap() = DrawState::default();
        *DEVICE_STATE.lock().unwrap() = DeviceState { brightness: 8, timeout: 120, ..DeviceState::default() };
        let mut api = live_api();
        api.get_interface = interface;
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
        let device = app.device().unwrap();
        for size in [(1280, 800), (640, 360)] {
            *STATE.lock().unwrap() = Some(State::default());
            let mut transport = DocumentTransport::new(&app, 9, 1, 5_000, PendingEvents {
                close: false, ui: VecDeque::new(), service_peer: 9, lvgl_peer: None, popup_scene: None,
                live_changed: false, wake_enabled: false, previews: gallery_preview::Previews::new(0),
                preview_changed: false, worker: None, camera_worker: None, gallery_notice: None,
                worker_exited: None, selection: None, fullscreen: None,
            }).unwrap();
            let mut popup = settings::Popup::new(&app, Some(&device)).unwrap();
            transport.draw_settings(&app, &mut popup, size, "Home Assistant live state connected", 200).unwrap();
            let state = STATE.lock().unwrap();
            let requests = &state.as_ref().unwrap().requests;
            let labels: Vec<_> = requests.iter().filter_map(|bytes| match wire::decode_request(bytes).unwrap() {
                wire::Request::SceneLabel { x, y, text, .. } => Some((x, y, text)),
                _ => None,
            }).collect();
            let &(x, y, _) = labels.iter().find(|(_, _, text)| text.starts_with("Brightness:"))
                .expect("brightness label");
            let overlaps: Vec<_> = labels.iter().filter(|(other_x, other_y, text)|
                *other_x == x && !text.starts_with("Brightness:") && (i32::from(*other_y) - i32::from(y)).abs() < 16
            ).collect();
            assert!(overlaps.is_empty(), "{size:?}: brightness overlaps {overlaps:?}; labels: {labels:?}");
        }
    }

    #[test]
    fn wled_popup_renders_in_shared_scene() {
        let _guard = DRAW_TEST.lock().unwrap();
        *DRAW.lock().unwrap() = DrawState::default();
        *STATE.lock().unwrap() = Some(State::default());
        let mut api = live_api();
        api.get_interface = interface;
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
        let mut transport = DocumentTransport::new(&app, 9, 1, 5_000, PendingEvents {
            close: false, ui: VecDeque::new(), service_peer: 9, lvgl_peer: None, popup_scene: None,
            live_changed: false, wake_enabled: false, previews: gallery_preview::Previews::new(0),
            preview_changed: false, worker: None, camera_worker: None, gallery_notice: None,
            worker_exited: None, selection: None, fullscreen: None,
        }).unwrap();
        let mut popup = wled::Popup::new(0, &serde_json::json!({"title":"Desk light"}));
        let preset = EntityState {
            entity_id: "select.desk_preset".into(),
            state: "Boot".into(),
            detail: Some(hati_core::ha::EntityDetail::Select {
                options: vec!["Boot".into(), "Relax".into(), "Party".into()],
            }),
            unit: None,
            brightness: None,
            color_temperature: None,
            rgb: None,
            climate: None,
        };
        transport.draw_wled(
            &app,
            &mut popup,
            (1280, 800),
            &visual::fallback(),
            None,
            Some(&preset),
            TILE_BUTTON_BASE,
        ).unwrap();
        assert_eq!(popup.action(wled::PRESET, None, Some(&preset)), wled::Action::Stay);
        transport.draw_wled(
            &app,
            &mut popup,
            (1280, 800),
            &visual::fallback(),
            None,
            Some(&preset),
            TILE_BUTTON_BASE,
        ).unwrap();
        transport.close_popup_scene(&app).unwrap();

        let state = STATE.lock().unwrap();
        let requests: Vec<_> = state.as_ref().unwrap().requests.iter()
            .map(|request| wire::decode_request(request).unwrap()).collect();
        assert!(matches!(requests.first(), Some(wire::Request::OpenScene { title: "WLED" })));
        assert!(requests.iter().any(|request| matches!(request, wire::Request::ScenePresentFrame)));
        assert!(requests.iter().any(|request| matches!(
            request,
            wire::Request::SceneButton { id, .. } if *id == TILE_BUTTON_BASE + wled::POWER
        )));
        assert!(requests.iter().any(|request| matches!(request, wire::Request::SceneFeedback {
            kind: hati_ipc::FEEDBACK_RECT, ..
        })));
        assert!(requests.iter().any(|request| matches!(
            request,
            wire::Request::SceneButton { id, .. }
                if *id == TILE_BUTTON_BASE + wled::PRESET_OPTION_START + 2
        )));
        assert_eq!(requests.last(), Some(&wire::Request::Close));
    }
}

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
        if request[1] == 3 {
            self.chunks += 1;
        }
        match document_dispatch::dispatch(&mut self.service, 1, 0, request, response) {
            Ok(length) => Ok(length),
            Err(Fault::Service { op, error: hati_core::document_service::Error::NotFound }) => {
                Ok(document_wire::encode_response(response, op, Error::NOT_FOUND.0, &[]).unwrap())
            }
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
        close: false,
        ui: VecDeque::new(),
        service_peer: 9,
        lvgl_peer: None,
        popup_scene: None,
        live_changed: false,
        wake_enabled: false,
        previews: gallery_preview::Previews::new(0),
        preview_changed: false,
        worker: None,
        camera_worker: None,
        gallery_notice: None,
        worker_exited: None,
        selection: None,
        fullscreen: None,
    };
    let event = Event { kind: EVENT_BUTTON, value: CLOSE_BUTTON, ..Event::default() };
    assert_eq!(events.ui(event), Err(Error::CANCELLED));
    assert!(events.close);
}

#[test]
fn desktop_preserves_ui_events_and_authenticates_live_notifications() {
    let mut events = PendingEvents {
        close: false,
        ui: VecDeque::new(),
        service_peer: 9,
        lvgl_peer: None,
        popup_scene: None,
        live_changed: false,
        wake_enabled: true,
        previews: gallery_preview::Previews::new(0),
        preview_changed: false,
        worker: None,
        camera_worker: None,
        gallery_notice: None,
        worker_exited: None,
        selection: None,
        fullscreen: None,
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
    events.lvgl_peer = Some(73);
    let click = [1, 0, 1, 0, 0];
    let message = IpcMessage { kind: esp32os_app::IPC_EVENT, peer: 73, length: 5, ..IpcMessage::default() };
    events.ipc(message, &click).unwrap();
    assert_eq!(events.ui.pop_back().unwrap().value, TILE_BUTTON_BASE);
    let exit = IpcMessage { kind: esp32os_app::IPC_PEER_EXIT, peer: 73, ..IpcMessage::default() };
    assert_eq!(events.ipc(exit, &[]), Err(Error::PEER_GONE));
    events.ui.clear();
    for (phase,x,buttons) in [(1,10,1),(2,20,1),(2,30,1),(3,30,0)] {
        let event = esp32os_lvgl_protocol::ServiceEvent::Pointer {
            phase: match phase {
                1 => hati_ipc::PointerPhase::Press, 2 => hati_ipc::PointerPhase::Move,
                _ => hati_ipc::PointerPhase::Release,
            }, x, y:80, buttons,
        };
        let mut bytes = [0; esp32os_lvgl_protocol::MAX_EVENT_BYTES];
        let frame = esp32os_lvgl_protocol::encode_event(&mut bytes,event).unwrap();
        events.ipc(IpcMessage { length:frame.len() as u32, ..message }, frame).unwrap();
    }
    assert_eq!(events.ui.iter().map(|event| (event.value,event.x)).collect::<Vec<_>>(), [(1,10),(2,30),(3,30)]);
}

mod pending_ui_exchange {
    use super::*;
    use core::sync::atomic::{AtomicUsize, Ordering};
    use esp32os_app::raw::{ClockV2, IpcV1};

    static RECEIVES: AtomicUsize = AtomicUsize::new(0);
    unsafe extern "C" fn sleep(_: u32) -> i32 {
        0
    }
    static CLOCK: ClockV2 = ClockV2 {
        version: 2,
        struct_size: core::mem::size_of::<ClockV2>() as u32,
        monotonic_ns: live_monotonic_ns,
        sleep_ms: sleep,
    };
    unsafe extern "C" fn publish(_: *const u8, _: u32, _: u32) -> i32 {
        0
    }
    unsafe extern "C" fn unpublish() -> i32 {
        0
    }
    unsafe extern "C" fn discover(_: *const u8, _: u32, _: u32, _: *mut u32) -> i32 {
        Error::UNSUPPORTED.0
    }
    unsafe extern "C" fn request(_: u32, _: u32, _: u32, _: *const u8, _: u32) -> i32 {
        0
    }
    unsafe extern "C" fn reply(_: u32, _: u32, _: *const u8, _: u32) -> i32 {
        0
    }
    unsafe extern "C" fn send(_: u32, _: *const u8, _: u32) -> i32 {
        0
    }
    unsafe extern "C" fn receive(out: *mut IpcMessage, _: *mut u8, _: u32) -> i32 {
        if RECEIVES.fetch_add(1, Ordering::SeqCst) == 0 {
            return Error::EMPTY.0;
        }
        unsafe {
            out.write(IpcMessage { kind: esp32os_app::IPC_REPLY, peer: 9, request_id: 1, ..IpcMessage::default() });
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
        event: send,
        receive,
        cancel,
    };
    unsafe extern "C" fn interface(id: u32, version: u32, out: *mut *const c_void) -> i32 {
        let value = match (id, version) {
            (esp32os_app::CAP_IPC, 1) => core::ptr::from_ref(&IPC).cast(),
            (esp32os_app::CAP_CLOCK, 2) => core::ptr::from_ref(&CLOCK).cast(),
            _ => return Error::UNSUPPORTED.0,
        };
        unsafe {
            out.write(value);
        }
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
        let mut transport = DocumentTransport::new(
            &app,
            9,
            1,
            5_000,
            PendingEvents {
                close: false,
                ui: VecDeque::new(),
                service_peer: 9,
                lvgl_peer: None,
                popup_scene: None,
                live_changed: false,
                wake_enabled: true,
                previews: gallery_preview::Previews::new(0),
                preview_changed: false,
                worker: None,
                camera_worker: None,
                gallery_notice: None,
                worker_exited: None,
                selection: None,
                fullscreen: None,
            },
        )
        .unwrap();
        let mut response = [0; esp32os_app::IPC_MAX_PAYLOAD];
        assert!(!transport.has_pending_ui());
        transport.exchange(&[0], &mut response).unwrap();
        assert!(transport.has_pending_ui());
        assert_eq!(transport.next_ui_event(&app, 0).unwrap().value, TILE_BUTTON_BASE);
        assert!(!transport.has_pending_ui());
        assert_eq!(app.event(0).unwrap().value, CLOSE_BUTTON);
    }
}

#[test]
fn desktop_ipc_only_exposes_complete_owned_preview_frames() {
    use hati_core::gallery_frame::{self, Frame, Request};
    let mut events = PendingEvents {
        close: false,
        ui: VecDeque::new(),
        service_peer: 9,
        lvgl_peer: None,
        popup_scene: None,
        live_changed: false,
        wake_enabled: false,
        previews: gallery_preview::Previews::new(8),
        preview_changed: false,
        worker: Some(gallery_preview::Worker::new(7)),
        camera_worker: None,
        gallery_notice: None,
        worker_exited: None,
        selection: None,
        fullscreen: None,
    };
    events.previews.register(7, 0, 1, (2, 2), 8).unwrap();
    let frame = Frame { generation: 1, sequence: 1, width: 2, height: 1 };
    let mut bytes = [0; esp32os_app::IPC_MAX_PAYLOAD];
    let message = |peer, length| IpcMessage {
        kind: esp32os_app::IPC_EVENT,
        peer,
        request_id: 0,
        status: 0,
        length: length as u32,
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
    assert_eq!(&*events.previews.image(0).unwrap().pixels, &[1, 2, 3, 4]);
    events.preview_changed = false;
    events.ipc(IpcMessage { kind: esp32os_app::IPC_PEER_EXIT, peer: 7, ..IpcMessage::default() }, &[]).unwrap();
    assert!(events.preview_changed);
    assert!(events.previews.image(0).is_none());
}

#[test]
fn desktop_authenticates_worker_control_and_displays_failures() {
    let mut events = PendingEvents {
        close: false,
        ui: VecDeque::new(),
        service_peer: 9,
        lvgl_peer: None,
        popup_scene: None,
        live_changed: false,
        wake_enabled: false,
        previews: gallery_preview::Previews::new(8),
        preview_changed: false,
        worker: Some(gallery_preview::Worker::new(7)),
        camera_worker: None,
        gallery_notice: None,
        worker_exited: None,
        selection: None,
        fullscreen: None,
    };
    events.previews.register(7, 0, 1, (2, 1), 8).unwrap();
    let mut bytes = [0; esp32os_app::IPC_MAX_PAYLOAD];
    let mut len = gallery_worker::encode(GalleryMessage::Ready, &mut bytes).unwrap();
    let message = |peer, length| IpcMessage {
        kind: esp32os_app::IPC_EVENT,
        peer,
        request_id: 0,
        status: 0,
        length: length as u32,
    };
    events.ipc(message(8, len), &bytes[..len]).unwrap();
    assert!(!events.worker.as_ref().unwrap().ready);
    events.ipc(message(7, len), &bytes[..len]).unwrap();
    assert!(events.worker.as_ref().unwrap().ready);
    len = gallery_worker::encode(GalleryMessage::Failure { generation: 1, error: Error::UNSUPPORTED.0 }, &mut bytes)
        .unwrap();
    events.ipc(message(8, len), &bytes[..len]).unwrap();
    assert_eq!(events.previews.error(0), None);
    events.ipc(message(7, len), &bytes[..len]).unwrap();
    assert_eq!(events.previews.error(0), Some(Error::UNSUPPORTED.0));
    assert_eq!(
        events.gallery_notice,
        Some((7, AppKind::Gallery, 1, Error::UNSUPPORTED.0, false)),
    );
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
    paints: Vec<serde_json::Value>,
    texts: Vec<String>,
    text_positions: Vec<(i32, i32, String)>,
    rectangles: Vec<(i32, i32, u32, u32, u32)>,
    clipped: Vec<(String, i32, i32, i32, i32, u32, u32)>,
    logs: Vec<String>,
    buttons: Vec<u32>,
    button_colors: Vec<(u32, u32)>,
    images: Vec<(i32, i32, u32, u32, usize)>,
    events: usize,
    frames: usize,
    partial_begins: usize,
    script: Vec<Event>,
    clicks: usize,
    switch_clicks: usize,
    knocks: usize,
    fail_audio: bool,
}

static DRAW: Mutex<DrawState> = Mutex::new(DrawState {
    paints: Vec::new(),
    texts: Vec::new(),
    text_positions: Vec::new(),
    rectangles: Vec::new(),
    clipped: Vec::new(),
    logs: Vec::new(),
    buttons: Vec::new(),
    button_colors: Vec::new(),
    images: Vec::new(),
    events: 0,
    frames: 0,
    partial_begins: 0,
    script: Vec::new(),
    clicks: 0,
    switch_clicks: 0,
    knocks: 0,
    fail_audio: false,
});
static DRAW_TEST: Mutex<()> = Mutex::new(());
static IMAGE_DATA: Mutex<Option<Vec<Vec<u8>>>> = Mutex::new(None);

#[derive(Default)]
struct DeviceState {
    brightness: i32,
    timeout: i32,
    autostart: i32,
    admin_autostart: i32,
    admin_pin: i32,
    writes: Vec<(u32, i32)>,
    fail_write: bool,
    old_firmware: bool,
}

static DEVICE_STATE: Mutex<DeviceState> = Mutex::new(DeviceState {
    brightness: 8,
    timeout: 60,
    autostart: 0,
    admin_autostart: 0,
    admin_pin: 0,
    writes: Vec::new(),
    fail_write: false,
    old_firmware: false,
});

unsafe extern "C" fn device_read(key: u32, output: *mut i32) -> i32 {
    let state = DEVICE_STATE.lock().unwrap();
    if state.old_firmware && key >= 7 {
        return -33;
    }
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
        15 => state.admin_autostart,
        16 => i32::from(state.admin_pin != 0),
        17 => 4096,
        18 => 8192,
        _ => return -33,
    };
    unsafe {
        output.write(value);
    }
    0
}

unsafe extern "C" fn device_write(key: u32, value: i32) -> i32 {
    let mut state = DEVICE_STATE.lock().unwrap();
    state.writes.push((key, value));
    if state.old_firmware && key == 13 {
        return -33;
    }
    if state.fail_write {
        return -9;
    }
    match key {
        4 => state.brightness = value,
        5 => state.timeout = value,
        13 => {}
        14 if matches!(value, 0 | 1) => state.autostart = value,
        15 if matches!(value, 0 | 1) => state.admin_autostart = value,
        16 => state.admin_pin = value,
        _ => return -33,
    }
    0
}

static DEVICE: esp32os_app::raw::DeviceV1 = esp32os_app::raw::DeviceV1 {
    version: 1,
    struct_size: core::mem::size_of::<esp32os_app::raw::DeviceV1>() as u32,
    read: device_read,
    write: device_write,
};

#[test]
fn settings_shows_autostart_and_return_to_os() {
    let _guard = DRAW_TEST.lock().unwrap();
    *DEVICE_STATE.lock().unwrap() = DeviceState { brightness: 8, timeout: 60, ..DeviceState::default() };
    *DRAW.lock().unwrap() = DrawState::default();
    let api = live_api();
    let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
    let device = app.device().unwrap();
    let mut popup = settings::Popup::new(&app, Some(&device)).unwrap();
    popup.draw(&app, "offline", settings_button_base(0).unwrap()).unwrap();
    let state = DRAW.lock().unwrap();
    let missing: Vec<_> = ["Autostart", "Return to OS"]
        .into_iter()
        .filter(|label| !state.texts.iter().any(|text| text.starts_with(label)))
        .collect();
    assert!(missing.is_empty(), "missing settings controls: {missing:?}");
    assert!(state.texts.iter().any(|text| text == "Pool: 50% used (4096 / 8192 KiB)"));
}

#[test]
fn settings_refresh_does_not_clear_the_whole_window() {
    let _guard = DRAW_TEST.lock().unwrap();
    *DEVICE_STATE.lock().unwrap() = DeviceState { brightness: 8, timeout: 60, ..DeviceState::default() };
    *DRAW.lock().unwrap() = DrawState::default();
    let api = live_api();
    let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
    let device = app.device().unwrap();
    let mut popup = settings::Popup::new(&app, Some(&device)).unwrap();
    popup.draw(&app, "offline", settings_button_base(0).unwrap()).unwrap();
    DRAW.lock().unwrap().rectangles.clear();
    let frames = DRAW.lock().unwrap().frames;
    popup.refresh(&app, Some(&device)).unwrap();
    popup.draw(&app, "offline", settings_button_base(0).unwrap()).unwrap();
    assert_eq!(DRAW.lock().unwrap().frames, frames);
    popup.action(&app, Some(&device), settings::BRIGHTNESS_DOWN).unwrap();
    popup.draw(&app, "offline", settings_button_base(0).unwrap()).unwrap();
    let state = DRAW.lock().unwrap();
    assert!(!state.rectangles.iter().any(|&(x, y, w, h, _)| (x, y, w, h) == (0, 0, 1280, 800)));
    assert!(state.texts.iter().any(|text| text == "Brightness: 70%"));
}

#[test]
fn settings_refresh_on_legacy_firmware_preserves_buttons_without_full_clear() {
    unsafe extern "C" fn without_partial(id: u32, version: u32, out: *mut *const c_void) -> i32 {
        if id == esp32os_app::CAP_PARTIAL_REDRAW {
            return Error::UNSUPPORTED.0;
        }
        unsafe { live_interface(id, version, out) }
    }
    let _guard = DRAW_TEST.lock().unwrap();
    *DEVICE_STATE.lock().unwrap() = DeviceState { brightness: 8, timeout: 60, ..DeviceState::default() };
    *DRAW.lock().unwrap() = DrawState::default();
    let mut api = live_api();
    api.get_interface = without_partial;
    let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
    let device = app.device().unwrap();
    let mut popup = settings::Popup::new(&app, Some(&device)).unwrap();
    let base = settings_button_base(0).unwrap();
    popup.draw(&app, "offline", base).unwrap();
    {
        let mut state = DRAW.lock().unwrap();
        state.rectangles.clear();
        state.buttons.clear();
    }
    popup.action(&app, Some(&device), settings::BRIGHTNESS_DOWN).unwrap();
    popup.draw(&app, "offline", base).unwrap();
    let state = DRAW.lock().unwrap();
    assert!(!state.rectangles.iter().any(|&(x, y, w, h, _)| (x, y, w, h) == (0, 0, 1280, 800)));
    assert_eq!(state.buttons.len(), (settings::ADMIN_PIN - settings::BACK + 1) as usize);
}

#[test]
fn preview_allocation_failure_reports_error_and_ignores_the_rest_of_the_frame() {
    use hati_core::gallery_frame::{self, Frame, Request};
    let _guard = DRAW_TEST.lock().unwrap();
    let api = live_api();
    let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
    let mut previews = gallery_preview::Previews::with_app(16, &app);
    previews.register(7, 0, 1, (2, 1), 8).unwrap();
    let frame = Frame { generation: 1, sequence: 1, width: 2, height: 1 };
    let mut bytes = [0; esp32os_app::IPC_MAX_PAYLOAD];
    let length = gallery_frame::encode(&Request::Begin(frame), &mut bytes).unwrap();
    assert_eq!(previews.receive(7, &bytes[..length]), Ok(true));
    assert_eq!(previews.error(0), Some(Error::UNSUPPORTED.0));
    let length = gallery_frame::encode(&Request::Write { frame, offset: 0, data: &[1, 2, 3, 4] }, &mut bytes).unwrap();
    assert_eq!(previews.receive(7, &bytes[..length]), Ok(false));
    let length = gallery_frame::encode(&Request::Publish(frame), &mut bytes).unwrap();
    assert_eq!(previews.receive(7, &bytes[..length]), Ok(false));
    assert!(previews.image(0).is_none());
}

#[test]
fn preview_stages_odd_width_frames_in_psram_without_losing_the_previous_frame() {
    use hati_core::gallery_frame::{self, Frame, Request};
    static BUFFERS: Mutex<Vec<Box<[u32]>>> = Mutex::new(Vec::new());
    unsafe extern "C" fn allocate(bytes: u32) -> *mut c_void {
        let mut buffer = vec![0u32; bytes as usize / 4].into_boxed_slice();
        let pointer = buffer.as_mut_ptr();
        BUFFERS.lock().unwrap().push(buffer);
        pointer.cast()
    }
    unsafe extern "C" fn release(pointer: *mut c_void) -> i32 {
        let mut buffers = BUFFERS.lock().unwrap();
        let Some(index) = buffers.iter().position(|buffer| core::ptr::eq(buffer.as_ptr(), pointer.cast())) else {
            return -1;
        };
        buffers.swap_remove(index);
        0
    }
    static API: esp32os_app::raw::ImageBufferV1 = esp32os_app::raw::ImageBufferV1 {
        version: 1,
        struct_size: core::mem::size_of::<esp32os_app::raw::ImageBufferV1>() as u32,
        allocate,
        release,
    };
    unsafe extern "C" fn interface(id: u32, version: u32, out: *mut *const c_void) -> i32 {
        if id == esp32os_app::CAP_IMAGE_BUFFER && version == 1 {
            unsafe {
                out.write(core::ptr::from_ref(&API).cast());
            }
            0
        } else {
            unsafe { live_interface(id, version, out) }
        }
    }
    let _guard = DRAW_TEST.lock().unwrap();
    let mut api = live_api();
    api.get_interface = interface;
    let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
    let mut previews = gallery_preview::Previews::with_app(16, &app);
    previews.register(7, 0, 1, (3, 1), 16).unwrap();
    let mut bytes = [0; esp32os_app::IPC_MAX_PAYLOAD];
    for (sequence, data) in [(1, [1, 2, 3, 4, 5, 6]), (2, [7, 8, 9, 10, 11, 12])] {
        let frame = Frame { generation: 1, sequence, width: 3, height: 1 };
        let length = gallery_frame::encode(&Request::Begin(frame), &mut bytes).unwrap();
        previews.receive(7, &bytes[..length]).unwrap();
        if sequence == 2 {
            assert_eq!(&*previews.image(0).unwrap().pixels, &[1, 2, 3, 4, 5, 6]);
            assert_eq!(BUFFERS.lock().unwrap().len(), 2);
        }
        let length = gallery_frame::encode(&Request::Write { frame, offset: 0, data: &data }, &mut bytes).unwrap();
        previews.receive(7, &bytes[..length]).unwrap();
        let length = gallery_frame::encode(&Request::Publish(frame), &mut bytes).unwrap();
        previews.receive(7, &bytes[..length]).unwrap();
        assert_eq!(&*previews.image(0).unwrap().pixels, &data);
    }
    drop(previews);
    assert!(BUFFERS.lock().unwrap().is_empty());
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
    let mut popup = settings::Popup::new(&app, Some(&device)).unwrap();
    popup.draw(&app, "offline", settings_button_base(0).unwrap()).unwrap();
    let state = DRAW.lock().unwrap();
    assert!(state.texts.iter().any(|text| text == "Autostart: n/a"));
    assert!(state.texts.iter().any(|text| text == "Return to OS"));
    assert!(state.texts.iter().any(|text| text == "Admin auto n/a"));
    assert!(state.texts.iter().any(|text| text == "Admin PIN: n/a"));
}

#[test]
fn settings_controls_fit_the_standard_resolution() {
    unsafe extern "C" fn window(_: i32, _: i32, _: u32, _: u32, _: *const u8, _: u32) -> i32 {
        (640 << 16) | 360
    }
    unsafe extern "C" fn bounded_button(x: i32, y: i32, w: u32, h: u32, id: u32, color: u32) -> i32 {
        assert!(x >= 0 && y >= 0 && x + w as i32 <= 640 && y + h as i32 <= 360);
        unsafe { button(x, y, w, h, id, color) }
    }
    let _guard = DRAW_TEST.lock().unwrap();
    *DRAW.lock().unwrap() = DrawState::default();
    *DEVICE_STATE.lock().unwrap() = DeviceState { brightness: 8, timeout: 60, ..DeviceState::default() };
    let mut api = live_api();
    api.font.base.window = window;
    api.font.base.button = bounded_button;
    let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
    let device = app.device().unwrap();
    let mut popup = settings::Popup::new(&app, Some(&device)).unwrap();
    let base = settings_button_base(0).unwrap();
    popup.draw(&app, "offline", base).unwrap();
    {
        let state = DRAW.lock().unwrap();
        assert!(!state.texts.iter().any(|text| text == "Screen too small"));
        for id in 0..=settings::ADMIN_PIN - settings::BACK {
            assert!(state.buttons.contains(&(base + id)), "missing settings button {id}");
        }
        assert!(state.texts.iter().any(|text| text == "Return to OS"));
        assert!(state.texts.iter().any(|text| text == "Brightness: 80%"));
        let (_, ip_y, _) = state.text_positions.iter().find(|(_, _, text)| text.starts_with("IP:")).unwrap();
        let (_, brightness_y, _) = state.text_positions.iter().find(|(_, _, text)| text.starts_with("Brightness:")).unwrap();
        assert!(brightness_y - ip_y >= 16, "IP and brightness overlap");
    }
    popup.action(&app, Some(&device), settings::BRIGHTNESS_DOWN).unwrap();
    popup.draw(&app, "offline", base).unwrap();
    assert!(DRAW.lock().unwrap().texts.iter().any(|text| text == "Brightness: 70%"));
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
fn settings_admin_autostart_is_independent_and_reports_errors() {
    let _guard = DRAW_TEST.lock().unwrap();
    *DEVICE_STATE.lock().unwrap() = DeviceState::default();
    *DRAW.lock().unwrap() = DrawState::default();
    let api = live_api();
    let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
    let device = app.device().unwrap();
    let mut popup = settings::Popup::new(&app, Some(&device)).unwrap();
    popup.action(&app, Some(&device), settings::ADMIN_AUTOSTART).unwrap();
    assert_eq!(DEVICE_STATE.lock().unwrap().writes, [(15, 1)]);
    assert_eq!(DEVICE_STATE.lock().unwrap().autostart, 0);
    DEVICE_STATE.lock().unwrap().fail_write = true;
    popup.action(&app, Some(&device), settings::ADMIN_AUTOSTART).unwrap();
    popup.draw(&app, "offline", settings_button_base(0).unwrap()).unwrap();
    assert!(DRAW.lock().unwrap().texts.iter().any(|text| text == "Setting failed (-9); see log"));
    assert_eq!(DEVICE_STATE.lock().unwrap().admin_autostart, 1);
}

#[test]
fn settings_admin_pin_confirms_masks_and_can_disable() {
    let _guard = DRAW_TEST.lock().unwrap();
    *DEVICE_STATE.lock().unwrap() = DeviceState::default();
    *DRAW.lock().unwrap() = DrawState::default();
    let api = live_api();
    let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
    let device = app.device().unwrap();
    let mut popup = settings::Popup::new(&app, Some(&device)).unwrap();
    let base = settings_button_base(0).unwrap();
    popup.action(&app, Some(&device), settings::ADMIN_PIN).unwrap();
    popup.action(&app, Some(&device), 13 + 1).unwrap();
    popup.action(&app, Some(&device), 24).unwrap();
    assert!(DEVICE_STATE.lock().unwrap().writes.is_empty());
    popup.action(&app, Some(&device), 23).unwrap();
    for digit in [0, 1, 2, 3] { popup.action(&app, Some(&device), 13 + digit).unwrap(); }
    popup.draw(&app, "offline", base).unwrap();
    assert!(DRAW.lock().unwrap().texts.iter().any(|text| text == "****"));
    assert!(!DRAW.lock().unwrap().texts.iter().any(|text| text.contains("0123")));
    popup.action(&app, Some(&device), 24).unwrap();
    for digit in [0, 1, 2, 4] { popup.action(&app, Some(&device), 13 + digit).unwrap(); }
    popup.action(&app, Some(&device), 24).unwrap();
    assert!(DEVICE_STATE.lock().unwrap().writes.is_empty());
    for digit in [0, 1, 2, 3] { popup.action(&app, Some(&device), 13 + digit).unwrap(); }
    popup.action(&app, Some(&device), 24).unwrap();
    for digit in [0, 1, 2, 3] { popup.action(&app, Some(&device), 13 + digit).unwrap(); }
    popup.action(&app, Some(&device), 24).unwrap();
    assert_eq!(DEVICE_STATE.lock().unwrap().admin_pin as u32, hati_core::admin::pin_code("0123").unwrap());
    popup.action(&app, Some(&device), settings::ADMIN_PIN).unwrap();
    popup.action(&app, Some(&device), 24).unwrap();
    popup.action(&app, Some(&device), 24).unwrap();
    assert_eq!(DEVICE_STATE.lock().unwrap().admin_pin, 0);
}

#[test]
fn return_to_os_exits_settings_and_ignores_stale_exit() {
    let _guard = DRAW_TEST.lock().unwrap();
    *DEVICE_STATE.lock().unwrap() = DeviceState::default();
    *DRAW.lock().unwrap() = DrawState {
        script: vec![
            Event { kind: EVENT_BUTTON, value: TILE_BUTTON_BASE, ..Event::default() },
            Event {
                kind: EVENT_BUTTON,
                value: settings_button_base(0).unwrap() + settings::EXIT - settings::BACK,
                ..Event::default()
            },
            Event {
                kind: EVENT_BUTTON,
                value: settings_button_base(1).unwrap() + settings::EXIT - settings::BACK,
                ..Event::default()
            },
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
    if begin == 0 {
        DRAW.lock().unwrap().frames += 1;
    }
    0
}
unsafe extern "C" fn rectangle(x: i32, y: i32, w: u32, h: u32, color: u32) -> i32 {
    let mut draw = DRAW.lock().unwrap();
    draw.rectangles.push((x, y, w, h, color));
    draw.paints.push(serde_json::json!(["rect", x, y, w, h, color]));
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
unsafe extern "C" fn button(_: i32, _: i32, _: u32, _: u32, id: u32, color: u32) -> i32 {
    assert!((2..=0xFFFFFF).contains(&id));
    let mut draw = DRAW.lock().unwrap();
    draw.buttons.push(id);
    draw.button_colors.push((id, color));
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
    unsafe {
        out.write(value);
    }
    0
}
unsafe extern "C" fn read_file(_: *const u8, _: u32, _: u32, _: *mut u8, _: u32) -> i32 {
    -5
}
unsafe extern "C" fn write_file(_: *const u8, _: u32, _: *const u8, _: u32) -> i32 {
    -9
}
unsafe extern "C" fn alloc(_: u32) -> *mut c_void {
    core::ptr::null_mut()
}
unsafe extern "C" fn free(_: *mut c_void) -> i32 {
    0
}
unsafe extern "C" fn log(value: *const u8, len: u32) -> i32 {
    let bytes = unsafe { core::slice::from_raw_parts(value, len as usize) };
    DRAW.lock().unwrap().logs.push(core::str::from_utf8(bytes).unwrap().into());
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

unsafe extern "C" fn live_monotonic_ns() -> u64 {
    0
}

static CLOCK: esp32os_app::raw::ClockV1 = esp32os_app::raw::ClockV1 {
    version: 1,
    struct_size: core::mem::size_of::<esp32os_app::raw::ClockV1>() as u32,
    monotonic_ns: live_monotonic_ns,
};

unsafe extern "C" fn image_draw(x: i32, y: i32, width: u32, height: u32, pixels: *const u8, len: u32) -> i32 {
    DRAW.lock().unwrap().images.push((x, y, width, height, len as usize));
    if let Some(data) = IMAGE_DATA.lock().unwrap().as_mut() {
        data.push(unsafe { core::slice::from_raw_parts(pixels, len as usize) }.to_vec());
    }
    0
}
static RGB: esp32os_app::raw::Rgb565V1 = esp32os_app::raw::Rgb565V1 {
    version: 1,
    struct_size: core::mem::size_of::<esp32os_app::raw::Rgb565V1>() as u32,
    draw: image_draw,
};

unsafe extern "C" fn audio_click() -> i32 {
    let mut draw = DRAW.lock().unwrap();
    draw.clicks += 1;
    if draw.fail_audio { -9 } else { 0 }
}
static AUDIO: esp32os_app::raw::AudioV2 = esp32os_app::raw::AudioV2 {
    version: 2,
    struct_size: core::mem::size_of::<esp32os_app::raw::AudioV2>() as u32,
    click: audio_click,
};

unsafe extern "C" fn partial_redraw() -> i32 {
    DRAW.lock().unwrap().partial_begins += 1;
    0
}
static PARTIAL: esp32os_app::raw::PartialRedrawV1 = esp32os_app::raw::PartialRedrawV1 {
    version: 1,
    struct_size: core::mem::size_of::<esp32os_app::raw::PartialRedrawV1>() as u32,
    begin: partial_redraw,
};

unsafe extern "C" fn audio_switch_click() -> i32 {
    let mut draw = DRAW.lock().unwrap();
    draw.switch_clicks += 1;
    if draw.fail_audio { -9 } else { 0 }
}
static AUDIO_V3: esp32os_app::raw::AudioV3 = esp32os_app::raw::AudioV3 {
    base: esp32os_app::raw::AudioV2 {
        version: 3,
        struct_size: core::mem::size_of::<esp32os_app::raw::AudioV3>() as u32,
        click: audio_click,
    },
    switch_click: audio_switch_click,
};

unsafe extern "C" fn audio_knock() -> i32 {
    let mut draw = DRAW.lock().unwrap();
    draw.knocks += 1;
    if draw.fail_audio { -9 } else { 0 }
}
static AUDIO_V4: esp32os_app::raw::AudioV4 = esp32os_app::raw::AudioV4 {
    base: esp32os_app::raw::AudioV3 {
        base: esp32os_app::raw::AudioV2 {
            version: 4,
            struct_size: core::mem::size_of::<esp32os_app::raw::AudioV4>() as u32,
            click: audio_click,
        },
        switch_click: audio_switch_click,
    },
    knock: audio_knock,
};

unsafe extern "C" fn live_interface(id: u32, version: u32, out: *mut *const c_void) -> i32 {
    if version != if id == esp32os_app::CAP_AUDIO { 2 } else { 1 } {
        return -34;
    }
    let value = match id {
        esp32os_app::CAP_CLOCK => core::ptr::from_ref(&CLOCK).cast(),
        esp32os_app::CAP_DEVICE => core::ptr::from_ref(&DEVICE).cast(),
        esp32os_app::CAP_RGB565 => core::ptr::from_ref(&RGB).cast(),
        esp32os_app::CAP_AUDIO => core::ptr::from_ref(&AUDIO).cast(),
        esp32os_app::CAP_PARTIAL_REDRAW => core::ptr::from_ref(&PARTIAL).cast(),
        _ => return -34,
    };
    unsafe {
        out.write(value);
    }
    0
}

#[test]
fn published_preview_fits_tile_and_is_drawn_in_bounded_row_groups() {
    let _guard = DRAW_TEST.lock().unwrap();
    *DRAW.lock().unwrap() = DrawState::default();
    let api = live_api();
    let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
    let frame = hati_core::gallery_frame::Frame { generation: 1, sequence: 1, width: 200, height: 200 };
    let image = hati_core::gallery_frame::Image { frame, pixels: vec![0; 80_000] };
    let rect = TileRect { x: 5, y: 10, width: 220, height: 210 };
    draw_preview(&app, rect, &image).unwrap();
    assert_eq!(DRAW.lock().unwrap().images, [(10, 10, 210, 156, 65_520), (10, 166, 210, 54, 22_680)]);
    assert_eq!(draw_preview(&app, TileRect { width: 199, ..rect }, &image), Err(Error::INVALID));
}

#[test]
fn published_preview_scales_pixels_without_distorting_aspect_ratio() {
    let _guard = DRAW_TEST.lock().unwrap();
    *DRAW.lock().unwrap() = DrawState::default();
    *IMAGE_DATA.lock().unwrap() = Some(Vec::new());
    let api = live_api();
    let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
    let frame = hati_core::gallery_frame::Frame { generation: 1, sequence: 1, width: 2, height: 1 };
    let image = hati_core::gallery_frame::Image { frame, pixels: vec![0, 0xf8, 0x1f, 0] };
    draw_preview(&app, TileRect { x: 10, y: 20, width: 6, height: 4 }, &image).unwrap();
    assert_eq!(DRAW.lock().unwrap().images, [(10, 20, 6, 3, 36)]);
    let data = IMAGE_DATA.lock().unwrap().take().unwrap();
    assert_eq!(data[0], [0, 0xf8, 0, 0xf8, 0, 0xf8, 0x1f, 0, 0x1f, 0, 0x1f, 0].repeat(3));
    *DRAW.lock().unwrap() = DrawState::default();
    *IMAGE_DATA.lock().unwrap() = Some(Vec::new());
    let frame = hati_core::gallery_frame::Frame { generation: 1, sequence: 2, width: 1, height: 2 };
    let image = hati_core::gallery_frame::Image { frame, pixels: vec![0, 0xf8, 0x1f, 0] };
    draw_preview(&app, TileRect { x: 10, y: 20, width: 6, height: 6 }, &image).unwrap();
    assert_eq!(DRAW.lock().unwrap().images, [(11, 20, 3, 6, 36)]);
    let data = IMAGE_DATA.lock().unwrap().take().unwrap();
    assert_eq!(data[0], [vec![0, 0xf8].repeat(9), vec![0x1f, 0].repeat(9)].concat());
}

unsafe extern "C" fn font_load(_: *const u8, _: u32, _: *mut *mut c_void) -> i32 {
    -34
}
unsafe extern "C" fn missing_font_load(_: *const u8, _: u32, _: *mut *mut c_void) -> i32 {
    -5
}
unsafe extern "C" fn font_draw(_: *const c_void, _: i32, _: i32, _: u32, _: *const u8, _: u32) -> i32 {
    -34
}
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
        "inter-20.hbf" => 4,
        "inter-40.hbf" => 5,
        _ => return -5,
    };
    unsafe {
        out.write(handle as *mut c_void);
    }
    0
}

unsafe extern "C" fn visual_measure(font: *const c_void, text: *const u8, len: u32) -> i32 {
    let value = core::str::from_utf8(unsafe { core::slice::from_raw_parts(text, len as usize) }).unwrap();
    value.chars().count() as i32
        * match font as usize {
            2 => 12,
            4 => 10,
            5 => 19,
            _ => 7,
        }
}

unsafe extern "C" fn visual_info(font: *const c_void, out: *mut esp32os_app::raw::FontInfo) -> i32 {
    let size = match font as usize {
        1 => 14,
        2 => 28,
        3 => 32,
        4 => 20,
        5 => 40,
        _ => return -33,
    };
    let height = match size {
        20 => 25,
        28 => 35,
        40 => 50,
        _ => size,
    };
    unsafe {
        out.write(esp32os_app::raw::FontInfo { size, height, format: if size == 32 { 1 } else { 2 } });
    }
    0
}

unsafe extern "C" fn visual_draw(
    font: *const c_void,
    x: i32,
    y: i32,
    color: u32,
    text: *const u8,
    len: u32,
    cx: i32,
    cy: i32,
    w: u32,
    h: u32,
) -> i32 {
    let value = core::str::from_utf8(unsafe { core::slice::from_raw_parts(text, len as usize) }).unwrap();
    let mut draw = DRAW.lock().unwrap();
    draw.clipped.push((value.into(), x, y, cx, cy, w, h));
    draw.paints.push(serde_json::json!(["text", x, y, font as usize, color, value, cx, cy, w, h]));
    0
}

static METRICS: esp32os_app::raw::FontMetricsV1 = esp32os_app::raw::FontMetricsV1 {
    version: 1,
    struct_size: core::mem::size_of::<esp32os_app::raw::FontMetricsV1>() as u32,
    measure: visual_measure,
    draw_clipped: visual_draw,
    info: visual_info,
};

unsafe extern "C" fn visual_interface(id: u32, version: u32, out: *mut *const c_void) -> i32 {
    if id == esp32os_app::CAP_PARTIAL_REDRAW {
        return unsafe { live_interface(id, version, out) };
    }
    if id != esp32os_app::CAP_FONT_METRICS || version != 1 {
        return -34;
    }
    unsafe {
        out.write(core::ptr::from_ref(&METRICS).cast());
    }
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
        ("-1", 0, 100, true, false),
        ("unknown", 0, 100, true, false),
        ("25", 0, 100, true, true),
        ("50", 0, 100, true, true),
        ("200", 0, 100, false, true),
        ("20", 20, 20, false, false),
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
    let pixel = |x: i32, y: i32| {
        state
            .rectangles
            .iter()
            .rev()
            .find(|draw| x >= draw.0 && x < draw.0 + draw.2 as i32 && y >= draw.1 && y < draw.1 + draw.3 as i32)
            .map(|draw| draw.4)
    };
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
    visual::clock(
        &app,
        &fonts,
        TileRect { x: 10, y: 20, width: 180, height: 100 },
        &serde_json::json!({"type":9}),
        None,
    )
    .unwrap();
    assert!(DRAW.lock().unwrap().clipped.iter().any(|draw| draw.0.starts_with("Time unavailable")));
}

#[test]
fn clock_refreshes_after_a_minute_even_with_continuous_events() {
    use core::sync::atomic::{AtomicI64, Ordering};
    static TIME: AtomicI64 = AtomicI64::new(1_704_067_200);
    unsafe extern "C" fn now() -> i64 {
        TIME.load(Ordering::SeqCst)
    }
    unsafe extern "C" fn local(value: i64, output: *mut i64) -> i32 {
        unsafe {
            output.write(value);
        }
        0
    }
    static WALL: esp32os_app::raw::WallClockV1 = esp32os_app::raw::WallClockV1 {
        version: 1,
        struct_size: core::mem::size_of::<esp32os_app::raw::WallClockV1>() as u32,
        unix_seconds: now,
        local_seconds: local,
    };
    unsafe extern "C" fn interface(id: u32, version: u32, output: *mut *const c_void) -> i32 {
        if id == esp32os_app::CAP_WALL_CLOCK && version == 1 {
            unsafe {
                output.write(core::ptr::from_ref(&WALL).cast());
            }
            0
        } else {
            unsafe { visual_interface(id, version, output) }
        }
    }
    struct T(usize);
    impl Transport for T {
        type Error = ();
        fn exchange(&mut self, _: &[u8], _: &mut [u8]) -> core::result::Result<usize, ()> {
            Err(())
        }
    }
    impl DesktopTransport for T {
        fn next_ui_event(&mut self, _: &App<'_>, _: u32) -> Result<Event> {
            self.0 += 1;
            if self.0 == 2 {
                TIME.fetch_add(60, Ordering::SeqCst);
            }
            if self.0 == 3 {
                Ok(Event { kind: EVENT_BUTTON, value: CLOSE_BUTTON, ..Event::default() })
            } else {
                Ok(Event { kind: esp32os_app::EVENT_POINTER, ..Event::default() })
            }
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
fn switch_displays_distinct_live_states_and_is_controllable() {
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
fn desktop_fonts_leave_heap_for_documents_and_live_state_on_legacy_firmware() {
    static FONT_BYTES: Mutex<usize> = Mutex::new(0);
    unsafe extern "C" fn load(name: *const u8, len: u32, out: *mut *mut c_void) -> i32 {
        let name_text = core::str::from_utf8(unsafe { core::slice::from_raw_parts(name, len as usize) }).unwrap();
        let bytes = match name_text {
            "inter-14.hbf" => 25_415,
            "inter-20.hbf" => 41_415,
            "inter-28.hbf" => 75_667,
            "inter-40.hbf" => 142_084,
            "material-symbols-32.hbf" => 3_184,
            _ => panic!("unexpected resident font: {name_text}"),
        };
        *FONT_BYTES.lock().unwrap() += bytes + 32;
        unsafe { visual_font_load(name, len, out) }
    }
    let _guard = DRAW_TEST.lock().unwrap();
    *FONT_BYTES.lock().unwrap() = 0;
    let mut api = visual_api();
    api.font.font_load = load;
    let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
    let _fonts = visual::Fonts::load(&app).unwrap();
    // Older firmware charges fonts to the app heap; newer firmware caches them
    // in the kernel. Keep this budget for compatibility with older kernels.
    let remaining = (512 * 1024usize).saturating_sub(*FONT_BYTES.lock().unwrap());
    assert!(remaining >= 320 * 1024, "resident fonts leave only {remaining} bytes for runtime state");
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
    assert_eq!(state.logs.len(), 4);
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
    assert!(state.clipped.iter().all(|draw| draw.3 >= rect.x
        && draw.4 >= rect.y
        && draw.3 + draw.5 as i32 <= rect.x + rect.width
        && draw.4 + draw.6 as i32 <= rect.y + rect.height));
}

#[test]
fn controllable_tiles_select_toggle_or_scene_commands() {
    let scene = serde_json::json!({"type":2,"entity_id":"scene.evening"});
    assert_eq!(tile_command(&scene, None), Some(hati_core::ha::Command::SceneRun));

    let switch = serde_json::json!({"type":5,"entity_id":"switch.room"});
    let off = hati_core::ha::EntityState {
        entity_id: "switch.room".into(),
        state: "off".into(),
        unit: None,
        brightness: None,
        color_temperature: None,
        rgb: None,
        climate: None,
        detail: None,
    };
    assert_eq!(
        tile_command(&switch, Some(&off)),
        Some(hati_core::ha::Command::Light(hati_core::ha::LightCommand::TurnOn))
    );
    let mut on = off.clone();
    on.state = "on".into();
    assert_eq!(
        tile_command(&switch, Some(&on)),
        Some(hati_core::ha::Command::Light(hati_core::ha::LightCommand::TurnOff))
    );
}

#[test]
fn boolean_helper_tiles_select_on_and_off_commands() {
    let tile = serde_json::json!({"type":5,"entity_id":"input_boolean.guest_mode"});
    for (state, expected) in [
        ("off", hati_core::ha::LightCommand::TurnOn),
        ("on", hati_core::ha::LightCommand::TurnOff),
    ] {
        let state = hati_core::ha::parse_initial_state(
            &serde_json::to_vec(&serde_json::json!({
                "entity_id":"input_boolean.guest_mode", "state":state, "attributes":{}
            })).unwrap(),
            "input_boolean.guest_mode"
        ).unwrap();
        assert_eq!(tile_command(&tile, Some(&state)), Some(hati_core::ha::Command::Light(expected)));
    }
}

#[test]
fn compact_climate_touch_opens_controls_even_when_offline() {
    struct T { step: u8 }
    impl Transport for T {
        type Error = ();
        fn exchange(&mut self, _: &[u8], _: &mut [u8]) -> core::result::Result<usize, ()> { Err(()) }
    }
    impl DesktopTransport for T {
        fn next_ui_event(&mut self, _: &App<'_>, _: u32) -> Result<Event> {
            self.step += 1;
            if self.step == 2 {
                assert!(DRAW.lock().unwrap().texts.iter().any(|text| text == "Climate controls"),
                    "climate controls did not open");
            }
            Ok(Event { kind: EVENT_BUTTON, value: if self.step == 1 { button_base(0)? } else { CLOSE_BUTTON },
                ..Event::default() })
        }
    }
    let _guard = DRAW_TEST.lock().unwrap();
    *DRAW.lock().unwrap() = DrawState::default();
    let api = live_api();
    let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
    let grid = Grid::from_json(br#"[{"type":17,"title":"Room","entity_id":"climate.room"}]"#).unwrap();
    browse(&app, &mut T { step: 0 }, grid, false, |_| false).unwrap();
}

mod media_controls {
    use super::*;
    use hati_ipc::PointerPhase;

    #[test]
    fn tapping_media_tile_opens_player_controls() {
        struct T { step: u8 }
        impl Transport for T {
            type Error = ();
            fn exchange(&mut self, _: &[u8], _: &mut [u8]) -> core::result::Result<usize, ()> { Err(()) }
        }
        impl DesktopTransport for T {
            fn next_ui_event(&mut self, _: &App<'_>, _: u32) -> Result<Event> {
                self.step += 1;
                if self.step == 2 {
                    assert!(DRAW.lock().unwrap().texts.iter().any(|text| text == "Media controls"),
                        "media controls did not open");
                }
                Ok(Event { kind: EVENT_BUTTON, value: if self.step == 1 { button_base(0)? } else { CLOSE_BUTTON },
                    ..Event::default() })
            }
        }
        let _guard = DRAW_TEST.lock().unwrap();
        *DRAW.lock().unwrap() = DrawState::default();
        let api = live_api();
        let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
        let grid = Grid::from_json(br#"[{"type":15,"title":"Media","entity_id":"media_player.room"}]"#).unwrap();
        browse(&app, &mut T { step: 0 }, grid, false, |_| false).unwrap();
    }

    fn state(volume: f64) -> EntityState {
        hati_core::ha::parse_initial_state(&serde_json::to_vec(&serde_json::json!({
            "entity_id":"media_player.room", "state":"playing", "attributes":{"volume_level":volume},
        })).unwrap(), "media_player.room").unwrap()
    }

    fn pointer(phase: PointerPhase, x: i32, y: i32) -> Event {
        Event { kind: EVENT_POINTER, value: phase as u32, x, y,
            buttons: if phase == PointerPhase::Release { 0 } else { 1 } }
    }

    #[test]
    fn volume_previews_follow_moves_and_send_only_once_on_release() {
        let rect = TileRect { x: 100, y: 100, width: 348, height: 240 };
        let track = media::track(rect);
        let state = state(0.25);
        let mut controls = media::Controls::default();
        assert!(controls.pointer(pointer(PointerPhase::Move, track.x, track.y), rect, Some(&state)).is_none());
        assert!(matches!(controls.pointer(pointer(PointerPhase::Press, track.x, track.y), rect, Some(&state)),
            Some(media::Action::Preview(0))));
        assert!(matches!(controls.pointer(pointer(PointerPhase::Move, track.x + track.width / 2, track.y),
            rect, Some(&state)), Some(media::Action::Preview(50))));
        assert!(controls.dragging());
        assert!(matches!(controls.pointer(pointer(PointerPhase::Move, i32::MAX, track.y),
            rect, Some(&state)), Some(media::Action::Preview(100))));
        assert!(matches!(controls.pointer(pointer(PointerPhase::Release, track.x + track.width, track.y),
            rect, Some(&state)), Some(media::Action::Command(Command::MediaVolume(100)))));
        assert!(!controls.dragging());
        assert!(controls.pointer(pointer(PointerPhase::Release, track.x, track.y), rect, Some(&state)).is_none());
    }

    #[test]
    fn volume_rejects_stale_unavailable_and_uncaptured_gestures() {
        let rect = TileRect { x: 100, y: 100, width: 348, height: 240 };
        let track = media::track(rect);
        let original = state(0.25);
        let mut controls = media::Controls::default();
        assert!(controls.pointer(pointer(PointerPhase::Press, rect.x, rect.y), rect, Some(&original)).is_none());
        assert!(matches!(controls.pointer(pointer(PointerPhase::Press, track.x, track.y), rect, None),
            Some(media::Action::Message(_))));
        assert!(!controls.dragging());
        controls.pointer(pointer(PointerPhase::Press, track.x, track.y), rect, Some(&original));
        assert!(matches!(controls.pointer(pointer(PointerPhase::Release, track.x, track.y),
            rect, Some(&state(0.5))), Some(media::Action::Message(_))));
        assert!(!controls.dragging());
    }

    #[test]
    fn media_buttons_send_on_release_and_mute_uses_live_state() {
        let rect = TileRect { x: 100, y: 100, width: 348, height: 240 };
        let playing = hati_core::ha::parse_initial_state(br#"{"entity_id":"media_player.room","state":"playing","attributes":{"volume_level":0.5,"is_volume_muted":false}}"#, "media_player.room").unwrap();
        let mut controls = media::Controls::default();
        for (x, y, expected) in [
            (rect.x + rect.width / 4, rect.y + rect.height - 25, Command::MediaPrevious),
            (rect.x + rect.width / 2, rect.y + rect.height - 25, Command::MediaPlayPause),
            (rect.x + rect.width * 3 / 4, rect.y + rect.height - 25, Command::MediaNext),
            (rect.x + 18, rect.y + rect.height - 59, Command::MediaMute(true)),
        ] {
            assert!(matches!(controls.pointer(pointer(PointerPhase::Press, x, y), rect, Some(&playing)), Some(media::Action::Stay)));
            assert!(matches!(controls.pointer(pointer(PointerPhase::Release, x, y), rect, Some(&playing)),
                Some(media::Action::Command(command)) if command == expected));
        }
        let x = rect.x + rect.width / 4;
        let y = rect.y + rect.height - 25;
        controls.pointer(pointer(PointerPhase::Press, x, y), rect, Some(&playing));
        assert!(matches!(controls.pointer(pointer(PointerPhase::Release, x + 40, y), rect, Some(&playing)),
            Some(media::Action::Stay)));
        controls.pointer(pointer(PointerPhase::Press, rect.x + 18, rect.y + rect.height - 59), rect, Some(&playing));
        assert!(matches!(controls.pointer(pointer(PointerPhase::Release, rect.x + 18, rect.y + rect.height - 59),
            rect, Some(&state(0.5))), Some(media::Action::Message(_))));
    }

    #[test]
    fn browse_dispatches_inline_and_popup_media_buttons() {
        struct T {
            inbox: Inbox, following: VecDeque<Vec<u8>>, subscribed: u64, sent: Vec<Command>,
            rendered: bool, phase: u8, steps: u32, rect: TileRect, popup: bool,
        }
        impl T {
            fn queue(&mut self, data: Vec<u8>) {
                if self.inbox.is_empty() { self.inbox.push(data).unwrap(); } else { self.following.push_back(data); }
            }
        }
        impl Transport for T {
            type Error = ();
            fn exchange(&mut self, request: &[u8], response: &mut [u8]) -> core::result::Result<usize, ()> {
                let op = request[1];
                if op == ha_subscriptions::SUBSCRIBE_FRESH {
                    let Some(ha_subscriptions::Request::SubscribeFresh { entity, .. }) = ha_subscriptions::decode(request)
                        else { panic!("unexpected subscription") };
                    self.subscribed += 1;
                    let id = self.subscribed;
                    self.queue(serde_json::to_vec(&serde_json::json!({"id":id,"type":"result","success":true})).unwrap());
                    self.queue(serde_json::to_vec(&serde_json::json!({"type":"event","id":id,
                        "event":{"a":{(entity):{"s":"playing","a":{"volume_level":0.5,"is_volume_muted":false}}}}})).unwrap());
                    return Ok(document_wire::encode_response(response, op, 0, &id.to_le_bytes()).unwrap());
                }
                if op == ha_commands::SEND {
                    let (_, entity, command) = ha_commands::decode(request).unwrap();
                    assert_eq!(entity, "media_player.room");
                    self.sent.push(command);
                    self.queue(br#"{"type":"result","id":100,"success":true}"#.to_vec());
                    return Ok(document_wire::encode_response(response, op, 0, &100u64.to_le_bytes()).unwrap());
                }
                let size = self.inbox.dispatch(Some(1), 1, Connection::Ready, request, response).ok_or(())?;
                if op == ha_events::ACK && self.inbox.is_empty() && let Some(data) = self.following.pop_front() {
                    self.inbox.push(data).unwrap();
                }
                Ok(size)
            }
        }
        impl DesktopTransport for T {
            fn draw_panel(&mut self, renderer: &mut render::Renderer, app: &App<'_>, grid: Option<&Grid>,
                status: &str, generation: u32, live: Option<&EntityDriver>, fonts: &visual::Fonts<'_>,
                battery: Option<i32>, energy: Option<&energy::Energy>, minute: Option<i64>) -> Result<()> {
                self.rendered |= live.and_then(|driver| driver.get("media_player.room").ok().flatten())
                    .and_then(|sub| sub.state()).is_some();
                renderer.draw(app, grid, status, generation, live, fonts, battery, None, energy, minute)
            }
            fn next_ui_event(&mut self, _: &App<'_>, _: u32) -> Result<Event> {
                self.steps += 1;
                assert!(self.steps < 60, "media interactions must progress through browse");
                let (x, y) = if self.popup {
                    (self.rect.x + 18, self.rect.y + self.rect.height - 59)
                } else {
                    (self.rect.x + self.rect.width * 3 / 4, self.rect.y + self.rect.height - 25)
                };
                match self.phase {
                    0 if self.rendered => {
                        self.phase = 1;
                        Ok(if self.popup { Event { kind: EVENT_BUTTON, value: button_base(0)?, ..Event::default() } }
                            else { Event::default() })
                    }
                    1 => { self.phase = 2; Ok(pointer(PointerPhase::Press, x, y)) }
                    2 => { self.phase = 3; Ok(pointer(PointerPhase::Release, x, y)) }
                    3 => {
                        self.phase = 4;
                        Ok(if self.popup { Event::default() }
                            else { Event { kind: EVENT_BUTTON, value: button_base(0)?, ..Event::default() } })
                    }
                    4 if self.sent == [if self.popup { Command::MediaMute(true) } else { Command::MediaNext }]
                        && self.inbox.is_empty() && self.following.is_empty() => {
                        assert_eq!(DRAW.lock().unwrap().texts.iter().any(|text| text == "Media controls"), self.popup,
                            "an inline control click must not open the popup");
                        self.phase = 5;
                        Ok(Event { kind: EVENT_BUTTON, value: CLOSE_BUTTON, ..Event::default() })
                    }
                    _ => Ok(Event::default()),
                }
            }
        }
        let _guard = DRAW_TEST.lock().unwrap();
        for popup in [false, true] {
            *DRAW.lock().unwrap() = DrawState::default();
            let api = live_api();
            let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
            let grid = Grid::from_json(br#"[{"type":15,"title":"Media","entity_id":"media_player.room","span_w":3,"span_h":2}]"#).unwrap();
            let rect = if popup { media::Popup::layout((1280, 800)) } else { layout_tiles(&grid, 1280, 800)[0].rect };
            let mut inbox = Inbox::default();
            inbox.clear().unwrap();
            let mut transport = T { inbox, following: VecDeque::new(), subscribed: 1, sent: Vec::new(),
                rendered: false, phase: 0, steps: 0, rect, popup };
            browse(&app, &mut transport, grid, true, |_| false).unwrap();
            assert_eq!(transport.sent, [if popup { Command::MediaMute(true) } else { Command::MediaNext }]);
            assert_eq!(transport.phase, 5);
        }
    }
}

mod climate_controls {
    use super::*;
    use climate::{Action, Controls, Layout, HIGH, LOW, MINUS, PLUS, PRESET16, PRESET21, MODE};
    use hati_ipc::PointerPhase;

    fn state(attributes: serde_json::Value) -> EntityState {
        hati_core::ha::parse_initial_state(&serde_json::to_vec(&serde_json::json!({
            "entity_id":"climate.room", "state":"heat", "attributes":attributes,
        })).unwrap(), "climate.room").unwrap()
    }

    fn single() -> EntityState {
        state(serde_json::json!({
            "temperature":20, "current_temperature":19, "min_temp":5, "max_temp":30,
            "hvac_modes":["heat","off"],
        }))
    }
    fn command(action: Action) -> Command {
        match action { Action::Command(command) => command, other => panic!("expected climate command, got {other:?}") }
    }
    fn pointer(phase: PointerPhase, x: i32, y: i32) -> Event {
        Event { kind: EVENT_POINTER, value: phase as u32, x, y,
            buttons: if phase == PointerPhase::Release { 0 } else { 1 } }
    }

    #[test]
    fn buttons_respect_reported_steps_limits_presets_and_advertised_modes() {
        let mut state = single();
        let mut controls = Controls::default();
        assert_eq!(command(controls.action(PLUS, Some(&state))), Command::ClimateTemperature(20.5));
        assert_eq!(command(controls.action(PRESET16, Some(&state))), Command::ClimateTemperature(16.0));
        state.climate.as_mut().unwrap().target_temp_step = Some(2.0);
        assert_eq!(command(controls.action(PLUS, Some(&state))), Command::ClimateTemperature(23.0));
        assert!(matches!(controls.action(PRESET16, Some(&state)), Action::Message(_)));
        assert_eq!(command(controls.action(PRESET21, Some(&state))), Command::ClimateTemperature(21.0));
        state.climate.as_mut().unwrap().temperature = Some(29.0);
        assert!(matches!(controls.action(PLUS, Some(&state)), Action::Message(_)));
        assert_eq!(command(controls.action(MODE, Some(&state))), Command::ClimateMode("off".into()));
        state.state = "off".into();
        assert_eq!(command(controls.action(MODE, Some(&state))), Command::ClimateMode("heat".into()));
        state.climate.as_mut().unwrap().modes.clear();
        assert!(matches!(controls.action(MODE, Some(&state)), Action::Message(_)));
        state.climate.as_mut().unwrap().target_temp_step = Some(0.0);
        assert!(matches!(controls.action(MINUS, Some(&state)), Action::Message(_)));
        assert!(matches!(controls.action(PLUS, None), Action::Message(_)));
    }

    #[test]
    fn range_controls_keep_the_other_endpoint_and_never_cross_it() {
        let state = state(serde_json::json!({
            "target_temp_low":18, "target_temp_high":21, "min_temp":5, "max_temp":30, "target_temp_step":0.5,
        }));
        let mut controls = Controls::default();
        assert_eq!(command(controls.action(PLUS, Some(&state))), Command::ClimateRange { low:18.5, high:21.0 });
        controls.action(HIGH, Some(&state));
        assert_eq!(command(controls.action(MINUS, Some(&state))), Command::ClimateRange { low:18.0, high:20.5 });
        assert!(matches!(controls.action(PRESET16, Some(&state)), Action::Message(_)));
        controls.action(LOW, Some(&state));
        let layout = Layout { rect: TileRect { x:20, y:30, width:400, height:400 } };
        let arc = layout.arc();
        let x = arc.x + arc.width;
        let y = arc.y + arc.height / 2;
        assert!(matches!(controls.pointer(pointer(PointerPhase::Press, x, y), layout, Some(&state), false),
            Some(Action::Preview(21.0))));
        assert_eq!(command(controls.pointer(pointer(PointerPhase::Release, x, y), layout, Some(&state), false).unwrap()),
            Command::ClimateRange { low:21.0, high:21.0 });
    }

    #[test]
    fn arc_previews_but_submits_once_on_release_and_rejects_stale_or_cancelled_drags() {
        let mut controls = Controls::default();
        let mut state = single();
        let layout = Layout { rect: TileRect { x:20, y:30, width:400, height:400 } };
        let arc = layout.arc();
        let (left, top, cx, cy) = (arc.x, arc.y, arc.x + arc.width/2, arc.y + arc.height/2);
        assert!(matches!(controls.pointer(pointer(PointerPhase::Press, left, cy), layout, Some(&state), false),
            Some(Action::Preview(_))));
        assert!(matches!(controls.pointer(pointer(PointerPhase::Move, cx, top), layout, Some(&state), false),
            Some(Action::Preview(17.5))));
        assert_eq!(command(controls.pointer(pointer(PointerPhase::Release, cx, top), layout, Some(&state), false).unwrap()),
            Command::ClimateTemperature(17.5));
        assert!(controls.pointer(pointer(PointerPhase::Release, cx, top), layout, Some(&state), false).is_none());
        controls.pointer(pointer(PointerPhase::Press, left, cy), layout, Some(&state), false);
        assert!(controls.pointer(Event {kind:EVENT_POINTER, ..Event::default()},layout,Some(&state),false).is_none());
        assert!(controls.dragging(), "legacy touch notifications do not interrupt coordinate gestures");
        state.climate.as_mut().unwrap().temperature = Some(21.0);
        assert!(matches!(controls.pointer(pointer(PointerPhase::Release, cx, top), layout, Some(&state), false),
            Some(Action::Message(_))));
        controls.pointer(pointer(PointerPhase::Press, left, cy), layout, Some(&state), false);
        controls.cancel();
        assert!(controls.pointer(pointer(PointerPhase::Release, cx, top), layout, Some(&state), false).is_none());
        assert!(controls.pointer(pointer(PointerPhase::Press, cx, cy), layout, Some(&state), false).is_none());
    }

    #[test]
    fn pending_commands_report_rejection_timeout_and_reconnect_without_retrying() {
        struct T { sends: usize }
        impl Transport for T {
            type Error = ();
            fn exchange(&mut self, request: &[u8], response: &mut [u8]) -> core::result::Result<usize, ()> {
                assert_eq!(request[1], ha_commands::SEND);
                self.sends += 1;
                Ok(document_wire::encode_response(response, request[1], 0, &9u64.to_le_bytes()).unwrap())
            }
        }
        let _guard = DRAW_TEST.lock().unwrap();
        *DRAW.lock().unwrap() = DrawState::default();
        let api = live_api();
        let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
        let mut pending = climate::Commands::default();
        let mut transport = T { sends:0 };
        let cmd = Command::ClimateTemperature(21.0);
        pending.send(&app, &mut transport, Some(1), Some("climate.room"), &cmd, Some(0)).unwrap();
        pending.send(&app, &mut transport, Some(1), Some("climate.room"), &cmd, Some(1)).unwrap();
        assert_eq!(transport.sends, 1);
        assert_eq!(pending.ingest(br#"{"type":"result","id":8,"success":false}"#).unwrap(), None);
        assert!(pending.ingest(br#"{"type":"result","id":9,"success":false}"#).unwrap().unwrap().contains("rejected"));
        pending.send(&app, &mut transport, Some(1), Some("climate.room"), &cmd, Some(0)).unwrap();
        assert!(pending.tick(Some(1), Some(30_000_000_000)).unwrap().contains("timed out"));
        assert_eq!(pending.tick(Some(1), Some(60_000_000_000)), None);
        pending.send(&app, &mut transport, Some(1), Some("climate.room"), &cmd, Some(0)).unwrap();
        assert!(pending.tick(Some(2), Some(1)).unwrap().contains("outcome unknown"));
        assert_eq!(transport.sends, 3);
    }

    #[test]
    fn actual_browse_dispatches_climate_commands_and_waits_for_authoritative_state() {
        struct T {
            inbox: Inbox, next_sub: u64, climate_sub: u64, sent: Vec<Command>,
            rendered: Vec<f64>, phase: u8, steps: u32, reject: bool, following: VecDeque<Vec<u8>>,
            drag: bool, inline: bool, gesture_step: u8, layout: Layout, previews: Vec<f64>, duplicate: bool,
        }
        impl T {
            fn queue(&mut self, data: Vec<u8>) {
                if self.inbox.is_empty() { self.inbox.push(data).unwrap(); }
                else { self.following.push_back(data); }
            }
        }
        impl Transport for T {
            type Error = ();
            fn exchange(&mut self, request: &[u8], response: &mut [u8]) -> core::result::Result<usize, ()> {
                let op = request[1];
                if op == ha_subscriptions::SUBSCRIBE_FRESH {
                    let Some(ha_subscriptions::Request::SubscribeFresh { entity, .. }) = ha_subscriptions::decode(request)
                        else { panic!("unexpected subscription") };
                    self.next_sub += 1;
                    let id = self.next_sub;
                    self.queue(serde_json::to_vec(&serde_json::json!({"id":id,"type":"result","success":true})).unwrap());
                    let mut entities = serde_json::Map::new();
                    entities.insert(entity.into(), if entity == "climate.room" {
                        self.climate_sub = id;
                        serde_json::json!({"s":"heat","a":{"temperature":20,"current_temperature":19,"min_temp":5,"max_temp":30}})
                    } else { serde_json::json!({"s":"80","a":{}}) });
                    self.queue(serde_json::to_vec(&serde_json::json!({
                        "type":"event","id":id,"event":{"a":entities},
                    })).unwrap());
                    return Ok(document_wire::encode_response(response, op, 0, &id.to_le_bytes()).unwrap());
                }
                if op == ha_commands::SEND {
                    let (_, entity, command) = ha_commands::decode(request).unwrap();
                    assert_eq!(entity, "climate.room");
                    self.sent.push(command);
                    self.queue(serde_json::to_vec(&serde_json::json!({
                        "type":"result","id":100,"success":!self.reject,
                    })).unwrap());
                    return Ok(document_wire::encode_response(response, op, 0, &100u64.to_le_bytes()).unwrap());
                }
                let size = self.inbox.dispatch(Some(1), 1, Connection::Ready, request, response).ok_or(())?;
                if op == ha_events::ACK && self.inbox.is_empty() && let Some(data) = self.following.pop_front() {
                    self.inbox.push(data).unwrap();
                }
                Ok(size)
            }
        }
        impl DesktopTransport for T {
            fn draw_panel(&mut self, renderer: &mut render::Renderer, app: &App<'_>, grid: Option<&Grid>,
                status: &str, generation: u32, live: Option<&EntityDriver>, fonts: &visual::Fonts<'_>,
                battery: Option<i32>, energy: Option<&energy::Energy>, minute: Option<i64>) -> Result<()> {
                if let Some(value) = live.and_then(|driver| driver.get("climate.room").ok().flatten())
                    .and_then(|sub| sub.state()).and_then(|state| state.climate.as_ref()).and_then(|state| state.temperature)
                {
                    self.rendered.push(value);
                }
                renderer.draw(app, grid, status, generation, live, fonts, battery, None, energy, minute)
            }
            fn preview_climate(&mut self, app: &App<'_>, slot: u8, layout: climate::Layout, value: f64, ratio: i16) -> Result<()> {
                assert!(self.sent.is_empty(), "drag preview must not send commands");
                assert_eq!(slot, climate::BODY_SLOT);
                assert_eq!(layout.rect, self.layout.rect);
                assert!((0..=1000).contains(&ratio));
                self.previews.push(value);
                let (x, y) = layout.target();
                app.text(x,y,0xA7B2BD,&climate::preview_text(value))
            }
            fn draw_climate(&mut self, app: &App<'_>, popup: &mut climate::Popup, size: (u32,u32),
                fonts: &visual::Fonts<'_>, state: Option<&EntityState>, base: u32) -> Result<()> {
                if let Some(value) = state.and_then(|state| state.climate.as_ref()).and_then(|state| state.temperature) {
                    self.rendered.push(value);
                }
                popup.draw(app, fonts, size, state, base)
            }
            fn next_ui_event(&mut self, _: &App<'_>, _: u32) -> Result<Event> {
                self.steps += 1;
                assert!(self.steps < 60, "climate interactions must progress through browse");
                let has_text = |text: &str| DRAW.lock().unwrap().texts.iter().any(|value| value.contains(text));
                let id = match self.phase {
                    0 if !self.rendered.is_empty() => {
                        self.phase = 1;
                        if self.inline { None } else { Some(button_base(0)?) }
                    }
                    1 if !self.rendered.is_empty() => {
                        if self.drag || self.inline {
                            let arc = self.layout.arc();
                            let (phase,x,y) = if self.drag {
                                match self.gesture_step {
                                    0 => (PointerPhase::Press,arc.x,arc.y+arc.height/2),
                                    1 => (PointerPhase::Move,arc.x+arc.width/2,arc.y),
                                    _ => (PointerPhase::Release,arc.x+arc.width/2,arc.y),
                                }
                            } else {
                                let button = self.layout.button(PLUS);
                                (if self.gesture_step == 0 {PointerPhase::Press} else {PointerPhase::Release},
                                    button.x + button.width/2, button.y + button.height/2)
                            };
                            self.gesture_step += 1;
                            if phase == PointerPhase::Release {
                                assert_eq!(self.previews.len(),if self.drag {2} else {0});
                                self.phase = 2;
                            }
                            return Ok(pointer(phase,x,y));
                        }
                        self.phase = 2;
                        Some(button_base(1)? + PLUS)
                    }
                    2 if self.inline && !self.duplicate => {
                        self.duplicate = true;
                        Some(button_base(0)?)
                    }
                    2 if has_text(if self.reject { "rejected" } else { "accepted" }) => {
                        assert!(self.rendered.iter().all(|&value| value == 20.0), "no optimistic target updates");
                        assert_eq!(self.sent, [Command::ClimateTemperature(if self.drag {17.5} else {20.5})]);
                        self.phase = 3;
                        if !self.reject {
                            self.queue(serde_json::to_vec(&serde_json::json!({
                                "type":"event","id":self.climate_sub,
                                "event":{"c":{"climate.room":{"+":{"a":{"temperature":20.5}}}}},
                            })).unwrap());
                        }
                        None
                    }
                    3 if self.reject || self.rendered.last() == Some(&20.5) => {
                        if self.inline {
                            assert!(!has_text("Climate controls"), "release click must not open a popup");
                            self.phase = 5;
                            return Ok(Event { kind:EVENT_BUTTON, value:CLOSE_BUTTON, ..Event::default() });
                        }
                        self.phase = 4;
                        Some(button_base(1)? + climate::CLOSE)
                    }
                    4 => {
                        self.phase = 5;
                        Some(button_base(1)? + PLUS)
                    }
                    5 => Some(CLOSE_BUTTON),
                    _ => None,
                };
                Ok(id.map_or(Event::default(), |value| Event {kind:EVENT_BUTTON, value, ..Event::default()}))
            }
        }
        let _guard = DRAW_TEST.lock().unwrap();
        for (reject,drag,inline) in [(false,false,false),(true,false,false),(false,true,false),(false,true,true),(false,false,true)] {
            *DRAW.lock().unwrap() = DrawState::default();
            let api = live_api();
            let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
            let grid = Grid::from_json(&serde_json::to_vec(&serde_json::json!([{
                "type":17,"title":"Room","entity_id":"climate.room",
                "span_w":if inline {3} else {1},"span_h":if inline {3} else {1},
            }])).unwrap()).unwrap();
            let layout = if inline { Layout {rect:layout_tiles(&grid,1280,800)[0].rect} } else {
                climate::Popup::layout((1280,800))
            };
            let mut inbox = Inbox::default();
            inbox.clear().unwrap();
            let mut transport = T { inbox, next_sub:1, climate_sub:0, sent:Vec::new(), rendered:Vec::new(),
                phase:0, steps:0, reject, following:VecDeque::new(), drag, inline, gesture_step:0,
                layout, previews:Vec::new(), duplicate:false };
            browse(&app, &mut transport, grid, true, |_| false).unwrap();
            assert_eq!(transport.sent, [Command::ClimateTemperature(if drag {17.5} else {20.5})],
                "stale popup clicks and release-generated tile clicks are ignored");
            assert_eq!(transport.phase, 5);
        }
    }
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
    visual::tile_live(
        &app,
        &fonts,
        TileRect { x: 10, y: 20, width: 140, height: 120 },
        &climate,
        None,
        Some(&climate_state),
        None,
        None,
        None,
    )
    .unwrap();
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
        detail: Some(hati_core::ha::EntityDetail::Weather { temperature: Some(12.5), condition: "sunny".into() }),
    };
    visual::tile_live(
        &app,
        &fonts,
        TileRect { x: 10, y: 20, width: 140, height: 120 },
        &weather,
        None,
        Some(&weather_state),
        None,
        None,
        None,
    )
    .unwrap();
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
        entity_id: "weather.home".into(),
        state: "sunny".into(),
        unit: Some("°C".into()),
        brightness: None,
        color_temperature: None,
        rgb: None,
        climate: None,
        detail: Some(hati_core::ha::EntityDetail::Weather { temperature: Some(12.5), condition: "sunny".into() }),
    };
    let forecast = hati_core::ha::EntityState {
        entity_id: "sensor.owm_onecall_daily".into(),
        state: "ok".into(),
        unit: None,
        brightness: None,
        color_temperature: None,
        rgb: None,
        climate: None,
        detail: Some(hati_core::ha::EntityDetail::DailyForecast(vec![hati_core::ha::ForecastDay {
            timestamp: 1_704_067_200,
            low: 2.0,
            high: 12.0,
            icon: "01d".into(),
            precipitation: None,
            probability: None,
        }])),
    };
    let tile = serde_json::json!({"type":12,"title":"Outside"});
    *DRAW.lock().unwrap() = DrawState::default();
    visual::tile_live(&app, &fonts, rect, &tile, None, Some(&weather), Some(&forecast), None, None).unwrap();
    {
        let state = DRAW.lock().unwrap();
        for expected in ["12.5 °C", "sunny", "Day 1", "12.0°C", "2.0°C"] {
            assert!(state.clipped.iter().any(|draw| draw.0 == expected), "missing {expected}");
        }
        assert!(state.clipped.iter().all(|draw| draw.3 >= rect.x
            && draw.4 >= rect.y
            && draw.3 + draw.5 as i32 <= rect.x + rect.width
            && draw.4 + draw.6 as i32 <= rect.y + rect.height));
    }
    *DRAW.lock().unwrap() = DrawState::default();
    visual::tile_live(&app, &fonts, rect, &tile, None, Some(&weather), None, None, None).unwrap();
    assert!(DRAW.lock().unwrap().clipped.iter().any(|draw| draw.0 == "Forecast unavailable"));
}

#[test]
fn screenshot_reference_pages_stay_in_bounds() {
    unsafe extern "C" fn now() -> i64 {
        1_797_843_300
    }
    unsafe extern "C" fn local(value: i64, out: *mut i64) -> i32 {
        unsafe {
            out.write(value + 3600);
        }
        0
    }
    static WALL: esp32os_app::raw::WallClockV1 = esp32os_app::raw::WallClockV1 {
        version: 1,
        struct_size: core::mem::size_of::<esp32os_app::raw::WallClockV1>() as u32,
        unix_seconds: now,
        local_seconds: local,
    };
    unsafe extern "C" fn interface(id: u32, version: u32, out: *mut *const c_void) -> i32 {
        if id == esp32os_app::CAP_WALL_CLOCK && version == 1 {
            unsafe {
                out.write(core::ptr::from_ref(&WALL).cast());
            }
            0
        } else {
            unsafe { visual_interface(id, version, out) }
        }
    }
    let _guard = DRAW_TEST.lock().unwrap();
    let mut api = visual_api();
    api.get_interface = interface;
    let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
    let fonts = visual::Fonts::load(&app).unwrap();
    let weather = hati_core::ha::EntityState {
        entity_id: "weather.home".into(),
        state: "cloudy".into(),
        unit: Some("°C".into()),
        brightness: None,
        color_temperature: None,
        rgb: None,
        climate: None,
        detail: Some(hati_core::ha::EntityDetail::Weather { temperature: Some(4.4), condition: "cloudy".into() }),
    };
    let forecast = hati_core::ha::EntityState {
        detail: Some(hati_core::ha::EntityDetail::DailyForecast(
            (0..8)
                .map(|day| hati_core::ha::ForecastDay {
                    timestamp: 1_797_843_300 + day * 86_400,
                    low: 2.9,
                    high: 8.1,
                    icon: if day == 0 {
                        "04d"
                    } else if day == 1 {
                        "02d"
                    } else {
                        "10d"
                    }
                    .into(),
                    precipitation: None,
                    probability: None,
                })
                .collect(),
        )),
        ..weather.clone()
    };
    for page in [0, 1] {
        let mut tiles = Vec::new();
        for (index, (title, icon)) in [
            ("Home", "home"),
            ("Office", "chair-rolling"),
            ("Cellar", "party-popper"),
            ("Bedroom", "bed"),
            ("Camera", "video"),
            ("Heating", "radiator"),
        ]
        .iter()
        .enumerate()
        {
            tiles.push(serde_json::json!({"type":if index == page { 10 } else { 4 },
                "title":title,"text_value":title,"text_value_font":1,"icon_name":icon,
                "col":index,"row":0,"bg_color":if index == page { 0x35205D } else { 0x353535 }}));
        }
        tiles
            .push(serde_json::json!({"type":9,"col":6,"row":0,"clock_flags":3,"bg_color":0x7D7070,"icon_name":"none"}));
        if page == 0 {
            tiles.extend(serde_json::from_str::<Vec<serde_json::Value>>(r#"[
                {"type":12,"title":"Openweathermap","col":0,"row":1,"span_w":2,"span_h":2,"bg_color":3487029},
                {"type":4,"title":"Weather","icon_name":"weather-partly-cloudy","col":2,"row":1},
                {"type":4,"title":"Gallery","icon_name":"none","col":2,"row":2},
                {"type":20,"col":3,"row":1,"span_w":2,"span_h":2},
                {"type":1,"title":"Outside","col":5,"row":1,"sensor_unit":"°C","sensor_decimals":1,"bg_color":3487029},
                {"type":7,"col":6,"row":1},{"type":1,"title":"Pool Upper","col":5,"row":2,"span_w":2,"sensor_unit":"°C"},
                {"type":1,"title":"Pool Lower","col":5,"row":3,"span_w":2,"sensor_unit":"°C"},
                {"type":5,"title":"Carport","col":0,"row":3,"icon_name":"string-lights"},
                {"type":5,"title":"Terrace","col":1,"row":3,"icon_name":"string-lights"},
                {"type":4,"title":"Home","col":2,"row":3,"icon_name":"home"}
            ]"#).unwrap());
            for (col, title, color) in [
                (0, "Solar generated", 0x999900),
                (1, "Grid Imported (kWh)", 0xA36815),
                (2, "Battery charged", 0x24CE13),
                (3, "Battery discharged", 0x2E8522),
                (4, "House consumed", 0xBE252A),
                (6, "Grid Exported", 0x808C29),
            ] {
                tiles.push(
                    serde_json::json!({"type":14,"col":col,"row":4,"title":title,"sensor_unit":"kWh","bg_color":color}),
                );
            }
        } else {
            tiles.extend(
                serde_json::from_str::<Vec<serde_json::Value>>(
                    r#"[
                {"type":5,"title":"Monitors","col":0,"row":1,"icon_name":"power-socket-eu"},
                {"type":5,"title":"Mf0","col":1,"row":1,"icon_name":"power-socket-eu"},
                {"type":5,"title":"LCD Backlight","col":2,"row":1,"icon_name":"none"},
                {"type":5,"title":"Door","col":0,"row":2,"icon_name":"power-socket-eu"},
                {"type":5,"title":"Laptop","col":1,"row":2,"icon_name":"power-socket-eu"},
                {"type":1,"title":"Outside","col":2,"row":2,"sensor_unit":"°C","sensor_decimals":1},
                {"type":17,"title":"Office","col":3,"row":1,"span_w":2,"span_h":2},
                {"type":15,"title":"Media player","col":5,"row":1,"span_w":2,"span_h":2},
                {"type":12,"title":"Openweathermap","col":0,"row":3,"span_w":7,"span_h":2}
            ]"#,
                )
                .unwrap(),
            );
        }
        let grid = Grid::from_json(&serde_json::to_vec(&tiles).unwrap()).unwrap();
        *DRAW.lock().unwrap() = DrawState::default();
        for tile in layout_tiles(&grid, 1280, 800) {
            let first_rectangle = DRAW.lock().unwrap().rectangles.len();
            let kind = tile.data["type"].as_i64().unwrap();
            let mut state = weather.clone();
            if kind != 12 {
                state.detail = None;
            }
            state.state = match kind {
                5 if tile.data["title"] == "Monitors" => "on",
                5 | 17 => "off",
                15 => "unavailable",
                1 => "4.1",
                _ => "cloudy",
            }
            .into();
            if kind == 17 {
                state.climate = Some(hati_core::ha::ClimateState {
                    current_temperature: Some(20.5),
                    temperature: None,
                    target_temp_low: None,
                    target_temp_high: None,
                    min_temp: None,
                    max_temp: None,
                    target_temp_step: None,
                    action: None,
                    modes: Vec::new(),
                });
            }
            let battery = hati_core::ha::EntityState { state: "10".into(), ..state.clone() };
            visual::tile_live(
                &app,
                &fonts,
                tile.rect,
                tile.data,
                None,
                if matches!(kind, 1 | 5 | 12 | 15 | 17) { Some(&state) } else { None },
                if kind == 12 {
                    Some(&forecast)
                } else if kind == 17 {
                    Some(&battery)
                } else {
                    None
                },
                None,
                Some(energy::Display::Value(2.9)),
            )
            .unwrap();
            if kind == 9 {
                visual::clock(&app, &fonts, tile.rect, tile.data, Some(100)).unwrap();
            }
            if kind == 7 {
                visual::settings_battery(&app, &fonts, tile.rect, tile.data, Some(100)).unwrap();
            }
            assert!(
                DRAW.lock().unwrap().rectangles[first_rectangle..].iter().all(|(x, y, w, h, _)| *x >= tile.rect.x
                    && *y >= tile.rect.y
                    && *x + *w as i32 <= tile.rect.x + tile.rect.width
                    && *y + *h as i32 <= tile.rect.y + tile.rect.height),
                "tile {kind} paints outside its bounds"
            );
        }
        let draw = DRAW.lock().unwrap();
        assert!(
            draw.rectangles
                .iter()
                .all(|(x, y, w, h, _)| *x >= 0 && *y >= 0 && *x + *w as i32 <= 1280 && *y + *h as i32 <= 800)
        );
        assert!(draw.buttons.is_empty());
        if let Some(directory) = std::env::var_os("HATI_RENDER_OUTPUT") {
            let path = std::path::PathBuf::from(directory).join(format!("page-{page}.json"));
            std::fs::write(path, serde_json::to_vec(&draw.paints).unwrap()).unwrap();
        }
    }
}

#[test]
fn screenshot_energy_switch_and_dart_artwork_preserve_values_and_hit_targets() {
    let _guard = DRAW_TEST.lock().unwrap();
    let api = visual_api();
    let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
    let fonts = visual::Fonts::load(&app).unwrap();
    let rect = TileRect { x: 8, y: 8, width: 174, height: 152 };
    *DRAW.lock().unwrap() = DrawState::default();
    visual::tile_live(
        &app,
        &fonts,
        rect,
        &serde_json::json!({
            "type":14,"title":"Grid Imported (kWh)","sensor_unit":"kWh","sensor_decimals":1,
        }),
        None,
        None,
        None,
        None,
        Some(energy::Display::Value(2.9)),
    )
    .unwrap();
    {
        let state = DRAW.lock().unwrap();
        let value = state.paints.iter().find(|draw| draw[0] == "text" && draw[5] == "2.9").unwrap();
        assert_eq!(value[3], 2, "energy values need enough height for the large font's real line metrics");
        let unit = state.clipped.iter().find(|draw| draw.0 == "kWh").unwrap();
        assert!(unit.1 > rect.x + rect.width / 2 && unit.2 > rect.y + rect.height * 3 / 4);
    }
    *DRAW.lock().unwrap() = DrawState::default();
    visual::tile(
        &app,
        &fonts,
        rect,
        &serde_json::json!({"type":5,"title":"Light"}),
        Some(TILE_BUTTON_BASE),
        Some(("off", None)),
    )
    .unwrap();
    {
        let state = DRAW.lock().unwrap();
        assert_eq!(state.buttons, [TILE_BUTTON_BASE]);
        let rows: Vec<_> = state.rectangles.iter().filter(|draw| draw.4 == 0x2A2A2A).collect();
        assert!(rows.len() > 2);
        assert!(
            rows.iter().map(|draw| draw.2).min() < rows.iter().map(|draw| draw.2).max(),
            "the switch track must have rounded ends, not a rectangular fill"
        );
    }
    *DRAW.lock().unwrap() = DrawState::default();
    let rect = TileRect { width: 360, height: 310, ..rect };
    visual::tile(&app, &fonts, rect, &serde_json::json!({"type":20}), None, None).unwrap();
    let state = DRAW.lock().unwrap();
    assert!(state.clipped.iter().any(|draw| draw.0 == "Darts"));
    let (cx, cy) = (rect.x + rect.width / 2, rect.y + rect.height / 2);
    for (offset, expected) in [(0, 0xC83232), (10, 0x288A55), (24, 0xC83232), (32, 0xE8D086), (40, 0x161616)] {
        let pixel = state
            .rectangles
            .iter()
            .rev()
            .find(|(x, y, w, h, _)| {
                cx + offset >= *x && cx + offset < *x + *w as i32 && cy >= *y && cy < *y + *h as i32
            })
            .unwrap();
        assert_eq!(pixel.4, expected);
    }
    assert!(state.buttons.is_empty(), "Dart artwork must not introduce a new launch action");
}

#[test]
fn screenshot_weather_cards_use_condition_header_and_readable_daily_icons() {
    let _guard = DRAW_TEST.lock().unwrap();
    let api = visual_api();
    let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
    let fonts = visual::Fonts::load(&app).unwrap();
    let weather = hati_core::ha::EntityState {
        entity_id: "weather.home".into(),
        state: "cloudy".into(),
        unit: Some("°C".into()),
        brightness: None,
        color_temperature: None,
        rgb: None,
        climate: None,
        detail: Some(hati_core::ha::EntityDetail::Weather { temperature: Some(4.4), condition: "cloudy".into() }),
    };
    let forecast = hati_core::ha::EntityState {
        detail: Some(hati_core::ha::EntityDetail::DailyForecast(
            (0..8)
                .map(|day| hati_core::ha::ForecastDay {
                    timestamp: 1_704_067_200 + day * 86_400,
                    low: 2.9,
                    high: 8.1,
                    icon: "04d".into(),
                    precipitation: None,
                    probability: None,
                })
                .collect(),
        )),
        ..weather.clone()
    };
    for (width, count) in [(360, 4), (1264, 8)] {
        *DRAW.lock().unwrap() = DrawState::default();
        let rect = TileRect { x: 8, y: 166, width, height: 310 };
        visual::tile_live(
            &app,
            &fonts,
            rect,
            &serde_json::json!({"type":12,"title":"Openweathermap"}),
            None,
            Some(&weather),
            Some(&forecast),
            None,
            None,
        )
        .unwrap();
        let state = DRAW.lock().unwrap();
        let title = state.clipped.iter().find(|draw| draw.0 == "Openweathermap").unwrap();
        let temperature = state.clipped.iter().find(|draw| draw.0 == "4.4 °C").unwrap();
        assert!(title.1 >= rect.x + rect.width / 2);
        assert!(temperature.1 < rect.x + rect.width / 2 && temperature.2 < rect.y + 48);
        assert_eq!(state.clipped.iter().filter(|draw| draw.0 == "8.1°C").count(), count);
        assert!(
            state
                .rectangles
                .iter()
                .any(|(x, y, _, _, color)| *color == 0xFFFFFF && *x < rect.x + 56 && *y < rect.y + 56)
        );
        assert!(state.rectangles.iter().any(|(_, y, _, _, color)| *color == 0xFFFFFF
            && *y >= rect.y + rect.height - 65
            && *y < rect.y + rect.height - 48));
        assert!(state.rectangles.iter().all(|(x, y, w, h, _)| *x >= rect.x
            && *y >= rect.y
            && *x + *w as i32 <= rect.x + rect.width
            && *y + *h as i32 <= rect.y + rect.height));
    }
}

#[test]
fn screenshot_climate_and_unavailable_media_keep_visual_structure_without_controls() {
    let _guard = DRAW_TEST.lock().unwrap();
    let api = visual_api();
    let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
    let fonts = visual::Fonts::load(&app).unwrap();
    let rect = TileRect { x: 550, y: 166, width: 360, height: 310 };
    let state = hati_core::ha::EntityState {
        entity_id: "climate.room".into(),
        state: "off".into(),
        unit: Some("°C".into()),
        brightness: None,
        color_temperature: None,
        rgb: None,
        detail: None,
        climate: Some(hati_core::ha::ClimateState {
            current_temperature: Some(20.5),
            temperature: None,
            target_temp_low: None,
            target_temp_high: None,
            min_temp: None,
            max_temp: None,
            target_temp_step: None,
            action: None,
            modes: Vec::new(),
        }),
    };
    *DRAW.lock().unwrap() = DrawState::default();
    visual::tile_live(
        &app,
        &fonts,
        rect,
        &serde_json::json!({"type":17,"title":"Office"}),
        None,
        Some(&state),
        None,
        None,
        None,
    )
    .unwrap();
    {
        let drawn = DRAW.lock().unwrap();
        let current = drawn.clipped.iter().find(|draw| draw.0 == "20.5").unwrap();
        assert!(current.2 > rect.y + rect.height / 3);
        assert!(drawn.rectangles.iter().filter(|draw| draw.4 == 0x777777).count() > 20);
        for caption in ["-", "+", "16°", "21°", "--"] {
            assert!(drawn.clipped.iter().any(|draw| draw.0 == caption), "missing {caption}");
        }
        assert!(drawn.buttons.is_empty());
    }
    let arc = climate::Layout { rect }.arc();
    let thickness = arc.width / 10;
    let radius = (arc.width - thickness) / 2;
    let diagonal = radius * 707 / 1000;
    let mut adjustable = state.clone();
    adjustable.state = "heat".into();
    let climate = adjustable.climate.as_mut().unwrap();
    climate.current_temperature = None;
    climate.min_temp = Some(5.0);
    climate.max_temp = Some(35.0);
    for (target, dx, dy) in [(5.0, -diagonal, diagonal), (20.0, 0, -radius), (35.0, diagonal, diagonal)] {
        adjustable.climate.as_mut().unwrap().temperature = Some(target);
        *DRAW.lock().unwrap() = DrawState::default();
        visual::climate_tile(&app, &fonts, rect, &serde_json::Value::Null, Some(&adjustable), None).unwrap();
        let drawn = DRAW.lock().unwrap();
        let color_at = |px, py| drawn.rectangles.iter().rev().find(|(x, y, w, h, _)|
            px >= *x && py >= *y && px < *x + *w as i32 && py < *y + *h as i32).map(|draw| draw.4);
        let (cx, cy) = (arc.x + arc.width / 2 + dx, arc.y + arc.height / 2 + dy);
        assert_eq!(color_at(cx, cy), Some(0xFFFFFF), "target {target} needs a white drag handle");
        assert_eq!(color_at(cx + (thickness + 10) / 2 - 2, cy), Some(0xFFB84D),
            "the drag handle needs an orange border at target {target}");
    }
    *DRAW.lock().unwrap() = DrawState::default();
    let unavailable = hati_core::ha::EntityState { state: "unavailable".into(), climate: None, ..state };
    visual::tile_live(
        &app,
        &fonts,
        rect,
        &serde_json::json!({"type":15,"title":"Media"}),
        None,
        Some(&unavailable),
        None,
        None,
        None,
    )
    .unwrap();
    let drawn = DRAW.lock().unwrap();
    assert!(drawn.clipped.iter().any(|draw| draw.0 == "unavailable"));
    assert!(drawn.clipped.iter().any(|draw| draw.0 == "--%"));
    assert!(drawn.rectangles.iter().any(|draw| draw.4 == 0x183B52));
    assert!(
        !drawn.rectangles.iter().any(|draw| draw.4 == 0x26A69A && draw.3 == 12),
        "unknown volume must not be shown as a half-filled slider"
    );
    assert!(drawn.buttons.is_empty());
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
        entity_id: "weather.home".into(),
        state: "sunny".into(),
        unit: Some("°C".into()),
        brightness: None,
        color_temperature: None,
        rgb: None,
        climate: None,
        detail: Some(hati_core::ha::EntityDetail::Weather { temperature: Some(12.5), condition: "sunny".into() }),
    };
    let forecast = hati_core::ha::EntityState {
        entity_id: "sensor.owm_onecall_daily".into(),
        state: "ok".into(),
        unit: None,
        brightness: None,
        color_temperature: None,
        rgb: None,
        climate: None,
        detail: Some(hati_core::ha::EntityDetail::DailyForecast(vec![
            hati_core::ha::ForecastDay {
                timestamp: 1_704_067_200,
                low: 2.0,
                high: 12.0,
                icon: "01d".into(),
                precipitation: Some(3.5),
                probability: Some(60.0),
            },
            hati_core::ha::ForecastDay {
                timestamp: 1_704_153_600,
                low: -1.0,
                high: 5.0,
                icon: "10d".into(),
                precipitation: None,
                probability: None,
            },
        ])),
    };
    let hourly = hati_core::ha::EntityState {
        entity_id: "sensor.owm_onecall_hourly".into(),
        state: "ok".into(),
        unit: None,
        brightness: None,
        color_temperature: None,
        rgb: None,
        climate: None,
        detail: Some(hati_core::ha::EntityDetail::HourlyForecast(vec![
            hati_core::ha::ForecastHour { timestamp: 1_704_067_200, temperature: 2.0 },
            hati_core::ha::ForecastHour { timestamp: 1_704_070_800, temperature: 3.0 },
        ])),
    };
    visual::tile_live(
        &app,
        &fonts,
        rect,
        &serde_json::json!({"type":12,"title":"Outside"}),
        None,
        Some(&weather),
        Some(&forecast),
        Some(&hourly),
        None,
    )
    .unwrap();
    let state = DRAW.lock().unwrap();
    for expected in ["12.5 °C", "12.0 °C", "2.0 °C", "3.5 mm", "60 %", "-- mm", "-- %", "Hourly forecast unavailable"]
    {
        assert!(state.clipped.iter().any(|draw| draw.0 == expected), "missing {expected}");
    }
    let title = state.clipped.iter().find(|draw| draw.0 == "Outside").unwrap();
    assert!(title.1 >= rect.x + rect.width / 2);
    assert!(state.rectangles.iter().any(|(x, y, _, _, color)| *x >= rect.x + 8
        && *x < rect.x + 56
        && *y >= rect.y + 42
        && *y < rect.y + 58
        && *color == 0xFFFFFF));
    for offset in [108, 225, 355, 445] {
        assert!(state.rectangles.iter().any(|entry| entry.1 == rect.y + offset && entry.4 == 0x3A4A5A));
    }
    let icons: Vec<Vec<_>> = [8, 8 + (rect.width - 16) / 2]
        .into_iter()
        .map(|column| {
            let left = rect.x + column + ((rect.width - 16) / 2 - 48) / 2;
            state
                .rectangles
                .iter()
                .filter(|(x, y, _, _, _)| *x >= left && *x < left + 48 && *y >= rect.y + 130 && *y < rect.y + 178)
                .map(|(x, y, width, height, color)| (*x - left, *y - rect.y, *width, *height, *color))
                .collect()
        })
        .collect();
    assert!(!icons[0].is_empty());
    assert!(!icons[1].is_empty());
    assert!(icons[0].iter().any(|(_, y, _, _, _)| *y >= 162));
    assert_ne!(icons[0], icons[1]);
    assert!(state.rectangles.iter().any(|entry| entry.4 == 0x2996F3));
    assert!(!state.rectangles.iter().any(|entry| entry.4 == 0xFFB73B));
    assert!(state.rectangles.iter().all(|(x, y, width, height, _)| *x >= rect.x
        && *y >= rect.y
        && *x + *width as i32 <= rect.x + rect.width
        && *y + *height as i32 <= rect.y + rect.height));
    drop(state);
    *DRAW.lock().unwrap() = DrawState::default();
    visual::tile_live(
        &app,
        &fonts,
        rect,
        &serde_json::json!({"type":12,"icon_name":"none"}),
        None,
        Some(&weather),
        Some(&forecast),
        None,
        None,
    )
    .unwrap();
    assert!(!DRAW.lock().unwrap().rectangles.iter().any(|(x, y, _, _, color)| *x >= rect.x + 8
        && *x < rect.x + 56
        && *y >= rect.y + 10
        && *y < rect.y + 58
        && *color == 0xFFFFFF));
    *DRAW.lock().unwrap() = DrawState::default();
    let compact = TileRect { x: 10, y: 20, width: 600, height: 320 };
    visual::tile_live(
        &app,
        &fonts,
        compact,
        &serde_json::json!({"type":12}),
        None,
        Some(&weather),
        Some(&forecast),
        None,
        None,
    )
    .unwrap();
    let state = DRAW.lock().unwrap();
    assert!(state.clipped.iter().any(|draw| draw.0 == "60%"));
    assert!(state.rectangles.iter().all(|(x, y, width, height, _)| *x >= compact.x
        && *y >= compact.y
        && *x + *width as i32 <= compact.x + compact.width
        && *y + *height as i32 <= compact.y + compact.height));
    drop(state);
    *DRAW.lock().unwrap() = DrawState::default();
    let small = TileRect { x: 10, y: 20, width: 300, height: 220 };
    visual::tile_live(
        &app,
        &fonts,
        small,
        &serde_json::json!({"type":12}),
        None,
        Some(&weather),
        Some(&forecast),
        None,
        None,
    )
    .unwrap();
    let state = DRAW.lock().unwrap();
    assert!(state.rectangles.iter().any(|(_, y, _, _, color)| *y >= small.y + small.height - 72
        && *y < small.y + small.height - 56
        && *color == 0xFFFFFF));
    for expected in ["12.0°C", "2.0°C"] {
        assert!(state.clipped.iter().any(|draw| draw.0 == expected), "missing {expected}");
    }
}

#[test]
fn desktop_subscribes_hourly_for_a_large_weather_tile() {
    let grid =
        Grid::from_json(br#"[{"type":12,"entity_id":"weather.home","col":0,"row":0,"span_w":7,"span_h":5}]"#).unwrap();
    assert_eq!(
        visible_entities(Some(&grid), 1280, 736),
        ["weather.home", "sensor.owm_onecall_daily", "sensor.owm_onecall_hourly"]
    );
    let grid = Grid::from_json(br#"[{"type":12,"entity_id":"weather.home","col":0,"row":0}]"#).unwrap();
    assert_eq!(visible_entities(Some(&grid), 1280, 736), ["weather.home", "sensor.owm_onecall_daily"]);
    let grid = Grid::from_json(
        br#"[
        {"type":12,"entity_id":"weather.home","col":0,"row":0,"span_w":7,"span_h":4},
        {"type":1,"entity_id":"sensor.owm_onecall_hourly","col":0,"row":4}
    ]"#,
    )
    .unwrap();
    assert!(visible_entities(Some(&grid), 1280, 736).iter().any(|id| id == "sensor.owm_onecall_hourly"));
}

#[test]
fn large_weather_tile_draws_hourly_forecast_and_keeps_live_updates() {
    unsafe extern "C" fn now() -> i64 {
        1_704_067_200
    }
    unsafe extern "C" fn local(value: i64, output: *mut i64) -> i32 {
        unsafe {
            output.write(value);
        }
        0
    }
    static WALL: esp32os_app::raw::WallClockV1 = esp32os_app::raw::WallClockV1 {
        version: 1,
        struct_size: core::mem::size_of::<esp32os_app::raw::WallClockV1>() as u32,
        unix_seconds: now,
        local_seconds: local,
    };
    unsafe extern "C" fn interface(id: u32, version: u32, output: *mut *const c_void) -> i32 {
        if id == esp32os_app::CAP_WALL_CLOCK && version == 1 {
            unsafe {
                output.write(core::ptr::from_ref(&WALL).cast());
            }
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
                let Some(ha_subscriptions::Request::SubscribeFresh { entity, .. }) = ha_subscriptions::decode(request)
                else {
                    return Err(());
                };
                let id = self.entities.len() as u64 + 2;
                self.entities.push(entity.into());
                self.inbox
                    .push(format!(r#"{{"id":{id},"type":"result","success":true}}"#).into_bytes())
                    .map_err(|_| ())?;
                let attributes = match entity {
                    "weather.home" => String::from(r#"{"temperature":12.5,"temperature_unit":"°C"}"#),
                    "sensor.owm_onecall_daily" => {
                        String::from(r#"{"daily":[{"dt":1704067200,"temp":{"min":2,"max":12}}]}"#)
                    }
                    "sensor.owm_onecall_hourly" => {
                        let hours: Vec<_> = (0..48)
                            .map(|index| {
                                serde_json::json!({
                                    "dt": 1_704_067_200i64 + index * 3600, "temp": 4.0 + index as f64 / 10.0,
                                    "feels_like": 11.0, "pressure": 1012, "humidity": 82, "dew_point": 8.3,
                                    "uvi": 0.1, "clouds": 64, "visibility": 10000, "wind_speed": 2.1,
                                    "wind_deg": 185, "wind_gust": 3.5, "weather": [{"id": 804,
                                        "main": "Clouds", "description": "overcast clouds", "icon": "04d"}],
                                    "pop": 0.15, "rain": {"1h": 0.25}
                                })
                            })
                            .collect();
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
                if let Some(message) = self.following.pop_front() {
                    self.inbox.push(message).map_err(|_| ())?;
                }
            }
            Ok(size)
        }
    }
    impl DesktopTransport for WeatherTransport {
        fn next_ui_event(&mut self, _: &App<'_>, _: u32) -> Result<Event> {
            self.ticks += 1;
            Ok(if self.ticks == 20 {
                Event { kind: EVENT_BUTTON, value: CLOSE_BUTTON, ..Event::default() }
            } else {
                Event::default()
            })
        }
    }
    let _guard = DRAW_TEST.lock().unwrap();
    *DRAW.lock().unwrap() = DrawState::default();
    let mut api = live_api();
    api.get_interface = interface;
    let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
    let grid =
        Grid::from_json(br#"[{"type":12,"entity_id":"weather.home","col":0,"row":1,"span_w":7,"span_h":4}]"#).unwrap();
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
    assert!(
        state.texts.iter().any(|text| text == "Home Assistant live state connected"),
        "drawn: {:?}; logs: {:?}",
        state.texts,
        state.logs
    );
    assert!(state.rectangles.iter().filter(|rect| rect.4 == 0xFFB73B).all(|(x, y, width, height, _)| *x >= tile.x + 8
        && *x + *width as i32 <= tile.x + tile.width - 8
        && *y >= tile.y + 264
        && *y + *height as i32 <= tile.y + 324));
    assert!(!state.logs.iter().any(|message| message.contains("Cache(TooLarge)")));
}

#[test]
fn wled_displays_live_brightness_preset_and_supports_controls() {
    let _guard = DRAW_TEST.lock().unwrap();
    *DRAW.lock().unwrap() = DrawState::default();
    let api = visual_api();
    let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
    let fonts = visual::Fonts::load(&app).unwrap();
    let rect = TileRect { x: 10, y: 20, width: 200, height: 140 };
    let light = hati_core::ha::EntityState {
        entity_id: "light.strip".into(),
        state: "on".into(),
        unit: None,
        brightness: Some(128),
        color_temperature: None,
        rgb: None,
        climate: None,
        detail: None,
    };
    let preset = hati_core::ha::EntityState {
        entity_id: "select.strip_preset".into(),
        state: "Relax".into(),
        unit: None,
        brightness: None,
        color_temperature: None,
        rgb: None,
        climate: None,
        detail: None,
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
        entity_id: "media_player.room".into(),
        state: "playing".into(),
        unit: None,
        brightness: None,
        color_temperature: None,
        rgb: None,
        climate: None,
        detail: Some(hati_core::ha::EntityDetail::Media {
            title: "Track".into(),
            artist: "Artist".into(),
            volume: Some(0.42),
            muted: None,
        }),
    };
    visual::tile_live(
        &app,
        &fonts,
        TileRect { x: 10, y: 20, width: 200, height: 170 },
        &serde_json::json!({"type":15,"title":"Music"}),
        None,
        Some(&media),
        None,
        None,
        None,
    )
    .unwrap();
    let state = DRAW.lock().unwrap();
    for expected in ["Track", "Artist", "playing", "Volume 42%"] {
        assert!(state.clipped.iter().any(|draw| draw.0 == expected));
    }
}

#[test]
fn desktop_subscribes_and_draws_the_wled_preset_entity() {
    struct T {
        inbox: Inbox,
        queued: VecDeque<Vec<u8>>,
        next_id: u64,
        ticks: usize,
    }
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
                self.queued.push_back(
                    format!(
                        r#"{{"id":{id},"type":"event","event":{{"a":{{"{name}":{{"s":"{state}","a":{attrs}}}}}}}}}"#
                    )
                    .into_bytes(),
                );
                if self.inbox.is_empty() {
                    self.inbox.push(self.queued.pop_front().unwrap()).map_err(|_| ())?;
                }
                return Ok(document_wire::encode_response(
                    response,
                    ha_subscriptions::SUBSCRIBE_FRESH,
                    0,
                    &id.to_le_bytes(),
                )
                .unwrap());
            }
            let op = *request.get(1).ok_or(())?;
            let size = self.inbox.dispatch(Some(1), 1, Connection::Ready, request, response).ok_or(())?;
            if op == ha_events::ACK
                && self.inbox.is_empty()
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
            } else {
                Event::default()
            })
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
    for (kind, expected) in [(12, "Unavailable"), (14, "Energy statistics unavailable")] {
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
    let grid = Grid::from_json(
        br#"[
        {"type":9,"col":5,"row":0,"span_w":2},
        {"type":12,"title":"OpenWeatherMap","col":0,"row":1,"span_w":7,"span_h":4}
    ]"#,
    )
    .unwrap();
    draw_live(&app, Some(&grid), "Live updates stopped; see log", 0, None, &fonts, None, None, None).unwrap();
    let state = DRAW.lock().unwrap();
    assert!(state.clipped.iter().any(|draw| draw.0 == "Time unavailable"));
    assert!(state.clipped.iter().any(|draw| draw.0 == "Unavailable"));
}

#[test]
fn desktop_fetches_renders_and_releases_energy_statistics() {
    use core::sync::atomic::{AtomicU64, Ordering};
    static TICKS: AtomicU64 = AtomicU64::new(0);
    unsafe extern "C" fn monotonic() -> u64 {
        TICKS.load(Ordering::SeqCst)
    }
    unsafe extern "C" fn unix() -> i64 {
        1_704_067_200
    }
    unsafe extern "C" fn local(value: i64, out: *mut i64) -> i32 {
        unsafe {
            out.write(value);
        }
        0
    }
    static MONOTONIC: esp32os_app::raw::ClockV1 = esp32os_app::raw::ClockV1 {
        version: 1,
        struct_size: core::mem::size_of::<esp32os_app::raw::ClockV1>() as u32,
        monotonic_ns: monotonic,
    };
    static WALL: esp32os_app::raw::WallClockV1 = esp32os_app::raw::WallClockV1 {
        version: 1,
        struct_size: core::mem::size_of::<esp32os_app::raw::WallClockV1>() as u32,
        unix_seconds: unix,
        local_seconds: local,
    };
    unsafe extern "C" fn interface(id: u32, version: u32, out: *mut *const c_void) -> i32 {
        if version != 1 {
            return -34;
        }
        let value = match id {
            esp32os_app::CAP_CLOCK => core::ptr::from_ref(&MONOTONIC).cast(),
            esp32os_app::CAP_WALL_CLOCK => core::ptr::from_ref(&WALL).cast(),
            _ => return unsafe { visual_interface(id, version, out) },
        };
        unsafe {
            out.write(value);
        }
        0
    }
    struct T {
        inbox: Inbox,
        starts: usize,
        releases: usize,
        ticks: usize,
        running: bool,
    }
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
                    if !self.running {
                        body[5..].copy_from_slice(&12.345f64.to_le_bytes());
                    }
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
            } else {
                Event::default()
            })
        }
    }
    let _guard = DRAW_TEST.lock().unwrap();
    TICKS.store(0, Ordering::SeqCst);
    *DRAW.lock().unwrap() = DrawState::default();
    let mut api = visual_api();
    api.get_interface = interface;
    let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
    let grid = Grid::from_json(br#"[{"type":14,"entity_id":"sensor.energy","sensor_decimals":2,"sensor_unit":"kWh"}]"#)
        .unwrap();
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

mod energy_popup_behavior {
    use super::*;
    use core::sync::atomic::{AtomicBool, Ordering};
    use hati_core::ha_energy;

    static AUTUMN: AtomicBool = AtomicBool::new(false);
    unsafe extern "C" fn unix() -> i64 {
        if AUTUMN.load(Ordering::SeqCst) { 1_730_030_400 } else { 1_704_110_400 }
    }
    unsafe extern "C" fn local(value: i64, out: *mut i64) -> i32 {
        let offset = if !AUTUMN.load(Ordering::SeqCst) {
            0
        } else if value < 1_729_990_800 {
            7200
        } else {
            3600
        };
        unsafe {
            out.write(value + offset);
        }
        0
    }
    static WALL: esp32os_app::raw::WallClockV1 = esp32os_app::raw::WallClockV1 {
        version: 1,
        struct_size: core::mem::size_of::<esp32os_app::raw::WallClockV1>() as u32,
        unix_seconds: unix,
        local_seconds: local,
    };
    unsafe extern "C" fn interface(id: u32, version: u32, out: *mut *const c_void) -> i32 {
        let value: *const c_void = match (id, version) {
            (esp32os_app::CAP_WALL_CLOCK, 1) => core::ptr::from_ref(&WALL).cast(),
            (esp32os_app::CAP_AUDIO, 4) => core::ptr::from_ref(&AUDIO_V4).cast(),
            (esp32os_app::CAP_FONT_METRICS, 1) => core::ptr::from_ref(&METRICS).cast(),
            _ => return unsafe { live_interface(id, version, out) },
        };
        unsafe {
            out.write(value);
        }
        0
    }
    fn api() -> esp32os_app::raw::DiscoveryExtension {
        AUTUMN.store(false, Ordering::SeqCst);
        let mut api = visual_api();
        api.get_interface = interface;
        api
    }
    fn tile() -> serde_json::Value {
        serde_json::json!({"type":14,"entity_id":"sensor.energy","title":"Grid Imported (kWh)",
            "sensor_unit":"kWh","sensor_decimals":"1"})
    }
    fn prefs() -> serde_json::Value {
        serde_json::json!({"energy_sources":[{"type":"solar","stat_energy_from":"sensor.energy"}]})
    }
    #[derive(Default)]
    struct T {
        sent: Vec<serde_json::Value>,
        busy: bool,
    }
    impl Transport for T {
        type Error = ();
        fn exchange(&mut self, request: &[u8], response: &mut [u8]) -> core::result::Result<usize, ()> {
            let (epoch, request) = ha_energy::decode(request).ok_or(())?;
            assert_eq!(epoch, 1);
            if self.busy {
                return Ok(document_wire::encode_response(response, ha_energy::SEND, Error::BUSY.0, &[]).unwrap());
            }
            let id = self.sent.len() as u64 + 100;
            self.sent.push(serde_json::from_str(&ha_energy::message(id, &request).unwrap()).unwrap());
            Ok(document_wire::encode_response(response, ha_energy::SEND, 0, &id.to_le_bytes()).unwrap())
        }
    }
    fn reply(
        popup: &mut energy_popup::Popup,
        wall: &esp32os_app::WallClock<'_>,
        id: u64,
        value: serde_json::Value,
    ) -> Result<bool> {
        popup.ingest(
            &serde_json::to_vec(&serde_json::json!({
                "id":id,"type":"result","success":true,"result":value,
            }))
            .unwrap(),
            Some(wall),
        )
    }
    fn paint(popup: &energy_popup::Popup, app: &App<'_>) -> Vec<String> {
        *DRAW.lock().unwrap() = DrawState::default();
        popup.draw(app, &visual::fallback(), button_base(1).unwrap()).unwrap();
        DRAW.lock().unwrap().texts.clone()
    }

    #[test]
    fn hourly_chart_aggregates_signed_sources_and_preserves_missing_and_zero_bins() {
        let _guard = DRAW_TEST.lock().unwrap();
        let api = api();
        let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
        let wall = app.wall_clock().unwrap();
        let mut data = tile();
        data["entity_id"] = "consumption_total".into();
        data["sensor_decimals"] = "2".into();
        let mut popup = energy_popup::Popup::new(&data);
        let mut transport = T::default();
        popup.tick(&mut transport, 1, 0, Some(&wall)).unwrap();
        reply(&mut popup, &wall, 100, serde_json::json!({"energy_sources":[
            {"type":"grid","flow_from":[{"stat_energy_from":"sensor.in"}],"flow_to":[{"stat_energy_to":"sensor.out"}]},
            {"type":"solar","stat_energy_from":"sensor.solar"}
        ]})).unwrap();
        for (index, id, first, second) in
            [(0, "sensor.in", 3.0, 2.0), (1, "sensor.out", 0.5, 1.0), (2, "sensor.solar", 1.0, 1.0)]
        {
            popup.tick(&mut transport, 1, index + 1, Some(&wall)).unwrap();
            let request = transport.sent.last().unwrap();
            assert_eq!(request["statistic_ids"][0], id);
            assert_eq!(request["period"], "hour");
            reply(
                &mut popup,
                &wall,
                101 + index,
                serde_json::json!({id:[
                    {"start":1704067200000_i64,"change":first},
                    {"start":1704070800000_i64,"change":second},
                    {"start":1704074400000_i64,"change":0}
                ]}),
            )
            .unwrap();
            if index < 2 {
                assert!(!paint(&popup, &app).iter().any(|text| text == "5.50 kWh"));
            }
        }
        let texts = paint(&popup, &app);
        assert!(texts.iter().any(|text| text == "5.50 kWh"));
        assert!(texts.iter().any(|text| text == "Touch a bar for details"));
        let base = button_base(1).unwrap();
        assert!(DRAW.lock().unwrap().buttons.contains(&(base + 5)));
        assert!(!DRAW.lock().unwrap().buttons.contains(&(base + 6)));
        popup.action(3);
        assert!(paint(&popup, &app).iter().any(|text| text == "00:00 - 01:00: 3.50 kWh"));
        let requests = super::lvgl_settings::render_energy(&popup);
        let requests: Vec<_> = requests.iter().map(|request| esp32os_lvgl_protocol::decode_request(request).unwrap()).collect();
        assert!(requests.iter().any(|request| matches!(request, esp32os_lvgl_protocol::Request::OpenScene { title: "Energy" })));
        assert!(requests.iter().any(|request| matches!(request, esp32os_lvgl_protocol::Request::SceneLabelBox { text: "5.50 kWh", .. })));
        assert!(requests.iter().any(|request| matches!(request, esp32os_lvgl_protocol::Request::SceneButton { id: 203, .. })));
        assert!(requests.iter().any(|request| matches!(request, esp32os_lvgl_protocol::Request::SceneLabelBox { text: "00:00 - 01:00: 3.50 kWh", .. })));
        assert_eq!(requests.last(), Some(&esp32os_lvgl_protocol::Request::Close));
        popup.action(5);
        assert!(paint(&popup, &app).iter().any(|text| text == "02:00 - 03:00: 0.00 kWh"));
        assert_eq!(transport.sent.len(), 4);
    }

    #[test]
    fn empty_zero_and_negative_export_charts_remain_distinct() {
        let _guard = DRAW_TEST.lock().unwrap();
        let api = api();
        let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
        let wall = app.wall_clock().unwrap();
        for value in [None, Some(0), Some(2)] {
            let mut popup = energy_popup::Popup::new(&tile());
            let mut transport = T::default();
            popup.tick(&mut transport, 1, 0, Some(&wall)).unwrap();
            reply(
                &mut popup,
                &wall,
                100,
                serde_json::json!({"energy_sources":[
                    {"type":"grid","flow_to":[{"stat_energy_to":"sensor.energy"}]}
                ]}),
            )
            .unwrap();
            popup.tick(&mut transport, 1, 1, Some(&wall)).unwrap();
            let rows = value.map_or(
                serde_json::json!([]),
                |change| serde_json::json!([{"start":1704067200000_i64,"change":change}]),
            );
            reply(&mut popup, &wall, 101, serde_json::json!({"sensor.energy":rows})).unwrap();
            let texts = paint(&popup, &app);
            assert!(texts.iter().any(|text| text
                == match value {
                    None => "No energy statistics available",
                    Some(0) => "0.0 kWh",
                    _ => "-2.0 kWh",
                }));
            let draw = DRAW.lock().unwrap();
            assert_eq!(draw.buttons.contains(&(button_base(1).unwrap() + 3)), value.is_some());
            assert!(
                draw.rectangles
                    .iter()
                    .all(|&(x, y, w, h, _)| x >= 0 && y >= 0 && x as u32 + w <= 1280 && y as u32 + h <= 800)
            );
            drop(draw);
            let requests = super::lvgl_settings::render_energy(&popup);
            let requests: Vec<_> = requests.iter().map(|request| esp32os_lvgl_protocol::decode_request(request).unwrap()).collect();
            assert_eq!(
                requests.iter().any(|request| matches!(request, esp32os_lvgl_protocol::Request::SceneButton { id: 203, .. })),
                value.is_some()
            );
            assert!(requests.iter().any(|request| matches!(
                request,
                esp32os_lvgl_protocol::Request::SceneLabelBox { text, .. }
                    if *text == match value { None => "No energy statistics available", Some(0) => "0.0 kWh", _ => "-2.0 kWh" }
            )));
        }
    }

    #[test]
    fn week_chart_fetches_seven_bounded_days_and_keeps_days_without_data_empty() {
        let _guard = DRAW_TEST.lock().unwrap();
        let api = api();
        let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
        let wall = app.wall_clock().unwrap();
        let mut popup = energy_popup::Popup::new(&tile());
        popup.action(energy_popup::WEEK);
        let mut transport = T::default();
        popup.tick(&mut transport, 1, 0, Some(&wall)).unwrap();
        reply(&mut popup, &wall, 100, prefs()).unwrap();
        for day in 0..7 {
            popup.tick(&mut transport, 1, day + 1, Some(&wall)).unwrap();
            let rows = if day < 3 {
                serde_json::json!([])
            } else {
                serde_json::json!([{"start":(1_703_548_800_i64 + day as i64 * 86400) * 1000,"change":day - 2}])
            };
            reply(&mut popup, &wall, 101 + day, serde_json::json!({"sensor.energy":rows})).unwrap();
        }
        assert_eq!(transport.sent[1]["start_time"], "2023-12-26T00:00:00Z");
        assert_eq!(transport.sent[7]["end_time"], "2024-01-02T00:00:00Z");
        let texts = paint(&popup, &app);
        assert!(texts.iter().any(|text| text == "10.0 kWh"));
        assert!(texts.iter().any(|text| text == "Last 7 days"));
        let base = button_base(1).unwrap();
        assert!(!DRAW.lock().unwrap().buttons.contains(&(base + 3)));
        popup.action(9);
        assert!(paint(&popup, &app).iter().any(|text| text == "2024-01-01: 4.0 kWh"));
        let requests = super::lvgl_settings::render_energy(&popup);
        assert!(requests.iter().any(|request| matches!(
            esp32os_lvgl_protocol::decode_request(request),
            Ok(esp32os_lvgl_protocol::Request::SceneLabelBox { text: "2024-01-01: 4.0 kWh", .. })
        )));
        popup.tick(&mut transport, 1, 20, Some(&wall)).unwrap();
        assert_eq!(transport.sent.len(), 8);
    }

    #[test]
    fn period_changes_ignore_late_results_and_requests_have_bounded_deadlines() {
        let _guard = DRAW_TEST.lock().unwrap();
        let api = api();
        let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
        let wall = app.wall_clock().unwrap();
        let mut popup = energy_popup::Popup::new(&tile());
        let mut transport = T::default();
        popup.tick(&mut transport, 1, 0, Some(&wall)).unwrap();
        assert!(matches!(popup.action(energy_popup::WEEK), energy_popup::Action::Reload));
        popup.tick(&mut transport, 1, 1, Some(&wall)).unwrap();
        assert!(!reply(&mut popup, &wall, 100, serde_json::Value::Null).unwrap());
        reply(&mut popup, &wall, 101, prefs()).unwrap();
        popup.tick(&mut transport, 1, 2, Some(&wall)).unwrap();
        popup.action(energy_popup::TODAY);
        popup.tick(&mut transport, 1, 3, Some(&wall)).unwrap();
        assert!(!reply(&mut popup, &wall, 102, serde_json::Value::Null).unwrap());
        assert!(matches!(popup.tick(&mut transport, 1, 30_000_000_003, Some(&wall)), Err(energy::TickError::Timeout)));
        popup.fail("Energy statistics unavailable; see log");
        assert!(paint(&popup, &app).iter().any(|text| text == "Energy statistics unavailable; see log"));
        let mut popup = energy_popup::Popup::new(&tile());
        let mut transport = T { busy: true, ..T::default() };
        popup.tick(&mut transport, 1, 0, Some(&wall)).unwrap();
        assert!(matches!(popup.tick(&mut transport, 1, 30_000_000_000, Some(&wall)), Err(energy::TickError::Busy)));
        let mut popup = energy_popup::Popup::new(&tile());
        popup.tick(&mut transport, 1, 0, Some(&wall)).unwrap();
        transport.busy = false;
        popup.tick(&mut transport, 1, 249_999_999, Some(&wall)).unwrap();
        assert!(transport.sent.is_empty(), "live notifications must not hammer a busy shared command slot");
        popup.tick(&mut transport, 1, 250_000_000, Some(&wall)).unwrap();
        assert_eq!(transport.sent.len(), 1);
    }

    #[test]
    fn repeated_dst_hour_is_summed_once_per_source_and_malformed_rows_are_rejected() {
        let _guard = DRAW_TEST.lock().unwrap();
        let api = api();
        AUTUMN.store(true, Ordering::SeqCst);
        let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
        let wall = app.wall_clock().unwrap();
        let mut popup = energy_popup::Popup::new(&tile());
        let mut transport = T::default();
        popup.tick(&mut transport, 1, 0, Some(&wall)).unwrap();
        reply(&mut popup, &wall, 100, prefs()).unwrap();
        popup.tick(&mut transport, 1, 1, Some(&wall)).unwrap();
        assert_eq!(transport.sent[1]["start_time"], "2024-10-26T22:00:00Z");
        assert_eq!(transport.sent[1]["end_time"], "2024-10-27T23:00:00Z");
        reply(
            &mut popup,
            &wall,
            101,
            serde_json::json!({"sensor.energy":[
                {"start":1729987200000_i64,"change":1}, {"start":1729990800000_i64,"change":2}
            ]}),
        )
        .unwrap();
        popup.action(5);
        assert!(paint(&popup, &app).iter().any(|text| text == "02:00 - 03:00: 3.0 kWh"));
        for rows in [
            serde_json::json!([{"start":1729987200000_i64,"change":null}]),
            serde_json::json!([{"start":1704067200000_i64,"change":1}]),
            serde_json::json!([{"start":1729987200000_i64,"change":1},{"start":1729987200000_i64,"change":1}]),
            serde_json::json!(vec![serde_json::json!({"start":1729987200000_i64,"change":1}); 26]),
        ] {
            let mut popup = energy_popup::Popup::new(&tile());
            let mut transport = T::default();
            popup.tick(&mut transport, 1, 0, Some(&wall)).unwrap();
            reply(&mut popup, &wall, 100, prefs()).unwrap();
            popup.tick(&mut transport, 1, 1, Some(&wall)).unwrap();
            assert_eq!(reply(&mut popup, &wall, 101, serde_json::json!({"sensor.energy":rows})), Err(Error::INVALID));
        }
        AUTUMN.store(false, Ordering::SeqCst);
    }

    #[test]
    fn offline_popup_uses_knock_ignores_stale_touches_and_closes_despite_audio_failure() {
        let _guard = DRAW_TEST.lock().unwrap();
        for legacy in [false, true] {
            let mut api = api();
            if legacy {
                api.get_interface = live_interface;
            }
            let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
            *DRAW.lock().unwrap() = DrawState {
                fail_audio: !legacy,
                script: vec![
                    Event { kind: EVENT_BUTTON, value: button_base(0).unwrap(), ..Event::default() },
                    Event { kind: EVENT_BUTTON, value: button_base(0).unwrap(), ..Event::default() },
                    Event {
                        kind: EVENT_BUTTON,
                        value: button_base(1).unwrap() + energy_popup::WEEK,
                        ..Event::default()
                    },
                    Event { kind: EVENT_BUTTON, value: button_base(1).unwrap(), ..Event::default() },
                    Event { kind: EVENT_BUTTON, value: button_base(2).unwrap(), ..Event::default() },
                    Event { kind: EVENT_BUTTON, value: button_base(0).unwrap(), ..Event::default() },
                    Event { kind: EVENT_BUTTON, value: button_base(3).unwrap(), ..Event::default() },
                    Event { kind: EVENT_BUTTON, value: CLOSE_BUTTON, ..Event::default() },
                ],
                ..DrawState::default()
            };
            let grid = Grid::from_json(&serde_json::to_vec(&serde_json::json!([tile()])).unwrap()).unwrap();
            browse(&app, &mut LiveTransport::new(), grid, false, |_| false).unwrap();
            let draw = DRAW.lock().unwrap();
            assert_eq!(draw.knocks, if legacy { 0 } else { 2 });
            assert_eq!(draw.clicks, if legacy { 2 } else { 0 });
            assert!(
                draw.clipped.iter().any(|text| text.0 == "Home Assistant unavailable; reopen to retry")
                    || draw.texts.iter().any(|text| text == "Home Assistant unavailable; reopen to retry")
            );
            assert!(draw.buttons.contains(&button_base(3).unwrap()));
            assert!(
                draw.clipped.iter().any(|text| text.0 == "Last 7 days")
                    || draw.texts.iter().any(|text| text == "Last 7 days")
            );
            assert_eq!(
                draw.logs.iter().filter(|log| log.contains("tile sound failed")).count(),
                if legacy { 0 } else { 2 }
            );
        }
    }

    #[test]
    fn browse_dispatches_chart_replies_through_live_inbox_and_pauses_daily_cycles() {
        struct Live {
            inbox: Inbox,
            query: T,
            steps: usize,
            phase: u8,
            starts: usize,
            releases: usize,
        }
        impl Transport for Live {
            type Error = ();
            fn exchange(&mut self, request: &[u8], response: &mut [u8]) -> core::result::Result<usize, ()> {
                let op = *request.get(1).ok_or(())?;
                match op {
                    ha_energy::START_CYCLE => {
                        self.starts += 1;
                        Ok(document_wire::encode_response(response, op, 0, &7u32.to_le_bytes()).unwrap())
                    }
                    ha_energy::RELEASE_CYCLE => {
                        self.releases += 1;
                        Ok(document_wire::encode_response(response, op, 0, &[]).unwrap())
                    }
                    ha_energy::SEND => {
                        let size = self.query.exchange(request, response)?;
                        let query = self.query.sent.last().unwrap();
                        let result = if query["type"] == "energy/get_prefs" {
                            prefs()
                        } else {
                            let start = query["start_time"].as_str().unwrap();
                            let day: i64 = start[8..10].parse().unwrap();
                            let (date, change) =
                                if day == 1 { (1_704_067_200, 4) } else { (1_703_548_800 + (day - 26) * 86400, 1) };
                            serde_json::json!({"sensor.energy":[{"start":date * 1000,"change":change}]})
                        };
                        self.inbox
                            .push(
                                serde_json::to_vec(&serde_json::json!({
                                    "type":"result","id":query["id"],"success":true,"result":result,
                                }))
                                .unwrap(),
                            )
                            .unwrap();
                        Ok(size)
                    }
                    _ => self.inbox.dispatch(Some(1), 1, Connection::Ready, request, response).ok_or(()),
                }
            }
        }
        impl DesktopTransport for Live {
            fn next_ui_event(&mut self, _: &App<'_>, _: u32) -> Result<Event> {
                self.steps += 1;
                assert!(self.steps < 50, "chart must make progress through the actual browse loop");
                let drawn = DRAW.lock().unwrap();
                let has_text = |label: &str| drawn.clipped.iter().any(|text| text.0 == label);
                let value = match self.phase {
                    0 => {
                        self.phase = 1;
                        None
                    }
                    1 => {
                        self.phase = 2;
                        Some(button_base(0)?)
                    }
                    2 if has_text("Touch a bar for details") => {
                        self.phase = 3;
                        Some(button_base(1)? + 3)
                    }
                    3 if has_text("00:00 - 01:00: 4.0 kWh") => {
                        self.phase = 4;
                        Some(button_base(1)? + energy_popup::WEEK)
                    }
                    4 if has_text("10.0 kWh") => {
                        assert_eq!(
                            (self.starts, self.releases),
                            (1, 1),
                            "daily cycle is released and remains paused in popup"
                        );
                        self.phase = 5;
                        Some(button_base(2)?)
                    }
                    5 => {
                        assert!(
                            drawn.buttons.contains(&button_base(3)?),
                            "closing must restore new folder touch targets"
                        );
                        self.phase = 6;
                        Some(CLOSE_BUTTON)
                    }
                    _ => None,
                };
                Ok(value.map_or(Event::default(), |value| Event { kind: EVENT_BUTTON, value, ..Event::default() }))
            }
        }
        let _guard = DRAW_TEST.lock().unwrap();
        let api = api();
        let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
        *DRAW.lock().unwrap() = DrawState::default();
        let mut inbox = Inbox::default();
        inbox.clear().unwrap();
        let mut transport = Live { inbox, query: T::default(), steps: 0, phase: 0, starts: 0, releases: 0 };
        let grid = Grid::from_json(&serde_json::to_vec(&serde_json::json!([tile()])).unwrap()).unwrap();
        browse(&app, &mut transport, grid, true, |_| false).unwrap();
        assert_eq!(transport.phase, 6);
        assert_eq!(transport.query.sent.len(), 10);
        assert!(transport.inbox.is_empty(), "all chart messages must be acknowledged by the shared inbox");
        assert_eq!(DRAW.lock().unwrap().knocks, 1);
    }
}

mod energy_lifecycle {
    use super::*;
    use core::sync::atomic::{AtomicI64, Ordering};
    use std::sync::Mutex;

    static LOCK: Mutex<()> = Mutex::new(());
    static NOW: AtomicI64 = AtomicI64::new(1_704_110_400);
    unsafe extern "C" fn unix() -> i64 {
        NOW.load(Ordering::SeqCst)
    }
    unsafe extern "C" fn local(value: i64, out: *mut i64) -> i32 {
        unsafe {
            out.write(value);
        }
        0
    }
    static WALL: esp32os_app::raw::WallClockV1 = esp32os_app::raw::WallClockV1 {
        version: 1,
        struct_size: core::mem::size_of::<esp32os_app::raw::WallClockV1>() as u32,
        unix_seconds: unix,
        local_seconds: local,
    };
    unsafe extern "C" fn interface(id: u32, version: u32, out: *mut *const c_void) -> i32 {
        if id == esp32os_app::CAP_WALL_CLOCK && version == 1 {
            unsafe {
                out.write(core::ptr::from_ref(&WALL).cast());
            }
            0
        } else {
            unsafe { visual_interface(id, version, out) }
        }
    }
    #[derive(Default)]
    struct T {
        starts: Vec<String>,
        releases: usize,
        running: bool,
        busy: bool,
        failed: bool,
    }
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
                    body[0] = if self.running {
                        1
                    } else if self.failed {
                        3
                    } else {
                        2
                    };
                    if self.failed && !self.running {
                        body[1..5].copy_from_slice(&Error::IO.0.to_le_bytes());
                    } else if !self.running {
                        body[5..].copy_from_slice(&4.5f64.to_le_bytes());
                    }
                    (0, 13)
                }
                hati_core::ha_energy::RELEASE_CYCLE => {
                    self.releases += 1;
                    (0, 0)
                }
                _ => return Err(()),
            };
            Ok(document_wire::encode_response(response, op, code, &body[..size]).unwrap())
        }
    }
    fn grid() -> Grid {
        Grid::from_json(
            br#"[
            {"type":14,"entity_id":"sensor.a","col":0,"row":0},
            {"type":14,"energy_entity":"sensor.b","col":1,"row":0},
            {"type":14,"entity_id":"sensor.a","col":2,"row":0}
        ]"#,
        )
        .unwrap()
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
        assert!(matches!(
            energy.tick(&mut transport, 3, 63_000_000_000, Some(&wall)),
            Err(energy::TickError::Client(_))
        ));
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
            return Ok(document_wire::encode_response(
                response,
                ha_subscriptions::SUBSCRIBE_FRESH,
                0,
                &2u64.to_le_bytes(),
            )
            .unwrap());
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

mod incremental_rendering {
    use super::*;

    #[test]
    fn navigation_timings_separate_blanking_preparation_and_tile_work() {
        use core::sync::atomic::{AtomicU64, Ordering};
        static TIME: AtomicU64 = AtomicU64::new(0);
        unsafe extern "C" fn now() -> u64 {
            TIME.fetch_add(1000, Ordering::SeqCst)
        }
        static CLOCK: esp32os_app::raw::ClockV1 = esp32os_app::raw::ClockV1 {
            version: 1,
            struct_size: core::mem::size_of::<esp32os_app::raw::ClockV1>() as u32,
            monotonic_ns: now,
        };
        unsafe extern "C" fn interface(id: u32, version: u32, out: *mut *const c_void) -> i32 {
            if id == esp32os_app::CAP_CLOCK && version == 1 {
                unsafe {
                    out.write(core::ptr::from_ref(&CLOCK).cast());
                }
                0
            } else {
                unsafe { live_interface(id, version, out) }
            }
        }
        unsafe extern "C" fn timed_rectangle(x: i32, y: i32, w: u32, h: u32, color: u32) -> i32 {
            TIME.fetch_add(50_000, Ordering::SeqCst);
            unsafe { rectangle(x, y, w, h, color) }
        }
        let _guard = DRAW_TEST.lock().unwrap();
        *DRAW.lock().unwrap() = DrawState::default();
        TIME.store(0, Ordering::SeqCst);
        let mut api = live_api();
        api.get_interface = interface;
        api.font.base.rectangle = timed_rectangle;
        let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
        let grid = Grid::from_json(br#"[{"type":10,"title":"First"},{"type":10,"title":"Second"}]"#).unwrap();
        let fonts = visual::fallback();
        let mut renderer = render::Renderer::new();
        renderer.blank(&app, 1280, 800).unwrap();
        TIME.fetch_add(4_000_000, Ordering::SeqCst);
        renderer.draw(&app, Some(&grid), "", 1, None, &fonts, None, None, None, None).unwrap();
        assert!(!DRAW.lock().unwrap().logs.iter().any(|log| log.contains("HATi timing: gen=")));
        renderer.draw(&app, Some(&grid), "", 1, None, &fonts, None, None, None, None).unwrap();
        renderer.draw(&app, Some(&grid), "", 1, None, &fonts, None, None, None, None).unwrap();
        let state = DRAW.lock().unwrap();
        let summaries: Vec<_> = state.logs.iter().filter(|log| log.contains("HATi timing: gen=")).collect();
        assert_eq!(summaries.len(), 1);
        assert!(summaries[0].contains("tiles=2 draws=2 blank_us=51 prepare_us=Some(4001)"));
        assert!(state.logs.iter().any(|log| log.contains("(type, first_draw_us)=[Some((10,")));
        assert!(state.logs.iter().filter(|log| log.contains("HATi timing:")).all(|log| log.len() <= 1024));
    }

    fn only_inside(state: &DrawState, regions: &[TileRect]) {
        assert!(!state.rectangles.is_empty());
        for &(x, y, width, height, _) in &state.rectangles {
            assert!(
                regions.iter().any(|rect| x >= rect.x
                    && y >= rect.y
                    && x + width as i32 <= rect.x + rect.width
                    && y + height as i32 <= rect.y + rect.height),
                "repaint outside dirty tiles: {x},{y},{width},{height}"
            );
        }
        assert!(state.buttons.is_empty(), "partial repaint must not rebuild touch targets");
        assert_eq!(state.partial_begins, 1);
    }

    #[test]
    fn entity_updates_and_removal_repaint_only_the_affected_tile() {
        let _guard = DRAW_TEST.lock().unwrap();
        *DRAW.lock().unwrap() = DrawState::default();
        let api = live_api();
        let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
        let grid = Grid::from_json(br#"[{"type":1,"sensor_entity":"sensor.room","title":"Room","col":0,"row":0},{"type":10,"title":"Unchanged","col":1,"row":0}]"#).unwrap();
        let room = layout_tiles(&grid, 1280, 800)[0].rect;
        let mut transport = LiveTransport::new();
        transport.following.extend([
            br#"{"id":2,"type":"event","event":{"c":{"sensor.room":{"+":{"s":"24"}}}}}"#.to_vec(),
            br#"{"id":2,"type":"event","event":{"r":["sensor.room"]}}"#.to_vec(),
            br#"{"id":99,"type":"result","success":true}"#.to_vec(),
        ]);
        let mut driver = EntityDriver::new(1, 30_000_000_000).unwrap();
        driver.reconcile(&mut transport, &[String::from("sensor.room")], &mut || 0).unwrap();
        let mut renderer = render::Renderer::new();
        let fonts = visual::fallback();
        renderer.draw(&app, Some(&grid), "Online", 0, Some(&driver), &fonts, None, None, None, None).unwrap();
        assert_eq!(DRAW.lock().unwrap().buttons.len(), 2);
        *DRAW.lock().unwrap() = DrawState::default();
        driver.poll(&mut transport, &mut || 0).unwrap();
        renderer.draw(&app, Some(&grid), "Online", 0, Some(&driver), &fonts, None, None, None, None).unwrap();
        assert_eq!(DRAW.lock().unwrap().frames, 0, "subscription acknowledgement is not a visual change");
        for value in ["23", "24", "--"] {
            *DRAW.lock().unwrap() = DrawState::default();
            driver.poll(&mut transport, &mut || 0).unwrap();
            renderer.draw(&app, Some(&grid), "Online", 0, Some(&driver), &fonts, None, None, None, None).unwrap();
            let state = DRAW.lock().unwrap();
            only_inside(&state, &[room]);
            assert!(state.texts.iter().any(|text| text == value));
            assert!(!state.texts.iter().any(|text| text == "Unchanged"));
            assert!(!state.texts.iter().any(|text| text == "Online"));
        }
        *DRAW.lock().unwrap() = DrawState::default();
        driver.poll(&mut transport, &mut || 0).unwrap();
        renderer.draw(&app, Some(&grid), "Online", 0, Some(&driver), &fonts, None, None, None, None).unwrap();
        assert_eq!(DRAW.lock().unwrap().frames, 0, "unrelated messages must not repaint the page");
    }

    #[test]
    fn auxiliary_only_updates_repaint_weather_climate_and_wled_tiles() {
        struct T {
            inner: LiveTransport,
            entity: &'static str,
        }
        impl Transport for T {
            type Error = ();
            fn exchange(&mut self, request: &[u8], response: &mut [u8]) -> core::result::Result<usize, ()> {
                if request.get(1) == Some(&ha_subscriptions::SUBSCRIBE_FRESH) {
                    let Some(ha_subscriptions::Request::SubscribeFresh { epoch: 1, entity }) =
                        ha_subscriptions::decode(request)
                    else {
                        panic!("unexpected subscription");
                    };
                    assert_eq!(entity, self.entity);
                    return Ok(document_wire::encode_response(
                        response,
                        ha_subscriptions::SUBSCRIBE_FRESH,
                        0,
                        &2u64.to_le_bytes(),
                    )
                    .unwrap());
                }
                self.inner.exchange(request, response)
            }
        }
        let _guard = DRAW_TEST.lock().unwrap();
        let api = live_api();
        let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
        for (tile, entity) in [
            (serde_json::json!({"type":TILE_WEATHER}), "sensor.owm_onecall_daily"),
            (serde_json::json!({"type":TILE_WEATHER}), "sensor.owm_onecall_hourly"),
            (serde_json::json!({"type":TILE_CLIMATE,"climate_entity":"climate.room"}), "sensor.room_battery"),
            (serde_json::json!({"type":TILE_WLED,"wled_entity":"light.room"}), "select.room_preset"),
        ] {
            *DRAW.lock().unwrap() = DrawState::default();
            let mut tile = tile;
            tile["col"] = 0.into();
            tile["row"] = 0.into();
            let grid = Grid::from_json(
                serde_json::json!([
                    tile, {"type":10,"title":"Unchanged","col":1,"row":0}
                ])
                .to_string()
                .as_bytes(),
            )
            .unwrap();
            let rect = layout_tiles(&grid, 1280, 800)[0].rect;
            let mut inner = LiveTransport::new();
            inner.following = VecDeque::from([serde_json::json!({
                "id":2,"type":"event","event":{"a":{entity:{"s":"23","a":{}}}}
            })
            .to_string()
            .into_bytes()]);
            let mut transport = T { inner, entity };
            let mut driver = EntityDriver::new(1, 30_000_000_000).unwrap();
            driver.reconcile(&mut transport, &[String::from(entity)], &mut || 0).unwrap();
            let mut renderer = render::Renderer::new();
            let fonts = visual::fallback();
            renderer.draw(&app, Some(&grid), "", 0, Some(&driver), &fonts, None, None, None, None).unwrap();
            driver.poll(&mut transport, &mut || 0).unwrap();
            driver.poll(&mut transport, &mut || 0).unwrap();
            *DRAW.lock().unwrap() = DrawState::default();
            renderer.draw(&app, Some(&grid), "", 0, Some(&driver), &fonts, None, None, None, None).unwrap();
            let state = DRAW.lock().unwrap();
            only_inside(&state, &[rect]);
            assert!(!state.texts.iter().any(|text| text == "Unchanged"));
        }
    }

    #[test]
    fn blanking_discards_old_versions_and_paints_one_dirty_tile_per_turn() {
        let _guard = DRAW_TEST.lock().unwrap();
        *DRAW.lock().unwrap() = DrawState::default();
        let api = live_api();
        let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
        let grid = Grid::from_json(br#"[{"type":10,"title":"First","col":0,"row":0},{"type":10,"title":"Second","col":1,"row":0},{"type":10,"title":"Third","col":2,"row":0}]"#).unwrap();
        let tiles = layout_tiles(&grid, 1280, 800);
        let fonts = visual::fallback();
        let mut renderer = render::Renderer::new();
        renderer.draw(&app, Some(&grid), "", 0, None, &fonts, None, None, None, None).unwrap();
        *DRAW.lock().unwrap() = DrawState::default();
        renderer.blank(&app, 1280, 800).unwrap();
        assert_eq!(DRAW.lock().unwrap().rectangles, [(0, 0, 1280, 800, visual::BACKGROUND)]);
        assert!(DRAW.lock().unwrap().texts.is_empty());
        assert!(renderer.has_pending());
        for (index, title) in ["First", "Second", "Third"].iter().enumerate() {
            *DRAW.lock().unwrap() = DrawState::default();
            renderer.draw(&app, Some(&grid), "", 1, None, &fonts, None, None, None, None).unwrap();
            let state = DRAW.lock().unwrap();
            assert_eq!(
                state
                    .texts
                    .iter()
                    .filter(|text| ["First", "Second", "Third"].contains(&text.as_str()))
                    .map(String::as_str)
                    .collect::<Vec<_>>(),
                [*title]
            );
            assert_eq!(state.buttons, [button_base(1).unwrap() + index as u32]);
            if index != 0 {
                for &(x, y, width, height, _) in &state.rectangles {
                    let rect = tiles[index].rect;
                    assert!(
                        x >= rect.x
                            && y >= rect.y
                            && x + width as i32 <= rect.x + rect.width
                            && y + height as i32 <= rect.y + rect.height
                    );
                }
                assert_eq!(state.partial_begins, 1);
            }
            assert_eq!(renderer.has_pending(), index != 2);
        }
        *DRAW.lock().unwrap() = DrawState::default();
        renderer.draw(&app, Some(&grid), "", 1, None, &fonts, None, None, None, None).unwrap();
        assert_eq!(DRAW.lock().unwrap().frames, 0, "painted tiles must no longer be dirty");
    }

    #[test]
    fn incoming_state_is_coalesced_without_starving_other_dirty_tiles() {
        let _guard = DRAW_TEST.lock().unwrap();
        *DRAW.lock().unwrap() = DrawState::default();
        let api = live_api();
        let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
        let grid = Grid::from_json(br#"[{"type":1,"sensor_entity":"sensor.room","col":0,"row":0},{"type":10,"title":"Next","col":1,"row":0},{"type":10,"title":"Last","col":2,"row":0}]"#).unwrap();
        let mut transport = LiveTransport::new();
        transport
            .following
            .push_back(br#"{"id":2,"type":"event","event":{"c":{"sensor.room":{"+":{"s":"24"}}}}}"#.to_vec());
        let mut driver = EntityDriver::new(1, 30_000_000_000).unwrap();
        driver.reconcile(&mut transport, &[String::from("sensor.room")], &mut || 0).unwrap();
        let fonts = visual::fallback();
        let mut renderer = render::Renderer::new();
        renderer.blank(&app, 1280, 800).unwrap();
        renderer.draw(&app, Some(&grid), "", 1, Some(&driver), &fonts, None, None, None, None).unwrap();
        driver.poll(&mut transport, &mut || 0).unwrap();
        driver.poll(&mut transport, &mut || 0).unwrap();
        for title in ["Next", "Last"] {
            *DRAW.lock().unwrap() = DrawState::default();
            renderer.draw(&app, Some(&grid), "", 1, Some(&driver), &fonts, None, None, None, None).unwrap();
            assert!(DRAW.lock().unwrap().texts.iter().any(|text| text == title));
            assert!(!DRAW.lock().unwrap().texts.iter().any(|text| text == "23" || text == "24"));
            driver.poll(&mut transport, &mut || 0).unwrap();
        }
        *DRAW.lock().unwrap() = DrawState::default();
        renderer.draw(&app, Some(&grid), "", 1, Some(&driver), &fonts, None, None, None, None).unwrap();
        let state = DRAW.lock().unwrap();
        only_inside(&state, &[layout_tiles(&grid, 1280, 800)[0].rect]);
        assert!(state.texts.iter().any(|text| text == "24"));
        assert!(!state.texts.iter().any(|text| text == "23"));
        assert!(!renderer.has_pending());
    }

    #[test]
    fn overlay_restoration_clock_and_battery_do_not_repaint_unrelated_tiles() {
        let _guard = DRAW_TEST.lock().unwrap();
        *DRAW.lock().unwrap() = DrawState::default();
        let api = live_api();
        let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
        let grid = Grid::from_json(br#"[{"type":10,"title":"Under status","col":0,"row":4},{"type":10,"title":"Unchanged","col":2,"row":4},{"type":9,"col":0,"row":0},{"type":7,"col":1,"row":0}]"#).unwrap();
        let tiles = layout_tiles(&grid, 1280, 800);
        let fonts = visual::fallback();
        let mut renderer = render::Renderer::new();
        renderer.draw(&app, Some(&grid), "A long status", 0, None, &fonts, Some(50), None, None, Some(1)).unwrap();
        for status in ["OK", ""] {
            *DRAW.lock().unwrap() = DrawState::default();
            renderer.draw(&app, Some(&grid), status, 0, None, &fonts, Some(50), None, None, Some(1)).unwrap();
            let state = DRAW.lock().unwrap();
            only_inside(&state, &[tiles[0].rect]);
            assert!(state.texts.iter().any(|text| text == "Under status"));
            assert!(!state.texts.iter().any(|text| text == "Unchanged" || text == "A long status"));
        }
        *DRAW.lock().unwrap() = DrawState::default();
        renderer.draw(&app, Some(&grid), "", 0, None, &fonts, Some(51), None, None, Some(2)).unwrap();
        only_inside(&DRAW.lock().unwrap(), &[tiles[2].rect, tiles[3].rect]);
        *DRAW.lock().unwrap() = DrawState::default();
        renderer.invalidate();
        renderer.draw(&app, Some(&grid), "", 0, None, &fonts, Some(51), None, None, Some(2)).unwrap();
        assert!(DRAW.lock().unwrap().rectangles.contains(&(0, 0, 1280, 800, visual::BACKGROUND)));
        assert_eq!(DRAW.lock().unwrap().buttons.len(), 4);
    }

    #[test]
    fn gallery_publish_and_energy_failure_repaint_their_own_tiles() {
        use hati_core::gallery_frame::{self, Frame, Request};
        let _guard = DRAW_TEST.lock().unwrap();
        *DRAW.lock().unwrap() = DrawState::default();
        let api = live_api();
        let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
        let data = serde_json::json!([
            {"type":gallery::TILE_GALLERY,"col":0,"row":0},
            {"type":14,"entity_id":"sensor.energy","col":1,"row":0},
            {"type":10,"title":"Unchanged","col":2,"row":0}
        ]);
        let grid = Grid::from_json(data.to_string().as_bytes()).unwrap();
        let tiles = layout_tiles(&grid, 1280, 800);
        let fonts = visual::fallback();
        let mut renderer = render::Renderer::new();
        let mut energy = energy::Energy::new(&grid, 1280, 800);
        let mut previews = gallery_preview::Previews::new(8);
        previews.register(7, 0, 1, (2, 1), 8).unwrap();
        renderer.draw(&app, Some(&grid), "", 0, None, &fonts, None, Some(&previews), Some(&energy), None).unwrap();
        let frame = Frame { generation: 1, sequence: 1, width: 2, height: 1 };
        for request in
            [Request::Begin(frame), Request::Write { frame, offset: 0, data: &[1, 2, 3, 4] }, Request::Publish(frame)]
        {
            let mut bytes = [0; 128];
            let len = gallery_frame::encode(&request, &mut bytes).unwrap();
            previews.receive(7, &bytes[..len]).unwrap();
        }
        *DRAW.lock().unwrap() = DrawState::default();
        renderer.draw(&app, Some(&grid), "", 0, None, &fonts, None, Some(&previews), Some(&energy), None).unwrap();
        only_inside(&DRAW.lock().unwrap(), &[tiles[0].rect]);
        assert_eq!(DRAW.lock().unwrap().images.len(), 1);
        *DRAW.lock().unwrap() = DrawState::default();
        energy.disable();
        renderer.draw(&app, Some(&grid), "", 0, None, &fonts, None, Some(&previews), Some(&energy), None).unwrap();
        only_inside(&DRAW.lock().unwrap(), &[tiles[1].rect]);
        assert!(DRAW.lock().unwrap().texts.iter().any(|text| text.starts_with("Energy statistics")));
        *DRAW.lock().unwrap() = DrawState::default();
        previews.remove(7);
        renderer.draw(&app, Some(&grid), "", 0, None, &fonts, None, Some(&previews), Some(&energy), None).unwrap();
        only_inside(&DRAW.lock().unwrap(), &[tiles[0].rect]);
        assert!(DRAW.lock().unwrap().images.is_empty());
        *DRAW.lock().unwrap() = DrawState::default();
        previews.unavailable(Error::UNSUPPORTED.0);
        renderer.draw(&app, Some(&grid), "", 0, None, &fonts, None, Some(&previews), Some(&energy), None).unwrap();
        only_inside(&DRAW.lock().unwrap(), &[tiles[0].rect]);
    }

    #[test]
    fn replacing_gallery_and_camera_previews_never_clears_the_new_image() {
        use hati_core::gallery_frame::{self, Frame, Request};
        let _guard = DRAW_TEST.lock().unwrap();
        let api = live_api();
        let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
        let fonts = visual::fallback();
        for kind in [gallery::TILE_GALLERY, TILE_CAMERA] {
            *DRAW.lock().unwrap() = DrawState::default();
            let grid = Grid::from_json(format!(r#"[{{"type":{kind}}}]"#).as_bytes()).unwrap();
            let mut previews = gallery_preview::Previews::new(16);
            previews.register(7, 0, 1, (2, 2), 16).unwrap();
            let mut renderer = render::Renderer::new();
            renderer.draw(&app, Some(&grid), "", 0, None, &fonts, None, Some(&previews), None, None).unwrap();
            for (sequence, width, height) in [(1, 2, 1), (2, 1, 2), (3, 1, 2)] {
                let frame = Frame { generation: 1, sequence, width, height };
                for request in [
                    Request::Begin(frame),
                    Request::Write { frame, offset: 0, data: &[1, 2, 3, 4] },
                    Request::Publish(frame),
                ] {
                    let mut bytes = [0; 128];
                    let len = gallery_frame::encode(&request, &mut bytes).unwrap();
                    previews.receive(7, &bytes[..len]).unwrap();
                }
                *DRAW.lock().unwrap() = DrawState::default();
                renderer.draw(&app, Some(&grid), "", 0, None, &fonts, None, Some(&previews), None, None).unwrap();
                if sequence == 2 {
                    let state = DRAW.lock().unwrap();
                    let &(x, y, w, h, _) = state.images.first().unwrap();
                    for &(rx, ry, rw, rh, _) in &state.rectangles {
                        assert!(rx + rw as i32 <= x || ry + rh as i32 <= y || rx >= x + w as i32 || ry >= y + h as i32);
                    }
                    assert!(!state.rectangles.is_empty());
                } else if sequence == 3 {
                    let state = DRAW.lock().unwrap();
                    assert!(!state.images.is_empty());
                    assert!(state.rectangles.is_empty());
                }
            }
        }
    }

    #[test]
    fn legacy_fallback_and_failed_partial_paint_are_safe() {
        unsafe extern "C" fn fail_rectangle(_: i32, _: i32, _: u32, _: u32, _: u32) -> i32 {
            -9
        }
        let _guard = DRAW_TEST.lock().unwrap();
        let grid = Grid::from_json(br#"[{"type":7}]"#).unwrap();
        let fonts = visual::fallback();
        let api = live_api();
        let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
        let mut renderer = render::Renderer::new();
        *DRAW.lock().unwrap() = DrawState::default();
        renderer.draw(&app, Some(&grid), "", 0, None, &fonts, Some(50), None, None, None).unwrap();
        let mut failing = live_api();
        failing.font.base.rectangle = fail_rectangle;
        let failing = unsafe { App::from_raw(&failing.font.base) }.unwrap();
        *DRAW.lock().unwrap() = DrawState::default();
        assert_eq!(
            renderer.draw(&failing, Some(&grid), "", 0, None, &fonts, Some(51), None, None, None),
            Err(Error(-9))
        );
        assert_eq!(DRAW.lock().unwrap().frames, 1, "failed paint still ends its transaction");
        assert!(renderer.has_pending(), "failed paint must leave the tile dirty");
        renderer.draw(&app, Some(&grid), "", 0, None, &fonts, Some(51), None, None, None).unwrap();
        assert_eq!(DRAW.lock().unwrap().partial_begins, 2, "failed paint must be retried");
        assert!(!renderer.has_pending());
        let old_api = super::api();
        let old_app = unsafe { App::from_raw(&old_api) }.unwrap();
        let mut renderer = render::Renderer::new();
        renderer.draw(&old_app, Some(&grid), "", 0, None, &fonts, Some(50), None, None, None).unwrap();
        *DRAW.lock().unwrap() = DrawState::default();
        renderer.draw(&old_app, Some(&grid), "", 0, None, &fonts, Some(51), None, None, None).unwrap();
        assert!(DRAW.lock().unwrap().rectangles.contains(&(0, 0, 1280, 800, visual::BACKGROUND)));
        assert!(DRAW.lock().unwrap().logs.iter().any(|text| text.contains("partial redraw unavailable")));
        let grid = Grid::from_json(br#"[{"type":10,"title":"First"},{"type":10,"title":"Second"}]"#).unwrap();
        let mut renderer = render::Renderer::new();
        renderer.blank(&old_app, 1280, 800).unwrap();
        renderer.draw(&old_app, Some(&grid), "", 1, None, &fonts, None, None, None, None).unwrap();
        assert!(renderer.has_pending());
        *DRAW.lock().unwrap() = DrawState::default();
        renderer.draw(&old_app, Some(&grid), "", 1, None, &fonts, None, None, None, None).unwrap();
        let state = DRAW.lock().unwrap();
        assert!(!renderer.has_pending(), "legacy full redraw must finish all remaining tiles");
        assert!(state.texts.iter().any(|text| text == "First"));
        assert!(state.texts.iter().any(|text| text == "Second"));
        assert_eq!(state.buttons.len(), 2);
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
        fn event_driven_live(&self) -> bool {
            true
        }
        fn take_live_notification(&mut self) -> bool {
            core::mem::take(&mut self.notified)
        }
        fn next_ui_event(&mut self, _: &App<'_>, _: u32) -> Result<Event> {
            let step = self.step;
            self.step += 1;
            if (3..=5).contains(&step) {
                self.idle_statuses.push(self.statuses);
            }
            if step == 5 {
                self.live
                    .inbox
                    .push(br#"{"id":2,"type":"event","event":{"c":{"sensor.room":{"+":{"s":"24"}}}}}"#.to_vec())
                    .unwrap();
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
            if request.get(1) == Some(&ha_events::STATUS) {
                self.statuses += 1;
            }
            self.live.exchange(request, response)
        }
    }
    let _guard = DRAW_TEST.lock().unwrap();
    *DRAW.lock().unwrap() = DrawState::default();
    let api = live_api();
    let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
    let grid = Grid::from_json(br#"[{"type":1,"title":"Room","sensor_entity":"sensor.room"}]"#).unwrap();
    let mut transport =
        WakeTransport { live: LiveTransport::new(), step: 0, statuses: 0, idle_statuses: Vec::new(), notified: false };
    browse(&app, &mut transport, grid, true, |_| false).unwrap();
    assert_eq!(transport.idle_statuses.len(), 3);
    assert!(transport.idle_statuses.windows(2).all(|pair| pair[0] == pair[1]));
    assert!(transport.statuses > transport.idle_statuses[2]);
    let state = DRAW.lock().unwrap();
    assert!(state.texts.iter().any(|text| text == "24"));
    if option_env!("ESP32OS_TOUCH_EVENTS").is_some() {
        assert!(state.logs.iter().any(|log| log.contains("stage=panel-update") && log.contains("changed=true")));
        assert!(state.logs.iter().filter(|log| log.contains("stage=panel-update")).all(|log| !log.contains("sensor.room")));
    } else {
        assert!(state.logs.iter().all(|log| !log.contains("stage=panel-update")));
    }
}

#[test]
fn event_driven_live_retries_busy_subscriptions_on_timer() {
    struct BusyTransport {
        live: LiveTransport,
        attempts: usize,
        step: usize,
    }
    impl DesktopTransport for BusyTransport {
        fn event_driven_live(&self) -> bool {
            true
        }
        fn next_ui_event(&mut self, _: &App<'_>, timeout: u32) -> Result<Event> {
            let step = self.step;
            self.step += 1;
            if step == 1 {
                assert_eq!(timeout, 250);
            }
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
                    return Ok(document_wire::encode_response(
                        response,
                        ha_subscriptions::SUBSCRIBE_FRESH,
                        Error::BUSY.0,
                        &[],
                    )
                    .unwrap());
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
            Event {
                kind: EVENT_BUTTON,
                value: settings_button_base(1).unwrap() + settings::BRIGHTNESS_DOWN - settings::BACK,
                ..Event::default()
            },
            Event {
                kind: EVENT_BUTTON,
                value: settings_button_base(1).unwrap() + settings::TIMEOUT_UP - settings::BACK,
                ..Event::default()
            },
            Event { kind: EVENT_BUTTON, value: settings_button_base(1).unwrap(), ..Event::default() },
            Event::default(),
            Event { kind: EVENT_BUTTON, value: CLOSE_BUTTON, ..Event::default() },
        ],
        ..DrawState::default()
    };
    let api = live_api();
    let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
    let grid =
        Grid::from_json(br#"[{"type":7,"title":"Settings"},{"type":1,"title":"Room","sensor_entity":"sensor.room"}]"#)
            .unwrap();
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
    let base = settings_button_base(0).unwrap();
    let reboot = base + settings::REBOOT - settings::BACK;
    popup.draw(&app, "connected", base).unwrap();
    popup.action(&app, Some(&device), settings::REBOOT).unwrap();
    assert!(DEVICE_STATE.lock().unwrap().writes.is_empty());
    popup.draw(&app, "connected", base).unwrap();
    assert!(DRAW.lock().unwrap().texts.iter().any(|text| text == "Confirm reboot"));
    popup.action(&app, Some(&device), settings::BRIGHTNESS_UP).unwrap();
    popup.draw(&app, "connected", base).unwrap();
    let colors: Vec<_> = DRAW.lock().unwrap().button_colors.iter()
        .filter_map(|(id, color)| (*id == reboot).then_some(*color)).collect();
    assert_eq!(colors, [0x536579, 0xA83232, 0x536579]);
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
    *DEVICE_STATE.lock().unwrap() =
        DeviceState { brightness: 8, timeout: 60, old_firmware: true, ..DeviceState::default() };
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
            Event {
                kind: EVENT_BUTTON,
                value: settings_button_base(1).unwrap() + settings::REBOOT - settings::BACK,
                ..Event::default()
            },
            Event {
                kind: EVENT_BUTTON,
                value: settings_button_base(1).unwrap() + settings::REBOOT - settings::BACK,
                ..Event::default()
            },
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
    let api = visual_api();
    let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
    let fonts = [visual::fallback(), visual::Fonts::load(&app).unwrap()];
    let tile = serde_json::json!({"type":7});
    for (width, height, fonts) in [(140, 120, &fonts[0]), (64, 84, &fonts[0]), (64, 48, &fonts[0]), (64, 84, &fonts[1])]
    {
        let rect = TileRect { x: 10, y: 20, width, height };
        for (battery, color, label) in [
            (Some(81), 0x50D888, "81%"),
            (Some(30), 0xFFFFFF, "30%"),
            (Some(10), 0xF5C85B, "10%"),
            (Some(9), 0xE87070, "9%"),
            (Some(255), 0xFFFFFF, "--%"),
        ] {
            *DRAW.lock().unwrap() = DrawState::default();
            visual::settings_battery(&app, fonts, rect, &tile, battery).unwrap();
            let state = DRAW.lock().unwrap();
            assert!(state.rectangles.iter().any(|rect| rect.4 == color));
            assert!(state.texts.iter().any(|text| text == label) || state.clipped.iter().any(|draw| draw.0 == label));
            assert!(state.text_positions.iter().all(|(x, y, text)| *x >= rect.x
                && *y >= rect.y
                && *x + text.chars().count() as i32 * 8 <= rect.x + rect.width
                && *y + 16 <= rect.y + rect.height));
            assert!(state.clipped.iter().all(|draw| draw.3 >= rect.x
                && draw.4 >= rect.y
                && draw.3 + draw.5 as i32 <= rect.x + rect.width
                && draw.4 + draw.6 as i32 <= rect.y + rect.height));
        }
    }
}

#[test]
fn read_only_tile_registers_a_touch_target() {
    let _guard = DRAW_TEST.lock().unwrap();
    *DRAW.lock().unwrap() = DrawState::default();
    let api = api();
    let app = unsafe { App::from_raw(&api) }.unwrap();
    let grid = Grid::from_json(br#"[{"type":10,"title":"Home","col":0,"row":0}]"#).unwrap();
    draw(&app, Some(&grid), "", 0).unwrap();
    assert_eq!(DRAW.lock().unwrap().buttons, [TILE_BUTTON_BASE]);
}

#[test]
fn tile_touch_plays_sound_but_stale_and_popup_buttons_do_not() {
    let _guard = DRAW_TEST.lock().unwrap();
    *DRAW.lock().unwrap() = DrawState {
        script: vec![
            Event { kind: EVENT_BUTTON, value: TILE_BUTTON_BASE, ..Event::default() },
            Event { kind: EVENT_BUTTON, value: TILE_BUTTON_BASE + 1, ..Event::default() },
            Event { kind: EVENT_BUTTON, value: TILE_BUTTON_BASE, ..Event::default() },
            Event {
                kind: EVENT_BUTTON,
                value: settings_button_base(1).unwrap() + settings::EXIT - settings::BACK,
                ..Event::default()
            },
        ],
        fail_audio: true,
        ..DrawState::default()
    };
    let api = live_api();
    let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
    let grid = Grid::from_json(br#"[{"type":10,"col":0,"row":0},{"type":7,"col":1,"row":0}]"#).unwrap();
    browse(&app, &mut LiveTransport::new(), grid, false, |_| false).unwrap();
    let state = DRAW.lock().unwrap();
    assert_eq!(state.clicks, 2);
    assert_eq!(state.logs.iter().filter(|log| log.contains("tile sound failed (-9)")).count(), 2);
}

#[test]
fn switch_touch_uses_mechanical_sound_and_explicit_legacy_fallback() {
    unsafe extern "C" fn interface(id: u32, version: u32, output: *mut *const c_void) -> i32 {
        if id == esp32os_app::CAP_AUDIO && version == 3 {
            unsafe {
                output.write(core::ptr::from_ref(&AUDIO_V3).cast());
            }
            0
        } else {
            unsafe { live_interface(id, version, output) }
        }
    }
    let _guard = DRAW_TEST.lock().unwrap();
    for (legacy, fail_audio) in [(false, false), (true, false), (false, true)] {
        *DRAW.lock().unwrap() = DrawState {
            script: vec![
                Event { kind: EVENT_BUTTON, value: TILE_BUTTON_BASE - 1, ..Event::default() },
                Event { kind: EVENT_BUTTON, value: TILE_BUTTON_BASE, ..Event::default() },
                Event { kind: EVENT_BUTTON, value: TILE_BUTTON_BASE + 1, ..Event::default() },
                Event { kind: EVENT_BUTTON, value: TILE_BUTTON_BASE, ..Event::default() },
                Event {
                    kind: EVENT_BUTTON,
                    value: settings_button_base(1).unwrap() + settings::EXIT - settings::BACK,
                    ..Event::default()
                },
            ],
            fail_audio,
            ..DrawState::default()
        };
        let mut api = live_api();
        if !legacy {
            api.get_interface = interface;
        }
        let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
        let grid = Grid::from_json(br#"[{"type":5,"col":0,"row":0},{"type":7,"col":1,"row":0}]"#).unwrap();
        browse(&app, &mut LiveTransport::new(), grid, false, |_| false).unwrap();
        let state = DRAW.lock().unwrap();
        assert_eq!(state.switch_clicks, usize::from(!legacy));
        assert_eq!(state.clicks, if legacy { 2 } else { 1 });
        assert_eq!(
            state.logs.iter().filter(|log| log.contains("switch sound unavailable; using tile click")).count(),
            usize::from(legacy)
        );
        assert_eq!(
            state.logs.iter().filter(|log| log.contains("tile sound failed (-9)")).count(),
            if fail_audio { 2 } else { 0 }
        );
    }
}

#[test]
fn navigation_uses_knock_and_preserves_legacy_fallback_and_loading_on_audio_error() {
    unsafe extern "C" fn v3(id: u32, version: u32, output: *mut *const c_void) -> i32 {
        if id == esp32os_app::CAP_AUDIO && version == 3 {
            unsafe {
                output.write(core::ptr::from_ref(&AUDIO_V3).cast());
            }
            0
        } else {
            unsafe { live_interface(id, version, output) }
        }
    }
    unsafe extern "C" fn v4(id: u32, version: u32, output: *mut *const c_void) -> i32 {
        if id == esp32os_app::CAP_AUDIO && version == 4 {
            unsafe {
                output.write(core::ptr::from_ref(&AUDIO_V4).cast());
            }
            0
        } else {
            unsafe { v3(id, version, output) }
        }
    }
    let _guard = DRAW_TEST.lock().unwrap();
    for (version, fail_audio) in [(4, false), (3, false), (2, false), (4, true)] {
        *DRAW.lock().unwrap() = DrawState {
            script: vec![
                Event { kind: EVENT_BUTTON, value: TILE_BUTTON_BASE - 1, ..Event::default() },
                Event { kind: EVENT_BUTTON, value: TILE_BUTTON_BASE, ..Event::default() },
                Event { kind: EVENT_BUTTON, value: TILE_BUTTON_BASE, ..Event::default() },
                Event { kind: EVENT_BUTTON, value: CLOSE_BUTTON, ..Event::default() },
            ],
            fail_audio,
            ..DrawState::default()
        };
        let mut api = live_api();
        api.get_interface = match version {
            4 => v4,
            3 => v3,
            _ => live_interface,
        };
        let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
        let grid = Grid::from_json(br#"[{"type":4,"title":"Open","navigate_target":1}]"#).unwrap();
        let mut transport = FolderTransport(Service::new(FolderMemory { protected: false, nested: false }));
        browse(&app, &mut transport, grid, false, |_| false).unwrap();
        let state = DRAW.lock().unwrap();
        assert_eq!(state.knocks, usize::from(version == 4));
        assert_eq!(state.clicks, usize::from(version != 4));
        assert_eq!(
            state.logs.iter().filter(|log| log.contains("navigation knock unavailable")).count(),
            usize::from(version != 4)
        );
        assert_eq!(
            state.logs.iter().filter(|log| log.contains("tile sound failed (-9)")).count(),
            usize::from(fail_audio)
        );
        assert!(state.texts.iter().any(|text| text == "Child"));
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
    assert_eq!(state.buttons, [TILE_BUTTON_BASE, TILE_BUTTON_BASE]);
    assert_eq!(state.texts.iter().filter(|text| *text == "Home").count(), 2);
    assert_eq!(state.rectangles.iter().filter(|rect| rect.0 == 8 && rect.1 == 8).count(), 2);
    assert!(!state.texts.iter().any(|text| text == "HATi Panel - experimental live preview"));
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
fn desktop_erases_status_at_ten_seconds_without_repainting_unrelated_tiles() {
    use core::sync::atomic::{AtomicU64, Ordering};
    static TIME: AtomicU64 = AtomicU64::new(0);
    unsafe extern "C" fn now() -> u64 {
        TIME.load(Ordering::SeqCst)
    }
    static CLOCK: esp32os_app::raw::ClockV1 = esp32os_app::raw::ClockV1 {
        version: 1,
        struct_size: core::mem::size_of::<esp32os_app::raw::ClockV1>() as u32,
        monotonic_ns: now,
    };
    unsafe extern "C" fn interface(id: u32, version: u32, out: *mut *const c_void) -> i32 {
        if id == esp32os_app::CAP_CLOCK && version == 1 {
            unsafe {
                out.write(core::ptr::from_ref(&CLOCK).cast());
            }
            0
        } else {
            unsafe { live_interface(id, version, out) }
        }
    }
    struct T(u8);
    impl Transport for T {
        type Error = ();
        fn exchange(&mut self, _: &[u8], _: &mut [u8]) -> core::result::Result<usize, ()> {
            Err(())
        }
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
    assert!(
        state
            .text_positions
            .iter()
            .any(|(x, y, text)| *x == 8 && *y == 776 && text == "Live integration unavailable; navigation only")
    );
    assert_eq!(state.texts.iter().filter(|text| *text == "Home").count(), 1);
    assert_eq!(state.buttons, [TILE_BUTTON_BASE]);
    assert_eq!(state.partial_begins, 1);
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
    fn replace(&self, _: &str, _: &[u8]) -> core::result::Result<(), ()> {
        panic!("preview must not write")
    }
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
        fn event_driven_live(&self) -> bool {
            true
        }
    }
    impl Transport for LiveFolders {
        type Error = ();
        fn exchange(&mut self, request: &[u8], response: &mut [u8]) -> core::result::Result<usize, ()> {
            if matches!(request.get(1), Some(&ha_events::STATUS | &ha_events::READ | &ha_events::ACK)) {
                if request[1] == ha_events::STATUS {
                    self.statuses += 1;
                }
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
fn queued_ui_precedes_background_work_and_retains_deferred_redraw() {
    struct LiveFolders {
        folders: FolderTransport,
        inbox: Inbox,
        pending: VecDeque<Event>,
        frames_when_queued: Option<usize>,
        frames_when_loading: Option<usize>,
        background_calls_before_navigation: usize,
        navigate: bool,
    }
    impl DesktopTransport for LiveFolders {
        fn event_driven_live(&self) -> bool {
            true
        }
        fn has_pending_ui(&self) -> bool {
            !self.pending.is_empty()
        }
        fn next_ui_event(&mut self, _: &App<'_>, _: u32) -> Result<Event> {
            Ok(self.pending.pop_front().unwrap_or_else(|| {
                if self.frames_when_queued.is_none() {
                    Event::default()
                } else {
                    Event { kind: EVENT_BUTTON, value: CLOSE_BUTTON, ..Event::default() }
                }
            }))
        }
    }
    impl Transport for LiveFolders {
        type Error = ();
        fn exchange(&mut self, request: &[u8], response: &mut [u8]) -> core::result::Result<usize, ()> {
            if matches!(request.get(1), Some(&ha_events::STATUS | &ha_events::READ | &ha_events::ACK)) {
                if self.frames_when_loading.is_none() {
                    self.background_calls_before_navigation += 1;
                }
                if self.frames_when_queued.is_none() {
                    self.frames_when_queued = Some(DRAW.lock().unwrap().frames);
                    self.pending.push_back(if self.navigate {
                        Event { kind: EVENT_BUTTON, value: TILE_BUTTON_BASE, ..Event::default() }
                    } else {
                        Event { kind: esp32os_app::EVENT_POINTER, ..Event::default() }
                    });
                }
                let connection = if self.navigate { Connection::Ready } else { Connection::Offline };
                self.inbox.dispatch(Some(1), 1, connection, request, response).ok_or(())
            } else {
                self.frames_when_loading.get_or_insert_with(|| DRAW.lock().unwrap().frames);
                self.folders.exchange(request, response)
            }
        }
    }
    let _guard = DRAW_TEST.lock().unwrap();
    for navigate in [true, false] {
        *DRAW.lock().unwrap() = DrawState::default();
        let api = live_api();
        let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
        let grid = Grid::from_json(br#"[{"type":4,"title":"Open","navigate_target":1}]"#).unwrap();
        let mut inbox = Inbox::default();
        inbox.clear().unwrap();
        let mut transport = LiveFolders {
            folders: FolderTransport(Service::new(FolderMemory { protected: false, nested: false })),
            inbox,
            pending: VecDeque::new(),
            frames_when_queued: None,
            frames_when_loading: None,
            background_calls_before_navigation: 0,
            navigate,
        };
        browse(&app, &mut transport, grid, true, |_| false).unwrap();
        if navigate {
            assert_eq!(
                transport.frames_when_queued.map(|frames| frames + 1),
                transport.frames_when_loading,
                "queued navigation must blank, not repaint the previous grid"
            );
            assert_eq!(
                transport.background_calls_before_navigation, 1,
                "queued navigation must run before another background exchange"
            );
            assert!(DRAW.lock().unwrap().texts.iter().any(|text| text == "Child"));
        } else {
            assert_eq!(
                DRAW.lock().unwrap().frames,
                transport.frames_when_queued.unwrap() + 1,
                "the deferred redraw must still run after non-navigation input"
            );
        }
    }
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
        assert_eq!(
            state.texts.iter().any(|text| text == "Protected or unknown folder; navigation unavailable"),
            protected
        );
    }
}

#[test]
fn navigation_blanks_before_loading_without_redrawing_the_previous_grid() {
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
    let grid = Grid::from_json(
        br#"[{"type":4,"title":"Home","navigate_target":1},{"type":12,"col":0,"span_w":7,"span_h":4,"row":1}]"#,
    )
    .unwrap();
    let mut transport = TimedFolders {
        folders: FolderTransport(Service::new(FolderMemory { protected: false, nested: false })),
        frames_at_tap: None,
        frames_at_request: None,
    };
    browse(&app, &mut transport, grid, false, |_| false).unwrap();
    assert_eq!(
        transport.frames_at_tap.map(|frames| frames + 1),
        transport.frames_at_request,
        "navigation must blank before requesting the folder"
    );
    assert!(DRAW.lock().unwrap().texts.iter().any(|text| text == "Child"));
}

#[test]
fn navigation_preempts_preview_work_and_unpainted_tiles() {
    struct Memory(bool);
    impl Storage for Memory {
        type Error = ();
        fn read_bounded(&self, name: &str, limit: usize) -> core::result::Result<Option<Vec<u8>>, ()> {
            if name == "t_f1.json" {
                if self.0 {
                    return Ok(Some(br#"[{"type":7},{"type":10,"title":"Must not paint"}]"#.to_vec()));
                }
                return Ok(Some(
                    br#"[{"type":4,"title":"Next","navigate_target":2},{"type":10,"title":"Must not paint"}]"#.to_vec(),
                ));
            }
            FolderMemory { protected: false, nested: false }.read_bounded(name, limit)
        }
        fn replace(&self, _: &str, _: &[u8]) -> core::result::Result<(), ()> {
            panic!("unexpected write")
        }
    }
    struct T {
        documents: Service<Memory>,
        step: u8,
        awaiting_read: bool,
        popup: bool,
    }
    impl DesktopTransport for T {
        fn next_ui_event(&mut self, _: &App<'_>, timeout: u32) -> Result<Event> {
            self.step += 1;
            let value = match self.step {
                1 => TILE_BUTTON_BASE,
                2 => {
                    assert_eq!(timeout, 0, "remaining dirty tiles must not impose an idle wait");
                    button_base(1).unwrap()
                }
                _ => {
                    if self.popup {
                        assert_eq!(timeout, 250, "unpainted folder tiles must not spin the Settings popup");
                    }
                    CLOSE_BUTTON
                }
            };
            self.awaiting_read = self.step == 1 || self.step == 2 && !self.popup;
            Ok(Event { kind: EVENT_BUTTON, value, ..Event::default() })
        }
        fn poll_previews(&mut self, _: &App<'_>) -> Result<bool> {
            assert!(!self.awaiting_read, "navigation must precede queued preview updates");
            Ok(false)
        }
    }
    impl Transport for T {
        type Error = ();
        fn exchange(&mut self, request: &[u8], response: &mut [u8]) -> core::result::Result<usize, ()> {
            if self.awaiting_read {
                assert_eq!(
                    DRAW.lock().unwrap().rectangles.last(),
                    Some(&(0, 0, 1280, 800, visual::BACKGROUND)),
                    "the panel must already be blank when document loading starts"
                );
                self.awaiting_read = false;
            }
            document_dispatch::dispatch(&mut self.documents, 1, 0, request, response).map_err(|_| ())
        }
    }
    let _guard = DRAW_TEST.lock().unwrap();
    for popup in [false, true] {
        *DRAW.lock().unwrap() = DrawState::default();
        let api = live_api();
        let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
        let grid = Grid::from_json(br#"[{"type":4,"title":"Root","navigate_target":1}]"#).unwrap();
        let mut transport = T { documents: Service::new(Memory(popup)), step: 0, awaiting_read: false, popup };
        browse(&app, &mut transport, grid, false, |_| false).unwrap();
        let state = DRAW.lock().unwrap();
        assert!(!state.texts.iter().any(|text| text == "Must not paint"));
        if popup {
            assert!(state.texts.iter().any(|text| text == "Settings"));
        } else {
            assert!(state.texts.iter().any(|text| text == "Next"));
            assert!(state.texts.iter().any(|text| text == "Grandchild"));
        }
    }
}

#[test]
fn folder_navigation_drops_old_shared_entity_updates() {
    struct Memory;
    impl Storage for Memory {
        type Error = ();
        fn read_bounded(&self, name: &str, limit: usize) -> core::result::Result<Option<Vec<u8>>, ()> {
            if name == "t_f1.json" {
                return Ok(Some(br#"[{"type":1,"title":"Fresh room","sensor_entity":"sensor.room"},{"type":4,"title":"Back","navigate_target":0}]"#.to_vec()));
            }
            FolderMemory { protected: false, nested: false }.read_bounded(name, limit)
        }
        fn replace(&self, _: &str, _: &[u8]) -> core::result::Result<(), ()> {
            panic!("unexpected write")
        }
    }
    struct T {
        documents: Service<Memory>,
        inbox: Inbox,
        following: VecDeque<Vec<u8>>,
        next_request: u64,
        navigated: bool,
        text_start: Option<usize>,
        steps: usize,
    }
    impl T {
        fn push(&mut self, message: Vec<u8>) {
            if self.inbox.is_empty() {
                self.inbox.push(message).unwrap();
            } else {
                self.following.push_back(message);
            }
        }
    }
    impl DesktopTransport for T {
        fn next_ui_event(&mut self, _: &App<'_>, _: u32) -> Result<Event> {
            self.steps += 1;
            assert!(self.steps < 100, "navigation must not wait for an entire old update stream");
            let texts = &DRAW.lock().unwrap().texts;
            if !self.navigated && texts.iter().any(|text| text == "17") {
                self.navigated = true;
                Ok(Event { kind: EVENT_BUTTON, value: TILE_BUTTON_BASE, ..Event::default() })
            } else if self.navigated && texts.iter().any(|text| text == "99") {
                Ok(Event { kind: EVENT_BUTTON, value: CLOSE_BUTTON, ..Event::default() })
            } else {
                Ok(Event { kind: EVENT_TIMEOUT, ..Event::default() })
            }
        }
    }
    impl Transport for T {
        type Error = ();
        fn exchange(&mut self, request: &[u8], response: &mut [u8]) -> core::result::Result<usize, ()> {
            if let Some(operation) = ha_subscriptions::decode(request) {
                let id = self.next_request;
                self.next_request += 1;
                match operation {
                    ha_subscriptions::Request::SubscribeFresh { entity: "sensor.room", .. } => {
                        if self.navigated {
                            assert_eq!(id, 4, "shared entities require retirement and a fresh subscription");
                            self.push(
                                br#"{"id":2,"type":"event","event":{"c":{"sensor.room":{"+":{"s":"19"}}}}}"#.to_vec(),
                            );
                        }
                        self.push(format!(r#"{{"id":{id},"type":"result","success":true}}"#).into_bytes());
                        let value = if self.navigated { "99" } else { "17" };
                        self.push(
                            format!(
                                r#"{{"id":{id},"type":"event","event":{{"a":{{"sensor.room":{{"s":"{value}"}}}}}}}}"#
                            )
                            .into_bytes(),
                        );
                    }
                    ha_subscriptions::Request::Unsubscribe { subscription: 2, .. } => {
                        assert!(self.navigated);
                        self.push(
                            br#"{"id":2,"type":"event","event":{"c":{"sensor.room":{"+":{"s":"18"}}}}}"#.to_vec(),
                        );
                        self.push(format!(r#"{{"id":{id},"type":"result","success":true}}"#).into_bytes());
                    }
                    _ => panic!("unexpected subscription request"),
                }
                return Ok(document_wire::encode_response(response, request[1], 0, &id.to_le_bytes()).unwrap());
            }
            if matches!(request.get(1), Some(&ha_events::STATUS | &ha_events::READ | &ha_events::ACK)) {
                let result = self.inbox.dispatch(Some(1), 1, Connection::Ready, request, response).ok_or(());
                if request[1] == ha_events::ACK
                    && self.inbox.is_empty()
                    && let Some(message) = self.following.pop_front()
                {
                    self.inbox.push(message).unwrap();
                }
                return result;
            }
            if self.text_start.is_none() {
                let state = DRAW.lock().unwrap();
                assert_eq!(state.rectangles.last(), Some(&(0, 0, 1280, 800, visual::BACKGROUND)));
                self.text_start = Some(state.texts.len());
            }
            document_dispatch::dispatch(&mut self.documents, 1, 0, request, response).map_err(|_| ())
        }
    }
    let _guard = DRAW_TEST.lock().unwrap();
    *DRAW.lock().unwrap() = DrawState::default();
    let api = live_api();
    let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
    let grid = Grid::from_json(br#"[{"type":4,"title":"Open","navigate_target":1},{"type":1,"title":"Old room","sensor_entity":"sensor.room"}]"#).unwrap();
    let mut inbox = Inbox::default();
    inbox.clear().unwrap();
    let mut transport = T {
        documents: Service::new(Memory),
        inbox,
        following: VecDeque::new(),
        next_request: 2,
        navigated: false,
        text_start: None,
        steps: 0,
    };
    browse(&app, &mut transport, grid, true, |_| false).unwrap();
    let state = DRAW.lock().unwrap();
    let fresh = &state.texts[transport.text_start.unwrap()..];
    assert!(fresh.iter().any(|text| text == "99"));
    assert!(!fresh.iter().any(|text| matches!(text.as_str(), "17" | "18" | "19" | "Old room")));
    assert_eq!(transport.next_request, 5);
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

mod dart_handoff {
    use super::*;

    #[derive(Default)]
    struct State {
        launches: Vec<String>,
        layers: Vec<u32>,
        running: bool,
        exit: i32,
        launch_error: i32,
        frames_at_launch: usize,
        background_exchanges: usize,
        status_error: bool,
    }
    static STATE: Mutex<Option<State>> = Mutex::new(None);
    unsafe extern "C" fn launch(path: *const u8, len: u32, _: *const u8, args_len: u32) -> i32 {
        assert_eq!(args_len, 0);
        let path = core::str::from_utf8(unsafe { core::slice::from_raw_parts(path, len as usize) }).unwrap();
        let mut state = STATE.lock().unwrap();
        let state = state.as_mut().unwrap();
        state.launches.push(path.into());
        if state.launch_error != 0 {
            return state.launch_error;
        }
        state.running = true;
        state.frames_at_launch = DRAW.lock().unwrap().frames;
        42
    }
    unsafe extern "C" fn status(pid: u32) -> i32 {
        assert_eq!(pid, 42);
        let state = STATE.lock().unwrap();
        let state = state.as_ref().unwrap();
        if state.status_error {
            Error::IO.0
        } else if state.running {
            0
        } else {
            state.exit
        }
    }
    unsafe extern "C" fn layer(foreground: u32) -> i32 {
        STATE.lock().unwrap().as_mut().unwrap().layers.push(foreground);
        0
    }
    static PROCESS: esp32os_app::raw::ProcessV1 = esp32os_app::raw::ProcessV1 {
        version: 1,
        struct_size: core::mem::size_of::<esp32os_app::raw::ProcessV1>() as u32,
        launch,
        status,
        window_layer: layer,
    };
    unsafe extern "C" fn interface(id: u32, version: u32, out: *mut *const c_void) -> i32 {
        if id == esp32os_app::CAP_PROCESS && version == 1 {
            unsafe {
                out.write(core::ptr::from_ref(&PROCESS).cast());
            }
            0
        } else {
            unsafe { live_interface(id, version, out) }
        }
    }

    #[test]
    fn dart_launch_keeps_live_updates_without_overpainting_and_restores_folder() {
        struct T {
            live: LiveTransport,
            step: usize,
        }
        impl Transport for T {
            type Error = ();
            fn exchange(&mut self, request: &[u8], response: &mut [u8]) -> core::result::Result<usize, ()> {
                {
                    let mut state = STATE.lock().unwrap();
                    let state = state.as_mut().unwrap();
                    if state.running {
                        state.background_exchanges += 1;
                    }
                }
                self.live.exchange(request, response)
            }
        }
        impl DesktopTransport for T {
            fn next_ui_event(&mut self, _: &App<'_>, _: u32) -> Result<Event> {
                self.step += 1;
                let value = match self.step {
                    1 => Some(button_base(0)?),
                    2..=4 => {
                        let mut state = STATE.lock().unwrap();
                        let state = state.as_mut().unwrap();
                        assert_eq!(
                            DRAW.lock().unwrap().frames,
                            state.frames_at_launch,
                            "parent redraws must not cover the running game"
                        );
                        state.status_error = self.step < 4;
                        if self.step == 3 {
                            return Ok(Event { kind: EVENT_REDRAW, ..Event::default() });
                        }
                        Some(button_base(0)?)
                    }
                    5 => {
                        STATE.lock().unwrap().as_mut().unwrap().running = false;
                        None
                    }
                    6 => Some(button_base(0)?),
                    7 => Some(button_base(2)?),
                    8 => {
                        let mut state = STATE.lock().unwrap();
                        let state = state.as_mut().unwrap();
                        state.running = false;
                        state.exit = 3;
                        None
                    }
                    _ => Some(CLOSE_BUTTON),
                };
                Ok(value.map_or(Event::default(), |value| Event { kind: EVENT_BUTTON, value, ..Event::default() }))
            }
        }
        let _guard = DRAW_TEST.lock().unwrap();
        *DRAW.lock().unwrap() = DrawState::default();
        *STATE.lock().unwrap() = Some(State { exit: 1, ..State::default() });
        let mut api = live_api();
        api.get_interface = interface;
        let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
        let grid = Grid::from_json(
            br#"[
            {"type":20,"title":"Darts","col":0,"row":0},
            {"type":1,"entity_id":"sensor.room","col":1,"row":0}
        ]"#,
        )
        .unwrap();
        let mut transport = T { live: LiveTransport::new(), step: 0 };
        browse(&app, &mut transport, grid, true, |_| false).unwrap();
        let state = STATE.lock().unwrap();
        let state = state.as_ref().unwrap();
        assert_eq!(state.launches, ["/sys/apps/HATi-Dart.eapp", "/sys/apps/HATi-Dart.eapp"]);
        assert_eq!(state.layers, [0, 1, 0, 1]);
        assert!(state.background_exchanges > 0);
        let drawn = DRAW.lock().unwrap();
        assert!(drawn.buttons.contains(&button_base(4).unwrap()));
        assert!(drawn.texts.iter().any(|text| text == "23"));
        assert!(drawn.texts.iter().any(|text| text == "HATi Dart stopped unexpectedly; see log"));
        assert_eq!(drawn.logs.iter().filter(|log| log.contains("Dart status failed")).count(), 1);
        assert!(drawn.logs.iter().any(|log| log.contains("Dart exited: Crashed")));
    }

    #[test]
    fn missing_dart_or_process_capability_leaves_the_folder_usable_with_an_error() {
        let _guard = DRAW_TEST.lock().unwrap();
        for supported in [true, false] {
            *STATE.lock().unwrap() = Some(State { launch_error: Error::NOT_FOUND.0, ..State::default() });
            *DRAW.lock().unwrap() = DrawState {
                script: vec![
                    Event { kind: EVENT_BUTTON, value: button_base(0).unwrap(), ..Event::default() },
                    Event { kind: EVENT_BUTTON, value: button_base(0).unwrap(), ..Event::default() },
                    Event { kind: EVENT_BUTTON, value: CLOSE_BUTTON, ..Event::default() },
                ],
                ..DrawState::default()
            };
            let mut api = live_api();
            if supported {
                api.get_interface = interface;
            }
            let app = unsafe { App::from_raw(&api.font.base) }.unwrap();
            let grid = Grid::from_json(br#"[{"type":20,"title":"Darts"}]"#).unwrap();
            browse(&app, &mut LiveTransport::new(), grid, false, |_| false).unwrap();
            let state = STATE.lock().unwrap();
            let state = state.as_ref().unwrap();
            assert_eq!(state.launches.len(), usize::from(supported));
            assert_eq!(state.layers, if supported { vec![0, 1] } else { vec![] });
            let drawn = DRAW.lock().unwrap();
            assert!(drawn.buttons.contains(&button_base(1).unwrap()));
            assert!(drawn.texts.iter().any(|text| text == "Could not launch HATi Dart; see log"));
            assert!(drawn.logs.iter().any(|log| log.contains("Dart unavailable")));
        }
    }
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
        if matches!(args, "--fullscreen-worker" | "--lvgl-fullscreen-worker") && state.fail_fullscreen_launch {
            return Error::IO.0;
        }
        if matches!(args, "--fullscreen-worker" | "--lvgl-fullscreen-worker") { 43 } else { 42 }
    }
    unsafe extern "C" fn status(pid: u32) -> i32 {
        let state = STATE.lock().unwrap();
        let state = state.as_ref().unwrap();
        if pid == 43 && state.status_error { Error::IO.0 } else { i32::from(pid == 43 && state.fullscreen_exited) }
    }
    unsafe extern "C" fn layer(foreground: u32) -> i32 {
        STATE.lock().unwrap().as_mut().unwrap().layers.push(foreground);
        0
    }
    static PROCESS: ProcessV1 = ProcessV1 {
        version: 1,
        struct_size: core::mem::size_of::<ProcessV1>() as u32,
        launch,
        status,
        window_layer: layer,
    };
    unsafe extern "C" fn sleep(_: u32) -> i32 {
        0
    }
    static CLOCK_V2: ClockV2 = ClockV2 {
        version: 2,
        struct_size: core::mem::size_of::<ClockV2>() as u32,
        monotonic_ns: live_monotonic_ns,
        sleep_ms: sleep,
    };
    unsafe extern "C" fn publish(_: *const u8, _: u32, _: u32) -> i32 {
        0
    }
    unsafe extern "C" fn unpublish() -> i32 {
        0
    }
    unsafe extern "C" fn discover(_: *const u8, _: u32, _: u32, _: *mut u32) -> i32 {
        Error::UNSUPPORTED.0
    }
    unsafe extern "C" fn request(_: u32, _: u32, _: u32, _: *const u8, _: u32) -> i32 {
        Error::UNSUPPORTED.0
    }
    unsafe extern "C" fn reply(_: u32, _: u32, _: *const u8, _: u32) -> i32 {
        Error::UNSUPPORTED.0
    }
    unsafe extern "C" fn send(peer: u32, data: *const u8, length: u32) -> i32 {
        let mut state = STATE.lock().unwrap();
        let state = state.as_mut().unwrap();
        if core::mem::take(&mut state.busy_once) {
            return Error::BUSY.0;
        }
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
    unsafe extern "C" fn cancel(_: u32) -> i32 {
        0
    }
    unsafe extern "C" fn watch(peer: u32) -> i32 {
        STATE.lock().unwrap().as_mut().unwrap().watched.push(peer);
        0
    }
    static IPC_V1: IpcV1 = IpcV1 {
        version: 1,
        struct_size: core::mem::size_of::<IpcV1>() as u32,
        publish,
        unpublish,
        discover,
        request,
        reply,
        event: send,
        receive,
        cancel,
    };
    static IPC_V2: IpcV2 = IpcV2 {
        base: IpcV1 {
            version: 2,
            struct_size: core::mem::size_of::<IpcV2>() as u32,
            publish,
            unpublish,
            discover,
            request,
            reply,
            event: send,
            receive,
            cancel,
        },
        watch,
        unwatch: watch,
    };
    unsafe extern "C" fn interface(id: u32, version: u32, out: *mut *const c_void) -> i32 {
        let value = match (id, version) {
            (esp32os_app::CAP_IPC, 1) => core::ptr::from_ref(&IPC_V1).cast(),
            (esp32os_app::CAP_IPC, 2) => core::ptr::from_ref(&IPC_V2).cast(),
            (esp32os_app::CAP_CLOCK, 2) => core::ptr::from_ref(&CLOCK_V2).cast(),
            (esp32os_app::CAP_PROCESS, 1) => core::ptr::from_ref(&PROCESS).cast(),
            _ => return Error::UNSUPPORTED.0,
        };
        unsafe {
            out.write(value);
        }
        0
    }

    fn incoming_from(peer: u32, data: Vec<u8>) {
        STATE.lock().unwrap().as_mut().unwrap().incoming.push_back((
            IpcMessage { kind: esp32os_app::IPC_EVENT, peer, length: data.len() as u32, ..IpcMessage::default() },
            data,
        ));
    }

    fn incoming(data: Vec<u8>) {
        incoming_from(42, data);
    }

    #[test]
    fn camera_launches_its_own_workers_and_restores_the_desktop_and_preview_after_fullscreen() {
        let _guard = DRAW_TEST.lock().unwrap();
        *DRAW.lock().unwrap() = DrawState::default();
        *STATE.lock().unwrap() = Some(State::default());
        let mut api = live_api();
        api.get_interface = interface;
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
        let mut transport = DocumentTransport::new(
            &app,
            9,
            1,
            5_000,
            PendingEvents {
                close: false,
                ui: VecDeque::new(),
                service_peer: 9,
                lvgl_peer: None,
                popup_scene: None,
                live_changed: false,
                wake_enabled: false,
                previews: gallery_preview::Previews::new(256 * 1024),
                preview_changed: false,
                worker: None,
                camera_worker: None,
                gallery_notice: None,
                worker_exited: None,
                selection: None,
                fullscreen: None,
            },
        )
        .unwrap();
        let grid = Grid::from_json(br#"[{"type":18,"entity_id":"camera.front","col":0,"row":0}]"#).unwrap();
        transport.configure_previews(&app, &grid, 1280, 800).unwrap();
        assert!(transport.events().worker.is_none());
        assert_eq!(
            STATE.lock().unwrap().as_ref().unwrap().launches,
            [("/sys/apps/hati-camera.eapp".into(), "--preview-worker".into())]
        );
        let mut bytes = [0; esp32os_app::IPC_MAX_PAYLOAD];
        let size = gallery_worker::encode(GalleryMessage::Ready, &mut bytes).unwrap();
        incoming(bytes[..size].to_vec());
        transport.poll_previews(&app).unwrap();
        assert!(matches!(
            gallery_worker::decode(STATE.lock().unwrap().as_ref().unwrap().outgoing.last().unwrap()),
            Some(GalleryMessage::StartHa { interval: 2, source: gallery::Source::ImageEntity("camera.front"), .. })
        ));
        transport.open_preview(0).unwrap();
        transport.poll_previews(&app).unwrap();
        let size = gallery_worker::encode(GalleryMessage::Selection { generation: 1, index: 0 }, &mut bytes).unwrap();
        incoming(bytes[..size].to_vec());
        transport.poll_previews(&app).unwrap();
        assert_eq!(
            STATE.lock().unwrap().as_ref().unwrap().launches.last().unwrap(),
            &("/sys/apps/hati-camera.eapp".into(), "--lvgl-fullscreen-worker".into())
        );
        let size = gallery_worker::encode(GalleryMessage::Ready, &mut bytes).unwrap();
        incoming_from(43, bytes[..size].to_vec());
        transport.poll_previews(&app).unwrap();
        transport.poll_previews(&app).unwrap();
        assert!(matches!(
            gallery_worker::decode(STATE.lock().unwrap().as_ref().unwrap().outgoing.last().unwrap()),
            Some(GalleryMessage::FullscreenHa {
                interval: 2,
                source: gallery::Source::ImageEntity("camera.front"),
                ..
            })
        ));
        STATE.lock().unwrap().as_mut().unwrap().fullscreen_exited = true;
        transport.poll_previews(&app).unwrap();
        assert!(!transport.fullscreen_active());
        assert_eq!(STATE.lock().unwrap().as_ref().unwrap().layers, [0, 1]);
        assert_eq!(
            gallery_worker::decode(STATE.lock().unwrap().as_ref().unwrap().outgoing.last().unwrap()),
            Some(GalleryMessage::Resume { generation: 1, index: 0 })
        );
        STATE.lock().unwrap().as_mut().unwrap().fullscreen_exited = false;
        transport.open_preview(0).unwrap();
        transport.poll_previews(&app).unwrap();
        let size = gallery_worker::encode(GalleryMessage::Selection { generation: 1, index: 0 }, &mut bytes).unwrap();
        incoming(bytes[..size].to_vec());
        transport.poll_previews(&app).unwrap();
        assert_eq!(
            STATE.lock().unwrap().as_ref().unwrap().launches.last().unwrap(),
            &("/sys/apps/hati-camera.eapp".into(), "--lvgl-fullscreen-worker".into())
        );
        assert!(transport.fullscreen_active());
        let size = gallery_worker::encode(GalleryMessage::Ready, &mut bytes).unwrap();
        incoming_from(43, bytes[..size].to_vec());
        transport.poll_previews(&app).unwrap();
        transport.poll_previews(&app).unwrap();
        STATE.lock().unwrap().as_mut().unwrap().fullscreen_exited = true;
        transport.poll_previews(&app).unwrap();
        assert!(!transport.fullscreen_active());
        assert_eq!(STATE.lock().unwrap().as_ref().unwrap().layers, [0, 1, 0, 1]);
    }

    #[test]
    fn launches_watches_configures_and_stops_the_worker() {
        let _guard = DRAW_TEST.lock().unwrap();
        *DRAW.lock().unwrap() = DrawState::default();
        *STATE.lock().unwrap() = Some(State { busy_once: true, ..State::default() });
        let mut api = live_api();
        api.get_interface = interface;
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api.font.base)) }.unwrap();
        let mut transport = DocumentTransport::new(
            &app,
            9,
            1,
            5_000,
            PendingEvents {
                close: false,
                ui: VecDeque::new(),
                service_peer: 9,
                lvgl_peer: None,
                popup_scene: None,
                live_changed: false,
                wake_enabled: false,
                previews: gallery_preview::Previews::new(256 * 1024),
                preview_changed: false,
                worker: None,
                camera_worker: None,
                gallery_notice: None,
                worker_exited: None,
                selection: None,
                fullscreen: None,
            },
        )
        .unwrap();
        let grid = Grid::from_json(br#"[{"type":22,"gallery_path":"photos","col":0,"row":0}]"#).unwrap();
        transport.configure_previews(&app, &grid, 1280, 728).unwrap();
        assert_eq!(
            STATE.lock().unwrap().as_ref().unwrap().launches,
            [("/sys/apps/hati-gallery.eapp".into(), "--preview-worker".into())]
        );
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
        let GalleryMessage::StartSd { generation, folder, .. } = gallery_worker::decode(&sent).unwrap() else {
            panic!("missing start")
        };
        assert_eq!(folder, "photos");
        assert_eq!(STATE.lock().unwrap().as_ref().unwrap().watched, [42]);
        let frame = Frame { generation, sequence: 1, width: 2, height: 1 };
        for request in
            [Request::Begin(frame), Request::Write { frame, offset: 0, data: &[1, 2, 3, 4] }, Request::Publish(frame)]
        {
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
        let len =
            gallery_worker::encode(GalleryMessage::Failure { generation, error: Error::IO.0 }, &mut bytes).unwrap();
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
        assert_eq!(
            STATE.lock().unwrap().as_ref().unwrap().launches.last().unwrap(),
            &("/sys/apps/hati-gallery.eapp".into(), "--lvgl-fullscreen-worker".into())
        );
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
            assert_eq!(
                gallery_worker::decode(state.outgoing.last().unwrap()),
                Some(GalleryMessage::Resume { generation, index: 1 })
            );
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
            assert_eq!(
                gallery_worker::decode(state.outgoing.last().unwrap()),
                Some(GalleryMessage::Resume { generation, index: 1 })
            );
        }
        transport.open_preview(0).unwrap();
        transport.poll_previews(&app).unwrap();
        let mut queued_selection = vec![0; esp32os_app::IPC_MAX_PAYLOAD];
        let len =
            gallery_worker::encode(GalleryMessage::Selection { generation, index: 0 }, &mut queued_selection).unwrap();
        queued_selection.truncate(len);
        transport
            .events_mut()
            .ipc(
                IpcMessage { kind: esp32os_app::IPC_EVENT, peer: 42, length: len as u32, ..IpcMessage::default() },
                &queued_selection,
            )
            .unwrap();
        assert!(transport.events().selection.is_some());
        let empty = Grid::from_json(br#"[]"#).unwrap();
        transport.configure_previews(&app, &empty, 1280, 728).unwrap();
        let mut stale_selection = vec![0; esp32os_app::IPC_MAX_PAYLOAD];
        let len =
            gallery_worker::encode(GalleryMessage::Selection { generation, index: 0 }, &mut stale_selection).unwrap();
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
        let mut transport = DocumentTransport::new(
            &app,
            9,
            1,
            5_000,
            PendingEvents {
                close: false,
                ui: VecDeque::new(),
                service_peer: 9,
                lvgl_peer: None,
                popup_scene: None,
                live_changed: false,
                wake_enabled: false,
                previews: gallery_preview::Previews::new(256 * 1024),
                preview_changed: false,
                worker: None,
                camera_worker: None,
                gallery_notice: None,
                worker_exited: None,
                selection: None,
                fullscreen: Some(Fullscreen {
                    pid: 43,
                    worker_pid: 7,
                    generation: 1,
                    index: 0,
                    ready: true,
                    watched: true,
                    started: false,
                    acknowledge: false,
                    exited: false,
                    failed: false,
                    status_error: false,
                }),
            },
        )
        .unwrap();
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
