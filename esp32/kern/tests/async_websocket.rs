use kern::{native, native_async_websocket, native_websocket, KernAlloc, ProgrammEintrag};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

#[global_allocator]
static ALLOCATOR: KernAlloc = KernAlloc;
static MODE: AtomicU32 = AtomicU32::new(0);
static SENT: AtomicBool = AtomicBool::new(false);
static DROP_ENTERED: AtomicBool = AtomicBool::new(false);
static DROP_RELEASE: AtomicBool = AtomicBool::new(false);
static SEND_ENTERED: AtomicBool = AtomicBool::new(false);
static SEND_RELEASE: AtomicBool = AtomicBool::new(false);
static SEND_DROPPED: AtomicBool = AtomicBool::new(false);
static DROPS: AtomicU32 = AtomicU32::new(0);
static EXTERNAL_WORKER_STARTS: AtomicU32 = AtomicU32::new(0);
static FAIL_EXTERNAL_WORKER: AtomicBool = AtomicBool::new(false);

fn external_worker(name: &'static core::ffi::CStr, stack: usize, work: Box<dyn FnOnce() + Send>) -> bool {
    if name.to_bytes() == b"eapp_ws" {
        EXTERNAL_WORKER_STARTS.fetch_add(1, Ordering::Relaxed);
        if FAIL_EXTERNAL_WORKER.load(Ordering::Relaxed) { return false; }
    }
    std::thread::Builder::new().stack_size(stack).spawn(work).is_ok()
}

struct TestSocket {
    received: bool,
    slow_drop: bool,
    slow_send: bool,
    stream_step: usize,
    invalid_stream: bool,
    unsupported_switch: bool,
}

impl native_websocket::Socket for TestSocket {
    fn send(&mut self, data: &[u8]) -> Result<(), i32> {
        if self.slow_send {
            SEND_ENTERED.store(true, Ordering::Release);
            let deadline = Instant::now() + Duration::from_secs(8);
            while !SEND_RELEASE.load(Ordering::Acquire) && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        assert_eq!(data, b"request");
        SENT.store(true, Ordering::Release);
        Ok(())
    }

    fn receive(&mut self, output: &mut [u8]) -> Result<usize, i32> {
        if self.received { return Ok(0); }
        self.received = true;
        output[..4].copy_from_slice(b"data");
        Ok(4)
    }

    fn receive_chunk_controlled(
        &mut self, output: &mut [u8], active: &dyn Fn() -> bool,
    ) -> Result<Option<native_websocket::ReceiveChunk>, i32> {
        if !active() { return Err(-43); }
        assert_eq!(output.len(), 4096);
        let (bytes, start, end): (&[u8], bool, bool) = match (self.stream_step, self.invalid_stream) {
            (0, false) => (b"x\xf0\x9f", true, false),
            (1, false) => (b"\x9a\x80", false, true),
            (2, false) => (b"", true, true),
            (0, true) => (b"\xe2", true, false),
            (1, true) => (b"A", false, true),
            _ => return Ok(None),
        };
        output[..bytes.len()].copy_from_slice(bytes);
        self.stream_step += 1;
        Ok(Some(native_websocket::ReceiveChunk { length: bytes.len(), start, end }))
    }

    fn set_streaming(&mut self, _: bool) -> Result<(), i32> {
        if self.unsupported_switch { Err(-34) } else { Ok(()) }
    }
}

impl Drop for TestSocket {
    fn drop(&mut self) {
        if self.slow_send { SEND_DROPPED.store(true, Ordering::Release); }
        if self.slow_drop {
            DROP_ENTERED.store(true, Ordering::Release);
            let deadline = Instant::now() + Duration::from_secs(8);
            while !DROP_RELEASE.load(Ordering::Acquire) && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        DROPS.fetch_add(1, Ordering::Release);
    }
}

fn connector(url: &str, _: Option<&[u8]>) -> Result<Box<dyn native_websocket::Socket>, i32> {
    Ok(Box::new(TestSocket {
        received: false, slow_drop: url.ends_with("/slow"), slow_send: url.ends_with("/slow-send"),
        stream_step: 0, invalid_stream: url.ends_with("/invalid-stream"),
        unsupported_switch: url.ends_with("/unsupported-switch"),
    }))
}

fn controlled_connector(url: &str, ca: Option<&[u8]>, active: &dyn Fn() -> bool) -> Result<Box<dyn native_websocket::Socket>, i32> {
    if !active() { return Err(-43); }
    connector(url, ca)
}

fn wait(mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !condition() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(condition());
}

fn app_main() {
    use esp32os_app::{AsyncWebSocketSend, AsyncWebSocketStatus, Error};
    let app = unsafe { esp32os_app::App::from_raw(core::ptr::from_ref(&native::API).cast()) }.unwrap();
    let mode = MODE.load(Ordering::Acquire);
    let url = match mode {
        1 => "wss://example.test/slow",
        2 => "wss://example.test/slow-send",
        4 => "wss://example.test/stream",
        5 => "wss://example.test/stream",
        _ => "wss://example.test",
    };
    if mode == 4 {
        let socket = app.streaming_async_text_websocket("hati.sdk-stream", url, &[], 1000).unwrap();
        let mut bytes = [0; 4096];
        wait(|| socket.poll().unwrap().receive_length == 3);
        assert_eq!(socket.receive_chunk(&mut bytes), Ok(esp32os_app::WebSocketChunk { length: 3, start: true, end: false }));
        assert_eq!(&bytes[..3], b"x\xf0\x9f");
        wait(|| socket.poll().unwrap().receive_length == 2);
        assert_eq!(socket.receive_chunk(&mut bytes), Ok(esp32os_app::WebSocketChunk { length: 2, start: false, end: true }));
        assert_eq!(&bytes[..2], b"\x9a\x80");
        let mut empty = None;
        wait(|| {
            if empty.is_some() { return true; }
            match socket.receive_chunk(&mut bytes) {
                Ok(chunk) => { empty = Some(chunk); true }
                Err(Error::EMPTY) => false,
                other => panic!("unexpected chunk: {other:?}"),
            }
        });
        assert_eq!(empty, Some(esp32os_app::WebSocketChunk { length: 0, start: true, end: true }));
        socket.close().unwrap();
        wait(|| !socket.poll().unwrap().worker_running);
        socket.release().unwrap();
        return;
    }
    if mode == 5 {
        #[cfg(feature = "hati-memory-stats")]
        let baseline = app.process().unwrap().memory().unwrap().websocket_receive_current_bytes;
        let socket = app.switchable_async_text_websocket("hati.sdk-switch", url, &[], 1000).unwrap();
        #[cfg(feature = "hati-memory-stats")]
        assert_eq!(app.process().unwrap().memory().unwrap().websocket_receive_current_bytes, baseline + 32768);
        let mut bytes = [0; 4096];
        wait(|| socket.poll().unwrap().receive_length == 4);
        assert_eq!(socket.receive(&mut bytes), Ok(4));
        wait(|| match socket.set_streaming(true) {
            Ok(()) => true,
            Err(Error::BUSY) => false,
            other => panic!("enable streaming failed: {other:?}"),
        });
        #[cfg(feature = "hati-memory-stats")]
        {
            wait(|| app.process().unwrap().memory().unwrap().websocket_receive_current_bytes == baseline + 4096);
            assert!(app.process().unwrap().memory().unwrap().websocket_receive_peak_bytes >= baseline + 32768 + 4096);
        }
        wait(|| socket.poll().unwrap().receive_length == 3);
        assert_eq!(socket.receive_chunk(&mut bytes), Ok(esp32os_app::WebSocketChunk { length: 3, start: true, end: false }));
        wait(|| socket.poll().unwrap().receive_length == 2);
        assert_eq!(socket.receive_chunk(&mut bytes), Ok(esp32os_app::WebSocketChunk { length: 2, start: false, end: true }));
        wait(|| match socket.set_streaming(false) {
            Ok(()) => true,
            Err(Error::BUSY) => {
                match socket.receive_chunk(&mut bytes) {
                    Ok(chunk) => assert_eq!(chunk, esp32os_app::WebSocketChunk { length: 0, start: true, end: true }),
                    Err(Error::EMPTY | Error::INVALID) => {}
                    other => panic!("unexpected pending chunk: {other:?}"),
                }
                false
            }
            other => panic!("disable streaming failed: {other:?}"),
        });
        #[cfg(feature = "hati-memory-stats")]
        wait(|| app.process().unwrap().memory().unwrap().websocket_receive_current_bytes == baseline + 32768);
        socket.close().unwrap();
        wait(|| !socket.poll().unwrap().worker_running);
        socket.release().unwrap();
        #[cfg(feature = "hati-memory-stats")]
        wait(|| app.process().unwrap().memory().unwrap().websocket_receive_current_bytes == baseline);
        return;
    }
    if mode == 3 {
        let socket = app.resizable_async_text_websocket("hati.resize", url, &[], 1000, 32768).unwrap();
        wait(|| socket.poll().unwrap().receive_length == 4);
        assert_eq!(socket.resize_receive(65536), Err(Error::BUSY));
        let mut bytes = [0; 4];
        assert_eq!(socket.receive_part(0, &mut bytes), Ok(4));
        assert_eq!(&bytes, b"data");
        socket.acknowledge().unwrap();
        wait(|| match socket.resize_receive(65536) {
            Ok(()) => true,
            Err(Error::BUSY) => false,
            other => panic!("resize failed: {other:?}"),
        });
        wait(|| match socket.resize_receive(32768) {
            Ok(()) => true,
            Err(Error::BUSY) => false,
            other => panic!("shrink failed: {other:?}"),
        });
        socket.close().unwrap();
        wait(|| !socket.poll().unwrap().worker_running);
        socket.release().unwrap();
        return;
    }
    let socket = if mode == 1 {
        app.exclusive_async_text_websocket("hati.ha", url, &[], 1000).unwrap()
    } else {
        app.async_text_websocket(url, &[], 1000).unwrap()
    };
    wait(|| socket.poll().unwrap().status == AsyncWebSocketStatus::Connected);
    if mode == 1 {
        core::mem::forget(socket);
        return;
    }
    if mode == 2 {
        let mut message = *b"request";
        socket.send(core::str::from_utf8(&message).unwrap(), 1000).unwrap();
        message.fill(0);
        wait(|| SEND_ENTERED.load(Ordering::Acquire));
        core::mem::forget(socket);
        return;
    }

    socket.send("request", 1000).unwrap();
    wait(|| matches!(socket.poll().unwrap().send, AsyncWebSocketSend::Complete(_)));
    assert_eq!(socket.take_send_result(), Ok(()));
    assert!(SENT.load(Ordering::Acquire));
    wait(|| socket.poll().unwrap().receive_length == 4);
    assert_eq!(socket.receive(&mut [0; 3]), Err(Error::TOO_SMALL));
    let mut buffer = [0; 4];
    assert_eq!(socket.receive(&mut buffer), Ok(4));
    assert_eq!(&buffer, b"data");
    socket.close().unwrap();
    wait(|| !socket.poll().unwrap().worker_running);
    assert_eq!(socket.poll().unwrap().status, AsyncWebSocketStatus::Closed);
    socket.release().unwrap();
}

static PROGRAMS: &[ProgrammEintrag] = &[
    ProgrammEintrag { name: "async-ws", heap_kb: 128, bild_kb: 0, stapel_kb: 64, start: app_main },
];

fn run_process() {
    let pid = kern::starte_name("async-ws").unwrap();
    let deadline = Instant::now() + Duration::from_secs(6);
    loop {
        kern::aufraeumen();
        if let Some(status) = kern::ende_von(pid) {
            assert_eq!(status, kern::Ende::Normal);
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn sdk_abi_and_process_exit_keep_blocked_workers_owned_by_the_os() {
    kern::init(&kern::PC, PROGRAMS);
    let mut pointer = core::ptr::null();
    assert_eq!(unsafe { (native::API.get_interface)(native::CAP_TEXT_WEBSOCKET, 2, &mut pointer) }, native::UNSUPPORTED);
    assert_eq!(unsafe { (native::API.get_interface)(native::CAP_TEXT_WEBSOCKET, 3, &mut pointer) }, native::UNSUPPORTED);
    assert!(native_async_websocket::enable_experimental());
    assert_eq!(unsafe { (native::API.get_interface)(native::CAP_TEXT_WEBSOCKET, 2, &mut pointer) }, native::UNSUPPORTED);
    assert!(native_websocket::set_controlled_connector(controlled_connector));
    assert_eq!(unsafe { (native::API.get_interface)(native::CAP_TEXT_WEBSOCKET, 2, &mut pointer) }, 0);
    assert!(!pointer.is_null());
    assert_eq!(unsafe { (native::API.get_interface)(native::CAP_TEXT_WEBSOCKET, 3, &mut pointer) }, 0);
    assert!(!pointer.is_null());
    assert_eq!(unsafe { (native::API.get_interface)(native::CAP_TEXT_WEBSOCKET, 5, &mut pointer) }, 0);
    assert!(!pointer.is_null());
    assert_eq!(unsafe { (native::API.get_interface)(native::CAP_TEXT_WEBSOCKET, 6, &mut pointer) }, 0);
    assert!(!pointer.is_null());

    kern::hilfsfaden_setzen(external_worker);
    let url = "wss://example.test";
    let minimum = kern::netz::NETZ_RESERVE_INTERN + 4096 + url.len();
    kern::netz::TEST_INTERN_FREI.store(minimum - 1, Ordering::Relaxed);
    assert_eq!(native_async_websocket::BROKER.start(999, url, &[], 1000), Err(-30));
    kern::netz::TEST_INTERN_FREI.store(minimum, Ordering::Relaxed);
    FAIL_EXTERNAL_WORKER.store(true, Ordering::Relaxed);
    assert_eq!(native_async_websocket::BROKER.start(999, url, &[], 1000), Err(-30));
    FAIL_EXTERNAL_WORKER.store(false, Ordering::Relaxed);
    assert_eq!(EXTERNAL_WORKER_STARTS.load(Ordering::Relaxed), 1);
    kern::netz::TEST_INTERN_FREI.store(usize::MAX, Ordering::Relaxed);

    #[cfg(feature = "hati-memory-stats")]
    {
        MODE.store(5, Ordering::Release);
        run_process();
        assert!(EXTERNAL_WORKER_STARTS.load(Ordering::Relaxed) > 1);
        MODE.store(0, Ordering::Release);
        DROPS.store(0, Ordering::Release);
    }
    run_process();
    MODE.store(1, Ordering::Release);
    run_process();
    wait(|| DROP_ENTERED.load(Ordering::Acquire));

    let broker = &native_async_websocket::BROKER;
    assert_eq!(broker.start_exclusive(999, "hati.ha", "wss://example.test", &[], 1000), Err(-35));
    assert_eq!(broker.start_exclusive(999, "", "wss://example.test", &[], 1000), Err(-33));
    assert_eq!(broker.start_exclusive(999, "BAD KEY", "wss://example.test", &[], 1000), Err(-33));
    assert_eq!(broker.start_exclusive(999, &"x".repeat(49), "wss://example.test", &[], 1000), Err(-33));
    let longest = "x".repeat(48);
    let mut others = vec![broker.start_exclusive(999, &longest, "wss://example.test", &[], 1000).unwrap()];
    assert_eq!(broker.start_exclusive(998, &longest, "wss://example.test", &[], 1000), Err(-35));
    others.extend((0..2).map(|_| broker.start(999, "wss://example.test", &[], 1000).unwrap()));
    assert_eq!(broker.start(999, "wss://example.test", &[], 1000), Err(-35));
    DROP_RELEASE.store(true, Ordering::Release);
    let deadline = Instant::now() + Duration::from_secs(5);
    let extra = loop {
        match broker.start_exclusive(999, "hati.ha", "wss://example.test", &[], 1000) {
            Ok(handle) => break handle,
            Err(-35) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(2)),
            other => panic!("socket slot did not recover: {other:?}"),
        }
    };
    for &handle in others.iter().chain(core::iter::once(&extra)) {
        wait(|| broker.poll(999, handle).unwrap().status == native_async_websocket::Status::Connected);
    }
    for handle in others.into_iter().chain([extra]) {
        broker.close(999, handle).unwrap();
        wait(|| !broker.poll(999, handle).unwrap().worker_running);
        broker.release(999, handle).unwrap();
    }
    wait(|| DROPS.load(Ordering::Acquire) == 6);

    SENT.store(false, Ordering::Release);
    MODE.store(2, Ordering::Release);
    run_process();
    assert!(!SENT.load(Ordering::Acquire));
    SEND_RELEASE.store(true, Ordering::Release);
    wait(|| SEND_DROPPED.load(Ordering::Acquire));
    assert!(SENT.load(Ordering::Acquire));
    MODE.store(3, Ordering::Release);
    run_process();

    let handle = broker.start_exclusive_stream(999, "hati.stream", "wss://example.test/stream", &[], 1000).unwrap();
    wait(|| broker.poll(999, handle).unwrap().receive_chunk.is_some());
    let first = native_websocket::ReceiveChunk { length: 3, start: true, end: false };
    assert_eq!(broker.poll(999, handle).unwrap().receive_chunk, Some(first));
    assert_eq!(broker.receive_chunk(998, handle, &mut [0; 4]), Err(-36));
    assert_eq!(broker.receive_chunk(999, handle, &mut [0; 2]), Err(-37));
    assert_eq!(broker.poll(999, handle).unwrap().receive_chunk, Some(first));
    let mut buffer = [0; 4096];
    assert_eq!(broker.receive_chunk(999, handle, &mut buffer), Ok(first));
    assert_eq!(&buffer[..3], b"x\xf0\x9f");
    wait(|| broker.poll(999, handle).unwrap().receive_chunk.is_some());
    assert_eq!(broker.receive_chunk(999, handle, &mut buffer),
        Ok(native_websocket::ReceiveChunk { length: 2, start: false, end: true }));
    assert_eq!(&buffer[..2], b"\x9a\x80");
    wait(|| broker.poll(999, handle).unwrap().receive_chunk.is_some());
    assert_eq!(broker.receive_chunk(999, handle, &mut []),
        Ok(native_websocket::ReceiveChunk { length: 0, start: true, end: true }));
    broker.close(999, handle).unwrap();
    wait(|| !broker.poll(999, handle).unwrap().worker_running);
    broker.release(999, handle).unwrap();

    let handle = broker.start_exclusive_stream(999, "hati.stream", "wss://example.test/invalid-stream", &[], 1000).unwrap();
    wait(|| broker.poll(999, handle).unwrap().receive_chunk.is_some());
    assert_eq!(broker.receive_chunk(999, handle, &mut buffer),
        Ok(native_websocket::ReceiveChunk { length: 1, start: true, end: false }));
    wait(|| matches!(broker.poll(999, handle).unwrap().status, native_async_websocket::Status::Failed(_)));
    assert_eq!(broker.poll(999, handle).unwrap().status, native_async_websocket::Status::Failed(-33));
    wait(|| !broker.poll(999, handle).unwrap().worker_running);
    broker.release(999, handle).unwrap();

    let handle = broker.start_exclusive_bounded(999, "hati.switch-mode", "wss://example.test/stream", &[], 1000, 32768).unwrap();
    wait(|| broker.poll(999, handle).unwrap().receive_length == 4);
    assert_eq!(broker.receive(999, handle, &mut buffer), Ok(4));
    wait(|| match broker.set_streaming(999, handle, true) {
        Ok(()) => true,
        Err(-35) => false,
        other => panic!("enable streaming failed: {other:?}"),
    });
    wait(|| broker.poll(999, handle).unwrap().receive_chunk.is_some());
    assert_eq!(broker.receive_chunk(999, handle, &mut buffer), Ok(first));
    assert_eq!(broker.set_streaming(999, handle, false), Err(-35));
    wait(|| broker.poll(999, handle).unwrap().receive_chunk.is_some());
    assert_eq!(broker.receive_chunk(999, handle, &mut buffer),
        Ok(native_websocket::ReceiveChunk { length: 2, start: false, end: true }));
    wait(|| match broker.set_streaming(999, handle, false) {
        Ok(()) => true,
        Err(-35) => {
            match broker.receive_chunk(999, handle, &mut buffer) {
                Ok(chunk) => assert_eq!(chunk, native_websocket::ReceiveChunk { length: 0, start: true, end: true }),
                Err(-40 | -33) => {}
                other => panic!("unexpected pending chunk: {other:?}"),
            }
            false
        }
        other => panic!("disable streaming failed: {other:?}"),
    });
    broker.close(999, handle).unwrap();
    wait(|| !broker.poll(999, handle).unwrap().worker_running);
    broker.release(999, handle).unwrap();

    let handle = broker.start_exclusive_bounded(999, "hati.unsupported-switch", "wss://example.test/unsupported-switch", &[], 1000, 32768).unwrap();
    wait(|| broker.poll(999, handle).unwrap().receive_length == 4);
    assert_eq!(broker.receive(999, handle, &mut buffer), Ok(4));
    let mut failure = None;
    wait(|| {
        if failure.is_some() { return true; }
        match broker.set_streaming(999, handle, true) {
            Err(-35) => false,
            Err(error) => { failure = Some(error); true }
            Ok(()) => panic!("unsupported transport switched mode"),
        }
    });
    assert_eq!(failure, Some(-34));
    assert_eq!(broker.poll(999, handle).unwrap().status, native_async_websocket::Status::Connected);
    broker.close(999, handle).unwrap();
    wait(|| !broker.poll(999, handle).unwrap().worker_running);
    broker.release(999, handle).unwrap();

    MODE.store(4, Ordering::Release);
    run_process();
    MODE.store(5, Ordering::Release);
    run_process();
}
