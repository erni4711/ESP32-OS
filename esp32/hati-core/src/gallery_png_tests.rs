extern crate std;

use super::*;
use crate::gallery_gif::{CanvasError, Rect, ScaledCanvas};
use alloc::{vec, vec::Vec};

struct ShortInput<'a> {
    data: &'a [u8],
    chunk: usize,
}

impl Input for ShortInput<'_> {
    type Error = ();
    fn read(&mut self, output: &mut [u8]) -> Result<usize, ()> {
        let count = self.data.len().min(output.len()).min(self.chunk);
        output[..count].copy_from_slice(&self.data[..count]);
        self.data = &self.data[count..];
        Ok(count)
    }
}

#[test]
fn decodes_png_fixtures_with_interlace_transparency_and_short_reads() {
    let fixtures: &[(&[u8], &[u8])] = &[
        (include_bytes!("../../kolibri/tests/bilder/png_1bit.png"), include_bytes!("../../kolibri/tests/bilder/png_1bit.rgba")),
        (include_bytes!("../../kolibri/tests/bilder/png_adam7.png"), include_bytes!("../../kolibri/tests/bilder/png_adam7.rgba")),
        (include_bytes!("../../kolibri/tests/bilder/png_l8.png"), include_bytes!("../../kolibri/tests/bilder/png_l8.rgba")),
        (include_bytes!("../../kolibri/tests/bilder/png_l16.png"), include_bytes!("../../kolibri/tests/bilder/png_l16.rgba")),
        (include_bytes!("../../kolibri/tests/bilder/png_pal_trns.png"), include_bytes!("../../kolibri/tests/bilder/png_pal_trns.rgba")),
        (include_bytes!("../../kolibri/tests/bilder/png_rgb8.png"), include_bytes!("../../kolibri/tests/bilder/png_rgb8.rgba")),
        (include_bytes!("../../kolibri/tests/bilder/png_rgba8.png"), include_bytes!("../../kolibri/tests/bilder/png_rgba8.rgba")),
        (include_bytes!("../../kolibri/tests/bilder/png_rgba16.png"), include_bytes!("../../kolibri/tests/bilder/png_rgba16.rgba")),
    ];
    for &(image, expected) in fixtures {
        for chunk in [1, 7, 1024] {
            let mut decoder = Decoder::new::<CanvasError>(ShortInput { data: image, chunk }).unwrap();
            let (width, height) = decoder.dimensions();
            assert_eq!(u32::from(width), u32::from_le_bytes(expected[..4].try_into().unwrap()));
            assert_eq!(u32::from(height), u32::from_le_bytes(expected[4..8].try_into().unwrap()));
            let mut output = vec![0; usize::from(width) * usize::from(height)];
            let mut backup = [];
            let mut canvas = ScaledCanvas::new((width, height), (width, height), &mut output, &mut backup).unwrap();
            decoder.decode(&mut canvas).unwrap();
            for (actual, rgba) in canvas.pixels().iter().zip(expected[8..].chunks_exact(4)) {
                let expected = u32::from(rgba[3]) << 24 | u32::from(rgba[0]) << 16 | u32::from(rgba[1]) << 8 | u32::from(rgba[2]);
                if actual >> 24 != 0 || expected >> 24 != 0 { assert_eq!(*actual, expected); }
            }
        }
    }
}

#[test]
fn rejects_corruption_and_truncation() {
    let image = include_bytes!("../../kolibri/tests/bilder/png_rgb8.png");
    for cut in [1, image.len() / 2, image.len() - 1] {
        let mut canvas = RejectCanvas;
        let result = Decoder::new::<CanvasError>(ShortInput { data: &image[..cut], chunk: 7 })
            .and_then(|mut decoder| decoder.decode(&mut canvas));
        assert!(result.is_err());
    }
    let mut image = image.to_vec();
    image[29] ^= 1;
    assert!(Decoder::new::<CanvasError>(ShortInput { data: &image, chunk: 7 }).is_err());
}

#[test]
fn rejects_trailing_data_and_invalid_palette_transparency_order() {
    let mut image = include_bytes!("../../kolibri/tests/bilder/png_rgb8.png").to_vec();
    image.push(0);
    let mut decoder = Decoder::new::<CanvasError>(ShortInput { data: &image, chunk: 7 }).unwrap();
    assert_eq!(decoder.decode(&mut RejectCanvas), Err(Error::Invalid));

    let mut indexed = b"\x89PNG\r\n\x1a\n".to_vec();
    push_chunk(&mut indexed, b"IHDR", &[0, 0, 0, 1, 0, 0, 0, 1, 8, 3, 0, 0, 0]);
    push_chunk(&mut indexed, b"PLTE", &[0, 0, 0]);
    push_chunk(&mut indexed, b"tRNS", &[]);
    let mut decoder = Decoder::new::<CanvasError>(ShortInput { data: &indexed, chunk: 7 }).unwrap();
    assert_eq!(decoder.decode(&mut RejectCanvas), Err(Error::Invalid));

    let mut rgb = b"\x89PNG\r\n\x1a\n".to_vec();
    push_chunk(&mut rgb, b"IHDR", &[0, 0, 0, 1, 0, 0, 0, 1, 8, 2, 0, 0, 0]);
    push_chunk(&mut rgb, b"tRNS", &[0, 0, 0, 0, 0, 0]);
    push_chunk(&mut rgb, b"PLTE", &[0, 0, 0]);
    let mut decoder = Decoder::new::<CanvasError>(ShortInput { data: &rgb, chunk: 7 }).unwrap();
    assert_eq!(decoder.decode(&mut RejectCanvas), Err(Error::Invalid));
}

#[test]
fn accepts_the_exact_file_limit_and_rejects_one_more_byte() {
    let original = include_bytes!("../../kolibri/tests/bilder/png_rgb8.png");
    let iend = original.len() - 12;
    let mut image = original[..iend].to_vec();
    let padding = vec![0; MAX_IMAGE_BYTES - original.len() - 12];
    push_chunk(&mut image, b"paDd", &padding);
    image.extend_from_slice(&original[iend..]);
    assert_eq!(image.len(), MAX_IMAGE_BYTES);
    let mut decoder = Decoder::new::<CanvasError>(ShortInput { data: &image, chunk: 1024 }).unwrap();
    assert_eq!(decoder.decode(&mut RejectCanvas), Ok(()));
    image.push(0);
    let mut decoder = Decoder::new::<CanvasError>(ShortInput { data: &image, chunk: 1024 }).unwrap();
    assert_eq!(decoder.decode(&mut RejectCanvas), Err(Error::TooLarge));
}

#[test]
fn decodes_large_image_across_many_idat_chunks_and_ring_wraps() {
    let input = include_bytes!("../../kolibri/tests/gross/bild.png");
    let mut image = input[..8].to_vec();
    let mut offset = 8;
    while offset < input.len() {
        let length = u32::from_be_bytes(input[offset..offset + 4].try_into().unwrap()) as usize;
        let kind = &input[offset + 4..offset + 8];
        let data = &input[offset + 8..offset + 8 + length];
        if kind == b"IDAT" {
            for part in data.chunks(23) { push_chunk(&mut image, kind, part); }
        } else {
            push_chunk(&mut image, kind, data);
        }
        offset += length + 12;
    }
    let mut decoder = Decoder::new::<CanvasError>(ShortInput { data: &image, chunk: 7 }).unwrap();
    assert_eq!(decoder.dimensions(), (1600, 1200));
    let mut output = vec![0; 100 * 75];
    let mut canvas = ScaledCanvas::new((1600, 1200), (100, 75), &mut output, &mut []).unwrap();
    decoder.decode(&mut canvas).unwrap();
    assert_eq!(canvas.pixels()[0], 0xffff_ffff);
    assert_eq!(canvas.pixels()[1], 0xff02_0001);
    assert_eq!(canvas.pixels()[100], 0xffff_ffff);
    assert_eq!(canvas.pixels()[37 * 100 + 50], 0xff7f_7d7e);
    assert_eq!(canvas.pixels()[74 * 100 + 99], 0xfffc_fbfc);
}

#[test]
fn decodes_grayscale_transparency_and_rejects_bad_zlib_checksum() {
    let mut image = b"\x89PNG\r\n\x1a\n".to_vec();
    push_chunk(&mut image, b"IHDR", &[0, 0, 0, 2, 0, 0, 0, 1, 8, 0, 0, 0, 0]);
    push_chunk(&mut image, b"tRNS", &[0, 7]);
    let raw = [0u8, 7, 42];
    let mut zlib = vec![0x78, 0x01, 0x01, 3, 0, 0xfc, 0xff];
    zlib.extend_from_slice(&raw);
    let (a, b) = raw.iter().fold((1u32, 0u32), |(a, b), byte| {
        let a = (a + u32::from(*byte)) % 65521;
        (a, (b + a) % 65521)
    });
    zlib.extend_from_slice(&(b << 16 | a).to_be_bytes());
    push_chunk(&mut image, b"IDAT", &zlib);
    push_chunk(&mut image, b"IEND", &[]);
    let mut decoder = Decoder::new::<CanvasError>(ShortInput { data: &image, chunk: 1 }).unwrap();
    let mut output = [0; 2];
    let mut canvas = ScaledCanvas::new((2, 1), (2, 1), &mut output, &mut []).unwrap();
    decoder.decode(&mut canvas).unwrap();
    assert_eq!(canvas.pixels(), &[0x0007_0707, 0xff2a_2a2a]);

    zlib[10] ^= 1;
    let mut corrupt = b"\x89PNG\r\n\x1a\n".to_vec();
    push_chunk(&mut corrupt, b"IHDR", &[0, 0, 0, 2, 0, 0, 0, 1, 8, 0, 0, 0, 0]);
    push_chunk(&mut corrupt, b"IDAT", &zlib);
    push_chunk(&mut corrupt, b"IEND", &[]);
    let mut decoder = Decoder::new::<CanvasError>(ShortInput { data: &corrupt, chunk: 1 }).unwrap();
    assert_eq!(decoder.decode(&mut RejectCanvas), Err(Error::Invalid));
}

#[test]
fn malformed_compressed_data_never_panics() {
    let original = include_bytes!("../../kolibri/tests/bilder/png_rgba8.png");
    let mut offset = 8;
    while &original[offset + 4..offset + 8] != b"IDAT" {
        offset += 12 + u32::from_be_bytes(original[offset..offset + 4].try_into().unwrap()) as usize;
    }
    let length = u32::from_be_bytes(original[offset..offset + 4].try_into().unwrap()) as usize;
    let mut seed = 0x9e37_79b9u32;
    for _ in 0..500 {
        let mut image = original.to_vec();
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let position = offset + 8 + seed as usize % length;
        image[position] ^= (seed >> 24) as u8 | 1;
        let checksum = !crc(crc(0xffff_ffff, b"IDAT"), &image[offset + 8..offset + 8 + length]);
        image[offset + 8 + length..offset + 12 + length].copy_from_slice(&checksum.to_be_bytes());
        let result = std::panic::catch_unwind(|| {
            if let Ok(mut decoder) = Decoder::new::<CanvasError>(ShortInput { data: &image, chunk: 3 }) {
                let _ = decoder.decode(&mut RejectCanvas);
            }
        });
        assert!(result.is_ok());
    }
}

fn push_chunk(output: &mut Vec<u8>, kind: &[u8], data: &[u8]) {
    output.extend_from_slice(&(data.len() as u32).to_be_bytes());
    output.extend_from_slice(kind);
    output.extend_from_slice(data);
    output.extend_from_slice(&(!crc(crc(0xffff_ffff, kind), data)).to_be_bytes());
}

struct RejectCanvas;
impl Canvas for RejectCanvas {
    type Error = CanvasError;
    fn initialize(&mut self, _: u16, _: u16, _: Option<u32>) -> Result<(), Self::Error> { Ok(()) }
    fn fill(&mut self, _: Rect, _: Option<u32>) -> Result<(), Self::Error> { Ok(()) }
    fn save(&mut self, _: Rect) -> Result<(), Self::Error> { Ok(()) }
    fn restore(&mut self, _: Rect) -> Result<(), Self::Error> { Ok(()) }
    fn write(&mut self, _: u16, _: u16, _: &[u32]) -> Result<(), Self::Error> { Ok(()) }
}
