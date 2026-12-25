//! The P4's USB Serial/JTAG port (Guition).

use core::sync::atomic::{AtomicBool, Ordering};
use esp_idf_svc::sys::{self, EspError, esp};

/// Z21: the last write timed out (nobody reads). Until there is room again,
/// writes do not wait – otherwise every log line held the caller for up to
/// 20 ms, and the statistics every 2 s stalled the main loop ~150 ms.
static STUMM: AtomicBool = AtomicBool::new(false);

/// USB ignores the baud rate; the screenshot header names one only because
/// `bildschirmfoto.py` expects it.
pub const SCREENSHOT_BAUD: u32 = 115_200;

/// Install the driver with its ring buffer (once, at startup).
pub fn init() -> Result<(), EspError> {
    let mut cfg = sys::usb_serial_jtag_driver_config_t { tx_buffer_size: 8192, rx_buffer_size: 256 };
    // SAFETY: once at startup; the configuration is valid.
    esp!(unsafe { sys::usb_serial_jtag_driver_install(&mut cfg) })?;
    // ESP_LOG and printf go through the same driver.
    // SAFETY: the driver is installed.
    unsafe { sys::usb_serial_jtag_vfs_use_driver() };
    Ok(())
}

/// Copy `n` bytes from `buf` into the ring buffer without waiting: if it is
/// full (no PC is reading), they are dropped instead of stalling the system.
pub fn write(buf: *const u8, n: usize) {
    // In pieces of at most 4 KB, each waiting at most 20 ms: the driver takes
    // a write only whole, so a large one (log lines held back during a
    // screenshot, up to 16 KB) would otherwise be dropped completely even
    // with a PC reading (review of PR #3).
    // SAFETY: `buf` is valid for `n` bytes.
    let daten = unsafe { core::slice::from_raw_parts(buf, n) };
    // SAFETY: plain query (SOF frames from a host seen recently).
    let host = unsafe { sys::usb_serial_jtag_is_connected() };
    let warten = if host && !STUMM.load(Ordering::Relaxed) { 20 } else { 0 };
    for stueck in daten.chunks(4096) {
        // SAFETY: valid piece; the driver copies it.
        let w = unsafe { sys::usb_serial_jtag_write_bytes(stueck.as_ptr().cast(), stueck.len() as _, warten) };
        if w <= 0 {
            STUMM.store(true, Ordering::Relaxed);
            return; // nobody reads: drop the rest instead of stalling
        }
    }
    STUMM.store(false, Ordering::Relaxed);
}

/// Wait briefly until everything has been sent.
pub fn flush() {
    if STUMM.load(Ordering::Relaxed) {
        return;
    }
    // SAFETY: the driver is installed.
    unsafe { sys::usb_serial_jtag_wait_tx_done(10) };
}

/// Send everything; `false` if nobody reads for 1 s.
fn send_all(mut rest: &[u8]) -> bool {
    while !rest.is_empty() {
        // SAFETY: valid buffer; the driver is installed.
        let n = unsafe { sys::usb_serial_jtag_write_bytes(rest.as_ptr().cast(), rest.len() as _, 1000) };
        if n <= 0 {
            return false;
        }
        rest = &rest[n as usize..];
    }
    true
}

/// Send image data with its marker and checksum.
pub fn send_image(data: &[u8]) {
    // SAFETY: the driver is installed.
    unsafe {
        sys::usb_serial_jtag_wait_tx_done(1000);
        sys::vTaskDelay(300);
    }
    let sum = data.iter().fold(0u32, |s, &b| s.wrapping_add(b as u32));
    if !(send_all(b"BILDDATA") && data.chunks(2048).all(send_all) && send_all(&sum.to_le_bytes())) {
        log::warn!("screenshot aborted: nobody is reading");
    }
    // SAFETY: as above.
    unsafe {
        sys::usb_serial_jtag_wait_tx_done(5000);
        sys::vTaskDelay(300);
    }
}
