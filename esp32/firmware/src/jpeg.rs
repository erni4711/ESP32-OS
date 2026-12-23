//! Hardware-JPEG (P2) für `kolibri::dekoder`: JPEG-Einheit des ESP32-P4 über
//! `komponenten/esp32os/jpeg.c`. Die Einheit liefert YUV444 (bzw. grau); die
//! Umrechnung nach RGB geschieht hier mit vollem JFIF-Bereich (die DMA2D-
//! Farbumrechnung rechnet mit TV-Bereich und übersättigt die Farben).
//! Progressive JPEGs kann die Einheit nicht (Treiber: nur Baseline) →
//! `None`, der Dekoder nimmt dann die Software.
//! Native Apps verwenden RGB565-Hardwareausgabe mit anschliessender Skalierung.

use core::ffi::c_void;
use kolibri::dekoder::Rgba;

unsafe extern "C" {
    fn esp32os_jpeg_dekodieren(
        daten: *const u8,
        laenge: u32,
        ziel: *mut c_void,
        fertig: extern "C" fn(*mut c_void, *const u8, u32, u32, u32, u32),
    ) -> i32;
    fn esp32os_jpeg_dekodieren_rgb565(
        daten: *const u8,
        laenge: u32,
        ziel: *mut c_void,
        fertig: extern "C" fn(*mut c_void, *const u8, u32, u32, u32, u32),
    ) -> i32;
}

/// ESP-IDF-Codes, mit denen der Treiber progressive JPEGs ablehnt.
pub const NICHT_GEFUNDEN: i32 = 0x105;
pub const NICHT_UNTERSTUETZT: i32 = 0x106;

/// Lage von Y, Cb, Cr im gepackten YUV444-Pixel der JPEG-Einheit (am Board
/// gemessen, siehe `testbilder`: beste Übereinstimmung mit der Software).
pub const YUV_LAGE: [usize; 3] = [2, 1, 0];

/// YCbCr (JFIF, voller Bereich) → 0xFFRRGGBB.
pub fn ycbcr(y: u8, cb: u8, cr: u8) -> u32 {
    let (y, cb, cr) = (i32::from(y) << 16, i32::from(cb) - 128, i32::from(cr) - 128);
    let k = |v: i32| ((v + (1 << 15)) >> 16).clamp(0, 255) as u32;
    let r = k(y + 91_881 * cr);
    let g = k(y - 22_554 * cb - 46_802 * cr);
    let b = k(y + 116_130 * cb);
    0xFF00_0000 | r << 16 | g << 8 | b
}

struct Ziel {
    bild: Option<Rgba>,
    lage: [usize; 3],
}

extern "C" fn fertig(ziel: *mut c_void, px: *const u8, w: u32, h: u32, zb: u32, bpp: u32) {
    // SAFETY: `ziel` zeigt auf das `Ziel` des Aufrufers (gleicher Faden);
    // `px` hat zb × h × bpp Bytes (jpeg.c, Zeilen auf MCUs aufgerundet).
    let z = unsafe { &mut *(ziel as *mut Ziel) };
    let quelle = unsafe { core::slice::from_raw_parts(px, (zb * h * bpp) as usize) };
    let mut v: Vec<u32> = Vec::new();
    // Speicher knapp → kein Absturz, sondern „nicht dekodiert“
    if v.try_reserve_exact((w * h) as usize).is_err() {
        return;
    }
    let [iy, iu, iv] = z.lage;
    for y in 0..h {
        let zeile = &quelle[(y * zb * bpp) as usize..((y * zb + w) * bpp) as usize];
        if bpp == 1 {
            v.extend(zeile.iter().map(|&g| 0xFF00_0000 | u32::from(g) * 0x01_0101));
        } else {
            v.extend(zeile.chunks_exact(3).map(|p| ycbcr(p[iy], p[iu], p[iv])));
        }
    }
    z.bild = Some(Rgba { w, h, px: v, delay: 0 });
}

/// Dekodieren mit gegebener YUV-Lage: (Bild, Fehlercode, µs).
pub fn dekodieren_lage(d: &[u8], lage: [usize; 3]) -> (Option<Rgba>, i32, i64) {
    let mut z = Ziel { bild: None, lage };
    let t0 = crate::hw::now_us();
    // SAFETY: Puffer gültig während des Aufrufs; `fertig` schreibt in `z`.
    let r = unsafe { esp32os_jpeg_dekodieren(d.as_ptr(), d.len() as u32, (&raw mut z).cast(), fertig) };
    (if r == 0 { z.bild } else { None }, r, crate::hw::now_us() - t0)
}

/// Dekodieren mit Fehlercode (Nachweis/Messung).
pub fn dekodieren_mit_code(d: &[u8]) -> (Option<Rgba>, i32, i64) {
    dekodieren_lage(d, YUV_LAGE)
}

/// Haken für `kolibri::dekoder::jpeg_hw_setzen`.
pub fn dekodieren(d: &[u8]) -> Option<Rgba> {
    let (b, r, us) = dekodieren_mit_code(d);
    match &b {
        Some(b) => log::info!("JPEG HW: {}x{} in {:.1} ms", b.w, b.h, us as f32 / 1000.0),
        None if r == NICHT_UNTERSTUETZT || r == NICHT_GEFUNDEN => log::info!("JPEG HW: kein Baseline-JPEG (progressiv?) → Software"),
        None => log::warn!("JPEG HW: Fehler {r:#x} → Software"),
    }
    b
}

struct NativeZiel<'a> {
    pixels: &'a mut [u32],
    width: u32,
    height: u32,
    source: (u32, u32),
    completed: bool,
}

extern "C" fn native_fertig(ziel: *mut c_void, px: *const u8, w: u32, h: u32, stride: u32, bpp: u32) {
    // SAFETY: the decoder invokes this callback synchronously with a live target.
    let target = unsafe { &mut *ziel.cast::<NativeZiel<'_>>() };
    if px.is_null() || (w, h) != target.source || stride < w || !matches!(bpp, 1 | 2)
        || target.width == 0 || target.height == 0
        || (target.width as usize).checked_mul(target.height as usize) != Some(target.pixels.len())
    {
        return;
    }
    let Some(length) = (stride as usize).checked_mul(h as usize).and_then(|n| n.checked_mul(bpp as usize)) else {
        return;
    };
    // SAFETY: the JPEG driver supplies `stride * h * bpp` readable bytes.
    let source = unsafe { core::slice::from_raw_parts(px, length) };
    for y in 0..target.height {
        let sy = u64::from(y) * u64::from(h) / u64::from(target.height);
        for x in 0..target.width {
            let sx = u64::from(x) * u64::from(w) / u64::from(target.width);
            let offset = (sy as usize * stride as usize + sx as usize) * bpp as usize;
            let pixel = if bpp == 1 {
                0xff00_0000 | u32::from(source[offset]) * 0x01_0101
            } else {
                let packed = u32::from(u16::from_le_bytes([source[offset], source[offset + 1]]));
                let r = (packed >> 11) & 31;
                let g = (packed >> 5) & 63;
                let b = packed & 31;
                0xff00_0000 | ((r << 3 | r >> 2) << 16)
                    | ((g << 2 | g >> 4) << 8) | (b << 3 | b >> 2)
            };
            target.pixels[(y * target.width + x) as usize] = pixel;
        }
    }
    target.completed = true;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_rgb565_scales_padded_rows_and_preserves_channel_order() {
        let mut source = [0xa5; 32];
        for (row, colors) in [[0xf800_u16, 0x07e0, 0x001f], [0xffff, 0x8410, 0x0000]].iter().enumerate() {
            for (x, color) in colors.iter().enumerate() {
                source[row * 16 + x * 2..row * 16 + x * 2 + 2].copy_from_slice(&color.to_le_bytes());
            }
        }
        let mut pixels = [0; 8];
        let mut target = NativeZiel { pixels: &mut pixels, width: 4, height: 2, source: (3, 2), completed: false };
        native_fertig((&raw mut target).cast(), source.as_ptr(), 3, 2, 8, 2);
        assert!(target.completed);
        assert_eq!(pixels, [
            0xffff0000, 0xffff0000, 0xff00ff00, 0xff0000ff,
            0xffffffff, 0xffffffff, 0xff848284, 0xff000000,
        ]);
        let mut smaller = [0; 2];
        let mut target = NativeZiel { pixels: &mut smaller, width: 2, height: 1, source: (3, 2), completed: false };
        native_fertig((&raw mut target).cast(), source.as_ptr(), 3, 2, 8, 2);
        assert!(target.completed);
        assert_eq!(smaller, [0xffff0000, 0xff00ff00]);
    }

    #[test]
    fn native_gray_output_still_works_and_invalid_callbacks_do_not_publish() {
        let source = [20, 200, 99, 99];
        let mut pixels = [0; 2];
        let mut target = NativeZiel { pixels: &mut pixels, width: 2, height: 1, source: (2, 1), completed: false };
        native_fertig((&raw mut target).cast(), source.as_ptr(), 2, 1, 4, 3);
        assert!(!target.completed);
        assert_eq!(target.pixels, &[0, 0]);
        native_fertig((&raw mut target).cast(), source.as_ptr(), 2, 1, 1, 1);
        assert!(!target.completed);
        native_fertig((&raw mut target).cast(), source.as_ptr(), 2, 1, 4, 1);
        assert!(target.completed);
        assert_eq!(pixels, [0xff141414, 0xffc8c8c8]);
    }
}

/// Decode baseline JPEG directly into the native app's scaled image buffer.
pub fn native_dekodieren(bytes: &[u8], pixels: &mut [u32], width: u32, height: u32) -> i32 {
    if kolibri::dekoder::format(bytes) != Some(kolibri::dekoder::Format::Jpeg)
        || kolibri::dekoder::jpeg_ausrichtung(bytes) != 1
    {
        return kern::native::UNSUPPORTED;
    }
    let Some((w, h)) = kolibri::dekoder::masse(bytes) else { return kern::native::UNSUPPORTED };
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > 1920 * 1088 {
        return kern::native::UNSUPPORTED;
    }
    let padded_w = (w as usize + 15) & !15;
    let padded_h = (h as usize + 15) & !15;
    let Some(required) = padded_w.checked_mul(padded_h)
        .and_then(|n| n.checked_mul(2))
        .and_then(|n| n.checked_add(bytes.len()))
        .and_then(|n| n.checked_add(512 * 1024 + 128))
    else { return kern::native::UNSUPPORTED };
    // The driver allocates a DMA input copy and a padded RGB565 output in PSRAM.
    let free = unsafe { esp_idf_svc::sys::heap_caps_get_free_size(esp_idf_svc::sys::MALLOC_CAP_SPIRAM) };
    if free < required {
        log::warn!("Native JPEG hardware decode: insufficient PSRAM reserve");
        return -30;
    }
    let mut target = NativeZiel { pixels, width, height, source: (w, h), completed: false };
    // SAFETY: both buffers and target stay valid until the synchronous callback returns.
    let result = unsafe {
        esp32os_jpeg_dekodieren_rgb565(bytes.as_ptr(), bytes.len() as u32, (&raw mut target).cast(), native_fertig)
    };
    if result == 0 && target.completed { 0 }
    else if result == NICHT_GEFUNDEN || result == NICHT_UNTERSTUETZT { kern::native::UNSUPPORTED }
    else {
        log::warn!("Native JPEG hardware decode failed: {result:#x}");
        -9
    }
}
