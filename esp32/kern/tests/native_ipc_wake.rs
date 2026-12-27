use esp32os_app::{App, Error, EVENT_IPC_READY, EVENT_TIMEOUT, IPC_EVENT, IPC_FAILURE, IPC_PEER_EXIT};
use kern::{Ende, KernAlloc, ProgrammEintrag, native};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

#[global_allocator]
static ALLOCATOR: KernAlloc = KernAlloc;

static PHASE: AtomicU32 = AtomicU32::new(0);

fn app() -> App<'static> {
    unsafe { App::from_raw(core::ptr::addr_of!(native::API).cast()).unwrap() }
}

fn wait_phase(value: u32) {
    let start = Instant::now();
    while PHASE.load(Ordering::SeqCst) < value {
        assert!(start.elapsed() < Duration::from_secs(5), "phase {value}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn sender() {
    kern::sys::maske(0);
    let app = app();
    let ipc = app.ipc().unwrap();
    assert_eq!(ipc.enable_event_wake(), Err(Error::UNSUPPORTED));
    ipc.publish("wake-sender", 1).unwrap();
    PHASE.store(1, Ordering::SeqCst);
    wait_phase(2);
    let peer = ipc.discover("wake-client", 1).unwrap();
    ipc.event(peer, b"already").unwrap();
    PHASE.store(3, Ordering::SeqCst);
    wait_phase(4);
    // Let the client enter its event wait before enqueueing.
    std::thread::sleep(Duration::from_millis(100));
    ipc.event(peer, b"one").unwrap();
    ipc.event(peer, b"two").unwrap();
    PHASE.store(5, Ordering::SeqCst);
    wait_phase(6);
    // The other endpoint opted in, but this v1 endpoint did not.
    assert_eq!(app.event(0).unwrap().kind, EVENT_TIMEOUT);
    // Remain alive while the client tests request timeout.
    wait_phase(7);
    std::thread::sleep(Duration::from_millis(100));
}

fn client() {
    kern::sys::maske(0);
    let app = app();
    let ipc = app.ipc_with_event_wake().unwrap();
    assert_eq!(ipc.enable_event_wake(), Err(Error::NO_PEER));
    ipc.publish("wake-client", 1).unwrap();
    let peer = ipc.discover("wake-sender", 1).unwrap();
    ipc.watch_peer(peer).unwrap();
    PHASE.store(2, Ordering::SeqCst);
    wait_phase(3);

    // A v3 table alone is not an opt-in, even with a message queued.
    assert_eq!(app.event(0).unwrap().kind, EVENT_TIMEOUT);
    ipc.enable_event_wake().unwrap();
    ipc.enable_event_wake().unwrap();
    assert_eq!(app.event(0).unwrap().kind, EVENT_IPC_READY);
    assert_eq!(app.event(0).unwrap().kind, EVENT_IPC_READY);
    let mut buffer = [0; 32];
    assert_eq!(ipc.receive(&mut buffer).unwrap().kind, IPC_EVENT);
    assert_eq!(&buffer[..7], b"already");
    assert_eq!(app.event(0).unwrap().kind, EVENT_TIMEOUT);

    PHASE.store(4, Ordering::SeqCst);
    assert_eq!(app.event(2000).unwrap().kind, EVENT_IPC_READY);
    wait_phase(5);
    assert_eq!(ipc.receive(&mut buffer).unwrap().kind, IPC_EVENT);
    assert_eq!(app.event(0).unwrap().kind, EVENT_IPC_READY);
    assert_eq!(ipc.receive(&mut buffer).unwrap().kind, IPC_EVENT);
    assert_eq!(app.event(0).unwrap().kind, EVENT_TIMEOUT);

    ipc.request(peer, 1, 100, b"").unwrap();
    PHASE.store(6, Ordering::SeqCst);
    assert_eq!(app.event(2000).unwrap().kind, EVENT_IPC_READY);
    let timeout = ipc.receive(&mut buffer).unwrap();
    assert_eq!((timeout.kind, timeout.status), (IPC_FAILURE, -38));
    assert_eq!(app.event(0).unwrap().kind, EVENT_TIMEOUT);

    ipc.request(peer, 2, 3000, b"").unwrap();
    PHASE.store(7, Ordering::SeqCst);
    assert_eq!(app.event(2000).unwrap().kind, EVENT_IPC_READY);
    let failure = ipc.receive(&mut buffer).unwrap();
    assert_eq!((failure.kind, failure.status), (IPC_FAILURE, -39));
    assert_eq!(app.event(0).unwrap().kind, EVENT_IPC_READY);
    assert_eq!(ipc.receive(&mut buffer).unwrap().kind, IPC_PEER_EXIT);
    assert_eq!(app.event(0).unwrap().kind, EVENT_TIMEOUT);
    ipc.unpublish().unwrap();
    ipc.publish("wake-client-again", 1).unwrap();
    assert_eq!(app.event(0).unwrap().kind, EVENT_TIMEOUT);
}

static PROGRAMS: &[ProgrammEintrag] = &[
    ProgrammEintrag { name: "wake-sender", heap_kb: 128, bild_kb: 0, stapel_kb: 64, start: sender },
    ProgrammEintrag { name: "wake-client", heap_kb: 128, bild_kb: 0, stapel_kb: 64, start: client },
];

#[test]
fn opt_in_readiness_wakes_and_tracks_process_owned_messages() {
    kern::init(&kern::PC, PROGRAMS);
    let sender = kern::starte_name("wake-sender").unwrap();
    wait_phase(1);
    let client = kern::starte_name("wake-client").unwrap();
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
