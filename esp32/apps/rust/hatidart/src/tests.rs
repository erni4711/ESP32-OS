use super::*;
use core::ffi::c_void;
use esp32os_app::{IPC_EVENT, IPC_REPLY, raw};
use esp32os_lvgl_protocol::{self as wire, Request, ServiceEvent};
use std::{collections::VecDeque, sync::Mutex};

#[test]
fn six_players_correction_miss_and_completed_visits_survive_restore() {
    let mut game = Game::default();
    game.apply(Action::NewGame(6)).unwrap();
    assert!(game.apply(Action::Hit(20)).is_err());
    for player in 0..6 {
        assert_eq!(game.current, player);
        for _ in 0..3 {
            game.apply(Action::Multiplier(3)).unwrap();
            game.apply(Action::Hit(20)).unwrap();
        }
        assert!(game.apply(Action::Hit(1)).is_err());
        game.apply(Action::Correct).unwrap();
        game.apply(Action::Submit).unwrap();
        assert_eq!(game.scores[player as usize], 381);
        assert_eq!(game.dart_count, 0);
        assert_eq!(Game::decode(&game.encode()), Some(game.clone()));
    }
    game.apply(Action::Hit(20)).unwrap();
    game.apply(Action::Miss).unwrap();
    assert_eq!((game.current, game.multiplier, game.dart_count), (1, 1, 0));
    assert_eq!(game.scores, [381; 6]);
    game.apply(Action::NewGame(1)).unwrap();
    assert_eq!(game.scores, [501; 6]);
    assert!(game.double_out);
}

#[test]
fn double_out_busts_bull_checkout_and_straight_out() {
    for (score, hits) in [(40, &[20, 20][..]), (19, &[20][..]), (21, &[20][..])] {
        let mut game = Game::default();
        game.scores[0] = score;
        for &hit in hits {
            game.apply(Action::Hit(hit)).unwrap();
        }
        assert_eq!(game.apply(Action::Submit), Ok("Bust - visit not counted"));
        assert_eq!(game.scores[0], score);
        assert_eq!(game.dart_count, 0);
        assert_eq!(Game::decode(&game.encode()), Some(game.clone()));
    }
    let mut game = Game::default();
    game.scores[0] = 50;
    game.apply(Action::Multiplier(3)).unwrap();
    assert!(game.apply(Action::Hit(25)).is_err());
    assert_eq!(game.dart_count, 0);
    game.apply(Action::Multiplier(2)).unwrap();
    game.apply(Action::Hit(25)).unwrap();
    assert_eq!(game.multiplier, 1);
    assert!(game.darts[0].double);
    game.apply(Action::Submit).unwrap();
    assert!(game.over);
    assert_eq!(game.scores[0], 0);
    assert_eq!(Game::decode(&game.encode()), Some(game.clone()));
    assert!(game.apply(Action::Hit(20)).is_err());
    assert!(game.apply(Action::Miss).is_err());

    let mut game = Game::default();
    game.scores[0] = 2;
    game.apply(Action::DoubleOut).unwrap();
    for remaining in [1, 0] {
        game.apply(Action::Hit(1)).unwrap();
        game.apply(Action::Submit).unwrap();
        assert_eq!(game.scores[0], remaining);
    }
    assert!(game.over);
}

#[test]
fn saved_visits_validate_version_bounds_flags_and_real_dart_scores() {
    let mut game = Game::default();
    game.apply(Action::Multiplier(2)).unwrap();
    game.apply(Action::Hit(25)).unwrap();
    game.apply(Action::Multiplier(3)).unwrap();
    game.apply(Action::Hit(20)).unwrap();
    let bytes = game.encode();
    assert_eq!(Game::decode(&bytes), Some(game.clone()));
    for (index, value) in [
        (0, b'X'),
        (4, 0),
        (4, 7),
        (5, 1),
        (6, 4),
        (7, 4),
        (8, 2),
        (9, 2),
        (9, 1),
        (10, 0xFF),
        (12, 0),
        (22, 59),
        (23, 2),
        (24, 59),
        (26, 1),
    ] {
        let mut invalid = bytes;
        invalid[index] = value;
        assert_eq!(Game::decode(&invalid), None, "index {index}, value {value}");
    }
    assert_eq!(Game::decode(&bytes[..STATE_SIZE - 1]), None);
    let mut oversized = bytes.to_vec();
    oversized.push(0);
    assert_eq!(Game::decode(&oversized), None);
    game.apply(Action::Correct).unwrap();
    assert_eq!(Game::decode(&game.encode()), Some(game));
}

#[derive(Default)]
struct Host {
    saved: Option<Vec<u8>>,
    read_error: Option<i32>,
    writes: usize,
    events: VecDeque<ServiceEvent>,
    replies: VecDeque<(raw::IpcMessage, Vec<u8>)>,
    opened: bool,
    closed: bool,
    published: bool,
    updates: Vec<([u16; 6], u8, bool, String)>,
}

static HOST: Mutex<Option<Host>> = Mutex::new(None);
static TEST_LOCK: Mutex<()> = Mutex::new(());
const PEER: u32 = 7;

unsafe extern "C" fn window(_: i32, _: i32, _: u32, _: u32, _: *const u8, _: u32) -> i32 {
    panic!("native window used")
}
unsafe extern "C" fn redraw(_: u32) -> i32 {
    panic!("native drawing used")
}
unsafe extern "C" fn rectangle(_: i32, _: i32, _: u32, _: u32, _: u32) -> i32 {
    panic!("native drawing used")
}
unsafe extern "C" fn text(_: i32, _: i32, _: u32, _: *const u8, _: u32) -> i32 {
    panic!("native drawing used")
}
unsafe extern "C" fn button(_: i32, _: i32, _: u32, _: u32, _: u32, _: u32) -> i32 {
    panic!("native drawing used")
}
unsafe extern "C" fn event(_: u32, _: *mut raw::Event) -> i32 {
    panic!("native event used")
}
unsafe extern "C" fn alloc(_: u32) -> *mut c_void {
    core::ptr::null_mut()
}
unsafe extern "C" fn free(_: *mut c_void) -> i32 {
    0
}
unsafe extern "C" fn log(_: *const u8, _: u32) -> i32 {
    0
}
unsafe extern "C" fn font_load(_: *const u8, _: u32, _: *mut *mut c_void) -> i32 {
    Error::UNSUPPORTED.0
}
unsafe extern "C" fn font_draw(_: *const c_void, _: i32, _: i32, _: u32, _: *const u8, _: u32) -> i32 {
    Error::UNSUPPORTED.0
}
unsafe extern "C" fn font_free(_: *mut c_void) {}

unsafe extern "C" fn read_file(_: *const u8, _: u32, offset: u32, data: *mut u8, capacity: u32) -> i32 {
    let host = HOST.lock().unwrap();
    let host = host.as_ref().unwrap();
    if let Some(error) = host.read_error {
        return error;
    }
    let Some(saved) = &host.saved else { return Error::NOT_FOUND.0 };
    assert_eq!(offset, 0);
    let count = saved.len().min(capacity as usize);
    unsafe { core::ptr::copy_nonoverlapping(saved.as_ptr(), data, count) };
    count as i32
}

unsafe extern "C" fn write_file(_: *const u8, _: u32, data: *const u8, len: u32) -> i32 {
    let mut guard = HOST.lock().unwrap();
    let host = guard.as_mut().unwrap();
    host.saved = Some(unsafe { core::slice::from_raw_parts(data, len as usize) }.to_vec());
    host.writes += 1;
    len as i32
}

unsafe extern "C" fn publish(_: *const u8, _: u32, _: u32) -> i32 {
    HOST.lock().unwrap().as_mut().unwrap().published = true;
    0
}
unsafe extern "C" fn unpublish() -> i32 {
    HOST.lock().unwrap().as_mut().unwrap().published = false;
    0
}
unsafe extern "C" fn discover(_: *const u8, _: u32, _: u32, peer: *mut u32) -> i32 {
    unsafe { peer.write(PEER) };
    0
}
unsafe extern "C" fn watch(_: u32) -> i32 {
    0
}
unsafe extern "C" fn wake() -> i32 {
    0
}
unsafe extern "C" fn wait(_: u32) -> i32 {
    1
}
unsafe extern "C" fn unused_reply(_: u32, _: u32, _: *const u8, _: u32) -> i32 {
    Error::UNSUPPORTED.0
}
unsafe extern "C" fn unused_event(_: u32, _: *const u8, _: u32) -> i32 {
    Error::UNSUPPORTED.0
}
unsafe extern "C" fn cancel(_: u32) -> i32 {
    0
}

unsafe extern "C" fn request(peer: u32, id: u32, _: u32, data: *const u8, len: u32) -> i32 {
    assert_eq!(peer, PEER);
    let request = wire::decode_request(unsafe { core::slice::from_raw_parts(data, len as usize) }).unwrap();
    let mut guard = HOST.lock().unwrap();
    let host = guard.as_mut().unwrap();
    match request {
        Request::OpenDart { title } => {
            assert_eq!(title, "HATi Dart - 501");
            host.opened = true;
        }
        Request::UpdateDart(state) => {
            host.updates.push((state.scores, state.current, state.choosing, state.warning.into()))
        }
        Request::Close => host.closed = true,
        _ => panic!("unexpected Dart request"),
    }
    let mut bytes = [0; 4];
    let reply = wire::encode_reply(&mut bytes, 0).unwrap().to_vec();
    host.replies.push_back((raw::IpcMessage { kind: IPC_REPLY, peer, request_id: id, status: 0, length: 4 }, reply));
    0
}

unsafe extern "C" fn receive(message: *mut raw::IpcMessage, data: *mut u8, capacity: u32) -> i32 {
    let mut guard = HOST.lock().unwrap();
    let host = guard.as_mut().unwrap();
    let (header, bytes) = if let Some(reply) = host.replies.pop_front() {
        reply
    } else {
        let event = host.events.pop_front().expect("missing scripted event");
        let mut bytes = [0; 5];
        let bytes = wire::encode_event(&mut bytes, event).unwrap().to_vec();
        (raw::IpcMessage { kind: IPC_EVENT, peer: PEER, request_id: 0, status: 0, length: bytes.len() as u32 }, bytes)
    };
    assert!(bytes.len() <= capacity as usize);
    unsafe {
        message.write(header);
        core::ptr::copy_nonoverlapping(bytes.as_ptr(), data, bytes.len());
    }
    0
}

static IPC: raw::IpcV4 = raw::IpcV4 {
    base: raw::IpcV3 {
        base: raw::IpcV2 {
            base: raw::IpcV1 {
                version: 4,
                struct_size: core::mem::size_of::<raw::IpcV4>() as u32,
                publish,
                unpublish,
                discover,
                request,
                reply: unused_reply,
                event: unused_event,
                receive,
                cancel,
            },
            watch,
            unwatch: watch,
        },
        enable_event_wake: wake,
    },
    wait_ready: wait,
};

unsafe extern "C" fn get_interface(id: u32, version: u32, output: *mut *const c_void) -> i32 {
    if id != esp32os_app::CAP_IPC || version != 4 {
        return Error::UNSUPPORTED.0;
    }
    unsafe { output.write(core::ptr::from_ref(&IPC).cast()) };
    0
}

fn launch() -> i32 {
    let api = raw::DiscoveryExtension {
        font: raw::FontExtension {
            base: raw::Api {
                abi_version: esp32os_app::ABI_VERSION,
                struct_size: core::mem::size_of::<raw::DiscoveryExtension>() as u32,
                window,
                redraw,
                rectangle,
                text,
                button,
                event,
                file_read: read_file,
                file_write: write_file,
                alloc,
                free,
                log,
            },
            font_load,
            font_draw,
            font_free,
        },
        get_interface,
    };
    unsafe { esp32os_app_main(&api.font.base, core::ptr::null(), 0) }
}

#[test]
fn entry_uses_shared_lvgl_and_preserves_saved_game() {
    let _guard = TEST_LOCK.lock().unwrap();
    *HOST.lock().unwrap() = Some(Host {
        events: [24, 206, 120, 13, 120, 22, 12, 125, 21, 23, 25].into_iter().map(ServiceEvent::Click).collect(),
        ..Host::default()
    });
    assert_eq!(launch(), 0);
    let saved = {
        let host = HOST.lock().unwrap();
        let host = host.as_ref().unwrap();
        assert!(host.opened && host.closed && !host.published);
        assert!(host.updates.iter().any(|update| update.2));
        host.saved.clone().unwrap()
    };
    let game = Game::decode(&saved).unwrap();
    assert_eq!((game.players, game.current, game.scores[0]), (6, 2, 451));
    *HOST.lock().unwrap() = Some(Host { saved: Some(saved), events: [ServiceEvent::Closed].into(), ..Host::default() });
    assert_eq!(launch(), 0);
    let host = HOST.lock().unwrap();
    let host = host.as_ref().unwrap();
    assert_eq!((host.updates[0].0[0], host.updates[0].1), (451, 2));
    assert!(!host.published);
}

#[test]
fn invalid_save_is_not_overwritten_until_new_game() {
    let _guard = TEST_LOCK.lock().unwrap();
    *HOST.lock().unwrap() = Some(Host {
        read_error: Some(Error::IO.0),
        events: [ServiceEvent::Click(120), ServiceEvent::Click(CLOSE)].into(),
        ..Host::default()
    });
    assert_eq!(launch(), 0);
    {
        let host = HOST.lock().unwrap();
        let host = host.as_ref().unwrap();
        assert_eq!(host.writes, 0);
        assert!(host.updates.iter().any(|update| update.3.contains("Save unavailable")));
    }
    *HOST.lock().unwrap() = Some(Host {
        read_error: Some(Error::IO.0),
        events: [ServiceEvent::Click(NEW_GAME), ServiceEvent::Click(202), ServiceEvent::Closed].into(),
        ..Host::default()
    });
    assert_eq!(launch(), 0);
    let host = HOST.lock().unwrap();
    let host = host.as_ref().unwrap();
    assert_eq!(host.writes, 1);
    assert_eq!(Game::decode(host.saved.as_ref().unwrap()).unwrap().players, 2);
    assert!(!host.closed && !host.published);
}
