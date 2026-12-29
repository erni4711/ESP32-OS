use super::*;
use alloc::vec;
use core::ffi::c_void;
use esp32os_app::raw::{self, DiscoveryExtension, FontExtension};
use hati_core::service_settings;
use std::sync::Mutex;

struct Pin;
impl admin_security::Store for Pin {
    type Error = ();
    fn read_pin(&self, out: &mut [u8]) -> core::result::Result<Option<usize>, ()> {
        out[..4].copy_from_slice(b"0123");
        Ok(Some(4))
    }
    fn read_fingerprint(&self, out: &mut [u8]) -> core::result::Result<Option<usize>, ()> {
        out[..64].fill(b'a');
        Ok(Some(64))
    }
}

#[derive(Default)]
struct Settings(Mutex<Option<Vec<u8>>>);
impl service_settings::Store for Settings {
    type Error = ();
    fn read_home_assistant(&self, out: &mut [u8]) -> core::result::Result<Option<usize>, ()> {
        let value = self.0.lock().unwrap();
        let Some(value) = value.as_ref() else { return Ok(None) };
        out.get_mut(..value.len()).ok_or(())?.copy_from_slice(value);
        Ok(Some(value.len()))
    }
    fn write_home_assistant(&self, value: &[u8]) -> core::result::Result<(), ()> {
        *self.0.lock().unwrap() = Some(value.to_vec());
        Ok(())
    }
}

struct Reply {
    status: u32,
    length: usize,
    body: Vec<u8>,
    headers: Vec<u8>,
}

const TRACE_ACCEPT: u8 = 254;
const TRACE_BODY: u8 = 253;

struct State {
    frames: Vec<Vec<u8>>,
    next: usize,
    reads: Vec<(u32, u32, usize)>,
    accepted: Vec<u32>,
    simulated_empty: bool,
    body_sleep: bool,
    defer_reply_once: bool,
    ipc_sleep: bool,
    trace: Vec<(u8, u32)>,
    operations: Vec<u8>,
    ids: Vec<u32>,
    pending: Option<(u32, Vec<u8>)>,
    security: admin_security::Service,
    settings: Settings,
    replies: Vec<Reply>,
    stopped: bool,
    stop_error: bool,
    logs: Vec<Vec<u8>>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

unsafe extern "C" fn start(_: *const u8, _: u32) -> i32 {
    9
}
unsafe extern "C" fn stop(handle: u32) -> i32 {
    if handle != 9 {
        return -33;
    }
    let mut state = STATE.lock().unwrap();
    let state = state.as_mut().unwrap();
    state.stopped = true;
    if state.stop_error { -38 } else { 0 }
}
unsafe extern "C" fn claim(handle: u32, request: *mut raw::HttpsRequest) -> i32 {
    if handle != 9 {
        return -33;
    }
    let mut state = STATE.lock().unwrap();
    let state = state.as_mut().unwrap();
    let Some(frame) = state.frames.get(state.next) else { return -40 };
    unsafe {
        request.write(raw::HttpsRequest { id: state.next as u32 + 1, length: frame.len() as u32 });
    }
    state.next += 1;
    0
}
unsafe extern "C" fn read(handle: u32, id: u32, offset: u32, out: *mut u8, cap: u32) -> i32 {
    if handle != 9 || id == 0 {
        return -33;
    }
    let mut state = STATE.lock().unwrap();
    let state = state.as_mut().unwrap();
    let frame = &state.frames[id as usize - 1];
    let offset = offset as usize;
    if offset > frame.len() {
        return -33;
    }
    let head_len = frame.len() - http_wire::decode_request(frame).map_or(0, |request| request.body.len());
    if offset >= head_len {
        if !state.accepted.contains(&id) {
            return -33;
        }
        if id == 4 && !state.simulated_empty {
            state.simulated_empty = true;
            state.body_sleep = true;
            return -40;
        }
    }
    let count = (frame.len() - offset).min(cap as usize).min(512);
    unsafe {
        core::ptr::copy_nonoverlapping(frame.as_ptr().add(offset), out, count);
    }
    if offset >= head_len {
        state.trace.push((TRACE_BODY, id));
    }
    state.reads.push((id, offset as u32, count));
    count as i32
}
unsafe extern "C" fn begin(handle: u32, id: u32, status: u32, headers: *const u8, header_len: u32, len: u32) -> i32 {
    if handle != 9 {
        return -33;
    }
    if id == 2 {
        return -43;
    }
    let headers = unsafe { core::slice::from_raw_parts(headers, header_len as usize) }.to_vec();
    STATE.lock().unwrap().as_mut().unwrap().replies.push(Reply { status, length: len as usize, body: Vec::new(), headers });
    0
}
unsafe extern "C" fn write(handle: u32, _: u32, offset: u32, data: *const u8, len: u32) -> i32 {
    if handle != 9 {
        return -33;
    }
    let mut state = STATE.lock().unwrap();
    let reply = state.as_mut().unwrap().replies.last_mut().unwrap();
    if offset as usize != reply.body.len() {
        return -33;
    }
    reply.body.extend_from_slice(unsafe { core::slice::from_raw_parts(data, len as usize) });
    0
}
unsafe extern "C" fn finish(handle: u32, _: u32) -> i32 {
    if handle != 9 {
        return -33;
    }
    let state = STATE.lock().unwrap();
    let reply = state.as_ref().unwrap().replies.last().unwrap();
    if reply.length == reply.body.len() { 0 } else { -33 }
}
unsafe extern "C" fn accept_body(handle: u32, id: u32) -> i32 {
    if handle != 9 {
        return -33;
    }
    let mut state = STATE.lock().unwrap();
    let state = state.as_mut().unwrap();
    state.accepted.push(id);
    state.trace.push((TRACE_ACCEPT, id));
    0
}
static HTTPS: raw::HttpsListenerV3 = raw::HttpsListenerV3 {
    base: raw::HttpsListenerV2 {
        base: raw::HttpsListenerV1 {
            version: 3,
            struct_size: core::mem::size_of::<raw::HttpsListenerV3>() as u32,
            start,
            stop,
            claim,
            read,
            begin_response: begin,
            write_response: write,
            finish_response: finish,
        },
        accept_body,
    },
    begin_stream: begin,
    write_stream: write,
    finish_stream: finish,
    abort_stream: finish,
};

unsafe extern "C" fn publish(_: *const u8, _: u32, _: u32) -> i32 {
    0
}
unsafe extern "C" fn unpublish() -> i32 {
    0
}
unsafe extern "C" fn discover(_: *const u8, _: u32, _: u32, out: *mut u32) -> i32 {
    unsafe {
        out.write(42);
    }
    0
}
unsafe extern "C" fn request(peer: u32, id: u32, _: u32, data: *const u8, len: u32) -> i32 {
    if peer != 42 {
        return -33;
    }
    let input = unsafe { core::slice::from_raw_parts(data, len as usize) };
    let mut state = STATE.lock().unwrap();
    let state = state.as_mut().unwrap();
    state.operations.push(input[1]);
    state.trace.push((input[1], state.next as u32));
    state.ids.push(id);
    let mut output = [0; 2048];
    let size = match input[1] {
        admin_security::VERIFY | admin_security::PIN_REQUIRED | admin_security::FINGERPRINT => {
            state.security.dispatch(&Pin, input, 0, &mut output).unwrap()
        }
        service_settings::GET_HOME_ASSISTANT | service_settings::SET_HOME_ASSISTANT => {
            service_settings::dispatch(&state.settings, input, &mut output).unwrap()
        }
        _ => return -33,
    };
    state.pending = Some((id, output[..size].to_vec()));
    0
}
unsafe extern "C" fn receive(info: *mut raw::IpcMessage, out: *mut u8, cap: u32) -> i32 {
    let mut state = STATE.lock().unwrap();
    let state = state.as_mut().unwrap();
    if state.defer_reply_once && state.pending.is_some() {
        state.defer_reply_once = false;
        state.ipc_sleep = true;
        return -40;
    }
    let Some((id, data)) = state.pending.take() else { return -40 };
    if data.len() > cap as usize {
        return -37;
    }
    unsafe {
        info.write(raw::IpcMessage {
            kind: esp32os_app::IPC_REPLY,
            peer: 42,
            request_id: id,
            status: 0,
            length: data.len() as u32,
        });
        core::ptr::copy_nonoverlapping(data.as_ptr(), out, data.len());
    }
    0
}
unsafe extern "C" fn reply(_: u32, _: u32, _: *const u8, _: u32) -> i32 {
    -33
}
unsafe extern "C" fn ipc_event(_: u32, _: *const u8, _: u32) -> i32 {
    -33
}
unsafe extern "C" fn cancel(_: u32) -> i32 {
    -36
}
static IPC: raw::IpcV1 = raw::IpcV1 {
    version: 1,
    struct_size: core::mem::size_of::<raw::IpcV1>() as u32,
    publish,
    unpublish,
    discover,
    request,
    reply,
    event: ipc_event,
    receive,
    cancel,
};
unsafe extern "C" fn monotonic_ns() -> u64 {
    0
}
unsafe extern "C" fn sleep_ms(_: u32) -> i32 {
    let mut state = STATE.lock().unwrap();
    let state = state.as_mut().unwrap();
    if state.body_sleep {
        state.body_sleep = false;
        0
    } else if state.ipc_sleep {
        state.ipc_sleep = false;
        0
    } else {
        -9
    }
}
static CLOCK: raw::ClockV2 =
    raw::ClockV2 { version: 2, struct_size: core::mem::size_of::<raw::ClockV2>() as u32, monotonic_ns, sleep_ms };
unsafe extern "C" fn interface(id: u32, version: u32, out: *mut *const c_void) -> i32 {
    let pointer = match (id, version) {
        (esp32os_app::CAP_IPC, 1) => core::ptr::from_ref(&IPC).cast(),
        (esp32os_app::CAP_CLOCK, 2) => core::ptr::from_ref(&CLOCK).cast(),
        (esp32os_app::CAP_HTTPS_LISTENER, 3) => core::ptr::from_ref(&HTTPS).cast(),
        _ => return -34,
    };
    unsafe {
        out.write(pointer);
    }
    0
}
unsafe extern "C" fn window(_: i32, _: i32, _: u32, _: u32, _: *const u8, _: u32) -> i32 {
    -33
}
unsafe extern "C" fn redraw(_: u32) -> i32 {
    -33
}
unsafe extern "C" fn rectangle(_: i32, _: i32, _: u32, _: u32, _: u32) -> i32 {
    -33
}
unsafe extern "C" fn text(_: i32, _: i32, _: u32, _: *const u8, _: u32) -> i32 {
    -33
}
unsafe extern "C" fn button(_: i32, _: i32, _: u32, _: u32, _: u32, _: u32) -> i32 {
    -33
}
unsafe extern "C" fn app_event(_: u32, output: *mut raw::Event) -> i32 {
    let state = STATE.lock().unwrap();
    let kind = if state.as_ref().unwrap().ipc_sleep { esp32os_app::EVENT_REDRAW } else { esp32os_app::EVENT_TIMEOUT };
    unsafe {
        output.write(raw::Event { kind, ..Default::default() });
    }
    0
}
unsafe extern "C" fn file_read(_: *const u8, _: u32, _: u32, _: *mut u8, _: u32) -> i32 {
    -33
}
unsafe extern "C" fn file_write(_: *const u8, _: u32, _: *const u8, _: u32) -> i32 {
    -33
}
unsafe extern "C" fn alloc(_: u32) -> *mut c_void {
    core::ptr::null_mut()
}
unsafe extern "C" fn free(_: *mut c_void) -> i32 {
    0
}
unsafe extern "C" fn log(data: *const u8, len: u32) -> i32 {
    let message = unsafe { core::slice::from_raw_parts(data, len as usize) };
    STATE.lock().unwrap().as_mut().unwrap().logs.push(message.to_vec());
    0
}
unsafe extern "C" fn font_load(_: *const u8, _: u32, _: *mut *mut c_void) -> i32 {
    -33
}
unsafe extern "C" fn font_draw(_: *const c_void, _: i32, _: i32, _: u32, _: *const u8, _: u32) -> i32 {
    -33
}
unsafe extern "C" fn font_free(_: *mut c_void) {}

fn frame(headers: &[Header<'_>], body: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0; body.len() + 1024];
    let len = http_wire::encode_request("PUT", "/admin/settings", headers, body, &mut bytes).unwrap();
    bytes.truncate(len);
    bytes
}

#[test]
fn actual_admin_loop_checks_pin_before_reading_large_body_and_updates_settings() {
    let headers = [Header { name: "Authorization", value: "Bearer 0123" }, Header { name: "X-HATi-Admin", value: "1" }];
    let body = br#"{"home_assistant_url":"https://ha.test","home_assistant_token":"private-token"}"#;
    let mut exact_limit = body.to_vec();
    exact_limit.resize(hati_core::settings::MAX_ADMIN_SETTINGS_BYTES, b' ');
    let extra = "x".repeat(900);
    let long_headers = [headers[0], headers[1], Header { name: "X-Extra", value: &extra }];
    let mut invalid_length = frame(&headers, body);
    invalid_length[8..12].copy_from_slice(&((http_wire::MAX_BODY + 1) as u32).to_le_bytes());
    let screenshot = |headers: &[Header<'_>]| {
        let mut frame = vec![0; 1024];
        let size = http_wire::encode_request("GET", "/admin/screenshot", headers, &[], &mut frame).unwrap();
        frame.truncate(size);
        frame
    };
    let remote_step = |headers: &[Header<'_>]| {
        let body = b"0123456789abcdef0123456789abcdef,1\nd10,20";
        let mut frame = vec![0; 1024];
        let size = http_wire::encode_request("PUT", "/admin/remote/step", headers, body, &mut frame).unwrap();
        frame.truncate(size);
        frame
    };
    *STATE.lock().unwrap() = Some(State {
        frames: vec![
            frame(&[], &vec![b' '; 12_000]),
            frame(&headers, &vec![b' '; 12_000]),
            frame(&headers, &vec![b' '; hati_core::settings::MAX_ADMIN_SETTINGS_BYTES + 1]),
            frame(&long_headers, &exact_limit),
            frame(&headers, body),
            vec![0; http_wire::REQUEST_PREFIX - 1],
            invalid_length,
            screenshot(&[]),
            screenshot(&headers),
            remote_step(&[]),
            remote_step(&headers),
            remote_step(&headers[..1]),
        ],
        next: 0,
        reads: Vec::new(),
        accepted: Vec::new(),
        simulated_empty: false,
        body_sleep: false,
        defer_reply_once: false,
        ipc_sleep: false,
        trace: Vec::new(),
        operations: Vec::new(),
        ids: Vec::new(),
        pending: None,
        security: admin_security::Service::default(),
        settings: Settings::default(),
        replies: Vec::new(),
        stopped: false,
        stop_error: false,
        logs: Vec::new(),
    });
    let api = DiscoveryExtension {
        font: FontExtension {
            base: raw::Api {
                abi_version: 1,
                struct_size: core::mem::size_of::<DiscoveryExtension>() as u32,
                window,
                redraw,
                rectangle,
                text,
                button,
                event: app_event,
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
        get_interface: interface,
    };
    let app = unsafe { App::from_raw(core::ptr::from_ref(&api).cast()) }.unwrap();
    assert_eq!(run(&app, ""), Err(Error::IO));
    let guard = STATE.lock().unwrap();
    let state = guard.as_ref().unwrap();
    assert!(state.stopped);
    assert_eq!(
        state.operations,
        [
            admin_security::VERIFY,
            admin_security::VERIFY,
            admin_security::VERIFY,
            admin_security::VERIFY,
            service_settings::SET_HOME_ASSISTANT,
            admin_security::VERIFY,
            service_settings::SET_HOME_ASSISTANT,
            admin_security::VERIFY,
            admin_security::VERIFY,
            admin_security::VERIFY,
            admin_security::VERIFY,
            admin_security::VERIFY,
        ]
    );
    assert_eq!(state.ids, [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);
    assert_eq!(state.accepted, [4, 5, 11]);
    assert!(state.simulated_empty);
    for id in [4, 5] {
        let position = |step| state.trace.iter().position(|event| *event == (step, id)).unwrap();
        assert!(position(admin_security::VERIFY) < position(TRACE_ACCEPT));
        assert!(position(TRACE_ACCEPT) < position(TRACE_BODY));
    }
    for id in 1..=3 {
        let frame = &state.frames[id as usize - 1];
        let head_len = http_wire::decode_request(frame).unwrap().body.len();
        let head_len = frame.len() - head_len;
        let reads: Vec<_> = state.reads.iter().filter(|(request, _, _)| *request == id).collect();
        assert_eq!(reads.first().map(|(_, offset, count)| (*offset, *count)), Some((0, http_wire::REQUEST_PREFIX)));
        assert!(reads.iter().all(|(_, offset, count)| *offset as usize + *count <= head_len));
        assert_eq!(reads.last().map(|(_, offset, count)| *offset as usize + *count), Some(head_len));
    }
    let frame = &state.frames[3];
    let head_len = frame.len() - http_wire::decode_request(frame).unwrap().body.len();
    assert!(
        state
            .reads
            .iter()
            .any(|(id, offset, count)| *id == 4 && *offset == http_wire::REQUEST_PREFIX as u32 && *count == 512)
    );
    assert!(state.reads.iter().any(|(id, offset, _)| *id == 4 && *offset as usize == head_len));
    assert!(!state.reads.iter().any(|(id, _, _)| *id == 6));
    assert_eq!(
        state
            .reads
            .iter()
            .filter(|(id, _, _)| *id == 7)
            .map(|(_, offset, count)| (*offset, *count))
            .collect::<Vec<_>>(),
        [(0, http_wire::REQUEST_PREFIX)]
    );
    assert_eq!(state.replies.iter().map(|reply| reply.status).collect::<Vec<_>>(), [401, 413, 200, 200, 400, 400, 401, 204, 401, 200, 403]);
    let denied_headers = http_wire::decode_response_headers(&state.replies[6].headers).unwrap();
    assert!(!http_wire::is_screenshot_response("GET", "/admin/screenshot", 0, 401, 0, denied_headers));
    let allowed_headers = http_wire::decode_response_headers(&state.replies[7].headers).unwrap();
    assert!(http_wire::is_screenshot_response("GET", "/admin/screenshot", 0, 204, 0, allowed_headers));
    let remote_body = b"0123456789abcdef0123456789abcdef,1\nd10,20";
    assert!(!state.accepted.contains(&10) && !state.accepted.contains(&12));
    let remote_headers = http_wire::decode_response_headers(&state.replies[9].headers).unwrap();
    assert!(http_wire::is_remote_response("PUT", "/admin/remote/step", remote_body.len(), 200, remote_body.len(), remote_headers));
    assert_eq!(state.replies[9].body, remote_body);
    assert!(!state.replies[3].body.windows(4).any(|bytes| bytes == b"0123"));
    assert!(!state.replies[3].body.windows(b"private-token".len()).any(|bytes| bytes == b"private-token"));
    assert_eq!(state.settings.0.lock().unwrap().as_deref(), Some(&br#"["https://ha.test","private-token"]"#[..]));
    drop(guard);
    {
        let mut state = STATE.lock().unwrap();
        let state = state.as_mut().unwrap();
        state.frames.clear();
        state.next = 0;
        state.stop_error = true;
        state.stopped = false;
        state.logs.clear();
    }
    assert_eq!(run(&app, ""), Err(Error::TIMEOUT));
    {
        let state = STATE.lock().unwrap();
        let state = state.as_ref().unwrap();
        assert!(state.stopped);
        assert!(state.logs.iter().any(|message| message == b"HATi Admin: listener shutdown failed"));
    }
    {
        let mut state = STATE.lock().unwrap();
        let state = state.as_mut().unwrap();
        let mut status = vec![0; 128];
        let length = http_wire::encode_request("GET", "/admin/status", &[], &[], &mut status).unwrap();
        status.truncate(length);
        state.frames = vec![status];
        state.next = 0;
        state.pending = None;
        state.replies.clear();
        state.operations.clear();
        state.stop_error = false;
        state.defer_reply_once = true;
        state.ipc_sleep = false;
    }
    assert_eq!(run(&app, ""), Err(Error::IO));
    let state = STATE.lock().unwrap();
    let state = state.as_ref().unwrap();
    assert_eq!(state.replies.iter().map(|reply| reply.status).collect::<Vec<_>>(), [200]);
    assert_eq!(state.operations, [admin_security::PIN_REQUIRED, admin_security::FINGERPRINT]);
}
