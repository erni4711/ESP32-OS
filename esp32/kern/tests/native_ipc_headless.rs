use esp32os_app::{App, Error, EVENT_REDRAW, IPC_EVENT, IPC_FAILURE, IPC_PEER_EXIT, WAIT_FOREVER};
use kern::{Ende, KernAlloc, ProgrammEintrag, native};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

#[global_allocator]
static ALLOCATOR: KernAlloc = KernAlloc;
static PHASE: AtomicU32 = AtomicU32::new(0);

fn app() -> App<'static> {
    unsafe { App::from_raw(core::ptr::addr_of!(native::API).cast()).unwrap() }
}

fn wait_phase(phase: u32) {
    let start = Instant::now();
    while PHASE.load(Ordering::SeqCst) < phase {
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn sender() {
    let app = app();
    let ipc = app.ipc().unwrap();
    ipc.publish("headless-sender", 1).unwrap();
    PHASE.store(1, Ordering::SeqCst);
    wait_phase(2);
    let peer = ipc.discover("headless-client", 1).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    ipc.event(peer, b"one").unwrap();
    ipc.event(peer, b"two").unwrap();
    PHASE.store(3, Ordering::SeqCst);
    wait_phase(4);
}

fn client() {
    let app = app();
    // The undrawn initial redraw remains present throughout this test.
    assert_eq!(app.event(0).unwrap().kind, EVENT_REDRAW);
    assert_eq!(app.ipc().unwrap().wait_ready(0), Err(Error::UNSUPPORTED));
    assert_eq!(app.ipc_with_peer_watch().unwrap().wait_ready(0), Err(Error::UNSUPPORTED));
    assert_eq!(app.ipc_with_event_wake().unwrap().wait_ready(0), Err(Error::UNSUPPORTED));
    let ipc = app.ipc_with_headless_wait().unwrap();
    assert_eq!(ipc.wait_ready(0), Err(Error::NO_PEER));
    ipc.publish("headless-client", 1).unwrap();
    assert_eq!(ipc.wait_ready(0), Err(Error::INVALID));
    ipc.enable_event_wake().unwrap();
    let peer = ipc.discover("headless-sender", 1).unwrap();
    ipc.watch_peer(peer).unwrap();
    let start = Instant::now();
    assert_eq!(ipc.wait_ready(50), Ok(false));
    assert!(start.elapsed() >= Duration::from_millis(30), "redraw caused a busy wait");
    assert_eq!(app.event(0).unwrap().kind, EVENT_REDRAW);

    PHASE.store(2, Ordering::SeqCst);
    assert_eq!(ipc.wait_ready(WAIT_FOREVER), Ok(true));
    wait_phase(3);
    let mut buffer = [0; 8];
    assert_eq!(ipc.receive(&mut buffer).unwrap().kind, IPC_EVENT);
    assert_eq!(ipc.wait_ready(0), Ok(true));
    assert_eq!(ipc.receive(&mut buffer).unwrap().kind, IPC_EVENT);
    assert_eq!(ipc.wait_ready(0), Ok(false));
    assert_eq!(app.event(0).unwrap().kind, EVENT_REDRAW);

    ipc.request(peer, 1, 3000, b"").unwrap();
    PHASE.store(4, Ordering::SeqCst);
    assert_eq!(ipc.wait_ready(2000), Ok(true));
    assert_eq!(ipc.receive(&mut buffer).unwrap().kind, IPC_FAILURE);
    assert_eq!(ipc.wait_ready(0), Ok(true));
    assert_eq!(ipc.receive(&mut buffer).unwrap().kind, IPC_PEER_EXIT);
    assert_eq!(ipc.wait_ready(0), Ok(false));
    assert_eq!(app.event(0).unwrap().kind, EVENT_REDRAW);
    ipc.unpublish().unwrap();
    assert_eq!(ipc.wait_ready(0), Err(Error::NO_PEER));
}

static PROGRAMS: &[ProgrammEintrag] = &[
    ProgrammEintrag { name: "headless-sender", heap_kb: 128, bild_kb: 0, stapel_kb: 64, start: sender },
    ProgrammEintrag { name: "headless-client", heap_kb: 128, bild_kb: 0, stapel_kb: 64, start: client },
];

#[test]
fn headless_wait_ignores_persistent_redraw_and_preserves_old_interfaces() {
    kern::init(&kern::PC, PROGRAMS);
    let sender = kern::starte_name("headless-sender").unwrap();
    wait_phase(1);
    let client = kern::starte_name("headless-client").unwrap();
    let start = Instant::now();
    loop {
        kern::aufraeumen();
        if let (Some(sender), Some(client)) = (kern::ende_von(sender), kern::ende_von(client)) {
            assert_eq!(sender, Ende::Normal);
            assert_eq!(client, Ende::Normal);
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(8));
        std::thread::sleep(Duration::from_millis(2));
    }
}
