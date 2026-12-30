#![cfg_attr(not(test), no_std)]

extern crate alloc;

#[cfg(test)]
esp32os_app::entry!(run);

use alloc::{format, vec::Vec};
use esp32os_app::{App, BUTTON_CLOSE, Clock, EVENT_BUTTON, EVENT_POINTER, EVENT_REDRAW, Error, Result, SdMediaFolder};
use hati_core::{
    gallery::{self, ImageFormat, Slideshow},
    gallery_gif::{self, Canvas, CanvasError, Decoder, ScaledCanvas},
    gallery_png,
    gallery_scale::Scaler,
};

mod fullscreen;
mod ha_preview;
#[cfg(test)]
mod integration_tests;
mod media;
mod media_ui;
mod preview;
mod sd_browser;

const HEADER: u32 = 40;
const FOOTER: u32 = 64;
const CLOSE: u32 = 2;
const PREVIOUS: u32 = 3;
const NEXT: u32 = 4;
const RETRY: u32 = 5;
const CHOOSE_SD: u32 = 6;
const CHOOSE_MEDIA: u32 = 7;
const CHOOSE_ENTITY: u32 = 8;
const SMALL_CANVAS_PIXELS: usize = 40_000;
const MAX_SD_JPEG_PIXELS: u64 = 32 * 1024 * 1024;
const CONTROLS_TIMEOUT_MS: u64 = 5_000;

struct Controls {
    visible: bool,
    deadline: u64,
}

impl Controls {
    fn new(now: u64) -> Self {
        Self { visible: true, deadline: now.saturating_add(CONTROLS_TIMEOUT_MS) }
    }

    fn update(&mut self, event: esp32os_app::Event, now: u64) -> bool {
        let previous = self.visible;
        if matches!(event.kind, EVENT_POINTER | EVENT_BUTTON) {
            self.visible = true;
            self.deadline = now.saturating_add(CONTROLS_TIMEOUT_MS);
        } else if now >= self.deadline {
            self.visible = false;
        }
        previous != self.visible
    }
}

struct SdInput<'a, 'b> {
    folder: &'a SdMediaFolder<'b>,
    index: u32,
    file_offset: u32,
    buffer: Vec<u8>,
    offset: usize,
    length: usize,
}

impl<'a, 'b> SdInput<'a, 'b> {
    fn new(folder: &'a SdMediaFolder<'b>, index: u32) -> Result<Self> {
        let mut buffer = Vec::new();
        buffer.try_reserve_exact(8192).map_err(|_| Error(-30))?;
        buffer.resize(8192, 0);
        Ok(Self { folder, index, file_offset: 0, buffer, offset: 0, length: 0 })
    }
}

impl gallery_gif::Input for SdInput<'_, '_> {
    type Error = Error;

    fn read(&mut self, output: &mut [u8]) -> Result<usize> {
        if output.is_empty() {
            return Ok(0);
        }
        if self.offset == self.length {
            self.length = self.folder.read(self.index, self.file_offset, &mut self.buffer)?;
            self.file_offset = self.file_offset.checked_add(self.length as u32).ok_or(Error::INVALID)?;
            self.offset = 0;
        }
        let count = output.len().min(self.length - self.offset);
        output[..count].copy_from_slice(&self.buffer[self.offset..self.offset + count]);
        self.offset += count;
        Ok(count)
    }
}

impl hati_jpeg::Input for SdInput<'_, '_> {
    type Error = Error;

    fn read(&mut self, output: &mut [u8]) -> Result<usize> {
        gallery_gif::Input::read(self, output)
    }
}

#[inline(never)]
fn sd_image_format(folder: &SdMediaFolder<'_>, index: u32) -> Result<Option<ImageFormat>> {
    let mut header = [0; 8];
    let mut read = 0;
    while read < header.len() {
        let count = folder.read(index, read as u32, &mut header[read..])?;
        if count == 0 {
            break;
        }
        read += count;
    }
    Ok(gallery::image_format(&header[..read]))
}

fn gif_error(error: gallery_gif::Error<Error, CanvasError>) -> Error {
    match error {
        gallery_gif::Error::Input(error) => error,
        gallery_gif::Error::TooLarge => Error::MEDIA_TOO_LARGE,
        gallery_gif::Error::NoMemory | gallery_gif::Error::Canvas(CanvasError::InsufficientBackup) => Error(-30),
        gallery_gif::Error::Invalid | gallery_gif::Error::Canvas(CanvasError::Invalid) => Error::INVALID,
    }
}

fn png_error(error: gallery_png::Error<Error, CanvasError>) -> Error {
    match error {
        gallery_png::Error::Input(error) => error,
        gallery_png::Error::TooLarge => Error::MEDIA_TOO_LARGE,
        gallery_png::Error::NoMemory | gallery_png::Error::Canvas(CanvasError::InsufficientBackup) => Error(-30),
        gallery_png::Error::Invalid | gallery_png::Error::Canvas(CanvasError::Invalid) => Error::INVALID,
    }
}

fn jpeg_error(error: hati_jpeg::Error<Error, CanvasError>) -> Error {
    match error {
        hati_jpeg::Error::Input(error) => error,
        hati_jpeg::Error::TooLarge => Error::MEDIA_TOO_LARGE,
        hati_jpeg::Error::Unsupported => Error::UNSUPPORTED,
        hati_jpeg::Error::Canvas(CanvasError::InsufficientBackup) => Error(-30),
        hati_jpeg::Error::Invalid | hati_jpeg::Error::Canvas(CanvasError::Invalid) => Error::INVALID,
    }
}

fn now_ms(clock: &Clock<'_>) -> u64 {
    clock.monotonic_ns() / 1_000_000
}

fn canvas_size(source: (u16, u16), viewport: (u32, u32)) -> Result<(u16, u16)> {
    let scale = Scaler::new((u32::from(source.0), u32::from(source.1)), viewport, [0; 3]).ok_or(Error::INVALID)?;
    let (_, _, width, height) = scale.geometry();
    Ok((u16::try_from(width).map_err(|_| Error::INVALID)?, u16::try_from(height).map_err(|_| Error::INVALID)?))
}

enum Pixels<'a> {
    Small(Vec<u32>),
    Image(esp32os_app::ImageBuffer<'a>),
}

impl core::ops::Deref for Pixels<'_> {
    type Target = [u32];
    fn deref(&self) -> &[u32] {
        match self {
            Self::Small(pixels) => pixels,
            Self::Image(pixels) => pixels,
        }
    }
}

impl core::ops::DerefMut for Pixels<'_> {
    fn deref_mut(&mut self) -> &mut [u32] {
        match self {
            Self::Small(pixels) => pixels,
            Self::Image(pixels) => pixels,
        }
    }
}

fn pixels<'a>(app: Option<&'a App<'a>>, count: usize) -> Result<Pixels<'a>> {
    if count > SMALL_CANVAS_PIXELS {
        if let Some(app) = app {
            match app.image_buffer(count) {
                Ok(buffer) => return Ok(Pixels::Image(buffer)),
                Err(Error::UNSUPPORTED) => {
                    app.log("HATi Gallery: image buffer capability unavailable; using app heap")?
                }
                Err(error) => return Err(error),
            }
        }
    }
    let mut data = Vec::new();
    data.try_reserve_exact(count).map_err(|_| Error(-30))?;
    data.resize(count, 0);
    Ok(Pixels::Small(data))
}

struct Still<'a> {
    size: (u16, u16),
    pixels: Pixels<'a>,
}

#[inline(never)]
fn decode_png<'a, I: gallery_gif::Input<Error = Error>>(
    app: Option<&'a App<'a>>,
    input: I,
    viewport: (u32, u32),
    max_pixels: u64,
) -> Result<Still<'a>> {
    let mut decoder = gallery_png::Decoder::new::<CanvasError>(input).map_err(png_error)?;
    let dimensions = decoder.dimensions();
    if u64::from(dimensions.0) * u64::from(dimensions.1) > max_pixels {
        return Err(Error::MEDIA_TOO_LARGE);
    }
    let size = canvas_size(dimensions, viewport)?;
    let mut pixels = pixels(app, usize::from(size.0) * usize::from(size.1))?;
    let mut canvas = ScaledCanvas::new(dimensions, size, &mut pixels, &mut []).ok_or(Error::INVALID)?;
    decoder.decode(&mut canvas).map_err(png_error)?;
    Ok(Still { size, pixels })
}

#[inline(never)]
fn decode_jpeg_software<'a, I: hati_jpeg::Input<Error = Error>>(
    app: Option<&'a App<'a>>,
    input: I,
    viewport: (u32, u32),
    limit: usize,
    max_pixels: u64,
) -> Result<Still<'a>> {
    let mut decoder = hati_jpeg::Decoder::new::<CanvasError>(input, limit, max_pixels).map_err(jpeg_error)?;
    let dimensions = decoder.dimensions();
    let size = canvas_size(dimensions, viewport)?;
    let mut pixels = pixels(app, usize::from(size.0) * usize::from(size.1))?;
    let mut canvas = ScaledCanvas::new(dimensions, size, &mut pixels, &mut []).ok_or(Error::INVALID)?;
    canvas.initialize(dimensions.0, dimensions.1, None).map_err(|error| jpeg_error(hati_jpeg::Error::Canvas(error)))?;
    decoder.decode_scaled(size, |x, y, row| canvas.write(x, y, row)).map_err(jpeg_error)?;
    Ok(Still { size, pixels })
}

struct Replay<'a, I> {
    prefix: &'a [u8],
    offset: usize,
    input: I,
}

fn jpeg_dimensions(bytes: &[u8]) -> Option<(u16, u16)> {
    if bytes.get(..2) != Some(b"\xff\xd8") { return None; }
    let mut offset = 2usize;
    while offset + 1 < bytes.len() {
        while bytes.get(offset) == Some(&0xff) { offset += 1; }
        let marker = *bytes.get(offset)?;
        offset += 1;
        if marker == 0xd9 || marker == 0xda { return None; }
        if marker == 0x01 || (0xd0..=0xd7).contains(&marker) { continue; }
        let length = u16::from_be_bytes(bytes.get(offset..offset + 2)?.try_into().ok()?) as usize;
        if length < 2 || offset.checked_add(length)? > bytes.len() { return None; }
        if matches!(marker, 0xc0..=0xc3) && length >= 7 {
            let height = u16::from_be_bytes([bytes[offset + 3], bytes[offset + 4]]);
            let width = u16::from_be_bytes([bytes[offset + 5], bytes[offset + 6]]);
            return (width != 0 && height != 0).then_some((width, height));
        }
        offset += length;
    }
    None
}

impl<I: hati_jpeg::Input<Error = Error>> hati_jpeg::Input for Replay<'_, I> {
    type Error = Error;

    fn read(&mut self, output: &mut [u8]) -> Result<usize> {
        if self.offset == self.prefix.len() {
            return self.input.read(output);
        }
        let count = output.len().min(self.prefix.len() - self.offset);
        output[..count].copy_from_slice(&self.prefix[self.offset..self.offset + count]);
        self.offset += count;
        Ok(count)
    }
}

#[inline(never)]
fn decode_jpeg<'a, I: hati_jpeg::Input<Error = Error>>(
    app: Option<&'a App<'a>>,
    mut input: I,
    viewport: (u32, u32),
    limit: usize,
    max_pixels: u64,
) -> Result<Still<'a>> {
    let Some(app) = app else { return decode_jpeg_software(None, input, viewport, limit, max_pixels) };
    let hardware = match app.hardware_jpeg() {
        Ok(hardware) => hardware,
        Err(Error::UNSUPPORTED) => return decode_jpeg_software(Some(app), input, viewport, limit, max_pixels),
        Err(error) => return Err(error),
    };
    const HARDWARE_LIMIT: usize = 512 * 1024;
    let mut buffer = match app.image_buffer((HARDWARE_LIMIT + 4) / 4) {
        Ok(buffer) => buffer,
        Err(error) => {
            app.log(&format!("HATi Gallery: JPEG input buffer unavailable ({}); using software", error.0))?;
            return decode_jpeg_software(Some(app), input, viewport, limit, max_pixels);
        }
    };
    // SAFETY: the initialized u32 buffer is exclusively borrowed and contains enough bytes.
    let bytes = unsafe { core::slice::from_raw_parts_mut(buffer.as_mut_ptr().cast::<u8>(), HARDWARE_LIMIT + 1) };
    let mut used = 0;
    let mut complete = false;
    while used < bytes.len() {
        let count = input.read(&mut bytes[used..])?;
        if count == 0 {
            complete = true;
            break;
        }
        used += count;
    }
    let prefix = &bytes[..used];
    let replay = Replay { prefix, offset: 0, input };
    if complete && used <= limit && prefix.windows(2).any(|bytes| bytes == [0xff, 0xd9]) {
        if let Some(dimensions) = jpeg_dimensions(prefix) {
            let size = canvas_size(dimensions, viewport)?;
            let mut pixels = pixels(Some(app), usize::from(size.0) * usize::from(size.1))?;
            match hardware.decode(prefix, &mut pixels, u32::from(size.0), u32::from(size.1)) {
                Ok(()) => return Ok(Still { size, pixels }),
                Err(error) => app.log(&format!(
                    "HATi Gallery: firmware JPEG fallback unavailable ({}); trying EApp software",
                    error.0,
                ))?,
            }
        }
    } else if !complete {
        app.log("HATi Gallery: JPEG exceeds hardware input limit; using software")?;
    }
    let mut decoder = hati_jpeg::Decoder::new::<CanvasError>(replay, limit, max_pixels).map_err(jpeg_error)?;
    let dimensions = decoder.dimensions();
    let size = canvas_size(dimensions, viewport)?;
    let mut pixels = pixels(Some(app), usize::from(size.0) * usize::from(size.1))?;
    let mut canvas = ScaledCanvas::new(dimensions, size, &mut pixels, &mut []).ok_or(Error::INVALID)?;
    canvas.initialize(dimensions.0, dimensions.1, None).map_err(|error| jpeg_error(hati_jpeg::Error::Canvas(error)))?;
    decoder.decode_scaled(size, |x, y, row| canvas.write(x, y, row)).map_err(jpeg_error)?;
    Ok(Still { size, pixels })
}

fn controls(app: &App<'_>, width: u32, height: u32, title: &str, label: &str, visible: bool) -> Result<()> {
    app.text(8, 4, 0xffffff, title)?;
    app.text(8, 21, 0xffffff, label)?;
    app.button(width as i32 - 56, 4, 48, 32, CLOSE, 0x7d3030)?;
    app.text(width as i32 - 42, 12, 0xffffff, "X")?;
    if !visible {
        return Ok(());
    }
    let y = height as i32 - 56;
    app.button(8, y, 80, 48, PREVIOUS, 0x263345)?;
    app.text(28, y + 16, 0xffffff, "Prev")?;
    app.button(96, y, 80, 48, NEXT, 0x263345)?;
    app.text(116, y + 16, 0xffffff, "Next")?;
    app.button(184, y, 80, 48, RETRY, 0x263345)?;
    app.text(200, y + 16, 0xffffff, "Retry")
}

fn begin_page(app: &App<'_>, expected: (u32, u32)) -> Result<()> {
    app.redraw(true)?;
    if app.fullscreen("HATi Gallery")? != expected {
        return Err(Error::INVALID);
    }
    app.rectangle(0, 0, expected.0, expected.1, 0x000000)
}

fn draw_image(
    app: &App<'_>,
    size: (u32, u32),
    source: (u16, u16),
    pixels: &[u32],
    title: &str,
    name: &str,
    visible: bool,
) -> Result<()> {
    let viewport = size;
    let mut scaler = Scaler::new((u32::from(source.0), u32::from(source.1)), viewport, [0; 3]).ok_or(Error::INVALID)?;
    let (x, y, width, height) = scaler.geometry();
    let mut line = Vec::new();
    line.try_reserve_exact(width as usize * 2).map_err(|_| Error(-30))?;
    line.resize(width as usize * 2, 0);
    let rows_per_batch = hati_core::gallery_scale::MAX_OUTPUT_ROW_BYTES / line.len();
    let mut batch = Vec::new();
    batch.try_reserve_exact(rows_per_batch * line.len()).map_err(|_| Error(-30))?;
    app.redraw(true)?;
    if app.fullscreen("HATi Gallery")? != size {
        return Err(Error::INVALID);
    }
    if y > 0 {
        app.rectangle(0, 0, size.0, y, 0)?;
    }
    if y + height < size.1 {
        app.rectangle(0, (y + height) as i32, size.0, size.1 - y - height, 0)?;
    }
    if x > 0 {
        app.rectangle(0, y as i32, x, height, 0)?;
    }
    if x + width < size.0 {
        app.rectangle((x + width) as i32, y as i32, size.0 - x - width, height, 0)?;
    }
    let mut batch_y = 0u32;
    for (y, row) in pixels.chunks_exact(usize::from(source.0)).enumerate() {
        scaler
            .row(y as u32, row, &mut line, |line_y, bytes| {
                if batch.is_empty() {
                    batch_y = line_y;
                }
                batch.extend_from_slice(bytes);
                if batch.len() == rows_per_batch * bytes.len() {
                    app.draw_rgb565(x as i32, batch_y as i32, width, rows_per_batch as u32, &batch)?;
                    batch.clear();
                }
                Ok(())
            })
            .map_err(|error| match error {
                hati_core::gallery_scale::Error::Invalid => Error::INVALID,
                hati_core::gallery_scale::Error::Output(error) => error,
            })?;
    }
    if !scaler.complete() {
        return Err(Error::INVALID);
    }
    if !batch.is_empty() {
        app.draw_rgb565(x as i32, batch_y as i32, width, (batch.len() / line.len()) as u32, &batch)?;
    }
    controls(app, size.0, size.1, title, name, visible)?;
    app.redraw(false)
}

fn draw_error(app: &App<'_>, size: (u32, u32), message: &str) -> Result<()> {
    draw_playback_error(app, size, "HATi Gallery - experimental", "", message, true)
}

fn draw_loading_image(app: &App<'_>, size: (u32, u32), title: &str, name: &str, visible: bool) -> Result<()> {
    begin_page(app, size)?;
    controls(app, size.0, size.1, title, name, visible)?;
    app.text(8, HEADER as i32 + 16, 0xffffff, "Loading image...")?;
    app.redraw(false)
}

fn draw_playback_error(
    app: &App<'_>,
    size: (u32, u32),
    title: &str,
    name: &str,
    message: &str,
    visible: bool,
) -> Result<()> {
    begin_page(app, size)?;
    controls(app, size.0, size.1, title, name, visible)?;
    app.text(8, HEADER as i32 + 16, 0xffb0a0, message)?;
    app.redraw(false)
}

fn image_error_message(error: Error) -> &'static str {
    match error {
        Error::NOT_FOUND => "Cannot display image: source not found",
        Error::IO => "Cannot display image: read or connection failed",
        Error(-30) => "Cannot display image: not enough memory",
        Error::INVALID => "Cannot display image: invalid image or response",
        Error::UNSUPPORTED => "Unsupported image format",
        Error::BUSY => "Cannot display image: service is busy",
        Error::NO_PEER | Error::PEER_GONE => "Cannot display image: service unavailable",
        Error::TIMEOUT => "Cannot display image: request timed out",
        Error::MEDIA_TOO_LARGE => "Cannot display image: image exceeds size limit",
        _ => "Cannot display image: unexpected error",
    }
}

fn log_image_error(app: &App<'_>, title: &str, name: &str, error: Error) -> Result<()> {
    let message = image_error_message(error);
    if matches!(title, "HA image" | "HATi Camera") && hati_core::ha::valid_entity_id(name) {
        app.log(&format!("HATi image: entity={name} code={} reason={message}", error.0))
    } else {
        app.log(&format!("HATi image: source=gallery code={} reason={message}", error.0))
    }
}

enum Action {
    Continue,
    Change,
    Exit,
}

fn action(event: esp32os_app::Event, slideshow: &mut Slideshow, now: u64) -> Action {
    if event.kind == EVENT_BUTTON {
        match event.value {
            BUTTON_CLOSE | CLOSE => return Action::Exit,
            PREVIOUS if slideshow.previous(now).is_some() => return Action::Change,
            NEXT if slideshow.next(now).is_some() => return Action::Change,
            RETRY => return Action::Change,
            _ => {}
        }
    }
    if slideshow.tick(now).is_some() { Action::Change } else { Action::Continue }
}

fn wait_error(
    app: &App<'_>,
    clock: &Clock<'_>,
    size: (u32, u32),
    slideshow: &mut Slideshow,
    error: Error,
    link: Option<&fullscreen::Link<'_>>,
    title: &str,
    name: &str,
    overlay: &mut Controls,
) -> Result<bool> {
    let message = image_error_message(error);
    log_image_error(app, title, name, error)?;
    draw_playback_error(app, size, title, name, message, overlay.visible)?;
    loop {
        let event = app.event(250)?;
        if let Some(link) = link {
            link.check()?;
        }
        let now = now_ms(clock);
        let changed = overlay.update(event, now);
        match action(event, slideshow, now) {
            Action::Exit => return Ok(false),
            Action::Change => return Ok(true),
            Action::Continue if event.kind == EVENT_REDRAW || changed => {
                draw_playback_error(app, size, title, name, message, overlay.visible)?
            }
            Action::Continue => {}
        }
    }
}

#[inline(never)]
fn play_gif(
    app: &App<'_>,
    clock: &Clock<'_>,
    folder: &SdMediaFolder<'_>,
    index: u32,
    title: &str,
    name: &str,
    size: (u32, u32),
    slideshow: &mut Slideshow,
    link: Option<&fullscreen::Link<'_>>,
    overlay: &mut Controls,
) -> Result<bool> {
    let mut decoder =
        Decoder::new::<CanvasError>(SdInput::new(folder, index)?, gallery::MAX_IMAGE_ENTITY_PIXELS as u32)
            .map_err(gif_error)?;
    let dimensions = decoder.dimensions();
    let output = canvas_size(dimensions, size)?;
    let count = usize::from(output.0) * usize::from(output.1);
    let mut frame = pixels(Some(app), count)?;
    let mut backup = pixels(Some(app), count)?;
    let mut canvas = ScaledCanvas::new(dimensions, output, &mut frame, &mut backup).ok_or(Error::INVALID)?;
    let mut due = 0u64;
    let mut has_frame = false;
    let mut repeat = None;
    let mut completed = 0u32;
    loop {
        let now = now_ms(clock);
        if slideshow.tick(now).is_some() {
            return Ok(true);
        }
        if now >= due {
            match decoder.next(&mut canvas).map_err(gif_error)? {
                Some(frame) => {
                    repeat = frame.repeat;
                    has_frame = true;
                    draw_image(app, size, output, canvas.pixels(), title, name, overlay.visible)?;
                    due = now_ms(clock).saturating_add(u64::from(frame.delay_ms));
                }
                None => {
                    completed = completed.saturating_add(1);
                    if repeat.is_some_and(|count| count == 0 || completed <= u32::from(count)) {
                        decoder = Decoder::new::<CanvasError>(
                            SdInput::new(folder, index)?,
                            gallery::MAX_IMAGE_ENTITY_PIXELS as u32,
                        )
                        .map_err(gif_error)?;
                        due = 0;
                    } else {
                        due = u64::MAX;
                    }
                }
            }
        }
        let timeout = due.saturating_sub(now_ms(clock)).min(250) as u32;
        let event = app.event(timeout)?;
        if let Some(link) = link {
            link.check()?;
        }
        let now = now_ms(clock);
        let changed = overlay.update(event, now);
        match action(event, slideshow, now) {
            Action::Exit => return Ok(false),
            Action::Change => return Ok(true),
            Action::Continue if (event.kind == EVENT_REDRAW || changed) && has_frame => {
                draw_image(app, size, output, canvas.pixels(), title, name, overlay.visible)?
            }
            Action::Continue => {}
        }
    }
}

#[inline(never)]
fn play_png(
    app: &App<'_>,
    clock: &Clock<'_>,
    folder: &SdMediaFolder<'_>,
    index: u32,
    title: &str,
    name: &str,
    size: (u32, u32),
    slideshow: &mut Slideshow,
    link: Option<&fullscreen::Link<'_>>,
    overlay: &mut Controls,
) -> Result<bool> {
    let still = decode_png(Some(app), SdInput::new(folder, index)?, size, u64::MAX)?;
    show_still(app, clock, size, still.size, &still.pixels, title, name, slideshow, link, overlay)
}

#[inline(never)]
fn play_jpeg(
    app: &App<'_>,
    clock: &Clock<'_>,
    folder: &SdMediaFolder<'_>,
    index: u32,
    title: &str,
    name: &str,
    size: (u32, u32),
    slideshow: &mut Slideshow,
    link: Option<&fullscreen::Link<'_>>,
    overlay: &mut Controls,
) -> Result<bool> {
    let limit = gallery::image_limit(gallery::Source::SdFolder(""), ImageFormat::Jpeg);
    let still = decode_jpeg(Some(app), SdInput::new(folder, index)?, size, limit, MAX_SD_JPEG_PIXELS)?;
    show_still(app, clock, size, still.size, &still.pixels, title, name, slideshow, link, overlay)
}

fn show_still(
    app: &App<'_>,
    clock: &Clock<'_>,
    size: (u32, u32),
    output: (u16, u16),
    pixels: &[u32],
    title: &str,
    name: &str,
    slideshow: &mut Slideshow,
    link: Option<&fullscreen::Link<'_>>,
    overlay: &mut Controls,
) -> Result<bool> {
    draw_image(app, size, output, pixels, title, name, overlay.visible)?;
    loop {
        let event = app.event(250)?;
        if let Some(link) = link {
            link.check()?;
        }
        let now = now_ms(clock);
        let changed = overlay.update(event, now);
        match action(event, slideshow, now) {
            Action::Exit => return Ok(false),
            Action::Change => return Ok(true),
            Action::Continue if event.kind == EVENT_REDRAW || changed => {
                draw_image(app, size, output, pixels, title, name, overlay.visible)?
            }
            Action::Continue => {}
        }
    }
}

fn draw_chooser(app: &App<'_>, size: (u32, u32), unavailable: bool) -> Result<()> {
    begin_page(app, size)?;
    app.text(8, 10, 0xffffff, "HATi Gallery - choose source")?;
    app.button(size.0 as i32 - 56, 4, 48, 32, CLOSE, 0x7d3030)?;
    app.text(size.0 as i32 - 42, 12, 0xffffff, "X")?;
    for (id, y, label, color) in [
        (CHOOSE_SD, 48, "SD card: browse folders", 0x263345),
        (CHOOSE_MEDIA, 96, "HA media: browse folders (experimental)", 0x263345),
        (CHOOSE_ENTITY, 144, "HA image: unavailable", 0x333333),
    ] {
        app.button(8, y, size.0 - 16, 40, id, color)?;
        app.text(16, y + 12, 0xffffff, label)?;
    }
    if unavailable {
        app.text(8, 195, 0xffb0a0, "Home Assistant sources are not ready")?;
    }
    app.redraw(false)
}

fn run_media(app: &App<'_>, size: (u32, u32), source: media_ui::Source<'_>) -> Result<()> {
    loop {
        match media_ui::run(app, size, source) {
            Ok(()) => return Ok(()),
            Err(error) => {
                let clock = app.clock()?;
                let mut slideshow = Slideshow::new(gallery::DEFAULT_INTERVAL_SECONDS);
                let mut overlay = Controls::new(now_ms(&clock));
                if !wait_error(
                    app,
                    &clock,
                    size,
                    &mut slideshow,
                    error,
                    None,
                    "HATi Gallery - HA media",
                    "",
                    &mut overlay,
                )? {
                    return Ok(());
                }
            }
        }
    }
}

fn wait_camera_error(app: &App<'_>, size: (u32, u32), error: Error) -> Result<bool> {
    let message = if error == Error::MEDIA_TOO_LARGE {
        format!("Camera discovery exceeds its limit ({})", error.0)
    } else {
        format!("Cannot discover cameras ({}); check Services and HA", error.0)
    };
    app.log(&format!("HATi Camera: {message}"))?;
    draw_playback_error(app, size, "HATi Camera", "", &message, true)?;
    loop {
        let event = app.event(u32::MAX)?;
        if event.kind == EVENT_REDRAW {
            draw_playback_error(app, size, "HATi Camera", "", &message, true)?;
        } else if event.kind == EVENT_BUTTON {
            match event.value {
                BUTTON_CLOSE | CLOSE => return Ok(false),
                RETRY => return Ok(true),
                _ => {}
            }
        }
    }
}

#[inline(never)]
fn choose_source(app: &App<'_>) -> Result<()> {
    app.redraw(true)?;
    let size = app.fullscreen("HATi Gallery")?;
    if size.0 < 280 || size.1 < 216 {
        return Err(Error::INVALID);
    }
    app.redraw(false)?;
    let mut unavailable = false;
    draw_chooser(app, size, unavailable)?;
    loop {
        let event = app.event(u32::MAX)?;
        if event.kind == EVENT_REDRAW {
            draw_chooser(app, size, unavailable)?;
        } else if event.kind == EVENT_BUTTON {
            match event.value {
                BUTTON_CLOSE | CLOSE => return Ok(()),
                CHOOSE_SD => {
                    sd_browser::run(app, size)?;
                    unavailable = false;
                    draw_chooser(app, size, unavailable)?;
                }
                CHOOSE_MEDIA => {
                    run_media(app, size, media_ui::Source::BrowseMedia(media_ui::MEDIA_ROOT))?;
                    unavailable = false;
                    draw_chooser(app, size, unavailable)?;
                }
                CHOOSE_ENTITY => {
                    unavailable = true;
                    draw_chooser(app, size, unavailable)?;
                }
                _ => {}
            }
        }
    }
}

#[inline(never)]
pub fn run(app: &App<'_>, arguments: &str) -> Result<()> {
    run_for(app, arguments, hati_core::gallery_worker::AppKind::Gallery)
}

pub fn run_camera(app: &App<'_>, arguments: &str) -> Result<()> {
    run_for(app, arguments, hati_core::gallery_worker::AppKind::Camera)
}

fn run_for(app: &App<'_>, arguments: &str, kind: hati_core::gallery_worker::AppKind) -> Result<()> {
    use hati_core::gallery_worker::{AppKind, valid_camera};
    if arguments == "--preview-worker" {
        preview::run(app, kind)
    } else if arguments == "--fullscreen-worker" || arguments == "--lvgl-fullscreen-worker" {
        let lvgl = arguments == "--lvgl-fullscreen-worker";
        let (link, config) = fullscreen::Link::connect_for(app, kind)?;
        let result = match config.source.as_source() {
            gallery::Source::SdFolder(folder) => {
                if lvgl {
                    app.redraw(true)?;
                    let size = app.fullscreen(kind.title())?;
                    if size.0 < 280 || size.1 < 216 { return Err(Error::INVALID); }
                    app.redraw(false)?;
                    media_ui::run_lvgl_sd_linked(app, size, folder, config.index, config.interval, &link)
                } else {
                    run_standalone(app, folder, config.index, config.interval, Some(&link))
                }
            }
            source => {
                app.redraw(true)?;
                let size = app.fullscreen(kind.title())?;
                if size.0 < 280 || size.1 < 216 {
                    return Err(Error::INVALID);
                }
                app.redraw(false)?;
                let source = match source {
                    gallery::Source::ImageEntity(entity) if kind == AppKind::Camera => media_ui::Source::Camera(entity),
                    gallery::Source::ImageEntity(entity) => media_ui::Source::Entity(entity),
                    gallery::Source::MediaFolder(folder) => media_ui::Source::Media(folder),
                    gallery::Source::SdFolder(_) => unreachable!(),
                };
                if lvgl {
                    media_ui::run_linked_lvgl(app, size, source, config.index, config.interval, &link)
                } else {
                    media_ui::run_linked(app, size, source, config.index, config.interval, &link)
                }
            }
        };
        match result {
            Ok(index) => link.finish(index),
            Err(Error::CANCELLED) => Ok(()),
            Err(error) => Err(error),
        }
    } else if kind == AppKind::Camera {
        let (lvgl, arguments) = if arguments == "--lvgl" {
            (true, "")
        } else if let Some(arguments) = arguments.strip_prefix("--lvgl ") {
            (true, arguments)
        } else {
            (false, arguments)
        };
        let entity = if arguments.is_empty() {
            None
        } else {
            Some(arguments.strip_prefix("--entity ").filter(|entity| valid_camera(entity)).ok_or(Error::INVALID)?)
        };
        app.redraw(true)?;
        let size = app.fullscreen(kind.title())?;
        if size.0 < 280 || size.1 < 216 {
            return Err(Error::INVALID);
        }
        app.redraw(false)?;
        if lvgl {
            return media_ui::run_camera_lvgl(app, size, entity);
        }
        if let Some(entity) = entity {
            media_ui::run_camera(app, size, entity)
        } else {
            loop {
                match media_ui::run_camera_picker(app, size) {
                    Ok(()) => return Ok(()),
                    Err(error) => {
                        if !wait_camera_error(app, size, error)? {
                            return Ok(());
                        }
                    }
                }
            }
        }
    } else if let Some(arguments) = arguments.strip_prefix("--lvgl ") {
        if arguments == "--sd-browse" || arguments.starts_with("--sd ") {
            let path = arguments.strip_prefix("--sd ");
            app.redraw(true)?;
            let size = app.fullscreen("HATi Gallery")?;
            if size.0 < 280 || size.1 < 216 {
                return Err(Error::INVALID);
            }
            app.redraw(false)?;
            return media_ui::run_lvgl_sd(app, size, path);
        }
        let source = if arguments == "--browse" {
            media_ui::Source::BrowseMedia(media_ui::MEDIA_ROOT)
        } else if let Some(root) = arguments.strip_prefix("--media ") {
            media_ui::Source::Media(root)
        } else if let Some(entity) = arguments.strip_prefix("--entity ") {
            if !hati_core::ha::valid_entity_id(entity) {
                return Err(Error::INVALID);
            }
            media_ui::Source::Entity(entity)
        } else {
            return Err(Error::INVALID);
        };
        app.redraw(true)?;
        let size = app.fullscreen("HATi Gallery")?;
        if size.0 < 280 || size.1 < 216 {
            return Err(Error::INVALID);
        }
        app.redraw(false)?;
        media_ui::run_lvgl(app, size, source)
    } else if arguments.is_empty() {
        choose_source(app)
    } else if let Some(root) = arguments.strip_prefix("--media ") {
        app.redraw(true)?;
        let size = app.fullscreen("HATi Gallery")?;
        if size.0 < 280 || size.1 < 216 {
            return Err(Error::INVALID);
        }
        app.redraw(false)?;
        run_media(app, size, media_ui::Source::Media(root))
    } else if let Some(entity) = arguments.strip_prefix("--entity ") {
        if !hati_core::ha::valid_entity_id(entity) {
            return Err(Error::INVALID);
        }
        app.redraw(true)?;
        let size = app.fullscreen("HATi Gallery")?;
        if size.0 < 280 || size.1 < 216 {
            return Err(Error::INVALID);
        }
        app.redraw(false)?;
        run_media(app, size, media_ui::Source::Entity(entity))
    } else {
        run_standalone(app, arguments, 0, gallery::DEFAULT_INTERVAL_SECONDS, None).map(|_| ())
    }
}

#[inline(never)]
fn run_standalone(
    app: &App<'_>,
    arguments: &str,
    initial_index: u32,
    interval: u32,
    link: Option<&fullscreen::Link<'_>>,
) -> Result<u32> {
    let folder_path = arguments;
    let clock = app.clock()?;
    app.redraw(true)?;
    let size = app.fullscreen("HATi Gallery")?;
    if size.0 < 280 || size.1 <= HEADER + FOOTER + 16 {
        return Err(Error::INVALID);
    }
    app.rectangle(0, 0, size.0, size.1, 0)?;
    app.redraw(false)?;
    let mut slideshow = Slideshow::new(interval);
    let mut overlay = Controls::new(now_ms(&clock));
    let title = format!("SD: /{folder_path}");
    let mut selection = initial_index as usize;
    let mut displayed = false;
    loop {
        let folder = match app.open_sd_media(folder_path) {
            Ok(folder) => folder,
            Err(error) => {
                if !wait_error(app, &clock, size, &mut slideshow, error, link, &title, "", &mut overlay)? {
                    return Ok(selection as u32);
                }
                continue;
            }
        };
        let count = match folder.count() {
            Ok(count) => count,
            Err(error) => {
                if !wait_error(app, &clock, size, &mut slideshow, error, link, &title, "", &mut overlay)? {
                    return Ok(selection as u32);
                }
                continue;
            }
        };
        if slideshow.replace(count, now_ms(&clock)).is_none() {
            if !wait_error(app, &clock, size, &mut slideshow, Error::NOT_FOUND, link, &title, "", &mut overlay)? {
                return Ok(selection as u32);
            }
            continue;
        }
        selection = selection.min(count - 1);
        for _ in 0..selection {
            slideshow.next(now_ms(&clock));
        }
        loop {
            let current = slideshow.current().ok_or(Error::INVALID)?;
            let mut name_buffer = [0; 1024];
            let name = match folder.name(current.index as u32, &mut name_buffer) {
                Ok(name) => name,
                Err(error) => {
                    if !wait_error(app, &clock, size, &mut slideshow, error, link, &title, "", &mut overlay)? {
                        return Ok(slideshow.current().map_or(selection as u32, |current| current.index as u32));
                    }
                    continue;
                }
            };
            if !displayed {
                draw_loading_image(app, size, &title, name, overlay.visible)?;
            }
            let result = (|| match sd_image_format(&folder, current.index as u32)? {
                Some(ImageFormat::Gif) => play_gif(
                    app,
                    &clock,
                    &folder,
                    current.index as u32,
                    &title,
                    name,
                    size,
                    &mut slideshow,
                    link,
                    &mut overlay,
                ),
                Some(ImageFormat::Png) => play_png(
                    app,
                    &clock,
                    &folder,
                    current.index as u32,
                    &title,
                    name,
                    size,
                    &mut slideshow,
                    link,
                    &mut overlay,
                ),
                Some(ImageFormat::Jpeg) => play_jpeg(
                    app,
                    &clock,
                    &folder,
                    current.index as u32,
                    &title,
                    name,
                    size,
                    &mut slideshow,
                    link,
                    &mut overlay,
                ),
                None => Err(Error::INVALID),
            })();
            match result {
                Ok(false) => return Ok(slideshow.current().map_or(selection as u32, |current| current.index as u32)),
                Ok(true) => displayed = true,
                Err(Error::CANCELLED) if link.is_some() => return Err(Error::CANCELLED),
                Err(error) => {
                    displayed = false;
                    if !wait_error(app, &clock, size, &mut slideshow, error, link, &title, name, &mut overlay)? {
                        return Ok(slideshow.current().map_or(selection as u32, |current| current.index as u32));
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entity_png_checks_pixel_product_before_decoding() {
        struct Bytes<'a>(&'a [u8]);
        impl gallery_gif::Input for Bytes<'_> {
            type Error = Error;
            fn read(&mut self, output: &mut [u8]) -> Result<usize> {
                let count = output.len().min(self.0.len());
                output[..count].copy_from_slice(&self.0[..count]);
                self.0 = &self.0[count..];
                Ok(count)
            }
        }
        let fixture = include_bytes!("../../../../kolibri/tests/bilder/png_rgb8.png");
        for (width, height, exceeds) in [(1920u32, 1088u32, false), (1921, 1088, true), (3840, 544, false)] {
            let mut header = fixture[..33].to_vec();
            header[16..20].copy_from_slice(&width.to_be_bytes());
            header[20..24].copy_from_slice(&height.to_be_bytes());
            let mut crc = 0xffff_ffffu32;
            for byte in &header[12..29] {
                crc ^= u32::from(*byte);
                for _ in 0..8 {
                    crc = (crc >> 1) ^ (0xedb8_8320 & (0u32.wrapping_sub(crc & 1)));
                }
            }
            header[29..33].copy_from_slice(&(!crc).to_be_bytes());
            let result = decode_png(None, Bytes(&header), (100, 100), gallery::MAX_IMAGE_ENTITY_PIXELS as u64);
            assert_eq!(matches!(result, Err(Error::MEDIA_TOO_LARGE)), exceeds);
        }
    }

    #[test]
    fn output_canvas_matches_viewport_and_preserves_extreme_aspect_ratios() {
        for source in [(1920, 1080), (1, 1088), (1920, 1)] {
            let (width, height) = canvas_size(source, (1280, 736)).unwrap();
            assert!(width <= 1280 && height <= 736);
            assert!(width > 0 && height > 0);
        }
        assert_eq!(canvas_size((1280, 800), (1280, 800)), Ok((1280, 800)));
        assert_eq!(canvas_size((1920, 1080), (1280, 800)), Ok((1280, 720)));
        assert_eq!(canvas_size((0, 1), (100, 100)), Err(Error::INVALID));
    }
}
