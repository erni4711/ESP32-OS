//! Device state supplied by the desktop to trusted native apps.

use std::sync::OnceLock;

pub const LANGUAGE: u32 = 1;
pub const WIFI_CONNECTED: u32 = 2;
pub const BATTERY_PERCENT: u32 = 3;
pub const BRIGHTNESS: u32 = 4;
pub const SCREEN_TIMEOUT: u32 = 5;
pub const WIFI_IPV4: u32 = 6;
pub const WIFI_RSSI: u32 = 7;
pub const WIFI_CHANNEL: u32 = 8;
pub const INTERNAL_FREE_KIB: u32 = 9;
pub const INTERNAL_TOTAL_KIB: u32 = 10;
pub const PSRAM_FREE_KIB: u32 = 11;
pub const PSRAM_TOTAL_KIB: u32 = 12;
pub const REBOOT: u32 = 13;
pub const HATI_AUTOSTART: u32 = 14;
pub const HATI_ADMIN_AUTOSTART: u32 = 15;
pub const HATI_ADMIN_PIN: u32 = 16;
pub const POOL_FREE_KIB: u32 = 17;
pub const POOL_TOTAL_KIB: u32 = 18;

pub struct Adapter {
    pub read: fn(u32) -> Result<i32, i32>,
    pub write: fn(u32, i32) -> Result<(), i32>,
}

static ADAPTER: OnceLock<Adapter> = OnceLock::new();

pub fn register(adapter: Adapter) -> bool {
    ADAPTER.set(adapter).is_ok()
}

pub(crate) fn read(key: u32) -> Result<i32, i32> {
    let adapter = ADAPTER.get().ok_or(crate::native_ipc::UNSUPPORTED)?;
    crate::prozess::geschuetzt(|| (adapter.read)(key))
        .map_err(|error| if error < 0 { error } else { -(crate::datei::FS_FEHLER as i32) })
}

pub(crate) fn write(key: u32, value: i32) -> Result<(), i32> {
    let adapter = ADAPTER.get().ok_or(crate::native_ipc::UNSUPPORTED)?;
    crate::prozess::geschuetzt(|| (adapter.write)(key, value))
        .map_err(|error| if error < 0 { error } else { -(crate::datei::FS_FEHLER as i32) })
}
