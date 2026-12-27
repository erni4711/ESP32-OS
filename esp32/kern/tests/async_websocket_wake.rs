use esp32os_app::{App, AsyncWebSocketSend, AsyncWebSocketStatus, Error, EVENT_IPC_READY, EVENT_REDRAW, EVENT_TIMEOUT};
use kern::{KernAlloc, ProgrammEintrag, native, native_async_websocket, native_websocket};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

#[global_allocator]
static ALLOCATOR: KernAlloc = KernAlloc;

static MODE: AtomicU32 = AtomicU32::new(0);
static CONNECT_RELEASE: AtomicBool = AtomicBool::new(false);
static CONNECT_ENTERED: AtomicBool = AtomicBool::new(false);
static READ_ENTERED: AtomicU32 = AtomicU32::new(0);
static RECEIVE_ACTION: AtomicU32 = AtomicU32::new(0);
static SEND_ENTERED: AtomicBool = AtomicBool::new(false);
static SEND_RELEASE: AtomicBool = AtomicBool::new(false);
static DROP_ENTERED: AtomicBool = AtomicBool::new(false);
static DROP_RELEASE: AtomicBool = AtomicBool::new(false);

fn wait(mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !condition() {
        assert!(Instant::now() < deadline, "timed out waiting for mock worker");
        std::thread::sleep(Duration::from_millis(1));
    }
}

struct TestSocket { extra: bool }

impl native_websocket::Socket for TestSocket {
    fn send(&mut self, data: &[u8]) -> Result<(), i32> {
        assert_eq!(data, b"hello");
        SEND_ENTERED.store(true, Ordering::Release);
        wait(|| SEND_RELEASE.load(Ordering::Acquire));
        Ok(())
    }

    fn receive(&mut self, output: &mut [u8]) -> Result<usize, i32> {
        READ_ENTERED.fetch_or(if self.extra { 2 } else { 1 }, Ordering::AcqRel);
        if self.extra { return Ok(0); }
        match RECEIVE_ACTION.swap(0, Ordering::AcqRel) {
            1 => {
                output[..4].copy_from_slice(b"data");
                Ok(4)
            }
            2 => Err(-9),
            _ => Ok(0),
        }
    }
}

impl Drop for TestSocket {
    fn drop(&mut self) {
        if !self.extra && MODE.load(Ordering::Acquire) == 0 {
            DROP_ENTERED.store(true, Ordering::Release);
            wait(|| DROP_RELEASE.load(Ordering::Acquire));
        }
    }
}

fn connector(url: &str, _: Option<&[u8]>, active: &dyn Fn() -> bool)
    -> Result<Box<dyn native_websocket::Socket>, i32>
{
    CONNECT_ENTERED.store(true, Ordering::Release);
    while !CONNECT_RELEASE.load(Ordering::Acquire) {
        if !url.ends_with("/stall") && !active() { return Err(-9); }
        std::thread::sleep(Duration::from_millis(1));
    }
    Ok(Box::new(TestSocket { extra: url.ends_with("/other") }))
}

fn delayed(f: impl FnOnce() + Send + 'static) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(80));
        f();
    })
}

fn app_main() {
    let app = unsafe { App::from_raw(core::ptr::addr_of!(native::API).cast()) }.unwrap();
    if MODE.load(Ordering::Acquire) == 3 {
        let ipc = app.ipc_with_headless_wait().unwrap();
        ipc.publish("ws-wake-test", 1).unwrap();
        ipc.enable_event_wake().unwrap();
        assert_eq!(app.event(0).unwrap().kind, EVENT_REDRAW);
        let socket = app.async_text_websocket("wss://example.test", &[], 3000).unwrap();
        let connect = delayed(|| CONNECT_RELEASE.store(true, Ordering::Release));
        assert_eq!(ipc.wait_ready(2000), Ok(true));
        connect.join().unwrap();
        assert_eq!(socket.poll().unwrap().status, AsyncWebSocketStatus::Connected);
        assert_eq!(app.event(0).unwrap().kind, EVENT_REDRAW);
        let receive = delayed(|| RECEIVE_ACTION.store(1, Ordering::Release));
        assert_eq!(ipc.wait_ready(2000), Ok(true));
        receive.join().unwrap();
        let mut bytes = [0; 4];
        assert_eq!(socket.receive(&mut bytes), Ok(4));
        assert_eq!(&bytes, b"data");
        assert_eq!(app.event(0).unwrap().kind, EVENT_REDRAW);
        socket.close().unwrap();
        socket.release().unwrap();
        return;
    }
    kern::sys::maske(0);
    let ipc = app.ipc_with_event_wake().unwrap();
    ipc.publish("ws-wake-test", 1).unwrap();
    if MODE.load(Ordering::Acquire) == 2 {
        ipc.enable_event_wake().unwrap();
        let stalled = app.async_text_websocket("wss://example.test/stall", &[], 500).unwrap();
        wait(|| CONNECT_ENTERED.load(Ordering::Acquire));
        std::thread::sleep(Duration::from_millis(600));
        // A non-cooperative backend cannot observe its own deadline.
        assert_eq!(app.event(0).unwrap().kind, EVENT_TIMEOUT);
        assert_eq!(stalled.poll().unwrap().status, AsyncWebSocketStatus::TimedOut);
        assert_eq!(app.event(0).unwrap().kind, EVENT_IPC_READY);
        CONNECT_RELEASE.store(true, Ordering::Release);
        assert_eq!(app.event(2000).unwrap().kind, EVENT_IPC_READY);
        assert!(!stalled.poll().unwrap().worker_running);
        stalled.release().unwrap();
        return;
    }
    let socket = app.async_text_websocket("wss://example.test", &[], 3000).unwrap();
    let extra = if MODE.load(Ordering::Acquire) == 0 {
        Some(app.async_text_websocket("wss://example.test/other", &[], 3000).unwrap())
    } else { None };
    CONNECT_RELEASE.store(true, Ordering::Release);
    wait(|| socket.poll().unwrap().status == AsyncWebSocketStatus::Connected);
    if let Some(extra) = &extra {
        wait(|| extra.poll().unwrap().status == AsyncWebSocketStatus::Connected);
        wait(|| READ_ENTERED.load(Ordering::Acquire) & 3 == 3);
    } else {
        wait(|| READ_ENTERED.load(Ordering::Acquire) & 1 != 0);
    }

    // Two completed connection notifications coalesce into one hint.
    // Getting v3 and having pending hints still does not opt in.
    assert_eq!(app.event(0).unwrap().kind, EVENT_TIMEOUT);
    if MODE.load(Ordering::Acquire) == 1 {
        RECEIVE_ACTION.store(1, Ordering::Release);
        wait(|| socket.poll().unwrap().receive_length == 4);
        assert_eq!(app.event(150).unwrap().kind, EVENT_TIMEOUT);
        socket.close().unwrap();
        wait(|| !socket.poll().unwrap().worker_running);
        socket.release().unwrap();
        return;
    }

    ipc.enable_event_wake().unwrap();
    assert_eq!(app.event(0).unwrap().kind, EVENT_IPC_READY);
    assert_eq!(app.event(0).unwrap().kind, EVENT_TIMEOUT);

    socket.send("hello", 2000).unwrap();
    wait(|| SEND_ENTERED.load(Ordering::Acquire));
    assert_eq!(app.event(0).unwrap().kind, EVENT_TIMEOUT);
    let sender = delayed(|| SEND_RELEASE.store(true, Ordering::Release));
    assert_eq!(app.event(2000).unwrap().kind, EVENT_IPC_READY);
    sender.join().unwrap();
    assert_eq!(socket.poll().unwrap().send, AsyncWebSocketSend::Complete(Ok(())));
    assert_eq!(socket.take_send_result(), Ok(()));

    let receiver = delayed(|| RECEIVE_ACTION.store(1, Ordering::Release));
    assert_eq!(app.event(2000).unwrap().kind, EVENT_IPC_READY);
    receiver.join().unwrap();
    assert_eq!(socket.poll().unwrap().receive_length, 4);
    let mut buffer = [0; 4];
    assert_eq!(socket.receive(&mut buffer), Ok(4));
    assert_eq!(&buffer, b"data");

    let failure = delayed(|| RECEIVE_ACTION.store(2, Ordering::Release));
    assert_eq!(app.event(2000).unwrap().kind, EVENT_IPC_READY);
    failure.join().unwrap();
    wait(|| DROP_ENTERED.load(Ordering::Acquire));
    let failed = socket.poll().unwrap();
    assert_eq!(failed.status, AsyncWebSocketStatus::Failed(Error(-9)));
    assert!(failed.worker_running);
    assert_eq!(app.event(0).unwrap().kind, EVENT_TIMEOUT);

    // Completion is independently observable after the blocked destructor.
    let finish = delayed(|| DROP_RELEASE.store(true, Ordering::Release));
    assert_eq!(app.event(2000).unwrap().kind, EVENT_IPC_READY);
    finish.join().unwrap();
    assert!(!socket.poll().unwrap().worker_running);
    socket.release().unwrap();

    // Controlled connectors report deadline expiry from their active callback.
    CONNECT_RELEASE.store(false, Ordering::Release);
    let timeout = app.async_text_websocket("wss://example.test/timeout", &[], 100).unwrap();
    assert_eq!(app.event(2000).unwrap().kind, EVENT_IPC_READY);
    assert_eq!(timeout.poll().unwrap().status, AsyncWebSocketStatus::TimedOut);
    wait(|| !timeout.poll().unwrap().worker_running);
    timeout.release().unwrap();
    if let Some(extra) = extra {
        extra.close().unwrap();
        extra.release().unwrap();
    }
}

static PROGRAMS: &[ProgrammEintrag] = &[
    ProgrammEintrag { name: "ws-wake-test", heap_kb: 128, bild_kb: 0, stapel_kb: 64, start: app_main },
];

#[test]
fn async_websocket_changes_wake_only_opted_in_owner() {
    kern::init(&kern::PC, PROGRAMS);
    assert!(native_async_websocket::enable_experimental());
    assert!(native_websocket::set_controlled_connector(connector));
    for mode in 0..=3 {
        MODE.store(mode, Ordering::Release);
        CONNECT_RELEASE.store(false, Ordering::Release);
        CONNECT_ENTERED.store(false, Ordering::Release);
        READ_ENTERED.store(0, Ordering::Release);
        RECEIVE_ACTION.store(0, Ordering::Release);
        let pid = kern::starte_name("ws-wake-test").unwrap();
        let deadline = Instant::now() + Duration::from_secs(8);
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
}
