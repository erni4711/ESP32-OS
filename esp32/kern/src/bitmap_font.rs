//! Storage-loaded HATi bitmap fonts.

use crate::{datei, sys};

const LIMIT: usize = 1024 * 1024;
const INVALID: i32 = -33;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct GlyphInfo {
    pub advance: u32,
    pub width: u32,
    pub height: u32,
    pub x: i32,
    pub y: i32,
}

pub struct Font {
    data: Vec<u8>,
    count: usize,
    record_size: usize,
    proportional: bool,
    pub height: u16,
    pub size: u16,
}

impl Font {
    pub fn format(&self) -> u32 {
        if self.proportional { 2 } else { 1 }
    }

    pub(crate) fn file_size(path: &str) -> Result<usize, i32> {
        let mut info = [0; 40];
        let status = datei::info(path, &mut info);
        if status != datei::OK { return Err(-(status as i32)); }
        let size = u64::from_le_bytes(info[32..40].try_into().unwrap());
        if info[0] & 0x10 != 0 || size == 0 || size > LIMIT as u64 { return Err(INVALID); }
        Ok(size as usize)
    }

    /// Called in a kernel allocation section by the shared font cache.
    pub(crate) fn load(path: &str, expected_size: usize) -> Result<Self, i32> {
        let size = Self::file_size(path)?;
        if size != expected_size { return Err(INVALID); }
        if !sys::system_belegung_moeglich(size.saturating_add(1024)) { return Err(-30); }
        let mut data = Vec::new();
        data.try_reserve_exact(size).map_err(|_| -30)?;
        data.resize(size, 0);
        let (status, count) = datei::lesen(path, 0, &mut data);
        if status != datei::OK || count as usize != data.len() { return Err(-(datei::FS_FEHLER as i32)); }
        Self::parse(data)
    }

    pub(crate) fn byte_len(&self) -> usize {
        self.data.len()
    }

    pub(crate) fn parse(data: Vec<u8>) -> Result<Self, i32> {
        if data.len() < 16 || data.len() > LIMIT { return Err(INVALID); }
        let proportional = match &data[..8] {
            b"HATIFNT1" if data.len() <= 128 * 1024 => false,
            b"HATIFNT2" => true,
            _ => return Err(INVALID),
        };
        let size = u16::from_le_bytes([data[8], data[9]]);
        let height = u16::from_le_bytes([data[10], data[11]]);
        let count = u32::from_le_bytes(data[12..16].try_into().unwrap()) as usize;
        if size == 0 || (!proportional && size > 256) || height == 0 || height > 256 || count == 0 || count > 4096 {
            return Err(INVALID);
        }
        let record_size = if proportional { 20 } else { 4 + usize::from(size).div_ceil(8) * usize::from(height) };
        let base = 16 + count * record_size;
        if base > data.len() { return Err(INVALID); }
        let mut previous = None;
        let mut bitmap_offset = 0usize;
        for record in data[16..base].chunks_exact(record_size) {
            let code = u32::from_le_bytes(record[..4].try_into().unwrap());
            if char::from_u32(code).is_none() || previous.is_some_and(|p| code <= p) { return Err(INVALID); }
            if proportional {
                let offset = u32::from_le_bytes(record[4..8].try_into().unwrap()) as usize;
                let len = (usize::from(record[10]) * usize::from(record[11])).div_ceil(2);
                if offset != bitmap_offset || record[16..20] != [0; 4] { return Err(INVALID); }
                bitmap_offset = bitmap_offset.checked_add(len).ok_or(INVALID)?;
            }
            previous = Some(code);
        }
        if base.checked_add(bitmap_offset) != Some(data.len()) { return Err(INVALID); }
        let font = Self { data, count, record_size, proportional, height, size };
        if proportional && font.glyph('?').is_none() { return Err(INVALID); }
        Ok(font)
    }

    fn glyph(&self, character: char) -> Option<&[u8]> {
        let records = &self.data[16..16 + self.count * self.record_size];
        let (mut low, mut high) = (0, self.count);
        while low < high {
            let middle = (low + high) / 2;
            let start = middle * self.record_size;
            let code = u32::from_le_bytes(records[start..start + 4].try_into().unwrap());
            if code < character as u32 { low = middle + 1; } else { high = middle; }
        }
        let start = low * self.record_size;
        if low == self.count || u32::from_le_bytes(records[start..start + 4].try_into().unwrap()) != character as u32 {
            return None;
        }
        Some(&records[start..start + self.record_size])
    }

    fn glyph_or_fallback(&self, character: char) -> Result<&[u8], i32> {
        self.glyph(character)
            .or_else(|| if self.proportional { self.glyph('?') } else { None })
            .ok_or(-5)
    }

    fn advance(&self, record: &[u8]) -> i32 {
        if self.proportional { i32::from(u16::from_le_bytes([record[8], record[9]])) } else { i32::from(self.size) }
    }

    pub(crate) fn glyph_alpha(
        &self, character: char, output: Option<(&mut [u8], usize)>,
    ) -> Result<GlyphInfo, i32> {
        let record = self.glyph_or_fallback(character)?;
        let (width, height, x, y) = if self.proportional {
            (
                usize::from(record[10]), usize::from(record[11]),
                i32::from(i16::from_le_bytes([record[12], record[13]])),
                i32::from(i16::from_le_bytes([record[14], record[15]])),
            )
        } else {
            (usize::from(self.size), usize::from(self.height), 0, 0)
        };
        let info = GlyphInfo { advance: self.advance(record) as u32, width: width as u32, height: height as u32, x, y };
        if let Some((output, stride)) = output {
            let required = stride.checked_mul(height).ok_or(INVALID)?;
            if stride < width || output.len() < required { return Err(INVALID); }
            if self.proportional {
                let base = 16 + self.count * self.record_size;
                let offset = u32::from_le_bytes(record[4..8].try_into().unwrap()) as usize;
                let bitmap = &self.data[base + offset..];
                for row in 0..height {
                    for column in 0..width {
                        let pixel = row * width + column;
                        let byte = bitmap[pixel / 2];
                        output[row * stride + column] = if pixel % 2 == 0 { byte >> 4 } else { byte & 15 } * 17;
                    }
                }
            } else {
                let row_bytes = width.div_ceil(8);
                for row in 0..height {
                    for column in 0..width {
                        output[row * stride + column] = if record[4 + row * row_bytes + column / 8]
                            & (0x80 >> (column % 8)) != 0 { 255 } else { 0 };
                    }
                }
            }
        }
        Ok(info)
    }

    pub fn measure(&self, text: &str) -> Result<i32, i32> {
        let mut width = 0i32;
        for character in text.chars().take_while(|c| !matches!(c, '\n' | '\r')) {
            width = width.saturating_add(self.advance(self.glyph_or_fallback(character)?));
        }
        Ok(width)
    }

    pub fn draw(&self, mut x: i32, y: i32, text: &str, color: u32, clip: Option<(i32, i32, i32, i32)>) -> Result<i32, i32> {
        let width = self.measure(text)?;
        let base = 16 + self.count * self.record_size;
        for character in text.chars().take_while(|c| !matches!(c, '\n' | '\r')) {
            let record = self.glyph_or_fallback(character)?;
            if self.proportional {
                let offset = u32::from_le_bytes(record[4..8].try_into().unwrap()) as usize;
                let width = usize::from(record[10]);
                let height = usize::from(record[11]);
                let dx = i16::from_le_bytes([record[12], record[13]]) as i32;
                let dy = i16::from_le_bytes([record[14], record[15]]) as i32;
                let len = (width * height).div_ceil(2);
                let gx = x.saturating_add(dx);
                let gy = y.saturating_add(dy);
                if (-65536..=65536).contains(&gx) && (-65536..=65536).contains(&gy) {
                    sys::maske4(&self.data[base + offset..base + offset + len], gx, gy, width, height, color, clip);
                }
            } else if (-65536..=65536).contains(&x) {
                let glyph_width = usize::from(self.size);
                let row_bytes = glyph_width.div_ceil(8);
                for row in 0..usize::from(self.height) {
                    let gy = y.saturating_add(row as i32);
                    if !(-65536..=65536).contains(&gy) { continue; }
                    let mut mask = [0u8; 128];
                    for column in 0..glyph_width {
                        if record[4 + row * row_bytes + column / 8] & (0x80 >> (column % 8)) != 0 {
                            mask[column / 2] |= if column % 2 == 0 { 0xf0 } else { 0x0f };
                        }
                    }
                    sys::maske4(&mask[..glyph_width.div_ceil(2)], x, gy, glyph_width, 1, color, clip);
                }
            }
            x = x.saturating_add(self.advance(record));
        }
        Ok(width)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Vec<u8> {
        let mut data = b"HATIFNT2".to_vec();
        data.extend(16u16.to_le_bytes());
        data.extend(18u16.to_le_bytes());
        data.extend(1u32.to_le_bytes());
        data.extend(u32::from('?').to_le_bytes());
        data.extend(0u32.to_le_bytes());
        data.extend(6u16.to_le_bytes());
        data.extend([1, 1]);
        data.extend(0i16.to_le_bytes());
        data.extend(0i16.to_le_bytes());
        data.extend(0u32.to_le_bytes());
        data.push(0xf0);
        data
    }

    #[test]
    fn validates_bitmap_and_fallback() {
        let data = fixture();
        let font = Font::parse(data.clone()).unwrap();
        assert_eq!((font.size, font.height), (16, 18));
        assert!(font.glyph('?').is_some());
        assert!(font.glyph('x').is_none());
        assert!(Font::parse(data[..data.len() - 1].to_vec()).is_err());
        let mut missing = data.clone();
        missing[16..20].copy_from_slice(&u32::from('A').to_le_bytes());
        assert!(Font::parse(missing).is_err());
        let mut bad_offset = data;
        bad_offset[20] = 1;
        assert!(Font::parse(bad_offset).is_err());
        let mut pixels = [0; 2];
        let info = font.glyph_alpha('x', Some((&mut pixels, 2))).unwrap();
        assert_eq!(info, GlyphInfo { advance: 6, width: 1, height: 1, x: 0, y: 0 });
        assert_eq!(pixels, [255, 0]);
        assert_eq!(font.glyph_alpha('?', Some((&mut [], 1))), Err(INVALID));
    }

    #[test]
    fn legacy_icons_preserve_codes_and_detect_missing_glyphs() {
        let mut data = b"HATIFNT1".to_vec();
        data.extend(8u16.to_le_bytes());
        data.extend(2u16.to_le_bytes());
        data.extend(1u32.to_le_bytes());
        data.extend(0xe8fdu32.to_le_bytes());
        data.extend([0x81, 0x7e]);
        let font = Font::parse(data.clone()).unwrap();
        assert_eq!(font.measure("\u{e8fd}\u{e8fd}"), Ok(16));
        assert_eq!(font.measure("\u{e8fd}x"), Err(-5));
        let mut pixels = [0; 20];
        let info = font.glyph_alpha('\u{e8fd}', Some((&mut pixels, 10))).unwrap();
        assert_eq!((info.width, info.height, info.advance), (8, 2, 8));
        assert_eq!(&pixels[..10], &[255, 0, 0, 0, 0, 0, 0, 255, 0, 0]);
        assert_eq!(&pixels[10..], &[0, 255, 255, 255, 255, 255, 255, 0, 0, 0]);
        assert!(Font::parse(data[..data.len() - 1].to_vec()).is_err());
        data[8..10].copy_from_slice(&257u16.to_le_bytes());
        assert!(Font::parse(data).is_err());
    }

    #[test]
    fn proportional_glyph_alpha_preserves_offsets_and_odd_width_rows() {
        let mut data = fixture();
        data[24..26].copy_from_slice(&4u16.to_le_bytes());
        data[26..28].copy_from_slice(&[3, 2]);
        data[28..30].copy_from_slice(&(-2i16).to_le_bytes());
        data[30..32].copy_from_slice(&3i16.to_le_bytes());
        data.truncate(36);
        data.extend([0x12, 0x3f, 0x80]);
        let font = Font::parse(data).unwrap();
        let mut pixels = [0; 8];
        let info = font.glyph_alpha('?', Some((&mut pixels, 4))).unwrap();
        assert_eq!(info, GlyphInfo { advance: 4, width: 3, height: 2, x: -2, y: 3 });
        assert_eq!(pixels, [17, 34, 51, 0, 255, 136, 0, 0]);
        assert_eq!(font.glyph_alpha('?', Some((&mut pixels, 2))), Err(INVALID));
    }
}
