//! Bounded, incremental PNG decoding into a caller-owned staging canvas.

use alloc::vec::Vec;
use miniz_oxide::inflate::{
    core::{DecompressorOxide, decompress, inflate_flags},
    TINFLStatus,
};

use crate::{
    gallery::MAX_IMAGE_BYTES,
    gallery_gif::{Canvas, Input},
};

#[cfg(test)]
#[path = "gallery_png_tests.rs"]
mod tests;

#[derive(Debug, PartialEq, Eq)]
pub enum Error<I, C> {
    Input(I),
    Canvas(C),
    Invalid,
    TooLarge,
    NoMemory,
}

fn buffer<I, C>(length: usize) -> Result<Vec<u8>, Error<I, C>> {
    let mut result = Vec::new();
    result.try_reserve_exact(length).map_err(|_| Error::NoMemory)?;
    result.resize(length, 0);
    Ok(result)
}

struct Reader<I> {
    input: I,
    consumed: usize,
}

impl<I: Input> Reader<I> {
    fn read<C>(&mut self, mut output: &mut [u8]) -> Result<(), Error<I::Error, C>> {
        while !output.is_empty() {
            if self.consumed == MAX_IMAGE_BYTES { return Err(Error::TooLarge); }
            let length = output.len().min(MAX_IMAGE_BYTES - self.consumed);
            let count = self.input.read(&mut output[..length]).map_err(Error::Input)?;
            if count == 0 || count > length { return Err(Error::Invalid); }
            self.consumed += count;
            output = &mut output[count..];
        }
        Ok(())
    }

    fn u32<C>(&mut self) -> Result<u32, Error<I::Error, C>> {
        let mut bytes = [0; 4];
        self.read(&mut bytes)?;
        Ok(u32::from_be_bytes(bytes))
    }

    fn finish<C>(&mut self) -> Result<(), Error<I::Error, C>> {
        let count = self.input.read(&mut [0]).map_err(Error::Input)?;
        match count {
            0 => Ok(()),
            1 if self.consumed == MAX_IMAGE_BYTES => Err(Error::TooLarge),
            _ => Err(Error::Invalid),
        }
    }
}

fn crc(mut crc: u32, bytes: &[u8]) -> u32 {
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(crc & 1));
        }
    }
    crc
}

#[derive(Clone, Copy)]
struct Header {
    width: u16,
    height: u16,
    depth: u8,
    color: u8,
    interlaced: bool,
}

impl Header {
    fn channels(self) -> usize {
        match self.color {
            0 | 3 => 1,
            2 => 3,
            4 => 2,
            _ => 4,
        }
    }

    fn row_bytes(self, width: usize) -> Option<usize> {
        width.checked_mul(self.channels())?.checked_mul(usize::from(self.depth)).map(|n| n.div_ceil(8))
    }
}

pub struct Decoder<I: Input> {
    reader: Reader<I>,
    header: Header,
}

impl<I: Input> Decoder<I> {
    pub fn new<C>(input: I) -> Result<Self, Error<I::Error, C>> {
        let mut reader = Reader { input, consumed: 0 };
        let mut signature = [0; 8];
        reader.read(&mut signature)?;
        if signature != *b"\x89PNG\r\n\x1a\n" || reader.u32::<C>()? != 13 {
            return Err(Error::Invalid);
        }
        let mut kind = [0; 4];
        let mut data = [0; 13];
        reader.read(&mut kind)?;
        reader.read(&mut data)?;
        if kind != *b"IHDR" { return Err(Error::Invalid); }
        if !crc(crc(0xffff_ffff, &kind), &data) != reader.u32::<C>()? { return Err(Error::Invalid); }
        let width = u32::from_be_bytes(data[0..4].try_into().map_err(|_| Error::Invalid)?);
        let height = u32::from_be_bytes(data[4..8].try_into().map_err(|_| Error::Invalid)?);
        let depth = data[8];
        let color = data[9];
        if width == 0 || height == 0 || width > u32::from(u16::MAX) || height > u32::from(u16::MAX) {
            return Err(Error::TooLarge);
        }
        if !matches!((color, depth),
            (0, 1 | 2 | 4 | 8 | 16) | (2, 8 | 16) | (3, 1 | 2 | 4 | 8)
                | (4 | 6, 8 | 16))
            || data[10] != 0 || data[11] != 0 || data[12] > 1
        {
            return Err(Error::Invalid);
        }
        Ok(Self {
            reader,
            header: Header { width: width as u16, height: height as u16, depth, color, interlaced: data[12] == 1 },
        })
    }

    pub fn dimensions(&self) -> (u16, u16) { (self.header.width, self.header.height) }

    pub fn decode<C: Canvas>(&mut self, canvas: &mut C) -> Result<(), Error<I::Error, C::Error>> {
        let mut palette = [0xff00_0000u32; 256];
        let mut palette_len = 0usize;
        let mut transparent = None;
        let mut got_trns = false;
        let mut got_data = false;
        let mut ended_data = false;
        let mut finished_stream = false;
        let mut rows: Option<Rows<'_, C>> = None;
        let mut canvas = Some(canvas);
        let mut inflater = Vec::new();
        let mut window = Vec::new();
        let mut position = 0usize;
        let mut scratch = [0u8; 1024];

        loop {
            let length = self.reader.u32::<C::Error>()? as usize;
            if length > MAX_IMAGE_BYTES.saturating_sub(self.reader.consumed) { return Err(Error::TooLarge); }
            let mut kind = [0u8; 4];
            self.reader.read(&mut kind)?;
            if !kind.iter().all(u8::is_ascii_alphabetic) || kind[2] & 0x20 != 0 { return Err(Error::Invalid); }
            if got_data && kind != *b"IDAT" { ended_data = true; }
            let mut checksum = crc(0xffff_ffff, &kind);

            match &kind {
                b"PLTE" => {
                    if got_data || got_trns || palette_len != 0 || length == 0 || length > 768 || length % 3 != 0
                        || matches!(self.header.color, 0 | 4)
                    { return Err(Error::Invalid); }
                    palette_len = length / 3;
                    if self.header.color == 3 && palette_len > (1usize << self.header.depth) { return Err(Error::Invalid); }
                    self.reader.read(&mut scratch[..length])?;
                    checksum = crc(checksum, &scratch[..length]);
                    for (entry, rgb) in palette.iter_mut().zip(scratch[..length].chunks_exact(3)) {
                        *entry = 0xff00_0000 | u32::from(rgb[0]) << 16 | u32::from(rgb[1]) << 8 | u32::from(rgb[2]);
                    }
                }
                b"tRNS" => {
                    if got_data || got_trns { return Err(Error::Invalid); }
                    got_trns = true;
                    match self.header.color {
                        3 if palette_len != 0 && length != 0 && length <= palette_len => {
                            self.reader.read(&mut scratch[..length])?;
                            checksum = crc(checksum, &scratch[..length]);
                            for (entry, &alpha) in palette.iter_mut().zip(&scratch[..length]) {
                                *entry = (*entry & 0x00ff_ffff) | u32::from(alpha) << 24;
                            }
                        }
                        0 | 2 if length == if self.header.color == 0 { 2 } else { 6 } => {
                            self.reader.read(&mut scratch[..length])?;
                            checksum = crc(checksum, &scratch[..length]);
                            let mut values = [0u16; 3];
                            for (entry, pair) in values.iter_mut().zip(scratch[..length].chunks_exact(2)) {
                                *entry = u16::from_be_bytes([pair[0], pair[1]]);
                                if u32::from(*entry) >= (1u32 << self.header.depth) { return Err(Error::Invalid); }
                            }
                            transparent = Some(values);
                        }
                        _ => return Err(Error::Invalid),
                    }
                }
                b"IDAT" => {
                    if ended_data || (self.header.color == 3 && palette_len == 0) { return Err(Error::Invalid); }
                    if !got_data {
                        got_data = true;
                        rows = Some(Rows::new(self.header, palette, palette_len, transparent, canvas.take().ok_or(Error::Invalid)?)?);
                        inflater.try_reserve_exact(1).map_err(|_| Error::NoMemory)?;
                        inflater.push(DecompressorOxide::new());
                        window = buffer(32 * 1024)?;
                    }

                    let mut remaining = length;
                    while remaining != 0 {
                        let count = remaining.min(scratch.len());
                        self.reader.read(&mut scratch[..count])?;
                        checksum = crc(checksum, &scratch[..count]);
                        remaining -= count;
                        let mut input = &scratch[..count];
                        let mut more_output = false;
                        while !input.is_empty() || more_output {
                            if finished_stream { return Err(Error::Invalid); }
                            let (status, used, written) = decompress(
                                &mut inflater[0], input, &mut window, position,
                                inflate_flags::TINFL_FLAG_PARSE_ZLIB_HEADER | inflate_flags::TINFL_FLAG_HAS_MORE_INPUT,
                            );
                            input = &input[used..];
                            rows.as_mut().ok_or(Error::Invalid)?.push(&window[position..position + written])?;
                            position = (position + written) % window.len();
                            more_output = status == TINFLStatus::HasMoreOutput;
                            match status {
                                TINFLStatus::Done => finished_stream = true,
                                TINFLStatus::NeedsMoreInput | TINFLStatus::HasMoreOutput => {}
                                _ => return Err(Error::Invalid),
                            }
                            if used == 0 && written == 0 { return Err(Error::Invalid); }
                        }
                    }
                }
                b"IEND" => {
                    if length != 0 || !finished_stream || !rows.as_ref().is_some_and(Rows::complete) {
                        return Err(Error::Invalid);
                    }
                }
                b"IHDR" => return Err(Error::Invalid),
                _ => {
                    if kind[0] & 0x20 == 0 { return Err(Error::Invalid); }
                    let mut remaining = length;
                    while remaining != 0 {
                        let count = remaining.min(scratch.len());
                        self.reader.read(&mut scratch[..count])?;
                        checksum = crc(checksum, &scratch[..count]);
                        remaining -= count;
                    }
                }
            }
            if !checksum != self.reader.u32::<C::Error>()? { return Err(Error::Invalid); }
            if kind == *b"IEND" { return self.reader.finish(); }
        }
    }
}

const PASSES: [(usize, usize, usize, usize); 7] = [
    (0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4),
    (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2),
];

struct Rows<'a, C: Canvas> {
    header: Header,
    palette: [u32; 256],
    palette_len: usize,
    transparent: Option<[u16; 3]>,
    canvas: &'a mut C,
    previous: Vec<u8>,
    current: Vec<u8>,
    filled: usize,
    pass: usize,
    row: usize,
}

impl<'a, C: Canvas> Rows<'a, C> {
    fn new<I>(header: Header, palette: [u32; 256], palette_len: usize, transparent: Option<[u16; 3]>, canvas: &'a mut C) -> Result<Self, Error<I, C::Error>> {
        let length = header.row_bytes(usize::from(header.width)).ok_or(Error::TooLarge)? + 1;
        let previous = buffer(length)?;
        let current = buffer(length)?;
        canvas.initialize(header.width, header.height, None).map_err(Error::Canvas)?;
        let mut rows = Self { header, palette, palette_len, transparent, canvas, previous, current, filled: 0, pass: 0, row: 0 };
        rows.skip_empty();
        Ok(rows)
    }

    fn geometry(&self) -> Option<(usize, usize, usize, usize, usize, usize)> {
        let (x, y, dx, dy) = if self.header.interlaced {
            *PASSES.get(self.pass)?
        } else if self.pass == 0 {
            (0, 0, 1, 1)
        } else {
            return None;
        };
        let width = usize::from(self.header.width).saturating_sub(x).div_ceil(dx);
        let height = usize::from(self.header.height).saturating_sub(y).div_ceil(dy);
        Some((x, y, dx, dy, width, height))
    }

    fn skip_empty(&mut self) {
        while let Some((_, _, _, _, width, height)) = self.geometry() {
            if width != 0 && height != 0 { break; }
            self.pass += 1;
        }
    }

    fn complete(&self) -> bool { self.geometry().is_none() }

    fn push<I>(&mut self, mut data: &[u8]) -> Result<(), Error<I, C::Error>> {
        while !data.is_empty() {
            let (_, _, _, _, width, _) = self.geometry().ok_or(Error::Invalid)?;
            let length = self.header.row_bytes(width).ok_or(Error::TooLarge)? + 1;
            let take = (length - self.filled).min(data.len());
            self.current[self.filled..self.filled + take].copy_from_slice(&data[..take]);
            self.filled += take;
            data = &data[take..];
            if self.filled == length {
                self.unfilter::<I>(length)?;
                self.emit::<I>()?;
                core::mem::swap(&mut self.previous, &mut self.current);
                self.filled = 0;
                self.row += 1;
                if self.row == self.geometry().ok_or(Error::Invalid)?.5 {
                    self.pass += 1;
                    self.row = 0;
                    self.previous.fill(0);
                    self.skip_empty();
                }
            }
        }
        Ok(())
    }

    fn unfilter<I>(&mut self, length: usize) -> Result<(), Error<I, C::Error>> {
        let filter = self.current[0];
        let bpp = (self.header.channels() * usize::from(self.header.depth)).div_ceil(8).max(1);
        if filter > 4 { return Err(Error::Invalid); }
        for i in 1..length {
            let a = if i > bpp { self.current[i - bpp] } else { 0 };
            let b = self.previous[i];
            let c = if i > bpp { self.previous[i - bpp] } else { 0 };
            let predictor = match filter {
                0 => 0,
                1 => a,
                2 => b,
                3 => ((u16::from(a) + u16::from(b)) / 2) as u8,
                _ => {
                    let p = i32::from(a) + i32::from(b) - i32::from(c);
                    let (pa, pb, pc) = ((p - i32::from(a)).abs(), (p - i32::from(b)).abs(), (p - i32::from(c)).abs());
                    if pa <= pb && pa <= pc { a } else if pb <= pc { b } else { c }
                }
            };
            self.current[i] = self.current[i].wrapping_add(predictor);
        }
        Ok(())
    }

    fn emit<I>(&mut self) -> Result<(), Error<I, C::Error>> {
        let (x, y, dx, dy, width, _) = self.geometry().ok_or(Error::Invalid)?;
        let dest_y = (y + self.row * dy) as u16;
        let mut colors = [0u32; 128];
        let mut used = 0;
        let mut start = 0;
        for column in 0..width {
            let color = self.color::<I>(column)?;
            if dx == 1 {
                if used == 0 { start = column; }
                colors[used] = color;
                used += 1;
                if used == colors.len() || column + 1 == width {
                    self.canvas.write((x + start) as u16, dest_y, &colors[..used]).map_err(Error::Canvas)?;
                    used = 0;
                }
            } else {
                self.canvas.write((x + column * dx) as u16, dest_y, &[color]).map_err(Error::Canvas)?;
            }
        }
        Ok(())
    }

    fn color<I>(&self, x: usize) -> Result<u32, Error<I, C::Error>> {
        let depth = usize::from(self.header.depth);
        let sample = |index: usize| -> u16 {
            let bit = index * depth;
            if depth == 16 {
                u16::from_be_bytes([self.current[1 + bit / 8], self.current[2 + bit / 8]])
            } else {
                u16::from((self.current[1 + bit / 8] >> (8 - depth - bit % 8)) & ((1u16 << depth) - 1) as u8)
            }
        };
        let scale = |value: u16| -> u32 {
            if depth == 16 { u32::from(value >> 8) } else { u32::from(value) * 255 / ((1u32 << depth) - 1) }
        };
        let channels = self.header.channels();
        let v = |channel| sample(x * channels + channel);
        let (r, g, b, a) = match self.header.color {
            0 => {
                let gray = v(0);
                let alpha = if self.transparent.is_some_and(|t| t[0] == gray) { 0 } else { 255 };
                (scale(gray), scale(gray), scale(gray), alpha)
            }
            2 => {
                let rgb = [v(0), v(1), v(2)];
                let alpha = if self.transparent == Some(rgb) { 0 } else { 255 };
                (scale(rgb[0]), scale(rgb[1]), scale(rgb[2]), alpha)
            }
            3 => {
                let index = usize::from(v(0));
                if index >= self.palette_len { return Err(Error::Invalid); }
                return Ok(self.palette[index]);
            }
            4 => (scale(v(0)), scale(v(0)), scale(v(0)), scale(v(1))),
            _ => (scale(v(0)), scale(v(1)), scale(v(2)), scale(v(3))),
        };
        Ok(a << 24 | r << 16 | g << 8 | b)
    }
}
