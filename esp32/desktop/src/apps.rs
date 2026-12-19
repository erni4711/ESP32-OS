//! Launcher for independently built native apps on internal storage and microSD.

use crate::dateimanager::startfehler;
use kern::{datei, native, sprache::t, sys};

pub const ROOTS: [&str; 2] = ["/sys/apps", "/sd0/1/ESP32-OS/apps"];
const MAX_APPS: usize = 64;
const ROWS: usize = 3;
const ROW_HEIGHT: i32 = 42;
const FIRST_APP: u32 = 100;

#[derive(Debug, PartialEq, Eq)]
pub struct App {
    pub name: String,
    pub path: String,
    pub sd: bool,
}

/// Missing roots are normal; unavailable media and incomplete scans are errors.
pub fn discover() -> Result<Vec<App>, String> {
    let mut apps = Vec::new();
    for (index, root) in ROOTS.iter().enumerate() {
        let entries = match datei::ordner_namen_begrenzt(root, 256) {
            Ok(entries) => entries,
            Err(datei::NICHT_GEFUNDEN) => continue,
            Err(code) => return Err(format!("{root}: {}", crate::dateimanager::fehlertext(code))),
        };
        for (name, _) in entries.into_iter().filter(|(name, directory)| !directory && native::ist_app(name)) {
            if apps.len() == MAX_APPS {
                return Err(t(
                    "More than 64 apps - move some out of the apps folders",
                    "Mehr als 64 Apps - einige aus den Apps-Ordnern verschieben",
                )
                .into());
            }
            apps.push(App { path: format!("{root}/{name}"), name, sd: index == 1 });
        }
    }
    apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.sd.cmp(&b.sd)));
    Ok(apps)
}

fn text(x: i32, y: i32, value: &str, color: u32) {
    sys::text(
        (x as u32) << 16 | y as u32 & 0xFFFF,
        0x30000000 | color,
        value.as_bytes(),
        value.chars().count() as u32,
        0,
    );
}

fn button(x: i32, y: i32, width: u32, id: u32, label: &str) {
    sys::knopf((x as u32) << 16 | width, (y as u32) << 16 | 36, id, 0xD4D4D4);
    text(x + 10, y + 10, label, 0x202020);
}

fn clipped(value: &str, limit: usize) -> String {
    if value.chars().count() <= limit {
        value.into()
    } else {
        format!("{}...", value.chars().take(limit.saturating_sub(3)).collect::<String>())
    }
}

fn draw(apps: &[App], first: usize, status: &str) {
    sys::neuzeichnen(1);
    sys::fenster(10 << 16 | 599, 6 << 16 | 299, 0x33F0F0F0, 0, Some(t("Storage apps", "Apps vom Speicher")));
    text(10, 6, t("Trusted native apps only - no sandbox", "Nur vertraute native Apps - keine Sandbox"), 0x903020);
    // Remove old row buttons when a refresh or final page has fewer entries.
    for row in 0..ROWS {
        sys::knopf(0, 0, (FIRST_APP + row as u32) | 0x80000000, 0);
    }
    for (row, app) in apps.iter().skip(first).take(ROWS).enumerate() {
        let y = 30 + row as i32 * ROW_HEIGHT;
        sys::knopf(8 << 16 | 570, (y as u32) << 16 | 38, FIRST_APP + row as u32, 0xFFFFFF);
        text(16, y + 10, &clipped(&app.name, 46), 0x202020);
        text(440, y + 10, if app.sd { "microSD" } else { t("Internal", "Intern") }, 0x606060);
    }
    button(8, 164, 160, 2, t("Refresh", "Neu laden"));
    button(180, 164, 120, 3, t("Previous", "Zurueck"));
    button(312, 164, 120, 4, t("Next", "Weiter"));
    text(10, 210, &clipped(status, 69), 0x903020);
    sys::neuzeichnen(2);
}

fn refresh(apps: &mut Vec<App>, status: &mut String) {
    match discover() {
        Ok(found) => {
            *apps = found;
            *status = if apps.is_empty() {
                t(
                    "Copy .eapp files to the apps folders (see SDK docs)",
                    ".eapp-Dateien in die Apps-Ordner kopieren (siehe SDK)",
                )
                .into()
            } else {
                format!("{} {}", apps.len(), t("apps found", "Apps gefunden"))
            };
        }
        Err(error) => {
            sys::debug_text(&format!("Storage apps: {error}"));
            apps.clear();
            *status = error;
        }
    }
}

pub fn programm() {
    let mut apps = Vec::new();
    let mut status = String::new();
    let mut first = 0;
    refresh(&mut apps, &mut status);
    loop {
        match sys::warte_ereignis() {
            1 => draw(&apps, first, &status),
            3 => {
                match sys::knopf_id() >> 8 {
                    1 => return,
                    2 => {
                        refresh(&mut apps, &mut status);
                        first = 0;
                    }
                    3 => first = first.saturating_sub(ROWS),
                    4 if first + ROWS < apps.len() => first += ROWS,
                    id if id >= FIRST_APP && id < FIRST_APP + ROWS as u32 => {
                        if let Some(app) = apps.get(first + (id - FIRST_APP) as usize) {
                            let result = datei::starten(&app.path, "");
                            status = if result < 0 {
                                startfehler(&app.name, result)
                            } else {
                                format!("{}: {}", app.name, t("started", "gestartet"))
                            };
                        }
                    }
                    _ => {}
                }
                draw(&apps, first, &status);
            }
            _ => {}
        }
    }
}
