//! Screenshots of the displayed frame buffer over the serial line, for
//! development (build with `KONSOLE_BILDER=10,25`: seconds after startup).
//! The PC side is `bildschirmfoto.py`.
//!
//! Protocol: the header `BILD <no> <width> <height> <baud> <flipped>` at
//! 115200 baud, then `BILDDATA`, the pixels (RGB565, little endian, panel in
//! portrait) and a 32-bit sum of all bytes (over UART at `baud`, see
//! [`crate::serial`]). Other log output is muted meanwhile.

use crate::board::{LCD_H, LCD_W};
use crate::display::FB_BYTES;
use crate::serial::{SCREENSHOT_BAUD, send_image};
use esp_idf_svc::sys;

/// Summe der Zeit, die Fotos die Hauptschleife angehalten haben (ms; 32
/// Bit – RISC-V-32 hat keine 64-Bit-Atomics).
static PAUSE_MS: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// Bisherige Fotopausen in µs: die Uhr des Autopiloten zählt sie nicht mit
/// (Dauertest 27.11.: nach einem Foto von ~7 s mitten in einem Schritt
/// feuerten die aufgestauten Tipps des Schritts kurz hintereinander, bevor
/// das Programmfenster da war – der Schritt ging daneben).
pub fn pause_us() -> u64 {
    u64::from(PAUSE_MS.load(core::sync::atomic::Ordering::Relaxed)) * 1000
}

/// Send the frame buffer `fb` (blocks for a few seconds).
pub fn senden(fb: *const u16, nummer: u32, gedreht: bool) {
    let beginn = crate::hw::now_us();
    log::info!("BILD {nummer} {LCD_W} {LCD_H} {SCREENSHOT_BAUD} {}", gedreht as u8);
    crate::hw::log_leise();
    // SAFETY: `fb` is a whole frame buffer that the PPA is not writing to (it
    // is on screen). The PPA wrote it by DMA, so drop stale cache lines.
    let data = unsafe {
        sys::esp_cache_msync(fb as *mut _, FB_BYTES, crate::hw::CACHE_MSYNC_DIR_M2C as _);
        core::slice::from_raw_parts(fb as *const u8, FB_BYTES)
    };
    send_image(data);
    // gepufferte Logzeilen hinaus (1.0.7), Pause für die Autopilot-Uhr
    crate::hw::log_laut();
    PAUSE_MS.fetch_add(((crate::hw::now_us() - beginn).max(0) / 1000) as u32, core::sync::atomic::Ordering::Relaxed);
    log::info!("BILD {nummer} gesendet");
}
