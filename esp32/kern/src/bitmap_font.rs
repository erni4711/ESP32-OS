//! Storage-loaded HATi bitmap fonts.

use crate::{datei, sys};
use core::ops::{Deref, DerefMut};
use core::ptr::NonNull;

const LIMIT: usize = 1024 * 1024;
const INVALID: i32 = -33;

enum FontData {
    Process { pointer: NonNull<u8>, len: usize },
    #[cfg(test)]
    Test(Vec<u8>),
}

impl Deref for FontData {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        match self {
            Self::Process { pointer, len } => unsafe { core::slice::from_raw_parts(pointer.as_ptr(), *len) },
            #[cfg(test)]
            Self::Test(data) => data,
        }
    }
}

impl DerefMut for FontData {
    fn deref_mut(&mut self) -> &mut [u8] {
        match self {
            Self::Process { pointer, len } => unsafe { core::slice::from_raw_parts_mut(pointer.as_ptr(), *len) },
            #[cfg(test)]
            Self::Test(data) => data,
        }
    }
}

impl Drop for FontData {
    fn drop(&mut self) {
        match self {
            Self::Process { pointer, .. } => {
                if !unsafe { sys::speicher_frei(pointer.as_ptr()) } {
                    sys::debug_text("Native app: could not free font data");
                }
            }
            #[cfg(test)]
            Self::Test(_) => {}
        }
    }
}

pub struct Font {
    data: FontData,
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

    pub fn load(path: &str) -> Result<Self, i32> {
        let mut info = [0; 40];
        let status = datei::info(path, &mut info);
        if status != datei::OK { return Err(-(status as i32)); }
        let size = u64::from_le_bytes(info[32..40].try_into().unwrap());
        if info[0] & 0x10 != 0 || size == 0 || size > LIMIT as u64 { return Err(INVALID); }
        let pointer = NonNull::new(sys::speicher_holen(size as usize)).ok_or(-30)?;
        unsafe { pointer.as_ptr().write_bytes(0, size as usize) };
        let mut data = FontData::Process { pointer, len: size as usize };
        let (status, count) = datei::lesen(path, 0, &mut data);
        if status != datei::OK || count as usize != data.len() { return Err(-(datei::FS_FEHLER as i32)); }
        Self::parse_data(data)
    }

    #[cfg(test)]
    fn parse(data: Vec<u8>) -> Result<Self, i32> {
        Self::parse_data(FontData::Test(data))
    }

    fn parse_data(data: FontData) -> Result<Self, i32> {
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
        assert!(Font::parse(data[..data.len() - 1].to_vec()).is_err());
        data[8..10].copy_from_slice(&257u16.to_le_bytes());
        assert!(Font::parse(data).is_err());
    }
}
