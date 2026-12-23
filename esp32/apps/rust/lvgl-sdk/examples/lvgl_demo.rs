#![no_std]
#![no_main]

use esp32os_app::{App, BUTTON_CLOSE, EVENT_BUTTON, Error, Result, WAIT_FOREVER};
use esp32os_lvgl::Lvgl;

esp32os_app::entry!(run);

fn count_text(count: u32, buffer: &mut [u8; 10]) -> Result<&str> {
    let mut offset = buffer.len();
    let mut value = count;
    loop {
        offset -= 1;
        buffer[offset] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    core::str::from_utf8(&buffer[offset..]).map_err(|_| Error::INVALID)
}

fn run(app: &App<'_>, _arguments: &str) -> Result<()> {
    let lvgl = Lvgl::new(app, "LVGL Rust EApp", 0)?;
    let mut count_label = lvgl.label(32, 32, "Count: 0")?;
    let _increment = lvgl.button(32, 84, 220, 60, 2, "Increment")?;
    let _close = lvgl.button(32, 156, 220, 60, 1, "Close")?;
    let mut count = 0u32;
    let mut digits = [0u8; 10];

    loop {
        let event = lvgl.run_once(WAIT_FOREVER)?;
        if event.kind == EVENT_BUTTON && event.value == BUTTON_CLOSE {
            return Ok(());
        }
        while let Some(id) = lvgl.take_click()? {
            if id == 1 {
                return Ok(());
            }
            if id == 2 {
                count = count.wrapping_add(1);
                let number = count_text(count, &mut digits)?;
                count_label.set_text(number)?;
            }
        }
    }
}
