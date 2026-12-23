#![cfg_attr(not(test), no_std)]
#![cfg_attr(not(test), no_main)]

mod game;
#[cfg(test)]
mod tests;

use core::fmt::{self, Write};
use esp32os_app::{App, Font, BUTTON_CLOSE, EVENT_BUTTON, EVENT_REDRAW, Error, Result, WAIT_FOREVER};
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

fn nearest_sector(x: i32, y: i32) -> (usize, i32) {
    if x == 0 && y == 0 { return (0, 0); }
    // Dot products are ordered within each quadrant; the nearest competitor is adjacent.
    let quadrant = if y < 0 { if x >= 0 { 0 } else { 15 } } else if x >= 0 { 5 } else { 10 };
    let mut low = quadrant;
    let mut high = quadrant + 5;
    while low < high {
        let mid = (low + high) / 2;
        let (_, ax, ay) = SEGMENTS[mid];
        let (_, bx, by) = SEGMENTS[(mid + 1) % SEGMENTS.len()];
        let difference = (bx - ax) * x + (by - ay) * y;
        if difference > 0 || (mid == 19 && difference == 0) {
            low = mid + 1;
        } else {
            high = mid;
        }
    }
    let index = low % SEGMENTS.len();
    let (_, dx, dy) = SEGMENTS[index];
    let gap = |i: usize| { let (_, other_x, other_y) = SEGMENTS[i]; (dx - other_x) * x + (dy - other_y) * y };
    (index, gap((index + 19) % SEGMENTS.len()).min(gap((index + 1) % SEGMENTS.len())))
}

// Coordinates use quarter board units so the renderer can sample subpixels.
fn board_color(x: i32, y: i32, multiplier: u8) -> u32 {
    let distance = x * x + y * y;
    if distance > (214 * 4) * (214 * 4) {
        return BG;
    }
    if distance > (136 * 4) * (136 * 4) {
        return 0x181818;
    }
    if distance <= (5 * 4) * (5 * 4) {
        return if multiplier == 2 { 0xFF5A5F } else { 0xC83232 };
    }
    if distance <= (13 * 4) * (13 * 4) {
        return if matches!(multiplier, 1 | 2) { GOLD } else { 0x288A55 };
    }
    if ((129 * 4) * (129 * 4)..=(130 * 4) * (130 * 4)).contains(&distance) ||
       ((85 * 4) * (85 * 4)..=(86 * 4) * (86 * 4)).contains(&distance) ||
       ((78 * 4) * (78 * 4)..=(79 * 4) * (79 * 4)).contains(&distance) ||
       ((13 * 4) * (13 * 4)..=(14 * 4) * (14 * 4)).contains(&distance) {
        return 0x181818;
    }
    let (index, gap) = nearest_sector(x, y);
    if distance > (24 * 4) * (24 * 4) && gap < 3_200 {
        return 0x181818;
    }
    let band = if distance > (129 * 4) * (129 * 4) {
        2
    } else if distance > (79 * 4) * (79 * 4) && distance <= (85 * 4) * (85 * 4) {
        3
    } else {
        1
    };
    sector_color(index, band, multiplier)
}

fn sector_color(index: usize, band: u8, multiplier: u8) -> u32 {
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

fn rgb565_antialiased(colors: [u32; 4]) -> u16 {
    let mut r = 0;
    let mut g = 0;
    let mut b = 0;
    for color in colors {
        r += (color >> 16) & 0xFF;
        g += (color >> 8) & 0xFF;
        b += color & 0xFF;
    }
    (((r / 4) >> 3) << 11 | ((g / 4) >> 2) << 5 | ((b / 4) >> 3)) as u16
}

fn radial_zone(distance: i32) -> u8 {
    if distance <= (5 * 4) * (5 * 4) { 0 }
    else if distance <= (13 * 4) * (13 * 4) { 1 }
    else if distance <= (14 * 4) * (14 * 4) { 2 }
    else if distance <= (24 * 4) * (24 * 4) { 3 }
    else if distance < (78 * 4) * (78 * 4) { 4 }
    else if distance <= (79 * 4) * (79 * 4) { 5 }
    else if distance < (85 * 4) * (85 * 4) { 6 }
    else if distance <= (86 * 4) * (86 * 4) { 7 }
    else if distance < (129 * 4) * (129 * 4) { 8 }
    else if distance <= (130 * 4) * (130 * 4) { 9 }
    else if distance <= (136 * 4) * (136 * 4) { 10 }
    else if distance <= (214 * 4) * (214 * 4) { 11 }
    else { 12 }
}

fn sample_board_coords(x0: i32, x1: i32, y0: i32, y1: i32, multiplier: u8) -> u16 {
    let min_square = |a: i32, b: i32| {
        if a <= 0 && b >= 0 { 0 } else { (a * a).min(b * b) }
    };
    let min_distance = min_square(x0, x1) + min_square(y0, y1);
    let max_distance = (x0 * x0).max(x1 * x1) + (y0 * y0).max(y1 * y1);
    let zone = radial_zone(min_distance);
    if zone == radial_zone(max_distance) {
        let solid = match zone {
            0 => Some(if multiplier == 2 { 0xFF5A5F } else { 0xC83232 }),
            1 => Some(if matches!(multiplier, 1 | 2) { GOLD } else { 0x288A55 }),
            2 | 5 | 7 | 9 | 11 => Some(0x181818),
            12 => Some(BG),
            _ => {
                let (index, gap) = nearest_sector(x0, y0);
                // 2000 bounds the difference between any two direction components.
                let margin = 2000 * (x1 - x0 + y1 - y0);
                let wire = if zone == 3 { 0 } else { 3_200 };
                if gap > margin + wire {
                    let band = if zone == 6 { 3 } else if zone == 10 { 2 } else { 1 };
                    Some(sector_color(index, band, multiplier))
                } else {
                    None
                }
            }
        };
        if let Some(color) = solid {
            return rgb565_antialiased([color; 4]);
        }
    }
    rgb565_antialiased([
        board_color(x0, y0, multiplier), board_color(x1, y0, multiplier),
        board_color(x0, y1, multiplier), board_color(x1, y1, multiplier),
    ])
}

fn sample_board(app: &Canvas<'_, '_>, px: i32, py: i32, multiplier: u8) -> u16 {
    let x = (px - app.x(226)) * 4;
    let y = (py - app.y(240)) * 4;
    let scale = app.scale as i32;
    sample_board_coords((x + 1) * 1024 / scale, (x + 3) * 1024 / scale,
                        (y + 1) * 1024 / scale, (y + 3) * 1024 / scale, multiplier)
}

fn raster<F>(app: &App<'_>, x: i32, y: i32, width: u32, height: u32, sample: F) -> Result<()>
where F: Fn(i32, i32) -> u16 {
    const TILE_WIDTH: u32 = 256;
    const TILE_HEIGHT: u32 = 8;
    let mut pixels = [0u8; (TILE_WIDTH * TILE_HEIGHT * 2) as usize];
    for top in (0..height).step_by(TILE_HEIGHT as usize) {
        let rows = TILE_HEIGHT.min(height - top);
        for left in (0..width).step_by(TILE_WIDTH as usize) {
            let columns = TILE_WIDTH.min(width - left);
            for row in 0..rows {
                for col in 0..columns {
                    let pixel = sample(x + (left + col) as i32, y + (top + row) as i32).to_le_bytes();
                    let offset = ((row * columns + col) * 2) as usize;
                    pixels[offset..offset + 2].copy_from_slice(&pixel);
                }
            }
            app.draw_rgb565(x + left as i32, y + top as i32, columns, rows,
                            &pixels[..(columns * rows * 2) as usize])?;
        }
    }
    Ok(())
}

fn circle(app: &Canvas<'_, '_>, x: i32, y: i32, size: i32, radius: i32,
          fill: u32, multiplier: u8) -> Result<()> {
    let left = app.x(x);
    let top = app.y(y);
    let width = (app.x(x + size) - left) as u32;
    let height = (app.y(y + size) - top) as u32;
    let cx = (x + size / 2 - 226) * 4;
    let cy = (y + size / 2 - 240) * 4;
    raster(app.app, left, top, width, height, |px, py| {
        let mut colors = [0; 4];
        for (index, (sx, sy)) in [(1, 1), (3, 1), (1, 3), (3, 3)].iter().enumerate() {
            let bx = ((px - app.x(226)) * 4 + sx) * 1024 / app.scale as i32;
            let by = ((py - app.y(240)) * 4 + sy) * 1024 / app.scale as i32;
            let dx = bx - cx;
            let dy = by - cy;
            let distance = dx * dx + dy * dy;
            colors[index] = if distance <= ((radius - 2) * 4).pow(2) {
                fill
            } else if distance <= (radius * 4).pow(2) {
                0xAAAAAA
            } else {
                board_color(bx, by, multiplier)
            };
        }
        rgb565_antialiased(colors)
    })
}

fn update_scoring_area(app: &Canvas<'_, '_>, multiplier: u8) -> Result<()> {
    let cx = app.x(226);
    let cy = app.y(240);
    let radius = ((138 * app.scale + 1023) / 1024 + 2) as i32;
    // An enclosing disk leaves the static number controls and their touch targets intact.
    let bottom = cy + radius + 1;
    let mut top = cy - radius;
    while top < bottom {
        let end = (top + 8).min(bottom);
        let closest = if top <= cy && cy < end {
            0
        } else {
            (top - cy).abs().min((end - 1 - cy).abs())
        };
        let dy = (closest - 1).max(0);
        let mut low = 0;
        let mut high = radius + 1;
        while low + 1 < high {
            let mid = (low + high) / 2;
            if mid * mid + dy * dy <= radius * radius { low = mid; } else { high = mid; }
        }
        raster(app.app, cx - low - 1, top, (2 * low + 3) as u32, (end - top) as u32,
               |x, y| sample_board(app, x, y, multiplier))?;
        top = end;
    }
    Ok(())
}

fn board(app: &Canvas<'_, '_>, multiplier: u8, font: Option<&Font<'_>>, update_only: bool) -> Result<()> {
    let x = app.x(12);
    let y = app.y(26);
    let width = (app.x(440) - x) as u32;
    let height = (app.y(454) - y) as u32;
    let result = if update_only {
        update_scoring_area(app, multiplier)
    } else {
        raster(app.app, x, y, width, height, |x, y| sample_board(app, x, y, multiplier))
    };
    let smooth = match result {
        Ok(()) => true,
        Err(Error::UNSUPPORTED) => {
            app.app.log("HATi Dart: RGB565 unavailable; using basic board rendering")?;
            for y in -214..214 {
                let mut start = -214;
                let mut color = board_color(start * 4, y * 4, multiplier);
                for x in -213..=214 {
                    let next = if x == 214 { u32::MAX } else { board_color(x * 4, y * 4, multiplier) };
                    if color != next {
                        if color != BG {
                            app.rectangle(226 + start, 240 + y, (x - start) as u32, 1, color)?;
                        }
                        start = x;
                        color = next;
                    }
                }
            }
            false
        }
        Err(error) => return Err(error),
    };
    if update_only && smooth {
        let color = if multiplier == 2 { 0xC83232 } else { 0x288A55 };
        circle(app, 202, 216, 48, 22, color, multiplier)?;
        return wide_text(app, 202, 216, 48, 48,
                         if multiplier == 2 { "50" } else if multiplier == 1 { "25" } else { "--" },
                         WHITE, font);
    }
    for &(number, dx, dy) in &SEGMENTS {
        let x = 226 + dx * 192 / 1000 - 21;
        let y = 240 + dy * 192 / 1000 - 21;
        app.button(x, y, 42, 42, 100 + u32::from(number), PANEL)?;
        if smooth {
            circle(app, x, y, 42, 20, 0x181818, multiplier)?;
        } else {
            app.rectangle(x, y, 42, 42, 0x181818)?;
            for row in -20i32..20 {
                let mut half = 20;
                while half * half + row * row > 20 * 20 { half -= 1; }
                if half > 0 {
                    app.rectangle(x + 21 - half, y + 21 + row, (half * 2) as u32, 1, 0xAAAAAA)?;
                }
                let mut inner = 18;
                while inner > 0 && inner * inner + row * row > 18 * 18 { inner -= 1; }
                if inner > 0 {
                    app.rectangle(x + 21 - inner, y + 21 + row, (inner * 2) as u32, 1, 0x181818)?;
                }
            }
        }
        let mut text = Text { bytes: [0; 96], len: 0 };
        write!(&mut text, "{number}").map_err(|_| Error::INVALID)?;
        let text = core::str::from_utf8(&text.bytes[..text.len]).map_err(|_| Error::INVALID)?;
        let size = (app.x(x + 42) - app.x(x)) as u32;
        if let Some(font) = font {
            let info = font.info()?;
            let width = font.measure(text)? as i32;
            if info.height <= size && width <= size as i32 {
                let px = app.x(x) + (size as i32 - width) / 2;
                let py = app.y(y) + (size as i32 - info.height as i32) / 2;
                font.draw_clipped(px, py, WHITE, text, (app.x(x), app.y(y), size, size))?;
                continue;
            }
        }
        let offset = if number >= 10 { 8 } else { 4 };
        app.text(x + 21 - offset, y + 13, WHITE, text)?;
    }
    let color = if multiplier == 2 { 0xC83232 } else { 0x288A55 };
    app.button(202, 216, 48, 48, 125, color)?;
    if smooth { circle(app, 202, 216, 48, 22, color, multiplier)?; }
    wide_text(app, 202, 216, 48, 48,
              if multiplier == 2 { "50" } else if multiplier == 1 { "25" } else { "--" },
              WHITE, font)
}

fn wide_text(app: &Canvas<'_, '_>, x: i32, y: i32, width: u32, height: u32,
             title: &str, color: u32, font: Option<&Font<'_>>) -> Result<()> {
    if let Some(font) = font {
        let w = app.x(x + width as i32) - app.x(x);
        let h = app.y(y + height as i32) - app.y(y);
        let text_width = font.measure(title)? as i32;
        let text_height = font.info()?.height as i32;
        if text_width <= w && text_height <= h {
            font.draw_clipped(app.x(x) + (w - text_width) / 2, app.y(y) + (h - text_height) / 2,
                              color, title, (app.x(x), app.y(y), w as u32, h as u32))?;
            return Ok(());
        }
    }
    app.text(x + (width as i32 - title.len() as i32 * 8) / 2, y + (height as i32 - 16) / 2, color, title)
}

fn wide_button(app: &Canvas<'_, '_>, x: i32, y: i32, width: u32, height: u32, id: u32,
               color: u32, title: &str, font: Option<&Font<'_>>) -> Result<()> {
    app.button(x, y, width, height, id, color)?;
    wide_text(app, x, y, width, height, title, WHITE, font)
}

fn info_width(text: &str, font: Option<&Font<'_>>) -> Result<usize> {
    match font {
        Some(font) => font.measure(text),
        None => Ok(text.len() * 8),
    }
}

fn info_line(app: &App<'_>, x: i32, y: i32, width: u32, text: &str, color: u32,
             font: Option<&Font<'_>>) -> Result<()> {
    if let Some(font) = font {
        if font.measure(text)? <= width as usize {
            font.draw_clipped(x, y, color, text, (x, y, width, font.info()?.height))?;
            return Ok(());
        }
    }
    app.text(x, y, color, text)
}

fn info_paragraph(app: &App<'_>, x: i32, mut y: i32, width: u32, text: &str, color: u32,
                  font: Option<&Font<'_>>, line_height: i32) -> Result<i32> {
    let mut remaining = text;
    while !remaining.is_empty() {
        let mut end = 0;
        let mut space = 0;
        for (index, ch) in remaining.char_indices() {
            let next = index + ch.len_utf8();
            if info_width(&remaining[..next], font)? > width as usize { break; }
            end = next;
            if ch == ' ' { space = next; }
        }
        if end == 0 { return Err(Error::INVALID); }
        if end < remaining.len() && space > 0 { end = space; }
        info_line(app, x, y, width, &remaining[..end], color, font)?;
        remaining = &remaining[end..];
        y += line_height;
    }
    Ok(y)
}

fn draw_wide(app: &App<'_>, width: u32, height: u32, game: &Game, notice: &str,
             warning: Option<&str>, font: Option<&Font<'_>>, medium: Option<&Font<'_>>,
             small: Option<&Font<'_>>, paint_board: bool, update_board: bool) -> Result<()> {
    let controls_width = (width * 23 / 100).clamp(240, 320);
    let board_scale = (height * 1024 / 430).min((width - controls_width - 140) * 1024 / 430);
    let board_center_x = (width - controls_width) as i32 - (214 * board_scale / 1024) as i32 - 10;
    let board_canvas = Canvas {
        app,
        scale: board_scale,
        left: board_center_x - (226 * board_scale / 1024) as i32,
        top: height as i32 / 2 - (240 * board_scale / 1024) as i32,
    };
    if paint_board {
        board(&board_canvas, game.multiplier, font, update_board)?;
    }

    let controls_scale = ((controls_width - 16) * 1024 / 220).min(height * 1024 / 640);
    let controls = Canvas {
        app,
        scale: controls_scale,
        left: (width - controls_width + 8) as i32,
        top: ((height - 640 * controls_scale / 1024) / 2) as i32,
    };
    for multiplier in 1..=3 {
        let x = (multiplier - 1) * 75;
        let color = if game.multiplier == multiplier as u8 { BLUE } else { PANEL };
        wide_button(&controls, x, 0, 70, 70, 10 + multiplier as u32, color,
                    ["x1", "x2", "x3"][(multiplier - 1) as usize], medium)?;
    }
    wide_button(&controls, 0, 76, 220, 58, DOUBLE_OUT, if game.double_out { BLUE } else { PANEL },
                if game.double_out { "Double out: ON" } else { "Straight out" }, medium)?;
    wide_button(&controls, 0, 142, 220, 70, SUBMIT, BLUE, "Submit score", medium)?;
    wide_button(&controls, 0, 220, 220, 70, CORRECT, BLUE, "Correction", medium)?;
    wide_button(&controls, 0, 298, 220, 70, FAIL, BLUE, "Fail (0)", medium)?;
    wide_button(&controls, 0, 502, 220, 62, NEW_GAME, BLUE, "New game", medium)?;
    wide_button(&controls, 0, 570, 220, 62, CLOSE, BLUE, "Close", medium)?;

    let info_width = (board_center_x - (214 * board_scale / 1024) as i32).clamp(112, 160);
    app.rectangle(0, 0, info_width as u32, height, BG)?;
    let info = Canvas { app, scale: 1024, left: 12, top: 12 };
    let text_width = (info_width - 16) as u32;
    let line_height = match small { Some(font) => font.info()?.height as i32 + 2, None => 18 };
    let mut player = Text { bytes: [0; 96], len: 0 };
    write!(&mut player, "PLAYER {} / {}", game.current + 1, game.players).map_err(|_| Error::INVALID)?;
    info_line(app, 12, 12, text_width,
              core::str::from_utf8(&player.bytes[..player.len]).map_err(|_| Error::INVALID)?, WHITE, small)?;
    let mut score = Text { bytes: [0; 96], len: 0 };
    write!(&mut score, "{}", game.scores[game.current as usize]).map_err(|_| Error::INVALID)?;
    wide_text(&info, 0, 20, (info_width - 16) as u32, 50, core::str::from_utf8(&score.bytes[..score.len]).map_err(|_| Error::INVALID)?,
              WHITE, font)?;
    info_line(app, 12, 104, text_width, "THIS VISIT", GOLD, small)?;
    for index in 0..3 {
        if index < usize::from(game.dart_count) {
            let dart = game.darts[index];
            let mut value = Text { bytes: [0; 96], len: 0 };
            write!(&mut value, "{}{}", dart.score, if dart.double { " D" } else { "" }).map_err(|_| Error::INVALID)?;
            info_line(app, 12, 132 + index as i32 * line_height, text_width,
                      core::str::from_utf8(&value.bytes[..value.len]).map_err(|_| Error::INVALID)?, WHITE, small)?;
        }
    }
    let notice_y = 140 + 3 * line_height;
    let next_y = info_paragraph(app, 12, notice_y, text_width, notice, GOLD, small, line_height)?;
    if let Some(warning) = warning {
        info_paragraph(app, 12, next_y + 8, text_width, warning, 0xFF9A9A, small, line_height)?;
    }
    for player in 0..game.players {
        let mut text = Text { bytes: [0; 96], len: 0 };
        write!(&mut text, "P{}: {}{}", player + 1, game.scores[player as usize],
               if game.over && player == game.current { " WINNER" } else { "" }).map_err(|_| Error::INVALID)?;
        info_line(app, 12, height as i32 - 12 - i32::from(game.players - player) * line_height,
                  text_width, core::str::from_utf8(&text.bytes[..text.len]).map_err(|_| Error::INVALID)?, WHITE, small)?;
    }
    Ok(())
}

fn draw(app: &App<'_>, game: &Game, notice: &str, warning: Option<&str>, choosing: bool,
        font: Option<&Font<'_>>, medium: Option<&Font<'_>>, small: Option<&Font<'_>>,
        full: bool, board_changed: bool,
        size: &mut Option<(u32, u32)>) -> Result<()> {
    let mut paint_board = full || board_changed;
    let mut update_board = !full;
    if full {
        app.redraw(true)?;
    } else {
        match app.redraw_partial() {
            Ok(()) => {}
            Err(Error::UNSUPPORTED) => {
                app.log("HATi Dart: partial redraw unavailable; rebuilding touch targets")?;
                app.redraw(true)?;
                paint_board = true;
                update_board = false;
            }
            Err(error) => return Err(error),
        }
    }
    let (width, height) = if full {
        let dimensions = app.fullscreen("HATi Dart - 501")?;
        *size = Some(dimensions);
        dimensions
    } else {
        size.ok_or(Error::INVALID)?
    };
    if width < 690 || height < 668 {
        app.log("HATi Dart: fullscreen requires at least 690 x 668 pixels")?;
        return Err(Error::INVALID);
    }
    if full { app.rectangle(0, 0, width, height, BG)?; }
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
    } else if width >= 1000 && height >= 700 && width * 10 >= height * 14 {
        draw_wide(app.app, width, height, game, notice, warning, font, medium, small, paint_board, update_board)?;
    } else {
        if paint_board { board(app, game.multiplier, None, update_board)?; }
        app.rectangle(450, 0, 240, 466, BG)?;
        app.rectangle(0, 466, 690, 202, BG)?;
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
    let font = match app.load_font("inter-40.hbf").and_then(|font| {
        font.info()?;
        Ok(font)
    }) {
        Ok(font) => Some(font),
        Err(_) => {
            app.log("HATi Dart: inter-40 font unavailable; using built-in text")?;
            None
        }
    };
    let medium = match app.load_font("inter-28.hbf").and_then(|font| {
        font.info()?;
        Ok(font)
    }) {
        Ok(font) => Some(font),
        Err(_) => {
            app.log("HATi Dart: inter-28 font unavailable; using built-in text")?;
            None
        }
    };
    let small = match app.load_font("inter-20.hbf").and_then(|font| {
        font.info()?;
        Ok(font)
    }) {
        Ok(font) => Some(font),
        Err(_) => {
            app.log("HATi Dart: inter-20 font unavailable; using built-in text")?;
            None
        }
    };
    let (mut game, mut notice, mut can_save) = match restore(app) {
        Ok(game) => (game, "Select a multiplier, then a board number", true),
        Err(_) => {
            app.log("HATi Dart: cannot restore saved state; New game is required to replace it")?;
            (Game::default(), "Saved game could not be loaded", false)
        }
    };
    let mut warning = if can_save { None } else { Some("Save unavailable - choose New game to replace saved state") };
    let mut choosing = false;
    let mut size = None;
    draw(app, &game, notice, warning, choosing, font.as_ref(), medium.as_ref(), small.as_ref(),
         true, true, &mut size)?;
    loop {
        let event = app.event(WAIT_FOREVER)?;
        let old_multiplier = game.multiplier;
        let was_choosing = choosing;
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
            draw(app, &game, notice, warning, choosing, font.as_ref(), medium.as_ref(), small.as_ref(),
                 event.kind == EVENT_REDRAW || choosing != was_choosing,
                 old_multiplier != game.multiplier, &mut size)?;
        }
    }
}
