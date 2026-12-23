use hati_jpeg::{Decoder, Error, Input};

struct Bytes<'a> {
    data: &'a [u8],
    offset: usize,
    chunk: usize,
    fail_at: Option<usize>,
}

impl Input for Bytes<'_> {
    type Error = &'static str;

    fn read(&mut self, out: &mut [u8]) -> Result<usize, Self::Error> {
        if self.fail_at.is_some_and(|at| self.offset >= at) {
            return Err("read failed");
        }
        let length = out.len().min(self.chunk).min(self.data.len() - self.offset);
        out[..length].copy_from_slice(&self.data[self.offset..self.offset + length]);
        self.offset += length;
        Ok(length)
    }
}

fn input(data: &[u8], chunk: usize) -> Bytes<'_> {
    Bytes { data, offset: 0, chunk, fail_at: None }
}

const GRAY: &[u8] = include_bytes!("..\\..\\..\\..\\kolibri\\tests\\bilder\\jpg_grau.jpg");
const GRAY_REFERENCE: &[u8] = include_bytes!("..\\..\\..\\..\\kolibri\\tests\\bilder\\jpg_grau.rgba");
const COLOR: &[u8] = include_bytes!("..\\..\\..\\..\\kolibri\\tests\\bilder\\jpg_444.jpg");
const COLOR_REFERENCE: &[u8] = include_bytes!("..\\..\\..\\..\\kolibri\\tests\\bilder\\jpg_444.rgba");
const SUBSAMPLED: &[u8] = include_bytes!("..\\..\\..\\..\\kolibri\\tests\\bilder\\jpg_420.jpg");
const SUBSAMPLED_REFERENCE: &[u8] = include_bytes!("..\\..\\..\\..\\kolibri\\tests\\bilder\\jpg_420.rgba");
const PROGRESSIVE: &[u8] = include_bytes!("..\\..\\..\\..\\kolibri\\tests\\bilder\\jpg_prog_420.jpg");

fn decode(data: &[u8], chunk: usize, limit: usize) -> Result<(u16, u16, Vec<u32>), Error<&'static str, &'static str>> {
    let mut decoder = Decoder::new(input(data, chunk), limit, 10_000)?;
    let (width, height) = decoder.dimensions();
    let mut result = vec![0; usize::from(width) * usize::from(height)];
    decoder.decode(|x, y, pixels| {
        let start = usize::from(y) * usize::from(width) + usize::from(x);
        result[start..start + pixels.len()].copy_from_slice(pixels);
        Ok(())
    })?;
    Ok((width, height, result))
}

#[test]
fn decodes_streamed_baseline_against_pillow() {
    for (name, jpeg, expected, tolerance) in [
        ("gray", GRAY, GRAY_REFERENCE, 1.0),
        ("444", COLOR, COLOR_REFERENCE, 1.0),
        ("420", SUBSAMPLED, SUBSAMPLED_REFERENCE, 3.0),
    ] {
        for chunk in [1, 7, 1024] {
            let (w, h, pixels) = decode(jpeg, chunk, jpeg.len()).unwrap();
            assert_eq!((w, h), (37, 23), "{name}");
            let mut error = 0u64;
            for (pixel, reference) in pixels.iter().zip(expected[8..].chunks_exact(4)) {
                for (shift, channel) in [(16, reference[0]), (8, reference[1]), (0, reference[2])] {
                    error += i64::from((pixel >> shift) & 255).abs_diff(i64::from(channel));
                }
                assert_eq!(pixel >> 24, 255);
            }
            let mean = error as f64 / (pixels.len() * 3) as f64;
            assert!(mean < tolerance, "{name} mean error: {mean}");
        }
    }
}

#[test]
fn rejects_truncated_oversized_and_progressive_files() {
    for length in 0..GRAY.len() {
        assert!(decode(&GRAY[..length], 13, GRAY.len()).is_err(), "accepted prefix {length}");
    }
    assert_eq!(decode(GRAY, 17, GRAY.len() - 1), Err(Error::TooLarge));
    let mut extra = GRAY.to_vec();
    extra.push(0);
    assert_eq!(decode(&extra, 17, GRAY.len()), Err(Error::TooLarge));
    assert_eq!(decode(&extra, 17, extra.len()), decode(GRAY, 17, GRAY.len()));
    assert_eq!(decode(PROGRESSIVE, 17, PROGRESSIVE.len()), Err(Error::Unsupported));
    assert!(matches!(Decoder::new::<()>(input(COLOR, 17), COLOR.len(), 100), Err(Error::TooLarge)));
}

#[test]
fn drains_trailing_data_within_limit_and_propagates_late_errors() {
    let expected = decode(GRAY, 17, GRAY.len()).unwrap();
    let mut bytes = GRAY.to_vec();
    bytes.extend_from_slice(&[0x42; 2048]);
    for chunk in [1, 17, 1024] {
        assert_eq!(decode(&bytes, chunk, bytes.len()), Ok(expected.clone()));
        assert_eq!(decode(&bytes, chunk, bytes.len() - 1), Err(Error::TooLarge));
    }
    let mut source = input(&bytes, 1);
    source.fail_at = Some(GRAY.len() + 8);
    let mut decoder = Decoder::new::<()>(source, bytes.len(), 10_000).unwrap();
    assert_eq!(decoder.decode(|_, _, _| Ok::<(), ()>(())), Err(Error::Input("read failed")));
}

#[test]
fn propagates_input_and_canvas_errors() {
    let mut source = input(COLOR, 1);
    source.fail_at = Some(30);
    assert!(matches!(Decoder::new::<()>(source, COLOR.len(), 10_000), Err(Error::Input("read failed"))));
    let mut decoder = Decoder::new::<&str>(input(COLOR, 17), COLOR.len(), 10_000).unwrap();
    assert_eq!(decoder.decode(|_, _, _| Err("canvas failed")), Err(Error::Canvas("canvas failed")));
    assert_eq!(decoder.decode(|_, _, _| Ok::<(), &str>(())), Err(Error::Invalid));
    let mut source = input(COLOR, 1);
    source.fail_at = Some(COLOR.len() - 3);
    let mut decoder = Decoder::new::<()>(source, COLOR.len(), 10_000).unwrap();
    assert_eq!(decoder.decode(|_, _, _| Ok::<(), ()>(())), Err(Error::Input("read failed")));
}

#[test]
fn corrupted_input_never_panics() {
    for index in 0..COLOR.len() {
        let mut bytes = COLOR.to_vec();
        bytes[index] ^= 0x80;
        let _ = decode(&bytes, 23, bytes.len());
        if let Ok(mut decoder) = Decoder::new::<()>(input(&bytes, 23), bytes.len(), 10_000) {
            let _ = decoder.decode_scaled((3, 2), |_, _, _| Ok::<(), ()>(()));
        }
    }
}

#[test]
fn respects_gallery_stream_limits_at_the_exact_boundary() {
    for limit in [10 * 1024 * 1024, 32 * 1024 * 1024] {
        let mut bytes = Vec::with_capacity(limit);
        bytes.extend_from_slice(&GRAY[..2]);
        let mut remaining = limit - GRAY.len();
        while remaining != 0 {
            let mut size = remaining.min(65_537);
            if (1..=3).contains(&(remaining - size)) {
                size -= 4;
            }
            assert!(size >= 4);
            bytes.extend_from_slice(&[0xff, 0xe2]);
            bytes.extend_from_slice(&((size - 2) as u16).to_be_bytes());
            bytes.resize(bytes.len() + size - 4, 0);
            remaining -= size;
        }
        bytes.extend_from_slice(&GRAY[2..]);
        assert_eq!(bytes.len(), limit);
        assert!(decode(&bytes, 1024, limit).is_ok());
        assert_eq!(decode(&bytes, 1024, limit - 1), Err(Error::TooLarge));
    }
}

#[test]
fn decodes_and_checks_restart_markers() {
    let mut jpeg = vec![0xff, 0xd8, 0xff, 0xdb, 0, 67, 0];
    jpeg.extend_from_slice(&[1; 64]);
    jpeg.extend_from_slice(&[0xff, 0xc0, 0, 11, 8, 0, 8, 0, 16, 1, 1, 0x11, 0]);
    jpeg.extend_from_slice(&[0xff, 0xc4, 0, 38]);
    for table in [0, 0x10] {
        jpeg.extend_from_slice(&[table, 1]);
        jpeg.extend_from_slice(&[0; 15]);
        jpeg.push(0);
    }
    jpeg.extend_from_slice(&[0xff, 0xdd, 0, 4, 0, 1]);
    jpeg.extend_from_slice(&[0xff, 0xda, 0, 8, 1, 1, 0, 0, 63, 0]);
    jpeg.extend_from_slice(&[0x3f, 0xff, 0xd0, 0x3f, 0xff, 0xd9]);
    let (width, height, pixels) = decode(&jpeg, 1, jpeg.len()).unwrap();
    assert_eq!((width, height), (16, 8));
    assert!(pixels.iter().all(|&pixel| pixel == 0xff80_8080));
    let restart = jpeg.len() - 4;
    jpeg[restart] = 0xd1;
    assert_eq!(decode(&jpeg, 1, jpeg.len()), Err(Error::Invalid));
}

fn with_orientation(jpeg: &[u8], orientation: u16, little_endian: bool) -> Vec<u8> {
    let mut tiff = Vec::new();
    let u16_bytes = |value: u16| if little_endian { value.to_le_bytes() } else { value.to_be_bytes() };
    let u32_bytes = |value: u32| if little_endian { value.to_le_bytes() } else { value.to_be_bytes() };
    tiff.extend_from_slice(if little_endian { b"II" } else { b"MM" });
    tiff.extend_from_slice(&u16_bytes(42));
    tiff.extend_from_slice(&u32_bytes(8));
    tiff.extend_from_slice(&u16_bytes(1));
    tiff.extend_from_slice(&u16_bytes(0x0112));
    tiff.extend_from_slice(&u16_bytes(3));
    tiff.extend_from_slice(&u32_bytes(1));
    tiff.extend_from_slice(&u16_bytes(orientation));
    tiff.extend_from_slice(&[0, 0]);
    tiff.extend_from_slice(&u32_bytes(0));
    let mut result = Vec::new();
    result.extend_from_slice(&jpeg[..2]);
    result.extend_from_slice(&[0xff, 0xe1]);
    result.extend_from_slice(&((2 + 6 + tiff.len()) as u16).to_be_bytes());
    result.extend_from_slice(b"Exif\0\0");
    result.extend_from_slice(&tiff);
    result.extend_from_slice(&jpeg[2..]);
    result
}

#[test]
fn scaled_decode_matches_full_decode_for_every_orientation() {
    for jpeg in [GRAY, COLOR, SUBSAMPLED] {
        for orientation in 1..=8 {
            let bytes = with_orientation(jpeg, orientation, true);
            let (width, height, full) = decode(&bytes, 17, bytes.len()).unwrap();
            for output in [(1u16, 1u16), (7, 5), (19, 13), (50, 40)] {
                let mut decoder = Decoder::new::<()>(input(&bytes, 17), bytes.len(), 10_000).unwrap();
                let mut scaled = vec![0u32; usize::from(output.0) * usize::from(output.1)];
                decoder
                    .decode_scaled(output, |x, y, pixels| {
                        let map = |n: u32, dest: u16, src: u16| (n * u32::from(dest)).div_ceil(u32::from(src));
                        for yy in map(u32::from(y), output.1, height)..map(u32::from(y) + 1, output.1, height) {
                            for xx in map(u32::from(x), output.0, width)
                                ..map(u32::from(x) + pixels.len() as u32, output.0, width)
                            {
                                let sx = xx * u32::from(width) / u32::from(output.0) - u32::from(x);
                                scaled[(yy * u32::from(output.0) + xx) as usize] = pixels[sx as usize];
                            }
                        }
                        Ok::<(), ()>(())
                    })
                    .unwrap();
                let expected: Vec<_> = (0..u32::from(output.1))
                    .flat_map(|y| {
                        let full = &full;
                        (0..u32::from(output.0)).map(move |x| {
                            let sx = x * u32::from(width) / u32::from(output.0);
                            let sy = y * u32::from(height) / u32::from(output.1);
                            full[(sy * u32::from(width) + sx) as usize]
                        })
                    })
                    .collect();
                assert_eq!(scaled, expected, "orientation {orientation}, output {output:?}");
            }
        }
    }
}

#[test]
fn exif_orientations_transform_dimensions_and_pixels() {
    let (width, height, original) = decode(GRAY, 7, GRAY.len()).unwrap();
    let (w, h) = (usize::from(width), usize::from(height));
    for little_endian in [true, false] {
        for orientation in 1..=8 {
            let bytes = with_orientation(GRAY, orientation, little_endian);
            let (out_w, out_h, pixels) = decode(&bytes, 7, bytes.len()).unwrap();
            let expected_size = if orientation >= 5 { (h, w) } else { (w, h) };
            assert_eq!((usize::from(out_w), usize::from(out_h)), expected_size, "orientation {orientation}");
            for y in 0..h {
                for x in 0..w {
                    let (dx, dy) = match orientation {
                        1 => (x, y),
                        2 => (w - 1 - x, y),
                        3 => (w - 1 - x, h - 1 - y),
                        4 => (x, h - 1 - y),
                        5 => (y, x),
                        6 => (h - 1 - y, x),
                        7 => (h - 1 - y, w - 1 - x),
                        8 => (y, w - 1 - x),
                        _ => unreachable!(),
                    };
                    assert_eq!(
                        pixels[dy * expected_size.0 + dx],
                        original[y * w + x],
                        "orientation {orientation}, pixel {x},{y}"
                    );
                }
            }
        }
    }
}

#[test]
fn invalid_exif_orientation_is_rejected() {
    let bytes = with_orientation(GRAY, 9, true);
    assert!(matches!(decode(&bytes, 7, bytes.len()), Err(Error::Invalid)));
    let mut invalid_offset = with_orientation(GRAY, 6, true);
    invalid_offset[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(matches!(decode(&invalid_offset, 7, invalid_offset.len()), Err(Error::Invalid)));
    let mut invalid_kind = with_orientation(GRAY, 6, true);
    invalid_kind[24..26].copy_from_slice(&4u16.to_le_bytes());
    assert!(matches!(decode(&invalid_kind, 7, invalid_kind.len()), Err(Error::Invalid)));
}

#[test]
fn exif_after_frame_header_and_non_exif_app1_are_handled() {
    let image = with_orientation(GRAY, 6, true);
    let segment_size = usize::from(u16::from_be_bytes([image[4], image[5]])) + 2;
    let segment = &image[2..2 + segment_size];
    let scan = GRAY.windows(2).position(|bytes| bytes == [0xff, 0xda]).unwrap();
    let mut late = Vec::new();
    late.extend_from_slice(&GRAY[..scan]);
    late.extend_from_slice(segment);
    late.extend_from_slice(&GRAY[scan..]);
    let (width, height, _) = decode(&late, 7, late.len()).unwrap();
    assert_eq!((width, height), (23, 37));

    let mut xmp = Vec::new();
    xmp.extend_from_slice(&GRAY[..2]);
    xmp.extend_from_slice(&[0xff, 0xe1, 0, 7, b'x', b'm', b'p', 0, 0]);
    xmp.extend_from_slice(&GRAY[2..]);
    assert_eq!(decode(&xmp, 7, xmp.len()).unwrap(), decode(GRAY, 7, GRAY.len()).unwrap());
}

#[test]
fn malformed_exif_does_not_panic_and_read_errors_propagate() {
    let bytes = with_orientation(GRAY, 6, true);
    for index in 2..38 {
        let mut damaged = bytes.clone();
        damaged[index] ^= 0x80;
        let _ = decode(&damaged, 7, damaged.len());
    }
    let mut source = input(&bytes, 1);
    source.fail_at = Some(19);
    assert!(matches!(Decoder::new::<()>(source, bytes.len(), 10_000), Err(Error::Input("read failed"))));
}
