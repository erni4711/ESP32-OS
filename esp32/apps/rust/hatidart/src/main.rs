#![cfg_attr(not(test), no_std)]
#![cfg_attr(not(test), no_main)]

mod game;
mod lvgl_ui;
#[cfg(test)]
mod tests;

use esp32os_app::{App, Error, Result};
use game::{Action, Game, STATE_SIZE};

esp32os_app::entry!(run);

const DOUBLE_OUT: u32 = 20;
const SUBMIT: u32 = 21;
const CORRECT: u32 = 22;
const FAIL: u32 = 23;
const NEW_GAME: u32 = 24;
const CLOSE: u32 = 25;
const CANCEL: u32 = 26;
const STATE_FILE: &str = "game.bin";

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

fn run(app: &App<'_>, arguments: &str) -> Result<()> {
    lvgl_ui::run(app, arguments)
}
