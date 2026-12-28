//! Launcher for independently built native apps on internal storage and microSD.

use crate::dateimanager::startfehler;
use crate::ui::{self, Bildlauf};
use kern::{datei, native, sprache::t, sys};
use kolibri::dekoder::{self, Rgba};
use std::sync::atomic::{AtomicU32, Ordering};

pub const ROOTS: [&str; 2] = ["/sys/apps", "/sd0/1/ESP32-OS/apps"];
const MAX_APPS: usize = 64;
const ROWS: usize = 3;
const ROW_HEIGHT: i32 = 42;
const LIST: ui::Lage = (8, 30, 570, ROWS as i32 * ROW_HEIGHT);
const FIRST_APP: u32 = 100;
const DESKTOP_MAGIC: &[u8; 8] = b"EAPPDESK";
const DESKTOP_FOOTER: usize = 16;
const MAX_ICON_BYTES: usize = 16 * 1024;
static DESKTOP_REFRESH: AtomicU32 = AtomicU32::new(0);

#[derive(Debug, PartialEq, Eq)]
pub struct App {
    pub name: String,
    pub path: String,
    pub sd: bool,
}

pub struct DesktopApp {
    pub path: String,
    pub title: String,
    pub icon: Rgba,
}

pub fn desktop_generation() -> u32 {
    DESKTOP_REFRESH.load(Ordering::Acquire)
}

fn read_exact(path: &str, offset: u64, buf: &mut [u8]) -> Result<(), String> {
    let (status, count) = datei::lesen(path, offset, buf);
    if status != datei::OK || count as usize != buf.len() {
        return Err(format!("read failed ({status}, {count}/{})", buf.len()));
    }
    Ok(())
}

fn icon_png_valid(data: &[u8]) -> bool {
    if !data.starts_with(b"\x89PNG\r\n\x1a\n") { return false; }
    let mut offset = 8usize;
    let mut header = false;
    let mut pixels = false;
    while let Some(chunk) = data.get(offset..offset.saturating_add(12)) {
        let length = u32::from_be_bytes(chunk[..4].try_into().unwrap()) as usize;
        let Some(end) = offset.checked_add(12).and_then(|n| n.checked_add(length)) else { return false };
        let Some(body) = data.get(offset + 8..end.saturating_sub(4)) else { return false };
        let Some(checksum) = data.get(end.saturating_sub(4)..end) else { return false };
        if kolibri::kodierer::crc32(&data[offset + 4..end - 4])
            != u32::from_be_bytes(checksum.try_into().unwrap()) { return false; }
        let kind = &chunk[4..8];
        if !header {
            if kind != b"IHDR" || body.len() != 13 || body[..8] != [0, 0, 0, 32, 0, 0, 0, 32] { return false; }
            header = true;
        } else if kind == b"IHDR" {
            return false;
        }
        if kind == b"IDAT" { pixels = true; }
        if kind == b"IEND" { return body.is_empty() && pixels && end == data.len(); }
        offset = end;
    }
    false
}

fn desktop_metadata(path: &str) -> Result<Option<DesktopApp>, String> {
    let mut info = [0u8; 40];
    let status = datei::info(path, &mut info);
    if status != datei::OK { return Err(format!("stat failed ({status})")); }
    let size = u64::from_le_bytes(info[32..40].try_into().unwrap());
    if size < DESKTOP_FOOTER as u64 { return Ok(None); }
    let mut footer = [0u8; DESKTOP_FOOTER];
    read_exact(path, size - DESKTOP_FOOTER as u64, &mut footer)?;
    if &footer[..8] != DESKTOP_MAGIC { return Ok(None); }
    let version = u32::from_le_bytes(footer[8..12].try_into().unwrap());
    let length = u32::from_le_bytes(footer[12..16].try_into().unwrap()) as usize;
    if version != 1 || !(3..=2 + 64 + MAX_ICON_BYTES).contains(&length)
        || size > kern::native_image::MAX_FILE_SIZE as u64
        || (length as u64 + DESKTOP_FOOTER as u64) > size
    {
        return Err("invalid desktop metadata length or version".into());
    }
    let mut magic = [0u8; 4];
    read_exact(path, 0, &mut magic)?;
    if &magic != b"\x7fELF" { return Err("desktop metadata is not attached to an ELF".into()); }
    let mut data = vec![0; length];
    read_exact(path, size - DESKTOP_FOOTER as u64 - length as u64, &mut data)?;
    let name_len = u16::from_le_bytes(data[..2].try_into().unwrap()) as usize;
    if name_len == 0 || name_len > 64 || 2 + name_len >= data.len() {
        return Err("invalid desktop title length".into());
    }
    let title = std::str::from_utf8(&data[2..2 + name_len]).map_err(|_| "invalid desktop title")?;
    if title.chars().any(|c| c.is_control()) { return Err("invalid desktop title".into()); }
    let png = &data[2 + name_len..];
    if png.len() > MAX_ICON_BYTES || !icon_png_valid(png) { return Err("invalid 32x32 PNG icon".into()); }
    let (_, mut images) = dekoder::dekodieren(png).map_err(|e| format!("icon decode failed ({e:?})"))?;
    let image = images.pop().ok_or("icon has no image")?;
    if image.w != 32 || image.h != 32 { return Err("invalid icon dimensions".into()); }
    Ok(Some(DesktopApp {
        path: path.into(), title: title.into(),
        icon: kolibri::libimg::skalieren(&image, 48, 48, true),
    }))
}

pub fn desktop_apps() -> Result<Vec<DesktopApp>, String> {
    let mut result = Vec::new();
    for app in discover()? {
        if ["hati-admin.eapp", "lvgl-service.eapp"].iter().any(|name| app.name.eq_ignore_ascii_case(name)) {
            continue;
        }
        match desktop_metadata(&app.path) {
            Ok(Some(app)) => result.push(app),
            Ok(None) => {}
            Err(error) => sys::debug_text(&format!("Desktop app {}: {error}", app.path)),
        }
    }
    Ok(result)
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

fn draw(apps: &[App], scroll: &mut Bildlauf, status: &str) {
    let content = apps.len() as i32 * ROW_HEIGHT;
    scroll.setzen(scroll.oben, content, LIST.3);
    sys::neuzeichnen(1);
    sys::fenster(10 << 16 | 599, 6 << 16 | 299, 0x33F0F0F0, 0, Some(t("Storage apps", "Apps vom Speicher")));
    text(10, 6, t("Trusted native apps only - no sandbox", "Nur vertraute native Apps - keine Sandbox"), 0x903020);
    // Remove old row buttons when a refresh or final page has fewer entries.
    for index in 0..MAX_APPS {
        sys::knopf(0, 0, (FIRST_APP + index as u32) | 0x80000000, 0);
    }
    ui::grund(LIST);
    sys::malbereich(Some(LIST));
    for (index, offset) in scroll.zeilen(apps.len(), ROW_HEIGHT, LIST.3) {
        let app = &apps[index];
        let y = LIST.1 + offset;
        ui::ziel_in(FIRST_APP + index as u32, (LIST.0, y, LIST.2 - 8, 38), LIST);
        text(16, y + 10, &clipped(&app.name, 46), 0x202020);
        text(440, y + 10, if app.sd { "microSD" } else { t("Internal", "Intern") }, 0x606060);
    }
    sys::malen(|z| ui::z_bildlauf(z, ui::farben(), (LIST.0 + LIST.2 - 4, LIST.1 + 4, 3, LIST.3 - 8), content, LIST.3, scroll.oben));
    sys::malbereich(None);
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
            DESKTOP_REFRESH.fetch_add(1, Ordering::Release);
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
    let mut scroll = Bildlauf::default();
    refresh(&mut apps, &mut status);
    sys::maske(0x27);
    loop {
        match sys::warte_ereignis() {
            1 => draw(&apps, &mut scroll, &status),
            3 => {
                match sys::knopf_id() >> 8 {
                    1 => return,
                    2 => {
                        refresh(&mut apps, &mut status);
                        scroll = Bildlauf::default();
                    }
                    3 => { scroll.schieben(-LIST.3, apps.len() as i32 * ROW_HEIGHT, LIST.3); }
                    4 => { scroll.schieben(LIST.3, apps.len() as i32 * ROW_HEIGHT, LIST.3); }
                    id if id >= FIRST_APP && id < FIRST_APP + MAX_APPS as u32 => {
                        if let Some(app) = apps.get((id - FIRST_APP) as usize) {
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
                draw(&apps, &mut scroll, &status);
            }
            6 => {
                let delta = sys::rollen().1;
                if delta != 0 && scroll.schieben(delta, apps.len() as i32 * ROW_HEIGHT, LIST.3) {
                    draw(&apps, &mut scroll, &status);
                }
            }
            _ => {}
        }
    }
}
