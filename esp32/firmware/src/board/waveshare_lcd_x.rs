//! Waveshare ESP32-P4-WIFI6-Touch-LCD-10.1.
//! Display initialization is provided by the Waveshare LCD-X BSP.

pub const UPDATE_REPO: Option<&str> = None;
pub const DATEI_PRAEFIX: &str = "lcd-x-";
pub const BOOT_COLOR: u32 = 0;
pub const TOUCH_INT: Option<i32> = None;
pub const TOUCH_INT_CANDIDATE: i32 = 2;
pub const PA_EN: i32 = 53;
/// Onboard divider: BAT → R92 200 kΩ → GPIO20 → R93 100 kΩ → GND.
pub const BATTERY: Option<super::BatterySense> = Some(super::BatterySense { gpio: 20, divider: 3.0 });
/// No LoRa module has been tried on this board's header.
pub const LORA: Option<super::LoraPins> = None;
pub const LCD_BACKLIGHT: i32 = 26;
pub const LCD_W: usize = 800;
pub const LCD_H: usize = 1280;
pub const DPI_CLOCK_MHZ: f32 = 80.0;
pub const HSYNC_PULSE: u32 = 20;
pub const HSYNC_BACK: u32 = 20;
pub const HSYNC_FRONT: u32 = 40;
pub const VSYNC_PULSE: u32 = 4;
pub const VSYNC_BACK: u32 = 12;
pub const VSYNC_FRONT: u32 = 30;
