use kern::{KernAlloc, ProgrammEintrag, datei, native};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};
use std::time::{Duration, Instant};

#[global_allocator]
static ALLOCATOR: KernAlloc = KernAlloc;

static FAILURES: Mutex<Vec<String>> = Mutex::new(Vec::new());
static STORAGE_READY: AtomicBool = AtomicBool::new(false);
static FINISHED_PID: AtomicU32 = AtomicU32::new(0);
static FINISHED_STATUS: AtomicI32 = AtomicI32::new(0);
static SOCKET_DROPS: AtomicU32 = AtomicU32::new(0);
static SOCKET_HANDLE: AtomicU32 = AtomicU32::new(0);
static SOCKET_DROP_ENTERED: AtomicBool = AtomicBool::new(false);
static SOCKET_DROP_RELEASE: AtomicBool = AtomicBool::new(false);
static HTTP_CALLS: AtomicU32 = AtomicU32::new(0);
static ASYNC_HTTP_HANDLE: AtomicU32 = AtomicU32::new(0);
static FORCED_HTTP_HANDLE: AtomicU32 = AtomicU32::new(0);
static HTTP_BLOCKED: AtomicU32 = AtomicU32::new(0);
static HTTP_UNBLOCKED: AtomicU32 = AtomicU32::new(0);
static HTTP_UNBLOCK: AtomicBool = AtomicBool::new(false);
static HTTPS_HANDLE: AtomicU32 = AtomicU32::new(0);
static HTTPS_STOPS: AtomicU32 = AtomicU32::new(0);
static HTTPS_DONE: AtomicBool = AtomicBool::new(false);
static SETTING: Mutex<Option<Vec<u8>>> = Mutex::new(None);

fn read_setting(name: &str, output: &mut [u8]) -> Result<Option<usize>, i32> {
    if name != "example" { return Err(-33); }
    let value = SETTING.lock().unwrap();
    let Some(value) = value.as_ref() else { return Ok(None) };
    if output.len() < value.len() { return Err(-37); }
    output[..value.len()].copy_from_slice(value);
    Ok(Some(value.len()))
}

fn write_setting(name: &str, value: &[u8]) -> Result<(), i32> {
    if name != "example" { return Err(-33); }
    *SETTING.lock().unwrap() = Some(value.to_vec());
    Ok(())
}

struct TestSocket { slow_drop: bool }
impl Drop for TestSocket {
    fn drop(&mut self) {
        if self.slow_drop {
            SOCKET_DROP_ENTERED.store(true, Ordering::SeqCst);
            while !SOCKET_DROP_RELEASE.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        SOCKET_DROPS.fetch_add(1, Ordering::SeqCst);
    }
}
impl kern::native_websocket::Socket for TestSocket {
    fn send(&mut self, data: &[u8]) -> Result<(), i32> {
        if data == b"ping" { Ok(()) } else { Err(-9) }
    }
    fn receive(&mut self, output: &mut [u8]) -> Result<usize, i32> {
        if output.len() < 4 { return Err(-37); }
        output[..4].copy_from_slice(b"pong");
        Ok(4)
    }
}
fn connect_socket(url: &str, ca: Option<&[u8]>) -> Result<Box<dyn kern::native_websocket::Socket>, i32> {
    if !matches!(url, "wss://example.test/api/websocket" | "wss://example.test/api/slow-drop")
        || ca != Some(b"certificate".as_slice()) { return Err(-9); }
    Ok(Box::new(TestSocket { slow_drop: url.ends_with("/slow-drop") }))
}
fn get_http(url: &str, token: &str, ca: Option<&[u8]>, image: bool, output: &mut [u8]) -> Result<(u16, usize), i32> {
    HTTP_CALLS.fetch_add(1, Ordering::SeqCst);
    if !matches!(url, "https://example.test/api" | "https://example.test/blocked")
        || token != "test-token" || ca != Some(b"certificate".as_slice()) || image {
        return Err(-9);
    }
    if url.ends_with("/blocked") {
        HTTP_BLOCKED.fetch_add(1, Ordering::SeqCst);
        let deadline = Instant::now() + Duration::from_secs(5);
        while !HTTP_UNBLOCK.load(Ordering::SeqCst) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
        HTTP_UNBLOCKED.fetch_add(1, Ordering::SeqCst);
    }
    if output.len() < 5 { return Err(-37); }
    output[..4].copy_from_slice(b"data");
    Ok((200, 4))
}

fn get_http_controlled(
    url: &str, token: &str, ca: Option<&[u8]>, image: bool, output: &mut [u8], _: &dyn Fn() -> bool,
) -> Result<(u16, usize), i32> {
    get_http(url, token, ca, image, output)
}

fn start_https(listener: u32, headers: &[u8]) -> Result<(), i32> {
    let names = esp32os_http_wire::decode_response_headers(headers).map_err(|_| -33)?;
    if names.map(|header| header.name).collect::<Vec<_>>() != ["Authorization", "X-HATi-Admin"] {
        return Err(-33);
    }
    let _ = HTTPS_HANDLE.compare_exchange(0, listener, Ordering::SeqCst, Ordering::SeqCst);
    Ok(())
}

fn stop_https(_: u32) -> Result<(), i32> {
    HTTPS_STOPS.fetch_add(1, Ordering::SeqCst);
    Ok(())
}

fn check(ok: bool, message: &str) {
    if !ok {
        FAILURES.lock().unwrap().push(message.into());
    }
}

fn fixture() -> Vec<u8> {
    let mut bytes = vec![0u8; 160];
    bytes[..7].copy_from_slice(b"\x7fELF\x01\x01\x01");
    let p16 = |b: &mut [u8], at: usize, n: u16| b[at..at + 2].copy_from_slice(&n.to_le_bytes());
    let p32 = |b: &mut [u8], at: usize, n: u32| b[at..at + 4].copy_from_slice(&n.to_le_bytes());
    p16(&mut bytes, 16, 3);
    p16(&mut bytes, 18, 243);
    p32(&mut bytes, 20, 1);
    p32(&mut bytes, 24, 156);
    p32(&mut bytes, 28, 52);
    p16(&mut bytes, 40, 52);
    p16(&mut bytes, 42, 32);
    p16(&mut bytes, 44, 2);
    for (at, value) in [
        (52, 1),
        (68, 160),
        (72, 176),
        (76, 5),
        (80, 16),
        (84, 4),
        (88, 128),
        (100, 24),
        (112, 4),
        (128, 8),
        (132, 4),
        (136, 1),
        (148, 1),
    ] {
        p32(&mut bytes, at, value);
    }
    bytes[140..148].copy_from_slice(b"ESP32OS\0");
    bytes[156..160].copy_from_slice(&[0x13, 0, 0, 0]);
    bytes
}

fn font_fixture() -> Vec<u8> {
    let mut font = b"HATIFNT2".to_vec();
    font.extend(16u16.to_le_bytes());
    font.extend(18u16.to_le_bytes());
    font.extend(1u32.to_le_bytes());
    font.extend(u32::from('?').to_le_bytes());
    font.extend(0u32.to_le_bytes());
    font.extend(6u16.to_le_bytes());
    font.extend([1, 1]);
    font.extend(0i16.to_le_bytes());
    font.extend(0i16.to_le_bytes());
    font.extend(0u32.to_le_bytes());
    font.push(0xf0);
    font
}

fn legacy_font_fixture() -> Vec<u8> {
    let mut font = b"HATIFNT1".to_vec();
    font.extend(8u16.to_le_bytes());
    font.extend(2u16.to_le_bytes());
    font.extend(1u32.to_le_bytes());
    font.extend(0xe8fdu32.to_le_bytes());
    font.extend([0x81, 0x7e]);
    font
}

fn large_font_fixture() -> Vec<u8> {
    let mut font = b"HATIFNT2".to_vec();
    font.extend(128u16.to_le_bytes());
    font.extend(128u16.to_le_bytes());
    font.extend(75u32.to_le_bytes());
    for index in 0..75u32 {
        font.extend((32 + index).to_le_bytes());
        font.extend((index * 8192).to_le_bytes());
        font.extend(128u16.to_le_bytes());
        font.extend([128, 128]);
        font.extend([0; 8]);
    }
    font.resize(font.len() + 75 * 8192, 0xff);
    font
}

fn builtin() {}

fn exercise() {
    let mut capability = core::ptr::null();
    unsafe {
        check((native::API.get_interface)(native::CAP_HTTPS_LISTENER, 1, &mut capability) == 0
            && !capability.is_null(), "HTTPS listener discovery succeeds with transport");
        if !capability.is_null() {
            use esp32os_http_wire::{Header, decode_request, encode_response_headers};
            let app = esp32os_app::App::from_raw(core::ptr::from_ref(&native::API).cast()).unwrap();
            let names = [
                Header { name: "Authorization", value: "" },
                Header { name: "X-HATi-Admin", value: "" },
            ];
            let mut metadata = [0; 128];
            let names_len = encode_response_headers(&names, &mut metadata).unwrap();
            let listener = app.https_listener(&metadata[..names_len]);
            check(listener.is_ok(), "HTTPS starts");
            if let Ok(listener) = listener {
                let deadline = Instant::now() + Duration::from_secs(3);
                let result = loop {
                    let result = listener.claim();
                    if !matches!(result, Err(esp32os_app::Error::EMPTY)) || Instant::now() >= deadline { break result; }
                    std::thread::sleep(Duration::from_millis(1));
                };
                check(result.is_ok(), "HTTPS claims request");
                if let Ok(info) = result {
                    let mut frame = [0; 256];
                    let size = listener.read(info.id, 0, &mut frame);
                    check(size.is_ok_and(|size| decode_request(&frame[..size]).is_ok_and(|request|
                        request.method == "GET" && request.uri == "/admin/status")), "HTTPS reads framed request");
                    check(listener.begin_response(info.id, 200, b"bad", 2) == Err(esp32os_app::Error::INVALID),
                        "HTTPS rejects malformed response headers");
                    let response_headers = [Header { name: "Content-Type", value: "text/plain" }];
                    let metadata_len = encode_response_headers(&response_headers, &mut metadata).unwrap();
                    check(listener.begin_response(info.id, 200, &metadata[..metadata_len], 2).is_ok(),
                        "HTTPS starts response");
                    check(listener.write_response(info.id, 0, b"ok").is_ok()
                        && listener.finish_response(info.id).is_ok(), "HTTPS completes response");
                }
                while !HTTPS_DONE.load(Ordering::SeqCst) && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(1));
                }
                check(HTTPS_DONE.load(Ordering::SeqCst), "HTTPS callback completes");
                check(listener.close().is_ok(), "HTTPS stops");
                let names_len = encode_response_headers(&names, &mut metadata).unwrap();
                let https = &*capability.cast::<native::HttpsListenerInterface>();
                check((https.start)(metadata.as_ptr(), names_len as u32) > 0, "HTTPS listener left for process cleanup");
            }
        }
        check((native::API.get_interface)(native::CAP_AUTHENTICATED_GET, 1, &mut capability) == 0
            && !capability.is_null(), "authenticated GET discovery succeeds");
        if !capability.is_null() {
            let http = &*capability.cast::<native::AuthenticatedGetInterface>();
            let url = b"https://example.test/api";
            let token = b"test-token";
            let ca = b"certificate";
            let mut output = [0; 8];
            let mut status = 0;
            check((http.get)(url.as_ptr(), url.len() as u32, token.as_ptr(), token.len() as u32,
                ca.as_ptr(), ca.len() as u32, 0, output.as_mut_ptr(), output.len() as u32, &mut status) == 4
                && status == 200 && &output[..4] == b"data", "authenticated GET returns body and status");
            let url = b"https://user@example.test/api";
            status = 99;
            check((http.get)(url.as_ptr(), url.len() as u32, token.as_ptr(), token.len() as u32,
                ca.as_ptr(), ca.len() as u32, 0, output.as_mut_ptr(), output.len() as u32, &mut status)
                == native::INVALID_APP && status == 0, "HTTP rejects URL userinfo without calling connector");
            let url = b"http://example.test/api";
            check((http.get)(url.as_ptr(), url.len() as u32, token.as_ptr(), token.len() as u32,
                ca.as_ptr(), ca.len() as u32, 0, output.as_mut_ptr(), output.len() as u32, &mut status)
                == native::INVALID_APP, "HTTP rejects CA with plaintext");
            check((http.get)(url.as_ptr(), url.len() as u32, token.as_ptr(), token.len() as u32,
                core::ptr::null(), 0, 0, output.as_mut_ptr(), output.len() as u32, core::ptr::null_mut())
                == native::INVALID_APP, "HTTP rejects null status");
        }
        let app = esp32os_app::App::from_raw(core::ptr::from_ref(&native::API).cast()).unwrap();
        let request = app.async_authenticated_get(
            "https://example.test/api", "test-token", b"certificate", false, 16, 3_000,
        );
        check(request.is_ok(), "asynchronous HTTP starts through Rust SDK");
        if let Ok(request) = request {
            let deadline = Instant::now() + Duration::from_secs(3);
            let observation = loop {
                match request.poll() {
                    Ok(info) if info.status == esp32os_app::AsyncHttpStatus::Pending && Instant::now() < deadline =>
                        std::thread::sleep(Duration::from_millis(1)),
                    result => break result,
                }
            };
            check(observation == Ok(esp32os_app::AsyncHttpObservation {
                status: esp32os_app::AsyncHttpStatus::Ready { http_status: 200, length: 4 },
                worker_running: false,
            }), "asynchronous HTTP reports status and length");
            let mut output = [0; 8];
            check(request.read(0, &mut output) == Ok(4) && &output[..4] == b"data",
                "asynchronous HTTP reads through Rust SDK");
            check(request.release().is_ok(), "asynchronous HTTP releases through Rust SDK");
        }
        let first = app.async_authenticated_get(
            "https://example.test/blocked", "test-token", b"certificate", false, 16, 3_000,
        );
        let second = app.async_authenticated_get(
            "https://example.test/blocked", "test-token", b"certificate", false, 16, 3_000,
        );
        check(first.is_ok() && second.is_ok(), "two asynchronous HTTP workers start");
        if let (Ok(first), Ok(second)) = (first, second) {
            let deadline = Instant::now() + Duration::from_secs(3);
            while HTTP_BLOCKED.load(Ordering::SeqCst) < 2 && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(1));
            }
            check(HTTP_BLOCKED.load(Ordering::SeqCst) == 2, "asynchronous HTTP workers entered backend");
            check(first.cancel().is_ok(), "asynchronous HTTP cancellation requested");
            check(first.poll() == Ok(esp32os_app::AsyncHttpObservation {
                status: esp32os_app::AsyncHttpStatus::Cancelled, worker_running: true,
            }), "cancellation reports worker still running");
            check(first.release().is_ok(), "cancelled asynchronous handle releases");
            check(matches!(app.async_authenticated_get(
                "https://example.test/api", "test-token", b"certificate", false, 16, 3_000,
            ), Err(esp32os_app::Error::BUSY)), "cancelled worker retains its capacity");
            HTTP_UNBLOCK.store(true, Ordering::SeqCst);
            let deadline = Instant::now() + Duration::from_secs(3);
            while second.poll().is_ok_and(|info| info.worker_running) && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(1));
            }
            check(second.release().is_ok(), "second asynchronous worker releases");
            while HTTP_UNBLOCKED.load(Ordering::SeqCst) < 2 && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(1));
            }
            check(HTTP_UNBLOCKED.load(Ordering::SeqCst) == 2, "cancelled backend workers actually stop");
        } else {
            HTTP_UNBLOCK.store(true, Ordering::SeqCst);
        }
        check((native::API.get_interface)(native::CAP_AUTHENTICATED_GET, 2, &mut capability) == 0,
            "asynchronous HTTP capability discovery succeeds when enabled");
        if !capability.is_null() {
            let http = &*capability.cast::<native::AsyncAuthenticatedGetInterface>();
            HTTP_UNBLOCK.store(false, Ordering::SeqCst);
            let url = b"https://example.test/blocked";
            let token = b"test-token";
            let ca = b"certificate";
            let deadline = Instant::now() + Duration::from_secs(3);
            let handle = loop {
                let handle = (http.start)(url.as_ptr(), url.len() as u32, token.as_ptr(), token.len() as u32,
                    ca.as_ptr(), ca.len() as u32, 0, 16, 3_000);
                if handle != -35 || Instant::now() >= deadline { break handle; }
                std::thread::sleep(Duration::from_millis(1));
            };
            check(handle > 0, "asynchronous HTTP leaves handle for process cleanup");
            if handle > 0 {
                ASYNC_HTTP_HANDLE.store(handle as u32, Ordering::SeqCst);
                let deadline = Instant::now() + Duration::from_secs(3);
                let mut info = native::AsyncHttpInfo::default();
                while HTTP_BLOCKED.load(Ordering::SeqCst) < 3 && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(1));
                }
                check(HTTP_BLOCKED.load(Ordering::SeqCst) == 3 && (http.poll)(handle as u32, &mut info) == 0
                    && info.phase == 0 && info.worker_running == 1, "abandoned HTTP worker remains active");
            }
        }
        check((native::API.get_interface)(native::CAP_TEXT_WEBSOCKET, 1, &mut capability) == 0
            && !capability.is_null(), "WebSocket discovery succeeds");
        if !capability.is_null() {
            let ws = &*capability.cast::<native::TextWebSocketInterface>();
            let url = b"wss://example.test/api/websocket";
            let ca = b"certificate";
            let handle = (ws.connect)(url.as_ptr(), url.len() as u32, ca.as_ptr(), ca.len() as u32);
            check(handle > 0, "WebSocket connects");
            if handle > 0 {
                let mut output = [0; 8];
                check((ws.send)(handle as u32, b"ping".as_ptr(), 4) == 0, "WebSocket sends text");
                check((ws.receive)(handle as u32, output.as_mut_ptr(), output.len() as u32) == 4
                    && &output[..4] == b"pong", "WebSocket receives bounded text");
                check((ws.send)(handle as u32, [0xff].as_ptr(), 1) == native::INVALID_APP,
                    "WebSocket rejects invalid UTF-8");
                check((ws.close)(handle as u32) == 0 && (ws.close)(handle as u32) == -36,
                    "WebSocket closes and rejects a stale handle");
            }
            let retained = (ws.connect)(url.as_ptr(), url.len() as u32, ca.as_ptr(), ca.len() as u32);
            check(retained > 0, "WebSocket remains for process cleanup");
            check((ws.connect)(b"ws://example.test".as_ptr(), 17, ca.as_ptr(), ca.len() as u32)
                == native::INVALID_APP, "plaintext WebSocket rejects CA configuration");
        }
        check((native::API.get_interface)(native::CAP_CLOCK, 1, &mut capability) == 0, "clock discovery succeeds");
        check(!capability.is_null(), "clock discovery provides an interface");
        if !capability.is_null() {
            let clock = &*capability.cast::<native::ClockInterface>();
            check(clock.version == 1 && clock.struct_size as usize == core::mem::size_of_val(clock), "clock header");
            let first = (clock.monotonic_ns)();
            check((clock.monotonic_ns)() >= first, "clock is monotonic");
        }
        {
            let mut capability = core::ptr::null();
            check((native::API.get_interface)(native::CAP_NAMED_STORAGE, 1, &mut capability) == 0
                && !capability.is_null(), "named storage discovery succeeds");
            if !capability.is_null() {
                let storage = &*capability.cast::<native::NamedStorageInterface>();
                let namespace = b"fixture";
                let name = b"t_f0.json";
                check((storage.claim)(b"unregistered".as_ptr(), 12) == -36, "unregistered namespace is unavailable");
                let first = (storage.claim)(namespace.as_ptr(), namespace.len() as u32);
                check(first > 0, "registered namespace can be claimed");
                if first > 0 {
                    let first = first as u32;
                    check((storage.claim)(namespace.as_ptr(), namespace.len() as u32) == -35, "claim is exclusive");
                    let mut settings_capability = core::ptr::null();
                    check((native::API.get_interface)(native::CAP_NAMED_SETTINGS, 1, &mut settings_capability) == 0
                        && !settings_capability.is_null(), "named settings discovery succeeds");
                    if !settings_capability.is_null() {
                        let settings = &*settings_capability.cast::<native::NamedSettingsInterface>();
                        let key = b"example";
                        let mut setting = [0; 8];
                        check((settings.read)(first, key.as_ptr(), key.len() as u32, setting.as_mut_ptr(), 8) == -5,
                            "missing setting differs from empty");
                        check((settings.write)(first, key.as_ptr(), key.len() as u32, b"off".as_ptr(), 3) == 0,
                            "setting write succeeds");
                        check((settings.read)(first, key.as_ptr(), key.len() as u32, setting.as_mut_ptr(), 2) == -37,
                            "undersized setting read fails");
                        check((settings.read)(first, key.as_ptr(), key.len() as u32, setting.as_mut_ptr(), 8) == 3
                            && &setting[..3] == b"off", "setting read returns exact value");
                        check((settings.read)(first + 1, key.as_ptr(), key.len() as u32, setting.as_mut_ptr(), 8) == -36,
                            "settings require the owner handle");
                        check((settings.write)(first, b"../x".as_ptr(), 4, b"bad".as_ptr(), 3) == native::INVALID_APP,
                            "settings reject invalid keys");
                        check((settings.write)(first, key.as_ptr(), key.len() as u32, b"x".as_ptr(), 2049) == native::INVALID_APP,
                            "settings enforce size limit before reading");
                    }
                    check((storage.replace)(first, name.as_ptr(), name.len() as u32, b"saved".as_ptr(), 5) == 0,
                        "named storage writes in registered root");
                    let mut out = [0; 8];
                    check((storage.read)(first, name.as_ptr(), name.len() as u32, 1, out.as_mut_ptr(), 8) == 4
                        && &out[..4] == b"aved", "named storage reads with an offset");
                    check((storage.read)(first, b"../x".as_ptr(), 4, 0, out.as_mut_ptr(), 8) == native::INVALID_APP,
                        "named storage rejects traversal");
                    check((storage.replace)(first, b"x.BAK".as_ptr(), 5, b"bad".as_ptr(), 3) == native::INVALID_APP,
                        "named storage rejects reserved sidecars");
                    let cache_name = b"ha.cache/sensors.json";
                    check((storage.replace)(first, cache_name.as_ptr(), cache_name.len() as u32, b"[]".as_ptr(), 2)
                        == native::INVALID_APP, "other namespaces cannot access the HATi cache folder");
                    check((storage.release)(first) == 0, "named storage release succeeds");
                    check((storage.read)(first, name.as_ptr(), name.len() as u32, 0, out.as_mut_ptr(), 8) == -36,
                        "released handles are invalid");
                    let second = (storage.claim)(namespace.as_ptr(), namespace.len() as u32);
                    check(second > 0 && second as u32 != first, "reclaimed handle is new");
                    // Leave this claim for process cleanup to release.
                }
                let hati = (storage.claim)(b"hati".as_ptr(), 4);
                check(hati > 0, "HATi namespace can be claimed");
                if hati > 0 {
                    let name = b"ha.cache/sensors.json";
                    let mut out = [0; 8];
                    check((storage.replace)(hati as u32, name.as_ptr(), name.len() as u32, b"[]".as_ptr(), 2) == 0,
                        "HATi can write a cache page");
                    check((storage.read)(hati as u32, name.as_ptr(), name.len() as u32, 0, out.as_mut_ptr(), 8) == 2
                        && &out[..2] == b"[]", "HATi can read a cache page");
                    let traversal = b"ha.cache/../grid.json";
                    check((storage.replace)(hati as u32, traversal.as_ptr(), traversal.len() as u32, b"x".as_ptr(), 1)
                        == native::INVALID_APP, "cache paths reject traversal");
                    check((storage.release)(hati as u32) == 0, "HATi namespace can be released");
                }
            }
        }
        {
            let mut capability = core::ptr::null();
            check((native::API.get_interface)(native::CAP_HATI_CACHE, 1, &mut capability) == 0
                && !capability.is_null(), "HATi cache capability is available");
            if !capability.is_null() {
                let cache = &*capability.cast::<native::HatiCacheInterface>();
                let handle = (cache.claim)();
                check(handle > 0 && (cache.claim)() == -35, "cache claim is exclusive");
                if handle > 0 {
                    let handle = handle as u32;
                    let name = b"g0-c3.json";
                    let mut out = [0; 32];
                    check((cache.read)(handle, b"manifest.json".as_ptr(), 13, 0, out.as_mut_ptr(), 32) == -5,
                        "missing manifest is reported as not found");
                    check((cache.reset)(handle, name.as_ptr(), name.len() as u32) == 0, "cache file reset");
                    check((cache.append)(handle, name.as_ptr(), name.len() as u32, 0, b"[".as_ptr(), 1) == 0,
                        "cache first append");
                    check((cache.append)(handle, name.as_ptr(), name.len() as u32, 0, b"x".as_ptr(), 1) == -33,
                        "cache rejects repeated or out-of-order append");
                    check((cache.append)(handle, name.as_ptr(), name.len() as u32, 1, b"]".as_ptr(), 1) == 0,
                        "cache next append");
                    check((cache.read)(handle, name.as_ptr(), name.len() as u32, 0, out.as_mut_ptr(), 32) == 2
                        && &out[..2] == b"[]", "cache reads complete category JSON");
                    check((cache.reset)(handle, b"../grid.json".as_ptr(), 12) == -33,
                        "cache rejects paths outside its directory");
                    let index_name = b"g0-c3.idx";
                    check((cache.reset)(handle, index_name.as_ptr(), index_name.len() as u32) == 0,
                        "cache index file reset");
                    check((cache.append)(handle, index_name.as_ptr(), index_name.len() as u32, 0,
                        b"\x01\x00\x00\x00".as_ptr(), 4) == 0, "cache writes category index");
                    check((cache.read)(handle, index_name.as_ptr(), index_name.len() as u32, 0,
                        out.as_mut_ptr(), 32) == 4 && &out[..4] == b"\x01\x00\x00\x00",
                        "cache reads category index");
                    check((cache.reset)(handle, b"g0-c6.idx".as_ptr(), 9) == -33,
                        "cache rejects invalid index category");
                    check(datei::loeschen("/sys/hati/ha.cache/g0-c3.idx") == datei::OK,
                        "remove index fixture");
                    check((cache.manifest)(handle, b"{}".as_ptr(), 2) == 0, "cache manifest published");
                    check((cache.read)(handle, b"manifest.json".as_ptr(), 13, 0, out.as_mut_ptr(), 32) == 2
                        && &out[..2] == b"{}", "cache manifest read");

                    let quota_files = [
                        "/sys/hati/ha.cache/g1-c0.json",
                        "/sys/hati/ha.cache/g1-c1.json",
                        "/sys/hati/ha.cache/g1-c2.json",
                        "/sys/hati/ha.cache/g1-c3.json",
                    ];
                    for (index, path) in quota_files.iter().enumerate() {
                        check(datei::erstellen(path, &[]).0 == datei::OK, "create quota fixture");
                        let size = if index == 3 { 1024 * 1024 - 7 } else { 1024 * 1024 };
                        check(datei::groesse_setzen(path, size) == datei::OK, "size quota fixture");
                    }
                    let sidecar = "/sys/hati/ha.cache/manifest.json.tmp";
                    check(datei::erstellen(sidecar, b"x").0 == datei::OK, "create quota sidecar");
                    let target = b"g0-c4.idx";
                    check((cache.reset)(handle, target.as_ptr(), target.len() as u32) == 0, "reset quota target");
                    check((cache.append)(handle, target.as_ptr(), target.len() as u32, 0, b"x".as_ptr(), 1) == -44,
                        "cache quota counts both generations and temporary sidecars");
                    check((cache.manifest)(handle, b"x".as_ptr(), 1) == -44,
                        "manifest replacement reserves space for the atomic temporary file");

                    let mut named = core::ptr::null();
                    check((native::API.get_interface)(native::CAP_NAMED_STORAGE, 1, &mut named) == 0,
                        "named storage available for quota test");
                    if !named.is_null() {
                        let storage = &*named.cast::<native::NamedStorageInterface>();
                        let named_handle = (storage.claim)(b"hati".as_ptr(), 4);
                        check(named_handle > 0, "claim HATi named storage for quota test");
                        if named_handle > 0 {
                            let name = b"ha.cache/extra.json";
                            check((storage.replace)(named_handle as u32, name.as_ptr(), name.len() as u32,
                                b"x".as_ptr(), 1) == -44, "named storage cannot bypass cache quota");
                            check((storage.release)(named_handle as u32) == 0, "release HATi named storage");
                        }
                    }
                    check(datei::loeschen(sidecar) == datei::OK, "remove quota sidecar");
                    check((cache.append)(handle, target.as_ptr(), target.len() as u32, 0, b"x".as_ptr(), 1) == 0,
                        "cache accepts a write exactly up to the quota");
                    check((cache.append)(handle, target.as_ptr(), target.len() as u32, 1, b"x".as_ptr(), 1) == -44,
                        "cache rejects a write above the quota");
                    check((cache.read)(handle, b"manifest.json".as_ptr(), 13, 0, out.as_mut_ptr(), 32) == 2
                        && &out[..2] == b"{}", "quota failure preserves the previous manifest");
                    for path in quota_files {
                        check(datei::loeschen(path) == datei::OK, "remove quota fixture");
                    }
                    check(datei::loeschen("/sys/hati/ha.cache/g0-c4.idx") == datei::OK, "remove quota target");
                    let large_name = b"g0-c5.json";
                    check((cache.reset)(handle, large_name.as_ptr(), large_name.len() as u32) == 0,
                        "reset large cache file");
                    let chunk = [b'x'; 4096];
                    for part in 0..257 {
                        check((cache.append)(handle, large_name.as_ptr(), large_name.len() as u32,
                            part * 4096, chunk.as_ptr(), chunk.len() as u32) == 0,
                            "cache supports a file larger than one MiB");
                    }
                    check(datei::loeschen("/sys/hati/ha.cache/g0-c5.json") == datei::OK,
                        "remove large cache fixture");
                    check((cache.release)(handle) == 0, "cache release");
                    check((cache.reset)(handle, name.as_ptr(), name.len() as u32) == -36,
                        "released cache handle rejected");
                    check((cache.claim)() > 0, "cache can be reclaimed before process exit");
                }
            }
        }
        check((native::API.get_interface)(native::CAP_CLOCK, 2, &mut capability) == 0
            && !capability.is_null(), "clock v2 discovery succeeds");
        if !capability.is_null() {
            let clock = &*capability.cast::<native::ClockInterfaceV2>();
            check(clock.version == 2 && clock.struct_size as usize == core::mem::size_of_val(clock), "clock v2 header");
            let before = (clock.monotonic_ns)();
            check((clock.sleep_ms)(10) == 0 && (clock.monotonic_ns)() >= before.saturating_add(10_000_000),
                "clock sleep yields without a window");
            check((clock.sleep_ms)(1001) == native::INVALID_APP, "clock sleep rejects excessive wait");
        }
        check((native::API.get_interface)(native::CAP_CLOCK, 3, &mut capability) == native::UNSUPPORTED
            && capability.is_null(), "unknown version is rejected and clears output");
        check((native::API.get_interface)(0, 1, &mut capability) == native::UNSUPPORTED
            && capability.is_null(), "unknown capability is rejected");
        check((native::API.get_interface)(native::CAP_CLOCK, 1, core::ptr::null_mut()) == native::INVALID_APP,
            "null capability output rejected");

        check((native::API.get_interface)(native::CAP_WALL_CLOCK, 1, &mut capability) == 0
            && !capability.is_null(), "wall clock discovery succeeds");
        if !capability.is_null() {
            let wall = &*capability.cast::<native::WallClockInterface>();
            check(wall.version == 1 && wall.struct_size as usize == core::mem::size_of_val(wall), "wall clock header");
            let utc = (wall.unix_seconds)();
            let mut local = 0;
            check((wall.local_seconds)(utc, &mut local) == 0 && local == kern::zeit::lokal(utc),
                "local wall time uses configured timezone");
            local = 123;
            check((wall.local_seconds)(i64::MAX, &mut local) == native::INVALID_APP,
                "out-of-range wall time rejected");
            check(local == 123 && (wall.local_seconds)(i64::MIN, &mut local) == native::INVALID_APP
                && local == 123, "invalid conversion preserves output");
            check((wall.local_seconds)(utc, core::ptr::null_mut()) == native::INVALID_APP,
                "null local wall time output rejected");
        }

        let name = b"fixture.hbf";
        let mut font = core::ptr::null_mut();
        check((native::API.font_load)(name.as_ptr(), name.len() as u32, &mut font) == 0 && !font.is_null(),
            "load font from system font directory");
        if !font.is_null() {
            check((native::API.font_draw)(font, 0, 0, 0xffffff, b"abc".as_ptr(), 3) == 18,
                "font uses fallback glyph and returns its advance");
            let mut metrics = core::ptr::null();
            check((native::API.get_interface)(native::CAP_FONT_METRICS, 1, &mut metrics) == 0 && !metrics.is_null(),
                "font metrics discovery succeeds");
            if !metrics.is_null() {
                let metrics = &*metrics.cast::<native::FontMetricsInterface>();
                check((metrics.measure)(font, b"abc".as_ptr(), 3) == 18, "font measurement uses advances");
                let mut info = native::FontInfo::default();
                check((metrics.info)(font, &mut info) == 0 && (info.size, info.height, info.format) == (16, 18, 2),
                    "font info preserves proportional metrics");
                check((metrics.draw_clipped)(font, 0, 0, 0xffffff, b"abc".as_ptr(), 3, 0, 0, 1, 1) == 18,
                    "clipped font drawing reports full advance");
                check((metrics.draw_clipped)(font, 0, 0, 0xffffff, b"abc".as_ptr(), 3, 0, 0, 0, 1) == native::INVALID_APP,
                    "zero-size clip is rejected");
            }
            (native::API.font_free)(font);
        }
        let legacy = b"legacy.hbf";
        check((native::API.font_load)(legacy.as_ptr(), legacy.len() as u32, &mut font) == 0 && !font.is_null(),
            "legacy material font loads");
        if !font.is_null() {
            let icon = "\u{e8fd}".as_bytes();
            check((native::API.font_draw)(font, 0, 0, 0xffffff, icon.as_ptr(), icon.len() as u32) == 8,
                "legacy material glyph draws");
            check((native::API.font_draw)(font, 0, 0, 0xffffff, b"x".as_ptr(), 1) == -5,
                "missing legacy glyph is explicit");
            (native::API.font_free)(font);
        }
        font = 1usize as *mut _;
        check((native::API.font_load)(b"../x".as_ptr(), 4, &mut font) == native::INVALID_APP && font.is_null(),
            "invalid font path is rejected and clears output");
        check((native::API.font_load)(name.as_ptr(), name.len() as u32, core::ptr::null_mut()) == native::INVALID_APP,
            "null font output rejected");
        let free_before = kern::sys::programm_speicher_frei().unwrap();
        check((native::API.font_load)(b"large.hbf".as_ptr(), 9, &mut font) == 0 && !font.is_null(),
            "shared font larger than the process heap loads from kernel memory");
        check(kern::sys::programm_speicher_frei().unwrap() + 1024 >= free_before,
            "cached font data does not consume the process heap");
        if !font.is_null() {
            check((native::API.font_draw)(font, 0, 0, 0xffffff, b"?".as_ptr(), 1) == 128,
                "kernel-owned large font remains usable through the original ABI");
            let released = font;
            (native::API.font_free)(font);
            check((native::API.font_draw)(released, 0, 0, 0xffffff, b"?".as_ptr(), 1) == native::INVALID_APP,
                "released opaque font handle is rejected");
        }
    }
    let title = b"Native fullscreen";
    // SAFETY: the title buffer is valid throughout each callback.
    unsafe {
        check(
            (native::API.window)(1, 0, 0, 0, title.as_ptr(), title.len() as u32) == native::INVALID_APP,
            "fullscreen rejects a nonzero origin",
        );
        check(
            (native::API.window)(0, 0, 0, 1, title.as_ptr(), title.len() as u32) == native::INVALID_APP,
            "one zero dimension is not a fullscreen request",
        );
        check(
            (native::API.window)(0, 0, 0, 0, title.as_ptr(), title.len() as u32) == (1280 << 16 | 800),
            "fullscreen returns the actual display size",
        );
    }
    let mut info = [0; 1024];
    kern::sys::faden_info(-1, &mut info);
    for (offset, expected) in [(34, 0u32), (38, 0), (42, 1279), (46, 799), (54, 0), (58, 0)] {
        check(
            u32::from_le_bytes(info[offset..offset + 4].try_into().unwrap()) == expected,
            "fullscreen has screen-sized bounds and no frame/client offset",
        );
    }
    unsafe {
        let app = esp32os_app::App::from_raw(core::ptr::from_ref(&native::API).cast()).unwrap();
        let buttons = || {
            let tid = kern::eigene_tid().unwrap();
            kern::fenster::mit_welt(|world| {
                let slot = world.slot_von(tid).unwrap();
                world.slots[slot].as_ref().unwrap().fenster.as_ref().unwrap().knoepfe.iter()
                    .filter(|button| !button.system).map(|button| button.id).collect::<Vec<_>>()
            })
        };
        app.redraw(true).unwrap();
        app.button(10, 10, 30, 30, 100, 0).unwrap();
        app.button(50, 10, 30, 30, 101, 0).unwrap();
        app.redraw(false).unwrap();
        check(buttons() == [100, 101], "full redraw registers both touch targets");
        app.redraw_partial().unwrap();
        app.rectangle(10, 10, 30, 30, 0x112233).unwrap();
        app.redraw(false).unwrap();
        check(buttons() == [100, 101], "partial redraw preserves untouched touch targets");
        app.redraw(true).unwrap();
        app.button(10, 10, 30, 30, 102, 0).unwrap();
        app.redraw(false).unwrap();
        check(buttons() == [102], "full redraw still replaces the touch-target list");
    }
    unsafe {
        let mut table = core::ptr::null();
        check((native::API.get_interface)(native::CAP_RGB565, 1, &mut table) == 0 && !table.is_null(),
            "RGB565 discovery succeeds");
        if !table.is_null() {
            let image = &*table.cast::<native::Rgb565Interface>();
            let pixels = [0x00, 0xf8, 0xe0, 0x07, 0x1f, 0x00, 0xff, 0xff];
            check((image.draw)(30, 40, 2, 2, pixels.as_ptr(), 8) == 0, "RGB565 draw succeeds");
            check((image.draw)(-1, 43, 2, 2, pixels.as_ptr(), 8) == 0, "RGB565 clips signed positions");
            check((image.draw)(30, 40, 2, 2, pixels.as_ptr(), 7) == native::INVALID_APP,
                "RGB565 rejects incomplete pixels");
            check((image.draw)(30, 40, 32767, 32767, pixels.as_ptr(), 8) == native::INVALID_APP,
                "RGB565 rejects oversized image before reading pixels");
            check((image.draw)(30, 40, 2, 2, core::ptr::null(), 8) == native::INVALID_APP,
                "RGB565 rejects null pixels");
            let tid = kern::eigene_tid().unwrap();
            kern::fenster::mit_welt(|world| {
                let slot = world.slot_von(tid).unwrap();
                let buffer = world.slots[slot].as_ref().unwrap().fenster.as_ref().unwrap().bild();
                check(buffer.px[40 * buffer.w + 30] == 0xf800, "RGB565 red pixel");
                check(buffer.px[40 * buffer.w + 31] == 0x07e0, "RGB565 green pixel");
                check(buffer.px[41 * buffer.w + 30] == 0x001f, "RGB565 blue pixel");
                check(buffer.px[41 * buffer.w + 31] == 0xffff, "RGB565 white pixel");
                check(buffer.px[43 * buffer.w] == 0x07e0 && buffer.px[44 * buffer.w] == 0xffff,
                    "RGB565 clipping keeps the visible source column");
            });
        }
    }
    unsafe {
        let mut font = core::ptr::null_mut();
        let mut capability = core::ptr::null();
        check((native::API.font_load)(b"legacy.hbf".as_ptr(), 10, &mut font) == 0, "load legacy font for clipping");
        check((native::API.get_interface)(native::CAP_FONT_METRICS, 1, &mut capability) == 0,
            "discover font clipping");
        if !font.is_null() && !capability.is_null() {
            let metrics = &*capability.cast::<native::FontMetricsInterface>();
            (native::API.rectangle)(10, 10, 8, 2, 0);
            let icon = "\u{e8fd}".as_bytes();
            check((metrics.draw_clipped)(font, 10, 10, 0xffffff, icon.as_ptr(), icon.len() as u32, 10, 10, 1, 1) == 8,
                "clipped icon returns advance");
            let tid = kern::eigene_tid().unwrap();
            kern::fenster::mit_welt(|world| {
                let slot = world.slot_von(tid).unwrap();
                let buffer = world.slots[slot].as_ref().unwrap().fenster.as_ref().unwrap().bild();
                check(buffer.px[10 * buffer.w + 10] == kern::grafik::zu565(0xffffff), "visible icon pixel drawn");
                check(buffer.px[10 * buffer.w + 17] == 0, "icon pixel outside clip is untouched");
            });
        }
        if !font.is_null() { (native::API.font_free)(font); }
    }
    check(kern::sys::fensterebene(1, u32::MAX, 0) == 1, "fullscreen is above the taskbar layer");
    // SAFETY: the string buffers are valid for these synchronous calls.
    unsafe {
        let mut pointer = core::ptr::null();
        check((native::API.get_interface)(native::CAP_PROCESS, 1, &mut pointer) == 0 && !pointer.is_null(),
            "process discovery succeeds");
        if !pointer.is_null() {
            let process = &*pointer.cast::<native::ProcessInterface>();
            check((process.status)(kern::prozess::eigene_pid().unwrap()) == 0, "running process is reported");
            check((process.status)(0) == native::INVALID_APP && (process.status)(u32::MAX) == -36,
                "invalid and unknown processes are distinct");
            check((process.window_layer)(0) == 0 && kern::sys::fensterebene(1, u32::MAX, 0) == 0,
                "current window can be suspended below taskbar");
            check((process.window_layer)(1) == 0 && kern::sys::fensterebene(1, u32::MAX, 0) == 1,
                "current window can be restored");
            check((process.window_layer)(2) == native::INVALID_APP, "invalid window layer is rejected");
            let path = b"/sys/apps/missing.eapp";
            check((process.launch)(path.as_ptr(), path.len() as u32, core::ptr::null(), 0) == -5,
                "missing eapp launch reports not found");
            check((process.launch)(b"relative.eapp".as_ptr(), 13, core::ptr::null(), 0) == native::INVALID_APP,
                "relative launch path is rejected");
        }
    }
    kern::sys::fenster_entfernen();
    // SAFETY: the same title buffer remains valid.
    unsafe {
        check(
            (native::API.window)(24, 12, 380, 260, title.as_ptr(), title.len() as u32) == 0,
            "existing framed-window calls remain compatible",
        );
    }
    kern::sys::faden_info(-1, &mut info);
    check(u32::from_le_bytes(info[54..58].try_into().unwrap()) > 0, "normal windows retain their client border");
    check(datei::starten("/sys/BUILTIN", "") > 0, "built-in launch remains available");
    for root in ["/sys/apps", "/sd0/1/ESP32-OS/apps"] {
        check(datei::starten(&format!("{root}/missing.eapp"), "") == -5, "missing app is not found");
        check(datei::starten(&format!("{root}/invalid.eapp"), "") == native::INVALID_APP, "invalid ELF rejected");
        check(
            datei::starten(&format!("{root}/builtin.eapp"), "") == native::INVALID_APP,
            "app extension never selects built-in by basename",
        );
        check(
            datei::starten(&format!("{root}/valid.eapp"), "") == native::UNSUPPORTED,
            "both storage roots load and validate real files, but host never executes RISC-V",
        );
        check(
            datei::starten(&format!("{root}/valid.eapp"), &"a".repeat(256)) == native::INVALID_APP,
            "arguments rejected instead of truncated",
        );

        let data = format!("{root}/valid.eapp.data");
        datei::ordner_setzen(&data);
        let name = b"state.bin";
        let content = b"persistent app state";
        let mut output = [0u8; 32];
        // SAFETY: all buffers and lengths are valid for these synchronous calls.
        unsafe {
            let mut capability = core::ptr::null();
            check((native::API.get_interface)(native::CAP_ATOMIC_STORAGE, 1, &mut capability) == 0
                && !capability.is_null(), "atomic storage discovery succeeds");
            if !capability.is_null() {
                let storage = &*capability.cast::<native::AtomicStorageInterface>();
                let atomic = b"atomic.bin";
                let backup = b"atomic.bin.bak";
                let temporary = b"atomic.bin.tmp";
                check((storage.replace)(atomic.as_ptr(), atomic.len() as u32, content.as_ptr(), content.len() as u32) == 0,
                    "atomic replacement creates data");
                check((storage.read)(atomic.as_ptr(), atomic.len() as u32, 11, output.as_mut_ptr(), 32) == 9
                    && &output[..9] == b"app state", "atomic read supports offsets");
                check(datei::umbenennen("atomic.bin", "atomic.bin.bak") == datei::OK,
                    "simulate interrupted replacement");
                check((native::API.file_write)(temporary.as_ptr(), temporary.len() as u32, b"unfinished".as_ptr(), 10) == 10,
                    "create interrupted temporary file");
                check((storage.read)(atomic.as_ptr(), atomic.len() as u32, 0, output.as_mut_ptr(), 32) == content.len() as i32
                    && &output[..content.len()] == content, "atomic read recovers previous data");
                let mut details = [0; 40];
                check(datei::info("atomic.bin.bak", &mut details) == datei::NICHT_GEFUNDEN
                    && datei::info("atomic.bin.tmp", &mut details) == datei::NICHT_GEFUNDEN,
                    "recovery removes sidecars");
                check((storage.replace)(backup.as_ptr(), backup.len() as u32, content.as_ptr(), 1) == native::INVALID_APP,
                    "reserved sidecar names rejected");
                check((storage.replace)(atomic.as_ptr(), atomic.len() as u32, content.as_ptr(), 65537) == native::INVALID_APP,
                    "oversized atomic replacement rejected");
                let max_data = vec![0x5a; 65536];
                check((storage.replace)(atomic.as_ptr(), atomic.len() as u32, max_data.as_ptr(), max_data.len() as u32) == 0,
                    "atomic replacement accepts the full 64 KiB limit");
                let mut max_output = vec![0; 65536];
                check((storage.read)(atomic.as_ptr(), atomic.len() as u32, 0, max_output.as_mut_ptr(), max_output.len() as u32)
                    == 65536 && max_output == max_data, "atomic read returns the full 64 KiB");
                check(datei::ordner_erstellen("atomic.bin.tmp") == datei::OK, "create invalid temporary path");
                check((storage.replace)(atomic.as_ptr(), atomic.len() as u32, content.as_ptr(), content.len() as u32) < 0,
                    "atomic replacement rejects invalid sidecar");
                check((native::API.file_read)(atomic.as_ptr(), atomic.len() as u32, 0, max_output.as_mut_ptr(), 65536)
                    == 65536 && max_output == max_data, "failed atomic replacement preserves old data");
                check(datei::loeschen("atomic.bin.tmp") == datei::OK, "remove invalid temporary path");
                let bad = b"../escape.bin";
                check((storage.read)(bad.as_ptr(), bad.len() as u32, 0, output.as_mut_ptr(), 32) == native::INVALID_APP,
                    "atomic storage rejects path traversal");
            }
            check(
                (native::API.file_read)(name.as_ptr(), name.len() as u32, 0, output.as_mut_ptr(), 32) == -5,
                "absent state reports missing, not success",
            );
            check(
                (native::API.file_write)(name.as_ptr(), name.len() as u32, content.as_ptr(), content.len() as u32)
                    == content.len() as i32,
                "write creates app data directory",
            );
            check(
                (native::API.file_read)(name.as_ptr(), name.len() as u32, 11, output.as_mut_ptr(), 32) == 9
                    && &output[..9] == b"app state",
                "offset reads and EOF return actual byte count",
            );
            let bad = b"../escape.bin";
            check(
                (native::API.file_write)(bad.as_ptr(), bad.len() as u32, content.as_ptr(), 1) == native::INVALID_APP,
                "file interface rejects path traversal",
            );
            check(
                (native::API.file_write)(name.as_ptr(), name.len() as u32, content.as_ptr(), 65537)
                    == native::INVALID_APP,
                "oversized writes rejected before reading caller buffer",
            );
            check(
                (native::API.file_read)(name.as_ptr(), name.len() as u32, 0, core::ptr::null_mut(), 1)
                    == native::INVALID_APP,
                "null nonempty output rejected",
            );
        }
    }
}

fn reclaim_storage() {
    // SAFETY: all names and buffers remain valid for the duration of each call.
    unsafe {
        let mut capability = core::ptr::null();
        if (native::API.get_interface)(native::CAP_NAMED_STORAGE, 1, &mut capability) != 0 || capability.is_null() {
            check(false, "named storage interface is available on restart");
            return;
        }
        let storage = &*capability.cast::<native::NamedStorageInterface>();
        let mut process = core::ptr::null();
        check((native::API.get_interface)(native::CAP_PROCESS, 1, &mut process) == 0 && !process.is_null(),
            "process interface is available on restart");
        if !process.is_null() {
            let process = &*process.cast::<native::ProcessInterface>();
            check((process.status)(FINISHED_PID.load(Ordering::SeqCst)) == FINISHED_STATUS.load(Ordering::SeqCst),
                "completed process status is preserved");
        }
        let handle = (storage.claim)(b"fixture".as_ptr(), 7);
        check(handle > 0, "process exit released the namespace");
        if handle > 0 {
            let mut out = [0; 8];
            check((storage.read)(handle as u32, b"t_f0.json".as_ptr(), 9, 0, out.as_mut_ptr(), 8) == 5
                && &out[..5] == b"saved", "new owner reads prior data");
            check((storage.release)(handle as u32) == 0, "new owner releases namespace");
        }
        let mut cache_capability = core::ptr::null();
        check((native::API.get_interface)(native::CAP_HATI_CACHE, 1, &mut cache_capability) == 0
            && !cache_capability.is_null(), "cache interface available after process exit");
        if !cache_capability.is_null() {
            let cache = &*cache_capability.cast::<native::HatiCacheInterface>();
            let handle = (cache.claim)();
            check(handle > 0, "process exit released the cache");
            if handle > 0 {
                let mut out = [0; 8];
                check((cache.read)(handle as u32, b"g0-c3.json".as_ptr(), 10, 0, out.as_mut_ptr(), 8) == 2
                    && &out[..2] == b"[]", "new cache owner reads persisted data");
                check((cache.release)(handle as u32) == 0, "new cache owner releases cache");
            }
        }
    }
}

fn hold_storage() {
    let mut capability = core::ptr::null();
    // SAFETY: the name and output pointer are valid for these calls.
    unsafe {
        assert_eq!((native::API.get_interface)(native::CAP_NAMED_STORAGE, 1, &mut capability), 0);
        let storage = &*capability.cast::<native::NamedStorageInterface>();
        assert!((storage.claim)(b"fixture".as_ptr(), 7) > 0);
        assert_eq!((native::API.get_interface)(native::CAP_TEXT_WEBSOCKET, 1, &mut capability), 0);
        let ws = &*capability.cast::<native::TextWebSocketInterface>();
        let url = b"wss://example.test/api/websocket";
        let socket = (ws.connect)(url.as_ptr(), url.len() as u32, b"certificate".as_ptr(), 11);
        assert!(socket > 0);
        SOCKET_HANDLE.store(socket as u32, Ordering::SeqCst);
        assert_eq!((native::API.get_interface)(native::CAP_AUTHENTICATED_GET, 2, &mut capability), 0);
        let http = &*capability.cast::<native::AsyncAuthenticatedGetInterface>();
        let url = b"https://example.test/blocked";
        let handle = (http.start)(url.as_ptr(), url.len() as u32, b"test-token".as_ptr(), 10,
            b"certificate".as_ptr(), 11, 0, 16, 3_000);
        assert!(handle > 0);
        FORCED_HTTP_HANDLE.store(handle as u32, Ordering::SeqCst);
        let deadline = Instant::now() + Duration::from_secs(3);
        while HTTP_BLOCKED.load(Ordering::SeqCst) < 4 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(HTTP_BLOCKED.load(Ordering::SeqCst), 4);
    }
    STORAGE_READY.store(true, Ordering::SeqCst);
    loop {
        kern::pruefe_ende();
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn crash_process() {
    let mut capability = core::ptr::null();
    unsafe {
        assert_eq!((native::API.get_interface)(native::CAP_TEXT_WEBSOCKET, 1, &mut capability), 0);
        let ws = &*capability.cast::<native::TextWebSocketInterface>();
        let url = b"wss://example.test/api/slow-drop";
        assert!((ws.connect)(url.as_ptr(), url.len() as u32, b"certificate".as_ptr(), 11) > 0);
    }
    panic!("intentional process-status test crash");
}

fn observe_foreign_socket() {
    let mut capability = core::ptr::null();
    unsafe {
        assert_eq!((native::API.get_interface)(native::CAP_TEXT_WEBSOCKET, 1, &mut capability), 0);
        let ws = &*capability.cast::<native::TextWebSocketInterface>();
        let handle = SOCKET_HANDLE.load(Ordering::SeqCst);
        check((ws.send)(handle, b"ping".as_ptr(), 4) == -36 && (ws.close)(handle) == -36,
            "another process cannot access or close a WebSocket");
        assert_eq!((native::API.get_interface)(native::CAP_AUTHENTICATED_GET, 2, &mut capability), 0);
        let http = &*capability.cast::<native::AsyncAuthenticatedGetInterface>();
        let handle = FORCED_HTTP_HANDLE.load(Ordering::SeqCst);
        let mut info = native::AsyncHttpInfo::default();
        check((http.poll)(handle, &mut info) == -36 && (http.cancel)(handle) == -36
            && (http.release)(handle) == -36, "another process cannot access an async HTTP request");
    }
}

fn exhaust_process() {
    kern::beende_selbst(kern::Ende::SpeicherVoll);
}

static PROGRAMS: &[ProgrammEintrag] = &[
    ProgrammEintrag { name: "test", heap_kb: 512, bild_kb: 0, stapel_kb: 64, start: exercise },
    ProgrammEintrag { name: "builtin", heap_kb: 64, bild_kb: 0, stapel_kb: 64, start: builtin },
    ProgrammEintrag { name: "storage-reclaim", heap_kb: 64, bild_kb: 0, stapel_kb: 64, start: reclaim_storage },
    ProgrammEintrag { name: "storage-holder", heap_kb: 64, bild_kb: 0, stapel_kb: 64, start: hold_storage },
    ProgrammEintrag { name: "status-crash", heap_kb: 64, bild_kb: 0, stapel_kb: 64, start: crash_process },
    ProgrammEintrag { name: "status-oom", heap_kb: 64, bild_kb: 0, stapel_kb: 64, start: exhaust_process },
    ProgrammEintrag { name: "socket-observer", heap_kb: 64, bild_kb: 0, stapel_kb: 64, start: observe_foreign_socket },
];

#[test]
fn stored_apps_and_persistent_files_on_both_media() {
    let root = std::env::temp_dir().join(format!("esp32os-native-{}", std::process::id()));
    assert!(!root.exists(), "test directory must be fresh");
    for sub in ["internal/apps", "sd/ESP32-OS/apps"] {
        let path = root.join(sub);
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(path.join("valid.eapp"), fixture()).unwrap();
        for name in ["invalid.eapp", "builtin.eapp"] {
            std::fs::write(path.join(name), b"not an executable").unwrap();
        }
        std::fs::create_dir_all(root.join("internal/fonts")).unwrap();
        std::fs::write(root.join("internal/fonts/fixture.hbf"), font_fixture()).unwrap();
        std::fs::write(root.join("internal/fonts/legacy.hbf"), legacy_font_fixture()).unwrap();
        std::fs::write(root.join("internal/fonts/large.hbf"), large_font_fixture()).unwrap();
    }
    kern::init(&kern::PC, PROGRAMS);
    assert!(kern::native_websocket::set_connector(connect_socket));
    assert!(kern::native_http::set_getter(get_http));
    let mut capability = core::ptr::null();
    assert_eq!(unsafe { (native::API.get_interface)(native::CAP_AUTHENTICATED_GET, 2, &mut capability) }, native::UNSUPPORTED);
    assert!(kern::native_async_http::enable_experimental());
    assert_eq!(unsafe { (native::API.get_interface)(native::CAP_AUTHENTICATED_GET, 2, &mut capability) }, native::UNSUPPORTED);
    assert!(kern::native_http::set_controlled_getter(get_http_controlled));
    assert_eq!(unsafe { (native::API.get_interface)(native::CAP_HTTPS_LISTENER, 1, &mut capability) }, native::UNSUPPORTED);
    assert!(kern::native_https::set_transport(kern::native_https::Transport { start: start_https, stop: stop_https }));
    let https_client = std::thread::spawn(|| {
        let deadline = Instant::now() + Duration::from_secs(5);
        while HTTPS_HANDLE.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
        let handle = HTTPS_HANDLE.load(Ordering::SeqCst);
        let mut frame = [0; 128];
        let length = esp32os_http_wire::encode_request("GET", "/admin/status", &[], &[], &mut frame).unwrap();
        let response = kern::native_https::BROKER.enqueue_request(handle, &frame[..length], 3000)
            .and_then(|pending| pending.wait());
        HTTPS_DONE.store(true, Ordering::SeqCst);
        let response = response.expect("HTTPS callback received response");
        assert_eq!((response.status, response.body.as_slice()), (200, b"ok".as_slice()));
    });
    kern::fenster::bildschirm(1280, 800);
    datei::einhaengen("/sys", root.join("internal"));
    datei::einhaengen("/sd0/1", root.join("sd"));
    kern::native_storage::register("fixture", "/sys/shared").unwrap();
    kern::native_storage::register("hati", "/sys/hati").unwrap();
    kern::native_storage::register_settings("fixture", kern::native_storage::Settings {
        read: read_setting, write: write_setting,
    }).unwrap();
    let pid = kern::starte_name("test").unwrap();
    let started = Instant::now();
    loop {
        kern::aufraeumen();
        if let Some(end) = kern::ende_von(pid) {
            assert_eq!(end, kern::Ende::Normal);
            break;
        }
        assert!(started.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(5));
    }
    https_client.join().unwrap();
    assert_eq!(kern::native_async_http::BROKER.poll(pid, ASYNC_HTTP_HANDLE.load(Ordering::SeqCst)),
        Err(-36));
    HTTP_UNBLOCK.store(true, Ordering::SeqCst);
    let deadline = Instant::now() + Duration::from_secs(3);
    while HTTP_UNBLOCKED.load(Ordering::SeqCst) < 3 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(HTTP_UNBLOCKED.load(Ordering::SeqCst), 3);
    assert_eq!(HTTPS_STOPS.load(Ordering::SeqCst), 2);
    FINISHED_PID.store(pid, Ordering::SeqCst);
    FINISHED_STATUS.store(1, Ordering::SeqCst);
    let reclaim = kern::starte_name("storage-reclaim").unwrap();
    loop {
        kern::aufraeumen();
        if let Some(end) = kern::ende_von(reclaim) {
            assert_eq!(end, kern::Ende::Normal);
            break;
        }
        assert!(started.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(5));
    }
    HTTP_UNBLOCK.store(false, Ordering::SeqCst);
    let holder = kern::starte_name("storage-holder").unwrap();
    while !STORAGE_READY.load(Ordering::SeqCst) {
        assert!(started.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(2));
    }
    let observer = kern::starte_name("socket-observer").unwrap();
    loop {
        kern::aufraeumen();
        if let Some(end) = kern::ende_von(observer) {
            assert_eq!(end, kern::Ende::Normal);
            break;
        }
        assert!(started.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(matches!(kern::zwangsbeenden(holder, 500), kern::Zwang::Beendet));
    loop {
        kern::aufraeumen();
        if let Some(end) = kern::ende_von(holder) {
            assert_eq!(end, kern::Ende::Beendet);
            break;
        }
        assert!(started.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(kern::native_async_http::BROKER.poll(holder, FORCED_HTTP_HANDLE.load(Ordering::SeqCst)), Err(-36));
    HTTP_UNBLOCK.store(true, Ordering::SeqCst);
    let deadline = Instant::now() + Duration::from_secs(3);
    while HTTP_UNBLOCKED.load(Ordering::SeqCst) < 4 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(HTTP_UNBLOCKED.load(Ordering::SeqCst), 4);
    FINISHED_PID.store(holder, Ordering::SeqCst);
    FINISHED_STATUS.store(2, Ordering::SeqCst);
    let reclaim = kern::starte_name("storage-reclaim").unwrap();
    loop {
        kern::aufraeumen();
        if let Some(end) = kern::ende_von(reclaim) {
            assert_eq!(end, kern::Ende::Normal);
            break;
        }
        assert!(started.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(2));
    }
    for (name, status) in [("status-crash", 3), ("status-oom", 4)] {
        let failed = kern::starte_name(name).unwrap();
        loop {
            kern::aufraeumen();
            if let Some(end) = kern::ende_von(failed) {
                match status {
                    3 => assert!(matches!(end, kern::Ende::Absturz(_))),
                    4 => assert_eq!(end, kern::Ende::SpeicherVoll),
                    _ => unreachable!(),
                }
                break;
            }
            assert!(started.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(2));
        }
        if status == 3 {
            let deadline = Instant::now() + Duration::from_secs(3);
            while !SOCKET_DROP_ENTERED.load(Ordering::SeqCst) && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        FINISHED_PID.store(failed, Ordering::SeqCst);
        FINISHED_STATUS.store(status, Ordering::SeqCst);
        let observer = kern::starte_name("storage-reclaim").unwrap();
        loop {
            kern::aufraeumen();
            if let Some(end) = kern::ende_von(observer) {
                assert_eq!(end, kern::Ende::Normal);
                break;
            }
            assert!(started.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(2));
        }
        if status == 3 {
            let cleanup_was_blocked = SOCKET_DROP_ENTERED.load(Ordering::SeqCst)
                && !SOCKET_DROP_RELEASE.load(Ordering::SeqCst);
            SOCKET_DROP_RELEASE.store(true, Ordering::SeqCst);
            assert!(cleanup_was_blocked, "another process completed while socket cleanup was blocked");
        }
    }
    let failures = FAILURES.lock().unwrap();
    assert!(failures.is_empty(), "{failures:?}");
    let deadline = Instant::now() + Duration::from_secs(3);
    while SOCKET_DROPS.load(Ordering::SeqCst) < 4 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(SOCKET_DROPS.load(Ordering::SeqCst), 4);
    assert_eq!(HTTP_CALLS.load(Ordering::SeqCst), 6);
    for sub in ["internal/apps", "sd/ESP32-OS/apps"] {
        assert_eq!(
            std::fs::read(root.join(sub).join("valid.eapp.data").join("state.bin")).unwrap(),
            b"persistent app state"
        );
        assert!(!root.join(sub).join("escape.bin").exists());
    }
    std::fs::remove_dir_all(&root).unwrap();
}
