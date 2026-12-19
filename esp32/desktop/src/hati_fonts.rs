//! Bitmap fonts stored separately from the HATi firmware.

use kern::sys;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

const MAGIC: &[u8; 8] = b"HATIFNT1";
const MAX_FILE: u64 = 128 * 1024;
const ICONS: &str = include_str!("../daten/hati-icons.txt");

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
            icons: load("material-symbols-32.hbf", 32, 32, 0xe8fd) }
    }

    pub fn text(&self, x: i32, y: i32, value: &str, color: u32, scale: u32) {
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

    pub fn icon(&self, name: &str, x: i32, y: i32, color: u32) -> bool {
        let Some(font) = self.icons.as_ref() else { return false };
        let Some(code) = icon_code(name) else { return false };
        let Some(glyph) = font.glyph(code).or_else(|| font.glyph(0xe8fd)) else { return false };
        font.draw(glyph, x, y, color, 1);
        true
    }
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
}
