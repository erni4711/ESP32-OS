#![cfg_attr(not(test), no_std)]
#![cfg_attr(not(test), no_main)]

use esp32os_app::{App, BUTTON_CLOSE, EVENT_BUTTON, EVENT_REDRAW, Error, Result, WAIT_FOREVER};

esp32os_app::entry!(run);

#[cfg(test)]
mod tests;

fn draw(app: &App<'_>, count: u32, status: &str) -> Result<()> {
    let mut number = [0u8; 10];
    let mut offset = number.len();
    let mut value = count;
    loop {
        offset -= 1;
        number[offset] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    let number = core::str::from_utf8(&number[offset..]).map_err(|_| Error::INVALID)?;
    app.redraw(true)?;
    app.window(24, 12, 380, 260, "Rust counter")?;
    app.text(14, 14, 0x202020, "Stored Rust app")?;
    app.text(14, 46, 0x202020, number)?;
    app.button(14, 80, 148, 48, 2, 0x3A7BD5)?;
    app.text(30, 96, 0xFFFFFF, "Increment")?;
    app.button(176, 80, 148, 48, 3, 0xD0D0D0)?;
    app.text(198, 96, 0x202020, "Save")?;
    app.text(14, 148, 0x303030, status)?;
    app.redraw(false)
}

fn run(app: &App<'_>, _arguments: &str) -> Result<()> {
    let mut status = "Tap Increment, then Save";
    let mut bytes = [0u8; 4];
    let mut count = match app.file_read("count.bin", 0, &mut bytes) {
        Ok(4) => u32::from_le_bytes(bytes),
        Err(Error::NOT_FOUND) => 0,
        Ok(_) => {
            status = "Saved count is incomplete";
            0
        }
        Err(_) => {
            status = "Could not read saved count";
            0
        }
    };
    draw(app, count, status)?;
    loop {
        let event = app.event(WAIT_FOREVER)?;
        if event.kind == EVENT_BUTTON {
            match event.value {
                BUTTON_CLOSE => return Ok(()),
                2 => {
                    count = count.wrapping_add(1);
                    status = "Count changed (not saved)";
                }
                3 => {
                    status = match app.file_write("count.bin", &count.to_le_bytes()) {
                        Ok(4) => "Saved to this app's data folder",
                        _ => "Save failed - check storage",
                    };
                }
                _ => {}
            }
        }
        if event.kind == EVENT_REDRAW || event.kind == EVENT_BUTTON {
            draw(app, count, status)?;
        }
    }
}
