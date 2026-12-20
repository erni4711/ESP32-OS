#![no_std]

//! Bounded baseline JPEG decoding from a sequential source.
//!
//! The decoder allocates no heap memory. It accepts a single interleaved
//! Huffman baseline scan with one or three 8-bit components, and writes ARGB
//! row fragments to a caller-owned staging canvas, applying EXIF orientation.
//! Progressive and multiscan JPEGs are rejected. The caller must discard its
//! canvas after any error.

/// A sequential byte source. Returning zero signals end of input.
pub trait Input {
    type Error;
    fn read(&mut self, output: &mut [u8]) -> Result<usize, Self::Error>;
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error<I, C> {
    Input(I),
    Canvas(C),
    Invalid,
    Unsupported,
    TooLarge,
}

struct Reader<I> {
    input: I,
    data: [u8; 1024],
    position: usize,
    length: usize,
    fetched: usize,
    limit: usize,
}

impl<I: Input> Reader<I> {
    fn byte<C>(&mut self) -> Result<u8, Error<I::Error, C>> {
        if self.position == self.length {
            if self.fetched == self.limit { return Err(Error::TooLarge); }
            let size = self.data.len().min(self.limit - self.fetched);
            let count = self.input.read(&mut self.data[..size]).map_err(Error::Input)?;
            if count == 0 || count > size { return Err(Error::Invalid); }
            self.position = 0;
            self.length = count;
            self.fetched += count;
        }
        let value = self.data[self.position];
        self.position += 1;
        Ok(value)
    }

    fn end<C>(&mut self) -> Result<(), Error<I::Error, C>> {
        // Some cameras append metadata after EOI; still verify bounded transport EOF.
        loop {
            let remaining = self.limit - self.fetched;
            let size = self.data.len().min(remaining.max(1));
            let count = self.input.read(&mut self.data[..size]).map_err(Error::Input)?;
            if count == 0 { return Ok(()); }
            if count > size { return Err(Error::Invalid); }
            if count > remaining { return Err(Error::TooLarge); }
            self.fetched += count;
        }
    }
}

struct Segment<'a, I> {
    reader: &'a mut Reader<I>,
    remaining: usize,
}

impl<I: Input> Segment<'_, I> {
    fn byte<C>(&mut self) -> Result<u8, Error<I::Error, C>> {
        if self.remaining == 0 { return Err(Error::Invalid); }
        self.remaining -= 1;
        self.reader.byte()
    }

    fn u16<C>(&mut self) -> Result<u16, Error<I::Error, C>> {
        Ok(u16::from_be_bytes([self.byte()?, self.byte()?]))
    }

    fn skip<C>(&mut self) -> Result<(), Error<I::Error, C>> {
        while self.remaining > 0 { self.byte::<C>()?; }
        Ok(())
    }
}

fn exif_orientation<I: Input, C>(segment: &mut Segment<'_, I>) -> Result<Option<u8>, Error<I::Error, C>> {
    let mut signature = [0u8; 6];
    let count = segment.remaining.min(signature.len());
    for byte in &mut signature[..count] { *byte = segment.byte::<C>()?; }
    if count != signature.len() || &signature != b"Exif\0\0" {
        segment.skip::<C>()?;
        return Ok(None);
    }
    let order = [segment.byte::<C>()?, segment.byte::<C>()?];
    let little = match &order {
        b"II" => true,
        b"MM" => false,
        _ => return Err(Error::Invalid),
    };
    let u16_value = |bytes| if little { u16::from_le_bytes(bytes) } else { u16::from_be_bytes(bytes) };
    let u32_value = |bytes| if little { u32::from_le_bytes(bytes) } else { u32::from_be_bytes(bytes) };
    let magic = u16_value([segment.byte::<C>()?, segment.byte::<C>()?]);
    if magic != 42 { return Err(Error::Invalid); }
    let offset = u32_value([segment.byte::<C>()?, segment.byte::<C>()?, segment.byte::<C>()?, segment.byte::<C>()?]);
    let skip = usize::try_from(offset.checked_sub(8).ok_or(Error::Invalid)?).map_err(|_| Error::Invalid)?;
    if skip > segment.remaining { return Err(Error::Invalid); }
    for _ in 0..skip { segment.byte::<C>()?; }
    let entries = usize::from(u16_value([segment.byte::<C>()?, segment.byte::<C>()?]));
    if entries.checked_mul(12).and_then(|n| n.checked_add(4)).is_none_or(|n| n > segment.remaining) {
        return Err(Error::Invalid);
    }
    let mut orientation = None;
    for _ in 0..entries {
        let tag = u16_value([segment.byte::<C>()?, segment.byte::<C>()?]);
        let kind = u16_value([segment.byte::<C>()?, segment.byte::<C>()?]);
        let count = u32_value([segment.byte::<C>()?, segment.byte::<C>()?, segment.byte::<C>()?, segment.byte::<C>()?]);
        let value = [segment.byte::<C>()?, segment.byte::<C>()?, segment.byte::<C>()?, segment.byte::<C>()?];
        if tag == 0x0112 {
            let value = u16_value([value[0], value[1]]);
            if kind != 3 || count != 1 || !(1..=8).contains(&value)
                || orientation.is_some_and(|prior| prior != value as u8)
            { return Err(Error::Invalid); }
            orientation = Some(value as u8);
        }
    }
    segment.skip::<C>()?;
    Ok(orientation)
}

const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5,
    12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21, 28,
    35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51,
    58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

#[derive(Clone, Copy)]
struct Huffman {
    counts: [u8; 16],
    symbols: [u8; 256],
    valid: bool,
}

impl Huffman {
    const EMPTY: Self = Self { counts: [0; 16], symbols: [0; 256], valid: false };
}

#[derive(Clone, Copy)]
struct Component {
    id: u8,
    h: u8,
    v: u8,
    quant: usize,
    dc: usize,
    ac: usize,
}

impl Component {
    const EMPTY: Self = Self { id: 0, h: 0, v: 0, quant: 0, dc: 0, ac: 0 };
}

/// A decoder whose input and output limits are supplied by the caller.
///
/// `byte_limit` applies to the complete file, including its EOI marker.
/// `max_pixels` bounds image dimensions independently of the staging canvas.
pub struct Decoder<I: Input> {
    reader: Reader<I>,
    quant: [[u16; 64]; 4],
    quant_valid: [bool; 4],
    dc: [Huffman; 4],
    ac: [Huffman; 4],
    components: [Component; 3],
    order: [usize; 3],
    count: usize,
    width: u16,
    height: u16,
    hmax: u8,
    vmax: u8,
    restart: u16,
    adobe_rgb: bool,
    orientation: Option<u8>,
    decoded: bool,
}

impl<I: Input> Decoder<I> {
    pub fn new<C>(input: I, byte_limit: usize, max_pixels: u64) -> Result<Self, Error<I::Error, C>> {
        let mut decoder = Self {
            reader: Reader { input, data: [0; 1024], position: 0, length: 0, fetched: 0, limit: byte_limit },
            quant: [[0; 64]; 4], quant_valid: [false; 4],
            dc: [Huffman::EMPTY; 4], ac: [Huffman::EMPTY; 4],
            components: [Component::EMPTY; 3], order: [0; 3], count: 0,
            width: 0, height: 0, hmax: 0, vmax: 0, restart: 0,
            adobe_rgb: false, orientation: None, decoded: false,
        };
        if decoder.reader.byte::<C>()? != 0xff || decoder.reader.byte::<C>()? != 0xd8 {
            return Err(Error::Invalid);
        }
        decoder.headers(max_pixels)?;
        Ok(decoder)
    }

    /// Dimensions after applying any EXIF orientation.
    pub fn dimensions(&self) -> (u16, u16) {
        if self.orientation.unwrap_or(1) >= 5 { (self.height, self.width) } else { (self.width, self.height) }
    }

    fn headers<C>(&mut self, max_pixels: u64) -> Result<(), Error<I::Error, C>> {
        loop {
            if self.reader.byte::<C>()? != 0xff { return Err(Error::Invalid); }
            let mut marker = self.reader.byte::<C>()?;
            while marker == 0xff { marker = self.reader.byte::<C>()?; }
            if matches!(marker, 0x00 | 0x01 | 0xd0..=0xd9) { return Err(Error::Invalid); }
            let length = usize::from(u16::from_be_bytes([self.reader.byte::<C>()?, self.reader.byte::<C>()?]));
            if length < 2 { return Err(Error::Invalid); }
            let mut segment = Segment { reader: &mut self.reader, remaining: length - 2 };
            match marker {
                0xc0 => {
                    if self.count != 0 { return Err(Error::Invalid); }
                    if segment.byte::<C>()? != 8 { return Err(Error::Unsupported); }
                    self.height = segment.u16()?;
                    self.width = segment.u16()?;
                    let count = usize::from(segment.byte::<C>()?);
                    if !matches!(count, 1 | 3) { return Err(Error::Unsupported); }
                    if self.width == 0 || self.height == 0 { return Err(Error::Invalid); }
                    if u64::from(self.width) * u64::from(self.height) > max_pixels { return Err(Error::TooLarge); }
                    if segment.remaining != count * 3 { return Err(Error::Invalid); }
                    let mut blocks = 0usize;
                    for index in 0..count {
                        let id = segment.byte::<C>()?;
                        let sampling = segment.byte::<C>()?;
                        let quant = usize::from(segment.byte::<C>()?);
                        let h = sampling >> 4;
                        let v = sampling & 15;
                        if !(1..=4).contains(&h) || !(1..=4).contains(&v) || quant >= 4
                            || self.components[..index].iter().any(|c| c.id == id)
                        { return Err(Error::Invalid); }
                        blocks += usize::from(h) * usize::from(v);
                        self.hmax = self.hmax.max(h);
                        self.vmax = self.vmax.max(v);
                        self.components[index] = Component { id, h, v, quant, dc: 0, ac: 0 };
                    }
                    if blocks > 10 { return Err(Error::Unsupported); }
                    if count == 1 && (self.hmax != 1 || self.vmax != 1) { return Err(Error::Unsupported); }
                    self.count = count;
                }
                0xc1..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf => return Err(Error::Unsupported),
                0xdb => {
                    while segment.remaining > 0 {
                        let id = segment.byte::<C>()?;
                        if id >> 4 != 0 { return Err(Error::Unsupported); }
                        let table = usize::from(id & 15);
                        if table >= 4 { return Err(Error::Invalid); }
                        for &position in &ZIGZAG {
                            let value = segment.byte::<C>()?;
                            if value == 0 { return Err(Error::Invalid); }
                            self.quant[table][position] = u16::from(value);
                        }
                        self.quant_valid[table] = true;
                    }
                }
                0xc4 => {
                    while segment.remaining > 0 {
                        let id = segment.byte::<C>()?;
                        let table = usize::from(id & 15);
                        if table >= 4 || id >> 4 > 1 { return Err(Error::Invalid); }
                        let target = if id >> 4 == 0 { &mut self.dc[table] } else { &mut self.ac[table] };
                        let mut total = 0usize;
                        let mut available = 1i32;
                        for count in &mut target.counts {
                            *count = segment.byte::<C>()?;
                            total += usize::from(*count);
                            available = available * 2 - i32::from(*count);
                            if available < 0 { return Err(Error::Invalid); }
                        }
                        if total == 0 || total > 256 { return Err(Error::Invalid); }
                        for value in &mut target.symbols[..total] { *value = segment.byte::<C>()?; }
                        target.valid = true;
                    }
                }
                0xdd => {
                    if segment.remaining != 2 { return Err(Error::Invalid); }
                    self.restart = segment.u16()?;
                }
                0xe1 => {
                    if let Some(orientation) = exif_orientation(&mut segment)? {
                        if self.orientation.is_some_and(|previous| previous != orientation) { return Err(Error::Invalid); }
                        self.orientation = Some(orientation);
                    }
                }
                0xee => {
                    let mut head = [0u8; 12];
                    let n = segment.remaining.min(head.len());
                    for byte in &mut head[..n] { *byte = segment.byte::<C>()?; }
                    if n == 12 && &head[..5] == b"Adobe" {
                        match head[11] {
                            0 => self.adobe_rgb = true,
                            1 => self.adobe_rgb = false,
                            _ => return Err(Error::Unsupported),
                        }
                    }
                    segment.skip::<C>()?;
                }
                0xda => {
                    if self.count == 0 { return Err(Error::Invalid); }
                    let count = usize::from(segment.byte::<C>()?);
                    if count != self.count { return Err(Error::Unsupported); }
                    if segment.remaining != count * 2 + 3 { return Err(Error::Invalid); }
                    let mut seen = [false; 3];
                    for position in 0..count {
                        let id = segment.byte::<C>()?;
                        let selector = segment.byte::<C>()?;
                        let index = self.components[..count].iter().position(|c| c.id == id).ok_or(Error::Invalid)?;
                        if seen[index] || selector >> 4 >= 4 || selector & 15 >= 4 { return Err(Error::Invalid); }
                        seen[index] = true;
                        self.order[position] = index;
                        let component = &mut self.components[index];
                        component.dc = usize::from(selector >> 4);
                        component.ac = usize::from(selector & 15);
                        if !self.quant_valid[component.quant] || !self.dc[component.dc].valid || !self.ac[component.ac].valid {
                            return Err(Error::Invalid);
                        }
                    }
                    if segment.byte::<C>()? != 0 || segment.byte::<C>()? != 63 || segment.byte::<C>()? != 0 {
                        return Err(Error::Unsupported);
                    }
                    return Ok(());
                }
                0xcc => return Err(Error::Unsupported),
                _ => segment.skip::<C>()?,
            }
        }
    }

    /// Decode into a staging canvas. Coordinates and fragments may arrive out
    /// of row-major order. Each opaque pixel is `0xFFRRGGBB`.
    pub fn decode<C>(&mut self, mut write: impl FnMut(u16, u16, &[u32]) -> Result<(), C>) -> Result<(), Error<I::Error, C>> {
        if self.decoded { return Err(Error::Invalid); }
        self.decoded = true;
        let mut bits = Bits { reader: &mut self.reader, byte: 0, remaining: 0 };
        let mut predictions = [0i32; 3];
        let mut samples = [[0u8; 1024]; 3];
        let mut pixels = [0u32; 32];
        let mcu_width = u32::from(self.hmax) * 8;
        let mcu_height = u32::from(self.vmax) * 8;
        let columns = u32::from(self.width).div_ceil(mcu_width);
        let rows = u32::from(self.height).div_ceil(mcu_height);
        let total = columns * rows;
        let mut completed = 0u32;
        let mut restart_id = 0u8;
        for my in 0..rows {
            for mx in 0..columns {
                for &index in &self.order[..self.count] {
                    let component = self.components[index];
                    let stride = usize::from(component.h) * 8;
                    for by in 0..usize::from(component.v) {
                        for bx in 0..usize::from(component.h) {
                            let block = decode_block(&mut bits, &self.dc[component.dc], &self.ac[component.ac],
                                &self.quant[component.quant], &mut predictions[index])?;
                            let mut spatial = [0u8; 64];
                            idct(&block, &mut spatial);
                            for y in 0..8 {
                                let start = (by * 8 + y) * stride + bx * 8;
                                samples[index][start..start + 8].copy_from_slice(&spatial[y * 8..y * 8 + 8]);
                            }
                        }
                    }
                }
                let x0 = mx * mcu_width;
                let y0 = my * mcu_height;
                let width = (u32::from(self.width) - x0).min(mcu_width) as usize;
                let height = (u32::from(self.height) - y0).min(mcu_height) as usize;
                let orientation = self.orientation.unwrap_or(1);
                let transposed = orientation >= 5;
                let (fragment_count, fragment_width) = if transposed { (width, height) } else { (height, width) };
                for row in 0..fragment_count {
                    for (column, pixel) in pixels[..fragment_width].iter_mut().enumerate() {
                        let (x, y) = if transposed { (row, column) } else { (column, row) };
                        let sample = |index: usize| {
                            let c = self.components[index];
                            let stride = usize::from(c.h) * 8;
                            let component_width = (u32::from(self.width) * u32::from(c.h))
                                .div_ceil(u32::from(self.hmax));
                            let component_height = (u32::from(self.height) * u32::from(c.v))
                                .div_ceil(u32::from(self.vmax));
                            let valid_width = (component_width - mx * u32::from(c.h) * 8).min(stride as u32) as usize;
                            let valid_height = (component_height - my * u32::from(c.v) * 8)
                                .min(u32::from(c.v) * 8) as usize;
                            let (x0, x1, fx, dx) = sample_axis(x, c.h, self.hmax, valid_width);
                            let (y0, y1, fy, dy) = sample_axis(y, c.v, self.vmax, valid_height);
                            let p = |x: usize, y: usize| u32::from(samples[index][y * stride + x]);
                            let value = p(x0, y0) * (dx - fx) * (dy - fy)
                                + p(x1, y0) * fx * (dy - fy)
                                + p(x0, y1) * (dx - fx) * fy
                                + p(x1, y1) * fx * fy;
                            ((value + dx * dy / 2) / (dx * dy)) as i32
                        };
                        let (r, g, b) = if self.count == 1 {
                            let value = sample(0);
                            (value, value, value)
                        } else if self.adobe_rgb || self.components.map(|c| c.id) == *b"RGB" {
                            (sample(0), sample(1), sample(2))
                        } else {
                            let (y, cb, cr) = (sample(0), sample(1) - 128, sample(2) - 128);
                            (y + ((91881 * cr + 32768) >> 16),
                             y - ((22554 * cb + 46802 * cr + 32768) >> 16),
                             y + ((116130 * cb + 32768) >> 16))
                        };
                        *pixel = 0xff00_0000 | (r.clamp(0, 255) as u32) << 16
                            | (g.clamp(0, 255) as u32) << 8 | b.clamp(0, 255) as u32;
                    }
                    let (origin_x, origin_y, flip_x) = match orientation {
                        1 => (x0, y0 + row as u32, false),
                        2 => (u32::from(self.width) - x0 - width as u32, y0 + row as u32, true),
                        3 => (u32::from(self.width) - x0 - width as u32, u32::from(self.height) - 1 - y0 - row as u32, true),
                        4 => (x0, u32::from(self.height) - 1 - y0 - row as u32, false),
                        5 => (y0, x0 + row as u32, false),
                        6 => (u32::from(self.height) - y0 - height as u32, x0 + row as u32, true),
                        7 => (u32::from(self.height) - y0 - height as u32, u32::from(self.width) - 1 - x0 - row as u32, true),
                        8 => (y0, u32::from(self.width) - 1 - x0 - row as u32, false),
                        _ => return Err(Error::Invalid),
                    };
                    if flip_x { pixels[..fragment_width].reverse(); }
                    write(origin_x as u16, origin_y as u16, &pixels[..fragment_width]).map_err(Error::Canvas)?;
                }
                completed += 1;
                if self.restart != 0 && completed < total && completed % u32::from(self.restart) == 0 {
                    let marker = bits.marker()?;
                    if marker != 0xd0 + restart_id { return Err(Error::Invalid); }
                    restart_id = (restart_id + 1) & 7;
                    predictions = [0; 3];
                }
            }
        }
        let marker = bits.marker()?;
        if marker != 0xd9 { return Err(if marker == 0xda { Error::Unsupported } else { Error::Invalid }); }
        bits.reader.end()
    }
}

fn sample_axis(position: usize, factor: u8, maximum: u8, length: usize) -> (usize, usize, u32, u32) {
    let denominator = u32::from(maximum) * 2;
    let numerator = ((position as u32 * 2 + 1) * u32::from(factor)).saturating_sub(u32::from(maximum));
    let first = (numerator / denominator) as usize;
    if first >= length - 1 { return (length - 1, length - 1, 0, denominator); }
    (first, first + 1, numerator % denominator, denominator)
}

struct Bits<'a, I> {
    reader: &'a mut Reader<I>,
    byte: u8,
    remaining: u8,
}

impl<I: Input> Bits<'_, I> {
    fn bit<C>(&mut self) -> Result<u32, Error<I::Error, C>> {
        if self.remaining == 0 {
            self.byte = self.reader.byte()?;
            if self.byte == 0xff && self.reader.byte::<C>()? != 0 { return Err(Error::Invalid); }
            self.remaining = 8;
        }
        self.remaining -= 1;
        Ok(u32::from((self.byte >> self.remaining) & 1))
    }

    fn value<C>(&mut self, count: u8) -> Result<i32, Error<I::Error, C>> {
        if count == 0 { return Ok(0); }
        let mut value = 0u32;
        for _ in 0..count { value = (value << 1) | self.bit::<C>()?; }
        Ok(if value < 1 << (count - 1) { value as i32 + 1 - (1 << count) } else { value as i32 })
    }

    fn huffman<C>(&mut self, table: &Huffman) -> Result<u8, Error<I::Error, C>> {
        let (mut code, mut first, mut offset) = (0u32, 0u32, 0usize);
        for &count in &table.counts {
            code = (code << 1) | self.bit::<C>()?;
            let count = u32::from(count);
            if code >= first && code - first < count {
                return Ok(table.symbols[offset + (code - first) as usize]);
            }
            first = (first + count) << 1;
            offset += count as usize;
        }
        Err(Error::Invalid)
    }

    fn marker<C>(&mut self) -> Result<u8, Error<I::Error, C>> {
        let padding = (1u16 << self.remaining) - 1;
        if u16::from(self.byte) & padding != padding { return Err(Error::Invalid); }
        self.remaining = 0;
        if self.reader.byte::<C>()? != 0xff { return Err(Error::Invalid); }
        let mut value = self.reader.byte::<C>()?;
        while value == 0xff { value = self.reader.byte::<C>()?; }
        if value == 0 { return Err(Error::Invalid); }
        Ok(value)
    }
}

fn decode_block<I: Input, C>(
    bits: &mut Bits<'_, I>, dc: &Huffman, ac: &Huffman, quant: &[u16; 64], prediction: &mut i32,
) -> Result<[i32; 64], Error<I::Error, C>> {
    let mut result = [0i32; 64];
    let size = bits.huffman::<C>(dc)?;
    if size > 11 { return Err(Error::Invalid); }
    *prediction = prediction.checked_add(bits.value::<C>(size)?).ok_or(Error::Invalid)?;
    result[0] = prediction.checked_mul(i32::from(quant[0])).ok_or(Error::Invalid)?;
    let mut position = 1usize;
    while position < 64 {
        let value = bits.huffman::<C>(ac)?;
        let run = usize::from(value >> 4);
        let size = value & 15;
        if size == 0 {
            if run == 0 { break; }
            if run != 15 || position + 16 > 64 { return Err(Error::Invalid); }
            position += 16;
            continue;
        }
        if size > 10 { return Err(Error::Invalid); }
        position += run;
        if position >= 64 { return Err(Error::Invalid); }
        let index = ZIGZAG[position];
        result[index] = bits.value::<C>(size)? * i32::from(quant[index]);
        position += 1;
    }
    if result.iter().any(|value| value.unsigned_abs() > 1_048_576) { return Err(Error::Invalid); }
    Ok(result)
}

const BASIS: [[i32; 8]; 8] = [
    [11585, 16069, 15137, 13623, 11585, 9102, 6270, 3196],
    [11585, 13623, 6270, -3196, -11585, -16069, -15137, -9102],
    [11585, 9102, -6270, -16069, -11585, 3196, 15137, 13623],
    [11585, 3196, -15137, -9102, 11585, 13623, -6270, -16069],
    [11585, -3196, -15137, 9102, 11585, -13623, -6270, 16069],
    [11585, -9102, -6270, 16069, -11585, -3196, 15137, -13623],
    [11585, -13623, 6270, 3196, -11585, 16069, -15137, 9102],
    [11585, -16069, 15137, -13623, 11585, -9102, 6270, -3196],
];

fn idct(input: &[i32; 64], output: &mut [u8; 64]) {
    let mut horizontal = [[0i64; 8]; 8];
    for v in 0..8 {
        for x in 0..8 {
            for u in 0..8 { horizontal[v][x] += i64::from(input[v * 8 + u]) * i64::from(BASIS[x][u]); }
        }
    }
    for y in 0..8 {
        for x in 0..8 {
            let mut sum = 0i64;
            for v in 0..8 { sum += horizontal[v][x] * i64::from(BASIS[y][v]); }
            output[y * 8 + x] = (((sum + (1 << 29)) >> 30) + 128).clamp(0, 255) as u8;
        }
    }
}
