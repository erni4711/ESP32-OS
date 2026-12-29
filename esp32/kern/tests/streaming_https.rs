use kern::{KernAlloc, ProgrammEintrag, native, native_https};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

#[global_allocator]
static ALLOCATOR: KernAlloc = KernAlloc;
static LISTENER: AtomicU32 = AtomicU32::new(0);
static RESPONSES: AtomicU32 = AtomicU32::new(0);

fn start(listener: u32, _: &[u8]) -> Result<(), i32> {
    LISTENER.store(listener, Ordering::Release);
    Ok(())
}

fn stop(_: u32) -> Result<(), i32> { Ok(()) }

fn app_main() {
    let app = unsafe { esp32os_app::App::from_raw(core::ptr::from_ref(&native::API).cast()) }.unwrap();
    let listener = app.response_streaming_https_listener(&[0, 0]).unwrap();
    for expected in [401, 200] {
        let deadline = Instant::now() + Duration::from_secs(3);
        let request = loop {
            match listener.claim() {
                Ok(request) => break request,
                Err(esp32os_app::Error::EMPTY) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(1)),
                other => panic!("claim failed: {other:?}"),
            }
        };
        let mut prefix = [0; esp32os_http_wire::REQUEST_PREFIX];
        assert_eq!(listener.read(request.id, 0, &mut prefix), Ok(prefix.len()));
        let head_len = esp32os_http_wire::request_head_len(&prefix, request.length as usize).unwrap();
        let mut head = vec![0; head_len];
        head[..prefix.len()].copy_from_slice(&prefix);
        assert_eq!(listener.read(request.id, prefix.len() as u32, &mut head[prefix.len()..]),
            Ok(head_len - prefix.len()));
        let parsed = esp32os_http_wire::decode_request_head(&head, request.length as usize).unwrap();
        assert_eq!(parsed.body_length, 12_000);
        if expected == 200 {
            listener.accept_body(request.id).unwrap();
            let mut body = vec![0; parsed.body_length];
            let mut offset = 0;
            while offset < body.len() {
                let end = (offset + native_https::MAX_CHUNK).min(body.len());
                match listener.read(request.id, (head_len + offset) as u32, &mut body[offset..end]) {
                    Ok(0) => panic!("premature end"),
                    Ok(count) => offset += count,
                    Err(esp32os_app::Error::EMPTY) if Instant::now() < deadline =>
                        std::thread::sleep(Duration::from_millis(1)),
                    other => panic!("body read failed: {other:?}"),
                }
            }
            assert!(body.iter().all(|byte| *byte == b'x'));
        }
        for status in [204, 205, 304] {
            assert_eq!(listener.begin_response(request.id, status, &[0, 0], 1), Err(esp32os_app::Error::INVALID));
        }
        listener.begin_response(request.id, expected, &[0, 0], 0).unwrap();
        listener.finish_response(request.id).unwrap();
    }
    let deadline = Instant::now() + Duration::from_secs(3);
    let request = loop {
        match listener.claim() {
            Ok(request) => break request,
            Err(esp32os_app::Error::EMPTY) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(1)),
            other => panic!("stream claim failed: {other:?}"),
        }
    };
    let body = [42; 1024];
    let length = 70 * 1024;
    listener.begin_stream(request.id, 200, &[0, 0], length).unwrap();
    for offset in (0..length).step_by(body.len()) {
        loop {
            match listener.write_stream(request.id, offset as u32, &body) {
                Ok(()) => break,
                Err(esp32os_app::Error::BUSY) if Instant::now() < deadline =>
                    std::thread::sleep(Duration::from_millis(1)),
                other => panic!("stream write failed: {other:?}"),
            }
        }
    }
    listener.finish_stream(request.id).unwrap();
    while RESPONSES.load(Ordering::Acquire) != 3 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(RESPONSES.load(Ordering::Acquire), 3);
    listener.close().unwrap();
}

static PROGRAMS: &[ProgrammEintrag] = &[
    ProgrammEintrag { name: "stream-test", heap_kb: 128, bild_kb: 0, stapel_kb: 64, start: app_main },
];

#[test]
fn sdk_and_native_abi_stream_only_after_acceptance() {
    kern::init(&kern::PC, PROGRAMS);
    let mut capability = core::ptr::null();
    assert_eq!(unsafe { (native::API.get_interface)(native::CAP_HTTPS_LISTENER, 2, &mut capability) }, native::UNSUPPORTED);
    assert!(capability.is_null());
    assert!(native_https::set_streaming_transport(native_https::Transport { start, stop }));
    assert_eq!(unsafe { (native::API.get_interface)(native::CAP_HTTPS_LISTENER, 1, &mut capability) }, native::UNSUPPORTED);
    assert_eq!(unsafe { (native::API.get_interface)(native::CAP_HTTPS_LISTENER, 2, &mut capability) }, 0);
    assert!(!capability.is_null());
    assert_eq!(unsafe { (native::API.get_interface)(native::CAP_HTTPS_LISTENER, 3, &mut capability) }, 0);
    assert!(!capability.is_null());

    let client = std::thread::spawn(|| {
        let deadline = Instant::now() + Duration::from_secs(5);
        while LISTENER.load(Ordering::Acquire) == 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
        let listener = LISTENER.load(Ordering::Acquire);
        assert_ne!(listener, 0);
        let mut head = [0; 128];
        let size = esp32os_http_wire::encode_request_head("PUT", "/admin/settings", &[], 12_000, &mut head).unwrap();
        for expected in [401, 200] {
            let pending = native_https::BROKER.enqueue_request_head(listener, &head[..size], size + 12_000, 3_000).unwrap();
            let mut sent = 0;
            loop {
                match pending.wait_input(&mut || Ok(true)).unwrap() {
                    native_https::InputAction::Response => break,
                    native_https::InputAction::Stream => panic!("unexpected streamed response"),
                    native_https::InputAction::ReadBody { capacity } => {
                        assert_eq!(expected, 200);
                        let count = capacity.min(12_000 - sent);
                        pending.push_body(&vec![b'x'; count]).unwrap();
                        sent += count;
                    }
                }
            }
            assert_eq!(sent, if expected == 200 { 12_000 } else { 0 });
            assert_eq!(pending.wait().unwrap().status, expected);
            RESPONSES.fetch_add(1, Ordering::Release);
        }
        let pending = native_https::BROKER.enqueue_request_head(listener, &head[..size], size + 12_000, 3_000).unwrap();
        assert_eq!(pending.wait_input(&mut || Ok(true)), Ok(native_https::InputAction::Stream));
        let (status, _, length) = pending.stream_head().unwrap();
        assert_eq!((status, length), (200, 70 * 1024));
        let mut received = 0;
        let mut data = [0; 1024];
        loop {
            let count = pending.read_stream(&mut data, &mut || Ok(true)).unwrap();
            if count == 0 { break; }
            assert!(data[..count].iter().all(|byte| *byte == 42));
            received += count;
        }
        assert_eq!(received, length);
        RESPONSES.fetch_add(1, Ordering::Release);
    });
    let pid = kern::starte_name("stream-test").unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        kern::aufraeumen();
        if let Some(status) = kern::ende_von(pid) {
            assert_eq!(status, kern::Ende::Normal);
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    client.join().unwrap();
}
