//! Bitmap fonts stored separately from the HATi firmware.

use kern::sys;
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

const MAGIC: &[u8; 8] = b"HATIFNT1";
const MAX_FILE: u64 = 128 * 1024;
const ICONS: &str = include_str!("../daten/hati-icons.txt");
const NATIVE_LIMIT: usize = 1024 * 1024;
pub const NATIVE_SIZES: [u32; 14] = [12, 14, 16, 20, 24, 28, 32, 40, 48, 56, 64, 72, 80, 96];

struct NativeFont {
    height: i32,
    count: usize,
    data: Vec<u8>,
}

#[derive(Clone, Copy)]
struct NativeGlyph {
    advance: i32,
    width: usize,
    height: usize,
    x: i32,
    y: i32,
    start: usize,
    len: usize,
}

impl NativeFont {
    fn load(path: &Path, size: u32) -> io::Result<Self> {
        let mut data = Vec::new();
        File::open(path)?.take(NATIVE_LIMIT as u64 + 1).read_to_end(&mut data)?;
        let invalid = || io::Error::new(io::ErrorKind::InvalidData, "invalid HATi Inter font");
        if data.len() < 16 || data.len() > NATIVE_LIMIT || &data[..8] != b"HATIFNT2" {
            return Err(invalid());
        }
        let u16_at = |n| u16::from_le_bytes([data[n], data[n + 1]]);
        let u32_at = |n| u32::from_le_bytes(data[n..n + 4].try_into().expect("checked header"));
        let height = i32::from(u16_at(10));
        let count = u32_at(12) as usize;
        if u32::from(u16_at(8)) != size || height == 0 || height > 256 || count == 0 || count > 4096 {
            return Err(invalid());
        }
        let base = 16 + count * 20;
        if base > data.len() { return Err(invalid()); }
        let mut previous = None;
        let mut bitmap_offset = 0usize;
        for record in data[16..base].chunks_exact(20) {
            let code = u32::from_le_bytes(record[..4].try_into().expect("record"));
            let offset = u32::from_le_bytes(record[4..8].try_into().expect("record")) as usize;
            let len = (usize::from(record[10]) * usize::from(record[11])).div_ceil(2);
            if char::from_u32(code).is_none() || previous.is_some_and(|p| code <= p)
                || offset != bitmap_offset || record[16..20] != [0; 4] {
                return Err(invalid());
            }
            bitmap_offset = bitmap_offset.checked_add(len).ok_or_else(invalid)?;
            previous = Some(code);
        }
        if base.checked_add(bitmap_offset) != Some(data.len()) { return Err(invalid()); }
        let font = Self { height, count, data };
        if font.glyph('?').is_none() { return Err(invalid()); }
        Ok(font)
    }

    fn glyph(&self, character: char) -> Option<NativeGlyph> {
        let records = &self.data[16..16 + self.count * 20];
        let (mut low, mut high) = (0, self.count);
        while low < high {
            let middle = (low + high) / 2;
            let start = middle * 20;
            let code = u32::from_le_bytes(records[start..start + 4].try_into().expect("validated record"));
            if code < character as u32 { low = middle + 1; } else { high = middle; }
        }
        if low == self.count { return None; }
        let index = low;
        let record = &records[index * 20..(index + 1) * 20];
        if u32::from_le_bytes(record[..4].try_into().expect("validated record")) != character as u32 {
            return None;
        }
        let width = usize::from(record[10]);
        let height = usize::from(record[11]);
        Some(NativeGlyph {
            advance: i32::from(u16::from_le_bytes([record[8], record[9]])),
            width,
            height,
            x: i32::from(i16::from_le_bytes([record[12], record[13]])),
            y: i32::from(i16::from_le_bytes([record[14], record[15]])),
            start: 16 + self.count * 20 + u32::from_le_bytes(record[4..8].try_into().expect("record")) as usize,
            len: (width * height).div_ceil(2),
        })
    }

    fn glyph_or_fallback(&self, character: char) -> NativeGlyph {
        self.glyph(character).or_else(|| self.glyph('?')).expect("validated fallback")
    }

    fn width(&self, value: &str) -> i32 {
        value.chars().take_while(|c| !matches!(c, '\n' | '\r'))
            .map(|c| self.glyph_or_fallback(c).advance).sum()
    }
}

struct NativeCache {
    directory: PathBuf,
    fonts: Vec<(u32, NativeFont)>,
    unavailable: BTreeSet<u32>,
}

impl NativeCache {
    fn with_font<R>(&mut self, size: u32, f: impl FnOnce(Option<&NativeFont>) -> R) -> R {
        if !self.fonts.iter().any(|(s, _)| *s == size) && !self.unavailable.contains(&size) {
            let path = self.directory.join(format!("inter-{size}.hbf"));
            if let Ok(metadata) = path.metadata() {
                let incoming = metadata.len();
                if incoming <= NATIVE_LIMIT as u64 {
                    while self.fonts.iter().map(|(_, f)| f.data.len()).sum::<usize>() as u64 + incoming > NATIVE_LIMIT as u64 {
                        self.fonts.remove(0);
                    }
                }
            }
            match NativeFont::load(&path, size) {
                Ok(font) => {
                    while self.fonts.iter().map(|(_, f)| f.data.len()).sum::<usize>() + font.data.len() > NATIVE_LIMIT {
                        self.fonts.remove(0);
                    }
                    self.fonts.push((size, font));
                }
                Err(error) => {
                    sys::debug_text(&format!("HATi: cannot load {}: {error}", path.display()));
                    self.unavailable.insert(size);
                }
            }
        }
        if let Some(index) = self.fonts.iter().position(|(s, _)| *s == size) {
            let entry = self.fonts.remove(index);
            self.fonts.push(entry);
            f(self.fonts.last().map(|(_, font)| font))
        } else {
            f(None)
        }
    }
}

struct BitmapFont {
    width: usize,
    height: usize,
    record_size: usize,
    data: Vec<u8>,
}

impl BitmapFont {
    fn load(path: &Path, width: usize, height: usize) -> io::Result<Self> {
        let file = File::open(path)?;
        let mut data = Vec::new();
        file.take(MAX_FILE + 1).read_to_end(&mut data)?;
        let invalid = || io::Error::new(io::ErrorKind::InvalidData, "invalid HATi bitmap font");
        if data.len() < 16 || data.len() as u64 > MAX_FILE || &data[..8] != MAGIC {
            return Err(invalid());
        }
        let actual_width = u16::from_le_bytes([data[8], data[9]]) as usize;
        let actual_height = u16::from_le_bytes([data[10], data[11]]) as usize;
        let count = u32::from_le_bytes([data[12], data[13], data[14], data[15]]) as usize;
        if actual_width != width || actual_height != height || count == 0 || count > 4096 {
            return Err(invalid());
        }
        let record_size = 4 + width.div_ceil(8) * height;
        if count.checked_mul(record_size).and_then(|n| n.checked_add(16)) != Some(data.len()) {
            return Err(invalid());
        }
        let mut previous = None;
        for record in data[16..].chunks_exact(record_size) {
            let code = u32::from_le_bytes([record[0], record[1], record[2], record[3]]);
            if char::from_u32(code).is_none() || previous.is_some_and(|p| code <= p) {
                return Err(invalid());
            }
            previous = Some(code);
        }
        Ok(Self { width, height, record_size, data })
    }

    fn glyph(&self, code: u32) -> Option<&[u8]> {
        let records = &self.data[16..];
        let count = records.len() / self.record_size;
        let (mut low, mut high) = (0, count);
        while low < high {
            let middle = low + (high - low) / 2;
            let offset = middle * self.record_size;
            let current = u32::from_le_bytes(records[offset..offset + 4].try_into().expect("validated record"));
            if current < code { low = middle + 1 } else { high = middle }
        }
        if low == count {
            return None;
        }
        let offset = low * self.record_size;
        if u32::from_le_bytes(records[offset..offset + 4].try_into().expect("validated record")) != code {
            return None;
        }
        let index = low;
        let start = index * self.record_size + 4;
        Some(&records[start..start + self.record_size - 4])
    }

    fn draw(&self, glyph: &[u8], x: i32, y: i32, color: u32, scale: u32) {
        self.runs(glyph, x, y, scale, |px, py, width, height| {
            if px >= 0 && py >= 0 {
                sys::rechteck((px as u32) << 16 | width, (py as u32) << 16 | height, color);
            }
        });
    }

    fn runs(&self, glyph: &[u8], x: i32, y: i32, scale: u32, mut emit: impl FnMut(i32, i32, u32, u32)) {
        let row_bytes = self.width.div_ceil(8);
        let s = scale as i32;
        for row in 0..self.height {
            let mut column = 0;
            while column < self.width {
                let bit = |column: usize| glyph[row * row_bytes + column / 8] & (0x80 >> (column % 8)) != 0;
                if !bit(column) {
                    column += 1;
                    continue;
                }
                let start = column;
                while column < self.width && bit(column) {
                    column += 1;
                }
                emit(x + start as i32 * s, y + row as i32 * s, (column - start) as u32 * scale, scale);
            }
        }
    }
}

pub(crate) struct Fonts {
    text: Option<BitmapFont>,
    icons: Option<BitmapFont>,
    native: RefCell<NativeCache>,
    clip: Cell<Option<(i32, i32, i32, i32)>>,
}

impl Fonts {
    pub fn load(directory: &Path) -> Self {
        let load = |name, width, height, required| {
            let path = directory.join(name);
            let result = BitmapFont::load(&path, width, height).and_then(|font| {
                if font.glyph(required).is_some() {
                    Ok(font)
                } else {
                    Err(io::Error::new(io::ErrorKind::InvalidData, "required fallback glyph missing"))
                }
            });
            match result {
                Ok(font) => Some(font),
                Err(error) => {
                    sys::debug_text(&format!("HATi: cannot load {}: {error}", path.display()));
                    None
                }
            }
        };
        Self { text: load("roboto-mono-16.hbf", 8, 16, u32::from('?')),
            icons: load("material-symbols-32.hbf", 32, 32, 0xe8fd),
            native: RefCell::new(NativeCache { directory: directory.to_owned(), fonts: Vec::new(), unavailable: BTreeSet::new() }),
            clip: Cell::new(None) }
    }

    pub fn set_clip(&self, clip: Option<(i32, i32, i32, i32)>) {
        self.clip.set(clip);
    }

    pub fn text(&self, x: i32, y: i32, value: &str, color: u32, scale: u32) {
        self.text_size(x, y, value, color, Self::scale_size(scale));
    }

    pub fn scale_size(scale: u32) -> u32 {
        match scale { 0 | 1 => 14, 2 => 28, 3 => 48, 4 => 64, 5 => 80, _ => 96 }
    }

    pub fn selected_size(requested: i64, fallback: u32) -> u32 {
        NATIVE_SIZES.iter().copied().rev().find(|&size| size >= 20 && i64::from(size) <= requested).unwrap_or(fallback)
    }

    fn fallback_scale(size: u32) -> u32 {
        ((size + 4) / 16).clamp(1, 6)
    }

    pub fn width(&self, value: &str, size: u32) -> i32 {
        self.native.borrow_mut().with_font(size, |font| font.map_or_else(
            || value.chars().take_while(|c| !matches!(c, '\n' | '\r')).count() as i32 * 8 * Self::fallback_scale(size) as i32,
            |font| font.width(value)))
    }

    pub fn height(&self, size: u32) -> i32 {
        self.native.borrow_mut().with_font(size, |font| font.map_or(16 * Self::fallback_scale(size) as i32, |font| font.height))
    }

    pub fn fit(&self, value: &str, size: u32, width: i32) -> String {
        let mut result = String::new();
        for character in value.chars().take_while(|c| !matches!(c, '\n' | '\r')).take(256) {
            result.push(character);
            if self.width(&result, size) > width.max(0) {
                result.pop();
                break;
            }
        }
        result
    }

    pub fn text_size(&self, x: i32, y: i32, value: &str, color: u32, size: u32) {
        let drawn = self.native.borrow_mut().with_font(size, |font| {
            let Some(font) = font else { return false };
            let mut x = x;
            for character in value.chars().take_while(|c| !matches!(c, '\n' | '\r')) {
                let glyph = font.glyph_or_fallback(character);
                sys::maske4(&font.data[glyph.start..glyph.start + glyph.len], x + glyph.x, y + glyph.y, glyph.width, glyph.height, color, self.clip.get());
                x += glyph.advance;
            }
            true
        });
        if drawn { return; }
        self.legacy_text(x, y, value, color, Self::fallback_scale(size));
    }

    fn legacy_text(&self, x: i32, y: i32, value: &str, color: u32, scale: u32) {
        let scale = scale.clamp(1, 8);
        if self.text.is_none() {
            sys::text((x as u32) << 16 | y as u32, 0x3000_0000 | (scale - 1) << 24 | color,
                value.as_bytes(), value.chars().count() as u32, 0);
            return;
        }
        for (index, character) in value.chars().enumerate() {
            let x = x + index as i32 * 8 * scale as i32;
            if let Some((font, glyph)) = self.text.as_ref().and_then(|font| font.glyph(character as u32).map(|g| (font, g))) {
                font.draw(glyph, x, y, color, scale);
            } else {
                let mut bytes = [0; 4];
                let text = character.encode_utf8(&mut bytes);
                sys::text((x as u32) << 16 | y as u32, 0x3000_0000 | (scale - 1) << 24 | color,
                    text.as_bytes(), 1, 0);
            }
        }
    }

    pub fn icon(&self, name: &str, x: i32, y: i32, color: u32, small: bool) -> bool {
        let Some(font) = self.icons.as_ref() else { return false };
        let Some(code) = icon_code(name) else { return false };
        let Some(glyph) = font.glyph(code).or_else(|| font.glyph(0xe8fd)) else { return false };
        if small {
            let mask = half_size_icon(glyph);
            sys::maske4(&mask, x, y, 16, 16, color, self.clip.get());
        } else {
            font.draw(glyph, x, y, color, 1);
        }
        true
    }

    #[cfg(test)]
    pub fn test_fonts() -> Self {
        let mut fonts = Vec::new();
        for size in [12, 14, 20, 28, 40] {
            let mut data = b"HATIFNT2".to_vec();
            data.extend((size as u16).to_le_bytes());
            data.extend((size as u16).to_le_bytes());
            data.extend(5u32.to_le_bytes());
            for (index, (ch, advance)) in [(' ', 3), ('.', 2), ('?', 5), ('W', 10), ('i', 3)].into_iter().enumerate() {
                data.extend((ch as u32).to_le_bytes());
                data.extend((index as u32).to_le_bytes());
                data.extend((advance as u16).to_le_bytes());
                data.extend([1, 1]);
                data.extend(0i16.to_le_bytes());
                data.extend(0i16.to_le_bytes());
                data.extend(0u32.to_le_bytes());
            }
            data.extend([0xf0; 5]);
            fonts.push((size, NativeFont { height: size as i32, count: 5, data }));
        }
        Self {
            text: None,
            icons: None,
            native: RefCell::new(NativeCache {
                directory: PathBuf::new(),
                fonts,
                unavailable: NATIVE_SIZES.into_iter().filter(|size| ![12, 14, 20, 28, 40].contains(size)).collect(),
            }),
            clip: Cell::new(None),
        }
    }
}

fn half_size_icon(glyph: &[u8]) -> [u8; 128] {
    let mut mask = [0; 128];
    for y in 0..16 {
        for x in 0..16 {
            let mut covered = 0u8;
            for dy in 0..2 {
                for dx in 0..2 {
                    let sx = x * 2 + dx;
                    let sy = y * 2 + dy;
                    covered += u8::from(glyph[sy * 4 + sx / 8] & (0x80 >> (sx % 8)) != 0);
                }
            }
            let alpha = (covered * 15 + 2) / 4;
            let i = y * 16 + x;
            mask[i / 2] |= if i % 2 == 0 { alpha << 4 } else { alpha };
        }
    }
    mask
}

fn icon_code(name: &str) -> Option<u32> {
    let name = name.trim().to_ascii_lowercase();
    let name = name.strip_prefix("mdi:").or_else(|| name.strip_prefix("mdi-")).unwrap_or(&name).trim();
    if matches!(name, "" | "-" | "none" | "null" | "no" | "off") {
        return None;
    }
    ICONS.lines().filter_map(|line| {
        let mut fields = line.split_whitespace();
        Some((fields.next()?, fields.next()?))
    }).find(|(key, _)| *key == name)
        .and_then(|(_, code)| u32::from_str_radix(code, 16).ok())
        .or(Some(0xe8fd))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_configured_icons_and_disables_explicit_none() {
        assert_eq!(icon_code(" MDI:home "), Some(0xe9b2));
        assert_eq!(icon_code("mdi-chair-rolling"), Some(0xefed));
        assert_eq!(icon_code("mdi:cctv"), Some(0xefea));
        assert_eq!(icon_code("mdi:hoop-house"), Some(0xe587));
        assert_eq!(icon_code("mdi:radiator"), Some(0xf16a));
        assert_eq!(icon_code("mdi:string-lights"), Some(0xe28b));
        assert_eq!(icon_code("mdi:weather-partly-cloudy"), Some(0xf172));
        assert_eq!(icon_code("mdi:none"), None);
        assert_eq!(icon_code("unknown-icon"), Some(0xe8fd));
        for name in [
            "animation-outline", "bed", "cog", "flash", "lightbulb", "party-popper",
            "power-socket-eu", "thermometer", "thermostat", "television", "video",
            "window-shutter",
        ] {
            assert_ne!(icon_code(name), Some(0xe8fd), "{name}");
        }
    }

    #[test]
    fn small_icons_preserve_coverage_and_antialias_edges() {
        let mut glyph = [0u8; 128];
        glyph[0] = 0b1101_0000;
        glyph[4] = 0b1100_0000;
        let mask = half_size_icon(&glyph);
        assert_eq!(mask[0], 0xf4);
        assert!(mask[1..].iter().all(|&b| b == 0));
    }

    #[test]
    fn rejects_invalid_and_unsorted_fonts() {
        let path = std::env::temp_dir().join(format!("hati-font-test-{}", std::process::id()));
        let mut data = b"HATIFNT1\x08\x00\x10\x00\x02\x00\x00\x00".to_vec();
        for code in [66u32, 65] {
            data.extend(code.to_le_bytes());
            data.extend([0; 16]);
        }

        std::fs::write(&path, &data).unwrap();
        assert!(BitmapFont::load(&path, 8, 16).is_err());
        data[16..20].copy_from_slice(&64u32.to_le_bytes());
        std::fs::write(&path, &data).unwrap();
        let font = BitmapFont::load(&path, 8, 16).unwrap();
        assert!(font.glyph(64).is_some());
        assert!(font.glyph(66).is_none());
        let mut bitmap = [0; 16];
        bitmap[0] = 0b0110_0010;
        bitmap[1] = 0b1000_0000;
        let mut runs = Vec::new();
        font.runs(&bitmap, 10, 20, 2, |x, y, w, h| runs.push((x, y, w, h)));
        assert_eq!(runs, [(12, 20, 4, 2), (22, 20, 2, 2), (10, 22, 2, 2)]);
        data.pop();
        std::fs::write(&path, &data).unwrap();
        assert!(BitmapFont::load(&path, 8, 16).is_err());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn native_fonts_validate_and_measure_proportional_glyphs() {
        let fonts = Fonts::test_fonts();
        let data = fonts.native.borrow().fonts[1].1.data.clone();
        let path = std::env::temp_dir().join(format!("hati-native-font-test-{}", std::process::id()));
        std::fs::write(&path, &data).unwrap();
        let font = NativeFont::load(&path, 14).unwrap();
        assert_eq!(font.width("Wi"), 13);
        assert_eq!(font.width("🙂"), 5);
        assert_eq!(fonts.fit("WiW", 14, 13), "Wi");
        assert_eq!(fonts.height(20), 20);
        assert_eq!(fonts.width("Wi", 16), 16);
        assert_eq!(fonts.height(16), 16);
        let mut corrupt = data;
        corrupt[20] = 100;
        std::fs::write(&path, corrupt).unwrap();
        assert!(NativeFont::load(&path, 14).is_err());
        std::fs::remove_file(path).unwrap();
    }
}
