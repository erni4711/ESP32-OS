use alloc::{format, string::String};
use esp32os_app::{App, Device, DeviceProperty, Error, Result};

pub const BACK: u32 = 3;
pub const BRIGHTNESS_DOWN: u32 = 4;
pub const BRIGHTNESS_UP: u32 = 5;
pub const TIMEOUT_DOWN: u32 = 6;
pub const TIMEOUT_UP: u32 = 7;
pub const REBOOT: u32 = 8;
pub const AUTOSTART: u32 = 9;
pub const EXIT: u32 = 10;
pub const BUTTON_COUNT: u32 = EXIT - BACK + 1;
const TIMEOUTS: [i32; 6] = [0, 30, 60, 120, 300, 600];

#[derive(Default)]
struct Snapshot {
    brightness: Option<i32>,
    timeout: Option<i32>,
    wifi: Option<i32>,
    ip: Option<i32>,
    rssi: Option<i32>,
    channel: Option<i32>,
    internal_free: Option<i32>,
    internal_total: Option<i32>,
    psram_free: Option<i32>,
    psram_total: Option<i32>,
    autostart: Option<i32>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Stay,
    Back,
    Exit,
}

pub struct Popup {
    snapshot: Snapshot,
    confirm_reboot: bool,
    message: Option<String>,
    unsupported: [bool; 15],
}

fn read(app: &App<'_>, device: Option<&Device<'_>>, unsupported: &mut [bool; 15], property: DeviceProperty) -> Result<Option<i32>> {
    let Some(device) = device else { return Ok(None) };
    if unsupported[property as usize] { return Ok(None); }
    match device.read(property) {
        Ok(value) => Ok(Some(value)),
        Err(error) => {
            app.log(&format!("HATi Desktop settings: {property:?} read failed ({})", error.0))?;
            if matches!(error, Error::INVALID | Error::UNSUPPORTED) { unsupported[property as usize] = true; }
            Ok(None)
        }
    }
}

impl Popup {
    pub fn new(app: &App<'_>, device: Option<&Device<'_>>) -> Result<Self> {
        let mut popup = Self {
            snapshot: Snapshot::default(), confirm_reboot: false, message: None, unsupported: [false; 15],
        };
        popup.refresh(app, device)?;
        Ok(popup)
    }

    pub fn refresh(&mut self, app: &App<'_>, device: Option<&Device<'_>>) -> Result<()> {
        let wifi = read(app, device, &mut self.unsupported, DeviceProperty::WifiConnected)?;
        self.snapshot = Snapshot {
            brightness: read(app, device, &mut self.unsupported, DeviceProperty::Brightness)?,
            timeout: read(app, device, &mut self.unsupported, DeviceProperty::ScreenTimeout)?,
            wifi,
            ip: if wifi == Some(1) { read(app, device, &mut self.unsupported, DeviceProperty::WifiIpv4)? } else { None },
            rssi: if wifi == Some(1) { read(app, device, &mut self.unsupported, DeviceProperty::WifiRssi)? } else { None },
            channel: if wifi == Some(1) { read(app, device, &mut self.unsupported, DeviceProperty::WifiChannel)? } else { None },
            internal_free: read(app, device, &mut self.unsupported, DeviceProperty::InternalFreeKib)?,
            internal_total: read(app, device, &mut self.unsupported, DeviceProperty::InternalTotalKib)?,
            psram_free: read(app, device, &mut self.unsupported, DeviceProperty::PsramFreeKib)?,
            psram_total: read(app, device, &mut self.unsupported, DeviceProperty::PsramTotalKib)?,
            autostart: read(app, device, &mut self.unsupported, DeviceProperty::HatiAutostart)?,
        };
        Ok(())
    }

    pub fn action(&mut self, app: &App<'_>, device: Option<&Device<'_>>, id: u32) -> Result<Action> {
        if id == BACK { return Ok(Action::Back); }
        if id == EXIT { return Ok(Action::Exit); }
        let confirmed = self.confirm_reboot;
        self.confirm_reboot = false;
        self.message = None;
        let change = match id {
            BRIGHTNESS_DOWN | BRIGHTNESS_UP => self.snapshot.brightness.filter(|v| (1..=10).contains(v))
                .map(|v| (DeviceProperty::Brightness, (v + if id == BRIGHTNESS_UP { 1 } else { -1 }).clamp(1, 10))),
            TIMEOUT_DOWN | TIMEOUT_UP => self.snapshot.timeout.and_then(|v| TIMEOUTS.iter().position(|&item| item == v))
                .map(|index| {
                    let index = if id == TIMEOUT_UP { (index + 1).min(TIMEOUTS.len() - 1) } else { index.saturating_sub(1) };
                    (DeviceProperty::ScreenTimeout, TIMEOUTS[index])
                }),
            REBOOT if !confirmed => {
                self.confirm_reboot = true;
                return Ok(Action::Stay);
            }
            REBOOT => Some((DeviceProperty::Reboot, 1)),
            AUTOSTART => self.snapshot.autostart.filter(|value| matches!(value, 0 | 1))
                .map(|value| (DeviceProperty::HatiAutostart, 1 - value)),
            _ => return Ok(Action::Stay),
        };
        let result = match (device, change) {
            (Some(device), Some((property, value))) => device.write(property, value),
            _ => Err(Error::UNSUPPORTED),
        };
        if let Err(error) = result {
            app.log(&format!("HATi Desktop settings: action {id} failed ({})", error.0))?;
            self.message = Some(format!("Setting failed ({}); see log", error.0));
        } else if id == REBOOT {
            self.message = Some(String::from("Reboot requested"));
        }
        self.refresh(app, device)?;
        Ok(Action::Stay)
    }

    pub fn draw(&self, app: &App<'_>, ha_status: &str, button_base: u32) -> Result<()> {
        app.redraw(true)?;
        let (width, height) = app.fullscreen("Settings")?;
        app.rectangle(0, 0, width, height, 0x101820)?;
        let width = width as i32;
        let height = height as i32;
        let panel_width = (width - 32).min(760);
        let x = (width - panel_width) / 2;
        let top = ((height - 480) / 2).max(0);
        app.text(x + 8, top + 8, 0xFFFFFF, "Settings")?;
        if width < 320 || height < 460 {
            app.text(x + 8, top + 32, 0xFF8888, "Screen too small")?;
            button(app, button_base, x + 8, top + 56, 100, "Back")?;
            return app.redraw(false);
        }
        let s = &self.snapshot;
        let rows = [
            format!("Home Assistant: {ha_status}"),
            format!("Screen: {width} x {height}"),
            memory("Internal RAM", s.internal_free, s.internal_total),
            memory("PSRAM", s.psram_free, s.psram_total),
            match s.wifi { Some(1) => String::from("Wi-Fi: connected"), Some(0) => String::from("Wi-Fi: disconnected"), _ => String::from("Wi-Fi: unavailable") },
            match (s.rssi, s.channel) { (Some(rssi), Some(channel)) => format!("Signal: {rssi} dBm  |  Channel: {channel}"), _ => String::from("Signal: unavailable") },
            match s.ip {
                Some(ip) => { let ip = (ip as u32).to_be_bytes(); format!("IP: {}.{}.{}.{}", ip[0], ip[1], ip[2], ip[3]) },
                None => String::from("IP: unavailable"),
            },
        ];
        for (index, row) in rows.iter().enumerate() {
            let fitted: String = row.chars().take(((panel_width - 16) / 8).max(0) as usize).collect();
            app.text(x + 8, top + 40 + index as i32 * 24, 0xDCE8EF, &fitted)?;
        }
        let brightness = s.brightness.filter(|v| (1..=10).contains(v))
            .map_or_else(|| String::from("unavailable"), |v| format!("{}%", v * 10));
        let timeout = s.timeout.filter(|v| TIMEOUTS.contains(v))
            .map_or_else(|| String::from("unavailable"), |v| if v == 0 { String::from("Never") } else { format!("{v} s") });
        app.text(x + 8, top + 208, 0xFFFFFF, &format!("Brightness: {brightness}"))?;
        button(app, button_base + BRIGHTNESS_DOWN - BACK, x + 8, top + 232, 72, "-")?;
        button(app, button_base + BRIGHTNESS_UP - BACK, x + 88, top + 232, 72, "+")?;
        app.text(x + 8, top + 280, 0xFFFFFF, &format!("Screen timeout: {timeout}"))?;
        button(app, button_base + TIMEOUT_DOWN - BACK, x + 8, top + 304, 72, "-")?;
        button(app, button_base + TIMEOUT_UP - BACK, x + 88, top + 304, 72, "+")?;
        if let Some(message) = &self.message {
            let fitted: String = message.chars().take(((panel_width - 16) / 8).max(0) as usize).collect();
            app.text(x + 8, top + 352, 0xFF8888, &fitted)?;
        }
        let autostart = match s.autostart {
            Some(0) => "Autostart: off",
            Some(1) => "Autostart: on",
            _ => "Autostart: n/a",
        };
        let half = ((panel_width - 24) / 2) as u32;
        button(app, button_base + AUTOSTART - BACK, x + 8, top + 376, half, autostart)?;
        button(app, button_base + EXIT - BACK, x + 16 + half as i32, top + 376, half, "Return to OS")?;
        button(app, button_base, x + 8, top + 420, half, "Back")?;
        button(app, button_base + REBOOT - BACK, x + 16 + half as i32, top + 420, half,
            if self.confirm_reboot { "Confirm reboot" } else { "Reboot" })?;
        app.redraw(false)
    }
}

fn button(app: &App<'_>, id: u32, x: i32, y: i32, width: u32, label: &str) -> Result<()> {
    app.button(x, y, width, 40, id, 0x536579)?;
    let fitted: String = label.chars().take(width.saturating_sub(16) as usize / 8).collect();
    app.text(x + 8, y + 12, 0xFFFFFF, &fitted)
}

fn memory(name: &str, free: Option<i32>, total: Option<i32>) -> String {
    match (free, total) {
        (Some(free), Some(total)) if free >= 0 && total > 0 && free <= total => {
            let used = total - free;
            format!("{name}: {}% used ({used} / {total} KiB)", i64::from(used) * 100 / i64::from(total))
        }
        _ => format!("{name}: unavailable"),
    }
}
