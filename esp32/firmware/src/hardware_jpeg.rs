use std::ptr::NonNull;

const EXIF_BYTES: usize = 36;

#[cfg(target_os = "espidf")]
unsafe extern "C" {
    fn esp32os_jpeg_kodieren_rgb565(
        pixels: *const u8,
        width: u32,
        height: u32,
        quality: u8,
        output: *mut *mut u8,
        length: *mut u32,
    ) -> i32;
    fn esp32os_jpeg_ausgabe_frei(output: *mut core::ffi::c_void);
}

pub struct Image {
    bytes: Vec<u8>,
}

impl Image {
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

pub fn scanout(quality: u8) -> Result<Option<Image>, String> {
    #[cfg(not(target_os = "espidf"))]
    {
        let _ = quality;
        return Ok(None);
    }
    #[cfg(target_os = "espidf")]
    {
        let Some((info, snapshot)) = kern::native_scanout::snapshot_frame()? else {
            return Ok(None);
        };
        let pixels = snapshot.pixel();
        let expected = info
            .physical_width
            .checked_mul(info.physical_height)
            .ok_or_else(|| "scanout dimensions overflow".to_string())? as usize;
        if pixels.len() != expected {
            return Err("scanout buffer dimensions do not match".into());
        }
        let mut output = core::ptr::null_mut();
        let mut length = 0;
        let status = unsafe {
            esp32os_jpeg_kodieren_rgb565(
                pixels.as_ptr().cast(),
                info.physical_width,
                info.physical_height,
                quality,
                &mut output,
                &mut length,
            )
        };
        if status != 0 {
            return Err(format!("hardware JPEG encode failed ({status})"));
        }
        let output = NonNull::new(output).ok_or_else(|| "hardware JPEG returned no output".to_string())?;
        let raw = unsafe { core::slice::from_raw_parts(output.as_ptr(), length as usize) };
        let result = add_orientation(raw, if snapshot.flip() { 8 } else { 6 });
        unsafe {
            esp32os_jpeg_ausgabe_frei(output.as_ptr().cast());
        }
        result.map(|bytes| Some(Image { bytes }))
    }
}

fn add_orientation(jpeg: &[u8], orientation: u8) -> Result<Vec<u8>, String> {
    if jpeg.len() < 2 || jpeg[..2] != [0xff, 0xd8] {
        return Err("hardware JPEG has no SOI marker".into());
    }
    let mut output = Vec::new();
    output
        .try_reserve_exact(jpeg.len() + EXIF_BYTES)
        .map_err(|_| "hardware JPEG orientation allocation failed".to_string())?;
    output.extend_from_slice(&jpeg[..2]);
    output.extend_from_slice(&[
        0xff,
        0xe1,
        0x00,
        0x22,
        b'E',
        b'x',
        b'i',
        b'f',
        0,
        0,
        b'I',
        b'I',
        0x2a,
        0,
        0x08,
        0,
        0,
        0,
        0x01,
        0,
        0x12,
        0x01,
        0x03,
        0,
        0x01,
        0,
        0,
        0,
        orientation,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
    ]);
    output.extend_from_slice(&jpeg[2..]);
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exif_orientation_follows_soi_and_preserves_jpeg() {
        let jpeg = [0xff, 0xd8, 0xff, 0xd9];
        let oriented = add_orientation(&jpeg, 6).unwrap();
        assert_eq!(&oriented[..2], &[0xff, 0xd8]);
        assert_eq!(&oriented[2..4], &[0xff, 0xe1]);
        assert_eq!(&oriented[30..32], &[6, 0]);
        assert_eq!(&oriented[38..], &[0xff, 0xd9]);
    }

    #[test]
    fn invalid_encoder_output_is_rejected() {
        assert!(add_orientation(b"no", 6).is_err());
    }
}
