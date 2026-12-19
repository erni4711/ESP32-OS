#![cfg_attr(not(test), no_std)]
#![cfg_attr(not(test), no_main)]

mod game;
#[cfg(test)]
mod tests;

use core::fmt::{self, Write};
use esp32os_app::{App, BUTTON_CLOSE, EVENT_BUTTON, EVENT_REDRAW, Error, Result, WAIT_FOREVER};
use game::{Action, Game, STATE_SIZE};

esp32os_app::entry!(run);

const BG: u32 = 0x0E1218;
const WHITE: u32 = 0xEEEEEE;
const MUTED: u32 = 0xA6B3C4;
const GOLD: u32 = 0xF0C95B;
const BLUE: u32 = 0x1666A8;
const PANEL: u32 = 0x263345;
const DOUBLE_OUT: u32 = 20;
const SUBMIT: u32 = 21;
const CORRECT: u32 = 22;
const FAIL: u32 = 23;
const NEW_GAME: u32 = 24;
const CLOSE: u32 = 25;
const CANCEL: u32 = 26;
const STATE_FILE: &str = "game.bin";

struct Canvas<'a, 'b> {
    app: &'a App<'b>,
    scale: u32,
    left: i32,
    top: i32,
}

impl Canvas<'_, '_> {
    fn x(&self, x: i32) -> i32 {
        self.left + x * self.scale as i32 / 1024
    }

    fn y(&self, y: i32) -> i32 {
        self.top + y * self.scale as i32 / 1024
    }

    fn rectangle(&self, x: i32, y: i32, width: u32, height: u32, color: u32) -> Result<()> {
        self.app.rectangle(
            self.x(x),
            self.y(y),
            (self.x(x + width as i32) - self.x(x)) as u32,
            (self.y(y + height as i32) - self.y(y)) as u32,
            color,
        )
    }

    fn button(&self, x: i32, y: i32, width: u32, height: u32, id: u32, color: u32) -> Result<()> {
        self.app.button(
            self.x(x),
            self.y(y),
            (self.x(x + width as i32) - self.x(x)) as u32,
            (self.y(y + height as i32) - self.y(y)) as u32,
            id,
            color,
        )
    }

    fn text(&self, x: i32, y: i32, color: u32, text: &str) -> Result<()> {
        // ABI-1 text has a fixed font; center it within its scaled layout box.
        let width = text.len() as i32 * 8;
        self.app.text(
            self.x(x) + (self.x(x + width) - self.x(x) - width) / 2,
            self.y(y) + (self.y(y + 16) - self.y(y) - 16) / 2,
            color,
            text,
        )
    }
}

// Clockwise from 20 at the top; fixed-point directions avoid a math runtime.
const SEGMENTS: [(u8, i32, i32); 20] = [
    (20, 0, -1000),
    (1, 309, -951),
    (18, 588, -809),
    (4, 809, -588),
    (13, 951, -309),
    (6, 1000, 0),
    (10, 951, 309),
    (15, 809, 588),
    (2, 588, 809),
    (17, 309, 951),
    (3, 0, 1000),
    (19, -309, 951),
    (7, -588, 809),
    (16, -809, 588),
    (8, -951, 309),
    (11, -1000, 0),
    (14, -951, -309),
    (9, -809, -588),
    (12, -588, -809),
    (5, -309, -951),
];

struct Text {
    bytes: [u8; 96],
    len: usize,
}

impl Write for Text {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let end = self.len.checked_add(text.len()).ok_or(fmt::Error)?;
        let destination = self.bytes.get_mut(self.len..end).ok_or(fmt::Error)?;
        destination.copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}

fn label(app: &Canvas<'_, '_>, x: i32, y: i32, color: u32, arguments: fmt::Arguments<'_>) -> Result<()> {
    let mut buffer = Text { bytes: [0; 96], len: 0 };
    buffer.write_fmt(arguments).map_err(|_| Error::INVALID)?;
    let text = core::str::from_utf8(&buffer.bytes[..buffer.len]).map_err(|_| Error::INVALID)?;
    app.text(x, y, color, text)
}

fn button(app: &Canvas<'_, '_>, x: i32, y: i32, width: u32, id: u32, color: u32, title: &str) -> Result<()> {
    app.button(x, y, width, 50, id, color)?;
    app.text(x + (width as i32 - title.len() as i32 * 8) / 2, y + 17, WHITE, title)
}

fn digits(app: &Canvas<'_, '_>, x: i32, y: i32, value: u16, scale: u32) -> Result<()> {
    const MASKS: [u8; 10] = [0x3F, 0x06, 0x5B, 0x4F, 0x66, 0x6D, 0x7D, 0x07, 0x7F, 0x6F];
    let count = if value >= 100 {
        3
    } else if value >= 10 {
        2
    } else {
        1
    };
    let mut divisor = if count == 3 {
        100
    } else if count == 2 {
        10
    } else {
        1
    };
    for digit in 0..count {
        let mask = MASKS[(value / divisor % 10) as usize];
        for (bit, (sx, sy, width, height)) in
            [(1, 0, 3, 1), (4, 1, 1, 3), (4, 5, 1, 3), (1, 8, 3, 1), (0, 5, 1, 3), (0, 1, 1, 3), (1, 4, 3, 1)]
                .into_iter()
                .enumerate()
        {
            if mask & (1 << bit) != 0 {
                app.rectangle(
                    x + (digit * 6 + sx) * scale as i32,
                    y + sy * scale as i32,
                    width * scale,
                    height * scale,
                    WHITE,
                )?;
            }
        }
        divisor /= 10;
    }
    Ok(())
}

fn board_color(x: i32, y: i32, multiplier: u8) -> u32 {
    let distance = x * x + y * y;
    if distance > 180 * 180 {
        return BG;
    }
    if distance > 136 * 136 {
        return 0x181818;
    }
    if distance <= 5 * 5 {
        return if multiplier == 2 { 0xFF5A5F } else { 0xC83232 };
    }
    if distance <= 13 * 13 {
        return if matches!(multiplier, 1 | 2) { GOLD } else { 0x288A55 };
    }
    let mut best = i32::MIN;
    let mut index = 0;
    for (candidate, &(_, dx, dy)) in SEGMENTS.iter().enumerate() {
        let dot = dx * x + dy * y;
        if dot > best {
            best = dot;
            index = candidate;
        }
    }
    let band = if distance > 129 * 129 {
        2
    } else if distance > 79 * 79 && distance <= 85 * 85 {
        3
    } else {
        1
    };
    if multiplier == band {
        if index % 2 == 0 { 0x8AD68A } else { 0xFF9A9A }
    } else if band == 1 {
        if index % 2 == 0 { 0xE8D086 } else { 0x181818 }
    } else if index % 2 == 0 {
        0x288A55
    } else {
        0xC83232
    }
}

fn board(app: &Canvas<'_, '_>, multiplier: u8) -> Result<()> {
    // Merge adjacent 2-pixel cells into spans to keep host calls bounded.
    for y in (-180..180).step_by(2) {
        let mut start = -180;
        let mut color = board_color(start, y, multiplier);
        for x in (-178..=180).step_by(2) {
            let next = if x == 180 { u32::MAX } else { board_color(x, y, multiplier) };
            if color != next {
                if color != BG {
                    app.rectangle(226 + start, 240 + y, (x - start) as u32, 2, color)?;
                }
                start = x;
                color = next;
            }
        }
    }
    for &(number, dx, dy) in &SEGMENTS {
        let x = 226 + dx * 192 / 1000 - 19;
        let y = 240 + dy * 192 / 1000 - 19;
        app.button(x, y, 38, 38, 100 + u32::from(number), PANEL)?;
        let offset = if number >= 10 { 8 } else { 4 };
        label(app, x + 19 - offset, y + 11, WHITE, format_args!("{number}"))?;
    }
    app.button(202, 216, 48, 48, 125, if multiplier == 2 { 0xC83232 } else { 0x288A55 })?;
    app.text(
        218,
        232,
        WHITE,
        if multiplier == 2 {
            "50"
        } else if multiplier == 1 {
            "25"
        } else {
            "--"
        },
    )
}

fn draw(app: &App<'_>, game: &Game, notice: &str, warning: Option<&str>, choosing: bool) -> Result<()> {
    app.redraw(true)?;
    let (width, height) = app.fullscreen("HATi Dart - 501")?;
    if width < 690 || height < 668 {
        app.log("HATi Dart: fullscreen requires at least 690 x 668 pixels")?;
        return Err(Error::INVALID);
    }
    app.rectangle(0, 0, width, height, BG)?;
    let scale = (width * 1024 / 690).min(height * 1024 / 668);
    let canvas = Canvas {
        app,
        scale,
        left: ((width - 690 * scale / 1024) / 2) as i32,
        top: ((height - 668 * scale / 1024) / 2) as i32,
    };
    let app = &canvas;
    if choosing {
        app.text(90, 90, WHITE, "New 501 game: number of players")?;
        app.text(90, 124, MUTED, "Choosing a number replaces the saved game.")?;
        for player in 1..=6 {
            let x = 90 + ((player - 1) % 3) * 170;
            let y = 180 + ((player - 1) / 3) * 90;
            app.button(x, y, 150, 70, 200 + player as u32, BLUE)?;
            digits(app, x + 62, y + 12, player as u16, 5)?;
        }
        button(app, 260, 390, 160, CANCEL, PANEL, "Cancel")?;
    } else {
        board(app, game.multiplier)?;
        label(app, 456, 8, GOLD, format_args!("PLAYER {} / {}", game.current + 1, game.players))?;
        digits(app, 470, 34, game.scores[game.current as usize], 7)?;
        for multiplier in 1..=3 {
            let x = 456 + (multiplier - 1) * 75;
            let color = if game.multiplier == multiplier as u8 { BLUE } else { PANEL };
            app.button(x, 112, 70, 50, 10 + multiplier as u32, color)?;
            label(app, x + 27, 129, WHITE, format_args!("x{multiplier}"))?;
        }
        button(
            app,
            456,
            176,
            220,
            DOUBLE_OUT,
            if game.double_out { BLUE } else { PANEL },
            if game.double_out { "Double out: ON" } else { "Straight out" },
        )?;
        button(app, 456, 240, 220, SUBMIT, BLUE, "Submit score")?;
        button(app, 456, 304, 105, CORRECT, PANEL, "Correction")?;
        button(app, 571, 304, 105, FAIL, PANEL, "Fail (0)")?;
        button(app, 456, 368, 220, NEW_GAME, PANEL, "New game")?;
        button(app, 456, 432, 220, CLOSE, PANEL, "Close")?;
        app.text(14, 470, MUTED, "THIS VISIT")?;
        for index in 0..3 {
            let x = 14 + index * 140;
            app.rectangle(x, 494, 130, 36, PANEL)?;
            if index < i32::from(game.dart_count) {
                let dart = game.darts[index as usize];
                label(app, x + 12, 504, WHITE, format_args!("{}{}", dart.score, if dart.double { " D" } else { "" }))?;
            } else {
                app.text(x + 12, 504, MUTED, "--")?;
            }
        }
        app.text(14, 542, GOLD, notice)?;
        app.text(
            14,
            564,
            if warning.is_some() { 0xFF9A9A } else { MUTED },
            warning.unwrap_or("Game saved automatically after each action"),
        )?;
        for player in 0..game.players {
            let x = 14 + i32::from(player % 3) * 225;
            let y = 592 + i32::from(player / 3) * 38;
            app.rectangle(x, y, 216, 32, if player == game.current { BLUE } else { PANEL })?;
            label(
                app,
                x + 12,
                y + 8,
                WHITE,
                format_args!(
                    "P{}: {}{}",
                    player + 1,
                    game.scores[player as usize],
                    if game.over && player == game.current { "  WINNER" } else { "" }
                ),
            )?;
        }
    }
    app.app.redraw(false)
}

fn restore(app: &App<'_>) -> Result<Game> {
    let mut bytes = [0; STATE_SIZE + 1];
    match app.file_read(STATE_FILE, 0, &mut bytes) {
        Ok(count) => Game::decode(&bytes[..count]).ok_or(Error::INVALID),
        Err(Error::NOT_FOUND) => Ok(Game::default()),
        Err(error) => Err(error),
    }
}

fn save(app: &App<'_>, game: &Game) -> Result<()> {
    if app.file_write(STATE_FILE, &game.encode())? == STATE_SIZE { Ok(()) } else { Err(Error::IO) }
}

fn action(id: u32) -> Option<Action> {
    Some(match id {
        11..=13 => Action::Multiplier((id - 10) as u8),
        101..=120 | 125 => Action::Hit((id - 100) as u8),
        DOUBLE_OUT => Action::DoubleOut,
        SUBMIT => Action::Submit,
        CORRECT => Action::Correct,
        FAIL => Action::Miss,
        _ => return None,
    })
}

fn run(app: &App<'_>, _arguments: &str) -> Result<()> {
    let (mut game, mut notice, mut can_save) = match restore(app) {
        Ok(game) => (game, "Select a multiplier, then a board number", true),
        Err(_) => {
            app.log("HATi Dart: cannot restore saved state; New game is required to replace it")?;
            (Game::default(), "Saved game could not be loaded", false)
        }
    };
    let mut warning = if can_save { None } else { Some("Save unavailable - choose New game to replace saved state") };
    let mut choosing = false;
    draw(app, &game, notice, warning, choosing)?;
    loop {
        let event = app.event(WAIT_FOREVER)?;
        if event.kind == EVENT_BUTTON {
            let id = event.value;
            if id == BUTTON_CLOSE || (!choosing && id == CLOSE) {
                return Ok(());
            }
            let next = if choosing {
                match id {
                    201..=206 => {
                        choosing = false;
                        Some(Action::NewGame((id - 200) as u8))
                    }
                    CANCEL => {
                        choosing = false;
                        None
                    }
                    _ => None,
                }
            } else if id == NEW_GAME {
                choosing = true;
                None
            } else {
                action(id)
            };
            if let Some(next) = next {
                let replacing = matches!(next, Action::NewGame(_));
                match game.apply(next) {
                    Ok(status) => {
                        notice = status;
                        can_save |= replacing;
                        if can_save {
                            warning = if save(app, &game).is_ok() {
                                None
                            } else {
                                app.log("HATi Dart: autosave failed; changes remain in memory only")?;
                                Some("Autosave failed - changes are only in memory")
                            };
                        }
                    }
                    Err(status) => notice = status,
                }
            }
        }
        if event.kind == EVENT_REDRAW || event.kind == EVENT_BUTTON {
            draw(app, &game, notice, warning, choosing)?;
        }
    }
}
