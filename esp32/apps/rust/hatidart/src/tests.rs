use super::*;
use core::ffi::c_void;
use esp32os_app::{Event, raw::{self, Api}};
use std::{collections::{HashSet, VecDeque}, sync::Mutex};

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
    partial: bool,
    partial_begins: usize,
    full_clears: usize,
    window_calls: usize,
    board_draws: usize,
    fonts: bool,
    font_texts: Vec<String>,
    font_positions: Vec<(i32, i32, String)>,
    rgb: bool,
    rgb_error: Option<i32>,
    rgb_calls: usize,
    rgb_colors: HashSet<u16>,
    circle_colors: HashSet<u16>,
    capture_rgb: bool,
    rgb_image: Vec<u16>,
    rgb_frames: Vec<Vec<u16>>,
    rgb_pixels: usize,
    frame_pixels: Vec<usize>,
}

static HOST: Mutex<Option<Host>> = Mutex::new(None);
static TEST_LOCK: Mutex<()> = Mutex::new(());

unsafe fn string<'a>(pointer: *const u8, len: u32) -> &'a str {
    std::str::from_utf8(unsafe { core::slice::from_raw_parts(pointer, len as usize) }).unwrap()
}

unsafe extern "C" fn window(x: i32, y: i32, w: u32, h: u32, title: *const u8, len: u32) -> i32 {
    assert_eq!((x, y, w, h), (0, 0, 0, 0));
    assert_eq!(unsafe { string(title, len) }, "HATi Dart - 501");
    let mut guard = HOST.lock().unwrap();
    let host = guard.as_mut().unwrap();
    host.window_calls += 1;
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
        if host.capture_rgb {
            host.rgb_frames.push(host.rgb_image.clone());
            host.frame_pixels.push(host.rgb_pixels);
            host.rgb_pixels = 0;
        }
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
    if (x, y, w, h) == (0, 0, width, height) { host.full_clears += 1; }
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
    if id == 120 { host.board_draws += 1; }
    if host.buttons.contains(&(x, y, w, h, id)) {
        return 0;
    }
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

unsafe extern "C" fn font_load(name: *const u8, len: u32, output: *mut *mut c_void) -> i32 {
    if !HOST.lock().unwrap().as_ref().unwrap().fonts { return Error::UNSUPPORTED.0; }
    let handle = match unsafe { string(name, len) } {
        "inter-40.hbf" => 1,
        "inter-28.hbf" => 2,
        "inter-20.hbf" => 3,
        _ => return Error::NOT_FOUND.0,
    };
    unsafe { output.write(handle as *mut c_void) };
    0
}
unsafe extern "C" fn font_draw(_: *const c_void, _: i32, _: i32, _: u32, _: *const u8, _: u32) -> i32 { Error::UNSUPPORTED.0 }
unsafe extern "C" fn font_free(_: *mut c_void) {}
unsafe extern "C" fn font_info(font: *const c_void, output: *mut raw::FontInfo) -> i32 {
    let (size, height) = match font as usize { 1 => (40, 50), 2 => (28, 35), _ => (20, 25) };
    unsafe { output.write(raw::FontInfo { size, height, format: 2 }) };
    0
}
unsafe extern "C" fn font_measure(font: *const c_void, _: *const u8, len: u32) -> i32 {
    len as i32 * match font as usize { 1 => 20, 2 => 14, _ => 10 }
}
unsafe extern "C" fn font_draw_clipped(_: *const c_void, x: i32, y: i32, _: u32, text: *const u8, len: u32,
                                        clip_x: i32, clip_y: i32, clip_w: u32, clip_h: u32) -> i32 {
    bounds(clip_x, clip_y, clip_w, clip_h);
    let mut guard = HOST.lock().unwrap();
    let host = guard.as_mut().unwrap();
    let text = unsafe { string(text, len) }.to_owned();
    host.font_texts.push(text.clone());
    host.font_positions.push((x, y, text));
    len as i32
}
static FONT_METRICS: raw::FontMetricsV1 = raw::FontMetricsV1 {
    version: 1, struct_size: core::mem::size_of::<raw::FontMetricsV1>() as u32,
    measure: font_measure, draw_clipped: font_draw_clipped, info: font_info,
};
unsafe extern "C" fn partial_begin() -> i32 {
    HOST.lock().unwrap().as_mut().unwrap().partial_begins += 1;
    0
}
static PARTIAL: raw::PartialRedrawV1 = raw::PartialRedrawV1 {
    version: 1, struct_size: core::mem::size_of::<raw::PartialRedrawV1>() as u32, begin: partial_begin,
};
unsafe extern "C" fn draw_rgb565(x: i32, y: i32, width: u32, height: u32, data: *const u8, len: u32) -> i32 {
    bounds(x, y, width, height);
    assert_eq!(len, width * height * 2);
    assert!(len <= 64 * 1024);
    let mut guard = HOST.lock().unwrap();
    let host = guard.as_mut().unwrap();
    if let Some(error) = host.rgb_error { return error; }
    host.rgb_calls += 1;
    host.rgb_pixels += (width * height) as usize;
    let (screen_width, screen_height) = host.screen.unwrap_or((1280, 800));
    if host.capture_rgb && host.rgb_image.is_empty() {
        host.rgb_image.resize((screen_width * screen_height) as usize, 0);
    }
    for (index, pair) in unsafe { core::slice::from_raw_parts(data, len as usize) }.chunks_exact(2).enumerate() {
        let pixel = u16::from_le_bytes([pair[0], pair[1]]);
        host.rgb_colors.insert(pixel);
        if width < 100 { host.circle_colors.insert(pixel); }
        if host.capture_rgb {
            let px = x as usize + index % width as usize;
            let py = y as usize + index / width as usize;
            host.rgb_image[py * screen_width as usize + px] = pixel;
        }
    }
    0
}
static RGB565: raw::Rgb565V1 = raw::Rgb565V1 {
    version: 1, struct_size: core::mem::size_of::<raw::Rgb565V1>() as u32, draw: draw_rgb565,
};
unsafe extern "C" fn get_interface(id: u32, version: u32, output: *mut *const c_void) -> i32 {
    if version != 1 { return Error::UNSUPPORTED.0; }
    let pointer = match id {
        esp32os_app::CAP_PARTIAL_REDRAW => core::ptr::from_ref(&PARTIAL).cast(),
        esp32os_app::CAP_FONT_METRICS => core::ptr::from_ref(&FONT_METRICS).cast(),
        esp32os_app::CAP_RGB565 if HOST.lock().unwrap().as_ref().unwrap().rgb => core::ptr::from_ref(&RGB565).cast(),
        _ => return Error::UNSUPPORTED.0,
    };
    unsafe { output.write(pointer) };
    0
}

fn launch() -> i32 {
    let mut api = Api {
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
    if HOST.lock().unwrap().as_ref().unwrap().partial {
        api.struct_size = core::mem::size_of::<raw::DiscoveryExtension>() as u32;
        let extension = raw::DiscoveryExtension {
            font: raw::FontExtension { base: api, font_load, font_draw, font_free },
            get_interface,
        };
        unsafe { esp32os_app_main(&extension.font.base, core::ptr::null(), 0) }
    } else {
        unsafe { esp32os_app_main(&api, core::ptr::null(), 0) }
    }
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
        assert!(host.texts.concat().contains("Select x1, x2 or x3 first"));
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
        assert!(host.texts.concat().contains("could not be loaded"));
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
    for screen in [(1280, 800), (1000, 700), (1920, 1080), (720, 1280), (690, 668)] {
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

#[test]
fn landscape_board_uses_display_height_like_reference() {
    let _guard = TEST_LOCK.lock().unwrap();
    *HOST.lock().unwrap() = Some(Host { screen: Some((1280, 800)), ..Host::default() });
    assert_eq!(launch(), 0);
    let guard = HOST.lock().unwrap();
    let buttons = &guard.as_ref().unwrap().buttons;
    let top = buttons.iter().find(|button| button.4 == 120).unwrap();
    let bottom = buttons.iter().find(|button| button.4 == 103).unwrap();
    assert!(bottom.1 + bottom.3 as i32 - top.1 >= 700, "dartboard should fill the screen height");
}

#[test]
fn scoring_updates_do_not_clear_screen_or_recreate_window() {
    let _guard = TEST_LOCK.lock().unwrap();
    *HOST.lock().unwrap() = Some(Host {
        partial: true,
        events: [120, CORRECT, 12, 120, CLOSE].into(),
        ..Host::default()
    });
    assert_eq!(launch(), 0);
    let guard = HOST.lock().unwrap();
    let host = guard.as_ref().unwrap();
    assert_eq!(host.window_calls, 1);
    assert_eq!(host.full_clears, 1);
    assert_eq!(host.partial_begins, 4);
    assert_eq!(host.board_draws, 3);
}

#[test]
fn legacy_redraw_also_preserves_the_background_on_scoring() {
    let _guard = TEST_LOCK.lock().unwrap();
    *HOST.lock().unwrap() = Some(Host { events: [120, CLOSE].into(), ..Host::default() });
    assert_eq!(launch(), 0);
    let guard = HOST.lock().unwrap();
    let host = guard.as_ref().unwrap();
    assert_eq!(host.window_calls, 1);
    assert_eq!(host.full_clears, 1);
    assert_eq!(host.board_draws, 2);
}

#[test]
fn landscape_uses_installed_fonts_for_board_and_controls() {
    let _guard = TEST_LOCK.lock().unwrap();
    *HOST.lock().unwrap() = Some(Host { partial: true, fonts: true, ..Host::default() });
    assert_eq!(launch(), 0);
    let guard = HOST.lock().unwrap();
    let texts = &guard.as_ref().unwrap().font_texts;
    for text in ["20", "501", "x1", "Submit score", "PLAYER 1 / 1", "THIS VISIT", "P1: 501"] {
        assert!(texts.iter().any(|drawn| drawn == text), "missing large text: {text}");
    }
}

#[test]
fn rgb_board_and_controls_have_antialiased_edges_and_preserve_partial_updates() {
    let _guard = TEST_LOCK.lock().unwrap();
    *HOST.lock().unwrap() = Some(Host {
        partial: true, rgb: true, fonts: true, events: [12, 120, CORRECT, CLOSE].into(), ..Host::default()
    });
    assert_eq!(launch(), 0);
    let guard = HOST.lock().unwrap();
    let host = guard.as_ref().unwrap();
    assert_eq!(host.full_clears, 1);
    assert_eq!(host.board_draws, 1);
    assert!(host.rgb_calls > 100);
    let plain = |color| rgb565_antialiased([color; 4]);
    let base = [BG, 0x181818, 0xAAAAAA, 0x288A55, 0xC83232, 0xE8D086, GOLD, 0xFF5A5F, 0x8AD68A, 0xFF9A9A];
    assert!(host.rgb_colors.iter().any(|pixel| !base.iter().any(|&color| plain(color) == *pixel)));
    assert!(host.circle_colors.iter().any(|pixel| !base.iter().any(|&color| plain(color) == *pixel)));
}

#[test]
fn rgb_failures_propagate_and_legacy_renderer_is_explicit() {
    let _guard = TEST_LOCK.lock().unwrap();
    *HOST.lock().unwrap() = Some(Host { partial: true, rgb: true, rgb_error: Some(-9), ..Host::default() });
    assert_eq!(launch(), -9);
    *HOST.lock().unwrap() = Some(Host::default());
    assert_eq!(launch(), 0);
    assert!(HOST.lock().unwrap().as_ref().unwrap().logs.iter().any(|line| line.contains("RGB565 unavailable")));
}

#[test]
fn long_status_and_warning_wrap_above_six_player_scores() {
    let _guard = TEST_LOCK.lock().unwrap();
    let mut game = Game::default();
    game.apply(Action::NewGame(6)).unwrap();
    *HOST.lock().unwrap() = Some(Host {
        screen: Some((1000, 700)), saved: Some(game.encode().to_vec()), partial: true, fonts: true,
        write_result: Some(-9), events: [11, 120, CLOSE].into(), ..Host::default()
    });
    assert_eq!(launch(), 0);
    let guard = HOST.lock().unwrap();
    let host = guard.as_ref().unwrap();
    let positions = &host.font_positions;
    let warning = positions.iter().rposition(|(_, _, text)| text.contains("Autosave")).unwrap();
    let player = positions[warning..].iter().position(|(_, _, text)| text == "P1: 501").unwrap() + warning;
    assert!(positions[player - 1].1 + 25 <= positions[player].1, "warning overlaps player scores");
    assert!(host.font_texts.concat().contains("Autosave failed - changes are only in memory"));
}

#[test]
fn multiplier_updates_match_full_board_without_repainting_its_static_outer_area() {
    let _guard = TEST_LOCK.lock().unwrap();
    for screen in [(690, 668), (1000, 700), (1280, 800), (1920, 1080)] {
        let mut initial_game = Game::default();
        initial_game.multiplier = 0;
        *HOST.lock().unwrap() = Some(Host {
            screen: Some(screen), partial: true, rgb: true, capture_rgb: true,
            saved: Some(initial_game.encode().to_vec()), events: [11, 12, 13, 11, CLOSE].into(), ..Host::default()
        });
        assert_eq!(launch(), 0);
        let frames = {
            let guard = HOST.lock().unwrap();
            let host = guard.as_ref().unwrap();
            assert_eq!(host.full_clears, 1);
            for &pixels in &host.frame_pixels[1..] {
                assert!(pixels * 100 < host.frame_pixels[0] * 40,
                        "{screen:?}: multiplier update repainted {pixels} RGB pixels");
            }
            host.rgb_frames.clone()
        };
        for (index, multiplier) in [0, 1, 2, 3, 1].into_iter().enumerate() {
            let mut game = Game::default();
            game.multiplier = multiplier;
            *HOST.lock().unwrap() = Some(Host {
                screen: Some(screen), partial: true, rgb: true, capture_rgb: true,
                saved: Some(game.encode().to_vec()), ..Host::default()
            });
            assert_eq!(launch(), 0);
            let guard = HOST.lock().unwrap();
            let expected = &guard.as_ref().unwrap().rgb_frames[0];
            let differences: Vec<_> = frames[index].iter().zip(expected).enumerate()
                .filter(|(_, (actual, expected))| actual != expected)
                .take(10).map(|(i, (actual, expected))| (i % screen.0 as usize, i / screen.0 as usize, *actual, *expected)).collect();
            assert!(differences.is_empty(), "{screen:?}, multiplier {multiplier}, differing pixels: {differences:?}");
        }
    }
}

#[test]
fn sector_lookup_matches_all_direction_dot_products() {
    for y in -544..=544 {
        for x in -544..=544 {
            let mut best = i32::MIN;
            let mut second = i32::MIN;
            let mut winner = 0;
            for (index, &(_, dx, dy)) in SEGMENTS.iter().enumerate() {
                let dot = dx * x + dy * y;
                if dot > best {
                    second = best;
                    best = dot;
                    winner = index;
                } else if dot > second {
                    second = dot;
                }

            }
            assert_eq!(nearest_sector(x, y), (winner, best - second), "{x},{y}");
        }
    }
}

#[test]
fn adaptive_antialiasing_matches_four_samples() {
    for y in (-860..=860).step_by(3) {
        for x in (-860..=860).step_by(3) {
            for (dx, dy) in [(0, 0), (1, 1), (2, 2), (1, 2), (2, 1)] {
                for multiplier in 0..=3 {
                    let expected = rgb565_antialiased([
                        board_color(x, y, multiplier), board_color(x + dx, y, multiplier),
                        board_color(x, y + dy, multiplier), board_color(x + dx, y + dy, multiplier),
                    ]);
                    assert_eq!(sample_board_coords(x, x + dx, y, y + dy, multiplier), expected,
                               "{x},{y}, {dx},{dy}, multiplier {multiplier}");
                }
            }
        }
    }
}
