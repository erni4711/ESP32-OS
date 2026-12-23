#![no_std]
#![no_main]

use esp32os_app::{App, Result, WAIT_FOREVER};
use esp32os_lvgl_remote::{Event, SharedLvgl};

esp32os_app::entry!(run);

fn run(app: &App<'_>, _arguments: &str) -> Result<()> {
    let mut lvgl = SharedLvgl::connect(app)?;
    lvgl.open_demo("Shared LVGL service demo")?;
    let mut count = 0u32;
    loop {
        match lvgl.wait_event(WAIT_FOREVER)? {
            Some(Event::Click(1) | Event::Closed) => {
                lvgl.close()?;
                return Ok(());
            }
            Some(Event::Click(2)) => {
                count = count.wrapping_add(1);
                lvgl.set_demo_count(count)?;
            }
            Some(Event::Click(_) | Event::Touch) | None => {}
        }
    }
}
