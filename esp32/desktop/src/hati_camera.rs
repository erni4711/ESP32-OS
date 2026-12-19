//! Bounded camera snapshots for the HATi dashboard.

pub const MAX_CAMERAS: usize = 4;
const MAX_PIXELS: u64 = 320 * 180;
const DECODE_BUDGET: u64 = 768 * 1024;

#[derive(Debug)]
pub struct Frame {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,
}

pub fn decode(bytes: &[u8]) -> Result<Frame, String> {
    if bytes.is_empty() || bytes.len() > kern::abruf::MAX_HATI_IMAGE_BYTES {
        return Err("Invalid camera image size".into());
    }
    if kern::sys::programm_speicher_frei().is_some_and(|free| free < DECODE_BUDGET as usize + 128 * 1024)
        || kern::sys::programm_speicher_groesster_block().is_some_and(|block| block < DECODE_BUDGET as usize)
    {
        return Err("Not enough memory for camera image".into());
    }
    let image = kolibri::dekoder::verkleinert(
        |offset, output| {
            let Ok(offset) = usize::try_from(offset) else { return 0 };
            let Some(input) = bytes.get(offset..) else { return 0 };
            let count = input.len().min(output.len());
            output[..count].copy_from_slice(&input[..count]);
            count
        },
        MAX_PIXELS,
        DECODE_BUDGET,
    ).map_err(|error| format!("Camera image decoding failed: {error:?}"))?.bild;
    let count = (image.w as usize).checked_mul(image.h as usize).ok_or("Camera image too large")?;
    if count == 0 || count != image.px.len() || count as u64 > MAX_PIXELS {
        return Err("Invalid camera image dimensions".into());
    }
    let mut pixels = Vec::new();
    pixels.try_reserve_exact(count * 2).map_err(|_| "Not enough memory for camera pixels")?;
    for pixel in image.px {
        pixels.extend_from_slice(&kern::grafik::zu565(pixel).to_le_bytes());
    }
    Ok(Frame { width: image.w as usize, height: image.h as usize, pixels })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_bounded_jpeg_and_rejects_bad_input() {
        let jpeg = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
            .join("kolibri").join("tests").join("bilder").join("jpg_420.jpg");
        let frame = decode(&std::fs::read(jpeg).unwrap()).unwrap();
        assert!(frame.width > 0 && frame.height > 0);
        assert_eq!(frame.pixels.len(), frame.width * frame.height * 2);
        assert!(decode(b"not an image").is_err());
        assert!(decode(&vec![0; kern::abruf::MAX_HATI_IMAGE_BYTES + 1]).is_err());
    }
}
