//! Optional platform JPEG decoder for native applications.

use std::sync::OnceLock;

pub type Decoder = fn(&[u8], &mut [u32], u32, u32) -> i32;
static DECODER: OnceLock<Decoder> = OnceLock::new();

pub fn register(decoder: Decoder) -> bool {
    DECODER.set(decoder).is_ok()
}

pub(crate) fn available() -> bool { DECODER.get().is_some() }

pub(crate) fn decode(bytes: &[u8], pixels: &mut [u32], width: u32, height: u32) -> i32 {
    DECODER.get().map_or(crate::native::UNSUPPORTED, |decoder| decoder(bytes, pixels, width, height))
}
