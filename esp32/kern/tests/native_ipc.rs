use kern::{Ende, KernAlloc, ProgrammEintrag, native};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

#[global_allocator]
static ALLOCATOR: KernAlloc = KernAlloc;

static READY: AtomicBool = AtomicBool::new(false);
static SECOND_RECEIVED: AtomicBool = AtomicBool::new(false);
static SERVER_MODE: AtomicU32 = AtomicU32::new(0);

fn ipc() -> &'static native::IpcInterface {
    let mut pointer = core::ptr::null();
    assert_eq!(unsafe { (native::API.get_interface)(native::CAP_IPC, 1, &mut pointer) }, 0);
    assert!(!pointer.is_null());
    unsafe { &*pointer.cast::<native::IpcInterface>() }
}

fn receive(ipc: &native::IpcInterface) -> (native::IpcMessage, [u8; 16]) {
    let start = Instant::now();
    let mut bytes = [0; 16];
    loop {
        let mut info = native::IpcMessage::default();
        let result = unsafe { (ipc.receive)(&mut info, bytes.as_mut_ptr(), bytes.len() as u32) };
        if result == 0 { return (info, bytes); }
        assert_eq!(result, -40);
        assert!(start.elapsed() < Duration::from_secs(5), "IPC receive timed out");
        kern::pruefe_ende();
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn server() {
    let ipc = ipc();
    assert_eq!(unsafe { (ipc.publish)(b"server".as_ptr(), 6, 1) }, 0);
    READY.store(true, Ordering::SeqCst);
    let (first, bytes) = receive(ipc);
    assert_eq!((first.kind, first.request_id, &bytes[..4]), (1, 1, b"ping".as_slice()));
    assert_eq!(unsafe { (ipc.reply)(first.peer, first.request_id, b"pong".as_ptr(), 4) }, 0);
    let (second, _) = receive(ipc);
    assert_eq!((second.kind, second.request_id), (1, 2));
    SECOND_RECEIVED.store(true, Ordering::SeqCst);
    match SERVER_MODE.load(Ordering::SeqCst) {
        1 => panic!("intentional IPC peer crash"),
        2 => loop {
            kern::pruefe_ende();
            std::thread::sleep(Duration::from_millis(2));
        },
        _ => {}
    }
}

fn client() {
    let ipc = ipc();
    let mut table = core::ptr::null();
    assert_eq!(unsafe { (native::API.get_interface)(native::CAP_IPC, 2, &mut table) }, 0);
    assert!(!table.is_null());
    let watching = unsafe { &*table.cast::<native::IpcInterfaceV2>() };
    assert_eq!(watching.base.version, 2);
    assert_eq!(unsafe { (ipc.publish)(b"client".as_ptr(), 6, 1) }, 0);
    let mut peer = 0;
    assert_eq!(unsafe { (ipc.discover)(b"server".as_ptr(), 6, 2, &mut peer) }, -34);
    assert_eq!(peer, 0);
    assert_eq!(unsafe { (ipc.discover)(b"server".as_ptr(), 6, 1, &mut peer) }, 0);
    assert_eq!((watching.watch)(peer), 0);
    assert_eq!(unsafe { (ipc.request)(peer, 1, 3000, b"ping".as_ptr(), 4) }, 0);
    let (reply, bytes) = receive(ipc);
    assert_eq!((reply.kind, reply.request_id, &bytes[..4]), (2, 1, b"pong".as_slice()));
    assert_eq!(unsafe { (ipc.request)(peer, 2, 3000, core::ptr::null(), 0) }, 0);
    let (failure, _) = receive(ipc);
    assert_eq!((failure.kind, failure.request_id, failure.status), (4, 2, -39));
    let (exit, _) = receive(ipc);
    assert_eq!((exit.kind, exit.peer, exit.request_id, exit.status, exit.length), (5, peer, 0, -39, 0));
    assert_eq!((watching.unwatch)(peer), -36);
    assert_eq!((ipc.unpublish)(), 0);
    assert_eq!((ipc.unpublish)(), -36);
}

static PROGRAMS: &[ProgrammEintrag] = &[
    ProgrammEintrag { name: "ipc-server", heap_kb: 128, bild_kb: 0, stapel_kb: 64, start: server },
    ProgrammEintrag { name: "ipc-client", heap_kb: 128, bild_kb: 0, stapel_kb: 64, start: client },
];

#[test]
fn named_ipc_survives_repeated_peer_exit_and_reclaims_resources() {
    kern::init(&kern::PC, PROGRAMS);
    for mode in 0..3 {
        READY.store(false, Ordering::SeqCst);
        SECOND_RECEIVED.store(false, Ordering::SeqCst);
        SERVER_MODE.store(mode, Ordering::SeqCst);
        let server = kern::starte_name("ipc-server").unwrap();
        let started = Instant::now();
        while !READY.load(Ordering::SeqCst) {
            assert!(started.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(2));
        }
        let client = kern::starte_name("ipc-client").unwrap();
        let mut stopped = false;
        loop {
            if mode == 2 && !stopped && SECOND_RECEIVED.load(Ordering::SeqCst) {
                assert!(matches!(kern::zwangsbeenden(server, 500), kern::Zwang::Beendet));
                stopped = true;
            }
            kern::aufraeumen();
            if let (Some(server_end), Some(client_end)) = (kern::ende_von(server), kern::ende_von(client)) {
                match mode {
                    0 => assert_eq!(server_end, Ende::Normal),
                    1 => assert!(matches!(server_end, Ende::Absturz(_))),
                    2 => assert_eq!(server_end, Ende::Beendet),
                    _ => unreachable!(),
                }
                assert_eq!(client_end, Ende::Normal);
                break;
            }
            assert!(started.elapsed() < Duration::from_secs(8));
            std::thread::sleep(Duration::from_millis(2));
        }
        kern::aufraeumen();
    }
}
