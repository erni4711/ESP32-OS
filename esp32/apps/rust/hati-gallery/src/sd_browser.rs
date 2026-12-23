use alloc::{format, string::String, vec::Vec};
use esp32os_app::{App, BUTTON_CLOSE, EVENT_BUTTON, EVENT_REDRAW, Error, Result};

pub(crate) const SELECT: u32 = 100;
pub(crate) const BACK: u32 = 101;
pub(crate) const PAGE_PREVIOUS: u32 = 102;
pub(crate) const PAGE_NEXT: u32 = 103;
pub(crate) const ENTRY: u32 = 200;
pub(crate) const MAX_PATH: usize = 1024;
const MAX_ROWS: usize = 12;

pub(crate) fn directories(app: &App<'_>, path: &str) -> Result<Vec<String>> {
    let folder = app.open_sd_directories(path)?;
    let result = (|| {
        let count = folder.count()?;
        let mut names = Vec::new();
        names.try_reserve_exact(count).map_err(|_| Error(-30))?;
        let mut buffer = [0; MAX_PATH];
        for index in 0..count {
            let name = folder.name(index as u32, &mut buffer)?;
            let mut stored = String::new();
            stored.try_reserve_exact(name.len()).map_err(|_| Error(-30))?;
            stored.push_str(name);
            names.push(stored);
        }
        Ok(names)
    })();
    let cleanup = folder.close();
    match (result, cleanup) {
        (Ok(names), Ok(())) => Ok(names),
        (Err(error), Ok(())) => Err(error),
        (result, Err(error)) => {
            app.log(&format!(
                "HATi Gallery: SD browse error {:?}, close {}",
                result.err().map(|e: Error| e.0),
                error.0
            ))?;
            Err(error)
        }
    }
}

pub(crate) fn draw(
    app: &App<'_>,
    size: (u32, u32),
    title: &str,
    names: &[String],
    page: usize,
    rows: usize,
) -> Result<()> {
    super::begin_page(app, size)?;
    app.text(8, 10, 0xffffff, title)?;
    app.button(size.0 as i32 - 56, 4, 48, 32, super::CLOSE, 0x7d3030)?;
    app.text(size.0 as i32 - 42, 12, 0xffffff, "X")?;
    for (row, name) in names.iter().skip(page * rows).take(rows).enumerate() {
        let y = 44 + row as i32 * 36;
        app.button(8, y, size.0 - 16, 32, ENTRY + row as u32, 0x263345)?;
        app.text(16, y + 8, 0xffffff, name)?;
    }
    let y = size.1 as i32 - 48;
    for (id, x, label) in [(BACK, 8, "Up"), (PAGE_PREVIOUS, 76, "<"), (PAGE_NEXT, 144, ">"), (SELECT, 212, "Play")] {
        app.button(x, y, 60, 40, id, 0x263345)?;
        app.text(x + 10, y + 12, 0xffffff, label)?;
    }
    app.redraw(false)
}

pub(crate) fn rows(size: (u32, u32)) -> usize {
    ((size.1.saturating_sub(96) / 36) as usize).clamp(1, MAX_ROWS)
}

pub fn run(app: &App<'_>, size: (u32, u32)) -> Result<()> {
    let mut path = String::new();
    let rows = rows(size);
    let mut page = 0usize;
    loop {
        let names = match directories(app, &path) {
            Ok(names) => names,
            Err(error) => {
                let message = format!("Cannot browse SD folders ({})", error.0);
                app.log(&format!("HATi Gallery: {message}"))?;
                super::draw_error(app, size, &message)?;
                loop {
                    let event = app.event(u32::MAX)?;
                    if event.kind == EVENT_REDRAW {
                        super::draw_error(app, size, &message)?;
                    } else if event.kind == EVENT_BUTTON {
                        match event.value {
                            BUTTON_CLOSE | super::CLOSE => return Ok(()),
                            super::RETRY => break,
                            _ => {}
                        }
                    }
                }
                continue;
            }
        };
        page = page.min(names.len().saturating_sub(1) / rows);
        draw(app, size, &format!("SD: /{path}"), &names, page, rows)?;
        loop {
            let event = app.event(u32::MAX)?;
            if event.kind == EVENT_REDRAW {
                draw(app, size, &format!("SD: /{path}"), &names, page, rows)?;
            } else if event.kind == EVENT_BUTTON {
                match event.value {
                    BUTTON_CLOSE | super::CLOSE => return Ok(()),
                    BACK if !path.is_empty() => {
                        if let Some(index) = path.rfind('/') {
                            path.truncate(index);
                        } else {
                            path.clear();
                        }
                        page = 0;
                        break;
                    }
                    BACK => return Ok(()),
                    PAGE_PREVIOUS if page > 0 => {
                        page -= 1;
                        break;
                    }
                    PAGE_NEXT if (page + 1) * rows < names.len() => {
                        page += 1;
                        break;
                    }
                    SELECT => {
                        super::run_standalone(app, &path, 0, super::gallery::DEFAULT_INTERVAL_SECONDS, None)?;
                        break;
                    }
                    id if id >= ENTRY && (id - ENTRY) < rows as u32 => {
                        if let Some(name) = names.get(page * rows + (id - ENTRY) as usize) {
                            let extra = name.len() + usize::from(!path.is_empty());
                            if path.len().checked_add(extra).is_none_or(|length| length > MAX_PATH) {
                                return Err(Error::INVALID);
                            }
                            path.try_reserve(extra).map_err(|_| Error(-30))?;
                            if !path.is_empty() {
                                path.push('/');
                            }
                            path.push_str(name);
                            page = 0;
                            break;
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}
