//! Waveshare ESP32-P4-WIFI6-Touch-LCD-4.3, P4 rev3.x.
//! Pins, timings and ST7701 registers from waveshare/waveshare_boards 0.3.9,
//! boards/esp32_p4_wifi6_touch_lcd_4_3 (Waveshare, Apache-2.0).

use crate::hw::zeroed;
use esp_idf_svc::sys::{self, EspError, esp};

// Upstream OTA images are for other panels and P4 revisions.
pub const UPDATE_REPO: Option<&str> = None;
pub const DATEI_PRAEFIX: &str = "ws43-rev3-";
pub const BOOT_COLOR: u32 = 0;
pub const TOUCH_INT: Option<i32> = None;
pub const TOUCH_INT_CANDIDATE: i32 = 2;
pub const PA_EN: i32 = 53;
pub const BATTERY: Option<super::BatterySense> = None;
pub const LORA: Option<super::LoraPins> = None;
pub const LCD_W: usize = 480;
pub const LCD_H: usize = 800;
pub const LCD_RST: i32 = 27;
pub const LCD_BACKLIGHT: i32 = 26;
pub const DSI_LANE_MBPS: u32 = 500;
pub const DPI_CLOCK_MHZ: f32 = 30.0;
pub const DPI_PLL_TEILER: Option<u32> = None;
pub const DPI_SPIEL: Option<(u32, u32)> = None;
pub const HSYNC_PULSE: u32 = 12;
pub const HSYNC_BACK: u32 = 42;
pub const HSYNC_FRONT: u32 = 42;
pub const VSYNC_PULSE: u32 = 8;
pub const VSYNC_BACK: u32 = 2;
pub const VSYNC_FRONT: u32 = 60;

const fn command(cmd: i32, bytes: &'static [u8], delay_ms: u32) -> sys::st7701_lcd_init_cmd_t {
    sys::st7701_lcd_init_cmd_t { cmd, data: bytes.as_ptr().cast(), data_bytes: bytes.len(), delay_ms }
}

struct Commands([sys::st7701_lcd_init_cmd_t; 39]);
// SAFETY: every pointer refers to immutable static data.
unsafe impl Sync for Commands {}
static START: Commands = Commands([
    command(0xFF, &[0x77, 0x01, 0x00, 0x00, 0x13], 0),
    command(0xEF, &[0x08], 0),
    command(0xFF, &[0x77, 0x01, 0x00, 0x00, 0x10], 0),
    command(0xC0, &[0x63, 0x00], 0),
    command(0xC1, &[0x0D, 0x02], 0),
    command(0xC2, &[0x17, 0x08], 0),
    command(0xCC, &[0x10], 0),
    command(0xB0, &[0x40, 0xC9, 0x94, 0x0E, 0x10, 0x05, 0x0B, 0x09, 0x08, 0x26, 0x04, 0x52, 0x10, 0x69, 0x6B, 0x69], 0),
    command(0xB1, &[0x40, 0xD2, 0x98, 0x0C, 0x92, 0x07, 0x09, 0x08, 0x07, 0x25, 0x02, 0x0E, 0x0C, 0x6E, 0x78, 0x55], 0),
    command(0xFF, &[0x77, 0x01, 0x00, 0x00, 0x11], 0),
    command(0xB0, &[0x5D], 0),
    command(0xB1, &[0x4E], 0),
    command(0xB2, &[0x87], 0),
    command(0xB3, &[0x80], 0),
    command(0xB5, &[0x4E], 0),
    command(0xB7, &[0x85], 0),
    command(0xB8, &[0x21], 0),
    command(0xB9, &[0x10, 0x1F], 0),
    command(0xBB, &[0x03], 0),
    command(0xBC, &[0x00], 0),
    command(0xC1, &[0x78], 0),
    command(0xC2, &[0x78], 0),
    command(0xD0, &[0x88], 0),
    command(0xE0, &[0x00, 0x3A, 0x02], 0),
    command(0xE1, &[0x04, 0xA0, 0x00, 0xA0, 0x05, 0xA0, 0x00, 0xA0, 0x00, 0x40, 0x40], 0),
    command(0xE2, &[0x30, 0x00, 0x40, 0x40, 0x32, 0xA0, 0x00, 0xA0, 0x00, 0xA0, 0x00, 0xA0, 0x00], 0),
    command(0xE3, &[0x00, 0x00, 0x33, 0x33], 0),
    command(0xE4, &[0x44, 0x44], 0),
    command(0xE5, &[0x09, 0x2E, 0xA0, 0xA0, 0x0B, 0x30, 0xA0, 0xA0, 0x05, 0x2A, 0xA0, 0xA0, 0x07, 0x2C, 0xA0, 0xA0], 0),
    command(0xE6, &[0x00, 0x00, 0x33, 0x33], 0),
    command(0xE7, &[0x44, 0x44], 0),
    command(0xE8, &[0x08, 0x2D, 0xA0, 0xA0, 0x0A, 0x2F, 0xA0, 0xA0, 0x04, 0x29, 0xA0, 0xA0, 0x06, 0x2B, 0xA0, 0xA0], 0),
    command(0xEB, &[0x00, 0x00, 0x4E, 0x4E, 0x00, 0x00, 0x00], 0),
    command(0xEC, &[0x08, 0x01], 0),
    command(0xED, &[0xB0, 0x2B, 0x98, 0xA4, 0x56, 0x7F, 0xFF, 0xFF, 0xFF, 0xFF, 0xF7, 0x65, 0x4A, 0x89, 0xB2, 0x0B], 0),
    command(0xEF, &[0x08, 0x08, 0x08, 0x45, 0x3F, 0x54], 0),
    command(0xFF, &[0x77, 0x01, 0x00, 0x00, 0x00], 0),
    command(0x11, &[], 120),
    command(0x29, &[], 0),
]);

/// Create a two-lane RGB565 panel.
///
/// # Safety
/// `bus` and `io` must be live handles for the same DSI bus.
pub unsafe fn create_panel(
    bus: sys::esp_lcd_dsi_bus_handle_t,
    io: sys::esp_lcd_panel_io_handle_t,
    dpi: &sys::esp_lcd_dpi_panel_config_t,
) -> Result<sys::esp_lcd_panel_handle_t, EspError> {
    let mut vendor: sys::st7701_vendor_config_t = zeroed();
    vendor.__bindgen_anon_1.mipi_config.dsi_bus = bus;
    vendor.__bindgen_anon_1.mipi_config.dpi_config = dpi;
    vendor.init_cmds = START.0.as_ptr();
    vendor.init_cmds_size = START.0.len() as u16;
    vendor.flags.set_use_mipi_interface(1);
    let mut dev: sys::esp_lcd_panel_dev_config_t = zeroed();
    dev.reset_gpio_num = LCD_RST;
    dev.bits_per_pixel = 16;
    dev.vendor_config = (&mut vendor as *mut sys::st7701_vendor_config_t).cast();
    let mut panel = core::ptr::null_mut();
    // SAFETY: see above; the configurations live during the call.
    esp!(unsafe { sys::esp_lcd_new_panel_st7701(io, &dev, &mut panel) })?;
    Ok(panel)
}
