use kern::{native, native_http, native_stream_http, KernAlloc, ProgrammEintrag};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[global_allocator]
static ALLOCATOR: KernAlloc = KernAlloc;
static MODE: AtomicU32 = AtomicU32::new(0);
static STALLED: AtomicBool = AtomicBool::new(false);
static UNBLOCK: AtomicBool = AtomicBool::new(false);
static BODY: [u8; 12_000] = [7; 12_000];
static LARGE_BODY: [u8; 32 * 1024] = [8; 32 * 1024];
static DIAGNOSTICS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static EXTERNAL_WORKER_STARTS: AtomicU32 = AtomicU32::new(0);
static FAIL_EXTERNAL_WORKER: AtomicBool = AtomicBool::new(false);

fn external_worker(name: &'static core::ffi::CStr, stack: usize, work: Box<dyn FnOnce() + Send>) -> bool {
    if name.to_bytes() == b"eapp_http_stream" {
        EXTERNAL_WORKER_STARTS.fetch_add(1, Ordering::Relaxed);
        if FAIL_EXTERNAL_WORKER.load(Ordering::Relaxed) { return false; }
    }
    std::thread::Builder::new().stack_size(stack).spawn(work).is_ok()
}

fn capture_diagnostic(line: &str) {
    DIAGNOSTICS.lock().unwrap().push(line.to_owned());
}

fn streamer(
    url: &str, token: &str, ca: &[u8], _: bool, _: usize, _: &dyn Fn() -> bool,
    emit: &mut dyn FnMut(native_stream_http::Event<'_>) -> Result<(), i32>,
) -> Result<(), i32> {
    assert_eq!(token, "token");
    assert!(ca.is_empty());
    emit(native_stream_http::Event::Headers(200))?;
    if url.ends_with("/stall") {
        STALLED.store(true, Ordering::Release);
        while !UNBLOCK.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(1));
        }
        return Ok(());
    }
    if url.ends_with("/quick") { return emit(native_stream_http::Event::Data(b"ok")); }
    if url.ends_with("/large") { return emit(native_stream_http::Event::Data(&LARGE_BODY)); }
    emit(native_stream_http::Event::Data(&BODY))
}

fn public_streamer(
    url: &str, ca: &[u8], image: bool, limit: usize, _: &dyn Fn() -> bool,
    emit: &mut dyn FnMut(native_stream_http::Event<'_>) -> Result<(), i32>,
) -> Result<(), i32> {
    assert_eq!(url, "https://media.example/image?sig=private");
    assert!(ca.is_empty());
    assert!(image);
    assert_eq!(limit, 16);
    emit(native_stream_http::Event::Headers(200))?;
    emit(native_stream_http::Event::Data(b"public"))
}

fn wait(mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !condition() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(condition());
}

fn app_main() {
    use esp32os_app::{Error, StreamingHttpStatus};
    let app = unsafe { esp32os_app::App::from_raw(core::ptr::from_ref(&native::API).cast()) }.unwrap();
    if MODE.load(Ordering::Acquire) == 3 {
        let request = app.streaming_authenticated_get_large(
            "https://example.test/large", "token", &[], false, LARGE_BODY.len() as u32, 10_000,
        ).unwrap();
        wait(|| request.poll().unwrap().available == LARGE_BODY.len() as u32);
        let mut buffer = vec![0; LARGE_BODY.len()];
        assert_eq!(request.read(&mut buffer), Ok(LARGE_BODY.len()));
        assert_eq!(buffer, LARGE_BODY);
        request.release().unwrap();
        return;
    }
    if MODE.load(Ordering::Acquire) == 2 {
        let request = app.streaming_public_get("https://media.example/image?sig=private", &[], true, 16, 1_000).unwrap();
        wait(|| !request.poll().unwrap().worker_running);
        assert_eq!(request.poll().unwrap().http_status, Some(200));
        let mut buffer = [0; 6];
        assert_eq!(request.read(&mut buffer), Ok(6));
        assert_eq!(&buffer, b"public");
        assert_eq!(request.read(&mut buffer), Ok(0));
        request.release().unwrap();
        return;
    }
    let url = if MODE.load(Ordering::Acquire) == 1 {
        "https://example.test/stall".to_owned()
    } else {
        format!("https://ha.example/{}/api/camera_proxy/camera.{}", "x".repeat(236), "a".repeat(248))
    };
    let request = app.streaming_authenticated_get(&url, "token", &[], false, 12_000, 10_000).unwrap();
    if MODE.load(Ordering::Acquire) == 1 {
        wait(|| STALLED.load(Ordering::Acquire));
        core::mem::forget(request);
        return;
    }

    wait(|| request.poll().unwrap().available == 8192);
    let observation = request.poll().unwrap();
    assert_eq!(observation.status, StreamingHttpStatus::Pending);
    assert_eq!(observation.http_status, Some(200));
    assert!(observation.worker_running);
    let mut buffer = [0; 1024];
    let mut total = 0;
    let deadline = Instant::now() + Duration::from_secs(5);
    while total < BODY.len() && Instant::now() < deadline {
        match request.read(&mut buffer) {
            Ok(n) => {
                assert!(buffer[..n].iter().all(|&b| b == 7));
                total += n;
            }
            Err(error) if error == Error::BUSY => std::thread::sleep(Duration::from_millis(1)),
            other => panic!("unexpected streaming read: {other:?}"),
        }
    }
    assert_eq!(total, BODY.len());
    wait(|| request.poll().unwrap().status == StreamingHttpStatus::Complete);
    assert_eq!(request.read(&mut buffer), Ok(0));
    request.release().unwrap();
}

static PROGRAMS: &[ProgrammEintrag] = &[
    ProgrammEintrag { name: "stream-http", heap_kb: 128, bild_kb: 0, stapel_kb: 64, start: app_main },
];

fn run_process() {
    let pid = kern::starte_name("stream-http").unwrap();
    let deadline = Instant::now() + Duration::from_secs(6);
    loop {
        kern::aufraeumen();
        if let Some(status) = kern::ende_von(pid) {
            assert_eq!(status, kern::Ende::Normal);
            return;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn sdk_abi_streams_with_backpressure_and_reclaims_on_process_exit() {
    kern::init(&kern::PC, PROGRAMS);
    let mut pointer = core::ptr::null();
    assert_eq!(unsafe { (native::API.get_interface)(native::CAP_AUTHENTICATED_GET, 3, &mut pointer) }, native::UNSUPPORTED);
    assert!(native_stream_http::enable_experimental());
    assert_eq!(unsafe { (native::API.get_interface)(native::CAP_AUTHENTICATED_GET, 3, &mut pointer) }, native::UNSUPPORTED);
    assert!(native_http::set_streamer(streamer));
    assert_eq!(unsafe { (native::API.get_interface)(native::CAP_AUTHENTICATED_GET, 3, &mut pointer) }, 0);
    assert!(!pointer.is_null());
    let url = "https://example.test/quick";
    let minimum = kern::netz::NETZ_RESERVE_INTERN + 8192 + 4096 + url.len() + "token".len();
    kern::netz::TEST_INTERN_FREI.store(minimum, Ordering::Relaxed);
    assert_eq!(native_stream_http::BROKER.start(999, url, "token", &[], false, 16, 1_000), Err(-30));
    kern::hilfsfaden_setzen(external_worker);
    kern::netz::TEST_INTERN_FREI.store(minimum - 1, Ordering::Relaxed);
    assert_eq!(native_stream_http::BROKER.start(999, url, "token", &[], false, 16, 1_000), Err(-30));
    kern::netz::TEST_INTERN_FREI.store(minimum, Ordering::Relaxed);
    let request = native_stream_http::BROKER.start(999, url, "token", &[], false, 16, 1_000).unwrap();
    wait(|| !native_stream_http::BROKER.poll(999, request).unwrap().worker_running);
    native_stream_http::BROKER.release(999, request).unwrap();
    assert_eq!(EXTERNAL_WORKER_STARTS.load(Ordering::Relaxed), 1);
    FAIL_EXTERNAL_WORKER.store(true, Ordering::Relaxed);
    assert_eq!(native_stream_http::BROKER.start(999, url, "token", &[], false, 16, 1_000), Err(-30));
    FAIL_EXTERNAL_WORKER.store(false, Ordering::Relaxed);
    kern::netz::TEST_INTERN_FREI.store(usize::MAX, Ordering::Relaxed);
    kern::sys::debug_ausgabe_setzen(capture_diagnostic);
    kern::netz::TEST_INTERN_FREI.store(kern::netz::NETZ_RESERVE_INTERN, Ordering::Relaxed);
    let result = native_stream_http::BROKER.start(
        999, "http://example.test/api/states", "token", &[], false, 32 * 1024 * 1024, 120_000,
    );
    kern::netz::TEST_INTERN_FREI.store(usize::MAX, Ordering::Relaxed);
    assert_eq!(result, Err(-30));
    {
        let diagnostics = DIAGNOSTICS.lock().unwrap();
        assert!(diagnostics.iter().any(|line| line.contains("[DEBUG-ha-rest] stage=internal-reserve")
            && line.contains("internal_free=49152")));
        assert!(diagnostics.iter().all(|line| !line.contains("token") && !line.contains("example.test")));
    }
    kern::grafik::TEST_SYSTEM_FREI.store(kern::grafik::RESERVE + 8192 + 16 * 1024 - 1, Ordering::Relaxed);
    let result = native_stream_http::BROKER.start(
        999, "http://example.test/api/states", "token", &[], false, 32 * 1024 * 1024, 120_000,
    );
    kern::grafik::TEST_SYSTEM_FREI.store(usize::MAX, Ordering::Relaxed);
    assert_eq!(result, Err(-30));
    assert!(DIAGNOSTICS.lock().unwrap().iter().any(|line| line.contains("[DEBUG-ha-rest] stage=system-reserve")));
    assert_eq!(unsafe { (native::API.get_interface)(native::CAP_AUTHENTICATED_GET, 4, &mut pointer) }, native::UNSUPPORTED);
    assert!(native_http::set_public_streamer(public_streamer));
    assert_eq!(unsafe { (native::API.get_interface)(native::CAP_AUTHENTICATED_GET, 4, &mut pointer) }, 0);
    assert!(!pointer.is_null());
    assert_eq!(unsafe { (native::API.get_interface)(native::CAP_AUTHENTICATED_GET, 5, &mut pointer) }, 0);

    run_process();
    MODE.store(2, Ordering::Release);
    run_process();
    MODE.store(3, Ordering::Release);
    run_process();
    MODE.store(1, Ordering::Release);
    run_process();
    let broker = &native_stream_http::BROKER;
    let quick = broker.start(999, "https://example.test/quick", "token", &[], false, 16, 1_000).unwrap();
    assert_eq!(broker.start(999, "https://example.test/quick", "token", &[], false, 16, 1_000), Err(-35));
    wait(|| !broker.poll(999, quick).unwrap().worker_running);
    broker.release(999, quick).unwrap();
    UNBLOCK.store(true, Ordering::Release);
    let deadline = Instant::now() + Duration::from_secs(5);
    let replacement = loop {
        match broker.start(999, "https://example.test/quick", "token", &[], false, 16, 1_000) {
            Ok(handle) => break handle,
            Err(-35) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(2)),
            other => panic!("stream slot did not recover: {other:?}"),
        }
    };
    wait(|| !broker.poll(999, replacement).unwrap().worker_running);
    broker.release(999, replacement).unwrap();
}
