//! Experimental HATi preview and compatible configuration.
//!
//! The preview is not yet a functional panel. This module contains no HATi
//! source or assets and is deliberately excluded from normal firmware builds.

use kern::{sprache::t, sys};
use crate::hati_ha::{ClimateState, Command, EntityDetail, ForecastHour, LightCommand};
use crate::hati_live::{Client as HaClient, View as HaView};
use crate::hati_fonts::Fonts;
use serde_json::Value;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const GRID_COLUMNS: usize = 7;
pub const GRID_ROWS: usize = 5;
pub const MAX_GRID_BYTES: usize = 128 * 1024;
pub const MAX_STORED_GRID_BYTES: usize = 64 * 1024;
pub const MAX_FOLDER_BYTES: usize = 8 * 1024 - 1;
pub const MAX_BACKUP_BYTES: usize = MAX_GRID_BYTES * 12;
pub const MAX_ADMIN_SETTINGS_BYTES: usize = 1024;
const MAX_FOLDERS: usize = 10;
const MAX_TILES: usize = GRID_COLUMNS * GRID_ROWS;
const EXIT: u32 = 2;
const AUTOSTART: u32 = 3;
const HA_CONFIG: u32 = 4;
const ADMIN_ACCESS: u32 = 5;
const SETTINGS_OPEN: u32 = 6;
const SETTINGS_CLOSE: u32 = 7;
const BRIGHTNESS_DOWN: u32 = 8;
const BRIGHTNESS_UP: u32 = 9;
const SCREEN_TIMEOUT: u32 = 10;
const REBOOT: u32 = 11;
const LIGHT_BACK: u32 = 12;
const LIGHT_ON: u32 = 13;
const LIGHT_OFF: u32 = 14;
const LIGHT_BRIGHTNESS: u32 = 15;
const LIGHT_TEMPERATURE: u32 = 16;
const LIGHT_RGB: u32 = 17;
const ADMIN_PIN: u32 = 18;
const CLIMATE_BACK: u32 = 19;
const CLIMATE_TEMPERATURE: u32 = 20;
const CLIMATE_MODE: u32 = 21;
const DART_ERROR_CLOSE: u32 = 22;
const TILE_BUTTON_BASE: u32 = 0x100;
const LIGHT_BUTTON_BASE: u32 = 0x200;
const CLIMATE_KNOB_BUTTON_BASE: u32 = 0x300;
const GRID_PADDING: i32 = 8;
const GRID_GAP: i32 = 6;
const TILE_EMPTY: i64 = 0;
const TILE_SENSOR: i64 = 1;
const TILE_SCENE: i64 = 2;
const TILE_NAVIGATE: i64 = 4;
const TILE_SWITCH: i64 = 5;
const TILE_SETTINGS: i64 = 7;
const TILE_BACK: i64 = 8;
const TILE_CLOCK: i64 = 9;
const TILE_TEXT: i64 = 10;
const TILE_WEATHER: i64 = 12;
const TILE_ENERGY: i64 = 14;
const TILE_MEDIA: i64 = 15;
const TILE_ANIMATE: i64 = 16;
const TILE_CLIMATE: i64 = 17;
const TILE_CAMERA: i64 = 18;
const TILE_COVER: i64 = 19;
const TILE_DART: i64 = 20;
const TILE_WLED: i64 = 21;
const DART_APP: &str = "/sys/apps/hatidart.eapp";

fn taskbar_state() -> Option<(u32, bool)> {
    let taskbar = kern::liste().into_iter().find(|p| p.name == "@taskbar" && !p.endet)?;
    let ready = sys::fenster_liste().iter().any(|f| f.pid == taskbar.pid && f.ebene == 1);
    Some((taskbar.pid, ready))
}

fn text(x: i32, y: i32, value: &str, color: u32) {
    sys::text((x as u32) << 16 | y as u32, 0x3000_0000 | color, value.as_bytes(), value.chars().count() as u32, 0);
}

fn fill_rect(x: i32, y: i32, width: i32, height: i32, color: u32) {
    if x >= 0 && y >= 0 && width > 0 && height > 0 {
        sys::rechteck((x as u32) << 16 | width as u32, (y as u32) << 16 | height as u32, color);
    }
}

fn rounded_rect(rect: TileRect, radius: i32, color: u32) {
    let radius = radius.clamp(0, rect.width.min(rect.height) / 2);
    fill_rect(rect.x, rect.y + radius, rect.width, rect.height - radius * 2, color);
    for row in 0..radius {
        let dy = radius - row - 1;
        let inset = radius - (((radius * radius - dy * dy) as f64).sqrt() as i32);
        fill_rect(rect.x + inset, rect.y + row, rect.width - 2 * inset, 1, color);
        fill_rect(rect.x + inset, rect.y + rect.height - row - 1, rect.width - 2 * inset, 1, color);
    }
}

fn centered_text(fonts: &Fonts, rect: TileRect, value: &str, y: i32, color: u32, scale: u32) {
    let size = Fonts::scale_size(scale);
    let value = fonts.fit(value, size, rect.width);
    let width = fonts.width(&value, size);
    fonts.text(rect.x + ((rect.width - width) / 2).max(0), y, &value, color, scale);
}

fn weather_icon(fonts: &Fonts, rect: TileRect, icon: &str, y: i32, scale: i32) {
    let cx = rect.x + rect.width / 2;
    let color = 0xDCE8EF;
    let pixel = |x: i32, y: i32, w: i32, h: i32, color| {
        fill_rect(cx + x * scale, y * scale, w * scale, h * scale, color);
    };
    let disk = |x: i32, y: i32, radius: i32, color| {
        for dy in -radius..=radius {
            let dx = ((radius * radius - dy * dy) as f64).sqrt() as i32;
            pixel(x - dx, y + dy, dx * 2 + 1, 1, color);
        }
    };
    let y = y / scale;
    match icon {
        "01d" => {
            disk(0, y + 7, 5, 0xF5C85B);
            for (dx, dy) in [(-9, 0), (9, 0), (0, -9), (0, 9), (-7, -7), (7, -7), (-7, 7), (7, 7)] {
                pixel(dx - 1, y + 6 + dy, 3, 3, 0xF5C85B);
            }
        }
        "01n" => {
            for dy in -7i32..=7 {
                for dx in -7i32..=7 {
                    if dx * dx + dy * dy <= 49 && (dx - 4) * (dx - 4) + (dy + 3) * (dy + 3) > 36 {
                        pixel(dx, y + 8 + dy, 1, 1, 0xF5C85B);
                    }
                }
            }
        }
        "02d" | "02n" | "03d" | "03n" | "04d" | "04n" |
        "09d" | "09n" | "10d" | "10n" | "11d" | "11n" | "13d" | "13n" | "50d" | "50n" => {
            disk(-5, y + 7, 5, color);
            disk(2, y + 4, 6, color);
            disk(8, y + 8, 4, color);
            pixel(-9, y + 7, 21, 5, color);
            if matches!(icon, "09d" | "09n" | "10d" | "10n" | "11d" | "11n" | "13d" | "13n") {
                let precipitation = if icon.starts_with("13") { color } else { 0x4DB3FF };
                for dx in [-6, 0, 6] { pixel(dx, y + 14, 2, 3, precipitation); }
            }
        }
        _ => centered_text(fonts, rect, "?", y * scale, color, 1),
    }
}

fn draw_dart_tile(fonts: &Fonts, rect: TileRect, title: &str) {
    let radius = 43.min((rect.width.min(rect.height) / 2 - 18).max(0));
    let cx = rect.x + rect.width / 2;
    let cy = rect.y + rect.height / 2;
    for (part, color) in [(43, 0x161616), (36, 0xE8D086), (28, 0xC83232), (21, 0x161616), (14, 0x288A55), (6, 0xC83232)] {
        let r = radius * part / 43;
        for dy in -r..=r {
            let dx = ((r * r - dy * dy) as f64).sqrt() as i32;
            fill_rect(cx - dx, cy + dy, dx * 2 + 1, 1, color);
        }
    }
    centered_text(fonts, rect, if title.is_empty() { "Darts" } else { title }, rect.y + rect.height - 24, 0xFFFFFF, 1);
}

fn draw(
    fonts: &Fonts,
    autostart: bool,
    save_error: bool,
    ha_configured: bool,
    ha_config_error: bool,
    first: bool,
    current_folder: u8,
    folders: Option<&FolderList>,
    grid: Option<&Grid>,
    grid_error: Option<&str>,
    settings_open: bool,
    confirm_reboot: bool,
    ha_view: Option<&HaView>,
    light_entity: Option<&str>,
    climate_entity: Option<&str>,
    climate_drag: Option<&ClimateDrag>,
    dart_error: Option<&str>,
) {
    let (width, height) = crate::shell::bildschirm();
    sys::neuzeichnen(1);
    let title = t("HATi panel preview", "HATi-Panel-Vorschau");
    sys::fenster((width - 1) as u32, (height - 1) as u32, 0x01_101820, 0, Some(title));
    fill_rect(0, 0, width, height, 0x101820);
    sys::titel(title);
    if first {
        sys::fensterebene(2, u32::MAX, 1);
    }

    if let Some(error) = dart_error {
        text(24, 24, t("Dart", "Dart"), 0xFFFFFF);
        let line_length = ((width - 48) / 8).max(1) as usize;
        let chars: Vec<char> = error.chars().collect();
        for (index, line) in chars.chunks(line_length).enumerate() {
            let y = 52 + index as i32 * 20;
            if y + 16 >= height - 56 { break; }
            text(24, y, &line.iter().collect::<String>(), 0xFF8888);
        }
        settings_button(DART_ERROR_CLOSE, 24, (height - 56).max(0), 156.min(width - 24).max(1), "OK");
        sys::neuzeichnen(2);
        return;
    }

    if settings_open {
        draw_settings(width, height, autostart, save_error, ha_configured, ha_config_error, confirm_reboot, ha_view);
        sys::neuzeichnen(2);
        return;
    }
    if let Some(entity) = light_entity {
        draw_light_controls(width, height, entity, ha_view);
        sys::neuzeichnen(2);
        return;
    }
    if let Some(entity) = climate_entity {
        draw_climate_controls(width, height, entity, ha_view);
        sys::neuzeichnen(2);
        return;
    }

    if let Some(error) = grid_error {
        text(24, 24, &fit_text(error, ((width - 48) / 8).max(1) as usize), 0xFF8888);
    } else if let Some(grid) = grid {
        draw_grid(fonts, grid, width, height, folders, ha_view, climate_drag);
    } else {
        text(
            24,
            24,
            &format!(
                "{} {current_folder}. {}",
                t("No local grid for folder", "Kein lokales Raster fuer Ordner"),
                t("Configure tiles in Web Admin.", "Kacheln im Web-Admin einrichten.")
            ),
            0xC2CEDA,
        );
    }
    if !grid.is_some_and(|grid| has_visible_settings(grid, width, height)) {
        let x = (width - 164).max(0);
        let y = (height - 56).max(0);
        settings_button(SETTINGS_OPEN, x, y, 156.min(width), t("Settings", "Einstellungen"));
    }
    sys::neuzeichnen(2);
}

fn settings_button(id: u32, x: i32, y: i32, width: i32, label: &str) {
    sys::knopf((x as u32) << 16 | (width - 1) as u32, (y as u32) << 16 | 39, id, 0x536579);
    text(x + 8, y + 12, &fit_text(label, ((width - 16) / 8).max(1) as usize), 0xFFFFFF);
}

fn draw_settings(
    width: i32,
    height: i32,
    autostart: bool,
    save_error: bool,
    ha_configured: bool,
    ha_config_error: bool,
    confirm_reboot: bool,
    ha_view: Option<&HaView>,
) {
    use core::sync::atomic::Ordering::Relaxed;
    let panel_width = (width - 16).min(920);
    let x = (width - panel_width) / 2;
    let y = ((height - 344) / 2).max(0);
    let half = (panel_width - 24) / 2;
    let right = x + half + 16;
    let button_width = (half - 8) / 2;
    sys::rechteck((x as u32) << 16 | panel_width as u32, (y as u32) << 16 | 344, 0x182430);
    text(x + 8, y + 8, t("Settings", "Einstellungen"), 0xFFFFFF);
    let ha = if ha_config_error {
        t("HA settings error", "HA-Einstellungsfehler")
    } else if ha_view.is_some_and(|view| view.connected) {
        t("HA connected", "HA verbunden")
    } else if ha_configured {
        t("HA configured; not connected", "HA eingerichtet; nicht verbunden")
    } else {
        t("HA not configured", "HA nicht eingerichtet")
    };
    let max = ((half - 16) / 8).max(1) as usize;
    text(x + 8, y + 38, &fit_text(ha, max), 0xE5C36A);
    text(x + 8, y + 62, &format!("{}: {width} x {height}", t("Screen", "Bildschirm")), 0xFFFFFF);
    let memory = crate::taskmanager::speicher_status();
    for (row, label, index) in [(86, "RAM", 0), (110, "PSRAM", 1)] {
        let value = memory.map_or_else(
            || format!("{label}: {}", t("unavailable", "nicht verfuegbar")),
            |stats| format!("{label}: {} / {} KiB {}", stats[index].0 / 1024, stats[index].1 / 1024, t("free", "frei")),
        );
        text(x + 8, y + row, &fit_text(&value, max), 0xFFFFFF);
    }
    let wifi = kern::wlan::zustand();
    let wifi_label = if wifi.verbunden {
        format!("Wi-Fi: {}.{}.{}.{}", wifi.ip[0], wifi.ip[1], wifi.ip[2], wifi.ip[3])
    } else {
        t("Wi-Fi: disconnected", "WLAN: getrennt").to_owned()
    };
    text(x + 8, y + 134, &fit_text(&wifi_label, max), 0xFFFFFF);
    if wifi.verbunden {
        text(x + 8, y + 158, &format!("{}: {} dBm / {}", t("Signal", "Signal"), wifi.rssi, wifi.kanal), 0xFFFFFF);
    }
    text(x + 8, y + 190, &fit_text(t("HA token stored unencrypted", "HA-Token unverschluesselt"), max), 0xE5C36A);
    if let Some(error) = ha_view.and_then(|view| view.error.as_deref()) {
        text(x + 8, y + 262, &fit_text(error, max), 0xFF8888);
    }
    if (width, height) != (1280, 800) {
        text(
            x + 8,
            y + 214,
            &fit_text(t("Native 1280 x 800 required", "Nativ 1280 x 800 erforderlich"), max),
            0xE5C36A,
        );
    }
    if save_error {
        text(x + 8, y + 238, &fit_text(t("Could not save setting", "Speichern fehlgeschlagen"), max), 0xFF8888);
    }
    let pin_label = match crate::konfig::hati_admin_pin() {
        Ok(Some(_)) => t("Admin PIN: set", "Admin-PIN: gesetzt"),
        Ok(None) => t("Admin PIN: off", "Admin-PIN: aus"),
        Err(_) => t("Admin PIN: error", "Admin-PIN: Fehler"),
    };
    settings_button(ADMIN_PIN, x + 8, y + 286, half - 8, pin_label);
    let brightness = crate::konfig::HELLIGKEIT.load(Relaxed);
    text(right, y + 8, &format!("{}: {}%", t("Brightness", "Helligkeit"), brightness * 10), 0xFFFFFF);
    settings_button(BRIGHTNESS_DOWN, right, y + 30, button_width, "-");
    settings_button(BRIGHTNESS_UP, right + button_width + 8, y + 30, button_width, "+");
    let timeout = crate::konfig::BILDSCHIRM_AUS.load(Relaxed);
    let timeout = if timeout == 0 { t("Never", "Nie").to_owned() } else { format!("{timeout} s") };
    settings_button(SCREEN_TIMEOUT, right, y + 78, half, &format!("{}: {timeout}", t("Screen off", "Bildschirm aus")));
    settings_button(
        AUTOSTART,
        right,
        y + 126,
        half,
        if autostart { t("Autostart: on", "Autostart: an") } else { t("Autostart: off", "Autostart: aus") },
    );
    settings_button(HA_CONFIG, right, y + 174, button_width, t("Set up HA", "HA einrichten"));
    settings_button(ADMIN_ACCESS, right + button_width + 8, y + 174, button_width, t("Web admin", "Web-Admin"));
    settings_button(SETTINGS_CLOSE, right, y + 222, button_width, t("Back", "Zurueck"));
    settings_button(EXIT, right + button_width + 8, y + 222, button_width, t("Exit", "Beenden"));
    settings_button(
        REBOOT,
        right,
        y + 270,
        half,
        if confirm_reboot { t("Confirm reboot", "Neustart bestaetigen") } else { t("Reboot", "Neustart") },
    );
}

fn draw_light_controls(width: i32, height: i32, entity: &str, view: Option<&HaView>) {
    let panel_width = (width - 16).min(600);
    let x = (width - panel_width) / 2;
    let y = ((height - 320) / 2).max(0);
    let half = (panel_width - 24) / 2;
    sys::rechteck((x as u32) << 16 | panel_width as u32, (y as u32) << 16 | 320, 0x182430);
    text(x + 8, y + 12, &fit_text(entity, ((panel_width - 16) / 8).max(1) as usize), 0xFFFFFF);
    let state = view.and_then(|view| view.entries.iter().find(|entry| entry.entity == entity))
        .and_then(|entry| entry.state.as_ref()).map_or("--", |state| state.state.as_str());
    text(x + 8, y + 40, &format!("{}: {state}", t("State", "Zustand")), 0xFFFFFF);
    settings_button(LIGHT_ON, x + 8, y + 72, half, t("On", "An"));
    settings_button(LIGHT_OFF, x + half + 16, y + 72, half, t("Off", "Aus"));
    settings_button(LIGHT_BRIGHTNESS, x + 8, y + 120, panel_width - 16, t("Brightness (%)", "Helligkeit (%)"));
    settings_button(LIGHT_TEMPERATURE, x + 8, y + 168, panel_width - 16, t("Color temperature (K)", "Farbtemperatur (K)"));
    settings_button(LIGHT_RGB, x + 8, y + 216, panel_width - 16, t("Color (RRGGBB)", "Farbe (RRGGBB)"));
    settings_button(LIGHT_BACK, x + 8, y + 264, panel_width - 16, t("Back", "Zurueck"));
}

fn draw_climate_controls(width: i32, height: i32, entity: &str, view: Option<&HaView>) {
    let panel_width = (width - 16).min(600);
    let x = (width - panel_width) / 2;
    let y = ((height - 240) / 2).max(0);
    let max = ((panel_width - 16) / 8).max(1) as usize;
    sys::rechteck((x as u32) << 16 | panel_width as u32, (y as u32) << 16 | 240, 0x182430);
    text(x + 8, y + 12, &fit_text(entity, max), 0xFFFFFF);
    let state = view.and_then(|view| view.entries.iter().find(|entry| entry.entity == entity))
        .and_then(|entry| entry.state.as_ref());
    let mode = state.map_or("--", |state| state.state.as_str());
    text(x + 8, y + 40, &fit_text(&format!("{}: {mode}", t("Mode", "Modus")), max), 0xFFFFFF);
    let climate = state.and_then(|state| state.climate.as_ref());
    let target = climate.map(climate_target_label).unwrap_or_else(|| "--".into());
    text(x + 8, y + 64, &fit_text(&format!("{}: {target}", t("Target", "Soll")), max), 0xFFFFFF);
    settings_button(CLIMATE_TEMPERATURE, x + 8, y + 96, panel_width - 16, t("Set temperature", "Temperatur einstellen"));
    let mode_label = climate.and_then(|climate| next_climate_mode(mode, climate))
        .map_or_else(|| t("HVAC modes unavailable", "Heizmodi nicht verfuegbar").to_owned(), |next| {
            format!("{}: {mode} -> {next}", t("Mode", "Modus"))
        });
    settings_button(CLIMATE_MODE, x + 8, y + 144, panel_width - 16, &mode_label);
    settings_button(CLIMATE_BACK, x + 8, y + 192, panel_width - 16, t("Back", "Zurueck"));
}

fn climate_target_label(climate: &ClimateState) -> String {
    match (climate.target_temp_low, climate.target_temp_high, climate.temperature) {
        (Some(low), Some(high), _) => format!("{low} - {high}"),
        (_, _, Some(value)) => value.to_string(),
        _ => "--".into(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TileRect {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

#[derive(Debug, Clone, Copy)]
struct PositionedTile<'a> {
    index: usize,
    data: &'a Value,
    rect: TileRect,
}

fn layout_tiles(grid: &Grid, width: i32, height: i32) -> Vec<PositionedTile<'_>> {
    let available_width = width - 2 * GRID_PADDING - (GRID_COLUMNS as i32 - 1) * GRID_GAP;
    let available_height = height - 2 * GRID_PADDING - (GRID_ROWS as i32 - 1) * GRID_GAP;
    if available_width < GRID_COLUMNS as i32 || available_height < GRID_ROWS as i32 {
        return Vec::new();
    }
    let cell_width = available_width / GRID_COLUMNS as i32;
    let cell_height = available_height / GRID_ROWS as i32;
    let mut occupied = [[false; GRID_COLUMNS]; GRID_ROWS];
    let mut positioned = Vec::with_capacity(grid.tiles().len());

    for (index, tile) in grid.tiles().iter().enumerate() {
        let tile_type = tile.get("type").and_then(Value::as_i64).unwrap_or(TILE_EMPTY);
        if tile_type == TILE_EMPTY {
            continue;
        }
        let col = tile.get("col").and_then(Value::as_u64).unwrap_or((index % GRID_COLUMNS) as u64) as usize;
        let row = tile.get("row").and_then(Value::as_u64).unwrap_or((index / GRID_COLUMNS) as u64) as usize;
        let span_width = tile.get("span_w").and_then(Value::as_u64).unwrap_or(1) as usize;
        let span_height = tile.get("span_h").and_then(Value::as_u64).unwrap_or(1) as usize;

        if (row..row + span_height).any(|r| (col..col + span_width).any(|c| occupied[r][c])) {
            continue;
        }
        for r in row..row + span_height {
            for c in col..col + span_width {
                occupied[r][c] = true;
            }
        }

        positioned.push(PositionedTile {
            index,
            data: tile,
            rect: TileRect {
                x: GRID_PADDING + col as i32 * (cell_width + GRID_GAP),
                y: GRID_PADDING + row as i32 * (cell_height + GRID_GAP),
                width: span_width as i32 * cell_width + (span_width as i32 - 1) * GRID_GAP,
                height: span_height as i32 * cell_height + (span_height as i32 - 1) * GRID_GAP,
            },
        });
    }
    positioned
}

fn fit_text(value: &str, max_chars: usize) -> String {
    value.chars().take_while(|character| !matches!(character, '\n' | '\r')).take(max_chars).collect()
}

fn wrap_font_text(fonts: &Fonts, value: &str, size: u32, width: i32, max_lines: usize) -> Vec<String> {
    let limit = max_lines.min(32);
    let mut lines = Vec::new();
    let mut line = String::new();
    let mut truncated = false;
    'paragraphs: for paragraph in value.split('\n') {
        let mut had_word = false;
        for word in paragraph.split_whitespace() {
            had_word = true;
            if !line.is_empty() {
                let candidate = format!("{line} {word}");
                if fonts.width(&candidate, size) <= width {
                    line = candidate;
                    continue;
                }
                lines.push(std::mem::take(&mut line));
                if lines.len() > limit { truncated = true; break 'paragraphs; }
            }
            for character in word.chars() {
                if line.chars().count() == 256 {
                    lines.push(std::mem::take(&mut line));
                    if lines.len() > limit { truncated = true; break 'paragraphs; }
                }
                line.push(character);
                if fonts.width(&line, size) > width {
                    line.pop();
                    if !line.is_empty() {
                        lines.push(std::mem::take(&mut line));
                        if lines.len() > limit { truncated = true; break 'paragraphs; }
                    }
                    line.push(character);
                    if fonts.width(&line, size) > width {
                        line.clear();
                        truncated = true;
                    }
                }
            }
        }
        if !line.is_empty() || !had_word {
            lines.push(std::mem::take(&mut line));
            if lines.len() > limit { truncated = true; break; }
        }
    }
    lines.truncate(limit);
    if truncated && let Some(last) = lines.last_mut() {
        let suffix = fonts.fit("...", size, width);
        while !last.is_empty() && fonts.width(&format!("{last}{suffix}"), size) > width {
            last.pop();
        }
        last.push_str(&suffix);
    }
    lines
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ClockOptions {
    flags: u8,
    time_format: i64,
    date_format: i64,
    weekday: bool,
    shadow: bool,
    battery: bool,
    time_alignment: i64,
    date_alignment: i64,
    time_font: i64,
    date_font: i64,
}

fn clock_bool(value: Option<&Value>, fallback: bool) -> bool {
    match value {
        Some(Value::Bool(value)) => *value,
        Some(Value::Number(value)) => match value.as_i64() {
            Some(0) => false,
            Some(1) => true,
            _ => fallback,
        },
        Some(Value::String(value)) => match value.as_str() {
            "0" | "false" => false,
            "1" | "true" => true,
            _ => fallback,
        },
        _ => fallback,
    }
}

fn clock_integer(value: Option<&Value>, fallback: i64) -> i64 {
    value
        .and_then(|value| value.as_i64().or_else(|| value.as_str().and_then(|text| text.parse().ok())))
        .unwrap_or(fallback)
}

fn clock_options(tile: &Value) -> ClockOptions {
    let raw_flags = clock_integer(tile.get("clock_flags"), clock_integer(tile.get("sensor_decimals"), 1));
    let mut flags = (raw_flags & 3) as u8;
    if tile.get("clock_show_time").is_some() || tile.get("clock_show_date").is_some() {
        flags = u8::from(clock_bool(tile.get("clock_show_time"), flags & 1 != 0))
            | (u8::from(clock_bool(tile.get("clock_show_date"), flags & 2 != 0)) << 1);
    }
    if flags == 0 {
        flags = 1;
    }
    let number = |name, default| clock_integer(tile.get(name), default);
    ClockOptions {
        flags,
        time_format: number("clock_time_format", number("sensor_gauge_min", 0)),
        date_format: number("clock_date_format", number("sensor_gauge_max", 0)),
        weekday: clock_bool(tile.get("clock_show_weekday"), false),
        shadow: clock_bool(tile.get("clock_shadow"), false),
        battery: clock_bool(tile.get("clock_show_battery"), false),
        time_alignment: number("clock_time_alignment", 1),
        date_alignment: number("clock_date_alignment", 1),
        time_font: number("key_code", 40),
        date_font: number("key_modifier", 20),
    }
}

fn format_clock_time(hour: u32, minute: u32, format: i64) -> String {
    if format == 2 {
        let display_hour = match hour % 12 {
            0 => 12,
            hour => hour,
        };
        format!("{display_hour}:{minute:02} {}", if hour < 12 { "AM" } else { "PM" })
    } else {
        format!("{hour:02}:{minute:02}")
    }
}

fn format_clock_date(year: i64, month: u32, day: u32, format: i64, weekday: Option<&str>) -> String {
    let date = match format {
        2 => format!("{month:02}/{day:02}/{year:04}"),
        3 => format!("{year:04}/{month:02}/{day:02}"),
        _ => format!("{day:02}.{month:02}.{year:04}"),
    };
    match weekday {
        Some(weekday) => format!("{weekday}, {date}"),
        None => date,
    }
}

fn clock_size(fonts: &Fonts, raw_size: i64, fallback: u32, value: &str, width: i32, height: i32) -> Option<u32> {
    let requested = Fonts::selected_size(raw_size, fallback);
    crate::hati_fonts::NATIVE_SIZES.iter().copied().rev()
        .filter(|&size| size <= requested)
        .find(|&size| fonts.width(value, size) <= width && fonts.height(size) <= height)
        .or_else(|| crate::hati_fonts::NATIVE_SIZES.iter().copied()
            .find(|&size| size <= requested && fonts.height(size) <= height))
}

fn draw_clock_text(fonts: &Fonts, rect: TileRect, value: &str, color: u32, size: u32, alignment: i64, y: i32, shadow: bool) {
    let value = fonts.fit(value, size, rect.width - 16);
    let text_width = fonts.width(&value, size);
    let x = match alignment {
        0 => rect.x + 8,
        2 => rect.x + rect.width - text_width - 8,
        _ => rect.x + (rect.width - text_width) / 2,
    };
    if shadow {
        fonts.text_size(x + 2, y + 2, &value, 0x000000, size);
    }
    fonts.text_size(x, y, &value, color, size);
}

fn draw_clock(fonts: &Fonts, tile: &Value, rect: TileRect, compact_icon: Option<(i32, i32)>) {
    let options = clock_options(tile);
    let utc = kern::zeit::unix();
    let local = kern::zeit::lokal(utc);
    let day_number = local.div_euclid(86_400);
    let seconds = local.rem_euclid(86_400) as u32;
    let (year, month, day) = kern::zeit::datum_aus_tagen(day_number);
    let weekday = if options.weekday {
        Some(match kern::zeit::wochentag(day_number) {
            0 => t("Sunday", "Sonntag"),
            1 => t("Monday", "Montag"),
            2 => t("Tuesday", "Dienstag"),
            3 => t("Wednesday", "Mittwoch"),
            4 => t("Thursday", "Donnerstag"),
            5 => t("Friday", "Freitag"),
            _ => t("Saturday", "Samstag"),
        })
    } else {
        None
    };
    let time =
        (options.flags & 1 != 0).then(|| format_clock_time(seconds / 3600, seconds / 60 % 60, options.time_format));
    let date = (options.flags & 2 != 0).then(|| format_clock_date(year, month, day, options.date_format, weekday));
    let top = if tile.get("title").and_then(Value::as_str).is_some_and(|s| !s.is_empty()) { 26 } else { 8 };
    let bottom = if options.battery { 26 } else { 8 };
    let available = (rect.height - top - bottom).max(0);
    let section = if time.is_some() && date.is_some() { available / 2 } else { available };

    let time_rect = compact_icon_line_rect(rect, compact_icon, rect.y + top, section);
    if let Some(time) = time.as_deref()
        && let Some(size) = clock_size(fonts, options.time_font, 40, time, time_rect.width - 16, section)
    {
        let y = rect.y + top + ((section - fonts.height(size)) / 2).max(0);
        draw_clock_text(fonts, time_rect, time, 0xFFFFFF, size, options.time_alignment, y, options.shadow);
    }
    let date_top = rect.y + top + if time.is_some() { section } else { 0 };
    let date_rect = compact_icon_line_rect(rect, compact_icon, date_top, section);
    if let Some(date) = date.as_deref()
        && let Some(size) = clock_size(fonts, options.date_font, 20, date, date_rect.width - 16, section)
    {
        let y = date_top + ((section - fonts.height(size)) / 2).max(0);
        draw_clock_text(fonts, date_rect, date, 0xCCCCCC, size, options.date_alignment, y, options.shadow);
    }
    if options.battery {
        let battery = crate::konfig::AKKU.load(core::sync::atomic::Ordering::Relaxed);
        let value = if battery <= 100 { format!("{battery}%") } else { "--%".to_owned() };
        let x = rect.x + (rect.width - fonts.width(&value, 14)) / 2;
        fonts.text(x, rect.y + rect.height - 22, &value, 0xCCCCCC, 1);
    }
}

fn grid_has_clock(grid: &Grid) -> bool {
    grid.tiles()
        .iter()
        .any(|tile| tile.get("type").and_then(Value::as_i64) == Some(TILE_CLOCK) && clock_options(tile).flags != 0)
}

fn clock_minute_key() -> i64 {
    kern::zeit::lokal(kern::zeit::unix()).div_euclid(60)
}

fn navigation_target(tile: &Value) -> Option<u8> {
    match tile.get("type").and_then(Value::as_i64) {
        Some(TILE_BACK) => Some(0),
        Some(TILE_NAVIGATE) => tile
            .get("navigate_target")
            .and_then(|value| value.as_i64().or_else(|| value.as_str().and_then(|text| text.parse().ok())))
            .filter(|target| (0..MAX_FOLDERS as i64).contains(target))
            .map(|target| target as u8),
        _ => None,
    }
}

fn navigation_target_for_button(grid: &Grid, button_id: u32) -> Option<u8> {
    let index = button_id.checked_sub(TILE_BUTTON_BASE)? as usize;
    grid.tiles().get(index).and_then(navigation_target)
}

fn settings_tile_for_button(grid: &Grid, button_id: u32) -> bool {
    button_id
        .checked_sub(TILE_BUTTON_BASE)
        .and_then(|index| grid.tiles().get(index as usize))
        .is_some_and(|tile| tile.get("type").and_then(Value::as_i64) == Some(TILE_SETTINGS))
}

fn has_visible_settings(grid: &Grid, width: i32, height: i32) -> bool {
    layout_tiles(grid, width, height)
        .iter()
        .any(|tile| tile.data.get("type").and_then(Value::as_i64) == Some(TILE_SETTINGS))
}

fn display_folder_name(folder_id: u8, folders: Option<&FolderList>) -> String {
    folders.and_then(|folders| folders.name(folder_id)).map(|name| fit_text(name, 30)).unwrap_or_else(|| {
        if folder_id == 0 {
            t("Home", "Startseite").to_owned()
        } else {
            format!("{} {}", t("Folder", "Ordner"), folder_id + 1)
        }
    })
}

fn normalize_ha_base_url(input: &str) -> Option<String> {
    let url = input.trim().trim_end_matches('/');
    let authority_and_path = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let authority = authority_and_path.split('/').next()?;
    if url.len() > 255
        || authority.is_empty()
        || authority.contains('@')
        || url.contains(['?', '#', '\\'])
        || !url.bytes().all(|byte| byte.is_ascii_graphic())
    {
        return None;
    }
    Some(url.to_owned())
}

fn valid_ha_token(token: &str) -> bool {
    token.len() <= 255 && token.bytes().all(|byte| byte.is_ascii_graphic())
}

fn configure_home_assistant(existing_url: Option<&str>) -> Result<Option<(String, String)>, &'static str> {
    let Some(url) = crate::dateimanager::text_dialog(
        t("Home Assistant base URL", "Home-Assistant-Adresse"),
        existing_url.unwrap_or("https://"),
    ) else {
        return Ok(None);
    };
    let Some(url) = normalize_ha_base_url(&url) else {
        return Err(t(
            "Enter a valid HTTP or HTTPS URL without user info.",
            "Gib eine gültige HTTP- oder HTTPS-Adresse ohne Zugangsdaten ein.",
        ));
    };
    if url.starts_with("http://")
        && !crate::dateimanager::frage(
            t("Unencrypted Home Assistant", "Home Assistant unverschlüsselt"),
            t(
                "HTTP exposes the token and commands. Use only a trusted network.",
                "HTTP sendet Token und Befehle unverschlüsselt. Nur in sicheren Netzen nutzen.",
            ),
            t("Continue", "Weiter"),
        )
    {
        return Ok(None);
    }
    let Some(token) = crate::dateimanager::passwort_dialog(
        t("Long-lived access token (blank clears it)", "Langzeit-Token (leer zum Löschen)"),
        "",
    ) else {
        return Ok(None);
    };
    if !valid_ha_token(&token) {
        return Err(t(
            "The token must use visible ASCII characters.",
            "Das Token darf nur sichtbare ASCII-Zeichen enthalten.",
        ));
    }
    Ok(Some((url, token)))
}

fn show_admin_access() {
    let Some(fingerprint) = crate::konfig::hati_admin_fingerprint() else {
        crate::shell::melden(
            t("HATi web admin", "HATi-Web-Admin"),
            t("Admin service is not ready yet.", "Admin-Dienst ist noch nicht bereit."),
        );
        return;
    };
    let state = kern::wlan::zustand();
    let endpoint = if state.verbunden {
        format!("https://{}.{}.{}.{}:443/admin", state.ip[0], state.ip[1], state.ip[2], state.ip[3])
    } else {
        t("WLAN is not connected.", "WLAN ist nicht verbunden.").to_owned()
    };
    let access = format!(
        "{endpoint}\nSHA-256: {}\n{}\n{}",
        &fingerprint[..32],
        &fingerprint[32..],
        t("Configure the admin PIN in Settings.", "Admin-PIN in Einstellungen setzen.")
    );
    crate::shell::melden(t("HATi web admin", "HATi-Web-Admin"), &access);
}

fn configure_admin_pin() {
    let Some(pin) = crate::dateimanager::passwort_dialog(
        t("Admin PIN: 4-8 digits; blank disables", "Admin-PIN: 4-8 Ziffern; leer schaltet aus"),
        "",
    ) else { return };
    if pin.is_empty() {
        if !crate::dateimanager::frage(
            t("Disable admin PIN", "Admin-PIN ausschalten"),
            t("Anyone on the network can change settings.", "Jeder im Netzwerk kann Einstellungen aendern."),
            t("Disable", "Ausschalten"),
        ) { return; }
    } else {
        if crate::konfig::hati_admin_pin_code(&pin).is_none() {
            crate::shell::melden(t("Admin PIN", "Admin-PIN"), t("Enter 4-8 digits.", "4-8 Ziffern eingeben."));
            return;
        }
        let Some(confirm) = crate::dateimanager::passwort_dialog(t("Repeat admin PIN", "Admin-PIN wiederholen"), "") else { return };
        if confirm != pin {
            crate::shell::melden(t("Admin PIN", "Admin-PIN"), t("PINs do not match.", "PINs stimmen nicht ueberein."));
            return;
        }
    }
    if let Err(error) = crate::konfig::hati_admin_pin_setzen((!pin.is_empty()).then_some(pin.as_str())) {
        sys::debug_text(&format!("HATi: {error}"));
        crate::shell::melden(t("Admin PIN", "Admin-PIN"), t("Could not save admin PIN.", "Admin-PIN konnte nicht gespeichert werden."));
    }
}

fn navigation_label(tile: &Value, folders: Option<&FolderList>) -> String {
    tile.get("title").and_then(Value::as_str).filter(|title| !title.is_empty()).map(str::to_owned).unwrap_or_else(
        || {
            navigation_target(tile)
                .map(|target| display_folder_name(target, folders))
                .unwrap_or_else(|| t("Folder", "Ordner").to_owned())
        },
    )
}

fn tile_entity(tile: &Value) -> Option<&str> {
    let tile_type = tile.get("type").and_then(Value::as_i64)?;
    let legacy = match tile_type {
        TILE_SENSOR => "sensor_entity",
        TILE_SCENE => "scene_alias",
        TILE_SWITCH => "switch_entity",
        TILE_CLIMATE => "climate_entity",
        TILE_WEATHER => "weather_entity",
        TILE_MEDIA => "media_entity",
        TILE_CAMERA => "camera_entity",
        TILE_WLED => "wled_entity",
        _ => return None,
    };
    let entity = tile.get("entity_id").or_else(|| tile.get(legacy));
    entity.or_else(|| if tile_type == TILE_SCENE { tile.get("scene_entity") } else { None })
        .and_then(Value::as_str)
}

fn wled_preset_entity(tile: &Value) -> Option<String> {
    if let Some(preset) = tile.get("wled_preset_entity").and_then(Value::as_str).filter(|value| !value.is_empty()) {
        return (preset.starts_with("select.") && crate::hati_ha::valid_entity_id(preset)).then(|| preset.to_owned());
    }
    let light = tile_entity(tile).filter(|entity| crate::hati_ha::valid_entity_id(entity))?;
    let name = light.strip_prefix("light.")?;
    let digits = name.trim_end_matches(|character: char| character.is_ascii_digit()).len();
    let (stem, suffix) = if digits < name.len() && digits > 0 && name.as_bytes()[digits - 1] == b'_' {
        (&name[..digits - 1], &name[digits - 1..])
    } else {
        (name, "")
    };
    let preset = format!("select.{stem}_preset{suffix}");
    crate::hati_ha::valid_entity_id(&preset).then_some(preset)
}

fn visible_entities(grid: Option<&Grid>, width: i32, height: i32) -> Vec<String> {
    let mut entities = Vec::new();
    if let Some(grid) = grid {
        for tile in layout_tiles(grid, width, height) {
            if let Some(entity) = tile_entity(tile.data)
                && crate::hati_ha::valid_entity_id(entity)
                && !entities.iter().any(|existing| existing == entity)
            {
                entities.push(entity.to_owned());
            }
            if tile.data.get("type").and_then(Value::as_i64) == Some(TILE_CLIMATE)
                && let Some(climate) = tile_entity(tile.data).filter(|entity| crate::hati_ha::valid_entity_id(entity))
                && let Some(entity) = climate.strip_prefix("climate.")
            {
                let battery = format!("sensor.{entity}_battery");
                if crate::hati_ha::valid_entity_id(&battery) && !entities.contains(&battery) {
                    entities.push(battery);
                }
            }
            if tile.data.get("type").and_then(Value::as_i64) == Some(TILE_WLED)
                && let Some(preset) = wled_preset_entity(tile.data)
                && !entities.contains(&preset)
            {
                entities.push(preset);
            }
            if tile.data.get("type").and_then(Value::as_i64) == Some(TILE_WEATHER) {
                let forecasts: &[&str] = if tile.rect.width >= 800 && tile.rect.height >= 480 {
                    &["sensor.owm_onecall_daily", "sensor.owm_onecall_hourly"]
                } else {
                    &["sensor.owm_onecall_daily"]
                };
                for &forecast in forecasts {
                    if !entities.iter().any(|entity| entity == forecast) {
                        entities.push(forecast.into());
                    }
                }
            }
        }
    }
    entities
}

fn weather_forecast_top(rect: TileRect) -> i32 {
    if rect.width >= 800 && rect.height >= 480 { rect.y + 110 } else { rect.y + rect.height - 74 }
}

fn weather_chart_points(hours: &[ForecastHour], rect: TileRect, days: usize) -> Vec<(i32, i32)> {
    let Some(first) = hours.first() else { return Vec::new() };
    if hours.len() < 2 || days == 0 || rect.width <= 0 || rect.height <= 8 { return Vec::new(); }
    let (min, max) = hours.iter().fold((first.temperature, first.temperature), |(min, max), hour| {
        (min.min(hour.temperature), max.max(hour.temperature))
    });
    let midpoint = (min + max) / 2.0;
    let range = (max - min).max(1.0);
    let min = midpoint - range / 2.0;
    let midnight = kern::zeit::lokal(first.timestamp).div_euclid(86_400) * 86_400;
    let span = days as i64 * 86_400;
    hours.iter().filter_map(|hour| {
        let offset = kern::zeit::lokal(hour.timestamp) - midnight;
        if !(0..span).contains(&offset) { return None; }
        let x = rect.x + (offset * i64::from(rect.width - 1) / span) as i32;
        let y = rect.y + rect.height - 4 - (((hour.temperature - min) / range) * f64::from(rect.height - 8)) as i32;
        Some((x, y))
    }).collect()
}

fn draw_weather_tile(fonts: &Fonts, tile: &Value, rect: TileRect, view: Option<&HaView>) {
    let inline = rect.width >= 800 && rect.height >= 480;
    if inline {
        let title = tile.get("title").and_then(Value::as_str).filter(|title| !title.is_empty()).unwrap_or("Weather");
        let title = fonts.fit(title, 14, rect.width / 2);
        fonts.text(rect.x + rect.width - 8 - fonts.width(&title, 14), rect.y + 8, &title, 0xFFFFFF, 1);
    }
    let entry = tile_entity(tile).and_then(|entity| view.and_then(|view| view.entries.iter().find(|entry| entry.entity == entity)));
    let Some(state) = entry.and_then(|entry| entry.state.as_ref()) else {
        fonts.text(rect.x + 8, rect.y + 36, &fonts.fit(t("Weather unavailable", "Wetter nicht verfuegbar"), 14, rect.width - 16), 0xE5C36A, 1);
        return;
    };
    if let Some(EntityDetail::Weather { temperature, condition }) = &state.detail {
        let value = temperature.map_or_else(|| "--".into(), |value| format!("{value:.1}"));
        let unit = state.unit.as_deref().unwrap_or("");
        if inline {
            centered_text(fonts, rect, condition, rect.y + 48, 0xFFFFFF, 1);
            centered_text(fonts, rect, &format!("{value} {unit}"), rect.y + 73, 0x4DB3FF, 1);
            let icon = match condition.as_str() {
                "sunny" => "01d", "clear-night" => "01n", "partlycloudy" => "02d",
                "cloudy" => "04d", "rainy" | "pouring" => "10d",
                "lightning" | "lightning-rainy" => "11d", "snowy" | "snowy-rainy" => "13d",
                "fog" => "50d", _ => "",
            };
            weather_icon(fonts, TileRect { x: rect.x - 24, width: 96, ..rect }, icon, rect.y + 10, 2);
        } else {
            fonts.text(rect.x + 8, rect.y + 34, &fonts.fit(&format!("{value} {unit}"), 14, rect.width - 16), 0x4DB3FF, 1);
            fonts.text(rect.x + 8, rect.y + 54, &fonts.fit(condition, 14, rect.width - 16), 0xFFFFFF, 1);
        }
    }
    let forecast = view.and_then(|view| view.entries.iter().find(|entry| entry.entity == "sensor.owm_onecall_daily"))
        .and_then(|entry| entry.state.as_ref())
        .and_then(|state| match &state.detail { Some(EntityDetail::DailyForecast(days)) => Some(days), _ => None });
    if rect.height < 120 || rect.width < 160 { return; }
    let Some(days) = forecast.filter(|days| !days.is_empty()) else {
        fonts.text(rect.x + 8, weather_forecast_top(rect), &fonts.fit(t("Forecast unavailable", "Vorhersage nicht verfuegbar"), 14, rect.width - 16), 0xA0A0A0, 1);
        return;
    };
    let count = if rect.width >= 900 { 8 } else { 4 }.min(days.len());
    let column = rect.width / count as i32;
    if inline {
        for offset in [108, 225, 355, 445] {
            fill_rect(rect.x + 8, rect.y + offset, rect.width - 16, 1, 0x3A4A5A);
        }
        let hours = view.and_then(|view| view.entries.iter().find(|entry| entry.entity == "sensor.owm_onecall_hourly"))
            .and_then(|entry| entry.state.as_ref())
            .and_then(|state| match &state.detail { Some(EntityDetail::HourlyForecast(hours)) => Some(hours.as_slice()), _ => None });
        let chart = TileRect { x: rect.x + 16, y: rect.y + 264, width: rect.width - 32, height: 60 };
        let points = hours.map_or_else(Vec::new, |hours| weather_chart_points(hours, chart, count));
        if points.len() < 2 {
            centered_text(fonts, rect, t("Hourly forecast unavailable", "Stuendliche Vorhersage nicht verfuegbar"), chart.y + 20, 0xA0A0A0, 1);
        } else {
            for segment in points.windows(2) {
                let [(x0, y0), (x1, y1)] = [segment[0], segment[1]];
                for dy in 0..3 {
                    sys::linie((x0 as u32) << 16 | x1 as u32, ((y0 + dy) as u32) << 16 | (y1 + dy) as u32, 0xFFB73B);
                }
            }
        }
    }
    for (index, day) in days.iter().take(count).enumerate() {
        let col = TileRect { x: rect.x + index as i32 * column, y: rect.y, width: column, height: rect.height };
        let weekday = kern::zeit::wochentag(kern::zeit::lokal(day.timestamp).div_euclid(86_400)) as usize;
        let name = t(["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"][weekday], ["So", "Mo", "Di", "Mi", "Do", "Fr", "Sa"][weekday]);
        centered_text(fonts, col, name, weather_forecast_top(rect), 0xFFFFFF, 1);
        if inline {
            weather_icon(fonts, col, &day.icon, rect.y + 130, 2);
            let unit = state.unit.as_deref().unwrap_or("");
            centered_text(fonts, col, &format!("{:.1} {unit}", day.high), rect.y + 232, 0x4DB3FF, 1);
            centered_text(fonts, col, &format!("{:.1} {unit}", day.low), rect.y + 335, 0x4DB3FF, 1);
            let track_x = col.x + col.width / 2 - 7;
            fill_rect(track_x, rect.y + 358, 14, 40, 0x62899A);
            if let Some(amount) = day.precipitation {
                let bar = if amount <= 0.0 { 0 } else { (amount * 4.0).round().clamp(4.0, 40.0) as i32 };
                fill_rect(track_x + 1, rect.y + 398 - bar, 12, bar, 0x2996F3);
            }
            let amount = day.precipitation.map_or_else(|| "--".into(), |value| format!("{value:.1} mm"));
            let probability = day.probability.map_or_else(|| "--".into(), |value| format!("{value:.0} %"));
            centered_text(fonts, col, &amount, rect.y + 404, 0xFFFFFF, 1);
            centered_text(fonts, col, &probability, rect.y + 423, 0xFFFFFF, 1);
        } else {
            weather_icon(fonts, col, &day.icon, rect.y + rect.height - 57, 1);
            centered_text(fonts, col, &format!("{:.1}°", day.high), rect.y + rect.height - 38, 0x4DB3FF, 1);
            centered_text(fonts, col, &format!("{:.1}°", day.low), rect.y + rect.height - 21, 0x4DB3FF, 1);
        }
    }
}

fn draw_media_tile(fonts: &Fonts, tile: &Value, rect: TileRect, view: Option<&HaView>) {
    let state = tile_entity(tile).and_then(|entity| view.and_then(|view| view.entries.iter().find(|entry| entry.entity == entity)))
        .and_then(|entry| entry.state.as_ref());
    let Some(state) = state else {
        centered_text(fonts, rect, t("Media unavailable", "Medien nicht verfuegbar"), rect.y + rect.height / 2, 0xE5C36A, 1);
        return;
    };
    if let Some(EntityDetail::Media { title, artist, volume }) = &state.detail {
        centered_text(fonts, rect, if title.is_empty() { "--" } else { title }, rect.y + rect.height / 2 - 20, 0xFFFFFF, 1);
        if rect.height >= 100 {
            centered_text(fonts, rect, artist, rect.y + rect.height / 2, 0xA0A0A0, 1);
            let label = volume.map_or_else(|| state.state.clone(), |value| format!("{}  {:.0}%", state.state, value * 100.0));
            centered_text(fonts, rect, &label, rect.y + rect.height - 30, 0xA0A0A0, 1);
        }
    }
}

fn wled_brightness(state: Option<&crate::hati_ha::EntityState>) -> Option<u32> {
    match state {
        Some(state) if state.state == "off" => Some(0),
        Some(state) if state.state == "on" => state.brightness.map(|value| (u32::from(value) * 100 + 127) / 255),
        _ => None,
    }
}

fn draw_wled_tile(fonts: &Fonts, tile: &Value, rect: TileRect, view: Option<&HaView>) {
    let max = rect.width - 16;
    let Some(entity) = tile_entity(tile).filter(|entity| entity.starts_with("light.") && crate::hati_ha::valid_entity_id(entity)) else {
        fonts.text(rect.x + 8, rect.y + 38, &fonts.fit(t("Invalid WLED entity", "Ungueltige WLED-Entitaet"), 14, max), 0xFF8888, 1);
        return;
    };
    let state = view.and_then(|view| view.entries.iter().find(|entry| entry.entity == entity))
        .and_then(|entry| entry.state.as_ref());
    let preset = wled_preset_entity(tile)
        .and_then(|id| view.and_then(|view| view.entries.iter().find(|entry| entry.entity == id)))
        .and_then(|entry| entry.state.as_ref())
        .map(|state| state.state.as_str())
        .filter(|state| !matches!(*state, "unknown" | "unavailable"));
    let label = format!("{}: {}", t("Preset", "Preset"), preset.unwrap_or("--"));
    fonts.text(rect.x + 8, rect.y + 38, &fonts.fit(&label, 14, max), 0xFFFFFF, 1);
    let brightness = wled_brightness(state);
    let label = brightness.map_or_else(|| t("Unavailable", "Nicht verfuegbar").to_owned(), |value| format!("{value}%"));
    centered_text(fonts, rect, &label, rect.y + rect.height / 2, 0xFFFFFF, 1);
    if rect.height >= 100 {
        centered_text(fonts, rect, t("Tap for light", "Licht einstellen"), rect.y + rect.height - 24, 0xA0A0A0, 1);
    }
}

fn draw_energy_tile(fonts: &Fonts, tile: &Value, rect: TileRect, view: Option<&HaView>) {
    let id = tile.get("entity_id").or_else(|| tile.get("energy_entity")).and_then(Value::as_str).unwrap_or("");
    let entry = view.and_then(|view| view.energy.iter().find(|entry| entry.id == id));
    let value = entry.and_then(|entry| entry.total).map(|total| {
        let digits = clock_integer(tile.get("sensor_decimals"), 1).clamp(0, 6) as usize;
        format!("{total:.digits$}")
    });
    let label = value.as_deref().unwrap_or_else(|| {
        if entry.is_some_and(|entry| entry.error.is_some()) { t("Unavailable", "Nicht verfuegbar") } else { "--" }
    });
    let scale = if value.is_some() && rect.width >= 96 && rect.height >= 96 { 2 } else { 1 };
    centered_text(fonts, rect, label, rect.y + (rect.height - fonts.height(Fonts::scale_size(scale))) / 2, 0xFFFFFF, scale);
    if value.is_some() && let Some(unit) = tile.get("sensor_unit").and_then(Value::as_str).filter(|unit| !unit.is_empty()) {
        let unit = fonts.fit(unit, 14, rect.width - 16);
        fonts.text(rect.x + (rect.width - 8 - fonts.width(&unit, 14)).max(0), rect.y + rect.height - 22, &unit, 0xA0A0A0, 1);
    }
}

fn climate_gauge_geometry(rect: TileRect) -> Option<(i32, i32, i32, i32)> {
    if rect.width < 240 || rect.height < 220 { return None; }
    let diameter = rect.width.min(rect.height) - 40;
    Some((rect.x + rect.width / 2, rect.y + rect.height / 2 + 4, diameter / 2, (diameter / 10).max(4)))
}

fn climate_gauge_point(rect: TileRect, temperature: f64) -> Option<(i32, i32)> {
    let (cx, cy, radius, thickness) = climate_gauge_geometry(rect)?;
    let ratio = ((temperature - 5.0) / 30.0).clamp(0.0, 1.0);
    let angle = (140.0 + ratio * 260.0).to_radians();
    let radius = f64::from(radius - thickness / 2);
    Some((cx + (radius * angle.cos()).round() as i32, cy + (radius * angle.sin()).round() as i32))
}

fn climate_single_target<'a>(tile: &'a Value, view: &'a HaView) -> Option<(&'a str, &'a ClimateState)> {
    if !view.connected || tile.get("type").and_then(Value::as_i64) != Some(TILE_CLIMATE) { return None; }
    let entity = tile_entity(tile).filter(|entity| entity.starts_with("climate.") && crate::hati_ha::valid_entity_id(entity))?;
    let state = view.entries.iter().find(|entry| entry.entity == entity)?.state.as_ref()?;
    if matches!(state.state.as_str(), "unavailable" | "unknown") { return None; }
    let climate = state.climate.as_ref()?;
    if climate.target_temp_low.is_some() && climate.target_temp_high.is_some() { return None; }
    climate.temperature.filter(|value| value.is_finite())?;
    climate_drag_limits(climate)?;
    Some((entity, climate))
}

fn climate_drag_limits(climate: &ClimateState) -> Option<(f64, f64, f64, f64)> {
    let min = climate.min_temp.unwrap_or(5.0).max(5.0);
    let max = climate.max_temp.unwrap_or(35.0).min(35.0);
    let base = climate.min_temp.unwrap_or(5.0);
    let step = climate.target_temp_step.unwrap_or(0.5);
    if !base.is_finite() || !step.is_finite() || step <= 0.0 { return None; }
    let low = ((min - base) / step - 0.000_000_1).ceil();
    let high = ((max - base) / step + 0.000_000_1).floor();
    (low.is_finite() && high.is_finite() && low <= high)
        .then_some((base, step, low, high))
}

fn climate_knob_rect(rect: TileRect, target: f64) -> Option<TileRect> {
    let (_, _, _, thickness) = climate_gauge_geometry(rect)?;
    let (x, y) = climate_gauge_point(rect, target)?;
    let radius = (thickness * 2 / 3).max(5) + 8;
    let left = (x - radius).max(rect.x);
    let top = (y - radius).max(rect.y);
    let right = (x + radius + 1).min(rect.x + rect.width);
    let bottom = (y + radius + 1).min(rect.y + rect.height);
    Some(TileRect { x: left, y: top, width: right - left, height: bottom - top })
}

fn climate_drag_temperature(rect: TileRect, point: (i32, i32), climate: &ClimateState) -> Option<f64> {
    let (cx, cy, _, _) = climate_gauge_geometry(rect)?;
    let (dx, dy) = (point.0 - cx, point.1 - cy);
    if dx == 0 && dy == 0 { return None; }
    let angle = f64::from(dy).atan2(f64::from(dx)).to_degrees();
    let progress = (angle - 140.0).rem_euclid(360.0);
    let ratio = if progress <= 260.0 { progress / 260.0 } else if progress < 310.0 { 1.0 } else { 0.0 };
    let (base, step, min, max) = climate_drag_limits(climate)?;
    let value = base + (((5.0 + ratio * 30.0 - base) / step).round().clamp(min, max) * step);
    Some((value * 1_000_000.0).round() / 1_000_000.0)
}

struct ClimateDrag {
    index: usize,
    entity: String,
    rect: TileRect,
    start: (i32, i32),
    original: f64,
    value: f64,
    climate: ClimateState,
}

#[derive(Debug, PartialEq, Eq)]
enum ClimateRedraw {
    Full,
    Tile(usize),
}

fn climate_redraw(changed: bool, previous: Option<usize>, current: Option<usize>) -> Option<ClimateRedraw> {
    if !changed { return None; }
    match (previous, current) {
        (Some(a), Some(b)) if a != b => Some(ClimateRedraw::Full),
        (Some(index), _) | (_, Some(index)) => Some(ClimateRedraw::Tile(index)),
        (None, None) => Some(ClimateRedraw::Full),
    }
}

impl ClimateDrag {
    fn begin(grid: &Grid, view: &HaView, width: i32, height: i32, point: (i32, i32)) -> Option<Self> {
        layout_tiles(grid, width, height).into_iter().find_map(|tile| {
            let (entity, climate) = climate_single_target(tile.data, view)?;
            let target = climate.temperature?;
            let knob = climate_knob_rect(tile.rect, target)?;
            if !(knob.x..knob.x + knob.width).contains(&point.0)
                || !(knob.y..knob.y + knob.height).contains(&point.1) { return None; }
            Some(Self {
                index: tile.index, entity: entity.to_owned(), rect: tile.rect, start: point,
                original: target, value: target, climate: climate.clone(),
            })
        })
    }

    fn update(&mut self, point: (i32, i32)) -> bool {
        let value = if point == self.start {
            self.original
        } else {
            let Some(value) = climate_drag_temperature(self.rect, point, &self.climate) else { return false };
            value
        };
        if value == self.value { return false; }
        self.value = value;
        true
    }

    fn command(&self, grid: &Grid, view: &HaView) -> Result<Option<Command>, &'static str> {
        if self.value == self.original { return Ok(None); }
        let current = grid.tiles().get(self.index).and_then(|tile| climate_single_target(tile, view));
        let Some((entity, climate)) = current else {
            return Err(t("Climate state unavailable", "Klimastatus nicht verfuegbar"));
        };
        if entity != self.entity || climate.temperature != Some(self.original)
            || !climate_temperature_valid(self.value, climate)
            || climate_drag_limits(climate).is_none_or(|(base, step, low, high)| {
                let index = ((self.value - base) / step).round();
                index < low || index > high || (base + index * step - self.value).abs() > 0.000_001
            })
        {
            return Err(t("Climate state changed; try again", "Klimastatus geaendert; bitte erneut versuchen"));
        }
        Ok(Some(Command::ClimateTemperature(self.value)))
    }
}

fn climate_drag_event(
    drag: &mut Option<ClimateDrag>,
    grid: Option<&Grid>,
    view: Option<&HaView>,
    enabled: bool,
    screen: (i32, i32),
    buttons: u32,
    press: Option<(i32, i32)>,
    point: (i32, i32),
) -> (bool, Option<Result<(String, Command), &'static str>>) {
    let mut redraw = false;
    if !enabled {
        return (drag.take().is_some(), None);
    }
    if buttons & (1 << 8) != 0 {
        redraw |= drag.take().is_some();
        if let (Some(grid), Some(view), Some(press)) = (grid, view, press) {
            *drag = ClimateDrag::begin(grid, view, screen.0, screen.1, press);
        }
    }
    if let Some(active) = drag.as_mut() {
        redraw |= active.update(point);
    }
    if buttons & (1 << 16) != 0 && buttons & 1 == 0
        && let Some(active) = drag.take()
    {
        let command = match (grid, view) {
            (Some(grid), Some(view)) => active.command(grid, view),
            _ => Err(t("Climate state unavailable", "Klimastatus nicht verfuegbar")),
        };
        let result = match command {
            Ok(Some(command)) => Some(Ok((active.entity, command))),
            Ok(None) => None,
            Err(error) => Some(Err(error)),
        };
        return (true, result);
    }
    (redraw, None)
}

fn climate_gauge_spans(rect: TileRect, target: Option<f64>, mut emit: impl FnMut(i32, i32, i32, u32)) {
    let Some((cx, cy, radius, thickness)) = climate_gauge_geometry(rect) else { return };
    let ratio = target.filter(|value| value.is_finite()).map(|value| ((value - 5.0) / 30.0).clamp(0.0, 1.0));
    let end = ratio.map(|ratio| {
        let angle = (140.0 + ratio * 260.0).to_radians();
        ((angle.cos() * 1_000_000.0) as i64, (angle.sin() * 1_000_000.0) as i64)
    });
    let inner = radius - thickness;
    for dy in -radius..=radius {
        let mut start = 0;
        let mut previous = None;
        for dx in -radius..=radius + 1 {
            let square = dx * dx + dy * dy;
            let within = dx <= radius && square <= radius * radius && square >= inner * inner
                && !(dy > 0 && dx.abs() * 1000 < dy * 1192);
            let active = if let (Some(ratio), Some((end_x, end_y))) = (ratio, end) {
                let from_start = -766_044i64 * i64::from(dy) - 642_788i64 * i64::from(dx);
                let to_end = i64::from(dx) * end_y - i64::from(dy) * end_x;
                ratio > 0.0 && (ratio >= 1.0 || if ratio * 260.0 <= 180.0 {
                    from_start >= 0 && to_end >= 0
                } else {
                    from_start >= 0 || to_end >= 0
                })
            } else {
                false
            };
            let color = within.then_some(if active { 0xFFB84D } else { 0x4A4A4A });
            if color != previous {
                if let Some(color) = previous { emit(cx + start, cy + dy, dx - start, color); }
                start = dx;
                previous = color;
            }
        }
    }
}

fn climate_disk(cx: i32, cy: i32, radius: i32, color: u32) {
    for dy in -radius..=radius {
        let dx = ((radius * radius - dy * dy) as f64).sqrt() as i32;
        fill_rect(cx - dx, cy + dy, dx * 2 + 1, 1, color);
    }
}

fn draw_climate_tile(fonts: &Fonts, tile: &Value, rect: TileRect, view: Option<&HaView>, preview: Option<f64>) {
    let max = rect.width - 16;
    let title = tile.get("title").and_then(Value::as_str).unwrap_or_default();
    if !title.is_empty() {
        let title = fonts.fit(title, 14, rect.width - 56);
        fonts.text(rect.x + rect.width - 8 - fonts.width(&title, 14), rect.y + 8, &title, 0xFFFFFF, 1);
    }
    let Some(entity) = tile_entity(tile)
        .filter(|entity| entity.starts_with("climate.") && crate::hati_ha::valid_entity_id(entity))
    else {
        fonts.text(rect.x + 8, rect.y + rect.height / 2 - 8, &fonts.fit(t("Invalid entity", "Ungueltige Entitaet"), 14, max), 0xFF8888, 1);
        return;
    };
    let state = view.and_then(|view| view.entries.iter().find(|entry| entry.entity == entity))
        .and_then(|entry| entry.state.as_ref());
    let Some(state) = state.filter(|state| !matches!(state.state.as_str(), "unavailable" | "unknown")) else {
        fonts.text(rect.x + 8, rect.y + rect.height / 2 - 8, &fonts.fit(t("Unavailable", "Nicht verfuegbar"), 14, max), 0xE5C36A, 1);
        return;
    };
    let Some(climate) = state.climate.as_ref() else { return };
    let active = state.state != "off";
    let color = if !active { 0x808080 } else if climate.action.as_deref() == Some("cooling") { 0x2196F3 } else { 0xFF6F22 };
    fonts.icon("thermostat", rect.x + 8, rect.y + 8, color, false);
    let single_target = if climate.target_temp_low.is_some() && climate.target_temp_high.is_some() { None } else { preview.or(climate.temperature) };
    let large = climate_gauge_geometry(rect).is_some();
    if let Some((_, _, _, thickness)) = climate_gauge_geometry(rect) {
        climate_gauge_spans(rect, single_target.filter(|_| active), |x, y, width, color| fill_rect(x, y, width, 1, color));
        if let Some((x, y)) = climate_gauge_point(rect, 5.0) {
            climate_disk(x, y, thickness / 2, if active && single_target.is_some_and(|target| target > 5.0) { 0xFFB84D } else { 0x4A4A4A });
        }
        if let Some((x, y)) = climate_gauge_point(rect, 35.0) {
            climate_disk(x, y, thickness / 2, if active && single_target.is_some_and(|target| target >= 35.0) { 0xFFB84D } else { 0x4A4A4A });
        }
        if let Some((x, y)) = single_target.and_then(|value| climate_gauge_point(rect, value)) {
            climate_disk(x, y, (thickness * 2 / 3).max(5), if active { 0xFFB84D } else { 0x808080 });
            climate_disk(x, y, (thickness * 2 / 3 - 4).max(1), 0xFFFFFF);
        }
        if let Some((x, y)) = climate.current_temperature.and_then(|value| climate_gauge_point(rect, value)) {
            climate_disk(x, y, (thickness / 2).max(4), 0xFF0000);
            climate_disk(x, y, (thickness / 2 - 5).max(1), 0xFFFFFF);
        }
    }
    let current = climate.current_temperature.map_or_else(|| "--".into(), |value| format!("{value:.1}"));
    let target = single_target.map_or_else(|| climate_target_label(climate), |value| format!("{value:.1}"));
    let scale = if large { 3 } else if rect.height >= 100 { 2 } else { 1 };
    centered_text(fonts, rect, &current, rect.y + (rect.height - fonts.height(Fonts::scale_size(scale))) / 2, 0xFFFFFF, scale);
    if rect.height >= 76 {
        centered_text(fonts, rect, &target, rect.y + rect.height / 2 + 22, 0x8A8A8A, 1);
    }
    if rect.height >= 140 {
        centered_text(fonts, rect, &state.state, rect.y + rect.height - 20, 0x8A8A8A, 1);
    }
    if let Some(name) = entity.strip_prefix("climate.") {
        let battery = format!("sensor.{name}_battery");
        if let Some(value) = view.and_then(|view| view.entries.iter().find(|entry| entry.entity == battery))
            .and_then(|entry| entry.state.as_ref())
            .map(|state| state.state.as_str())
            .filter(|value| value.parse::<f64>().is_ok_and(|value| value.is_finite() && (0.0..=100.0).contains(&value)))
        {
            let percent = value.parse::<f64>().expect("validated battery percentage");
            let color = if percent < 20.0 { 0xF44336 } else { 0xFFFFFF };
            let label = format!("{percent:.0}%");
            let x = rect.x + (rect.width - 8 - fonts.width(&label, 14)).max(0);
            fonts.text(x, rect.y + if large { 66 } else { 26 }, &label, color, 1);
            if large {
                let x = rect.x + rect.width - 32;
                fill_rect(x + 6, rect.y + 29, 8, 3, color);
                fill_rect(x, rect.y + 32, 20, 3, color);
                fill_rect(x, rect.y + 61, 20, 3, color);
                fill_rect(x, rect.y + 35, 3, 26, color);
                fill_rect(x + 17, rect.y + 35, 3, 26, color);
                let height = (percent * 0.26).round() as i32;
                fill_rect(x + 4, rect.y + 60 - height, 12, height, color);
            }
        }
    }
}

fn draw_scene_tile(fonts: &Fonts, tile: &Value, rect: TileRect) {
    let max = rect.width - 16;
    let Some(entity) = tile_entity(tile)
        .filter(|entity| (entity.starts_with("scene.") || entity.starts_with("script.")) && crate::hati_ha::valid_entity_id(entity))
    else {
        fonts.text(rect.x + 8, rect.y + rect.height / 2 - 8, &fonts.fit(t("Invalid scene/script", "Ungueltige Szene/Skript"), 14, max), 0xFF8888, 1);
        return;
    };
    if tile.get("title").and_then(Value::as_str).is_none_or(str::is_empty) {
        fonts.text(rect.x + 8, rect.y + 8, &fonts.fit(entity, 14, max), 0x8A8A8A, 1);
    }
    fonts.text(rect.x + 8, rect.y + rect.height / 2 - 8, &fonts.fit(t("Tap to run", "Zum Ausfuehren tippen"), 14, max), 0xFFFFFF, 1);
}

fn configure_live(
    client: &mut Option<HaClient>,
    grid: Option<&Grid>,
    config: Option<&(String, String)>,
) -> Result<(), String> {
    let (width, height) = crate::shell::bildschirm();
    let entities = visible_entities(grid, width, height);
    let mut energy = Vec::new();
    let mut cameras = Vec::new();
    if let Some(grid) = grid {
        for tile in layout_tiles(grid, width, height) {
            if tile.data.get("type").and_then(Value::as_i64) == Some(TILE_ENERGY)
                && let Some(id) = tile.data.get("entity_id").or_else(|| tile.data.get("energy_entity")).and_then(Value::as_str)
                    .filter(|id| crate::hati_energy::valid_id(id))
                && !energy.iter().any(|existing| existing == id)
            {
                energy.push(id.to_owned());
            }
            if tile.data.get("type").and_then(Value::as_i64) == Some(TILE_CAMERA)
                && let Some(entity) = tile_entity(tile.data).filter(|entity| entity.starts_with("camera.") && crate::hati_ha::valid_entity_id(entity))
                && !cameras.iter().any(|existing| existing == entity)
                && cameras.len() < crate::hati_camera::MAX_CAMERAS
            {
                cameras.push(entity.to_owned());
            }
        }
    }
    if config.is_none() || entities.is_empty() && energy.is_empty() && cameras.is_empty() {
        if let Some(client) = client {
            client.configure(None, &[], &[], &[])?;
        }
        return Ok(());
    }
    if client.is_none() {
        *client = Some(HaClient::start()?);
    }
    client.as_ref().expect("client just started").configure(config.cloned(), &entities, &energy, &cameras)
}

fn draw_camera_tile(fonts: &Fonts, tile: &Value, rect: TileRect, view: Option<&HaView>) {
    let entity = tile_entity(tile).filter(|entity| entity.starts_with("camera.") && crate::hati_ha::valid_entity_id(entity));
    let entry = entity.and_then(|entity| view.and_then(|view| view.cameras.iter().find(|entry| entry.entity == entity)));
    let error = if entity.is_none() {
        Some(t("Invalid camera", "Ungueltige Kamera"))
    } else if view.is_none_or(|view| !view.connected) {
        Some(t("Camera unavailable", "Kamera nicht verfuegbar"))
    } else if entry.is_none() {
        Some(t("Camera limit exceeded", "Kameralimit ueberschritten"))
    } else {
        entry.and_then(|entry| entry.error.as_deref())
    };
    if let Some(error) = error {
        fonts.text(rect.x + 8, rect.y + rect.height / 2, &fonts.fit(error, 14, rect.width - 16), 0xFF8888, 1);
        return;
    }
    let Some(frame) = entry.and_then(|entry| entry.frame.as_ref()) else {
        centered_text(fonts, rect, t("Loading camera...", "Kamera wird geladen..."), rect.y + rect.height / 2, 0xAAAAAA, 1);
        return;
    };
    let available_w = (rect.width - 8).max(0) as usize;
    let available_h = (rect.height - 32).max(0) as usize;
    if available_w == 0 || available_h == 0 { return; }
    let width = available_w.min(available_h.saturating_mul(frame.width) / frame.height).max(1);
    let height = available_h.min(width.saturating_mul(frame.height) / frame.width).max(1);
    let x = rect.x + (rect.width - width as i32) / 2;
    let y = rect.y + 28 + (available_h - height) as i32 / 2;
    let mut row = Vec::new();
    if row.try_reserve_exact(width * 2).is_err() {
        fonts.text(rect.x + 8, rect.y + rect.height / 2, &fonts.fit(t("Camera: out of memory", "Kamera: Speicher voll"), 14, rect.width - 16), 0xFF8888, 1);
        return;
    }
    row.resize(width * 2, 0);
    for dest_y in 0..height {
        let src_y = dest_y * frame.height / height;
        for dest_x in 0..width {
            let src = (src_y * frame.width + dest_x * frame.width / width) * 2;
            row[dest_x * 2..dest_x * 2 + 2].copy_from_slice(&frame.pixels[src..src + 2]);
        }
        sys::palettenbild(&row, (width as u32) << 16 | 1, (x as u32) << 16 | ((y + dest_y as i32) as u32 & 0xFFFF), 16, &[], 0);
    }
}

fn draw_ha_tile(fonts: &Fonts, tile: &Value, rect: TileRect, view: Option<&HaView>) {
    let max = rect.width - 16;
    let Some(entity) = tile_entity(tile).filter(|entity| crate::hati_ha::valid_entity_id(entity)) else {
        fonts.text(rect.x + 8, rect.y + rect.height / 2 - 8, &fonts.fit(t("Invalid entity", "Ungueltige Entitaet"), 14, max), 0xFF8888, 1);
        return;
    };
    let entry = view.and_then(|view| view.entries.iter().find(|entry| entry.entity == entity));
    if tile.get("title").and_then(Value::as_str).is_none_or(str::is_empty) {
        fonts.text(rect.x + 8, rect.y + 8, &fonts.fit(entity, 14, max), 0x8A8A8A, 1);
    }
    let Some(state) = entry.and_then(|entry| entry.state.as_ref()) else {
        let label = if entry.is_some_and(|entry| entry.error.is_some()) {
            t("State error", "Statusfehler")
        } else {
            t("Unavailable", "Nicht verfuegbar")
        };
        fonts.text(rect.x + 8, rect.y + rect.height / 2 - 8, &fonts.fit(label, 14, max), 0xE5C36A, 1);
        return;
    };
    let tile_type = tile.get("type").and_then(Value::as_i64);
    let decimals = clock_integer(tile.get("sensor_decimals"), -1);
    let value = if tile_type == Some(TILE_SENSOR) && (0..=6).contains(&decimals) {
        state.state.parse::<f64>().ok().filter(|value| value.is_finite())
            .map_or_else(|| state.state.clone(), |value| format!("{:.*}", decimals as usize, value))
    } else {
        state.state.clone()
    };
    let unit = tile.get("sensor_unit").and_then(Value::as_str).filter(|unit| !unit.is_empty())
        .or(state.unit.as_deref()).unwrap_or("");
    if tile_type == Some(TILE_SWITCH) && matches!(value.as_str(), "on" | "off") && rect.width >= 64 && rect.height >= 64 {
        let button = TileRect {
            x: rect.x + rect.width * 14 / 100,
            y: rect.y + rect.height * 50 / 100,
            width: rect.width * 72 / 100,
            height: rect.height * 44 / 100,
        };
        rounded_rect(button, button.height / 2, if value == "on" { 0x3B82F6 } else { 0x2A2A2A });
        centered_text(fonts, button, if value == "on" { "ON" } else { "OFF" }, button.y + (button.height - fonts.height(14)) / 2, 0xFFFFFF, 1);
    } else if tile_type == Some(TILE_SENSOR) {
        let scale = if rect.width >= 96 && rect.height >= 96 { 2 } else { 1 };
        centered_text(fonts, rect, &value, rect.y + (rect.height - fonts.height(Fonts::scale_size(scale))) / 2, 0xFFFFFF, scale);
        if !unit.is_empty() && rect.height >= 64 {
            let unit = fonts.fit(unit, 14, max);
            fonts.text(rect.x + (rect.width - 8 - fonts.width(&unit, 14)).max(0), rect.y + rect.height - 22, &unit, 0xA0A0A0, 1);
        }
    } else {
        fonts.text(rect.x + 8, rect.y + rect.height / 2 - 8, &fonts.fit(&value, 14, max), 0xFFFFFF, 1);
    }
    if tile_type == Some(TILE_SENSOR) && clock_integer(tile.get("sensor_display_mode"), 0) == 1
        && let Ok(value) = state.state.parse::<f64>()
    {
        let number = |name: &str, fallback| tile.get(name).and_then(|value| {
            value.as_f64().or_else(|| value.as_str().and_then(|value| value.parse::<f64>().ok()))
        }).filter(|value| value.is_finite()).unwrap_or(fallback);
        let min = number("sensor_gauge_min", 0.0);
        let max = number("sensor_gauge_max", 100.0);
        if value.is_finite() && max > min && rect.width > 16 && rect.height > 32 {
            let bar_width = rect.width - 16;
            let filled = (((value - min) / (max - min)).clamp(0.0, 1.0) * bar_width as f64) as u32;
            sys::rechteck(((rect.x + 8) as u32) << 16 | bar_width as u32, ((rect.y + rect.height - 14) as u32) << 16 | 6, 0x555555);
            if filled > 0 {
                sys::rechteck(((rect.x + 8) as u32) << 16 | filled, ((rect.y + rect.height - 14) as u32) << 16 | 6, 0x26A69A);
            }
        }
    }
}

fn draw_text_tile(fonts: &Fonts, tile: &Value, rect: TileRect, has_title: bool) {
    let raw_font = clock_integer(tile.get("text_value_font"), 0);
    let size = if matches!(raw_font, 1 | 2) { 28 } else { 20 };
    let value = tile.get("text_value").and_then(Value::as_str).filter(|value| !value.is_empty()).unwrap_or("--");
    let content_top = if has_title { 24 } else { 8 };
    let line_height = fonts.height(size) + 2;
    let content_height = (rect.height - content_top - 8).max(0);
    let max_lines = (content_height / line_height) as usize;
    if max_lines == 0 { return; }
    let lines = wrap_font_text(fonts, value, size, (rect.width - 16).max(0), max_lines);
    let total_height = lines.len() as i32 * line_height;
    let y = rect.y + content_top + ((content_height - total_height) / 2).max(0);

    for (index, line) in lines.iter().enumerate() {
        let text_width = fonts.width(line, size);
        let x = rect.x + ((rect.width - text_width) / 2).max(8);
        fonts.text_size(x, y + index as i32 * line_height, line, 0xFFFFFF, size);
    }
}

fn tile_icon_name<'a>(tile: &'a Value, folders: Option<&'a FolderList>) -> Option<&'a str> {
    let tile_type = tile.get("type").and_then(Value::as_i64).unwrap_or(TILE_EMPTY);
    if let Some(name) = tile.get("icon_name").and_then(Value::as_str).filter(|name| !name.trim().is_empty()) {
        return Some(name);
    }
    if tile_type == TILE_NAVIGATE {
        let id = navigation_target(tile)?;
        if let Some(name) = folders.and_then(|folders| {
            folders.entries().iter()
                .find(|folder| folder.get("id").and_then(Value::as_u64) == Some(u64::from(id)))?
                .get("icon_name").and_then(Value::as_str)
                .filter(|name| !name.trim().is_empty())
        }) {
            return Some(name);
        }
    }
    match tile_type {
        TILE_SENSOR => Some("thermometer"),
        TILE_SCENE => Some("play-circle"),
        TILE_SWITCH | TILE_WLED => Some("lightbulb"),
        TILE_NAVIGATE => Some("folder"),
        TILE_SETTINGS => Some("cog"),
        TILE_BACK => Some("arrow-left"),
        TILE_CLOCK => Some("clock-outline"),
        TILE_WEATHER => Some("thermometer"),
        TILE_ENERGY => Some("flash"),
        TILE_MEDIA => Some("television"),
        TILE_ANIMATE => Some("animation-outline"),
        TILE_CLIMATE => Some("thermostat"),
        TILE_CAMERA => Some("video"),
        TILE_COVER => Some("window-shutter"),
        _ => None,
    }
}

fn tile_icon_position(rect: TileRect) -> Option<(i32, i32, bool)> {
    if rect.width >= 96 && rect.height >= 112 {
        Some((rect.x + rect.width - 40, rect.y + 12, false))
    } else if rect.width >= 48 && rect.height >= 40 {
        Some((rect.x + rect.width - 20, rect.y + 4, true))
    } else {
        None
    }
}

fn tile_icon_content(rect: TileRect, tile_type: i64, icon_visible: bool, small: bool) -> TileRect {
    if icon_visible && !small && !matches!(tile_type, TILE_SENSOR | TILE_SWITCH) {
        TileRect { width: rect.width - 40, ..rect }
    } else {
        rect
    }
}

fn compact_icon_line_rect(rect: TileRect, icon: Option<(i32, i32)>, y: i32, height: i32) -> TileRect {
    if let Some((icon_x, icon_y)) = icon
        && height > 0 && y < icon_y + 16 && y + height > icon_y
    {
        TileRect { width: (icon_x - rect.x + 8).clamp(0, rect.width), ..rect }
    } else {
        rect
    }
}

fn settings_battery_y(rect: TileRect, icon_visible: bool) -> i32 {
    if icon_visible { rect.y + rect.height - 22 } else { rect.y + 8 }
}

fn tile_background_color(tile: &Value, tile_type: i64) -> u32 {
    tile.get("bg_color")
        .and_then(Value::as_u64)
        .filter(|value| *value <= 0xFF_FFFF)
        .filter(|value| *value != 0)
        .map_or_else(
            || match tile_type {
                TILE_NAVIGATE => 0x001A_2A3A,
                TILE_SENSOR => 0x001E_3A5F,
                TILE_SWITCH => 0x002E_4A1E,
                TILE_SCENE => 0x003A_2E1E,
                TILE_CLOCK => 0x001A_1A2E,
                TILE_WEATHER => 0x001A_3A4A,
                TILE_ENERGY => 0x003A_2A0A,
                TILE_MEDIA => 0x002A_1A3A,
                TILE_CLIMATE => 0x002A_1A1A,
                TILE_DART => 0x003A_1E24,
                TILE_WLED => 0x0020_2E3A,
                _ => 0x0035_3535,
            },
            |value| value as u32,
        )
}

fn redraw_climate_tile(fonts: &Fonts, grid: &Grid, index: usize, view: Option<&HaView>, drag: Option<&ClimateDrag>) -> bool {
    let (width, height) = crate::shell::bildschirm();
    let Some(tile) = layout_tiles(grid, width, height).into_iter().find(|tile| {
        tile.index == index && tile.data.get("type").and_then(Value::as_i64) == Some(TILE_CLIMATE)
    }) else { return false };
    let rect = tile.rect;
    sys::neuzeichnen(3);
    fonts.set_clip(Some((rect.x, rect.y, rect.width, rect.height)));
    rounded_rect(rect, 10, tile_background_color(tile.data, TILE_CLIMATE));
    let preview = drag.filter(|drag| drag.index == index).map(|drag| drag.value);
    draw_climate_tile(fonts, tile.data, rect, view, preview);
    fonts.set_clip(None);
    sys::neuzeichnen(2);
    true
}

fn draw_grid(fonts: &Fonts, grid: &Grid, width: i32, height: i32, folders: Option<&FolderList>, ha_view: Option<&HaView>, climate_drag: Option<&ClimateDrag>) {
    for positioned in layout_tiles(grid, width, height) {
        let tile_type = positioned.data.get("type").and_then(Value::as_i64).unwrap_or(TILE_EMPTY);
        let rect = positioned.rect;
        fonts.set_clip(Some((rect.x, rect.y, rect.width, rect.height)));
        let color = tile_background_color(positioned.data, tile_type);
        rounded_rect(rect, 10, color);

        let icon_position = tile_icon_position(rect);
        let icon_visible = !matches!(tile_type, TILE_WEATHER | TILE_ENERGY | TILE_MEDIA | TILE_DART | TILE_CAMERA | TILE_CLIMATE | TILE_WLED) && tile_icon_name(positioned.data, folders).is_some_and(|icon_name| {
            icon_position.is_some_and(|(x, y, small)| fonts.icon(icon_name, x, y, 0xFFFFFF, small))
        });
        let small_icon = icon_position.is_some_and(|(_, _, small)| small);
        let compact_icon = icon_position.and_then(|(x, y, small)| (icon_visible && small).then_some((x, y)));
        let icon_space = if icon_visible { if small_icon { 24 } else { 40 } } else { 0 };
        let content = tile_icon_content(rect, tile_type, icon_visible, small_icon);
        let max_width = content.width - 16;
        let title = positioned.data.get("title").and_then(Value::as_str).unwrap_or_default();
        if !title.is_empty() && !matches!(tile_type, TILE_DART | TILE_CLIMATE) && !(tile_type == TILE_WEATHER && rect.width >= 800 && rect.height >= 480) {
            fonts.text(rect.x + 8, rect.y + 8, &fonts.fit(title, 14, rect.width - 16 - icon_space), if tile_type == TILE_SWITCH { 0xFFFFFF } else { 0x8A8A8A }, 1);
        }

        if tile_type == TILE_SENSOR || tile_type == TILE_SWITCH {
            draw_ha_tile(fonts, positioned.data, content, ha_view);
        } else if tile_type == TILE_SCENE {
            draw_scene_tile(fonts, positioned.data, content);
        } else if tile_type == TILE_CLIMATE {
            let preview = climate_drag.filter(|drag| drag.index == positioned.index).map(|drag| drag.value);
            draw_climate_tile(fonts, positioned.data, content, ha_view, preview);
        } else if tile_type == TILE_TEXT {
            draw_text_tile(fonts, positioned.data, content, !title.is_empty());
        } else if tile_type == TILE_DART {
            draw_dart_tile(fonts, rect, title);
        } else if tile_type == TILE_WEATHER {
            draw_weather_tile(fonts, positioned.data, rect, ha_view);
        } else if tile_type == TILE_MEDIA {
            draw_media_tile(fonts, positioned.data, rect, ha_view);
        } else if tile_type == TILE_WLED {
            draw_wled_tile(fonts, positioned.data, rect, ha_view);
        } else if tile_type == TILE_ENERGY {
            draw_energy_tile(fonts, positioned.data, rect, ha_view);
        } else if tile_type == TILE_CAMERA {
            draw_camera_tile(fonts, positioned.data, rect, ha_view);
        } else if tile_type == TILE_CLOCK {
            draw_clock(fonts, positioned.data, content, compact_icon);
        } else if tile_type == TILE_NAVIGATE {
            let label = navigation_label(positioned.data, folders);
            let hint_y = rect.y + rect.height / 2 + 8;
            let mut label_y = rect.y + rect.height / 2 - 16;
            if let Some((_, icon_y)) = compact_icon
                && label_y < icon_y + 16 && icon_y + 16 + fonts.height(14) <= hint_y
            {
                label_y = icon_y + 16;
            }
            let label_rect = compact_icon_line_rect(content, compact_icon, label_y, fonts.height(14));
            let label = fonts.fit(&label, 14, label_rect.width - 16);
            fonts.text(rect.x + 8, label_y, &label, 0xFFFFFF, 1);
            let hint = if navigation_target(positioned.data).is_some() {
                t("Tap to open", "Zum Oeffnen tippen")
            } else {
                t("Invalid folder", "Ungueltiger Ordner")
            };
            fonts.text(rect.x + 8, hint_y, &fonts.fit(hint, 14, max_width), 0x8A8A8A, 1);
        } else if tile_type == TILE_SETTINGS {
            let label = if title.is_empty() { t("Settings", "Einstellungen") } else { title };
            fonts.text(rect.x + 8, rect.y + rect.height / 2 - 8, &fonts.fit(label, 14, max_width), 0xFFFFFF, 1);
            let battery = crate::konfig::AKKU.load(core::sync::atomic::Ordering::Relaxed);
            let value = if battery <= 100 { format!("{battery}%") } else { "--%".to_owned() };
            let color = match battery {
                81..=100 => 0x50D888,
                30..=80 => 0xFFFFFF,
                10..=29 => 0xE5C36A,
                0..=9 => 0xFF8888,
                _ => 0xFFFFFF,
            };
            let battery_y = settings_battery_y(rect, icon_visible);
            fonts.text(rect.x + (rect.width - 8 - fonts.width(&value, 14)).max(0), battery_y, &value, color, 1);
        } else if tile_type == TILE_BACK {
            let label = positioned
                .data
                .get("title")
                .and_then(Value::as_str)
                .filter(|title| !title.is_empty())
                .unwrap_or("Back");
            let label = fonts.fit(label, 14, max_width);
            fonts.text(rect.x + 8, rect.y + rect.height / 2 - 8, &label, 0xFFFFFF, 1);
        } else {
            let label = format!("Type {tile_type} - not implemented");
            fonts.text(rect.x + 8, rect.y + rect.height / 2 - 8, &fonts.fit(&label, 14, max_width), 0xC2CEDA, 1);
        }
        if navigation_target(positioned.data).is_some()
            || matches!(tile_type, TILE_SETTINGS | TILE_SWITCH | TILE_SCENE | TILE_CLIMATE | TILE_DART)
        {
            sys::knopf(
                (rect.x as u32) << 16 | (rect.width - 1) as u32,
                (rect.y as u32) << 16 | (rect.height - 1) as u32,
                0x4000_0000 | (TILE_BUTTON_BASE + positioned.index as u32),
                0,
            );
        }
        if let Some((_, climate)) = ha_view.and_then(|view| climate_single_target(positioned.data, view))
            && let Some(target) = climate_drag.filter(|drag| drag.index == positioned.index).map(|drag| drag.value).or(climate.temperature)
            && let Some(knob) = climate_knob_rect(rect, target)
        {
            sys::knopf(
                (knob.x as u32) << 16 | (knob.width - 1) as u32,
                (knob.y as u32) << 16 | (knob.height - 1) as u32,
                0x4000_0000 | (CLIMATE_KNOB_BUTTON_BASE + positioned.index as u32),
                0,
            );
        }
        if tile_type == TILE_SWITCH
            && tile_entity(positioned.data).is_some_and(|entity| entity.starts_with("light."))
            && rect.width >= 48 && rect.height >= 48
        {
            let x = rect.x + rect.width - 48;
            let y = rect.y + rect.height - 40;
            sys::knopf((x as u32) << 16 | 47, (y as u32) << 16 | 39, LIGHT_BUTTON_BASE + positioned.index as u32, 0x536579);
            fonts.text(x + 12, y + 12, "...", 0xFFFFFF, 1);
        }
        if tile_type == TILE_WLED && tile_entity(positioned.data)
            .is_some_and(|entity| entity.starts_with("light.") && crate::hati_ha::valid_entity_id(entity))
        {
            sys::knopf(
                (rect.x as u32) << 16 | (rect.width - 1) as u32,
                (rect.y as u32) << 16 | (rect.height - 1) as u32,
                0x4000_0000 | (LIGHT_BUTTON_BASE + positioned.index as u32),
                0,
            );
        }
    }
    fonts.set_clip(None);
}

fn load_device_grid(store: &Store, folder_id: u8) -> Result<Option<Grid>, String> {
    let Some(data) = store.read_grid_json(folder_id).map_err(|error| error.to_string())? else {
        return Ok(None);
    };
    Grid::from_json(&data).map(Some).map_err(|error| error.to_string())
}

fn load_device_folders(store: &Store) -> Option<FolderList> {
    let data = match store.read_folder_list_json() {
        Ok(Some(data)) => data,
        Ok(None) => return None,
        Err(error) => {
            sys::debug_text(&format!("HATi preview: could not read folder metadata: {error}"));
            return None;
        }
    };
    match FolderList::from_json(&data) {
        Ok(folders) => Some(folders),
        Err(error) => {
            sys::debug_text(&format!("HATi preview: invalid folder metadata: {error}"));
            None
        }
    }
}

fn light_command_dialog(id: u32, state: Option<&crate::hati_ha::EntityState>) -> Result<Option<LightCommand>, &'static str> {
    let invalid = t("Invalid light setting.", "Ungueltige Licht-Einstellung.");
    match id {
        LIGHT_ON => Ok(Some(LightCommand::TurnOn)),
        LIGHT_OFF => Ok(Some(LightCommand::TurnOff)),
        LIGHT_BRIGHTNESS => {
            let current = state.and_then(|state| state.brightness)
                .map(|value| ((u32::from(value) * 100 + 127) / 255).max(1).to_string()).unwrap_or_default();
            let Some(value) = crate::dateimanager::text_dialog(t("Brightness (1-100%)", "Helligkeit (1-100%)"), &current) else { return Ok(None) };
            let value = value.parse::<u8>().ok().filter(|value| (1..=100).contains(value)).ok_or(invalid)?;
            Ok(Some(LightCommand::Brightness(value)))
        }
        LIGHT_TEMPERATURE => {
            let current = state.and_then(|state| state.color_temperature).map(|value| value.to_string()).unwrap_or_default();
            let Some(value) = crate::dateimanager::text_dialog(t("Color temperature (K)", "Farbtemperatur (K)"), &current) else { return Ok(None) };
            let value = value.parse::<u16>().ok().filter(|value| *value > 0).ok_or(invalid)?;
            Ok(Some(LightCommand::ColorTemperature(value)))
        }
        LIGHT_RGB => {
            let current = state.and_then(|state| state.rgb).map(|[r, g, b]| format!("{r:02X}{g:02X}{b:02X}")).unwrap_or_default();
            let Some(value) = crate::dateimanager::text_dialog(t("Color (RRGGBB)", "Farbe (RRGGBB)"), &current) else { return Ok(None) };
            let value = value.strip_prefix('#').unwrap_or(&value);
            if value.len() != 6 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) { return Err(invalid); }
            let rgb = u32::from_str_radix(value, 16).map_err(|_| invalid)?;
            Ok(Some(LightCommand::Rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)))
        }
        _ => Err(invalid),
    }
}

fn climate_temperature_valid(value: f64, climate: &ClimateState) -> bool {
    value.is_finite()
        && climate.min_temp.is_none_or(|minimum| value >= minimum)
        && climate.max_temp.is_none_or(|maximum| value <= maximum)
        && !matches!((climate.min_temp, climate.max_temp), (Some(min), Some(max)) if min > max)
}

fn next_climate_mode<'a>(current: &str, climate: &'a ClimateState) -> Option<&'a str> {
    if climate.modes.is_empty() {
        return None;
    }
    let next = (climate.modes.iter().position(|mode| mode == current)? + 1) % climate.modes.len();
    Some(&climate.modes[next])
}

fn climate_command_dialog(id: u32, state: Option<&crate::hati_ha::EntityState>) -> Result<Option<Command>, &'static str> {
    let unavailable = t("Climate state unavailable", "Klimastatus nicht verfuegbar");
    let invalid = t("Invalid temperature or outside supported limits", "Ungueltige Temperatur oder ausserhalb der Grenzen");
    let state = state.filter(|state| !matches!(state.state.as_str(), "unavailable" | "unknown")).ok_or(unavailable)?;
    let climate = state.climate.as_ref().ok_or(unavailable)?;
    match id {
        CLIMATE_MODE => {
            let mode = next_climate_mode(&state.state, climate)
                .ok_or(t("HVAC modes unavailable", "Heizmodi nicht verfuegbar"))?;
            Ok(Some(Command::ClimateMode(mode.to_owned())))
        }
        CLIMATE_TEMPERATURE => {
            if let (Some(low), Some(high)) = (climate.target_temp_low, climate.target_temp_high) {
                let Some(low) = crate::dateimanager::text_dialog(t("Low target", "Unterer Sollwert"), &low.to_string()) else { return Ok(None) };
                let Some(high) = crate::dateimanager::text_dialog(t("High target", "Oberer Sollwert"), &high.to_string()) else { return Ok(None) };
                let low = low.parse::<f64>().map_err(|_| invalid)?;
                let high = high.parse::<f64>().map_err(|_| invalid)?;
                if !climate_temperature_valid(low, climate) || !climate_temperature_valid(high, climate) || low > high {
                    return Err(invalid);
                }
                Ok(Some(Command::ClimateRange { low, high }))
            } else if let Some(target) = climate.temperature {
                let Some(value) = crate::dateimanager::text_dialog(t("Target temperature", "Solltemperatur"), &target.to_string()) else { return Ok(None) };
                let value = value.parse::<f64>().map_err(|_| invalid)?;
                if !climate_temperature_valid(value, climate) { return Err(invalid); }
                Ok(Some(Command::ClimateTemperature(value)))
            } else {
                Err(t("Target temperature unavailable", "Solltemperatur nicht verfuegbar"))
            }
        }
        _ => Err(invalid),
    }
}

fn run_dart(start: fn(&str, &str) -> i32) -> Result<(), String> {
    if sys::fensterebene(2, u32::MAX, 0) == 0 {
        return Err(t("Could not suspend the HATi window", "HATi-Fenster konnte nicht angehalten werden").into());
    }
    let result = start(DART_APP, "");
    let error = if result <= 0 {
        Some(crate::dateimanager::startfehler("hatidart.eapp", result))
    } else {
        let pid = result as u32;
        while kern::liste().iter().any(|process| process.pid == pid) {
            sys::warten(5);
        }
        // Process removal and writing the exit record are separate cleanup steps.
        let mut end = kern::ende_von(pid);
        for _ in 0..20 {
            if end.is_some() { break; }
            sys::warten(1);
            end = kern::ende_von(pid);
        }
        match end {
            Some(kern::Ende::Normal | kern::Ende::Beendet) => None,
            Some(reason) => {
                sys::debug_text(&format!("HATi Dart ended: {reason:?}"));
                Some(t("Dart failed or crashed; see the system log.", "Dart ist fehlgeschlagen oder abgestuerzt; siehe Systemprotokoll.").into())
            }
            None => {
                sys::debug_text("HATi Dart: exit status unavailable");
                Some(t("Dart exit status unavailable; see the system log.", "Dart-Endestatus nicht verfuegbar; siehe Systemprotokoll.").into())
            }
        }
    };
    while sys::knopf_id() != 1 {}
    sys::maus(3);
    sys::druck_lage_holen();
    if sys::fensterebene(2, u32::MAX, 1) == 0 {
        sys::debug_text("HATi: could not restore window level after Dart");
        return Err(t("Could not restore the HATi window", "HATi-Fenster konnte nicht wiederhergestellt werden").into());
    }
    error.map_or(Ok(()), Err)
}

pub fn programm() {
    programm_mit(&Store::device(), kern::datei::starten);
}

fn programm_mit(store: &Store, start_dart: fn(&str, &str) -> i32) {
    let fonts = Fonts::load(Path::new("/daten/fonts"));
    let start = sys::zeit_ns();
    let mut taskbar = loop {
        match taskbar_state() {
            None => break None,
            Some((pid, true)) => break Some(pid),
            Some((_, false)) => {}
        }
        if sys::zeit_ns().saturating_sub(start) >= 5_000_000_000 {
            sys::debug_text("HATi preview: taskbar did not become ready");
            crate::shell::melden(
                t("HATi preview not started", "HATi-Vorschau nicht gestartet"),
                t("The desktop taskbar is not ready.", "Die Taskleiste ist nicht bereit."),
            );
            return;
        }
        sys::warten(2);
    };
    let mut autostart = crate::konfig::hati_autostart();
    let mut save_error = false;
    let (mut ha_config, mut ha_config_error) = match crate::konfig::hati_home_assistant() {
        Ok(config) => (config, false),
        Err(error) => {
            sys::debug_text(&format!("HATi preview: invalid Home Assistant settings: {error}"));
            (None, true)
        }
    };
    let folders = load_device_folders(store);
    let mut current_folder = 0;
    let (mut grid, mut grid_error) = match load_device_grid(store, current_folder) {
        Ok(grid) => (grid, None),
        Err(error) => {
            sys::debug_text(&format!("HATi preview: could not load folder-0 grid: {error}"));
            (None, Some(error))
        }
    };
    let mut has_clock = grid.as_ref().is_some_and(grid_has_clock);
    let mut last_clock_minute = clock_minute_key();
    let mut settings_open = false;
    let mut confirm_reboot = false;
    let mut light_entity: Option<String> = None;
    let mut climate_entity: Option<String> = None;
    let mut climate_drag: Option<ClimateDrag> = None;
    let mut dart_error: Option<String> = None;
    let mut ha_client = None;
    if let Err(error) = configure_live(&mut ha_client, grid.as_ref(), ha_config.as_ref()) {
        sys::debug_text(&format!("HATi: {error}"));
        crate::shell::melden(t("Home Assistant", "Home Assistant"), &error);
    }
    let mut ha_view = ha_client.as_ref().map(HaClient::view);
    let mut last_settings_refresh = sys::zeit_ns();
    let mut last_config_refresh = sys::zeit_ns();
    sys::maske(0x27);
    draw(
        &fonts,
        autostart,
        save_error,
        ha_config.is_some(),
        ha_config_error,
        true,
        current_folder,
        folders.as_ref(),
        grid.as_ref(),
        grid_error.as_deref(),
        settings_open,
        confirm_reboot,
        ha_view.as_ref(),
        light_entity.as_deref(),
        climate_entity.as_deref(),
        climate_drag.as_ref(),
        dart_error.as_deref(),
    );
    loop {
        let mut redraw = false;
        let mut tile_redraw = None;
        match sys::warte_ereignis_max(25) {
            0 => {
                if climate_drag.is_some() && sys::maus(2) & 1 == 0 {
                    tile_redraw = climate_drag.take().map(|drag| drag.index);
                }
                if sys::zeit_ns().saturating_sub(last_config_refresh) >= 2_000_000_000 {
                    last_config_refresh = sys::zeit_ns();
                    match crate::konfig::hati_home_assistant() {
                        Ok(config) if config != ha_config || ha_config_error => {
                            ha_config = config;
                            ha_config_error = false;
                            if let Err(error) = configure_live(&mut ha_client, grid.as_ref(), ha_config.as_ref()) {
                                sys::debug_text(&format!("HATi: {error}"));
                                crate::shell::melden(t("Home Assistant", "Home Assistant"), &error);
                            }
                            redraw = true;
                        }
                        Err(error) if !ha_config_error => {
                            sys::debug_text(&format!("HATi: invalid Home Assistant settings: {error}"));
                            ha_config_error = true;
                            ha_config = None;
                            if let Err(error) = configure_live(&mut ha_client, grid.as_ref(), None) {
                                sys::debug_text(&format!("HATi: {error}"));
                            }
                            redraw = true;
                        }
                        _ => {}
                    }
                }
                if let Some((pid, true)) = taskbar_state()
                    && taskbar != Some(pid)
                {
                    sys::fensterebene(2, u32::MAX, 1);
                    taskbar = Some(pid);
                }
                if settings_open && sys::zeit_ns().saturating_sub(last_settings_refresh) >= 2_000_000_000 {
                    last_settings_refresh = sys::zeit_ns();
                    redraw = true;
                } else if !settings_open && light_entity.is_none() && climate_entity.is_none() && has_clock {
                    let minute = clock_minute_key();
                    if minute != last_clock_minute {
                        last_clock_minute = minute;
                        redraw = true;
                    }
                }
            }
            1 => redraw = true,
            3 => {
                let button_id = sys::knopf_id() >> 8;
                if button_id != REBOOT {
                    redraw = confirm_reboot;
                    confirm_reboot = false;
                }
                match button_id {
                    DART_ERROR_CLOSE if dart_error.is_some() => {
                        dart_error = None;
                        redraw = true;
                    }
                    EXIT if settings_open => return,
                    SETTINGS_OPEN if !settings_open && light_entity.is_none() && climate_entity.is_none() => {
                        settings_open = true;
                        redraw = true;
                    }
                    SETTINGS_CLOSE if settings_open => {
                        settings_open = false;
                        redraw = true;
                    }
                    REBOOT if settings_open => {
                        if confirm_reboot {
                            crate::shell::starten("@neustart");
                            confirm_reboot = false;
                        } else {
                            confirm_reboot = true;
                        }
                        redraw = true;
                    }
                    ADMIN_ACCESS if settings_open => show_admin_access(),
                    ADMIN_PIN if settings_open => {
                        configure_admin_pin();
                        redraw = true;
                    }
                    HA_CONFIG if settings_open => {
                        match configure_home_assistant(ha_config.as_ref().map(|(url, _)| url.as_str())) {
                            Ok(Some((url, token))) => {
                                let configured = !token.is_empty();
                                let (stored_url, stored_token) =
                                    if configured { (url.as_str(), token.as_str()) } else { ("", "") };
                                if crate::konfig::hati_home_assistant_setzen(stored_url, stored_token) {
                                    ha_config = configured.then_some((url, token));
                                    ha_config_error = false;
                                    if let Err(error) = configure_live(&mut ha_client, grid.as_ref(), ha_config.as_ref()) {
                                        sys::debug_text(&format!("HATi: {error}"));
                                        crate::shell::melden(t("Home Assistant", "Home Assistant"), &error);
                                    }
                                } else {
                                    ha_config_error = true;
                                    sys::debug_text("HATi preview: could not save Home Assistant settings");
                                }
                            }
                            Ok(None) => {}
                            Err(error) => {
                                ha_config_error = true;
                                crate::shell::melden(
                                    t("Home Assistant settings", "Home-Assistant-Einstellungen"),
                                    error,
                                );
                            }
                        }
                        redraw = true;
                    }
                    AUTOSTART if settings_open => {
                        if crate::konfig::hati_autostart_setzen(!autostart) {
                            autostart = !autostart;
                            save_error = false;
                        } else {
                            save_error = true;
                            sys::debug_text("HATi preview: could not save autostart setting");
                        }
                        redraw = true;
                    }
                    BRIGHTNESS_DOWN | BRIGHTNESS_UP if settings_open => {
                        use core::sync::atomic::Ordering::Relaxed;
                        let current = crate::konfig::HELLIGKEIT.load(Relaxed);
                        let next = if button_id == BRIGHTNESS_DOWN {
                            current.saturating_sub(1).max(1)
                        } else {
                            current.saturating_add(1).min(10)
                        };
                        if next != current {
                            save_error = !crate::konfig::helligkeit_setzen(next);
                            if save_error {
                                sys::debug_text("HATi preview: could not save brightness");
                            }
                        }
                        redraw = true;
                    }
                    SCREEN_TIMEOUT if settings_open => {
                        use core::sync::atomic::Ordering::Relaxed;
                        let current = crate::konfig::BILDSCHIRM_AUS.load(Relaxed);
                        let options = &crate::konfig::AUS_WAHL;
                        let next = options
                            .iter()
                            .position(|&value| value == current)
                            .map_or(0, |index| (index + 1) % options.len());
                        save_error = !crate::konfig::bildschirm_aus_setzen(options[next]);
                        if save_error {
                            sys::debug_text("HATi preview: could not save screen timeout");
                        }
                        redraw = true;
                    }
                    LIGHT_BACK if light_entity.is_some() => {
                        light_entity = None;
                        redraw = true;
                    }
                    CLIMATE_BACK if climate_entity.is_some() => {
                        climate_entity = None;
                        redraw = true;
                    }
                    CLIMATE_TEMPERATURE | CLIMATE_MODE if climate_entity.is_some() => {
                        let entity = climate_entity.as_deref().expect("checked above");
                        let state = ha_view.as_ref().and_then(|view| view.entries.iter().find(|entry| entry.entity == entity))
                            .and_then(|entry| entry.state.as_ref());
                        match climate_command_dialog(button_id, state) {
                            Ok(Some(command)) => {
                                let result = ha_client.as_ref()
                                    .ok_or_else(|| t("Home Assistant is not connected", "Home Assistant ist nicht verbunden").to_owned())
                                    .and_then(|client| client.command(entity, command));
                                if let Err(error) = result { crate::shell::melden(t("Home Assistant", "Home Assistant"), &error); }
                            }
                            Ok(None) => {}
                            Err(error) => crate::shell::melden(t("Climate", "Klima"), error),
                        }
                        redraw = true;
                    }
                    LIGHT_ON | LIGHT_OFF | LIGHT_BRIGHTNESS | LIGHT_TEMPERATURE | LIGHT_RGB
                        if light_entity.is_some() =>
                    {
                        let entity = light_entity.as_deref().expect("checked above");
                        let state = ha_view.as_ref().and_then(|view| view.entries.iter().find(|entry| entry.entity == entity))
                            .and_then(|entry| entry.state.as_ref());
                        match light_command_dialog(button_id, state) {
                            Ok(Some(command)) => {
                                let result = ha_client.as_ref().ok_or_else(|| t("Home Assistant is not connected", "Home Assistant ist nicht verbunden").to_owned())
                                    .and_then(|client| client.command(entity, command));
                                if let Err(error) = result { crate::shell::melden(t("Home Assistant", "Home Assistant"), &error); }
                            }
                            Ok(None) => {}
                            Err(error) => crate::shell::melden(t("Light settings", "Licht-Einstellungen"), error),
                        }
                        redraw = true;
                    }
                    button_id if !settings_open && light_entity.is_none() && climate_entity.is_none()
                        && button_id >= LIGHT_BUTTON_BASE && button_id < LIGHT_BUTTON_BASE + MAX_TILES as u32 =>
                    {
                        if let Some(entity) = grid.as_ref()
                            .and_then(|grid| grid.tiles().get((button_id - LIGHT_BUTTON_BASE) as usize))
                            .and_then(tile_entity)
                            .filter(|entity| entity.starts_with("light.") && crate::hati_ha::valid_entity_id(entity))
                        {
                            light_entity = Some(entity.to_owned());
                            redraw = true;
                        }
                    }
                    button_id
                        if dart_error.is_none() && !settings_open && light_entity.is_none() && climate_entity.is_none()
                            && button_id >= TILE_BUTTON_BASE
                            && button_id < TILE_BUTTON_BASE + MAX_TILES as u32 =>
                    {
                        if grid.as_ref().is_some_and(|grid| settings_tile_for_button(grid, button_id)) {
                            settings_open = true;
                            redraw = true;
                        } else if let Some(tile) = grid.as_ref().and_then(|grid| grid.tiles().get((button_id - TILE_BUTTON_BASE) as usize))
                            && tile.get("type").and_then(Value::as_i64) == Some(TILE_DART)
                        {
                            climate_drag = None;
                            if let Err(error) = run_dart(start_dart) {
                                sys::debug_text(&format!("HATi Dart: {error}"));
                                dart_error = Some(error);
                            }
                            redraw = true;
                        } else if let Some(tile) = grid.as_ref().and_then(|grid| grid.tiles().get((button_id - TILE_BUTTON_BASE) as usize))
                            && tile.get("type").and_then(Value::as_i64) == Some(TILE_CLIMATE)
                        {
                            if let Some(entity) = tile_entity(tile)
                                .filter(|entity| entity.starts_with("climate.") && crate::hati_ha::valid_entity_id(entity))
                            {
                                climate_entity = Some(entity.to_owned());
                                redraw = true;
                            } else {
                                crate::shell::melden(t("Climate", "Klima"), t("Invalid entity", "Ungueltige Entitaet"));
                            }
                        } else if let Some(tile) = grid.as_ref().and_then(|grid| grid.tiles().get((button_id - TILE_BUTTON_BASE) as usize))
                            && tile.get("type").and_then(Value::as_i64) == Some(TILE_SCENE)
                        {
                            let result = tile_entity(tile)
                                .filter(|entity| (entity.starts_with("scene.") || entity.starts_with("script.")) && crate::hati_ha::valid_entity_id(entity))
                                .ok_or_else(|| t("Invalid scene or script", "Ungueltige Szene oder Skript").to_owned())
                                .and_then(|entity| {
                                    ha_client.as_ref()
                                        .ok_or_else(|| t("Home Assistant is not connected", "Home Assistant ist nicht verbunden").to_owned())?
                                        .command(entity, Command::SceneRun)
                                });
                            if let Err(error) = result { crate::shell::melden(t("Home Assistant", "Home Assistant"), &error); }
                        } else if let Some(tile) = grid.as_ref().and_then(|grid| grid.tiles().get((button_id - TILE_BUTTON_BASE) as usize))
                            && tile.get("type").and_then(Value::as_i64) == Some(TILE_SWITCH)
                        {
                            let result = tile_entity(tile)
                                .ok_or_else(|| t("Invalid entity", "Ungueltige Entitaet").to_owned())
                                .and_then(|entity| {
                                    let state = ha_view.as_ref().and_then(|view| view.entries.iter().find(|entry| entry.entity == entity))
                                        .and_then(|entry| entry.state.as_ref()).map(|state| state.state.as_str());
                                    let command = match state {
                                        Some("on") => LightCommand::TurnOff,
                                        Some("off") => LightCommand::TurnOn,
                                        _ => return Err(t("Entity state unavailable", "Entitaetsstatus nicht verfuegbar").to_owned()),
                                    };
                                    ha_client.as_ref().ok_or_else(|| t("Home Assistant is not connected", "Home Assistant ist nicht verbunden").to_owned())?
                                        .command(entity, command)
                                });
                            if let Err(error) = result { crate::shell::melden(t("Home Assistant", "Home Assistant"), &error); }
                        } else if let Some(target) =
                            grid.as_ref().and_then(|grid| navigation_target_for_button(grid, button_id))
                            && target != current_folder
                        {
                            current_folder = target;
                            match load_device_grid(store, current_folder) {
                                Ok(next_grid) => {
                                    grid = next_grid;
                                    grid_error = None;
                                }
                                Err(error) => {
                                    sys::debug_text(&format!(
                                        "HATi preview: could not load folder-{current_folder} grid: {error}"
                                    ));
                                    grid = None;
                                    grid_error = Some(error);
                                }
                            }
                            has_clock = grid.as_ref().is_some_and(grid_has_clock);
                            last_clock_minute = clock_minute_key();
                            if let Err(error) = configure_live(&mut ha_client, grid.as_ref(), ha_config.as_ref()) {
                                sys::debug_text(&format!("HATi: {error}"));
                                crate::shell::melden(t("Home Assistant", "Home Assistant"), &error);
                            }
                            redraw = true;
                        }
                    }
                    _ => {}
                }
            }
            6 => {
                let buttons = sys::maus(3);
                let press = sys::druck_lage_holen();
                let mouse = sys::maus(1);
                let point = ((mouse >> 16) as i16 as i32, mouse as i16 as i32);
                let previous = climate_drag.as_ref().map(|drag| drag.index);
                let (changed, result) = climate_drag_event(
                    &mut climate_drag,
                    grid.as_ref(),
                    ha_view.as_ref(),
                    !settings_open && light_entity.is_none() && climate_entity.is_none(),
                    crate::shell::bildschirm(),
                    buttons,
                    press,
                    point,
                );
                match climate_redraw(changed, previous, climate_drag.as_ref().map(|drag| drag.index)) {
                    Some(ClimateRedraw::Full) => redraw = true,
                    Some(ClimateRedraw::Tile(index)) => tile_redraw = Some(index),
                    None => {}
                }
                if let Some(result) = result {
                    match result {
                        Ok((entity, command)) => {
                            let result = ha_client.as_ref()
                                .ok_or_else(|| t("Home Assistant is not connected", "Home Assistant ist nicht verbunden").to_owned())
                                .and_then(|client| client.command(&entity, command));
                            if let Err(error) = result { crate::shell::melden(t("Home Assistant", "Home Assistant"), &error); }
                        }
                        Err(error) => crate::shell::melden(t("Climate", "Klima"), error),
                    }
                }
            }
            _ => {}
        }
        let next_ha_view = ha_client.as_ref().map(HaClient::view);
        if next_ha_view.as_ref().map_or(0, |view| view.command_error_revision)
            != ha_view.as_ref().map_or(0, |view| view.command_error_revision)
        {
            sys::debug_text("HATi: Home Assistant command failed or was not confirmed");
            crate::shell::melden(
                t("Home Assistant", "Home Assistant"),
                t(
                    "Command failed or was not confirmed.",
                    "Befehl fehlgeschlagen oder nicht bestaetigt.",
                ),
            );
        }
        if next_ha_view.as_ref().map(|view| view.revision) != ha_view.as_ref().map(|view| view.revision) {
            redraw = true;
        }
        ha_view = next_ha_view;
        if !redraw && let Some(index) = tile_redraw {
            redraw = !grid.as_ref().is_some_and(|grid| {
                redraw_climate_tile(&fonts, grid, index, ha_view.as_ref(), climate_drag.as_ref())
            });
        }
        if redraw {
            draw(
                &fonts,
                autostart,
                save_error,
                ha_config.is_some(),
                ha_config_error,
                false,
                current_folder,
                folders.as_ref(),
                grid.as_ref(),
                grid_error.as_deref(),
                settings_open,
                confirm_reboot,
                ha_view.as_ref(),
                light_entity.as_deref(),
                climate_entity.as_deref(),
                climate_drag.as_ref(),
                dart_error.as_deref(),
            );
        }
    }
}

#[derive(Debug)]
pub enum GridError {
    TooLarge,
    InvalidJson(serde_json::Error),
    MissingTiles,
    TooManyTiles,
    InvalidTile { index: usize, field: &'static str },
}

impl fmt::Display for GridError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge => write!(f, "tile JSON exceeds {MAX_GRID_BYTES} bytes"),
            Self::InvalidJson(err) => write!(f, "invalid tile JSON: {err}"),
            Self::MissingTiles => write!(f, "expected a tile array or an object containing a tiles array"),
            Self::TooManyTiles => write!(f, "tile grid exceeds {MAX_TILES} entries"),
            Self::InvalidTile { index, field } => write!(f, "invalid {field} in tile {index}"),
        }
    }
}

impl std::error::Error for GridError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::InvalidJson(err) => Some(err),
            _ => None,
        }
    }
}

/// A single grid. Unknown tile fields and numeric tile types are retained.
#[derive(Debug, Clone, PartialEq)]
pub struct Grid {
    document: Value,
}

impl Grid {
    /// Reads a bare array or the legacy `{"tiles": [...]}` form.
    ///
    /// Folder exports and screensaver metadata are separate documents and
    /// must not be discarded by treating them as a single grid.
    pub fn from_json(data: &[u8]) -> Result<Self, GridError> {
        if data.len() > MAX_GRID_BYTES {
            return Err(GridError::TooLarge);
        }
        let document: Value = serde_json::from_slice(data).map_err(GridError::InvalidJson)?;
        let tiles = match &document {
            Value::Array(tiles) => tiles,
            Value::Object(object) => object.get("tiles").and_then(Value::as_array).ok_or(GridError::MissingTiles)?,
            _ => return Err(GridError::MissingTiles),
        };
        validate_tiles(tiles)?;
        let grid = Self { document };
        grid.to_json()?;
        Ok(grid)
    }

    pub fn tiles(&self) -> &[Value] {
        match &self.document {
            Value::Array(tiles) => tiles,
            Value::Object(object) => object["tiles"].as_array().expect("validated tile array"),
            _ => unreachable!("validated grid document"),
        }
    }

    fn tiles_mut(&mut self) -> &mut Vec<Value> {
        match &mut self.document {
            Value::Array(tiles) => tiles,
            Value::Object(object) => {
                object.get_mut("tiles").and_then(Value::as_array_mut).expect("validated tile array")
            }
            _ => unreachable!("validated grid document"),
        }
    }

    /// Revalidates before replacing anything, so an invalid edit leaves the
    /// original grid unchanged.
    pub fn replace_tile(&mut self, index: usize, tile: Value) -> Result<(), GridError> {
        if index >= self.tiles().len() {
            return Err(GridError::InvalidTile { index, field: "index" });
        }
        validate_tile(index, &tile)?;
        let previous = std::mem::replace(&mut self.tiles_mut()[index], tile);
        if let Err(error) = self.to_json() {
            self.tiles_mut()[index] = previous;
            return Err(error);
        }
        Ok(())
    }

    /// Preserves the input document shape and unknown wrapper fields.
    pub fn to_json(&self) -> Result<Vec<u8>, GridError> {
        bounded_json(&self.document, MAX_GRID_BYTES)
    }

    /// Serializes just the tile array, as returned by the tile API.
    pub fn to_api_json(&self) -> Result<Vec<u8>, GridError> {
        let value = match &self.document {
            Value::Array(_) => &self.document,
            Value::Object(object) => &object["tiles"],
            _ => unreachable!("validated grid document"),
        };
        bounded_json(value, MAX_GRID_BYTES)
    }
}

#[derive(Debug)]
pub enum FolderListError {
    TooLarge,
    InvalidJson(serde_json::Error),
    MissingFolders,
    TooManyFolders,
    InvalidFolder { index: usize, field: &'static str },
    DuplicateFolder(u8),
    InvalidDocument,
}

impl fmt::Display for FolderListError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge => write!(f, "folder JSON exceeds {MAX_FOLDER_BYTES} bytes"),
            Self::InvalidJson(err) => write!(f, "invalid folder JSON: {err}"),
            Self::MissingFolders => write!(f, "expected a folder array or an object containing a folders array"),
            Self::TooManyFolders => write!(f, "folder list exceeds {MAX_FOLDERS} entries"),
            Self::InvalidFolder { index, field } => write!(f, "invalid {field} in folder {index}"),
            Self::DuplicateFolder(id) => write!(f, "duplicate folder ID {id}"),
            Self::InvalidDocument => write!(f, "invalid folder document"),
        }
    }
}

impl std::error::Error for FolderListError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::InvalidJson(err) => Some(err),
            _ => None,
        }
    }
}

/// Folder metadata in either the persisted array wrapper or API response form.
#[derive(Debug, Clone, PartialEq)]
pub struct FolderList {
    document: Value,
}

impl FolderList {
    pub fn from_json(data: &[u8]) -> Result<Self, FolderListError> {
        if data.len() > MAX_FOLDER_BYTES {
            return Err(FolderListError::TooLarge);
        }
        let document: Value = serde_json::from_slice(data).map_err(FolderListError::InvalidJson)?;
        validate_folder_document(&document)?;
        let list = Self { document };
        list.to_json()?;
        Ok(list)
    }

    pub fn entries(&self) -> &[Value] {
        folder_entries(&self.document).expect("validated folder document")
    }

    pub fn name(&self, folder_id: u8) -> Option<&str> {
        self.entries()
            .iter()
            .find(|folder| folder.get("id").and_then(Value::as_u64) == Some(u64::from(folder_id)))
            .and_then(|folder| folder.get("name"))
            .and_then(Value::as_str)
            .filter(|name| !name.trim().is_empty())
    }

    /// Preserves the original array/object response shape and unknown fields.
    pub fn to_json(&self) -> Result<Vec<u8>, FolderListError> {
        bounded_json(&self.document, MAX_FOLDER_BYTES).map_err(|error| match error {
            GridError::TooLarge => FolderListError::TooLarge,
            GridError::InvalidJson(error) => FolderListError::InvalidJson(error),
            _ => FolderListError::InvalidDocument,
        })
    }
}

fn folder_entries(value: &Value) -> Option<&Vec<Value>> {
    value.as_array().or_else(|| value.get("folders").and_then(Value::as_array))
}

fn validate_folder_document(document: &Value) -> Result<[bool; MAX_FOLDERS], FolderListError> {
    let entries = folder_entries(document).ok_or(FolderListError::MissingFolders)?;
    if entries.len() > MAX_FOLDERS {
        return Err(FolderListError::TooManyFolders);
    }
    if document
        .as_object()
        .and_then(|object| object.get("success"))
        .is_some_and(|success| success.as_bool() != Some(true))
    {
        return Err(FolderListError::InvalidDocument);
    }
    let mut ids = [false; MAX_FOLDERS];
    for (index, folder) in entries.iter().enumerate() {
        let folder = folder.as_object().ok_or(FolderListError::InvalidFolder { index, field: "object" })?;
        let id = folder
            .get("id")
            .and_then(Value::as_u64)
            .filter(|id| *id < MAX_FOLDERS as u64)
            .ok_or(FolderListError::InvalidFolder { index, field: "id" })? as usize;
        if ids[id] {
            return Err(FolderListError::DuplicateFolder(id as u8));
        }
        ids[id] = true;
        if let Some(parent_id) = folder.get("parent_id")
            && parent_id.as_u64().is_none_or(|parent| parent >= MAX_FOLDERS as u64)
        {
            return Err(FolderListError::InvalidFolder { index, field: "parent_id" });
        }
        for field in ["name", "icon_name"] {
            if folder.get(field).is_some_and(|value| !value.is_string()) {
                return Err(FolderListError::InvalidFolder { index, field });
            }
        }
        if folder.get("pin_enabled").is_some_and(|value| !value.is_boolean()) {
            return Err(FolderListError::InvalidFolder { index, field: "pin_enabled" });
        }
    }
    Ok(ids)
}

#[derive(Debug)]
pub enum BackupError {
    TooLarge,
    InvalidJson(serde_json::Error),
    MissingGrids,
    FolderMetadata(FolderListError),
    InvalidGridId(String),
    GridMissingFolder(u8),
    Grid { folder_id: u8, source: GridError },
    GridNotInFolder(u8),
    InvalidDocument,
    InvalidScreensaver(&'static str),
}

impl fmt::Display for BackupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge => write!(f, "HATi backup exceeds {MAX_BACKUP_BYTES} bytes"),
            Self::InvalidJson(err) => write!(f, "invalid HATi backup JSON: {err}"),
            Self::MissingGrids => write!(f, "expected a HATi backup object containing a grids object"),
            Self::FolderMetadata(err) => write!(f, "invalid folder metadata: {err}"),
            Self::InvalidGridId(id) => write!(f, "invalid folder grid ID {id:?}"),
            Self::GridMissingFolder(id) => write!(f, "grid {id} has no matching folder metadata"),
            Self::Grid { folder_id, source } => write!(f, "invalid grid for folder {folder_id}: {source}"),
            Self::GridNotInFolder(id) => write!(f, "folder {id} is not present in the backup"),
            Self::InvalidDocument => write!(f, "invalid HATi backup document"),
            Self::InvalidScreensaver(field) => write!(f, "invalid screensaver {field}"),
        }
    }
}

impl std::error::Error for BackupError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::InvalidJson(err) => Some(err),
            Self::FolderMetadata(err) => Some(err),
            Self::Grid { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// Full HATi export, including folder metadata and the separate screensaver.
/// The JSON tree is bounded but its peak memory use has not been measured on
/// the ESP32-P4; do not connect this parser to device input yet.
#[derive(Debug, Clone, PartialEq)]
pub struct Backup {
    document: Value,
}

impl Backup {
    pub fn from_json(data: &[u8]) -> Result<Self, BackupError> {
        if data.len() > MAX_BACKUP_BYTES {
            return Err(BackupError::TooLarge);
        }
        let document: Value = serde_json::from_slice(data).map_err(BackupError::InvalidJson)?;
        let object = document.as_object().ok_or(BackupError::MissingGrids)?;
        let grids = object.get("grids").and_then(Value::as_object).ok_or(BackupError::MissingGrids)?;
        let mut grid_ids = [false; MAX_FOLDERS];
        for (key, grid) in grids {
            let folder_id = key
                .parse::<usize>()
                .ok()
                .filter(|id| *id < MAX_FOLDERS)
                .ok_or_else(|| BackupError::InvalidGridId(key.clone()))?;
            if grid_ids[folder_id] {
                return Err(BackupError::InvalidGridId(key.clone()));
            }
            grid_ids[folder_id] = true;
            validate_backup_grid(folder_id as u8, grid)?;
        }

        if let Some(folder_data) = object.get("folders") {
            let folder_ids = validate_folder_document(folder_data).map_err(BackupError::FolderMetadata)?;
            if let Some(id) =
                grid_ids.iter().enumerate().find_map(|(id, present)| (*present && !folder_ids[id]).then_some(id))
            {
                return Err(BackupError::GridMissingFolder(id as u8));
            }
        }

        if let Some(screensaver) = object.get("screensaver") {
            let screensaver = screensaver.as_object().ok_or(BackupError::InvalidScreensaver("object"))?;
            if let Some(config) = screensaver.get("config")
                && !config.is_object()
            {
                return Err(BackupError::InvalidScreensaver("config"));
            }
            if let Some(grid) = screensaver.get("grid") {
                validate_backup_grid(100, grid)?;
            }
            if screensaver.get("source_layout").is_some_and(|layout| !layout.is_object()) {
                return Err(BackupError::InvalidScreensaver("source_layout"));
            }
        }
        if let Some(config) = object.get("screensaver_config")
            && !config.is_object()
        {
            return Err(BackupError::InvalidScreensaver("config"));
        }
        if let Some(grid) = object.get("screensaver_grid") {
            validate_backup_grid(100, grid)?;
        }

        let backup = Self { document };
        backup.to_json()?;
        Ok(backup)
    }

    pub fn grid_tiles(&self, folder_id: u8) -> Option<&[Value]> {
        if folder_id as usize >= MAX_FOLDERS {
            return None;
        }
        self.document["grids"][folder_id.to_string()].as_array().map(Vec::as_slice)
    }

    pub fn folders(&self) -> Option<&[Value]> {
        folder_entries(&self.document["folders"]).map(Vec::as_slice)
    }

    /// Revalidates before replacing a folder so a failed edit preserves it.
    pub fn replace_grid(&mut self, folder_id: u8, tiles: Vec<Value>) -> Result<(), BackupError> {
        if folder_id as usize >= MAX_FOLDERS
            || self.folders().is_some_and(|folders| {
                !folders.iter().any(|folder| folder["id"].as_u64() == Some(u64::from(folder_id)))
            })
        {
            return Err(BackupError::GridNotInFolder(folder_id));
        }
        let grid = Value::Array(tiles);
        validate_backup_grid(folder_id, &grid)?;
        let key = folder_id.to_string();
        let previous =
            self.document["grids"].as_object_mut().expect("validated grids object").insert(key.clone(), grid);
        if let Err(error) = self.to_json() {
            let grids = self.document["grids"].as_object_mut().expect("validated grids object");
            match previous {
                Some(previous) => {
                    grids.insert(key.clone(), previous);
                }
                None => {
                    grids.remove(&key);
                }
            }
            return Err(error);
        }
        Ok(())
    }

    /// Serializes the full export without dropping unknown fields.
    pub fn to_json(&self) -> Result<Vec<u8>, BackupError> {
        bounded_json(&self.document, MAX_BACKUP_BYTES).map_err(|error| match error {
            GridError::TooLarge => BackupError::TooLarge,
            GridError::InvalidJson(error) => BackupError::InvalidJson(error),
            _ => BackupError::InvalidDocument,
        })
    }
}

fn validate_backup_grid(folder_id: u8, grid: &Value) -> Result<(), BackupError> {
    let tiles = grid.as_array().ok_or_else(|| BackupError::Grid { folder_id, source: GridError::MissingTiles })?;
    validate_tiles(tiles).map_err(|source| BackupError::Grid { folder_id, source })?;
    bounded_json(grid, MAX_GRID_BYTES).map_err(|source| BackupError::Grid { folder_id, source })?;
    Ok(())
}

#[derive(Debug)]
pub enum StoreError {
    InvalidGridId(u8),
    Grid(GridError),
    FolderList(FolderListError),
    TooLarge { path: PathBuf, limit: usize },
    Io { operation: &'static str, path: PathBuf, source: io::Error },
    RecoveryFailed { path: PathBuf, replacement: io::Error, restore: io::Error },
    CommittedCleanup { path: PathBuf, source: io::Error },
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidGridId(id) => write!(f, "invalid HATi folder ID {id}"),
            Self::Grid(err) => write!(f, "invalid tile grid: {err}"),
            Self::FolderList(err) => write!(f, "invalid folder list: {err}"),
            Self::TooLarge { path, limit } => write!(f, "{} exceeds {limit} bytes", path.display()),
            Self::Io { operation, path, source } => write!(f, "could not {operation} {}: {source}", path.display()),
            Self::RecoveryFailed { path, replacement, restore } => write!(
                f,
                "could not replace {} ({replacement}) or restore its previous version ({restore})",
                path.display()
            ),
            Self::CommittedCleanup { path, source } => {
                write!(f, "saved {} but could not remove its previous-version backup: {source}", path.display())
            }
        }
    }
}

impl std::error::Error for StoreError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Grid(err) => Some(err),
            Self::FolderList(err) => Some(err),
            Self::Io { source, .. } | Self::CommittedCleanup { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// Bounded, serialized access to the panel's own storage files.
///
/// The device root is `/daten/hati`; host tests use an isolated temporary
/// directory. Grid files are stored as `t_f0.json` through `t_f9.json`.
pub struct Store {
    root: PathBuf,
    gate: Mutex<()>,
}

impl Store {
    pub fn device() -> Self {
        Self::new("/daten/hati")
    }

    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into(), gate: Mutex::new(()) }
    }

    /// Reads bounded bytes; callers can validate them with `Grid::from_json`.
    pub fn read_grid_json(&self, folder_id: u8) -> Result<Option<Vec<u8>>, StoreError> {
        if folder_id as usize >= MAX_FOLDERS {
            return Err(StoreError::InvalidGridId(folder_id));
        }
        self.read_bounded(&format!("t_f{folder_id}.json"), MAX_STORED_GRID_BYTES)
    }

    pub fn write_grid(&self, folder_id: u8, grid: &Grid) -> Result<(), StoreError> {
        if folder_id as usize >= MAX_FOLDERS {
            return Err(StoreError::InvalidGridId(folder_id));
        }
        let data = grid.to_json().map_err(StoreError::Grid)?;
        let path = self.root.join(format!("t_f{folder_id}.json"));
        if data.len() > MAX_STORED_GRID_BYTES {
            return Err(StoreError::TooLarge { path, limit: MAX_STORED_GRID_BYTES });
        }
        self.write_atomic(&format!("t_f{folder_id}.json"), &data)
    }

    pub fn read_folder_list_json(&self) -> Result<Option<Vec<u8>>, StoreError> {
        self.read_bounded("t_folders.json", MAX_FOLDER_BYTES)
    }

    pub fn write_folder_list(&self, folders: &FolderList) -> Result<(), StoreError> {
        let data = folders.to_json().map_err(StoreError::FolderList)?;
        self.write_atomic("t_folders.json", &data)
    }

    fn read_bounded(&self, name: &str, limit: usize) -> Result<Option<Vec<u8>>, StoreError> {
        let _guard = self.gate.lock().unwrap_or_else(|error| error.into_inner());
        let path = self.root.join(name);
        recover_file(&path).map_err(|source| io_error("recover", &path, source))?;
        let file = match File::open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(source) => return Err(io_error("open", &path, source)),
        };
        let length = file.metadata().map_err(|source| io_error("inspect", &path, source))?.len();
        if length > limit as u64 {
            return Err(StoreError::TooLarge { path, limit });
        }
        let mut data = Vec::with_capacity(length as usize);
        file.take(limit as u64 + 1).read_to_end(&mut data).map_err(|source| io_error("read", &path, source))?;
        if data.len() > limit {
            return Err(StoreError::TooLarge { path, limit });
        }
        Ok(Some(data))
    }

    fn write_atomic(&self, name: &str, data: &[u8]) -> Result<(), StoreError> {
        let _guard = self.gate.lock().unwrap_or_else(|error| error.into_inner());
        let path = self.root.join(name);
        let parent = path.parent().expect("store file has a parent directory");
        fs::create_dir_all(parent).map_err(|source| io_error("create storage directory", parent, source))?;
        recover_file(&path).map_err(|source| io_error("recover", &path, source))?;
        let temporary = sidecar_path(&path, "tmp");
        let backup = sidecar_path(&path, "bak");

        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .map_err(|source| io_error("create temporary file", &temporary, source))?;
        file.write_all(data).map_err(|source| io_error("write temporary file", &temporary, source))?;
        file.sync_all().map_err(|source| io_error("sync temporary file", &temporary, source))?;
        drop(file);

        if path_exists(&path).map_err(|source| io_error("inspect", &path, source))? {
            fs::rename(&path, &backup).map_err(|source| io_error("back up existing file", &path, source))?;
        }
        if let Err(replacement) = fs::rename(&temporary, &path) {
            if path_exists(&backup).map_err(|source| io_error("inspect backup", &backup, source))? {
                if let Err(restore) = fs::rename(&backup, &path) {
                    return Err(StoreError::RecoveryFailed { path, replacement, restore });
                }
            }
            return Err(io_error("install new file", &path, replacement));
        }
        if path_exists(&backup).map_err(|source| io_error("inspect backup", &backup, source))? {
            fs::remove_file(&backup).map_err(|source| StoreError::CommittedCleanup { path, source })?;
        }
        Ok(())
    }
}

/// JSON response produced by the HATi admin data API.
#[derive(Debug, PartialEq, Eq)]
pub struct AdminApiResponse {
    pub status: u16,
    pub body: Vec<u8>,
}

/// Handle storage-backed HATi data and Home Assistant settings routes.
///
/// The HTTPS transport must authenticate a request before calling this
/// function. Request and response bodies are bounded by the same limits as
/// the persisted HATi documents and settings.
pub fn admin_api_request(store: &Store, method: &str, uri: &str, body: &[u8]) -> AdminApiResponse {
    let (path, query) = uri.split_once('?').unwrap_or((uri, ""));
    match (method, path) {
        ("GET", "/admin/settings") => admin_get_home_assistant_settings(),
        ("PUT", "/admin/settings") => admin_put_home_assistant_settings(body),
        ("GET", "/admin/tiles") => {
            let Some(folder_id) = admin_folder_id(query) else {
                return admin_error(400, "invalid folder ID");
            };
            match store.read_grid_json(folder_id) {
                Ok(Some(data)) => match Grid::from_json(&data) {
                    Ok(grid) => match if query.split('&').any(|pair| pair == "document=1") {
                        grid.to_json()
                    } else {
                        grid.to_api_json()
                    } {
                        Ok(body) => admin_response(200, body),
                        Err(error) => {
                            log_admin_storage_error("serialize tile grid", &error);
                            admin_error(500, "could not serialize tile grid")
                        }
                    },
                    Err(error) => {
                        log_admin_storage_error("read tile grid", &error);
                        admin_error(500, "stored tile grid is invalid")
                    }
                },
                Ok(None) => admin_response(200, b"[]".to_vec()),
                Err(error) => {
                    log_admin_storage_error("read tile grid", &error);
                    admin_error(500, "could not read tile grid")
                }
            }
        }
        ("PUT", "/admin/tiles") => {
            let Some(folder_id) = admin_folder_id(query) else {
                return admin_error(400, "invalid folder ID");
            };
            if body.len() > MAX_GRID_BYTES {
                return admin_error(413, "tile JSON is too large");
            }
            let grid = match Grid::from_json(body) {
                Ok(grid) => grid,
                Err(GridError::TooLarge) => return admin_error(413, "tile JSON is too large"),
                Err(_) => return admin_error(400, "invalid tile JSON"),
            };
            match store.write_grid(folder_id, &grid) {
                Ok(()) => admin_response(200, b"{\"success\":true}".to_vec()),
                Err(StoreError::TooLarge { .. }) => admin_error(413, "tile JSON exceeds storage limit"),
                Err(error) => {
                    log_admin_storage_error("save tile grid", &error);
                    admin_error(500, "could not save tile grid")
                }
            }
        }
        ("GET", "/admin/folders") => match store.read_folder_list_json() {
            Ok(Some(data)) => match FolderList::from_json(&data) {
                Ok(folders) => match folders.to_json() {
                    Ok(body) => admin_response(200, body),
                    Err(error) => {
                        log_admin_storage_error("serialize folder list", &error);
                        admin_error(500, "could not serialize folder list")
                    }
                },
                Err(error) => {
                    log_admin_storage_error("read folder list", &error);
                    admin_error(500, "stored folder list is invalid")
                }
            },
            Ok(None) => admin_response(200, b"[]".to_vec()),
            Err(error) => {
                log_admin_storage_error("read folder list", &error);
                admin_error(500, "could not read folder list")
            }
        },
        ("PUT", "/admin/folders") => {
            if body.len() > MAX_FOLDER_BYTES {
                return admin_error(413, "folder JSON is too large");
            }
            let folders = match FolderList::from_json(body) {
                Ok(folders) => folders,
                Err(FolderListError::TooLarge) => return admin_error(413, "folder JSON is too large"),
                Err(_) => return admin_error(400, "invalid folder JSON"),
            };
            match store.write_folder_list(&folders) {
                Ok(()) => admin_response(200, b"{\"success\":true}".to_vec()),
                Err(StoreError::TooLarge { .. }) => admin_error(413, "folder JSON exceeds storage limit"),
                Err(error) => {
                    log_admin_storage_error("save folder list", &error);
                    admin_error(500, "could not save folder list")
                }
            }
        }
        (_, "/admin/settings" | "/admin/tiles" | "/admin/folders") => admin_error(405, "method not allowed"),
        _ => admin_error(404, "not found"),
    }
}

fn admin_get_home_assistant_settings() -> AdminApiResponse {
    let settings = match crate::konfig::hati_home_assistant() {
        Ok(settings) => settings,
        Err(error) => {
            log_admin_storage_error("read Home Assistant settings", &error);
            return admin_error(500, "could not read Home Assistant settings");
        }
    };
    match home_assistant_settings_json(settings.as_ref()) {
        Ok(body) => admin_response(200, body),
        Err(error) => {
            log_admin_storage_error("serialize Home Assistant settings", &error);
            admin_error(500, "could not serialize Home Assistant settings")
        }
    }
}

fn admin_put_home_assistant_settings(body: &[u8]) -> AdminApiResponse {
    if body.len() > MAX_ADMIN_SETTINGS_BYTES {
        return admin_error(413, "Home Assistant settings are too large");
    }
    let change = match parse_admin_home_assistant_settings(body) {
        Ok(change) => change,
        Err(error) => return admin_error(400, error),
    };
    let needs_existing_token = matches!(&change, AdminHomeAssistantChange::Set { token: None, .. });
    let current = if needs_existing_token {
        match crate::konfig::hati_home_assistant() {
            Ok(settings) => settings,
            Err(error) => {
                log_admin_storage_error("read Home Assistant settings", &error);
                return admin_error(500, "could not read Home Assistant settings");
            }
        }
    } else {
        None
    };
    let settings = match resolve_admin_home_assistant_settings(change, current) {
        Ok(settings) => settings,
        Err(error) => return admin_error(400, error),
    };
    let (url, token) = settings.unwrap_or_else(|| (String::new(), String::new()));
    if crate::konfig::hati_home_assistant_setzen(&url, &token) {
        admin_response(200, br#"{"success":true}"#.to_vec())
    } else {
        sys::debug_text("HATi admin: could not save Home Assistant settings");
        admin_error(500, "could not save Home Assistant settings")
    }
}

enum AdminHomeAssistantChange {
    Clear,
    Set { url: String, token: Option<String> },
}

fn home_assistant_settings_json(settings: Option<&(String, String)>) -> Result<Vec<u8>, serde_json::Error> {
    let (url, token_configured) = settings.map(|(url, _)| (url.as_str(), true)).unwrap_or(("", false));
    serde_json::to_vec(&serde_json::json!({
        "home_assistant_url": url,
        "home_assistant_token_configured": token_configured
    }))
}

fn parse_admin_home_assistant_settings(body: &[u8]) -> Result<AdminHomeAssistantChange, &'static str> {
    let value: Value = serde_json::from_slice(body).map_err(|_| "invalid settings JSON")?;
    let object = value.as_object().ok_or("invalid settings JSON")?;
    if object.len() == 1 && object.get("clear") == Some(&Value::Bool(true)) {
        return Ok(AdminHomeAssistantChange::Clear);
    }
    if object.contains_key("clear") {
        return Err("invalid settings JSON");
    }

    let url = value
        .get("home_assistant_url")
        .and_then(Value::as_str)
        .and_then(normalize_ha_base_url)
        .ok_or("invalid Home Assistant HTTP or HTTPS URL")?;

    let token = match value.get("home_assistant_token") {
        Some(Value::String(token)) if !token.is_empty() => {
            if !valid_ha_token(token) {
                return Err("invalid Home Assistant token");
            }
            Some(token.clone())
        }
        Some(Value::String(_)) | None => None,
        Some(_) => return Err("invalid Home Assistant token"),
    };
    Ok(AdminHomeAssistantChange::Set { url, token })
}

fn resolve_admin_home_assistant_settings(
    change: AdminHomeAssistantChange,
    current: Option<(String, String)>,
) -> Result<Option<(String, String)>, &'static str> {
    match change {
        AdminHomeAssistantChange::Clear => Ok(None),
        AdminHomeAssistantChange::Set { url, token: Some(token) } => Ok(Some((url, token))),
        AdminHomeAssistantChange::Set { url, token: None } => {
            let token = current.map(|(_, token)| token).filter(|token| !token.is_empty());
            token.map(|token| Some((url, token))).ok_or("Home Assistant token is required")
        }
    }
}

fn admin_folder_id(query: &str) -> Option<u8> {
    let mut folder_id = None;
    for (key, value) in query.split('&').filter_map(|pair| pair.split_once('=')) {
        if key == "folder" {
            if folder_id.is_some() {
                return None;
            }
            folder_id = Some(value.parse::<u8>().ok().filter(|id| usize::from(*id) < MAX_FOLDERS)?);
        }
    }
    Some(folder_id.unwrap_or(0))
}

fn admin_response(status: u16, body: Vec<u8>) -> AdminApiResponse {
    AdminApiResponse { status, body }
}

fn admin_error(status: u16, message: &str) -> AdminApiResponse {
    admin_response(status, format!(r#"{{"error":"{message}"}}"#).into_bytes())
}

fn log_admin_storage_error(action: &str, error: &impl fmt::Display) {
    sys::debug_text(&format!("HATi admin: {action}: {error}"));
}

fn io_error(operation: &'static str, path: &Path, source: io::Error) -> StoreError {
    StoreError::Io { operation, path: path.to_path_buf(), source }
}

fn sidecar_path(path: &Path, suffix: &str) -> PathBuf {
    let name = path.file_name().expect("store file has a name").to_string_lossy();
    path.with_file_name(format!("{name}.{suffix}"))
}

fn path_exists(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn recover_file(path: &Path) -> io::Result<()> {
    let backup = sidecar_path(path, "bak");
    let temporary = sidecar_path(path, "tmp");
    let target_exists = path_exists(path)?;
    let backup_exists = path_exists(&backup)?;
    if target_exists {
        if !fs::symlink_metadata(path)?.is_file() {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "storage target is not a file"));
        }
        if backup_exists {
            if !fs::symlink_metadata(&backup)?.is_file() {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "storage backup is not a file"));
            }
            fs::remove_file(backup)?;
        }
    } else if backup_exists {
        if !fs::symlink_metadata(&backup)?.is_file() {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "storage backup is not a file"));
        }
        fs::rename(backup, path)?;
    }
    if path_exists(&temporary)? {
        if !fs::symlink_metadata(&temporary)?.is_file() {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "storage temporary path is not a file"));
        }
        fs::remove_file(temporary)?;
    }
    Ok(())
}

fn bounded_json(value: &Value, limit: usize) -> Result<Vec<u8>, GridError> {
    let mut output = BoundedOutput { bytes: Vec::new(), limit, too_large: false };
    let result = serde_json::to_writer(&mut output, value);
    if output.too_large {
        return Err(GridError::TooLarge);
    }
    result.map_err(GridError::InvalidJson)?;
    Ok(output.bytes)
}

fn validate_tiles(tiles: &[Value]) -> Result<(), GridError> {
    if tiles.len() > MAX_TILES {
        return Err(GridError::TooManyTiles);
    }
    for (index, tile) in tiles.iter().enumerate() {
        validate_tile(index, tile)?;
    }
    Ok(())
}

fn validate_tile(index: usize, tile: &Value) -> Result<(), GridError> {
    let object = tile.as_object().ok_or(GridError::InvalidTile { index, field: "tile object" })?;
    if let Some(value) = object.get("type")
        && !value.is_null()
        && value.as_i64().is_none()
    {
        return Err(GridError::InvalidTile { index, field: "type" });
    }
    let number = |field, default| match object.get(field) {
        None | Some(Value::Null) => Ok(default),
        Some(value) => value.as_u64().ok_or(GridError::InvalidTile { index, field }),
    };
    let col = number("col", (index % GRID_COLUMNS) as u64)?;
    let row = number("row", (index / GRID_COLUMNS) as u64)?;
    let width = number("span_w", 1)?;
    let height = number("span_h", 1)?;
    if col >= GRID_COLUMNS as u64 {
        return Err(GridError::InvalidTile { index, field: "col" });
    }
    if row >= GRID_ROWS as u64 {
        return Err(GridError::InvalidTile { index, field: "row" });
    }
    if width == 0 || width > GRID_COLUMNS as u64 - col {
        return Err(GridError::InvalidTile { index, field: "span_w" });
    }
    if height == 0 || height > GRID_ROWS as u64 - row {
        return Err(GridError::InvalidTile { index, field: "span_h" });
    }
    Ok(())
}

struct BoundedOutput {
    bytes: Vec<u8>,
    limit: usize,
    too_large: bool,
}

impl Write for BoundedOutput {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.len() > self.limit.saturating_sub(self.bytes.len()) {
            self.too_large = true;
            return Err(io::Error::other("tile JSON exceeds size limit"));
        }
        self.bytes.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn dart_tile_handoff_restores_folder_and_reports_failures() {
        use std::sync::OnceLock;
        use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering};
        use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

        if std::env::var_os("ESP32OS_HATI_DART_TEST_CHILD").is_none() {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "hati::tests::dart_tile_handoff_restores_folder_and_reports_failures", "--nocapture"])
                .env("ESP32OS_HATI_DART_TEST_CHILD", "1")
                .output()
                .unwrap();
            assert!(output.status.success(), "Dart lifecycle subprocess failed:\n{}\n{}",
                String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
            return;
        }

        static ROOT: OnceLock<PathBuf> = OnceLock::new();
        static MODE: AtomicI32 = AtomicI32::new(0);
        static STARTS: AtomicUsize = AtomicUsize::new(0);
        static KEEP_OPEN: AtomicBool = AtomicBool::new(false);

        fn start(path: &str, arguments: &str) -> i32 {
            assert_eq!(path, DART_APP);
            assert_eq!(arguments, "");
            STARTS.fetch_add(1, Ordering::SeqCst);
            match MODE.load(Ordering::SeqCst) {
                0 => -(kern::datei::NICHT_GEFUNDEN as i32),
                1 => kern::native::UNSUPPORTED,
                _ => kern::starte_name("test-dart").unwrap() as i32,
            }
        }
        fn panel() {
            programm_mit(&Store::new(ROOT.get().unwrap()), start);
        }
        fn dart() {
            match MODE.load(Ordering::SeqCst) {
                3 => return,
                4 => panic!("simulated Dart startup failure"),
                5 => sys::warten(40),
                _ => {}
            }
            sys::fenster(639, 359, 0x01_101820, 0, Some("Dart"));
            sys::fensterebene(2, u32::MAX, 1);
            while KEEP_OPEN.load(Ordering::SeqCst) {
                sys::warten(2);
            }
        }
        static PROGRAMS: &[kern::ProgrammEintrag] = &[
            kern::ProgrammEintrag { name: "test-panel", heap_kb: 2048, stapel_kb: 128, start: panel },
            kern::ProgrammEintrag { name: "test-dart", heap_kb: 512, stapel_kb: 64, start: dart },
        ];
        fn wait_for(description: &str, condition: impl Fn() -> bool) {
            let start = Instant::now();
            while !condition() {
                assert!(start.elapsed() < Duration::from_secs(10), "timed out waiting for {description}");
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        fn button(pid: u32, id: u32) -> Option<(i32, i32)> {
            kern::fenster::mit_welt(|world| {
                let info = world.fenster_liste().into_iter().find(|f| f.pid == pid)?;
                let window = world.slots[info.slot].as_ref()?.fenster.as_ref()?;
                let button = window.knoepfe.iter().find(|button| !button.system && button.id == id)?;
                Some((window.x + button.x + button.w / 2, window.y + button.y + button.h / 2))
            })
        }
        fn tap(x: i32, y: i32) {
            sys::eingabe::maus(x, y, 0);
            sys::eingabe::maus(x, y, 1);
            std::thread::sleep(Duration::from_millis(30));
            sys::eingabe::maus(x, y, 0);
        }
        fn tap_button(pid: u32, id: u32) {
            let (x, y) = button(pid, id).expect("button");
            tap(x, y);
        }
        fn layer(pid: u32) -> Option<i32> {
            sys::fenster_liste().iter().find(|f| f.pid == pid).map(|f| f.ebene)
        }

        let unique = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("esp32os-hati-dart-{}-{unique}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        ROOT.set(root.clone()).unwrap();
        let store = Store::new(&root);
        store.write_grid(0, &Grid::from_json(br#"[{"type":4,"navigate_target":1}]"#).unwrap()).unwrap();
        store.write_grid(1, &Grid::from_json(br#"[{"type":8},{"type":20,"col":1}]"#).unwrap()).unwrap();
        kern::init(&kern::PC, PROGRAMS);
        kern::datei::einhaengen("/sys", &root);
        kern::fenster::bildschirm(640, 360);
        let pid = kern::starte_name("test-panel").unwrap();
        wait_for("home tile", || button(pid, TILE_BUTTON_BASE).is_some());
        tap_button(pid, TILE_BUTTON_BASE);
        wait_for("Dart tile in folder 1", || button(pid, TILE_BUTTON_BASE + 1).is_some());

        for mode in [0, 1] {
            MODE.store(mode, Ordering::SeqCst);
            tap_button(pid, TILE_BUTTON_BASE + 1);
            wait_for("launch error", || button(pid, DART_ERROR_CLOSE).is_some());
            assert_eq!(layer(pid), Some(1));
            tap_button(pid, DART_ERROR_CLOSE);
            wait_for("folder restored after launch error", || button(pid, TILE_BUTTON_BASE + 1).is_some());
        }

        MODE.store(5, Ordering::SeqCst);
        KEEP_OPEN.store(true, Ordering::SeqCst);
        let dart_tile = button(pid, TILE_BUTTON_BASE + 1).unwrap();
        tap(dart_tile.0, dart_tile.1);
        wait_for("Dart starting", || STARTS.load(Ordering::SeqCst) == 3 && layer(pid) == Some(0));
        tap(dart_tile.0, dart_tile.1);
        wait_for("Dart window", || sys::fenster_liste().iter().any(|f| f.pid != pid && f.ebene == 1));
        assert_eq!(layer(pid), Some(0));
        tap(dart_tile.0, dart_tile.1);
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(STARTS.load(Ordering::SeqCst), 3, "a second tap must not start another Dart process");
        KEEP_OPEN.store(false, Ordering::SeqCst);
        wait_for("folder restored after Dart closes", || layer(pid) == Some(1) && button(pid, TILE_BUTTON_BASE + 1).is_some());
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(STARTS.load(Ordering::SeqCst), 3);

        MODE.store(3, Ordering::SeqCst);
        tap_button(pid, TILE_BUTTON_BASE + 1);
        wait_for("immediate exit", || STARTS.load(Ordering::SeqCst) == 4 && layer(pid) == Some(1));
        assert!(button(pid, TILE_BUTTON_BASE + 1).is_some());

        MODE.store(4, Ordering::SeqCst);
        tap_button(pid, TILE_BUTTON_BASE + 1);
        wait_for("startup failure", || button(pid, DART_ERROR_CLOSE).is_some());
        assert_eq!(layer(pid), Some(1));
        tap_button(pid, DART_ERROR_CLOSE);
        wait_for("folder restored after crash", || button(pid, TILE_BUTTON_BASE + 1).is_some());
        assert!(kern::beende(pid));
        wait_for("panel exit", || !kern::liste().iter().any(|p| p.pid == pid));
        for name in ["t_f0.json", "t_f1.json"] {
            std::fs::remove_file(root.join(name)).unwrap();
        }
        std::fs::remove_dir(root).unwrap();
    }

    #[test]
    fn large_weather_forecast_starts_below_header_not_at_bottom() {
        let rect = TileRect { x: 8, y: 160, width: 1264, height: 600 };
        let top = weather_forecast_top(rect);
        assert!(top >= rect.y + 90 && top <= rect.y + 130, "forecast starts at {}", top - rect.y);
    }

    #[test]
    fn large_weather_tiles_collect_hourly_data_and_scale_chart_points() {
        let grid = Grid::from_json(br#"[{"type":12,"entity_id":"weather.home","col":0,"row":1,"span_w":7,"span_h":4}]"#).unwrap();
        assert_eq!(visible_entities(Some(&grid), 1280, 800), ["weather.home", "sensor.owm_onecall_daily", "sensor.owm_onecall_hourly"]);
        let compact = Grid::from_json(br#"[{"type":12,"entity_id":"weather.home"}]"#).unwrap();
        assert_eq!(visible_entities(Some(&compact), 1280, 800), ["weather.home", "sensor.owm_onecall_daily"]);
        let first = 1_800_000_000;
        let hours = [
            ForecastHour { timestamp: first, temperature: 4.0 },
            ForecastHour { timestamp: first + 3600, temperature: 8.0 },
            ForecastHour { timestamp: first + 7200, temperature: 6.0 },
        ];
        let chart = TileRect { x: 10, y: 20, width: 800, height: 60 };
        let points = weather_chart_points(&hours, chart, 8);
        assert_eq!(points.len(), 3);
        assert!(points[0].0 < points[1].0 && points[1].0 < points[2].0);
        assert!(points[1].1 < points[2].1 && points[2].1 < points[0].1);
        assert!(points.iter().all(|&(x, y)| (10..810).contains(&x) && (20..80).contains(&y)));
        assert!(weather_chart_points(&hours[..1], chart, 8).is_empty());
    }

    #[test]
    fn large_climate_tile_draws_a_gauge_while_small_tile_does_not() {
        let large = TileRect { x: 8, y: 160, width: 356, height: 310 };
        let mut spans = Vec::new();
        climate_gauge_spans(large, Some(21.5), |x, y, width, color| spans.push((x, y, width, color)));
        assert!(spans.iter().any(|span| span.3 == 0xFFB84D), "missing target arc");
        assert!(spans.iter().any(|span| span.3 == 0x4A4A4A), "missing remaining arc");
        assert!(spans.iter().all(|&(x, y, width, _)| x >= large.x && x + width <= large.x + large.width && y >= large.y && y < large.y + large.height));
        let at = |temperature| {
            let (x, y) = climate_gauge_point(large, temperature).unwrap();
            spans.iter().find(|&&(sx, sy, width, _)| sy == y && x >= sx && x < sx + width).map(|span| span.3)
        };
        assert_eq!(at(10.0), Some(0xFFB84D));
        assert_eq!(at(20.0), Some(0xFFB84D));
        assert_eq!(at(30.0), Some(0x4A4A4A));
        spans.clear();
        climate_gauge_spans(large, None, |x, y, width, color| spans.push((x, y, width, color)));
        assert!(spans.iter().all(|span| span.3 == 0x4A4A4A));
        spans.clear();
        climate_gauge_spans(TileRect { width: 175, height: 152, ..large }, Some(21.5), |x, y, width, color| spans.push((x, y, width, color)));
        assert!(spans.is_empty());
    }

    #[test]
    fn wled_tiles_collect_light_and_preset_entities() {
        let grid = Grid::from_json(br#"[{"type":21,"wled_entity":"light.strip_2"},{"type":21,"col":1,"entity_id":"light.other","wled_preset_entity":"select.custom"}]"#).unwrap();
        assert_eq!(visible_entities(Some(&grid), 1280, 800), ["light.strip_2", "select.strip_preset_2", "light.other", "select.custom"]);
        assert_eq!(wled_preset_entity(&json!({"type":21,"entity_id":"light.strip2"})).as_deref(), Some("select.strip2_preset"));
        assert_eq!(wled_preset_entity(&json!({"type":21,"entity_id":"light.strip","wled_preset_entity":"button.restart"})), None);
        assert_eq!(wled_preset_entity(&json!({"type":21,"entity_id":"switch.strip"})), None);
    }

    #[test]
    fn wled_brightness_distinguishes_off_and_unavailable() {
        let state = |state: &str, brightness: Option<u8>| {
            let data = json!({"entity_id":"light.strip","state":state,"attributes":{"brightness":brightness}});
            crate::hati_ha::parse_initial_state(data.to_string().as_bytes(), "light.strip").unwrap()
        };
        assert_eq!(wled_brightness(Some(&state("on", Some(128)))), Some(50));
        assert_eq!(wled_brightness(Some(&state("off", None))), Some(0));
        assert_eq!(wled_brightness(Some(&state("on", None))), None);
        assert_eq!(wled_brightness(Some(&state("unavailable", Some(128)))), None);
        assert_eq!(wled_brightness(None), None);
    }

    #[test]
    fn climate_tiles_collect_entity_and_battery_and_validate_targets() {
        let grid = Grid::from_json(
            br#"[{"type":17,"climate_entity":"climate.room"},{"type":17,"col":1,"entity_id":"climate.room"}]"#,
        ).unwrap();
        assert_eq!(visible_entities(Some(&grid), 1280, 800), ["climate.room", "sensor.room_battery"]);
        let state = crate::hati_ha::parse_initial_state(
            br#"{"entity_id":"climate.room","state":"heat","attributes":{"temperature":20,"min_temp":5,"max_temp":30,"hvac_modes":["off","heat","cool"]}}"#,
            "climate.room",
        ).unwrap();
        let climate = state.climate.unwrap();
        assert_eq!(climate_target_label(&climate), "20");
        assert!(climate_temperature_valid(5.0, &climate));
        assert!(climate_temperature_valid(30.0, &climate));
        assert!(!climate_temperature_valid(30.1, &climate));
        assert!(!climate_temperature_valid(f64::NAN, &climate));
        assert_eq!(next_climate_mode("heat", &climate), Some("cool"));
        assert_eq!(next_climate_mode("cool", &climate), Some("off"));
        assert_eq!(next_climate_mode("unknown", &climate), None);
    }

    #[test]
    fn climate_knob_drag_previews_and_sends_one_bounded_target() {
        let grid = Grid::from_json(
            br#"[{"type":17,"climate_entity":"climate.room","span_w":2,"span_h":2}]"#,
        ).unwrap();
        let state = crate::hati_ha::parse_initial_state(
            br#"{"entity_id":"climate.room","state":"heat","attributes":{"temperature":20,"min_temp":10,"max_temp":25}}"#,
            "climate.room",
        ).unwrap();
        let mut view = crate::hati_live::test_view(state);
        let rect = layout_tiles(&grid, 1280, 800)[0].rect;
        let start = climate_gauge_point(rect, 20.0).unwrap();
        let mut drag = ClimateDrag::begin(&grid, &view, 1280, 800, start).expect("knob should accept a press");
        assert_eq!(drag.command(&grid, &view).unwrap(), None);
        assert!(drag.update(climate_gauge_point(rect, 22.5).unwrap()));
        assert_eq!(drag.value, 22.5);
        assert_eq!(drag.command(&grid, &view).unwrap(), Some(Command::ClimateTemperature(22.5)));
        assert!(drag.update(start));
        assert_eq!(drag.command(&grid, &view).unwrap(), None);
        assert!(drag.update(climate_gauge_point(rect, 35.0).unwrap()));
        assert_eq!(drag.value, 25.0);
        assert_eq!(drag.command(&grid, &view).unwrap(), Some(Command::ClimateTemperature(25.0)));
        view.entries[0].state.as_mut().unwrap().climate.as_mut().unwrap().target_temp_step = Some(2.0);
        assert!(drag.command(&grid, &view).is_err());
        view.entries[0].state.as_mut().unwrap().climate.as_mut().unwrap().target_temp_step = None;
        view.entries[0].state.as_mut().unwrap().climate.as_mut().unwrap().temperature = Some(21.0);
        assert!(drag.command(&grid, &view).is_err());
        view.connected = false;
        assert!(drag.command(&grid, &view).is_err());
        assert!(ClimateDrag::begin(&grid, &view, 1280, 800, start).is_none());
    }

    #[test]
    fn climate_knob_drag_rejects_non_knob_and_range_targets() {
        let grid = Grid::from_json(
            br#"[{"type":17,"climate_entity":"climate.room","span_w":2,"span_h":2}]"#,
        ).unwrap();
        let state = crate::hati_ha::parse_initial_state(
            br#"{"entity_id":"climate.room","state":"heat","attributes":{"temperature":20}}"#,
            "climate.room",
        ).unwrap();
        let mut view = crate::hati_live::test_view(state);
        let rect = layout_tiles(&grid, 1280, 800)[0].rect;
        let (cx, cy, _, _) = climate_gauge_geometry(rect).unwrap();
        assert!(ClimateDrag::begin(&grid, &view, 1280, 800, (cx, cy)).is_none());
        let climate = view.entries[0].state.as_mut().unwrap().climate.as_mut().unwrap();
        assert_eq!(climate_drag_temperature(rect, (cx, cy), climate), None);
        assert_eq!(climate_drag_temperature(rect, (cx + 100, cy + 100), climate), Some(35.0));
        assert_eq!(climate_drag_temperature(rect, (cx - 100, cy + 100), climate), Some(5.0));
        climate.target_temp_step = Some(1.0);
        assert_eq!(climate_drag_temperature(rect, climate_gauge_point(rect, 22.5).unwrap(), climate), Some(23.0));
        climate.target_temp_step = Some(0.0);
        assert!(climate_drag_limits(climate).is_none());
        climate.min_temp = Some(18.3);
        climate.max_temp = Some(24.2);
        climate.target_temp_step = Some(0.1);
        assert_eq!(climate_drag_temperature(rect, climate_gauge_point(rect, 35.0).unwrap(), climate), Some(24.2));
        assert_eq!(climate_drag_temperature(rect, climate_gauge_point(rect, 5.0).unwrap(), climate), Some(18.3));
        climate.min_temp = None;
        climate.max_temp = None;
        climate.target_temp_step = None;
        climate.target_temp_low = Some(18.0);
        climate.target_temp_high = Some(24.0);
        let start = climate_gauge_point(rect, 20.0).unwrap();
        assert!(ClimateDrag::begin(&grid, &view, 1280, 800, start).is_none());
    }

    #[test]
    fn climate_pointer_events_send_only_on_release() {
        let grid = Grid::from_json(
            br#"[{"type":17,"climate_entity":"climate.room","span_w":2,"span_h":2}]"#,
        ).unwrap();
        let state = crate::hati_ha::parse_initial_state(
            br#"{"entity_id":"climate.room","state":"heat","attributes":{"temperature":20}}"#,
            "climate.room",
        ).unwrap();
        let view = crate::hati_live::test_view(state);
        let rect = layout_tiles(&grid, 1280, 800)[0].rect;
        let start = climate_gauge_point(rect, 20.0).unwrap();
        let end = climate_gauge_point(rect, 23.0).unwrap();
        let mut drag = None;
        let event = |drag: &mut Option<ClimateDrag>, buttons, press, point| {
            climate_drag_event(drag, Some(&grid), Some(&view), true, (1280, 800), buttons, press, point)
        };
        assert!(event(&mut drag, 1 | (1 << 8), Some(start), start).1.is_none());
        assert!(event(&mut drag, 1, None, end).1.is_none());
        assert_eq!(drag.as_ref().unwrap().value, 23.0);
        assert_eq!(event(&mut drag, 1 << 16, None, end).1.unwrap().unwrap(), ("climate.room".into(), Command::ClimateTemperature(23.0)));
        assert!(drag.is_none());
        assert!(event(&mut drag, 1 << 16, None, end).1.is_none());

        assert_eq!(
            event(&mut drag, (1 << 8) | (1 << 16), Some(start), end).1.unwrap().unwrap(),
            ("climate.room".into(), Command::ClimateTemperature(23.0)),
        );
        assert!(event(&mut drag, 1 | (1 << 8) | (1 << 16), Some(start), start).1.is_none());
        assert!(drag.is_some());
        assert!(event(&mut drag, 1 << 16, None, start).1.is_none());
    }

    #[test]
    fn climate_drag_redraw_is_limited_to_the_tile() {
        assert_eq!(climate_redraw(true, Some(4), Some(4)), Some(ClimateRedraw::Tile(4)));
        assert_eq!(climate_redraw(true, Some(4), None), Some(ClimateRedraw::Tile(4)));
        assert_eq!(climate_redraw(false, Some(4), Some(4)), None);
        assert_eq!(climate_redraw(true, Some(4), Some(5)), Some(ClimateRedraw::Full));
    }

    #[test]
    fn climate_preview_dirties_only_its_tile_and_keeps_buttons() {
        use std::sync::atomic::{AtomicU8, Ordering};
        use std::time::{Duration, Instant};

        static STAGE: AtomicU8 = AtomicU8::new(0);
        fn program() {
            let grid = Grid::from_json(
                br#"[{"type":17,"climate_entity":"climate.room","span_w":2,"span_h":2}]"#,
            ).unwrap();
            let state = crate::hati_ha::parse_initial_state(
                br#"{"entity_id":"climate.room","state":"heat","attributes":{"temperature":20}}"#,
                "climate.room",
            ).unwrap();
            let view = crate::hati_live::test_view(state);
            let fonts = Fonts::test_fonts();
            sys::fenster(1279, 799, 0x01_101820, 0, Some("Climate test"));
            draw_grid(&fonts, &grid, 1280, 800, None, Some(&view), None);
            STAGE.store(1, Ordering::SeqCst);
            while STAGE.load(Ordering::SeqCst) != 2 {
                std::thread::sleep(Duration::from_millis(1));
            }
            let rect = layout_tiles(&grid, 1280, 800)[0].rect;
            let mut drag = ClimateDrag::begin(&grid, &view, 1280, 800, climate_gauge_point(rect, 20.0).unwrap()).unwrap();
            assert!(drag.update(climate_gauge_point(rect, 24.0).unwrap()));
            assert!(redraw_climate_tile(&fonts, &grid, 0, Some(&view), Some(&drag)));
            STAGE.store(3, Ordering::SeqCst);
            loop { sys::warte_ereignis_max(10); }
        }
        static PROGRAMS: &[kern::ProgrammEintrag] = &[
            kern::ProgrammEintrag { name: "climate-redraw-test", heap_kb: 2048, stapel_kb: 128, start: program },
        ];
        let wait_for = |stage| {
            let start = Instant::now();
            while STAGE.load(Ordering::SeqCst) != stage {
                assert!(start.elapsed() < Duration::from_secs(10), "climate test stage {stage}");
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        let snapshot = || {
            let mut image = kern::grafik::Puffer::neu(1280, 800, 0);
            assert!(sys::foto_in(&mut image));
            image.px
        };
        STAGE.store(0, Ordering::SeqCst);
        kern::init(&kern::PC, PROGRAMS);
        kern::fenster::bildschirm(1280, 800);
        let pid = kern::starte_name("climate-redraw-test").unwrap();
        wait_for(1);
        let before = snapshot();
        let buttons = kern::kern_abschnitt(|| kern::fenster::mit_welt(|world| {
            world.schmutz_holen();
            world.slots.iter().flatten().find(|f| f.pid == pid).unwrap().fenster.as_ref().unwrap()
                .knoepfe.iter().map(|button| button.id).collect::<Vec<_>>()
        }));
        STAGE.store(2, Ordering::SeqCst);
        wait_for(3);
        let after = snapshot();
        let grid = Grid::from_json(br#"[{"type":17,"span_w":2,"span_h":2}]"#).unwrap();
        let rect = layout_tiles(&grid, 1280, 800)[0].rect;
        let (dirty, after_buttons) = kern::kern_abschnitt(|| kern::fenster::mit_welt(|world| {
            let dirty = world.schmutz_holen();
            let buttons = world.slots.iter().flatten().find(|f| f.pid == pid).unwrap().fenster.as_ref().unwrap()
                .knoepfe.iter().map(|button| button.id).collect::<Vec<_>>();
            (dirty, buttons)
        }));
        assert!(!dirty.is_empty());
        assert!(dirty.iter().all(|clip| clip.x0 >= rect.x && clip.y0 >= rect.y
            && clip.x1 <= rect.x + rect.width && clip.y1 <= rect.y + rect.height));
        assert_eq!(buttons, after_buttons);
        assert!(before.iter().zip(&after).enumerate().any(|(i, (a, b))| {
            let (x, y) = ((i % 1280) as i32, (i / 1280) as i32);
            x >= rect.x && x < rect.x + rect.width && y >= rect.y && y < rect.y + rect.height && a != b
        }));
        assert!(before.iter().zip(&after).enumerate().all(|(i, (a, b))| {
            let (x, y) = ((i % 1280) as i32, (i / 1280) as i32);
            x >= rect.x && x < rect.x + rect.width && y >= rect.y && y < rect.y + rect.height || a == b
        }));
        assert!(kern::beende(pid));
    }

    #[test]
    fn scene_tiles_collect_legacy_and_canonical_entities_once() {
        let grid = Grid::from_json(
            br#"[{"type":2,"scene_alias":"scene.evening"},{"type":2,"col":1,"entity_id":"scene.evening"},{"type":2,"col":2,"scene_entity":"script.goodnight"}]"#,
        ).unwrap();
        assert_eq!(visible_entities(Some(&grid), 1280, 800), ["scene.evening", "script.goodnight"]);
        assert_eq!(tile_entity(&grid.tiles()[0]), Some("scene.evening"));
        assert_eq!(tile_entity(&grid.tiles()[2]), Some("script.goodnight"));
    }

    #[test]
    fn tile_icons_use_configured_names_folder_icons_and_known_defaults() {
        let grid = Grid::from_json(
            br#"[{"type":10,"icon_name":"mdi:bed"},{"type":4,"navigate_target":1},{"type":9},{"type":15},{"type":99,"icon_name":"help"},{"type":5,"icon_name":"none"}]"#,
        ).unwrap();
        let folders = FolderList::from_json(br#"[{"id":1,"name":"Bedroom","icon_name":"chair-rolling"}]"#).unwrap();
        assert_eq!(tile_icon_name(&grid.tiles()[0], None), Some("mdi:bed"));
        assert_eq!(tile_icon_name(&grid.tiles()[1], Some(&folders)), Some("chair-rolling"));
        assert_eq!(tile_icon_name(&grid.tiles()[1], None), Some("folder"));
        assert_eq!(tile_icon_name(&grid.tiles()[2], None), Some("clock-outline"));
        assert_eq!(tile_icon_name(&grid.tiles()[3], None), Some("television"));
        assert_eq!(tile_icon_name(&grid.tiles()[4], None), Some("help"));
        assert_eq!(tile_icon_name(&grid.tiles()[5], None), Some("none"));
    }

    #[test]
    fn tile_icons_fit_a_640_by_360_display() {
        let grid = Grid::from_json(br#"[{"type":4,"title":"Home","icon_name":"mdi:home"}]"#).unwrap();
        let tiles = layout_tiles(&grid, 640, 360);
        assert_eq!(tiles.len(), 1);
        assert_eq!(tile_icon_name(tiles[0].data, None), Some("mdi:home"));
        let rect = tiles[0].rect;
        let (x, y, small) = tile_icon_position(rect).expect("Material icon hidden on a standard tile");
        assert!(small);
        assert!(x >= rect.x && x + 16 <= rect.x + rect.width);
        assert!(y >= rect.y && y + 16 <= rect.y + rect.height);
        assert_eq!(tile_icon_content(rect, TILE_TEXT, true, small).width, rect.width);
        let large = layout_tiles(&grid, 1280, 800)[0].rect;
        assert!(matches!(tile_icon_position(large), Some((_, _, false))));
        assert_eq!(tile_icon_content(large, TILE_TEXT, true, false).width, large.width - 40);
        assert!(settings_battery_y(large, true) >= large.y + 12 + 32);
        assert_eq!(settings_battery_y(large, false), large.y + 8);
        assert!(tile_icon_position(TileRect { x: 0, y: 0, width: 47, height: 39 }).is_none());
    }

    #[test]
    fn compact_icon_preserves_text_and_clock_date_space() {
        let fonts = Fonts::test_fonts();
        let grid = Grid::from_json(br#"[{"type":10,"title":"Home","icon_name":"home"}]"#).unwrap();
        let rect = layout_tiles(&grid, 640, 360)[0].rect;
        let (x, y, small) = tile_icon_position(rect).unwrap();
        let content = tile_icon_content(rect, TILE_TEXT, true, small);
        assert_eq!(wrap_font_text(&fonts, "WWWWWW", 20, content.width - 16, 1), ["WWWWWW"]);

        let clock = tile_icon_content(rect, TILE_CLOCK, true, small);
        let top = compact_icon_line_rect(clock, Some((x, y)), rect.y + 8, 24);
        let date = compact_icon_line_rect(clock, Some((x, y)), rect.y + 32, 24);
        assert!(top.x + top.width - 8 <= x);
        assert_eq!(date.width, rect.width);
        assert_eq!(fonts.fit("11.11.1111", 14, date.width - 16), "11.11.1111");
    }

    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn new() -> Self {
            let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
            let path = std::env::temp_dir().join(format!("esp32os-hati-store-{}-{unique}", std::process::id()));
            std::fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn legacy_grid_preserves_unknown_fields_and_type_ids() {
        let data = br#"{"future_root":true,"tiles":[{},{"type":3,"future":{"items":[1,true,"x"],"large":18446744073709551616},"sensor_entity":"sensor.old"},{"type":99,"col":5,"row":3,"span_w":2,"span_h":2}]}"#;
        let grid = Grid::from_json(data).unwrap();
        let reloaded = Grid::from_json(&grid.to_json().unwrap()).unwrap();
        assert_eq!(grid, reloaded);
        assert_eq!(grid.tiles()[1]["type"], 3);
        assert_eq!(grid.tiles()[1]["sensor_entity"], "sensor.old");
        assert_eq!(grid.tiles()[1]["future"]["items"], json!([1, true, "x"]));
        assert!(std::str::from_utf8(&grid.to_json().unwrap()).unwrap().contains("18446744073709551616"));
        let saved: Value = serde_json::from_slice(&grid.to_json().unwrap()).unwrap();
        assert_eq!(saved["future_root"], true);
        assert!(serde_json::from_slice::<Value>(&grid.to_api_json().unwrap()).unwrap().is_array());
        assert_eq!(grid.tiles()[2]["type"], 99);
    }

    #[test]
    fn grid_limits_and_geometry_are_enforced() {
        let mut at_limit = b"[]".to_vec();
        at_limit.resize(MAX_GRID_BYTES, b' ');
        assert!(Grid::from_json(&at_limit).is_ok());
        at_limit.push(b' ');
        assert!(matches!(Grid::from_json(&at_limit), Err(GridError::TooLarge)));
        assert!(matches!(Grid::from_json(&vec![b' '; MAX_GRID_BYTES + 1]), Err(GridError::TooLarge)));
        assert!(Grid::from_json(serde_json::to_vec(&vec![json!({}); 35]).unwrap().as_slice()).is_ok());
        assert!(matches!(
            Grid::from_json(serde_json::to_vec(&vec![json!({}); 36]).unwrap().as_slice()),
            Err(GridError::TooManyTiles)
        ));
        for tile in [
            json!({"col":7}),
            json!({"row":5}),
            json!({"col":6,"span_w":2}),
            json!({"row":4,"span_h":2}),
            json!({"span_w":0}),
            json!({"col":-1}),
            json!(null),
        ] {
            assert!(matches!(
                Grid::from_json(serde_json::to_vec(&json!([tile])).unwrap().as_slice()),
                Err(GridError::InvalidTile { .. })
            ));
        }
        assert!(Grid::from_json(br#"[{"col":6,"row":4}]"#).is_ok());
        assert!(matches!(Grid::from_json(br#"{"grids":{"0":[]}}"#), Err(GridError::MissingTiles)));
    }

    #[test]
    fn tile_layout_matches_the_seven_by_five_grid_and_first_tile_wins_overlap() {
        let grid = Grid::from_json(
            br#"[{"type":10,"col":0,"row":0,"span_w":2,"span_h":2},{"type":1,"col":1,"row":1},{"type":10,"col":2,"row":0}]"#,
        )
        .unwrap();
        let layout = layout_tiles(&grid, 1280, 800);

        assert_eq!(layout.len(), 2);
        assert_eq!(layout[0].rect, TileRect { x: 8, y: 8, width: 356, height: 310 });
        assert_eq!(layout[1].rect, TileRect { x: 370, y: 8, width: 175, height: 152 });
        assert_eq!(layout[0].data["type"], TILE_TEXT);
    }

    #[test]
    fn settings_fallback_depends_on_actual_visible_tiles() {
        let visible = Grid::from_json(br#"[{"type":7}]"#).unwrap();
        let covered = Grid::from_json(br#"[{"type":10,"col":0,"row":0},{"type":7,"col":0,"row":0}]"#).unwrap();
        let empty = Grid::from_json(br#"[]"#).unwrap();
        assert!(has_visible_settings(&visible, 1280, 800));
        assert!(!has_visible_settings(&visible, 50, 40));
        assert!(!has_visible_settings(&covered, 1280, 800));
        assert!(!has_visible_settings(&empty, 1280, 800));
        assert!(settings_tile_for_button(&visible, TILE_BUTTON_BASE));
        assert!(!settings_tile_for_button(&visible, TILE_BUTTON_BASE + 1));
        assert!(!settings_tile_for_button(&visible, TILE_BUTTON_BASE - 1));
        assert!(!settings_tile_for_button(&covered, TILE_BUTTON_BASE));
        assert_eq!(navigation_target(&json!({"type":7})), None);
    }

    #[test]
    fn folder_navigation_rejects_bad_targets_and_back_returns_home() {
        assert_eq!(navigation_target(&json!({"type":4,"navigate_target":7})), Some(7));
        assert_eq!(navigation_target(&json!({"type":4,"navigate_target":"9"})), Some(9));
        assert_eq!(navigation_target(&json!({"type":4,"navigate_target":10})), None);
        assert_eq!(navigation_target(&json!({"type":4,"navigate_target":-1})), None);
        assert_eq!(navigation_target(&json!({"type":8})), Some(0));
        assert_eq!(navigation_target(&json!({"type":5,"navigate_target":2})), None);

        let grid = Grid::from_json(br#"[{"type":10},{"type":4,"navigate_target":3},{"type":8}]"#).unwrap();
        assert_eq!(navigation_target_for_button(&grid, TILE_BUTTON_BASE + 1), Some(3));
        assert_eq!(navigation_target_for_button(&grid, TILE_BUTTON_BASE + 2), Some(0));
        assert_eq!(navigation_target_for_button(&grid, TILE_BUTTON_BASE + 3), None);
        assert_eq!(navigation_target_for_button(&grid, TILE_BUTTON_BASE - 1), None);
    }

    #[test]
    fn empty_tiles_do_not_block_later_tiles_and_small_display_has_no_layout() {
        let grid = Grid::from_json(br#"[{"col":1,"row":0,"span_w":2},{"type":10,"col":2,"row":0}]"#).unwrap();
        let layout = layout_tiles(&grid, 1280, 800);

        assert_eq!(layout.len(), 1);
        assert_eq!(layout[0].rect.x, 370);
        assert!(layout_tiles(&grid, 50, 40).is_empty());
    }

    #[test]
    fn displayed_text_is_bounded_by_characters_without_splitting_utf8() {
        assert_eq!(fit_text("aé🙂bc", 3), "aé🙂");
        assert_eq!(fit_text("first line\nsecond line", 20), "first line");
    }

    #[test]
    fn text_tiles_wrap_using_proportional_widths() {
        let fonts = Fonts::test_fonts();
        assert_eq!(wrap_font_text(&fonts, "Wii Wii", 20, 16, 2), ["Wii", "Wii"]);
        assert_eq!(wrap_font_text(&fonts, "Wii\nWi", 20, 16, 2), ["Wii", "Wi"]);
        assert_eq!(wrap_font_text(&fonts, "WW", 20, 10, 2), ["W", "W"]);
    }

    #[test]
    fn text_tiles_bound_visible_lines_and_mark_truncation() {
        let fonts = Fonts::test_fonts();
        let lines = wrap_font_text(&fonts, "Wii Wii Wii", 20, 16, 2);
        assert_eq!(lines, ["Wii", "W..."]);
        let long = "i".repeat(9_000);
        let lines = wrap_font_text(&fonts, &long, 20, 30, 40);
        assert_eq!(lines.len(), 32);
        assert!(lines.iter().all(|line| fonts.width(line, 20) <= 30));
    }

    #[test]
    fn clock_uses_requested_size_and_fits_available_space() {
        let fonts = Fonts::test_fonts();
        assert_eq!(clock_size(&fonts, 40, 40, "Wi", 50, 40), Some(40));
        assert_eq!(clock_size(&fonts, 40, 40, "Wi", 50, 28), Some(28));
        assert_eq!(clock_size(&fonts, 20, 40, "Wi", 50, 40), Some(20));
        assert_eq!(clock_size(&fonts, 20, 40, "Wi", 50, 8), None);
    }

    #[test]
    fn clock_formats_support_hati_time_date_and_weekday_options() {
        assert_eq!(format_clock_time(0, 5, 0), "00:05");
        assert_eq!(format_clock_time(12, 9, 2), "12:09 PM");
        assert_eq!(format_clock_time(23, 9, 2), "11:09 PM");
        assert_eq!(format_clock_date(2026, 5, 3, 0, None), "03.05.2026");
        assert_eq!(format_clock_date(2026, 5, 3, 2, None), "05/03/2026");
        assert_eq!(format_clock_date(2026, 5, 3, 3, Some("Sunday")), "Sunday, 2026/05/03");
    }

    #[test]
    fn clock_options_preserve_legacy_fields_and_default_to_time() {
        let legacy = clock_options(&json!({"sensor_decimals":"3","sensor_gauge_min":"2","sensor_gauge_max":"3"}));
        assert_eq!(legacy.flags, 3);
        assert_eq!(legacy.time_format, 2);
        assert_eq!(legacy.date_format, 3);

        let explicit = clock_options(&json!({
            "clock_flags": 3,
            "clock_show_time": "0",
            "clock_show_date": "1",
            "clock_show_weekday": true
        }));
        assert_eq!(explicit.flags, 2);
        assert!(explicit.weekday);

        assert_eq!(clock_options(&json!({"clock_flags":0})).flags, 1);
        assert_eq!(clock_options(&json!({})).flags, 1);
    }

    #[test]
    fn invalid_edits_do_not_change_the_grid() {
        let mut grid = Grid::from_json(br#"{"future_root":true,"tiles":[{"type":1,"title":"before"}]}"#).unwrap();
        let before = grid.clone();
        assert!(grid.replace_tile(0, json!({"col":6,"span_w":2})).is_err());
        assert_eq!(grid, before);
        assert!(grid.replace_tile(1, json!({})).is_err());
        assert_eq!(grid, before);
        assert!(matches!(
            grid.replace_tile(0, json!({"unknown": "x".repeat(MAX_GRID_BYTES)})),
            Err(GridError::TooLarge)
        ));
        assert_eq!(grid, before);
        grid.replace_tile(0, json!({"type":2,"title":"after"})).unwrap();
        assert_eq!(grid.tiles()[0]["title"], "after");
        let saved: Value = serde_json::from_slice(&grid.to_json().unwrap()).unwrap();
        assert_eq!(saved["future_root"], true);
    }

    #[test]
    fn full_backup_round_trip_preserves_folders_screensaver_and_unknown_fields() {
        let source = json!({
            "version": 3,
            "exported_at": "2026-12-18T06:00:00.000Z",
            "folders": [
                {"id": 0, "parent_id": 0, "name": "Home", "icon_name": "", "future_folder": true},
                {"id": 1, "parent_id": 0, "name": "Room", "icon_name": "home", "pin_enabled": false}
            ],
            "grids": {
                "0": [{"type": 22, "col": 0, "row": 0, "future_tile": {"n": 18446744073709551616u128}}],
                "1": [{"type": 5, "entity_id": "light.room"}]
            },
            "screensaver": {
                "version": 2,
                "config": {"duration_seconds": 15, "future_setting": "keep"},
                "grid": [{"type": 10, "title": "Good night"}],
                "source_layout": {"screen_width": 1280, "screen_height": 800, "grid_cols": 7, "grid_rows": 5},
                "future_screensaver": [1, 2, 3]
            },
            "future_root": {"nested": true}
        });
        let input = serde_json::to_vec(&source).unwrap();
        let backup = Backup::from_json(&input).unwrap();
        let output: Value = serde_json::from_slice(&backup.to_json().unwrap()).unwrap();

        assert_eq!(output, source);
        assert_eq!(backup.grid_tiles(0).unwrap()[0]["type"], 22);
        assert_eq!(backup.grid_tiles(1).unwrap()[0]["entity_id"], "light.room");
        assert_eq!(backup.grid_tiles(10), None);
        assert_eq!(backup.folders().unwrap().len(), 2);
    }

    #[test]
    fn legacy_full_backup_accepts_missing_folder_and_screensaver_metadata() {
        let source = json!({
            "grids": {"0": [{"type": 1}]},
            "screensaver_config": {"version": 2, "show_time": true},
            "screensaver_grid": [{"type": 10, "title": "Rest"}]
        });
        let input = serde_json::to_vec(&source).unwrap();
        let backup = Backup::from_json(&input).unwrap();
        let output: Value = serde_json::from_slice(&backup.to_json().unwrap()).unwrap();
        assert_eq!(output, source);
        assert!(backup.folders().is_none());
    }

    #[test]
    fn folder_api_wrapper_shape_is_preserved() {
        let source = json!({
            "grids": {"0": []},
            "folders": {
                "success": true,
                "folders": [{"id": 0, "name": "Home", "server_extension": 7}]
            }
        });
        let input = serde_json::to_vec(&source).unwrap();
        let backup = Backup::from_json(&input).unwrap();
        let output: Value = serde_json::from_slice(&backup.to_json().unwrap()).unwrap();

        assert_eq!(output, source);
        assert_eq!(backup.folders().unwrap()[0]["server_extension"], 7);
    }

    #[test]
    fn folder_list_preserves_persisted_and_api_shapes() {
        for data in [
            br#"{"future":true,"folders":[{"id":0,"name":"Home","icon_name":"","unknown":1}]}"#.as_slice(),
            br#"{"success":true,"folders":[{"id":0,"name":"Home","extra":"keep"}]}"#.as_slice(),
            br#"[{"id":0,"name":"Home"}]"#.as_slice(),
        ] {
            let folders = FolderList::from_json(data).unwrap();
            let original: Value = serde_json::from_slice(data).unwrap();
            let round_trip: Value = serde_json::from_slice(&folders.to_json().unwrap()).unwrap();
            assert_eq!(round_trip, original);
            assert_eq!(folders.entries()[0]["id"], 0);
        }
        assert!(FolderList::from_json(br#"{"success":false,"folders":[]}"#).is_err());
        assert!(FolderList::from_json(br#"[{"id":0},{"id":0}]"#).is_err());
        assert!(FolderList::from_json(&vec![b' '; MAX_FOLDER_BYTES + 1]).is_err());
    }

    #[test]
    fn folder_names_are_available_from_both_supported_shapes() {
        for data in [
            br#"[{"id":0,"name":"Home"},{"id":3,"name":"Kitchen"},{"id":4,"name":""}]"#.as_slice(),
            br#"{"folders":[{"id":0,"name":"Home"},{"id":3,"name":"Kitchen"},{"id":4,"name":""}]}"#.as_slice(),
        ] {
            let folders = FolderList::from_json(data).unwrap();
            assert_eq!(folders.name(0), Some("Home"));
            assert_eq!(folders.name(3), Some("Kitchen"));
            assert_eq!(folders.name(4), None);
            assert_eq!(folders.name(9), None);
        }
    }

    #[test]
    fn missing_folder_metadata_uses_localized_fallback_names() {
        assert_eq!(display_folder_name(0, None), t("Home", "Startseite"));
        assert_eq!(display_folder_name(3, None), format!("{} 4", t("Folder", "Ordner")));
    }

    #[test]
    fn navigation_labels_use_metadata_but_preserve_explicit_titles() {
        let folders = FolderList::from_json(br#"[{"id":0,"name":"Home"},{"id":3,"name":"Kitchen"}]"#).unwrap();
        assert_eq!(navigation_label(&json!({"type":4,"navigate_target":3}), Some(&folders)), "Kitchen");
        assert_eq!(
            navigation_label(&json!({"type":4,"navigate_target":3,"title":"Upstairs"}), Some(&folders)),
            "Upstairs"
        );
        assert_eq!(navigation_label(&json!({"type":4,"navigate_target":12}), Some(&folders)), t("Folder", "Ordner"));
    }

    #[test]
    fn home_assistant_base_url_accepts_http_and_https_without_userinfo() {
        assert_eq!(
            normalize_ha_base_url(" https://ha.example:8123/homeassistant/ "),
            Some("https://ha.example:8123/homeassistant".to_owned())
        );
        assert_eq!(normalize_ha_base_url("http://ha.example:8123/"), Some("http://ha.example:8123".to_owned()));
        assert_eq!(normalize_ha_base_url("ftp://ha.example"), None);
        assert_eq!(normalize_ha_base_url("http://user@ha.example"), None);
        assert_eq!(normalize_ha_base_url("https://user@ha.example"), None);
        assert_eq!(normalize_ha_base_url("https://ha.example/api?token=secret"), None);
        assert_eq!(normalize_ha_base_url("https://ha.example\n/api"), None);
    }

    #[test]
    fn admin_home_assistant_settings_keep_tokens_private_and_validate_updates() {
        let current = ("https://old.example".to_owned(), "existing-secret".to_owned());
        let update = br#"{"home_assistant_url":"https://ha.example:8123","home_assistant_token":""}"#;
        assert_eq!(
            resolve_admin_home_assistant_settings(
                parse_admin_home_assistant_settings(update).unwrap(),
                Some(current.clone())
            )
            .unwrap(),
            Some(("https://ha.example:8123".to_owned(), "existing-secret".to_owned()))
        );

        let replacement = br#"{"home_assistant_url":"https://ha.example","home_assistant_token":"new-secret"}"#;
        assert_eq!(
            resolve_admin_home_assistant_settings(parse_admin_home_assistant_settings(replacement).unwrap(), None)
                .unwrap(),
            Some(("https://ha.example".to_owned(), "new-secret".to_owned()))
        );
        assert_eq!(
            resolve_admin_home_assistant_settings(
                parse_admin_home_assistant_settings(br#"{"clear":true}"#).unwrap(),
                None
            )
            .unwrap(),
            None
        );
        let http = br#"{"home_assistant_url":"http://ha.example","home_assistant_token":"new-secret"}"#;
        assert_eq!(
            resolve_admin_home_assistant_settings(parse_admin_home_assistant_settings(http).unwrap(), None).unwrap(),
            Some(("http://ha.example".to_owned(), "new-secret".to_owned()))
        );
        assert_eq!(
            resolve_admin_home_assistant_settings(
                parse_admin_home_assistant_settings(br#"{"home_assistant_url":"https://ha.example"}"#).unwrap(),
                None
            ),
            Err("Home Assistant token is required")
        );
        assert!(matches!(
            parse_admin_home_assistant_settings(
                br#"{"home_assistant_url":"https://ha.example","home_assistant_token":"bad token"}"#
            ),
            Err("invalid Home Assistant token")
        ));

        let response = home_assistant_settings_json(Some(&current)).expect("settings response must serialize");
        let response: Value = serde_json::from_slice(&response).unwrap();
        assert_eq!(
            response,
            json!({
                "home_assistant_url": "https://old.example",
                "home_assistant_token_configured": true
            })
        );
        assert!(!response.to_string().contains("existing-secret"));

        let oversized = vec![b' '; MAX_ADMIN_SETTINGS_BYTES + 1];
        assert_eq!(admin_put_home_assistant_settings(&oversized).status, 413);
    }

    #[test]
    fn admin_api_round_trips_tiles_and_folders_without_losing_unknown_fields() {
        let directory = TestDirectory::new();
        let store = Store::new(directory.0.clone());
        let tile_input = br#"[{"type":22,"entity_id":"sensor.room","future":{"keep":true}}]"#;
        let folder_input = br#"[{"id":0,"name":"Home","icon_name":"","future_folder":9}]"#;

        assert_eq!(admin_api_request(&store, "GET", "/admin/tiles", &[]).body, b"[]");
        assert_eq!(admin_api_request(&store, "PUT", "/admin/tiles?folder=3", tile_input).status, 200);
        let tile_output = admin_api_request(&store, "GET", "/admin/tiles?folder=3", &[]).body;
        assert_eq!(
            serde_json::from_slice::<Value>(&tile_output).unwrap(),
            serde_json::from_slice::<Value>(tile_input).unwrap()
        );
        assert_eq!(admin_api_request(&store, "PUT", "/admin/folders", folder_input).status, 200);
        let folder_output = admin_api_request(&store, "GET", "/admin/folders", &[]).body;
        assert_eq!(
            serde_json::from_slice::<Value>(&folder_output).unwrap(),
            serde_json::from_slice::<Value>(folder_input).unwrap()
        );
    }

    #[test]
    fn admin_grid_document_round_trip_preserves_wrapper_and_large_numbers() {
        let directory = TestDirectory::new();
        let store = Store::new(directory.0.clone());
        let original = br#"{"future_root":18446744073709551616,"tiles":[{"type":10,"text_value":"hello","future":18446744073709551616}]}"#;
        assert_eq!(admin_api_request(&store, "PUT", "/admin/tiles?folder=2", original).status, 200);
        let document = admin_api_request(&store, "GET", "/admin/tiles?folder=2&document=1", &[]);
        assert_eq!(document.status, 200);
        assert_eq!(
            serde_json::from_slice::<Value>(&document.body).unwrap(),
            serde_json::from_slice::<Value>(original).unwrap()
        );
        let legacy = admin_api_request(&store, "GET", "/admin/tiles?folder=2", &[]);
        assert!(serde_json::from_slice::<Value>(&legacy.body).unwrap().is_array());
        assert_eq!(admin_api_request(&store, "PUT", "/admin/tiles?folder=2", &document.body).status, 200);
        let restored = admin_api_request(&store, "GET", "/admin/tiles?folder=2&document=1", &[]);
        assert_eq!(
            serde_json::from_slice::<Value>(&restored.body).unwrap(),
            serde_json::from_slice::<Value>(original).unwrap()
        );
    }

    #[test]
    fn admin_api_rejects_bad_requests_without_mutating_stored_data() {
        let directory = TestDirectory::new();
        let store = Store::new(directory.0.clone());
        let original = br#"[{"type":1,"title":"original"}]"#;
        assert_eq!(admin_api_request(&store, "PUT", "/admin/tiles?folder=2", original).status, 200);

        for uri in ["/admin/tiles?folder=10", "/admin/tiles?folder=2&folder=3"] {
            assert_eq!(admin_api_request(&store, "GET", uri, &[]).status, 400);
        }
        assert_eq!(admin_api_request(&store, "PUT", "/admin/tiles?folder=2", br#"[{"col":7}]"#).status, 400);
        let saved = admin_api_request(&store, "GET", "/admin/tiles?folder=2", &[]).body;
        assert_eq!(
            serde_json::from_slice::<Value>(&saved).unwrap(),
            serde_json::from_slice::<Value>(original).unwrap()
        );

        assert_eq!(admin_api_request(&store, "POST", "/admin/tiles", &[]).status, 405);
        assert_eq!(admin_api_request(&store, "GET", "/admin/missing", &[]).status, 404);
        assert_eq!(admin_api_request(&store, "PUT", "/admin/folders", b"{bad json").status, 400);
    }

    #[test]
    fn store_round_trips_grids_and_folder_metadata() {
        let directory = TestDirectory::new();
        let store = Store::new(directory.0.clone());
        let grid = Grid::from_json(br#"{"future_root":true,"tiles":[{"type":22,"future":"kept"}]}"#).unwrap();
        let folders = FolderList::from_json(br#"{"folders":[{"id":0,"name":"Home","new_field":7}]}"#).unwrap();

        assert!(store.read_grid_json(0).unwrap().is_none());
        store.write_grid(3, &grid).unwrap();
        store.write_folder_list(&folders).unwrap();

        let grid_path = directory.0.join("t_f3.json");
        let saved_grid = store.read_grid_json(3).unwrap().unwrap();
        assert_eq!(Grid::from_json(&saved_grid).unwrap(), grid);
        assert_eq!(std::fs::read(&grid_path).unwrap(), saved_grid);
        assert_eq!(FolderList::from_json(&store.read_folder_list_json().unwrap().unwrap()).unwrap(), folders);
        assert!(!sidecar_path(&grid_path, "tmp").exists());
        assert!(!sidecar_path(&grid_path, "bak").exists());
    }

    #[test]
    fn store_reports_invalid_ids_and_oversized_saved_files() {
        let directory = TestDirectory::new();
        let store = Store::new(directory.0.clone());
        let grid = Grid::from_json(br#"[]"#).unwrap();
        assert!(matches!(store.write_grid(10, &grid), Err(StoreError::InvalidGridId(10))));
        assert!(matches!(store.read_grid_json(10), Err(StoreError::InvalidGridId(10))));

        std::fs::write(directory.0.join("t_f1.json"), vec![b' '; MAX_STORED_GRID_BYTES + 1]).unwrap();
        assert!(matches!(store.read_grid_json(1), Err(StoreError::TooLarge { limit: MAX_STORED_GRID_BYTES, .. })));
    }

    #[test]
    fn store_refuses_grids_the_hati_renderer_would_ignore() {
        let directory = TestDirectory::new();
        let store = Store::new(directory.0.clone());
        let path = directory.0.join("t_f0.json");
        let previous = br#"[{"type":1}]"#;
        fs::write(&path, previous).unwrap();
        let source = format!(r#"[{{"future":"{}"}}]"#, "x".repeat(MAX_STORED_GRID_BYTES));
        let grid = Grid::from_json(source.as_bytes()).unwrap();

        assert!(matches!(store.write_grid(0, &grid), Err(StoreError::TooLarge { limit: MAX_STORED_GRID_BYTES, .. })));
        assert_eq!(fs::read(path).unwrap(), previous);
    }

    #[test]
    fn store_recovers_a_backup_left_before_a_replacement() {
        let directory = TestDirectory::new();
        let store = Store::new(directory.0.clone());
        let target = directory.0.join("t_f0.json");
        let old = br#"[{"type":1,"retained":true}]"#;
        std::fs::write(sidecar_path(&target, "bak"), old).unwrap();
        std::fs::write(sidecar_path(&target, "tmp"), b"unfinished").unwrap();

        assert_eq!(store.read_grid_json(0).unwrap().unwrap(), old);
        assert_eq!(std::fs::read(&target).unwrap(), old);
        assert!(!sidecar_path(&target, "bak").exists());
        assert!(!sidecar_path(&target, "tmp").exists());
    }

    #[test]
    fn failed_store_replacement_leaves_the_previous_grid_intact() {
        let directory = TestDirectory::new();
        let store = Store::new(directory.0.clone());
        let path = directory.0.join("t_f0.json");
        let original = Grid::from_json(br#"[{"type":1,"title":"original"}]"#).unwrap();
        let replacement = Grid::from_json(br#"[{"type":2,"title":"replacement"}]"#).unwrap();
        store.write_grid(0, &original).unwrap();
        let original_bytes = std::fs::read(&path).unwrap();
        std::fs::create_dir(sidecar_path(&path, "tmp")).unwrap();

        assert!(matches!(store.write_grid(0, &replacement), Err(StoreError::Io { .. })));
        assert_eq!(std::fs::read(&path).unwrap(), original_bytes);
    }

    #[test]
    fn backup_rejects_invalid_grids_and_folder_metadata() {
        for invalid in [
            json!({"grids": {"10": []}}),
            json!({"grids": {"0": [{"col": 7}]}}),
            json!({"grids": {"0": []}, "folders": [{"id": 0}, {"id": 0}]}),
            json!({"grids": {"1": []}, "folders": [{"id": 0}]}),
            json!({"grids": {"0": []}, "screensaver": {"grid": [{"row": 5}]}}),
            json!({"grids": {"0": []}, "folders": [{"id": 0, "name": 1}]}),
        ] {
            assert!(Backup::from_json(&serde_json::to_vec(&invalid).unwrap()).is_err(), "{invalid}");
        }
    }

    #[test]
    fn invalid_backup_grid_replacement_leaves_the_backup_unchanged() {
        let mut backup = Backup::from_json(br#"{"folders":[{"id":0}],"grids":{"0":[{"title":"before"}]}}"#).unwrap();
        let before = backup.clone();
        assert!(backup.replace_grid(0, vec![json!({"col": 7})]).is_err());
        assert_eq!(backup, before);
        assert!(matches!(backup.replace_grid(1, vec![]), Err(BackupError::GridNotInFolder(1))));
        assert_eq!(backup, before);
        backup.replace_grid(0, vec![json!({"title":"after"})]).unwrap();
        assert_eq!(backup.grid_tiles(0).unwrap()[0]["title"], "after");
    }

    #[test]
    fn full_backup_size_is_bounded() {
        let oversized = format!(r#"{{"grids":{{}},"future":"{}"}}"#, "x".repeat(MAX_BACKUP_BYTES));
        assert!(matches!(Backup::from_json(oversized.as_bytes()), Err(BackupError::TooLarge)));
    }

    #[test]
    #[ignore = "requires HATI_TEST_BACKUP pointing to a local HATi export"]
    fn local_backup_grids_round_trip() {
        let path = std::env::var_os("HATI_TEST_BACKUP").expect("set HATI_TEST_BACKUP");
        let source = std::fs::read(path).expect("read backup");
        let backup = Backup::from_json(&source).expect("parse full backup");
        let round_trip: Value = serde_json::from_slice(&backup.to_json().unwrap()).unwrap();
        let original: Value = serde_json::from_slice(&source).expect("parse backup");
        assert_eq!(round_trip, original, "backup round-trip changed data");
        let grids = original["grids"].as_object().expect("backup grids");
        assert!(!grids.is_empty());
        for tiles in grids.values() {
            let raw = serde_json::to_vec(tiles).unwrap();
            let grid = Grid::from_json(&raw).expect("valid backup grid");
            let round_trip: Value = serde_json::from_slice(&grid.to_json().unwrap()).unwrap();
            assert!(&round_trip == tiles, "grid round-trip changed data");
        }
    }
}
