//! Incremental GIF decoding into a caller-owned canvas.

use alloc::vec::Vec;
use crate::gallery::MAX_IMAGE_BYTES;

pub trait Input {
    type Error;
    fn read(&mut self, output: &mut [u8]) -> Result<usize, Self::Error>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
}

/// The canvas is private staging storage until `next` succeeds. On any error
/// the caller must discard it. `save` need retain only the specified rectangle.
pub trait Canvas {
    type Error;
    fn initialize(&mut self, width: u16, height: u16, background: Option<u32>) -> Result<(), Self::Error>;
    fn fill(&mut self, rect: Rect, color: Option<u32>) -> Result<(), Self::Error>;
    fn save(&mut self, rect: Rect) -> Result<(), Self::Error>;
    fn restore(&mut self, rect: Rect) -> Result<(), Self::Error>;
    fn write(&mut self, x: u16, y: u16, pixels: &[u32]) -> Result<(), Self::Error>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CanvasError {
    Invalid,
    InsufficientBackup,
}

/// A nearest-neighbour staging canvas whose storage is supplied by the caller.
/// Transparent pixels are represented by zero; palette colors are opaque ARGB.
pub struct ScaledCanvas<'a> {
    source: (u16, u16),
    output: (u16, u16),
    pixels: &'a mut [u32],
    backup: &'a mut [u32],
    saved: Option<(Rect, (usize, usize, usize, usize))>,
    initialized: bool,
}

impl<'a> ScaledCanvas<'a> {
    pub fn new(source: (u16, u16), output: (u16, u16), pixels: &'a mut [u32], backup: &'a mut [u32]) -> Option<Self> {
        if source.0 == 0 || source.1 == 0 || output.0 == 0 || output.1 == 0 { return None; }
        let length = usize::from(output.0).checked_mul(usize::from(output.1))?;
        if pixels.len() < length { return None; }
        Some(Self { source, output, pixels: &mut pixels[..length], backup, saved: None, initialized: false })
    }

    pub fn pixels(&self) -> &[u32] { self.pixels }

    fn mapped(&self, rect: Rect) -> Result<(usize, usize, usize, usize), CanvasError> {
        let right = u32::from(rect.x) + u32::from(rect.width);
        let bottom = u32::from(rect.y) + u32::from(rect.height);
        if !self.initialized || rect.width == 0 || rect.height == 0
            || right > u32::from(self.source.0) || bottom > u32::from(self.source.1)
        {
            return Err(CanvasError::Invalid);
        }
        let map = |coordinate: u32, source: u16, output: u16| {
            (u64::from(coordinate) * u64::from(output)).div_ceil(u64::from(source)) as usize
        };
        Ok((
            map(u32::from(rect.x), self.source.0, self.output.0),
            map(u32::from(rect.y), self.source.1, self.output.1),
            map(right, self.source.0, self.output.0),
            map(bottom, self.source.1, self.output.1),
        ))
    }
}

impl Canvas for ScaledCanvas<'_> {
    type Error = CanvasError;

    fn initialize(&mut self, width: u16, height: u16, background: Option<u32>) -> Result<(), Self::Error> {
        if (width, height) != self.source { return Err(CanvasError::Invalid); }
        self.pixels.fill(background.unwrap_or(0));
        self.saved = None;
        self.initialized = true;
        Ok(())
    }

    fn fill(&mut self, rect: Rect, color: Option<u32>) -> Result<(), Self::Error> {
        let (x0, y0, x1, y1) = self.mapped(rect)?;
        let stride = usize::from(self.output.0);
        for y in y0..y1 { self.pixels[y * stride + x0..y * stride + x1].fill(color.unwrap_or(0)); }
        Ok(())
    }

    fn save(&mut self, rect: Rect) -> Result<(), Self::Error> {
        let bounds @ (x0, y0, x1, y1) = self.mapped(rect)?;
        let width = x1 - x0;
        let length = width * (y1 - y0);
        if self.backup.len() < length { return Err(CanvasError::InsufficientBackup); }
        let stride = usize::from(self.output.0);
        for (row, y) in (y0..y1).enumerate() {
            self.backup[row * width..(row + 1) * width].copy_from_slice(&self.pixels[y * stride + x0..y * stride + x1]);
        }
        self.saved = Some((rect, bounds));
        Ok(())
    }

    fn restore(&mut self, rect: Rect) -> Result<(), Self::Error> {
        let bounds @ (x0, y0, x1, y1) = self.mapped(rect)?;
        if self.saved != Some((rect, bounds)) { return Err(CanvasError::Invalid); }
        let width = x1 - x0;
        let stride = usize::from(self.output.0);
        for (row, y) in (y0..y1).enumerate() {
            self.pixels[y * stride + x0..y * stride + x1].copy_from_slice(&self.backup[row * width..(row + 1) * width]);
        }
        self.saved = None;
        Ok(())
    }

    fn write(&mut self, x: u16, y: u16, colors: &[u32]) -> Result<(), Self::Error> {
        if colors.is_empty() || colors.len() > usize::from(self.source.0).saturating_sub(usize::from(x)) {
            return Err(CanvasError::Invalid);
        }
        let rect = Rect { x, y, width: colors.len() as u16, height: 1 };
        let (x0, y0, x1, y1) = self.mapped(rect)?;
        let stride = usize::from(self.output.0);
        for yy in y0..y1 {
            for xx in x0..x1 {
                let source_x = xx * usize::from(self.source.0) / stride;
                self.pixels[yy * stride + xx] = colors[source_x - usize::from(x)];
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OwnedCanvasError {
    Invalid,
    NoMemory,
}

/// Owned canvas for schedulers that keep multiple GIF decoders between frames.
pub struct OwnedScaledCanvas<B = Vec<u32>> {
    source: (u16, u16),
    output: (u16, u16),
    pixels: B,
    backup: B,
    saved: Option<(Rect, (usize, usize, usize, usize))>,
    initialized: bool,
}

impl OwnedScaledCanvas {
    pub fn new(source: (u16, u16), output: (u16, u16), max_pixels: usize) -> Result<Self, OwnedCanvasError> {
        let length = usize::from(output.0).checked_mul(usize::from(output.1)).ok_or(OwnedCanvasError::Invalid)?;
        if source.0 == 0 || source.1 == 0 || length == 0 || length > max_pixels {
            return Err(OwnedCanvasError::Invalid);
        }
        let mut pixels = Vec::new();
        let mut backup = Vec::new();
        pixels.try_reserve_exact(length).map_err(|_| OwnedCanvasError::NoMemory)?;
        backup.try_reserve_exact(length).map_err(|_| OwnedCanvasError::NoMemory)?;
        pixels.resize(length, 0);
        backup.resize(length, 0);
        Self::with_buffers(source, output, max_pixels, pixels, backup)
    }
}

impl<B: core::ops::DerefMut<Target = [u32]>> OwnedScaledCanvas<B> {
    pub fn with_buffers(source: (u16, u16), output: (u16, u16), max_pixels: usize, pixels: B, backup: B) -> Result<Self, OwnedCanvasError> {
        let length = usize::from(output.0).checked_mul(usize::from(output.1)).ok_or(OwnedCanvasError::Invalid)?;
        if source.0 == 0 || source.1 == 0 || length == 0 || length > max_pixels
            || pixels.len() != length || backup.len() != length {
            return Err(OwnedCanvasError::Invalid);
        }
        Ok(Self { source, output, pixels, backup, saved: None, initialized: false })
    }

    pub fn pixels(&self) -> &[u32] { &self.pixels }

    fn apply<T>(&mut self, operation: impl FnOnce(&mut ScaledCanvas<'_>) -> T) -> T {
        let mut canvas = ScaledCanvas {
            source: self.source, output: self.output, pixels: &mut self.pixels, backup: &mut self.backup,
            saved: self.saved, initialized: self.initialized,
        };
        let result = operation(&mut canvas);
        self.saved = canvas.saved;
        self.initialized = canvas.initialized;
        result
    }
}

impl<B: core::ops::DerefMut<Target = [u32]>> Canvas for OwnedScaledCanvas<B> {
    type Error = CanvasError;

    fn initialize(&mut self, width: u16, height: u16, background: Option<u32>) -> Result<(), CanvasError> {
        self.apply(|canvas| canvas.initialize(width, height, background))
    }
    fn fill(&mut self, rect: Rect, color: Option<u32>) -> Result<(), CanvasError> {
        self.apply(|canvas| canvas.fill(rect, color))
    }
    fn save(&mut self, rect: Rect) -> Result<(), CanvasError> {
        self.apply(|canvas| canvas.save(rect))
    }
    fn restore(&mut self, rect: Rect) -> Result<(), CanvasError> {
        self.apply(|canvas| canvas.restore(rect))
    }
    fn write(&mut self, x: u16, y: u16, colors: &[u32]) -> Result<(), CanvasError> {
        self.apply(|canvas| canvas.write(x, y, colors))
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error<I, C> {
    Input(I),
    Canvas(C),
    Invalid,
    TooLarge,
    NoMemory,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    pub delay_ms: u32,
    /// Netscape repeat count, where zero means infinite; absent means unspecified.
    pub repeat: Option<u16>,
}

struct Reader<I> {
    input: I,
    buffer: [u8; 512],
    offset: usize,
    length: usize,
    total: usize,
}

impl<I: Input> Reader<I> {
    fn byte<C>(&mut self) -> Result<u8, Error<I::Error, C>> {
        if self.offset == self.length {
            let capacity = self.buffer.len().min(MAX_IMAGE_BYTES.saturating_sub(self.total) + 1);
            let count = self.input.read(&mut self.buffer[..capacity]).map_err(Error::Input)?;
            if count > capacity { return Err(Error::Invalid); }
            if count > MAX_IMAGE_BYTES.saturating_sub(self.total) { return Err(Error::TooLarge); }
            if count == 0 { return Err(Error::Invalid); }
            self.offset = 0;
            self.length = count;
            self.total += count;
        }
        let value = self.buffer[self.offset];
        self.offset += 1;
        Ok(value)
    }

    fn word<C>(&mut self) -> Result<u16, Error<I::Error, C>> {
        let low = self.byte()?;
        Ok(u16::from_le_bytes([low, self.byte()?]))
    }

    fn skip<C>(&mut self, count: usize) -> Result<(), Error<I::Error, C>> {
        for _ in 0..count { self.byte::<C>()?; }
        Ok(())
    }

    fn blocks<C>(&mut self) -> Result<(), Error<I::Error, C>> {
        loop {
            let length = usize::from(self.byte::<C>()?);
            if length == 0 { return Ok(()); }
            self.skip::<C>(length)?;
        }
    }

    fn palette<C>(&mut self, size: usize, target: &mut [u32; 256]) -> Result<(), Error<I::Error, C>> {
        for color in &mut target[..size] {
            let red = u32::from(self.byte::<C>()?);
            let green = u32::from(self.byte::<C>()?);
            let blue = u32::from(self.byte::<C>()?);
            *color = 0xff00_0000 | red << 16 | green << 8 | blue;
        }
        Ok(())
    }
}

struct Blocks<'a, I> {
    reader: &'a mut Reader<I>,
    remaining: usize,
    ended: bool,
}

impl<I: Input> Blocks<'_, I> {
    fn byte<C>(&mut self) -> Result<Option<u8>, Error<I::Error, C>> {
        if self.ended { return Ok(None); }
        if self.remaining == 0 {
            self.remaining = usize::from(self.reader.byte::<C>()?);
            if self.remaining == 0 {
                self.ended = true;
                return Ok(None);
            }
        }
        self.remaining -= 1;
        Ok(Some(self.reader.byte::<C>()?))
    }

    fn finish<C>(&mut self) -> Result<(), Error<I::Error, C>> {
        while self.byte::<C>()?.is_some() {}
        Ok(())
    }
}

#[derive(Clone, Copy, Default)]
struct Control {
    delay: u16,
    transparent: Option<u8>,
    disposal: u8,
}

pub struct Decoder<I: Input> {
    reader: Reader<I>,
    width: u16,
    height: u16,
    palette: [u32; 256],
    palette_len: usize,
    background: Option<u32>,
    transparent_canvas: bool,
    initialized: bool,
    previous: Option<(Rect, Control)>,
    control: Control,
    repeat: Option<u16>,
    finished: bool,
    failed: bool,
}

impl<I: Input> Decoder<I> {
    pub fn new<C>(input: I, max_pixels: u32) -> Result<Self, Error<I::Error, C>> {
        let mut reader = Reader { input, buffer: [0; 512], offset: 0, length: 0, total: 0 };
        let mut signature = [0; 6];
        for byte in &mut signature { *byte = reader.byte::<C>()?; }
        if &signature != b"GIF87a" && &signature != b"GIF89a" { return Err(Error::Invalid); }
        let width = reader.word::<C>()?;
        let height = reader.word::<C>()?;
        if width == 0 || height == 0 || u32::from(width) * u32::from(height) > max_pixels {
            return Err(Error::TooLarge);
        }
        let flags = reader.byte::<C>()?;
        let background_index = usize::from(reader.byte::<C>()?);
        reader.byte::<C>()?;
        let palette_len = if flags & 0x80 != 0 { 2usize << (flags & 7) } else { 0 };
        let mut palette = [0; 256];
        reader.palette::<C>(palette_len, &mut palette)?;
        let background = (background_index < palette_len).then(|| palette[background_index]);
        Ok(Self {
            reader, width, height, palette, palette_len, background,
            transparent_canvas: false, initialized: false, previous: None, control: Control::default(),
            repeat: None, finished: false, failed: false,
        })
    }

    pub fn dimensions(&self) -> (u16, u16) { (self.width, self.height) }

    pub fn input_mut(&mut self) -> &mut I { &mut self.reader.input }

    fn extension<C>(&mut self) -> Result<(), Error<I::Error, C>> {
        match self.reader.byte::<C>()? {
            0xf9 => {
                if self.reader.byte::<C>()? != 4 { return Err(Error::Invalid); }
                let flags = self.reader.byte::<C>()?;
                let delay = self.reader.word::<C>()?;
                let transparent = self.reader.byte::<C>()?;
                if self.reader.byte::<C>()? != 0 { return Err(Error::Invalid); }
                self.control = Control {
                    delay,
                    transparent: (flags & 1 != 0).then_some(transparent),
                    disposal: (flags >> 2) & 7,
                };
                Ok(())
            }
            0xff => {
                let length = usize::from(self.reader.byte::<C>()?);
                let mut application = [0; 11];
                for index in 0..length {
                    let byte = self.reader.byte::<C>()?;
                    if index < application.len() { application[index] = byte; }
                }
                if length == 11 && (&application == b"NETSCAPE2.0" || &application == b"ANIMEXTS1.0") {
                    let length = usize::from(self.reader.byte::<C>()?);
                    if length != 3 || self.reader.byte::<C>()? != 1 { return Err(Error::Invalid); }
                    self.repeat = Some(self.reader.word::<C>()?);
                }
                self.reader.blocks::<C>()
            }
            0x01 => {
                self.reader.blocks::<C>()?;
                self.control = Control::default();
                Ok(())
            }
            _ => self.reader.blocks::<C>(),
        }
    }

    pub fn next<C: Canvas>(&mut self, canvas: &mut C) -> Result<Option<Frame>, Error<I::Error, C::Error>> {
        if self.failed { return Err(Error::Invalid); }
        if self.finished { return Ok(None); }
        let result = self.next_frame(canvas);
        if result.is_err() { self.failed = true; }
        result
    }

    fn next_frame<C: Canvas>(&mut self, canvas: &mut C) -> Result<Option<Frame>, Error<I::Error, C::Error>> {
        loop {
            match self.reader.byte::<C::Error>()? {
                0x21 => self.extension::<C::Error>()?,
                0x2c => break,
                0x3b if self.initialized => { self.finished = true; return Ok(None); }
                _ => return Err(Error::Invalid),
            }
        }
        if let Some((rect, previous)) = self.previous.take() {
            match previous.disposal {
                2 => {
                    let color = if previous.transparent.is_some() {
                        if self.transparent_canvas { None } else { Some(0xff00_0000) }
                    } else { self.background };
                    canvas.fill(rect, color).map_err(Error::Canvas)?;
                }
                3 => canvas.restore(rect).map_err(Error::Canvas)?,
                _ => {}
            }
        }
        let rect = Rect {
            x: self.reader.word::<C::Error>()?,
            y: self.reader.word::<C::Error>()?,
            width: self.reader.word::<C::Error>()?,
            height: self.reader.word::<C::Error>()?,
        };
        if rect.width == 0 || rect.height == 0
            || u32::from(rect.x) + u32::from(rect.width) > u32::from(self.width)
            || u32::from(rect.y) + u32::from(rect.height) > u32::from(self.height)
        {
            return Err(Error::Invalid);
        }
        let flags = self.reader.byte::<C::Error>()?;
        let mut palette = self.palette;
        let palette_len = if flags & 0x80 != 0 {
            let length = 2usize << (flags & 7);
            self.reader.palette::<C::Error>(length, &mut palette)?;
            length
        } else { self.palette_len };
        if palette_len == 0 { return Err(Error::Invalid); }
        if !self.initialized {
            self.transparent_canvas = self.control.transparent.is_some();
            canvas.initialize(self.width, self.height, if self.transparent_canvas { None } else { self.background })
                .map_err(Error::Canvas)?;
            self.initialized = true;
        }
        if self.control.disposal == 3 { canvas.save(rect).map_err(Error::Canvas)?; }
        let minimum = self.reader.byte::<C::Error>()?;
        let mut blocks = Blocks { reader: &mut self.reader, remaining: 0, ended: false };
        decode_lzw(&mut blocks, minimum, rect, flags & 0x40 != 0, &palette[..palette_len], self.control.transparent, canvas)?;
        blocks.finish::<C::Error>()?;
        self.previous = Some((rect, self.control));
        let frame = Frame { delay_ms: (u32::from(self.control.delay) * 10).max(20), repeat: self.repeat };
        self.control = Control::default();
        Ok(Some(frame))
    }
}

fn decode_lzw<I: Input, C: Canvas>(
    blocks: &mut Blocks<'_, I>, minimum: u8, rect: Rect, interlaced: bool, palette: &[u32],
    transparent: Option<u8>, canvas: &mut C,
) -> Result<(), Error<I::Error, C::Error>> {
    if !(1..=8).contains(&minimum) { return Err(Error::Invalid); }
    let mut prefix = Vec::<u16>::new();
    let mut suffix = Vec::<u8>::new();
    let mut stack = Vec::<u8>::new();
    prefix.try_reserve_exact(4096).map_err(|_| Error::NoMemory)?;
    suffix.try_reserve_exact(4096).map_err(|_| Error::NoMemory)?;
    stack.try_reserve_exact(4096).map_err(|_| Error::NoMemory)?;
    prefix.resize(4096, 0);
    suffix.resize(4096, 0);
    for (index, value) in suffix.iter_mut().enumerate().take(1usize << minimum) { *value = index as u8; }
    let clear = 1u16 << minimum;
    let end = clear + 1;
    let mut next = clear + 2;
    let mut size = minimum + 1;
    let mut previous = None::<u16>;
    let mut bits = 0u32;
    let mut bit_count = 0u8;
    let mut emitted = 0u32;
    let total = u32::from(rect.width) * u32::from(rect.height);
    let mut row = 0u16;
    let mut pass = 0usize;
    let mut column = 0u16;
    let mut span = [0u32; 64];
    let mut span_len = 0usize;
    let mut span_start = 0u16;
    loop {
        while bit_count < size {
            let byte = blocks.byte::<C::Error>()?.ok_or(Error::Invalid)?;
            bits |= u32::from(byte) << bit_count;
            bit_count += 8;
        }
        let code = (bits & ((1u32 << size) - 1)) as u16;
        bits >>= size;
        bit_count -= size;
        if code == clear {
            next = clear + 2;
            size = minimum + 1;
            previous = None;
            continue;
        }
        if code == end { break; }
        if code > next || (code == next && previous.is_none()) || code == clear || code == end {
            return Err(Error::Invalid);
        }
        let special = code == next;
        let mut current = if special { previous.ok_or(Error::Invalid)? } else { code };
        stack.clear();
        while current >= clear {
            if current >= next || stack.len() >= 4095 { return Err(Error::Invalid); }
            stack.push(suffix[usize::from(current)]);
            current = prefix[usize::from(current)];
        }
        let first = current as u8;
        stack.push(first);
        if let Some(old) = previous {
            if next < 4096 {
                prefix[usize::from(next)] = old;
                suffix[usize::from(next)] = first;
                next += 1;
                if next == (1u16 << size) && size < 12 { size += 1; }
            }
        }
        for index in (0..stack.len()).rev().map(|index| stack[index]).chain(special.then_some(first)) {
            if emitted >= total { return Err(Error::Invalid); }
            if Some(index) == transparent {
                if span_len != 0 {
                    canvas.write(rect.x + span_start, rect.y + row, &span[..span_len]).map_err(Error::Canvas)?;
                    span_len = 0;
                }
            } else {
                let color = *palette.get(usize::from(index)).ok_or(Error::Invalid)?;
                if span_len == 0 { span_start = column; }
                span[span_len] = color;
                span_len += 1;
                if span_len == span.len() {
                    canvas.write(rect.x + span_start, rect.y + row, &span).map_err(Error::Canvas)?;
                    span_len = 0;
                }
            }
            emitted += 1;
            column += 1;
            if column == rect.width {
                if span_len != 0 {
                    canvas.write(rect.x + span_start, rect.y + row, &span[..span_len]).map_err(Error::Canvas)?;
                    span_len = 0;
                }
                column = 0;
                if interlaced {
                    let steps = [8u16, 8, 4, 2];
                    let starts = [0u16, 4, 2, 1];
                    row = row.saturating_add(steps[pass]);
                    while row >= rect.height && pass < 3 {
                        pass += 1;
                        row = starts[pass];
                    }
                } else {
                    row += 1;
                }
            }
        }
        previous = Some(code);
    }
    if emitted != total { return Err(Error::Invalid); }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    struct Bytes<'a> {
        bytes: &'a [u8],
        offset: usize,
        chunk: usize,
    }

    impl Input for Bytes<'_> {
        type Error = ();
        fn read(&mut self, output: &mut [u8]) -> Result<usize, ()> {
            let count = output.len().min(self.chunk).min(self.bytes.len() - self.offset);
            output[..count].copy_from_slice(&self.bytes[self.offset..self.offset + count]);
            self.offset += count;
            Ok(count)
        }
    }

    #[derive(Default)]
    struct Memory {
        width: usize,
        pixels: Vec<u32>,
        saved: Option<(Rect, Vec<u32>)>,
    }
    impl Canvas for Memory {
        type Error = ();
        fn initialize(&mut self, width: u16, height: u16, background: Option<u32>) -> Result<(), ()> {
            self.width = usize::from(width);
            self.pixels = vec![background.unwrap_or(0); usize::from(width) * usize::from(height)];
            Ok(())
        }
        fn fill(&mut self, rect: Rect, color: Option<u32>) -> Result<(), ()> {
            for y in rect.y..rect.y + rect.height {
                let start = usize::from(y) * self.width + usize::from(rect.x);
                self.pixels[start..start + usize::from(rect.width)].fill(color.unwrap_or(0));
            }
            Ok(())
        }
        fn save(&mut self, rect: Rect) -> Result<(), ()> {
            let mut pixels = Vec::new();
            for y in rect.y..rect.y + rect.height {
                let start = usize::from(y) * self.width + usize::from(rect.x);
                pixels.extend_from_slice(&self.pixels[start..start + usize::from(rect.width)]);
            }
            self.saved = Some((rect, pixels));
            Ok(())
        }
        fn restore(&mut self, rect: Rect) -> Result<(), ()> {
            let (saved_rect, saved) = self.saved.take().ok_or(())?;
            if saved_rect != rect { return Err(()); }
            for (row, y) in (rect.y..rect.y + rect.height).enumerate() {
                let start = usize::from(y) * self.width + usize::from(rect.x);
                let saved_start = row * usize::from(rect.width);
                self.pixels[start..start + usize::from(rect.width)]
                    .copy_from_slice(&saved[saved_start..saved_start + usize::from(rect.width)]);
            }
            Ok(())
        }
        fn write(&mut self, x: u16, y: u16, pixels: &[u32]) -> Result<(), ()> {
            let start = usize::from(y) * self.width + usize::from(x);
            self.pixels[start..start + pixels.len()].copy_from_slice(pixels);
            Ok(())
        }
    }

    fn compare(data: &[u8], reference: &[u8], chunk: usize) {
        let input = Bytes { bytes: data, offset: 0, chunk };
        let mut decoder = Decoder::new::<()>(input, 2_000_000).unwrap();
        let mut canvas = Memory::default();
        let mut offset = 0;
        let mut frames = 0;
        while let Some(frame) = decoder.next(&mut canvas).unwrap() {
            assert!(frame.delay_ms >= 20);
            let width = u32::from_le_bytes(reference[offset..offset + 4].try_into().unwrap());
            let height = u32::from_le_bytes(reference[offset + 4..offset + 8].try_into().unwrap());
            offset += 8;
            assert_eq!(decoder.dimensions(), (width as u16, height as u16));
            for actual in &canvas.pixels {
                let expected = &reference[offset..offset + 4];
                let expected = u32::from(expected[3]) << 24 | u32::from(expected[0]) << 16
                    | u32::from(expected[1]) << 8 | u32::from(expected[2]);
                if *actual >> 24 != 0 || expected >> 24 != 0 { assert_eq!(*actual, expected); }
                offset += 4;
            }
            frames += 1;
        }
        assert!(frames > 0);
        assert_eq!(offset, reference.len());
        assert_eq!(decoder.next(&mut canvas), Ok(None));
    }

    fn decode_hex(hex: &str) -> Vec<u8> {
        hex.as_bytes().chunks_exact(2).map(|pair| {
            let digit = |byte: u8| char::from(byte).to_digit(16).unwrap() as u8;
            digit(pair[0]) << 4 | digit(pair[1])
        }).collect()
    }

    #[test]
    fn decodes_static_and_animated_gifs_with_short_reads() {
        let images: &[(&[u8], &[u8])] = &[
            (include_bytes!("../../kolibri/tests/bilder/gif_ein.gif"), include_bytes!("../../kolibri/tests/bilder/gif_ein.rgba")),
            (include_bytes!("../../kolibri/tests/bilder/gif_anim.gif"), include_bytes!("../../kolibri/tests/bilder/gif_anim.rgba")),
        ];
        for (data, reference) in images {
            for chunk in [1, 7, 512] { compare(data, reference, chunk); }
        }
    }

    #[test]
    fn rejects_excessive_dimensions_and_truncated_frames() {
        let data = include_bytes!("../../kolibri/tests/bilder/gif_ein.gif");
        assert!(matches!(Decoder::new::<()>(Bytes { bytes: data, offset: 0, chunk: 3 }, 1), Err(Error::TooLarge)));
        let truncated = &data[..data.len() / 2];
        let mut decoder = Decoder::new::<()>(Bytes { bytes: truncated, offset: 0, chunk: 3 }, 2_000_000).unwrap();
        let mut canvas = Memory::default();
        assert!(decoder.next(&mut canvas).is_err());
        assert_eq!(decoder.next(&mut canvas), Err(Error::Invalid));
    }

    #[test]
    fn restores_previous_or_background_after_transparent_frames() {
        let hex = "47494638396103000200810000000000ff000000000000000021ff0b4e45545343415045322e30030101000021f90405040000002c000000000300020000080800030400203040400021f9040d050000002c00000000030002008100000000ff000000000000000807000300183830200021f90405060000002c0000000003000200810000000000ff000000000000080700010814182020003b";
        let original = decode_hex(hex);
        let red = 0xffff_0000;
        let green = 0xff00_ff00;
        let blue = 0xff00_00ff;
        for disposal in [2, 3] {
            let mut data = original.clone();
            let control = data.windows(5).position(|bytes| bytes == [0x21, 0xf9, 4, 0x0d, 5]).unwrap();
            data[control + 3] = (disposal << 2) | 1;
            let mut decoder = Decoder::new::<()>(Bytes { bytes: &data, offset: 0, chunk: 1 }, 6).unwrap();
            let mut canvas = Memory::default();
            assert_eq!(decoder.next(&mut canvas).unwrap(), Some(Frame { delay_ms: 40, repeat: Some(1) }));
            assert_eq!(canvas.pixels, [red, red, 0, red, red, red]);
            assert_eq!(decoder.next(&mut canvas).unwrap(), Some(Frame { delay_ms: 50, repeat: Some(1) }));
            assert_eq!(canvas.pixels, [green, red, 0, red, red, red]);
            assert_eq!(decoder.next(&mut canvas).unwrap(), Some(Frame { delay_ms: 60, repeat: Some(1) }));
            let expected = if disposal == 2 { [0, 0, 0, 0, 0, blue] } else { [red, red, 0, red, red, blue] };
            assert_eq!(canvas.pixels, expected);
            assert_eq!(decoder.next(&mut canvas), Ok(None));
        }
    }

    #[test]
    fn decodes_interlaced_rows_in_display_order() {
        let data = decode_hex("474946383761100010008300000000000100000200000300000400000500000600000700000800000900000a00000b00000c00000d00000e00000f00002c000000001000100040086f0001081c48b020000408132a5c888080c3871023126040b1a2c58b0c0468dcc8b1a3000320438a1c694081c99328532a70c0b2a5cb970e02c89c49b36680013873eadc39a080cf9f4083163840b4a8d1a30712285dcab469820550a34a9dbaa081d5ab58b33678c0b5abd7af0f0202003b");
        let mut decoder = Decoder::new::<()>(Bytes { bytes: &data, offset: 0, chunk: 3 }, 256).unwrap();
        let mut canvas = Memory::default();
        assert!(decoder.next(&mut canvas).unwrap().is_some());
        for y in 0..16 {
            assert!(canvas.pixels[y * 16..(y + 1) * 16].iter().all(|pixel| *pixel == 0xff00_0000 | (y as u32) << 16));
        }
        assert_eq!(decoder.next(&mut canvas), Ok(None));
    }

    #[test]
    fn keeps_last_frame_visible_at_end_of_animation() {
        let mut data = decode_hex("47494638396103000200810000000000ff000000000000000021ff0b4e45545343415045322e30030101000021f90405040000002c000000000300020000080800030400203040400021f9040d050000002c00000000030002008100000000ff000000000000000807000300183830200021f90405060000002c0000000003000200810000000000ff000000000000080700010814182020003b");
        let control = data.windows(5).position(|bytes| bytes == [0x21, 0xf9, 4, 5, 6]).unwrap();
        data[control + 3] = 9;
        let mut decoder = Decoder::new::<()>(Bytes { bytes: &data, offset: 0, chunk: 3 }, 6).unwrap();
        let mut canvas = Memory::default();
        for _ in 0..3 { assert!(decoder.next(&mut canvas).unwrap().is_some()); }
        let final_frame = canvas.pixels.clone();
        assert_eq!(decoder.next(&mut canvas), Ok(None));
        assert_eq!(canvas.pixels, final_frame);
    }

    #[test]
    fn scaled_canvas_matches_full_compositing_with_disposal_and_transparency() {
        let data = decode_hex("47494638396103000200810000000000ff000000000000000021ff0b4e45545343415045322e30030101000021f90405040000002c000000000300020000080800030400203040400021f9040d050000002c00000000030002008100000000ff000000000000000807000300183830200021f90405060000002c0000000003000200810000000000ff000000000000080700010814182020003b");
        for (width, height) in [(2u16, 1u16), (5, 3), (1, 4)] {
            let mut original = Decoder::new::<()>(Bytes { bytes: &data, offset: 0, chunk: 3 }, 6).unwrap();
            let mut scaled = Decoder::new::<CanvasError>(Bytes { bytes: &data, offset: 0, chunk: 3 }, 6).unwrap();
            let mut full = Memory::default();
            let length = usize::from(width) * usize::from(height);
            let mut pixels = alloc::vec![0; length];
            let mut backup = alloc::vec![0; length];
            let mut canvas = ScaledCanvas::new((3, 2), (width, height), &mut pixels, &mut backup).unwrap();
            for _ in 0..3 {
                assert_eq!(original.next(&mut full).unwrap(), scaled.next(&mut canvas).unwrap());
                for y in 0..usize::from(height) {
                    for x in 0..usize::from(width) {
                        assert_eq!(canvas.pixels()[y * usize::from(width) + x],
                            full.pixels[(y * 2 / usize::from(height)) * 3 + x * 3 / usize::from(width)]);
                    }

                }
            }
            assert_eq!(scaled.next(&mut canvas), Ok(None));
        }
    }

    #[test]
    fn owned_canvases_preserve_disposal_state_when_decoders_are_interleaved() {
        let data = decode_hex("47494638396103000200810000000000ff000000000000000021ff0b4e45545343415045322e30030101000021f90405040000002c000000000300020000080800030400203040400021f9040d050000002c00000000030002008100000000ff000000000000000807000300183830200021f90405060000002c0000000003000200810000000000ff000000000000080700010814182020003b");
        let mut a = Decoder::new::<CanvasError>(Bytes { bytes: &data, offset: 0, chunk: 3 }, 6).unwrap();
        let mut b = Decoder::new::<CanvasError>(Bytes { bytes: &data, offset: 0, chunk: 3 }, 6).unwrap();
        let mut reference = Decoder::new::<CanvasError>(Bytes { bytes: &data, offset: 0, chunk: 3 }, 6).unwrap();
        let mut a_canvas = OwnedScaledCanvas::new((3, 2), (2, 1), 2).unwrap();
        let mut b_canvas = OwnedScaledCanvas::new((3, 2), (2, 1), 2).unwrap();
        let mut pixels = [0; 2];
        let mut backup = [0; 2];
        let mut expected = ScaledCanvas::new((3, 2), (2, 1), &mut pixels, &mut backup).unwrap();
        assert!(matches!(OwnedScaledCanvas::new((3, 2), (2, 1), 1), Err(OwnedCanvasError::Invalid)));
        for _ in 0..3 {
            assert_eq!(a.next(&mut a_canvas).unwrap(), b.next(&mut b_canvas).unwrap());
            assert!(reference.next(&mut expected).unwrap().is_some());
            assert_eq!(a_canvas.pixels(), b_canvas.pixels());
            assert_eq!(a_canvas.pixels(), expected.pixels());
        }
        assert_eq!(a.next(&mut a_canvas), Ok(None));
        assert_eq!(b.next(&mut b_canvas), Ok(None));
    }

    #[test]
    fn scaled_canvas_reports_insufficient_backup_without_altering_pixels() {
        let mut pixels = [0; 4];
        let mut backup = [0; 3];
        let mut canvas = ScaledCanvas::new((2, 2), (2, 2), &mut pixels, &mut backup).unwrap();
        canvas.initialize(2, 2, Some(0xff123456)).unwrap();
        let rect = Rect { x: 0, y: 0, width: 2, height: 2 };
        assert_eq!(canvas.save(rect), Err(CanvasError::InsufficientBackup));
        assert_eq!(canvas.pixels(), &[0xff123456; 4]);
        assert_eq!(canvas.restore(rect), Err(CanvasError::Invalid));
    }
}
