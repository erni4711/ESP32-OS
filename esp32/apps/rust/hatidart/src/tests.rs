use super::*;
use core::ffi::c_void;
use esp32os_app::{Event, raw::Api};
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
    write_result: Option<i32>,
    event_error: Option<i32>,
    window_error: i32,
    screen: Option<(u32, u32)>,
    cleared: bool,
    writes: usize,
    events: VecDeque<u32>,
    texts: Vec<String>,
    buttons: Vec<(i32, i32, u32, u32, u32)>,
    frames: Vec<Vec<u32>>,
    logs: Vec<String>,
}

static HOST: Mutex<Option<Host>> = Mutex::new(None);
static TEST_LOCK: Mutex<()> = Mutex::new(());

unsafe fn string<'a>(pointer: *const u8, len: u32) -> &'a str {
    std::str::from_utf8(unsafe { core::slice::from_raw_parts(pointer, len as usize) }).unwrap()
}

unsafe extern "C" fn window(x: i32, y: i32, w: u32, h: u32, title: *const u8, len: u32) -> i32 {
    assert_eq!((x, y, w, h), (0, 0, 0, 0));
    assert_eq!(unsafe { string(title, len) }, "HATi Dart - 501");
    let guard = HOST.lock().unwrap();
    let host = guard.as_ref().unwrap();
    if host.window_error != 0 {
        return host.window_error;
    }
    let (width, height) = host.screen.unwrap_or((1280, 800));
    (width << 16 | height) as i32
}

unsafe extern "C" fn redraw(begin: u32) -> i32 {
    let mut guard = HOST.lock().unwrap();
    let host = guard.as_mut().unwrap();
    if begin == 1 {
        host.buttons.clear();
    } else {
        let ids = host.buttons.iter().map(|button| button.4).collect();
        host.frames.push(ids);
    }
    0
}

fn bounds(x: i32, y: i32, w: u32, h: u32) {
    let (width, height) = HOST.lock().unwrap().as_ref().unwrap().screen.unwrap_or((1280, 800));
    assert!(x >= 0 && y >= 0 && w > 0 && h > 0);
    assert!(x + w as i32 <= width as i32 && y + h as i32 <= height as i32, "{x},{y} {w}x{h}");
}

unsafe extern "C" fn rectangle(x: i32, y: i32, w: u32, h: u32, _: u32) -> i32 {
    bounds(x, y, w, h);
    let mut guard = HOST.lock().unwrap();
    let host = guard.as_mut().unwrap();
    let (width, height) = host.screen.unwrap_or((1280, 800));
    host.cleared |= (x, y, w, h) == (0, 0, width, height);
    0
}

unsafe extern "C" fn text(x: i32, y: i32, _: u32, pointer: *const u8, len: u32) -> i32 {
    bounds(x, y, len * 8, 16);
    let value = unsafe { string(pointer, len) };
    HOST.lock().unwrap().as_mut().unwrap().texts.push(value.to_owned());
    0
}

unsafe extern "C" fn host_button(x: i32, y: i32, w: u32, h: u32, id: u32, _: u32) -> i32 {
    bounds(x, y, w, h);
    assert!(w >= 38 && h >= 38, "small touch target: {id}");
    let mut guard = HOST.lock().unwrap();
    let host = guard.as_mut().unwrap();
    for &(bx, by, bw, bh, other) in &host.buttons {
        assert!(
            x >= bx + bw as i32 || bx >= x + w as i32 || y >= by + bh as i32 || by >= y + h as i32,
            "overlapping buttons {id} and {other}"
        );
    }
    host.buttons.push((x, y, w, h, id));
    0
}

unsafe extern "C" fn event(timeout: u32, output: *mut Event) -> i32 {
    assert_eq!(timeout, WAIT_FOREVER);
    let mut guard = HOST.lock().unwrap();
    let host = guard.as_mut().unwrap();
    if let Some(error) = host.event_error {
        return error;
    }
    let value = host.events.pop_front().unwrap_or(BUTTON_CLOSE);
    unsafe { output.write(Event { kind: EVENT_BUTTON, value, ..Event::default() }) };
    0
}

unsafe extern "C" fn read_file(name: *const u8, len: u32, offset: u32, buffer: *mut u8, capacity: u32) -> i32 {
    assert_eq!(unsafe { string(name, len) }, STATE_FILE);
    assert_eq!(offset, 0);
    let guard = HOST.lock().unwrap();
    let host = guard.as_ref().unwrap();
    if let Some(error) = host.read_error {
        return error;
    }
    let Some(bytes) = &host.saved else { return Error::NOT_FOUND.0 };
    let count = bytes.len().min(capacity as usize);
    unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), buffer, count) };
    count as i32
}

unsafe extern "C" fn write_file(name: *const u8, len: u32, buffer: *const u8, size: u32) -> i32 {
    assert_eq!(unsafe { string(name, len) }, STATE_FILE);
    let mut guard = HOST.lock().unwrap();
    let host = guard.as_mut().unwrap();
    host.writes += 1;
    let result = host.write_result.unwrap_or(size as i32);
    if result == size as i32 {
        host.saved = Some(unsafe { core::slice::from_raw_parts(buffer, size as usize) }.to_vec());
    }
    result
}

unsafe extern "C" fn log(pointer: *const u8, len: u32) -> i32 {
    HOST.lock().unwrap().as_mut().unwrap().logs.push(unsafe { string(pointer, len) }.to_owned());
    0
}
unsafe extern "C" fn alloc(_: u32) -> *mut c_void {
    core::ptr::null_mut()
}
unsafe extern "C" fn free(_: *mut c_void) -> i32 {
    0
}

fn launch() -> i32 {
    let api = Api {
        abi_version: esp32os_app::ABI_VERSION,
        struct_size: core::mem::size_of::<Api>() as u32,
        window,
        redraw,
        rectangle,
        text,
        button: host_button,
        event,
        file_read: read_file,
        file_write: write_file,
        alloc,
        free,
        log,
    };
    unsafe { esp32os_app_main(&api, core::ptr::null(), 0) }
}

#[test]
fn real_entry_drives_touch_game_and_restores_completed_turns() {
    let _guard = TEST_LOCK.lock().unwrap();
    *HOST.lock().unwrap() = Some(Host {
        events: [NEW_GAME, CANCEL, NEW_GAME, 206, 120, 13, 120, CORRECT, 12, 125, SUBMIT, FAIL, CLOSE].into(),
        ..Host::default()
    });
    assert_eq!(launch(), 0);
    let saved = {
        let guard = HOST.lock().unwrap();
        let host = guard.as_ref().unwrap();
        assert!(host.texts.iter().any(|text| text == "Select x1, x2 or x3 first"));
        let board = &host.frames[0];
        for id in (101..=120).chain([125, 11, 12, 13, DOUBLE_OUT, SUBMIT, CORRECT, FAIL, NEW_GAME, CLOSE]) {
            assert!(board.contains(&id), "missing touch target {id}");
        }
        assert!(host.frames.iter().any(|frame| frame.contains(&206)));
        host.saved.clone().unwrap()
    };
    let restored = Game::decode(&saved).unwrap();
    assert_eq!((restored.players, restored.current, restored.scores[0], restored.dart_count), (6, 2, 451, 0));
    *HOST.lock().unwrap() = Some(Host { saved: Some(saved), ..Host::default() });
    assert_eq!(launch(), 0);
    let guard = HOST.lock().unwrap();
    let host = guard.as_ref().unwrap();
    assert!(host.texts.iter().any(|text| text == "PLAYER 3 / 6"));
    assert!(host.texts.iter().any(|text| text == "P1: 451"));
}

#[test]
fn storage_errors_are_visible_and_unreadable_saves_are_not_overwritten() {
    let _guard = TEST_LOCK.lock().unwrap();
    for result in [-9, STATE_SIZE as i32 - 1] {
        *HOST.lock().unwrap() =
            Some(Host { write_result: Some(result), events: [120, CLOSE].into(), ..Host::default() });
        assert_eq!(launch(), 0);
        let guard = HOST.lock().unwrap();
        let host = guard.as_ref().unwrap();
        assert!(host.texts.iter().any(|text| text.contains("Autosave failed")));
        assert!(!host.logs.is_empty());
    }
    for (saved, read_error) in
        [(Some(vec![0; STATE_SIZE - 1]), None), (Some(vec![0; STATE_SIZE + 1]), None), (None, Some(-9))]
    {
        *HOST.lock().unwrap() =
            Some(Host { saved: saved.clone(), read_error, events: [120, CLOSE].into(), ..Host::default() });
        assert_eq!(launch(), 0);
        let guard = HOST.lock().unwrap();
        let host = guard.as_ref().unwrap();
        assert_eq!(host.saved, saved);
        assert_eq!(host.writes, 0);
        assert!(host.texts.iter().any(|text| text.contains("could not be loaded")));
    }
    *HOST.lock().unwrap() =
        Some(Host { saved: Some(vec![0; 2]), events: [NEW_GAME, 201, CLOSE].into(), ..Host::default() });
    assert_eq!(launch(), 0);
    let guard = HOST.lock().unwrap();
    assert!(Game::decode(guard.as_ref().unwrap().saved.as_ref().unwrap()).is_some());
}

#[test]
fn host_drawing_and_event_failures_reach_the_loader() {
    let _guard = TEST_LOCK.lock().unwrap();
    *HOST.lock().unwrap() = Some(Host { window_error: -30, ..Host::default() });
    assert_eq!(launch(), -30);
    *HOST.lock().unwrap() = Some(Host { event_error: Some(-9), ..Host::default() });
    assert_eq!(launch(), -9);
}

#[test]
fn fullscreen_covers_display_and_scales_touch_targets_in_both_orientations() {
    let _guard = TEST_LOCK.lock().unwrap();
    for screen in [(1280, 800), (720, 1280), (690, 668)] {
        *HOST.lock().unwrap() =
            Some(Host { screen: Some(screen), events: [NEW_GAME, CANCEL, CLOSE].into(), ..Host::default() });
        assert_eq!(launch(), 0);
        let guard = HOST.lock().unwrap();
        let host = guard.as_ref().unwrap();
        assert!(host.cleared, "fullscreen background must cover the entire display");
        assert!(host.frames.iter().any(|frame| frame.contains(&CLOSE)));
        assert!(host.frames.iter().any(|frame| frame.contains(&CANCEL)));
    }
    *HOST.lock().unwrap() = Some(Host { screen: Some((800, 480)), ..Host::default() });
    assert_eq!(launch(), Error::INVALID.0);
    assert!(HOST.lock().unwrap().as_ref().unwrap().logs.iter().any(|text| text.contains("690 x 668")));
}
