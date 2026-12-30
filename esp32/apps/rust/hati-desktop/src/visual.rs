use alloc::{format, string::String, vec::Vec};
use esp32os_app::{App, Error, Font, Result, WallClock};
use hati_core::{
    ha::{EntityDetail, EntityState, ForecastDay, ForecastHour},
    layout::TileRect,
    tile::*,
};
use serde_json::Value;

const ICONS: &str = include_str!("../../../../desktop/daten/hati-icons.txt");
pub(super) const BACKGROUND: u32 = 0x0A0A0A;

pub(super) trait Surface {
    fn fixed_label(&self, _: TileRect, _: &str, _: u32) -> Result<bool> { Ok(false) }
    fn value_control(&self, _: u8, _: TileRect, _: Option<f64>, _: u32, _: u32) -> Result<bool> { Ok(false) }
    fn feedback(&self, _: u8, _: TileRect) -> Result<()> { Ok(()) }
    fn rectangle(&self, x: i32, y: i32, width: u32, height: u32, color: u32) -> Result<()>;
    fn rounded(&self, rect: TileRect, color: u32, radius: i32) -> Result<()>;
    fn button(&self, x: i32, y: i32, width: u32, height: u32, id: u32, color: u32) -> Result<()>;
    fn text(&self, x: i32, y: i32, color: u32, text: &str) -> Result<()>;
    fn font_text(
        &self,
        font: &Font<'_>,
        x: i32,
        y: i32,
        color: u32,
        text: &str,
        clip: (i32, i32, u32, u32),
    ) -> Result<usize>;
    fn image(&self, rect: TileRect, slot: usize, image: &hati_core::gallery_frame::Image<&[u8]>) -> Result<()>;
    fn wall_clock(&self) -> Result<WallClock<'_>>;
    fn log(&self, text: &str) -> Result<()>;
}

impl Surface for App<'_> {
    fn rectangle(&self, x: i32, y: i32, width: u32, height: u32, color: u32) -> Result<()> {
        App::rectangle(self, x, y, width, height, color)
    }

    fn rounded(&self, rect: TileRect, color: u32, radius: i32) -> Result<()> {
        native_rounded_rect(self, rect, color, radius)
    }

    fn button(&self, x: i32, y: i32, width: u32, height: u32, id: u32, color: u32) -> Result<()> {
        App::button(self, x, y, width, height, id, color)
    }

    fn text(&self, x: i32, y: i32, color: u32, text: &str) -> Result<()> {
        App::text(self, x, y, color, text)
    }

    fn font_text(
        &self,
        font: &Font<'_>,
        x: i32,
        y: i32,
        color: u32,
        text: &str,
        clip: (i32, i32, u32, u32),
    ) -> Result<usize> {
        font.draw_clipped(x, y, color, text, clip)
    }

    fn image(&self, rect: TileRect, _: usize, image: &hati_core::gallery_frame::Image<&[u8]>) -> Result<()> {
        super::draw_preview(self, rect, image)
    }

    fn wall_clock(&self) -> Result<WallClock<'_>> {
        App::wall_clock(self)
    }
    fn log(&self, text: &str) -> Result<()> {
        App::log(self, text)
    }
}

pub(super) struct LvglSurface<'a, 'app, 'ipc, E> {
    app: &'a App<'app>,
    scene: &'a hati_ipc::LvglScene,
    transport: core::cell::RefCell<&'a mut hati_ipc::DocumentTransport<'ipc, E>>,
    rectangles: core::cell::RefCell<Vec<hati_ipc::LvglRect>>,
    origin: (i32, i32),
}

impl<'a, 'app, 'ipc, E: hati_ipc::Events> LvglSurface<'a, 'app, 'ipc, E> {
    #[cfg(test)]
    pub fn new(
        app: &'a App<'app>,
        scene: &'a hati_ipc::LvglScene,
        transport: &'a mut hati_ipc::DocumentTransport<'ipc, E>,
    ) -> Self {
        Self::at(app, scene, transport, 0, 0)
    }

    pub fn at(
        app: &'a App<'app>,
        scene: &'a hati_ipc::LvglScene,
        transport: &'a mut hati_ipc::DocumentTransport<'ipc, E>,
        x: i32,
        y: i32,
    ) -> Self {
        Self {
            app,
            scene,
            transport: core::cell::RefCell::new(transport),
            rectangles: core::cell::RefCell::new(Vec::new()),
            origin: (x, y),
        }
    }

    fn position(&self, x: i32, y: i32) -> Result<(i16, i16)> {
        Ok((
            i16::try_from(x.checked_sub(self.origin.0).ok_or(Error::INVALID)?).map_err(|_| Error::INVALID)?,
            i16::try_from(y.checked_sub(self.origin.1).ok_or(Error::INVALID)?).map_err(|_| Error::INVALID)?,
        ))
    }

    pub fn finish(&self) -> Result<()> {
        let mut rectangles = self.rectangles.borrow_mut();
        if !rectangles.is_empty() {
            self.scene.rect_batch(&mut self.transport.borrow_mut(), &rectangles).map_err(|error| error.cause)?;
            rectangles.clear();
        }
        Ok(())
    }

    fn rect(&self, rect: TileRect, color: u32, radius: i32) -> Result<()> {
        if rect.width <= 0 || rect.height <= 0 {
            return Ok(());
        }
        let width = u16::try_from(rect.width).map_err(|_| Error::INVALID)?;
        let height = u16::try_from(rect.height).map_err(|_| Error::INVALID)?;
        let radius = u16::try_from(radius.max(0)).map_err(|_| Error::INVALID)?.min(width.min(height) / 2);
        let (x, y) = self.position(rect.x, rect.y)?;
        self.scene
            .rect(&mut self.transport.borrow_mut(), x, y, width, height, radius, color)
            .map_err(|error| error.cause)
    }
}

impl<E: hati_ipc::Events> Surface for LvglSurface<'_, '_, '_, E> {
    fn feedback(&self, kind: u8, rect: TileRect) -> Result<()> {
        self.finish()?;
        let (x, y) = self.position(rect.x, rect.y)?;
        self.scene.feedback(&mut self.transport.borrow_mut(), kind, x, y,
            u16::try_from(rect.width).map_err(|_| Error::INVALID)?,
            u16::try_from(rect.height).map_err(|_| Error::INVALID)?).map_err(|error| error.cause)
    }

    fn value_control(&self, kind: u8, rect: TileRect, ratio: Option<f64>, track: u32, color: u32) -> Result<bool> {
        self.finish()?;
        let (x, y) = self.position(rect.x, rect.y)?;
        self.scene.value_control(&mut self.transport.borrow_mut(), hati_ipc::ValueControl {
            x, y, width: u16::try_from(rect.width).map_err(|_| Error::INVALID)?,
            height: u16::try_from(rect.height).map_err(|_| Error::INVALID)?,
            kind, color, track, value: ratio.map_or(-1, |value| (value.clamp(0.0, 1.0) * 1000.0 + 0.5) as i16),
        }).map_err(|error| error.cause)?;
        Ok(true)
    }

    fn fixed_label(&self, rect: TileRect, text: &str, color: u32) -> Result<bool> {
        self.finish()?;
        let (x, y) = self.position(rect.x, rect.y)?;
        self.scene.label_box(&mut self.transport.borrow_mut(), hati_ipc::LvglLabelBox {
            x, y, width: u16::try_from(rect.width).map_err(|_| Error::INVALID)?,
            height: u16::try_from(rect.height).map_err(|_| Error::INVALID)?,
            color, font_size: 14, alignment: 1, center_y: true,
        }, text).map_err(|error| error.cause)?;
        Ok(true)
    }

    fn rectangle(&self, x: i32, y: i32, width: u32, height: u32, color: u32) -> Result<()> {
        if width == 0 || height == 0 {
            return Ok(());
        }
        let (x, y) = self.position(x, y)?;
        let rect = hati_ipc::LvglRect {
            x,
            y,
            width: u16::try_from(width).map_err(|_| Error::INVALID)?,
            height: u16::try_from(height).map_err(|_| Error::INVALID)?,
            color,
        };
        if rect.width > 32767 || rect.height > 32767 {
            return Err(Error::INVALID);
        }
        {
            let mut rectangles = self.rectangles.borrow_mut();
            if let Some(last) = rectangles.last_mut()
                && last.x == rect.x
                && last.width == rect.width
                && last.color == rect.color
                && i32::from(last.y) + i32::from(last.height) == i32::from(rect.y)
                && u32::from(last.height) + u32::from(rect.height) <= 32767
            {
                last.height += rect.height;
                return Ok(());
            }
        }
        if self.rectangles.borrow().len() == hati_ipc::LVGL_MAX_RECT_BATCH {
            self.finish()?;
        }
        let mut rectangles = self.rectangles.borrow_mut();
        rectangles.try_reserve(1).map_err(|_| Error(-30))?;
        rectangles.push(rect);
        Ok(())
    }

    fn rounded(&self, rect: TileRect, color: u32, radius: i32) -> Result<()> {
        self.finish()?;
        self.rect(rect, color, radius)
    }

    fn button(&self, x: i32, y: i32, width: u32, height: u32, id: u32, color: u32) -> Result<()> {
        self.finish()?;
        let (x, y) = self.position(x, y)?;
        self.scene
            .button(
                &mut self.transport.borrow_mut(),
                x,
                y,
                u16::try_from(width).map_err(|_| Error::INVALID)?,
                u16::try_from(height).map_err(|_| Error::INVALID)?,
                id,
                color,
                "",
            )
            .map_err(|error| error.cause)
    }

    fn text(&self, x: i32, y: i32, color: u32, text: &str) -> Result<()> {
        self.finish()?;
        let (x, y) = self.position(x, y)?;
        self.scene.label(&mut self.transport.borrow_mut(), x, y, color, text).map_err(|error| error.cause)
    }

    fn font_text(
        &self,
        font: &Font<'_>,
        x: i32,
        y: i32,
        color: u32,
        text: &str,
        clip: (i32, i32, u32, u32),
    ) -> Result<usize> {
        self.finish()?;
        let info = font.info()?;
        let size = u8::try_from(info.size).map_err(|_| Error::INVALID)?;
        let mut x = x;
        let end_x = i64::from(clip.0) + i64::from(clip.2);
        let end_y = i64::from(clip.1) + i64::from(clip.3);
        let measured = font.measure(text)?;
        let mut remaining = text;
        while !remaining.is_empty() && i64::from(x) < end_x {
            let mut end = remaining.len().min(255);
            while !remaining.is_char_boundary(end) {
                end -= 1;
            }
            let chunk = &remaining[..end];
            let width = u16::try_from(end_x - i64::from(x)).map_err(|_| Error::INVALID)?;
            let height = u16::try_from(end_y - i64::from(y)).map_err(|_| Error::INVALID)?;
            let (relative_x, relative_y) = self.position(x, y)?;
            let bounds = hati_ipc::LvglLabelBox {
                x: relative_x,
                y: relative_y,
                width,
                height,
                color,
                font_size: 0x80 | size,
                alignment: 0,
                center_y: false,
            };
            self.scene.label_box(&mut self.transport.borrow_mut(), bounds, chunk).map_err(|error| error.cause)?;
            x = x
                .checked_add(i32::try_from(font.measure(chunk)?).map_err(|_| Error::INVALID)?)
                .ok_or(Error::INVALID)?;
            remaining = &remaining[end..];
        }
        Ok(measured)
    }

    fn image(&self, rect: TileRect, slot: usize, image: &hati_core::gallery_frame::Image<&[u8]>) -> Result<()> {
        self.finish()?;
        let target = super::preview_bounds(rect, image.frame)?;
        let source_width = usize::from(image.frame.width);
        let source_height = usize::from(image.frame.height);
        if source_width.checked_mul(source_height).and_then(|pixels| pixels.checked_mul(2)) != Some(image.pixels.len())
        {
            return Err(Error::INVALID);
        }
        let (x, y) = self.position(target.x, target.y)?;
        let width = u16::try_from(target.width).map_err(|_| Error::INVALID)?;
        let height = u16::try_from(target.height).map_err(|_| Error::INVALID)?;
        self.scene
            .image_begin_slot(
                &mut self.transport.borrow_mut(),
                u8::try_from(slot).map_err(|_| Error::INVALID)?,
                x,
                y,
                width,
                height,
            )
            .map_err(|error| error.cause)?;
        let mut bytes = [0; esp32os_app::IPC_MAX_PAYLOAD - 6];
        let mut length = 0usize;
        let mut offset = 0u32;
        for output_y in 0..usize::from(height) {
            let source_y = output_y * source_height / usize::from(height);
            for output_x in 0..usize::from(width) {
                let source_x = output_x * source_width / usize::from(width);
                let index = (source_y * source_width + source_x) * 2;
                bytes[length..length + 2].copy_from_slice(&image.pixels[index..index + 2]);
                length += 2;
                if length == bytes.len() {
                    self.scene
                        .image_write(&mut self.transport.borrow_mut(), offset, &bytes)
                        .map_err(|error| error.cause)?;
                    offset = offset.checked_add(length as u32).ok_or(Error::INVALID)?;
                    length = 0;
                }
            }
        }
        if length != 0 {
            self.scene
                .image_write(&mut self.transport.borrow_mut(), offset, &bytes[..length])
                .map_err(|error| error.cause)?;
        }
        self.scene.image_commit(&mut self.transport.borrow_mut()).map_err(|error| error.cause)
    }

    fn wall_clock(&self) -> Result<WallClock<'_>> {
        self.app.wall_clock()
    }
    fn log(&self, text: &str) -> Result<()> {
        self.app.log(text)
    }
}

pub struct Fonts<'a> {
    small: Option<Font<'a>>,
    medium: Option<Font<'a>>,
    large: Option<Font<'a>>,
    icons: Option<Font<'a>>,
}

impl<'a> Fonts<'a> {
    pub fn load(app: &'a App<'_>) -> Result<Self> {
        fn load<'a>(app: &'a App<'_>, name: &str, icon: bool) -> Result<Option<Font<'a>>> {
            let result = app.load_font(name).and_then(|font| {
                let info = font.info()?;
                if icon && (info.size != 32 || info.height != 32) {
                    return Err(Error::INVALID);
                }
                Ok(font)
            });
            match result {
                Ok(font) => Ok(Some(font)),
                Err(error) => {
                    app.log(&format!("HATi Panel preview: font {name} unavailable ({}); using fallback", error.0))?;
                    Ok(None)
                }
            }
        }
        Ok(Self {
            small: load(app, "inter-14.hbf", false)?,
            medium: load(app, "inter-20.hbf", false)?,
            large: load(app, "inter-28.hbf", false)?,
            icons: load(app, "material-symbols-32.hbf", true)?,
        })
    }

    pub(super) fn text(
        &self,
        app: &dyn Surface,
        rect: TileRect,
        text: &str,
        color: u32,
        large: bool,
        centered: bool,
    ) -> Result<()> {
        self.text_aligned(app, rect, text, color, large, centered, false)
    }

    fn text_aligned(
        &self,
        app: &dyn Surface,
        rect: TileRect,
        text: &str,
        color: u32,
        large: bool,
        centered: bool,
        right: bool,
    ) -> Result<()> {
        if rect.width <= 0 || rect.height <= 0 {
            return Ok(());
        }
        let font = if large
            && self
                .large
                .as_ref()
                .map(|font| font.info().map(|info| info.height as i32 <= rect.height))
                .transpose()?
                .unwrap_or(false)
        {
            self.large.as_ref()
        } else {
            self.small.as_ref()
        };
        self.draw_text(app, rect, text, color, font, centered, right)
    }

    pub(super) fn medium_text(
        &self,
        app: &dyn Surface,
        rect: TileRect,
        text: &str,
        color: u32,
        centered: bool,
    ) -> Result<()> {
        let font = match self.medium.as_ref() {
            Some(font) if font.info()?.height as i32 <= rect.height => Some(font),
            _ => self.small.as_ref(),
        };
        self.draw_text(app, rect, text, color, font, centered, false)
    }

    fn draw_text(
        &self,
        app: &dyn Surface,
        rect: TileRect,
        text: &str,
        color: u32,
        font: Option<&Font<'_>>,
        centered: bool,
        right: bool,
    ) -> Result<()> {
        if rect.width <= 0 || rect.height <= 0 {
            return Ok(());
        }
        let mut fitted = String::new();
        if let Some(font) = font {
            let height = font.info()?.height as i32;
            if height > rect.height {
                return Ok(());
            }
            for ch in text.chars().take_while(|ch| !matches!(ch, '\n' | '\r')).take(256) {
                fitted.push(ch);
                if font.measure(&fitted)? > rect.width as usize {
                    fitted.pop();
                    break;
                }
            }
            if !fitted.is_empty() {
                let width = font.measure(&fitted)? as i32;
                let x = rect.x
                    + if right {
                        rect.width - width
                    } else if centered {
                        (rect.width - width) / 2
                    } else {
                        0
                    };
                let y = rect.y + if centered { (rect.height - height) / 2 } else { 0 };
                app.font_text(font, x, y, color, &fitted, (rect.x, rect.y, rect.width as u32, rect.height as u32))?;
            }
        } else {
            if rect.height < 16 {
                return Ok(());
            }
            for ch in text.chars().take_while(|ch| !matches!(ch, '\n' | '\r')).take((rect.width / 8) as usize).take(256)
            {
                fitted.push(ch);
            }
            if !fitted.is_empty() {
                let width = fitted.chars().count() as i32 * 8;
                let x = rect.x
                    + if right {
                        rect.width - width
                    } else if centered {
                        (rect.width - width) / 2
                    } else {
                        0
                    };
                let y = rect.y + if centered { (rect.height - 16) / 2 } else { 0 };
                app.text(x, y, color, &fitted)?;
            }
        }
        Ok(())
    }

    fn icon(&self, app: &dyn Surface, rect: TileRect, tile: &Value, kind: i64) -> Result<bool> {
        if rect.width < 64 || rect.height < 48 {
            return Ok(false);
        }
        let Some(code) = icon_code(tile, kind) else {
            return Ok(false);
        };
        if matches!(code, '\u{f1d4}' | '\u{e28b}') && rect.width >= 80 && rect.height >= 80 {
            let (x, y) = (rect.x + rect.width - 52, rect.y + 14);
            if code == '\u{f1d4}' {
                rounded_rect(app, TileRect { x, y, width: 40, height: 40 }, 0xFFFFFF, 6)?;
                circle(app, x + 5, y + 5, 30, background(tile, kind))?;
                for dx in [10, 25] {
                    circle(app, x + dx, y + 18, 5, 0xFFFFFF)?;
                }
            } else {
                for column in 0i32..40 {
                    let sag = (column * (39 - column)) / 130;
                    app.rectangle(x + column, y + sag, 2, 3, 0xFFFFFF)?;
                }
                for dx in [4, 17, 30] {
                    app.rectangle(x + dx + 3, y + 4, 3, 14, 0xFFFFFF)?;
                    rounded_rect(app, TileRect { x: x + dx, y: y + 14, width: 10, height: 15 }, 0xFFFFFF, 5)?;
                    rounded_rect(
                        app,
                        TileRect { x: x + dx + 3, y: y + 17, width: 4, height: 8 },
                        background(tile, kind),
                        2,
                    )?;
                }
            }
            return Ok(true);
        }
        self.icon_at(app, rect, rect.x + rect.width - 40, rect.y + 8, code, 0xFFFFFF)
    }

    fn icon_at(&self, app: &dyn Surface, rect: TileRect, x: i32, y: i32, code: char, color: u32) -> Result<bool> {
        let Some(font) = self.icons.as_ref() else {
            return Ok(false);
        };
        if x < rect.x || y < rect.y || x + 32 > rect.x + rect.width || y + 32 > rect.y + rect.height {
            return Ok(false);
        }
        let mut buf = [0; 4];
        let glyph = code.encode_utf8(&mut buf);
        let result = app.font_text(font, x, y, color, glyph, (rect.x, rect.y, rect.width as u32, rect.height as u32));
        match result {
            Ok(_) => Ok(true),
            Err(error) if error == Error::NOT_FOUND => {
                app.log(&format!("HATi Panel preview: icon glyph unavailable ({})", code as u32))?;
                Ok(false)
            }
            Err(error) => Err(error),
        }
    }

    fn multiline(
        &self,
        app: &dyn Surface,
        rect: TileRect,
        text: &str,
        large: bool,
        centered: bool,
        color: u32,
    ) -> Result<()> {
        if rect.width <= 0 || rect.height <= 0 {
            return Ok(());
        }
        let font =
            if large && rect.height >= 28 { self.large.as_ref().or(self.small.as_ref()) } else { self.small.as_ref() };
        let height = match font {
            Some(font) => font.info()?.height as i32,
            None => 16,
        };
        let line_height = height + 2;
        let max_lines = (rect.height / line_height).min(64) as usize;
        if max_lines == 0 {
            return Ok(());
        }
        let end = text.char_indices().nth(256).map_or(text.len(), |(offset, _)| offset);
        let mut lines = Vec::new();
        lines.try_reserve(max_lines).map_err(|_| Error(-30))?;
        for paragraph in text[..end].split('\n') {
            let mut remaining = paragraph.trim_end_matches('\r');
            if remaining.is_empty() && lines.len() < max_lines {
                lines.push("");
            }
            while !remaining.is_empty() && lines.len() < max_lines {
                let mut end = 0;
                let mut space = None;
                for (offset, ch) in remaining.char_indices() {
                    let next = offset + ch.len_utf8();
                    let width = match font {
                        Some(font) => font.measure(&remaining[..next])? as i32,
                        None => remaining[..next].chars().count() as i32 * 8,
                    };
                    if width > rect.width {
                        break;
                    }
                    end = next;
                    if ch.is_whitespace() {
                        space = Some(offset);
                    }
                }
                if end == 0 {
                    break;
                }
                if end < remaining.len() {
                    if let Some(offset) = space.filter(|offset| *offset > 0) {
                        end = offset;
                    }
                }
                lines.push(remaining[..end].trim_end());
                remaining = remaining[end..].trim_start();
            }
            if lines.len() == max_lines {
                break;
            }
        }
        let start = rect.y + if centered { (rect.height - lines.len() as i32 * line_height) / 2 } else { 0 };
        for (index, line) in lines.iter().enumerate() {
            self.text(
                app,
                TileRect { x: rect.x, y: start + index as i32 * line_height, width: rect.width, height },
                line,
                color,
                large,
                centered,
            )?;
        }
        Ok(())
    }
}

pub fn fallback() -> Fonts<'static> {
    Fonts { small: None, medium: None, large: None, icons: None }
}

fn icon_code(tile: &Value, kind: i64) -> Option<char> {
    let default = match kind {
        TILE_SENSOR => "thermometer",
        TILE_SCENE => "play-circle",
        TILE_NAVIGATE => "folder",
        TILE_SWITCH => "lightbulb",
        TILE_SETTINGS => "cog",
        TILE_BACK => "arrow-left",
        TILE_CLOCK => "clock-outline",
        TILE_WEATHER => "weather-partly-cloudy",
        TILE_ENERGY => "flash",
        TILE_MEDIA => "television",
        TILE_ANIMATE => "animation-outline",
        TILE_CLIMATE => "thermostat",
        TILE_CAMERA => "video",
        TILE_COVER => "window-shutter",
        TILE_WLED => "lightbulb",
        _ => "",
    };
    let configured = tile.get("icon_name").and_then(Value::as_str).unwrap_or("").trim();
    let name = if configured.is_empty() { default } else { configured };
    let name = name.to_ascii_lowercase();
    let name = name.strip_prefix("mdi:").or_else(|| name.strip_prefix("mdi-")).unwrap_or(&name).trim();
    if matches!(name, "" | "-" | "none" | "null" | "no" | "off") {
        return None;
    }
    let code = ICONS
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            Some((fields.next()?, fields.next()?))
        })
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .and_then(|(_, code)| u32::from_str_radix(code, 16).ok())
        .unwrap_or(0xe8fd);
    char::from_u32(code)
}

fn background(tile: &Value, kind: i64) -> u32 {
    tile.get("bg_color").and_then(Value::as_u64).filter(|value| *value != 0 && *value <= 0xFF_FFFF).map_or_else(
        || match kind {
            TILE_NAVIGATE => 0x1A2A3A,
            TILE_SENSOR => 0x1E3A5F,
            TILE_SWITCH => 0x2E4A1E,
            TILE_SCENE => 0x3A2E1E,
            TILE_CLOCK => 0x1A1A2E,
            TILE_WEATHER => 0x1A3A4A,
            TILE_ENERGY => 0x3A2A0A,
            TILE_MEDIA => 0x2A1A3A,
            TILE_CLIMATE => 0x2A1A1A,
            TILE_DART => 0x3A1E24,
            TILE_WLED => 0x202E3A,
            _ => 0x353535,
        },
        |value| value as u32,
    )
}

fn rounded_tile(app: &dyn Surface, rect: TileRect, color: u32) -> Result<()> {
    app.rectangle(rect.x, rect.y, rect.width as u32, rect.height as u32, BACKGROUND)?;
    rounded_rect(app, rect, color, 12)
}

pub(super) fn restore_preview_area(app: &dyn Surface, tile: TileRect, area: TileRect, data: &Value) -> Result<()> {
    if area.width <= 0 || area.height <= 0 {
        return Ok(());
    }
    let kind = data.get("type").and_then(Value::as_i64).unwrap_or(TILE_EMPTY);
    let color = background(data, kind);
    let radius = 12.min(tile.width / 2).min(tile.height / 2).max(0);
    app.rectangle(area.x, area.y, area.width as u32, area.height as u32, BACKGROUND)?;
    let center_start = area.y.max(tile.y + radius);
    let center_end = (area.y + area.height).min(tile.y + tile.height - radius);
    if center_end > center_start {
        app.rectangle(area.x, center_start, area.width as u32, (center_end - center_start) as u32, color)?;
    }
    for y in area.y..area.y + area.height {
        if y >= center_start && y < center_end {
            continue;
        }
        let row = if y < tile.y + radius { y - tile.y } else { tile.y + tile.height - y - 1 };
        let dy = 2 * (radius - row) - 1;
        let mut inset = 0;
        while (2 * (radius - inset) - 1).pow(2) + dy * dy > 4 * radius * radius {
            inset += 1;
        }
        let left = area.x.max(tile.x + inset);
        let right = (area.x + area.width).min(tile.x + tile.width - inset);
        if right > left {
            app.rectangle(left, y, (right - left) as u32, 1, color)?;
        }
    }
    Ok(())
}

pub(super) fn rounded_rect(app: &dyn Surface, rect: TileRect, color: u32, radius: i32) -> Result<()> {
    app.rounded(rect, color, radius)
}

fn native_rounded_rect(app: &App<'_>, rect: TileRect, color: u32, radius: i32) -> Result<()> {
    let radius = radius.min(rect.width / 2).min(rect.height / 2).max(0);
    for row in 0..radius {
        let dy = 2 * (radius - row) - 1;
        let mut inset = 0;
        while (2 * (radius - inset) - 1).pow(2) + dy * dy > 4 * radius * radius {
            inset += 1;
        }
        let width = (rect.width - inset * 2) as u32;
        if width != 0 {
            app.rectangle(rect.x + inset, rect.y + row, width, 1, color)?;
            app.rectangle(rect.x + inset, rect.y + rect.height - row - 1, width, 1, color)?;
        }
    }
    if rect.height > radius * 2 {
        app.rectangle(rect.x, rect.y + radius, rect.width as u32, (rect.height - radius * 2) as u32, color)?;
    }
    Ok(())
}

fn sensor_arc(app: &dyn Surface, x: i32, y: i32, size: i32, ratio: Option<f64>) -> Result<()> {
    gauge_arc(app, x, y, size, ratio, 0x333333, 0x26A69A)
}

pub(super) fn arc_angle(dx: i32, dy: i32) -> Option<i32> {
    if dx < 0 && dy >= 0 && -dx >= dy {
        Some(1024 * (-dx - dy) / -dx)
    } else if dx < 0 && dy < 0 && -dx >= -dy {
        Some(1024 + 1024 * -dy / -dx)
    } else if dx < 0 && dy < 0 {
        Some(2048 + 1024 * (-dy + dx) / -dy)
    } else if dx >= 0 && dy < 0 && -dy >= dx {
        Some(3072 + 1024 * dx / -dy)
    } else if dx >= 0 && dy < 0 {
        Some(4096 + 1024 * (dx + dy) / dx)
    } else if dx > 0 && dy >= 0 && dx >= dy {
        Some(5120 + 1024 * dy / dx)
    } else { None }
}

fn gauge_arc(app: &dyn Surface, x: i32, y: i32, size: i32, ratio: Option<f64>, track: u32, fill: u32) -> Result<()> {
    let thickness = (size / 10).max(2);
    let inner = size - 2 * thickness;
    let limit = ratio.map(|value| if value >= 1.0 { 6145 } else { (value * 6144.0) as i32 }).unwrap_or(0);
    for row in 0..size {
        let dy = 2 * row + 1 - size;
        let mut start = 0;
        let mut previous = None;
        for col in 0..=size {
            let dx = 2 * col + 1 - size;
            let distance = dx * dx + dy * dy;
            let angle = if col == size || distance > size * size || distance <= inner * inner {
                None
            } else {
                arc_angle(dx, dy)
            };
            let color = angle.map(|angle| if angle < limit { fill } else { track });
            if color != previous {
                if let Some(color) = previous {
                    app.rectangle(x + start, y + row, (col - start) as u32, 1, color)?;
                }
                previous = color;
                start = col;
            }
        }
    }
    Ok(())
}

fn number(tile: &Value, name: &str, fallback: f64) -> f64 {
    tile.get(name)
        .and_then(|value| value.as_f64().or_else(|| value.as_str().and_then(|text| text.parse().ok())))
        .filter(|value: &f64| value.is_finite())
        .unwrap_or(fallback)
}

pub(super) fn integer(tile: &Value, name: &str, fallback: i64) -> i64 {
    tile.get(name)
        .and_then(|value| value.as_i64().or_else(|| value.as_str().and_then(|text| text.parse().ok())))
        .unwrap_or(fallback)
}

fn boolean(tile: &Value, name: &str, fallback: bool) -> bool {
    tile.get(name)
        .and_then(|value| {
            value
                .as_bool()
                .or_else(|| {
                    value.as_i64().and_then(|value| match value {
                        0 => Some(false),
                        1 => Some(true),
                        _ => None,
                    })
                })
                .or_else(|| {
                    value.as_str().and_then(|value| match value {
                        "0" | "false" | "off" => Some(false),
                        "1" | "true" | "on" => Some(true),
                        _ => None,
                    })
                })
        })
        .unwrap_or(fallback)
}

pub(super) fn clock_values(tile: &Value, local: i64) -> Result<(Option<String>, Option<String>)> {
    let days = local.div_euclid(86_400);
    let seconds = local.rem_euclid(86_400);
    let (year, month, day) = crate::datetime::date(days).ok_or(Error::INVALID)?;
    let flags = integer(tile, "clock_flags", integer(tile, "sensor_decimals", 1));
    let show_time = boolean(tile, "clock_show_time", flags & 1 != 0);
    let show_date = boolean(tile, "clock_show_date", flags & 2 != 0);
    let hour = seconds / 3600;
    let minute = seconds / 60 % 60;
    let time = (show_time || !show_date).then(|| {
        if integer(tile, "clock_time_format", integer(tile, "sensor_gauge_min", 0)) == 2 {
            let hour12 = if hour % 12 == 0 { 12 } else { hour % 12 };
            format!("{hour12}:{minute:02} {}", if hour < 12 { "AM" } else { "PM" })
        } else {
            format!("{hour:02}:{minute:02}")
        }
    });
    let date = show_date.then(|| {
        let date = match integer(tile, "clock_date_format", integer(tile, "sensor_gauge_max", 0)) {
            2 => format!("{month:02}/{day:02}/{year:04}"),
            3 => format!("{year:04}/{month:02}/{day:02}"),
            _ => format!("{day:02}.{month:02}.{year:04}"),
        };
        if boolean(tile, "clock_show_weekday", false) {
            let weekday = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"]
                [(days + 4).rem_euclid(7) as usize];
            format!("{weekday}, {date}")
        } else {
            date
        }
    });
    Ok((time, date))
}

pub fn clock(app: &dyn Surface, fonts: &Fonts<'_>, rect: TileRect, tile: &Value, battery: Option<i32>) -> Result<()> {
    let values = app
        .wall_clock()
        .and_then(|clock| clock.local_seconds(clock.unix_seconds()))
        .and_then(|local| clock_values(tile, local));
    let available_clock = values.is_ok();
    let (time, date) = match values {
        Ok(values) => values,
        Err(_) => (Some(String::from("Time unavailable")), None),
    };
    let top = if tile.get("title").and_then(Value::as_str).is_some_and(|s| !s.is_empty()) { 28 } else { 8 };
    let show_battery = boolean(tile, "clock_show_battery", false);
    let bottom = if show_battery { 28 } else { 8 };
    let available = (rect.height - top - bottom).max(0);
    let together = time.is_some() && date.is_some() && available >= 76;
    let section = if together {
        44
    } else if time.is_some() && date.is_some() {
        available / 2
    } else {
        available
    };
    let top = if together { top + (available - 76) / 2 } else { top };
    let width = (rect.width - 16).max(0);
    if let Some(time) = time.as_deref() {
        fonts.text(
            app,
            TileRect { x: rect.x + 8, y: rect.y + top, width, height: section },
            time,
            0xFFFFFF,
            available_clock,
            true,
        )?;
    }
    if let Some(date) = date.as_deref() {
        fonts.medium_text(
            app,
            TileRect {
                x: rect.x + 8,
                y: rect.y + top + if time.is_some() { section } else { 0 },
                width,
                height: if together { 32 } else { section },
            },
            date,
            0xCCCCCC,
            true,
        )?;
    }
    if show_battery {
        let value = battery
            .filter(|value| (0..=100).contains(value))
            .map_or_else(|| String::from("--%"), |value| format!("{value}%"));
        fonts.text(
            app,
            TileRect { x: rect.x + 8, y: rect.y + rect.height - 24, width, height: 16 },
            &value,
            0xCCCCCC,
            false,
            true,
        )?;
    }
    Ok(())
}

pub fn tile(
    app: &dyn Surface,
    fonts: &Fonts<'_>,
    rect: TileRect,
    data: &Value,
    button: Option<u32>,
    state: Option<(&str, Option<&str>)>,
) -> Result<()> {
    let kind = data.get("type").and_then(Value::as_i64).unwrap_or(TILE_EMPTY);
    let color = background(data, kind);
    let inline_weather = kind == TILE_WEATHER && (weather_card(rect) || rect.width >= 800 && rect.height >= 480);
    let custom_header = inline_weather
        || matches!(kind, TILE_SETTINGS | TILE_CLIMATE | TILE_MEDIA | TILE_DART | TILE_CLOCK | TILE_ENERGY);
    if let Some(id) = button {
        app.button(rect.x, rect.y, rect.width as u32, rect.height as u32, id, color)?;
    }
    rounded_tile(app, rect, color)?;
    let icon = !custom_header && fonts.icon(app, rect, data, kind)?;
    if kind == TILE_NAVIGATE && rect.width >= 64 && rect.height >= 64 {
        navigation_arrow(app, rect.x + rect.width - 42, rect.y + 16)?;
    }
    let title = data
        .get("title")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .or_else(|| tile_entity(data).filter(|text| !text.is_empty()))
        .unwrap_or(match kind {
            TILE_NAVIGATE => "Folder",
            TILE_BACK => "Back",
            TILE_SETTINGS => "Settings",
            _ => "",
        });
    let inset = 8.min(rect.width / 4).min(rect.height / 4);
    let content_width = (rect.width - 2 * inset).max(0);
    let title_width = if icon { (rect.width - inset - 40).max(0) } else { content_width };
    if inline_weather || matches!(kind, TILE_CLIMATE | TILE_MEDIA) && rect.width >= 220 && rect.height >= 180 {
        fonts.text_aligned(
            app,
            TileRect { x: rect.x + rect.width / 2, y: rect.y + inset, width: rect.width / 2 - inset, height: 20 },
            title,
            if kind == TILE_MEDIA { 0xA7B2BD } else { 0xFFFFFF },
            false,
            false,
            true,
        )?;
    } else if kind == TILE_ENERGY && rect.height >= 100 {
        fonts.multiline(
            app,
            TileRect { x: rect.x + inset, y: rect.y + inset, width: content_width, height: 40 },
            title,
            false,
            false,
            0xA7B2BD,
        )?;
    } else if kind != TILE_DART && rect.height >= 32 {
        let navigate = matches!(kind, TILE_NAVIGATE | TILE_SETTINGS) && rect.height >= 64;
        let title_rect = if navigate {
            TileRect {
                x: rect.x + inset,
                y: rect.y + rect.height / 2 + if kind == TILE_SETTINGS { 8 } else { -10 },
                width: if icon && rect.height < 96 { title_width } else { content_width },
                height: 20,
            }
        } else {
            TileRect {
                x: rect.x + inset,
                y: rect.y + inset,
                width: title_width,
                height: (rect.height - 2 * inset).min(20),
            }
        };
        let title_color = if navigate || kind == TILE_SWITCH { 0xFFFFFF } else { 0xA7B2BD };
        fonts.text(app, title_rect, title, title_color, false, kind == TILE_SETTINGS)?;
    }
    if kind == TILE_DART {
        let size = 86.min(rect.width - 16).min(rect.height - 44).max(0);
        for (diameter, color) in
            [(86, 0x161616), (72, 0xE8D086), (56, 0xC83232), (42, 0x161616), (28, 0x288A55), (12, 0xC83232)]
        {
            let diameter = size * diameter / 86;
            rounded_rect(
                app,
                TileRect {
                    x: rect.x + (rect.width - diameter) / 2,
                    y: rect.y + (rect.height - diameter) / 2,
                    width: diameter,
                    height: diameter,
                },
                color,
                diameter / 2,
            )?;
        }
        return tile_line(
            app,
            fonts,
            rect,
            8,
            rect.height - 30,
            rect.width - 16,
            22,
            if title.is_empty() { "Darts" } else { title },
            0xFFFFFF,
            false,
        );
    }
    if kind == TILE_TEXT {
        let value = data.get("text_value").and_then(Value::as_str).filter(|text| !text.is_empty()).unwrap_or("--");
        let top = if title.is_empty() { inset } else { inset + 22 };
        return fonts.multiline(
            app,
            TileRect {
                x: rect.x + inset,
                y: rect.y + top,
                width: content_width,
                height: (rect.height - top - inset).max(0),
            },
            value,
            matches!(integer(data, "text_value_font", 0), 1 | 2),
            true,
            0xFFFFFF,
        );
    }
    let value = state.map(|(value, _)| value);
    if let Some(value) = value {
        if kind == TILE_SWITCH && rect.width >= 64 && rect.height >= 64 {
            let track = TileRect {
                x: rect.x + rect.width * 14 / 100,
                y: rect.y + rect.height / 2,
                width: rect.width * 72 / 100,
                height: rect.height * 44 / 100,
            };
            rounded_rect(app, track, if value == "on" { 0x3B82F6 } else { 0x2A2A2A }, track.height / 2)?;
            let caption = match value {
                "on" => "ON",
                "off" => "OFF",
                _ => value,
            };
            fonts.text(app, track, caption, 0xFFFFFF, false, true)?;
            return Ok(());
        }
        let formatted = if kind == TILE_SENSOR {
            let decimals = number(data, "sensor_decimals", -1.0);
            if (0.0..=6.0).contains(&decimals) && decimals as usize as f64 == decimals {
                value
                    .parse::<f64>()
                    .ok()
                    .filter(|value| value.is_finite())
                    .map(|value| format!("{:.*}", decimals as usize, value))
            } else {
                None
            }
        } else {
            None
        };
        let value_text = formatted.as_deref().unwrap_or(value);
        let gauge = if kind == TILE_SENSOR && number(data, "sensor_display_mode", 0.0) == 1.0 {
            let min = number(data, "sensor_gauge_min", 0.0);
            let max = number(data, "sensor_gauge_max", 100.0);
            (max > min).then(|| {
                value.parse::<f64>().ok().filter(|value| value.is_finite()).map(|value| {
                    if value <= min {
                        0.0
                    } else if value >= max {
                        1.0
                    } else if (max - min).is_finite() {
                        ((value - min) / (max - min)).clamp(0.0, 1.0)
                    } else {
                        ((value / 2.0 - min / 2.0) / (max / 2.0 - min / 2.0)).clamp(0.0, 1.0)
                    }
                })
            })
        } else {
            None
        };
        let top = if title.is_empty() || rect.height < 32 { inset } else { inset + 22 };
        let top = if icon { top.max(40) } else { top };
        let unit = data
            .get("sensor_unit")
            .and_then(Value::as_str)
            .filter(|unit| !unit.is_empty())
            .or_else(|| state.and_then(|(_, unit)| unit));
        let show_unit = kind == TILE_SENSOR && rect.height >= 86 && unit.is_some();
        let gauge_size =
            if gauge.is_some() { 60.min((content_width - 6) / 2).min(rect.height - top - inset).max(0) } else { 0 };
        let gauge_size = if gauge_size >= 24 { gauge_size } else { 0 };
        let unit_space = if show_unit { 22 } else { 0 };
        let content_left = inset + if gauge_size > 0 { gauge_size + 6 } else { 0 };
        let text_width = (rect.width - content_left - inset).max(0);
        let value_height = (rect.height - top - inset - unit_space).max(0);
        let large_value = rect.height >= 76
            && (gauge_size == 0
                || fonts
                    .large
                    .as_ref()
                    .map(|font| font.measure(value_text).map(|width| width <= text_width as usize))
                    .transpose()?
                    .unwrap_or(false));
        fonts.text(
            app,
            TileRect { x: rect.x + content_left, y: rect.y + top, width: text_width, height: value_height },
            value_text,
            0xFFFFFF,
            large_value,
            true,
        )?;
        if show_unit && let Some(unit) = unit {
            fonts.text_aligned(
                app,
                TileRect {
                    x: rect.x + content_left,
                    y: rect.y + rect.height - inset - 20,
                    width: text_width,
                    height: 20,
                },
                unit,
                0xA7B2BD,
                false,
                false,
                true,
            )?;
        }
        if gauge_size > 0
            && let Some(ratio) = gauge
        {
            sensor_arc(app, rect.x + inset, rect.y + rect.height - inset - gauge_size, gauge_size, ratio)?;
        }
    } else if kind == TILE_NAVIGATE && rect.height >= 64 {
        fonts.text(
            app,
            TileRect { x: rect.x + inset, y: rect.y + rect.height - inset - 20, width: content_width, height: 20 },
            "Tap to open",
            0x8A8A8A,
            false,
            false,
        )?;
    }
    Ok(())
}

fn format_number(value: f64) -> String {
    let mut text = format!("{:.1}", value);
    if text.ends_with(".0") {
        text.truncate(text.len() - 2);
    }
    text
}

fn weather_card(rect: TileRect) -> bool {
    rect.width >= 160 && rect.height >= 170 && !(rect.width >= 600 && rect.height >= 320)
}

fn navigation_arrow(app: &dyn Surface, x: i32, y: i32) -> Result<()> {
    app.rectangle(x + 2, y + 13, 28, 4, 0x26A69A)?;
    for row in 0i32..30 {
        let edge = 27 - (row - 15).abs();
        app.rectangle(x + edge, y + row, 4, 1, 0x26A69A)?;
    }
    Ok(())
}

fn forecast_icon(app: &dyn Surface, x: i32, y: i32, size: i32, icon: &str) -> Result<()> {
    fn path(rows: &mut [u64; 48], size: i32, points: &[(i32, i32)]) {
        let scale = |value: i32| (value * size + 16) / 32;
        let radius = i32::from(size >= 32);
        for segment in points.windows(2) {
            let (mut x, mut y) = (scale(segment[0].0), scale(segment[0].1));
            let (end_x, end_y) = (scale(segment[1].0), scale(segment[1].1));
            let dx = (end_x - x).abs();
            let dy = -(end_y - y).abs();
            let sx = if x < end_x { 1 } else { -1 };
            let sy = if y < end_y { 1 } else { -1 };
            let mut error = dx + dy;
            loop {
                for dy in -radius..=radius {
                    for dx in -radius..=radius {
                        let (px, py) = (x + dx, y + dy);
                        if dx * dx + dy * dy <= radius * radius && (0..size).contains(&px) && (0..size).contains(&py) {
                            rows[py as usize] |= 1u64 << px;
                        }
                    }
                }
                if x == end_x && y == end_y {
                    break;
                }
                let twice = 2 * error;
                if twice >= dy {
                    error += dy;
                    x += sx;
                }
                if twice <= dx {
                    error += dx;
                    y += sy;
                }
            }
        }
    }

    let mut rows = [0u64; 48];
    let sun = matches!(icon, "01d" | "sunny");
    let night = matches!(icon, "01n" | "clear-night");
    let partly = matches!(icon, "02d" | "02n" | "partlycloudy");
    let cloud = matches!(
        icon,
        "03d"
            | "03n"
            | "04d"
            | "04n"
            | "cloudy"
            | "09d"
            | "09n"
            | "10d"
            | "10n"
            | "rainy"
            | "pouring"
            | "11d"
            | "11n"
            | "lightning"
            | "lightning-rainy"
            | "13d"
            | "13n"
            | "snowy"
            | "snowy-rainy"
            | "50d"
            | "50n"
            | "fog"
    );
    if sun {
        path(&mut rows, size, &[(15, 8), (20, 10), (22, 15), (20, 20), (15, 22), (10, 20), (8, 15), (10, 10), (15, 8)]);
        for (x1, y1, x2, y2) in [
            (15, 1, 15, 4),
            (15, 26, 15, 29),
            (1, 15, 4, 15),
            (26, 15, 29, 15),
            (5, 5, 7, 7),
            (23, 23, 25, 25),
            (23, 7, 25, 5),
            (5, 25, 7, 23),
        ] {
            path(&mut rows, size, &[(x1, y1), (x2, y2)]);
        }
    } else if night {
        path(
            &mut rows,
            size,
            &[
                (19, 3),
                (14, 4),
                (9, 8),
                (7, 13),
                (8, 19),
                (12, 24),
                (18, 26),
                (23, 24),
                (26, 20),
                (20, 20),
                (16, 17),
                (14, 13),
                (15, 8),
                (19, 3),
            ],
        );
    } else if partly || cloud {
        if partly {
            path(&mut rows, size, &[(4, 3), (9, 3), (12, 6), (12, 9)]);
            path(&mut rows, size, &[(3, 0), (3, 2)]);
            path(&mut rows, size, &[(14, 2), (16, 0)]);
        }
        path(
            &mut rows,
            size,
            &[
                (7, 20),
                (5, 19),
                (3, 17),
                (3, 14),
                (4, 12),
                (6, 11),
                (9, 11),
                (10, 8),
                (12, 6),
                (15, 5),
                (18, 6),
                (20, 8),
                (21, 11),
                (24, 11),
                (27, 13),
                (28, 16),
                (27, 18),
                (25, 20),
                (7, 20),
            ],
        );
        if matches!(icon, "09d" | "09n" | "10d" | "10n" | "rainy" | "pouring") {
            path(&mut rows, size, &[(15, 22), (12, 26), (12, 28), (14, 30), (16, 30), (18, 28), (18, 26), (15, 22)]);
        } else if matches!(icon, "11d" | "11n" | "lightning" | "lightning-rainy") {
            path(&mut rows, size, &[(16, 21), (12, 26), (16, 26), (13, 30)]);
        } else if matches!(icon, "13d" | "13n" | "snowy" | "snowy-rainy") {
            path(&mut rows, size, &[(15, 22), (15, 30)]);
            path(&mut rows, size, &[(11, 24), (19, 28)]);
            path(&mut rows, size, &[(11, 28), (19, 24)]);
        } else if matches!(icon, "50d" | "50n" | "fog") {
            path(&mut rows, size, &[(5, 24), (25, 24)]);
            path(&mut rows, size, &[(5, 28), (25, 28)]);
        }
    } else {
        path(&mut rows, size, &[(10, 8), (12, 5), (18, 5), (21, 8), (21, 12), (15, 17), (15, 20)]);
        path(&mut rows, size, &[(15, 25), (15, 26)]);
    }

    for row in 0..size {
        let bits = rows[row as usize];
        let present = |column: i32| bits & (1u64 << column) != 0;
        let mut col = 0;
        while col < size {
            if !present(col) {
                col += 1;
                continue;
            }
            let start = col;
            while col < size && present(col) {
                col += 1;
            }
            app.rectangle(x + start, y + row, (col - start) as u32, 1, 0xFFFFFF)?;
        }
    }
    Ok(())
}

fn temperature_color(value: f64) -> u32 {
    if value < 0.0 {
        0x87CEEB
    } else if value < 18.0 {
        0x4DB3FF
    } else if value < 25.0 {
        0xFFFFFF
    } else if value < 30.0 {
        0xFFE030
    } else if value < 40.0 {
        0xF44300
    } else {
        0x8B0000
    }
}

fn hourly_chart(
    app: &dyn Surface,
    rect: TileRect,
    top: i32,
    height: i32,
    columns: usize,
    hours: &[ForecastHour],
) -> Result<bool> {
    let Ok(clock) = app.wall_clock() else {
        return Ok(false);
    };
    let mut points = [None; 48];
    for (point, hour) in points.iter_mut().zip(hours) {
        if hour.temperature.is_finite() {
            *point = clock.local_seconds(hour.timestamp).ok().map(|time| (time, hour.temperature));
        }
    }
    let Some(first) = points.iter().flatten().map(|(time, _)| *time).min() else {
        return Ok(false);
    };
    let Some(start) = first.div_euclid(86_400).checked_mul(86_400) else {
        return Ok(false);
    };
    let span = columns as i64 * 86_400;
    let mut min = f64::INFINITY;
    let mut max = f64::NEG_INFINITY;
    let mut count = 0;
    for (time, temperature) in points.iter().flatten() {
        if time.checked_sub(start).is_some_and(|offset| (0..span).contains(&offset)) {
            min = min.min(*temperature);
            max = max.max(*temperature);
            count += 1;
        }
    }
    let range = max - min;
    if count < 2 || !range.is_finite() {
        return Ok(false);
    }
    let width = rect.width - 18;
    let plot_height = height - 4;
    let mut previous: Option<(i32, i32, i64)> = None;
    let mut drawn = false;
    for (time, temperature) in points.into_iter().flatten() {
        let Some(offset) = time.checked_sub(start).filter(|offset| (0..span).contains(offset)) else {
            continue;
        };
        let x = rect.x + 8 + (offset * i64::from(width) / span) as i32;
        let ratio = if range < 1.0 { 0.5 } else { (temperature - min) / range };
        let y = rect.y + top + height - 2 - (ratio * f64::from(plot_height)) as i32;
        if let Some((px, py, _)) = previous.filter(|(_, _, last)| time > *last) {
            let dx = x - px;
            let dy = y - py;
            let steps = dx.abs().max(dy.abs()).max(1);
            for step in 0..=steps {
                app.rectangle(px + dx * step / steps, py + dy * step / steps, 2, 2, 0xFFB73B)?;
            }
            drawn = true;
        }
        previous = Some((x, y, time));
    }
    Ok(drawn)
}

fn weather_forecast(
    app: &dyn Surface,
    fonts: &Fonts<'_>,
    rect: TileRect,
    days: &[ForecastDay],
    hourly: Option<&[ForecastHour]>,
    unit: Option<&str>,
) -> Result<()> {
    let large = rect.width >= 600 && rect.height >= 320;
    let inline = rect.width >= 800 && rect.height >= 480;
    let count = days.len().min(if rect.width >= 900 {
        8
    } else if large {
        7
    } else {
        4
    });
    let clock = app.wall_clock().ok();
    let width = (rect.width - 16) / count as i32;
    let chart_top = if inline { 264 } else { 174 };
    let chart_height = if inline { 60 } else { (rect.height - 278).clamp(24, 72) };
    if inline {
        for offset in [108, 225, 355, 445] {
            app.rectangle(rect.x + 8, rect.y + offset, (rect.width - 16) as u32, 1, 0x3A4A5A)?;
        }
    }
    for (index, day) in days.iter().take(count).enumerate() {
        let x = 8 + index as i32 * width;
        let weekday = clock.as_ref().and_then(|clock| clock.local_seconds(day.timestamp).ok()).map(|seconds| {
            ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"][(seconds.div_euclid(86_400) + 4).rem_euclid(7) as usize]
        });
        let fallback = format!("Day {}", index + 1);
        if !large {
            let show_icon = rect.height >= 220 && width >= 24;
            let icon_size = 48.min(width - 8);
            let y = rect.height - if show_icon { 112 } else { 70 };
            tile_line(app, fonts, rect, x, y, width, 18, weekday.unwrap_or(&fallback), 0xFFFFFF, false)?;
            if show_icon {
                forecast_icon(app, rect.x + x + (width - icon_size) / 2, rect.y + y + 20, icon_size, &day.icon)?;
            }
            let temperature = |value| {
                if weather_card(rect) {
                    format!("{value:.1}{}", unit.filter(|unit| !unit.is_empty()).unwrap_or("°"))
                } else {
                    format!("{}°", format_number(value))
                }
            };
            let high_y = if show_icon { rect.height - 44 } else { y + 20 };
            tile_line(
                app,
                fonts,
                rect,
                x,
                high_y,
                width,
                18,
                &temperature(day.high),
                temperature_color(day.high),
                false,
            )?;
            tile_line(
                app,
                fonts,
                rect,
                x,
                high_y + 20,
                width,
                18,
                &temperature(day.low),
                temperature_color(day.low),
                false,
            )?;
            continue;
        }
        let day_y = if inline { 112 } else { 104 };
        let icon_size = if inline { 48 } else { 16 };
        let icon_y = if inline { 130 } else { 128 };
        tile_line(app, fonts, rect, x, day_y, width, 18, weekday.unwrap_or(&fallback), 0xFFFFFF, false)?;
        if width >= icon_size {
            forecast_icon(app, rect.x + x + (width - icon_size) / 2, rect.y + icon_y, icon_size, &day.icon)?;
        }
        let temperature = |value| {
            if inline {
                unit.filter(|unit| !unit.is_empty())
                    .map_or_else(|| format!("{value:.1}°"), |unit| format!("{value:.1} {unit}"))
            } else {
                format!("{}°", format_number(value))
            }
        };
        let high_y = if inline { 232 } else { 150 };
        tile_line(app, fonts, rect, x, high_y, width, 18, &temperature(day.high), temperature_color(day.high), false)?;
        let low_y = if inline { 335 } else { chart_top + chart_height };
        tile_line(app, fonts, rect, x, low_y, width, 18, &temperature(day.low), temperature_color(day.low), false)?;
        let track_y = if inline { 358 } else { low_y + 24 };
        let track_x = rect.x + x + (width - if inline { 14 } else { 12 }) / 2;
        if inline {
            app.rectangle(track_x + 1, rect.y + track_y, 12, 42, 0xA7D8F2)?;
            app.rectangle(track_x, rect.y + track_y + 1, 14, 40, 0xA7D8F2)?;
            app.rectangle(track_x + 1, rect.y + track_y + 1, 12, 40, 0x62899A)?;
        } else {
            app.rectangle(track_x, rect.y + track_y, 12, 42, 0x62899A)?;
        }
        if let Some(amount) = day.precipitation.filter(|amount| amount.is_finite() && *amount >= 0.0) {
            let fill =
                if amount > 0.0 { ((amount * 4.0 + 0.5) as u32).clamp(4, if inline { 40 } else { 42 }) } else { 0 };
            if fill != 0 {
                app.rectangle(
                    track_x + i32::from(inline),
                    rect.y + track_y + if inline { 41 } else { 42 } - fill as i32,
                    12,
                    fill,
                    0x2996F3,
                )?;
            }
        }
        let amount = day.precipitation.filter(|amount| amount.is_finite() && *amount >= 0.0).map_or_else(
            || String::from("-- mm"),
            |amount| {
                if inline { format!("{amount:.1} mm") } else { format!("{} mm", format_number(amount)) }
            },
        );
        let probability =
            day.probability.filter(|value| value.is_finite() && (0.0..=100.0).contains(value)).map_or_else(
                || String::from(if inline { "-- %" } else { "--%" }),
                |value| if inline { format!("{value:.0} %") } else { format!("{value:.0}%") },
            );
        let amount_y = if inline { 404 } else { track_y + 44 };
        let probability_y = if inline { 423 } else { track_y + 62 };
        tile_line(app, fonts, rect, x, amount_y, width, 18, &amount, 0xFFFFFF, false)?;
        tile_line(app, fonts, rect, x, probability_y, width, 18, &probability, 0xA7B2BD, false)?;
    }
    if large {
        let drawn = if let Some(hours) = hourly {
            hourly_chart(app, rect, chart_top, chart_height, count, hours)?
        } else {
            false
        };
        if !drawn {
            tile_line(
                app,
                fonts,
                rect,
                8,
                chart_top,
                rect.width - 16,
                chart_height,
                "Hourly forecast unavailable",
                0xA7B2BD,
                false,
            )?;
        }
    }
    Ok(())
}

pub fn tile_live(
    app: &dyn Surface,
    fonts: &Fonts<'_>,
    rect: TileRect,
    data: &Value,
    button: Option<u32>,
    state: Option<&EntityState>,
    auxiliary: Option<&EntityState>,
    hourly: Option<&EntityState>,
    energy: Option<crate::energy::Display>,
) -> Result<()> {
    let kind = data.get("type").and_then(Value::as_i64).unwrap_or(TILE_EMPTY);
    let specialized = matches!(kind, TILE_WEATHER | TILE_CLIMATE | TILE_MEDIA | TILE_WLED | TILE_CAMERA | TILE_ENERGY);
    let generic = if specialized {
        None
    } else {
        state
            .map(|state| (state.state.as_str(), state.unit.as_deref()))
            .or_else(|| matches!(kind, TILE_SENSOR | TILE_SWITCH | TILE_COVER).then_some(("--", None)))
    };
    tile(app, fonts, rect, data, button, generic)?;
    if kind == TILE_CAMERA {
        return Ok(());
    }
    if kind == TILE_ENERGY {
        let label = match energy {
            Some(crate::energy::Display::Loading) => String::from("Loading energy"),
            Some(crate::energy::Display::Value(value)) => {
                let digits = integer(data, "sensor_decimals", 1).clamp(0, 6) as usize;
                format!("{value:.digits$}")
            }
            _ => String::from("Energy statistics unavailable"),
        };
        tile_line(
            app,
            fonts,
            rect,
            8,
            (rect.height - 44) / 2,
            rect.width - 16,
            44,
            &label,
            0xFFFFFF,
            matches!(energy, Some(crate::energy::Display::Value(_))),
        )?;
        if matches!(energy, Some(crate::energy::Display::Value(_))) && rect.height >= 90 {
            let unit = data.get("sensor_unit").and_then(Value::as_str).filter(|unit| !unit.is_empty()).unwrap_or("--");
            fonts.text_aligned(
                app,
                TileRect { x: rect.x + 8, y: rect.y + rect.height - 26, width: rect.width - 16, height: 18 },
                unit,
                0xA7B2BD,
                false,
                false,
                true,
            )?;
        }
        return Ok(());
    }
    if !specialized {
        return Ok(());
    }
    if kind == TILE_MEDIA && crate::media::supports(rect) {
        return media_tile(app, fonts, rect, data, state);
    }
    if kind == TILE_CLIMATE && rect.width >= 220 && rect.height >= 220 {
        return climate_tile(app, fonts, rect, data, state, auxiliary);
    }
    let Some(state) = state.filter(|state| !matches!(state.state.as_str(), "unavailable" | "unknown")) else {
        return tile_line(app, fonts, rect, 8, 40, rect.width - 16, 20, "Unavailable", 0xE5C36A, false);
    };
    match kind {
        TILE_WEATHER => {
            let (temperature, condition) = match &state.detail {
                Some(EntityDetail::Weather { temperature, condition }) => (*temperature, condition.as_str()),
                _ => (None, state.state.as_str()),
            };
            let inline = rect.width >= 800 && rect.height >= 480;
            if weather_card(rect) {
                if icon_code(data, kind).is_some() {
                    forecast_icon(app, rect.x + 8, rect.y + 12, 48, condition)?;
                }
                let value = temperature.map_or_else(
                    || String::from("--"),
                    |value| format!("{value:.1} {}", state.unit.as_deref().unwrap_or("°C")),
                );
                fonts.medium_text(
                    app,
                    TileRect { x: rect.x + 56, y: rect.y + 18, width: (rect.width / 2 - 56).max(0), height: 28 },
                    &value,
                    0x4DB3FF,
                    false,
                )?;
                fonts.text(
                    app,
                    TileRect { x: rect.x + 56, y: rect.y + 42, width: rect.width - 64, height: 20 },
                    condition,
                    0xFFFFFF,
                    false,
                    false,
                )?;
            } else if inline {
                if icon_code(data, kind).is_some() {
                    forecast_icon(app, rect.x + 8, rect.y + 10, 48, condition)?;
                }
                let value = temperature.map_or_else(
                    || String::from("--"),
                    |value| {
                        state
                            .unit
                            .as_deref()
                            .filter(|unit| !unit.is_empty())
                            .map_or_else(|| format!("{value:.1}"), |unit| format!("{value:.1} {unit}"))
                    },
                );
                tile_line(app, fonts, rect, 8, 48, rect.width - 16, 18, condition, 0xFFFFFF, false)?;
                tile_line(app, fonts, rect, 8, 73, rect.width - 16, 20, &value, 0x4DB3FF, false)?;
            } else {
                let value = temperature.map_or_else(
                    || String::from("--"),
                    |value| format!("{}{}", format_number(value), state.unit.as_deref().unwrap_or("")),
                );
                tile_line(app, fonts, rect, 8, 40, rect.width - 16, 28, &value, 0xFFFFFF, true)?;
                tile_line(app, fonts, rect, 8, 70, rect.width - 16, 18, condition, 0xA7B2BD, false)?;
            }
            if rect.width >= 160 && rect.height >= 170 {
                let days = auxiliary.and_then(|state| match &state.detail {
                    Some(EntityDetail::DailyForecast(days)) => Some(days.as_slice()),
                    _ => None,
                });
                if let Some(days) = days.filter(|days| !days.is_empty()) {
                    let hours = hourly
                        .filter(|state| !matches!(state.state.as_str(), "unavailable" | "unknown"))
                        .and_then(|state| match &state.detail {
                            Some(EntityDetail::HourlyForecast(hours)) => Some(hours.as_slice()),
                            _ => None,
                        });
                    weather_forecast(app, fonts, rect, days, hours, state.unit.as_deref())?;
                } else {
                    tile_line(
                        app,
                        fonts,
                        rect,
                        8,
                        rect.height - 26,
                        rect.width - 16,
                        18,
                        "Forecast unavailable",
                        0xA7B2BD,
                        false,
                    )?;
                }
            }
        }
        TILE_CLIMATE => {
            if let Some(climate) = state.climate.as_ref() {
                let current = climate.current_temperature.map_or_else(|| String::from("--"), format_number);
                let target = climate
                    .temperature
                    .map(format_number)
                    .or_else(|| match (climate.target_temp_low, climate.target_temp_high) {
                        (Some(low), Some(high)) => Some(format!("{}-{}", format_number(low), format_number(high))),
                        _ => None,
                    })
                    .unwrap_or_else(|| String::from("--"));
                tile_line(app, fonts, rect, 8, 40, rect.width - 16, 28, &current, 0xFFFFFF, true)?;
                tile_line(
                    app,
                    fonts,
                    rect,
                    8,
                    72,
                    rect.width - 16,
                    18,
                    &format!("Target {target}{}", state.unit.as_deref().unwrap_or("")),
                    0xA7B2BD,
                    false,
                )?;
                let percent = auxiliary
                    .and_then(|state| state.state.parse::<f64>().ok())
                    .filter(|value| value.is_finite() && (0.0..=100.0).contains(value));
                let show_battery = rect.width >= 160 && percent.is_some();
                if rect.height >= 120 {
                    tile_line(
                        app,
                        fonts,
                        rect,
                        8,
                        rect.height - 25,
                        rect.width - if show_battery { 64 } else { 16 },
                        18,
                        &state.state,
                        0xA7B2BD,
                        false,
                    )?;
                    if show_battery && let Some(percent) = percent {
                        tile_line(
                            app,
                            fonts,
                            rect,
                            rect.width - 52,
                            rect.height - 25,
                            44,
                            18,
                            &format!("{percent:.0}%"),
                            if percent < 20.0 { 0xF44336 } else { 0xFFFFFF },
                            false,
                        )?;
                    }
                }
            } else {
                tile_line(app, fonts, rect, 8, 40, rect.width - 16, 20, "Climate unavailable", 0xE5C36A, false)?;
            }
        }
        TILE_MEDIA => {
            if let Some(EntityDetail::Media { title, artist, volume, .. }) = &state.detail {
                tile_line(
                    app,
                    fonts,
                    rect,
                    8,
                    40,
                    rect.width - 16,
                    22,
                    if title.is_empty() { "--" } else { title },
                    0xFFFFFF,
                    false,
                )?;
                if rect.height >= 85 {
                    tile_line(app, fonts, rect, 8, 63, rect.width - 16, 18, artist, 0xA7B2BD, false)?;
                }
                if rect.height >= 115 {
                    tile_line(app, fonts, rect, 8, 86, rect.width - 16, 18, &state.state, 0xA7B2BD, false)?;
                }
                if rect.height >= 150
                    && let Some(volume) = volume.filter(|value| value.is_finite())
                {
                    tile_line(
                        app,
                        fonts,
                        rect,
                        8,
                        rect.height - 25,
                        rect.width - 16,
                        18,
                        &format!("Volume {:.0}%", volume.clamp(0.0, 1.0) * 100.0),
                        0xA7B2BD,
                        false,
                    )?;
                }
            } else {
                tile_line(app, fonts, rect, 8, 40, rect.width - 16, 20, &state.state, 0xFFFFFF, false)?;
            }
        }
        TILE_WLED => {
            let level = match state.state.as_str() {
                "off" => Some(0),
                "on" => state.brightness.map(|value| (u32::from(value) * 100 + 127) / 255),
                _ => None,
            };
            let label = level.map_or_else(|| String::from("--"), |value| format!("{value}%"));
            let width = rect.width - if rect.width >= 110 { 44 } else { 16 };
            tile_line(app, fonts, rect, 8, 40, width, 24, &label, 0xFFFFFF, false)?;
            if rect.height >= 100 {
                let preset = auxiliary
                    .map(|state| state.state.as_str())
                    .filter(|value| !matches!(*value, "unknown" | "unavailable"))
                    .unwrap_or("--");
                tile_line(app, fonts, rect, 8, 68, width, 18, &format!("Preset: {preset}"), 0xA7B2BD, false)?;
            }
            let rgb = state.rgb.map(|[r, g, b]| (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b));
            if rect.width >= 96 {
                let x = rect.x + rect.width - 52;
                let y = rect.y + 12;
                circle(app, x, y, 30, rgb.unwrap_or(0x4A4A4A))?;
                if rgb.is_none() {
                    for i in 0..12 {
                        app.rectangle(x + 9 + i, y + 14, 2, 2, 0xFFFFFF)?;
                    }
                }
            }
            if rect.width >= 110 && rect.height >= 100 {
                let height = (rect.height - 52) as u32;
                let x = rect.x + rect.width - 24;
                let y = rect.y + 40;
                app.rectangle(x, y, 12, height, 0x555555)?;
                if let Some(level) = level {
                    let fill = height * level / 100;
                    if fill > 0 {
                        app.rectangle(x, y + (height - fill) as i32, 12, fill, 0xFFD54F)?;
                    }
                }
            }
        }
        _ => {}
    }
    Ok(())
}

fn circle(app: &dyn Surface, x: i32, y: i32, diameter: i32, color: u32) -> Result<()> {
    rounded_rect(app, TileRect { x, y, width: diameter, height: diameter }, color, diameter / 2)
}

fn battery_icon(app: &dyn Surface, x: i32, y: i32, value: Option<i32>, color: u32, background: u32) -> Result<()> {
    app.rectangle(x + 8, y, 10, 4, color)?;
    app.rectangle(x + 2, y + 4, 22, 36, color)?;
    app.rectangle(x + 5, y + 7, 16, 30, background)?;
    if let Some(value) = value {
        let fill = value.clamp(0, 100) as u32 * 30 / 100;
        if fill > 0 {
            app.rectangle(x + 5, y + 37 - fill as i32, 16, fill, color)?;
        }
    }
    Ok(())
}

fn climate_arc_position(arc: TileRect, ratio: f64) -> (i32, i32) {
    fn sine(mut angle: f64) -> f64 {
        if angle >= core::f64::consts::TAU {
            angle -= core::f64::consts::TAU;
        }
        let sign = if angle > core::f64::consts::PI {
            angle -= core::f64::consts::PI;
            -1.0
        } else {
            1.0
        };
        let product = angle * (core::f64::consts::PI - angle);
        sign * 16.0 * product / (5.0 * core::f64::consts::PI * core::f64::consts::PI - 4.0 * product)
    }
    let thickness = (arc.width / 10).max(2);
    let radius = (arc.width - thickness) / 2;
    let angle = (135.0 + ratio.clamp(0.0, 1.0) * 270.0).to_radians();
    (
        arc.x + arc.width / 2 + (sine(angle + core::f64::consts::FRAC_PI_2) * radius as f64) as i32,
        arc.y + arc.height / 2 + (sine(angle) * radius as f64) as i32,
    )
}

pub(super) fn climate_tile(
    app: &dyn Surface,
    fonts: &Fonts<'_>,
    rect: TileRect,
    data: &Value,
    state: Option<&EntityState>,
    auxiliary: Option<&EntityState>,
) -> Result<()> {
    let state = state.filter(|state| !matches!(state.state.as_str(), "unavailable" | "unknown"));
    let climate = state.and_then(|state| state.climate.as_ref());
    let off = state.is_none_or(|state| state.state == "off");
    let color = if off { 0x777777 } else { 0xFFB84D };
    if let Some(code) = icon_code(data, TILE_CLIMATE) {
        fonts.icon_at(app, rect, rect.x + 8, rect.y + 12, code, color)?;
    }
    let arc = crate::climate::Layout { rect }.arc();
    let (x, y, size) = (arc.x, arc.y, arc.width);
    let limits = climate.and_then(|climate| crate::climate::Limits::from_state(climate).ok());
    let target = climate.and_then(|climate| climate.temperature).filter(|value| value.is_finite());
    let ratio = target.zip(limits).map(|(value, limits)| ((value - limits.min) / (limits.max - limits.min)).clamp(0.0, 1.0));
    let native_control = app.value_control(hati_ipc::CONTROL_ARC, arc, ratio, 0x777777, color)?;
    if !native_control {
        gauge_arc(app, x, y, size, if off { None } else { ratio }, 0x777777, 0xFFB84D)?;
    }
    let thickness = (size / 10).max(2);
    let radius = (size - thickness) / 2;
    let diagonal = radius * 707 / 1000;
    for sign in if native_control { &[][..] } else { &[-1, 1][..] } {
        circle(
            app,
            x + size / 2 + sign * diagonal - thickness / 2,
            y + size / 2 + diagonal - thickness / 2,
            thickness,
            0x777777,
        )?;
    }
    if let Some((value, limits)) = climate.and_then(|climate| climate.current_temperature)
        .filter(|value| value.is_finite()).zip(limits) {
        let (cx, cy) = climate_arc_position(arc, (value - limits.min) / (limits.max - limits.min));
        circle(app, cx - thickness / 2, cy - thickness / 2, thickness, 0xF44336)?;
        circle(app, cx - thickness / 2 + 5, cy - thickness / 2 + 5, (thickness - 10).max(2), 0xDDDDDD)?;
    }
    if let Some(ratio) = ratio.filter(|_| !native_control) {
        let (cx, cy) = climate_arc_position(arc, ratio);
        let diameter = thickness + 10;
        circle(app, cx - diameter / 2, cy - diameter / 2, diameter, color)?;
        circle(app, cx - diameter / 2 + 5, cy - diameter / 2 + 5, thickness, 0xFFFFFF)?;
    }
    let current =
        climate.and_then(|climate| climate.current_temperature).map_or_else(|| String::from("--"), format_number);
    fonts.draw_text(
        app,
        TileRect { x: rect.x + 8, y: rect.y + rect.height / 2 - 28, width: rect.width - 16, height: 56 },
        &current,
        0xFFFFFF,
        fonts.large.as_ref().or(fonts.small.as_ref()),
        true,
        false,
    )?;
    let target = target
        .map(format_number)
        .or_else(|| {
            let climate = climate?;
            Some(format!("{}-{}", format_number(climate.target_temp_low?), format_number(climate.target_temp_high?)))
        })
        .unwrap_or_else(|| String::from("--"));
    let (target_x, target_y) = crate::climate::Layout { rect }.target();
    if !app.fixed_label(TileRect { x: target_x, y: target_y, width: rect.width - 16, height: 20 }, &target, 0xA7B2BD)? {
        tile_line(app, fonts, rect, 8, rect.height / 2 + 30, rect.width - 16, 20, &target, 0xA7B2BD, false)?;
    }
    if let Some(percent) =
        auxiliary.and_then(|state| state.state.parse::<i32>().ok()).filter(|value| (0..=100).contains(value))
    {
        let color = if percent < 20 { 0xF44336 } else { 0xFFFFFF };
        battery_icon(app, rect.x + rect.width - 42, rect.y + 30, Some(percent), color, background(data, TILE_CLIMATE))?;
        tile_line(app, fonts, rect, rect.width - 52, 72, 44, 18, &format!("{percent}%"), color, false)?;
    }
    for (x, caption, preset) in [(8, "-", "16°"), (rect.width - 42, "+", "21°")] {
        circle(app, rect.x + x, rect.y + rect.height - 76, 34, 0x4A4A4A)?;
        tile_line(app, fonts, rect, x, rect.height - 76, 34, 34, caption, 0xFFFFFF, false)?;
        let left = if x == 8 { 8 } else { rect.width - 70 };
        rounded_rect(
            app,
            TileRect { x: rect.x + left, y: rect.y + rect.height - 34, width: 62, height: 26 },
            0x4A4A4A,
            6,
        )?;
        let enabled = limits.is_some_and(|limits| limits.preset(if x == 8 { 16.0 } else { 21.0 }));
        tile_line(app, fonts, rect, left, rect.height - 34, 62, 26, preset,
            if enabled { 0xFFFFFF } else { 0x888888 }, false)?;
    }
    Ok(())
}

pub(super) fn media_tile(
    app: &dyn Surface,
    fonts: &Fonts<'_>,
    rect: TileRect,
    data: &Value,
    state: Option<&EntityState>,
) -> Result<()> {
    if let Some(code) = icon_code(data, TILE_MEDIA) {
        fonts.icon_at(app, rect, rect.x + 8, rect.y + 12, code, 0x26A69A)?;
    }
    let detail = state.and_then(|state| match &state.detail {
        Some(EntityDetail::Media { title, artist, volume, .. }) => Some((title.as_str(), artist.as_str(), *volume)),
        _ => None,
    });
    let title = detail.map(|detail| detail.0).filter(|text| !text.is_empty()).unwrap_or("--");
    let artist = detail.map(|detail| detail.1).filter(|text| !text.is_empty()).unwrap_or("--");
    tile_line(app, fonts, rect, 8, rect.height / 2 - 28, rect.width - 16, 24, title, 0xFFFFFF, false)?;
    tile_line(app, fonts, rect, 8, rect.height / 2, rect.width - 16, 22, artist, 0xA7B2BD, false)?;
    let status = state.map_or("unavailable", |state| state.state.as_str());
    tile_line(app, fonts, rect, 8, rect.height - 100, rect.width - 16, 20, status, 0xA7B2BD, false)?;
    let volume =
        detail.and_then(|detail| detail.2).filter(|value| value.is_finite()).map(|value| value.clamp(0.0, 1.0));
    let track = crate::media::track(rect);
    let native_slider = track.width >= 12 && app.value_control(hati_ipc::CONTROL_SLIDER, track, volume, 0x183B52, 0x26A69A)?;
    if native_slider && crate::media::volume(state).is_some() {
        app.feedback(hati_ipc::FEEDBACK_SLIDER, track)?;
    }
    if track.width >= 12 && !native_slider {
        rounded_rect(app, track, 0x183B52, 6)?;
        if let Some(volume) = volume {
            let fill = (track.width as f64 * volume) as i32;
            if fill > 0 {
                rounded_rect(app, TileRect { width: fill, ..track }, 0x26A69A, 6)?;
            }
            circle(app, track.x + fill - 10, track.y - 4, 20, 0xFFFFFF)?;
        }
    }
    app.feedback(hati_ipc::FEEDBACK_RECT, crate::media::mute_rect(rect))?;
    for index in 0..3 {
        app.feedback(hati_ipc::FEEDBACK_RECT, crate::media::button_rect(rect, index))?;
    }
    let label = volume.map_or_else(|| String::from("--%"), |value| format!("{:.0}%", value * 100.0));
    if !app.fixed_label(crate::media::label(rect), &label, 0xA7B2BD)? {
        tile_line(app, fonts, rect, rect.width - 65, rect.height - 71, 57, 26, &label, 0xA7B2BD, false)?;
    }
    let speaker_y = rect.y + rect.height - 74;
    app.rectangle(rect.x + 12, speaker_y + 10, 7, 12, 0xA7B2BD)?;
    for row in 0i32..30 {
        let width = 12 - (row - 15).abs().min(12);
        if width > 0 {
            app.rectangle(rect.x + 18, speaker_y + row, width as u32, 1, 0xA7B2BD)?;
        }
    }
    if matches!(state.and_then(|state| state.detail.as_ref()),
        Some(EntityDetail::Media { muted: Some(true), .. }))
    {
        for i in 0..12 {
            app.rectangle(rect.x + 32 + i, speaker_y + 9 + i, 2, 2, 0xFF6060)?;
            app.rectangle(rect.x + 43 - i, speaker_y + 9 + i, 2, 2, 0xFF6060)?;
        }
    }
    for (index, direction) in [(0, -1), (1, 1), (2, 1)] {
        let cx = rect.x + rect.width * (index + 1) / 4;
        let cy = rect.y + rect.height - 25;
        circle(app, cx - 18, cy - 17, 34, 0x333333)?;
        if index == 1 && status == "playing" {
            for dx in [-7, 3] {
                app.rectangle(cx + dx, cy - 10, 5, 20, 0xFFFFFF)?;
            }
        } else {
            for row in 0i32..24 {
                let width = 15 - (row - 12).abs();
                if width > 0 {
                    let x = if direction < 0 { cx + 7 - width } else { cx - 7 };
                    app.rectangle(x, cy - 12 + row, width as u32, 1, 0xFFFFFF)?;
                }
            }
        }
        if index != 1 {
            app.rectangle(cx + if direction < 0 { -10 } else { 10 }, cy - 12, 3, 24, 0xFFFFFF)?;
        }
    }
    Ok(())
}

fn tile_line(
    app: &dyn Surface,
    fonts: &Fonts<'_>,
    rect: TileRect,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    text: &str,
    color: u32,
    large: bool,
) -> Result<()> {
    let left = x.clamp(0, rect.width);
    let top = y.clamp(0, rect.height);
    let right = x.saturating_add(width).clamp(left, rect.width);
    let bottom = y.saturating_add(height).clamp(top, rect.height);
    fonts.text(
        app,
        TileRect { x: rect.x + left, y: rect.y + top, width: right - left, height: bottom - top },
        text,
        color,
        large,
        true,
    )
}

pub fn settings_battery(
    app: &dyn Surface,
    fonts: &Fonts<'_>,
    rect: TileRect,
    data: &Value,
    battery: Option<i32>,
) -> Result<()> {
    if rect.width < 64 || rect.height < 48 {
        return Ok(());
    }
    let value = battery.filter(|v| (0..=100).contains(v));
    let color = match value {
        Some(v) if v > 80 => 0x50D888,
        Some(v) if v >= 30 => 0xFFFFFF,
        Some(v) if v >= 10 => 0xF5C85B,
        Some(_) => 0xE87070,
        None => 0xFFFFFF,
    };
    if rect.height < 84 {
        let x = rect.x + rect.width - 30;
        app.rectangle(x, rect.y + 8, 20, 12, color)?;
        let label = value.map_or_else(|| String::from("--%"), |value| format!("{value}%"));
        return tile_line(app, fonts, rect, rect.width - 58, 24, 50, 18, &label, 0xFFFFFF, false);
    }
    let x = rect.x + rect.width - 50;
    let y = rect.y + 18;
    battery_icon(app, x, y, value, color, background(data, TILE_SETTINGS))?;
    let label = value.map_or_else(|| String::from("--%"), |value| format!("{value}%"));
    let left = (rect.width - 66).max(0);
    fonts.medium_text(
        app,
        TileRect { x: rect.x + left, y: y + 40, width: (rect.width - left).min(60), height: 26 },
        &label,
        0xFFFFFF,
        true,
    )
}
