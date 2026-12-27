use kern::{native, native_http, native_stream_http, KernAlloc, ProgrammEintrag};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

#[global_allocator]
static ALLOCATOR: KernAlloc = KernAlloc;
static MODE: AtomicU32 = AtomicU32::new(0);
static STALLED: AtomicBool = AtomicBool::new(false);
static UNBLOCK: AtomicBool = AtomicBool::new(false);
static BODY: [u8; 12_000] = [7; 12_000];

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
    assert_eq!(unsafe { (native::API.get_interface)(native::CAP_AUTHENTICATED_GET, 4, &mut pointer) }, native::UNSUPPORTED);
    assert!(native_http::set_public_streamer(public_streamer));
    assert_eq!(unsafe { (native::API.get_interface)(native::CAP_AUTHENTICATED_GET, 4, &mut pointer) }, 0);
    assert!(!pointer.is_null());

    run_process();
    MODE.store(2, Ordering::Release);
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
