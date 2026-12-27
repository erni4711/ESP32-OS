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
const BUTTON_COLOR: u32 = 0x536579;
const CONFIRM_REBOOT_COLOR: u32 = 0xA83232;

struct Layout {
    x: i32,
    top: i32,
    width: i32,
    compact: bool,
}

impl Layout {
    fn new(width: i32, height: i32) -> Self {
        let compact = height < 460;
        let panel_width = (width - 32).min(760);
        Self { x: (width - panel_width) / 2, top: ((height - if compact { 352 } else { 480 }) / 2).max(0), width: panel_width, compact }
    }

    fn fits(&self, width: i32, height: i32) -> bool {
        if self.compact { width >= 480 && height >= 352 } else { width >= 320 && height >= 460 }
    }

    fn y(&self, normal: i32, compact: i32) -> i32 {
        self.top + if self.compact { compact } else { normal }
    }

    fn half(&self) -> i32 {
        (self.width - 24) / 2
    }

    fn timeout_x(&self) -> i32 {
        self.x + if self.compact { 16 + self.half() } else { 8 }
    }
}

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
    drawn: Option<Drawn>,
}

#[derive(PartialEq, Eq)]
pub(super) struct Drawn {
    size: (u32, u32),
    button_base: u32,
    rows: [String; 7],
    brightness: String,
    timeout: String,
    message: Option<String>,
    autostart: &'static str,
    reboot: &'static str,
}

fn read(
    app: &App<'_>,
    device: Option<&Device<'_>>,
    unsupported: &mut [bool; 15],
    property: DeviceProperty,
) -> Result<Option<i32>> {
    let Some(device) = device else { return Ok(None) };
    if unsupported[property as usize] {
        return Ok(None);
    }
    match device.read(property) {
        Ok(value) => Ok(Some(value)),
        Err(error) => {
            app.log(&format!("HATi Panel settings: {property:?} read failed ({})", error.0))?;
            if matches!(error, Error::INVALID | Error::UNSUPPORTED) {
                unsupported[property as usize] = true;
            }
            Ok(None)
        }
    }
}

impl Popup {
    pub fn new(app: &App<'_>, device: Option<&Device<'_>>) -> Result<Self> {
        let mut popup = Self {
            snapshot: Snapshot::default(),
            confirm_reboot: false,
            message: None,
            unsupported: [false; 15],
            drawn: None,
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
            ip: if wifi == Some(1) {
                read(app, device, &mut self.unsupported, DeviceProperty::WifiIpv4)?
            } else {
                None
            },
            rssi: if wifi == Some(1) {
                read(app, device, &mut self.unsupported, DeviceProperty::WifiRssi)?
            } else {
                None
            },
            channel: if wifi == Some(1) {
                read(app, device, &mut self.unsupported, DeviceProperty::WifiChannel)?
            } else {
                None
            },
            internal_free: read(app, device, &mut self.unsupported, DeviceProperty::InternalFreeKib)?,
            internal_total: read(app, device, &mut self.unsupported, DeviceProperty::InternalTotalKib)?,
            psram_free: read(app, device, &mut self.unsupported, DeviceProperty::PsramFreeKib)?,
            psram_total: read(app, device, &mut self.unsupported, DeviceProperty::PsramTotalKib)?,
            autostart: read(app, device, &mut self.unsupported, DeviceProperty::HatiAutostart)?,
        };
        Ok(())
    }

    pub fn action(&mut self, app: &App<'_>, device: Option<&Device<'_>>, id: u32) -> Result<Action> {
        if id == BACK {
            return Ok(Action::Back);
        }
        if id == EXIT {
            return Ok(Action::Exit);
        }
        let confirmed = self.confirm_reboot;
        self.confirm_reboot = false;
        self.message = None;
        let change = match id {
            BRIGHTNESS_DOWN | BRIGHTNESS_UP => self
                .snapshot
                .brightness
                .filter(|v| (1..=10).contains(v))
                .map(|v| (DeviceProperty::Brightness, (v + if id == BRIGHTNESS_UP { 1 } else { -1 }).clamp(1, 10))),
            TIMEOUT_DOWN | TIMEOUT_UP => {
                self.snapshot.timeout.and_then(|v| TIMEOUTS.iter().position(|&item| item == v)).map(|index| {
                    let index =
                        if id == TIMEOUT_UP { (index + 1).min(TIMEOUTS.len() - 1) } else { index.saturating_sub(1) };
                    (DeviceProperty::ScreenTimeout, TIMEOUTS[index])
                })
            }
            REBOOT if !confirmed => {
                self.confirm_reboot = true;
                return Ok(Action::Stay);
            }
            REBOOT => Some((DeviceProperty::Reboot, 1)),
            AUTOSTART => self
                .snapshot
                .autostart
                .filter(|value| matches!(value, 0 | 1))
                .map(|value| (DeviceProperty::HatiAutostart, 1 - value)),
            _ => return Ok(Action::Stay),
        };
        let result = match (device, change) {
            (Some(device), Some((property, value))) => device.write(property, value),
            _ => Err(Error::UNSUPPORTED),
        };
        if let Err(error) = result {
            app.log(&format!("HATi Panel settings: action {id} failed ({})", error.0))?;
            self.message = Some(format!("Setting failed ({}); see log", error.0));
        } else if id == REBOOT {
            self.message = Some(String::from("Reboot requested"));
        }
        self.refresh(app, device)?;
        Ok(Action::Stay)
    }

    pub fn invalidate(&mut self) {
        self.drawn = None;
    }

    fn reboot_color(&self) -> u32 {
        if self.confirm_reboot { CONFIRM_REBOOT_COLOR } else { BUTTON_COLOR }
    }

    pub(super) fn needs_lvgl_draw(&self, size: (u32, u32), status: &str, button_base: u32) -> bool {
        self.drawn.as_ref() != Some(&self.snapshot_view(size.0, size.1, status, button_base))
    }

    pub(super) fn draw_lvgl(
        &mut self,
        transport: &mut hati_ipc::DocumentTransport<'_, super::PendingEvents<'_>>,
        scene: &hati_ipc::LvglScene,
        size: (u32, u32),
        ha_status: &str,
        button_base: u32,
    ) -> Result<()> {
        let next = self.snapshot_view(size.0, size.1, ha_status, button_base);
        let width = i32::try_from(size.0).map_err(|_| Error::INVALID)?;
        let height = i32::try_from(size.1).map_err(|_| Error::INVALID)?;
        let layout = Layout::new(width, height);
        let (x, top, panel_width) = (layout.x, layout.top, layout.width);
        let exchange = |result: core::result::Result<(), hati_ipc::ExchangeError>| {
            result.map_err(|error| error.cause)
        };
        let coord = |value| i16::try_from(value).map_err(|_| Error::INVALID);
        exchange(scene.rect(
            transport, 0, 0, u16::try_from(size.0).map_err(|_| Error::INVALID)?,
            u16::try_from(size.1).map_err(|_| Error::INVALID)?, 0, 0x101820,
        ))?;
        exchange(scene.label(transport, coord(x + 8)?, coord(top + 8)?, 0xFFFFFF, "Settings"))?;
        if !layout.fits(width, height) {
            exchange(scene.label(transport, coord(x + 8)?, coord(top + 32)?, 0xFF8888, "Screen too small"))?;
            exchange(scene.button(transport, coord(x + 8)?, coord(top + 56)?, 100, 40, button_base, BUTTON_COLOR, "Back"))?;
        } else {
            for (index, row) in next.rows.iter().enumerate() {
                exchange(scene.label(transport, coord(x + 8)?, coord(layout.y(40, 32) + index as i32 * if layout.compact { 18 } else { 24 })?, 0xDCE8EF, row))?;
            }
            for (tx, ty, text, color) in [
                (x + 8, layout.y(208, 164), Some(next.brightness.as_str()), 0xFFFFFF),
                (layout.timeout_x(), layout.y(280, 164), Some(next.timeout.as_str()), 0xFFFFFF),
                (x + 8, layout.y(352, 234), next.message.as_deref(), 0xFF8888),
            ] {
                if let Some(text) = text {
                    exchange(scene.label(transport, coord(tx)?, coord(ty)?, color, text))?;
                }
            }
            let half = u16::try_from((panel_width - 24) / 2).map_err(|_| Error::INVALID)?;
            for (id, bx, by, bw, label) in [
                (BRIGHTNESS_DOWN, x + 8, layout.y(232, 188), 72, "-"),
                (BRIGHTNESS_UP, x + 88, layout.y(232, 188), 72, "+"),
                (TIMEOUT_DOWN, layout.timeout_x(), layout.y(304, 188), 72, "-"),
                (TIMEOUT_UP, layout.timeout_x() + 80, layout.y(304, 188), 72, "+"),
                (AUTOSTART, x + 8, layout.y(376, 260), half, next.autostart),
                (EXIT, x + 16 + i32::from(half), layout.y(376, 260), half, "Return to OS"),
                (BACK, x + 8, layout.y(420, 304), half, "Back"),
                (REBOOT, x + 16 + i32::from(half), layout.y(420, 304), half, next.reboot),
            ] {
                let color = if id == REBOOT { self.reboot_color() } else { BUTTON_COLOR };
                exchange(scene.button(transport, coord(bx)?, coord(by)?, bw, 40, button_base + id - BACK, color, label))?;
            }
        }
        self.drawn = Some(next);
        Ok(())
    }

    pub fn draw(&mut self, app: &App<'_>, ha_status: &str, button_base: u32) -> Result<()> {
        let full = self.drawn.as_ref().is_none_or(|drawn| drawn.button_base != button_base);
        let (width, height) = if full {
            app.redraw(true)?;
            let size = app.fullscreen("Settings")?;
            app.rectangle(0, 0, size.0, size.1, 0x101820)?;
            size
        } else {
            self.drawn.as_ref().ok_or(Error::INVALID)?.size
        };
        let width = width as i32;
        let height = height as i32;
        let layout = Layout::new(width, height);
        let (x, top, panel_width) = (layout.x, layout.top, layout.width);
        if !layout.fits(width, height) {
            if full {
                app.text(x + 8, top + 8, 0xFFFFFF, "Settings")?;
                app.text(x + 8, top + 32, 0xFF8888, "Screen too small")?;
                button(app, button_base, x + 8, top + 56, 100, "Back", BUTTON_COLOR)?;
                self.drawn = Some(Drawn {
                    size: (width as u32, height as u32),
                    button_base,
                    rows: Default::default(),
                    brightness: String::new(),
                    timeout: String::new(),
                    message: None,
                    autostart: "",
                    reboot: "",
                });
                app.redraw(false)?;
            }
            return Ok(());
        }
        let next = self.snapshot_view(width as u32, height as u32, ha_status, button_base);
        let previous = self.drawn.as_ref();
        let changed = full || previous.is_some_and(|old| *old != next);
        if !changed {
            return Ok(());
        }
        let controls = if full {
            app.text(x + 8, top + 8, 0xFFFFFF, "Settings")?;
            true
        } else {
            match app.redraw_partial() {
                Ok(()) => false,
                Err(Error::UNSUPPORTED) => {
                    app.redraw(true)?;
                    true
                }
                Err(error) => return Err(error),
            }
        };
        for (index, row) in next.rows.iter().enumerate() {
            if full || previous.is_some_and(|old| old.rows[index] != *row) {
                line(app, x + 8, layout.y(40, 32) + index as i32 * if layout.compact { 18 } else { 24 }, panel_width - 16, 0xDCE8EF, Some(row), !full)?;
            }
        }
        if full || previous.is_some_and(|old| old.brightness != next.brightness) {
            line(app, x + 8, layout.y(208, 164), if layout.compact { layout.half() } else { panel_width - 16 }, 0xFFFFFF, Some(&next.brightness), !full)?;
        }
        if full || previous.is_some_and(|old| old.timeout != next.timeout) {
            line(app, layout.timeout_x(), layout.y(280, 164), if layout.compact { layout.half() } else { panel_width - 16 }, 0xFFFFFF, Some(&next.timeout), !full)?;
        }
        if full || previous.is_some_and(|old| old.message != next.message) {
            line(app, x + 8, layout.y(352, 234), panel_width - 16, 0xFF8888, next.message.as_deref(), !full)?;
        }
        let half = ((panel_width - 24) / 2) as u32;
        if controls {
            button(app, button_base + BRIGHTNESS_DOWN - BACK, x + 8, layout.y(232, 188), 72, "-", BUTTON_COLOR)?;
            button(app, button_base + BRIGHTNESS_UP - BACK, x + 88, layout.y(232, 188), 72, "+", BUTTON_COLOR)?;
            button(app, button_base + TIMEOUT_DOWN - BACK, layout.timeout_x(), layout.y(304, 188), 72, "-", BUTTON_COLOR)?;
            button(app, button_base + TIMEOUT_UP - BACK, layout.timeout_x() + 80, layout.y(304, 188), 72, "+", BUTTON_COLOR)?;
            button(app, button_base + EXIT - BACK, x + 16 + half as i32, layout.y(376, 260), half, "Return to OS", BUTTON_COLOR)?;
            button(app, button_base, x + 8, layout.y(420, 304), half, "Back", BUTTON_COLOR)?;
        }
        if controls || previous.is_some_and(|old| old.autostart != next.autostart) {
            button(app, button_base + AUTOSTART - BACK, x + 8, layout.y(376, 260), half, next.autostart, BUTTON_COLOR)?;
        }
        if controls || previous.is_some_and(|old| old.reboot != next.reboot) {
            button(app, button_base + REBOOT - BACK, x + 16 + half as i32, layout.y(420, 304), half, next.reboot, self.reboot_color())?;
        }
        app.redraw(false)?;
        self.drawn = Some(next);
        Ok(())
    }

    fn snapshot_view(&self, width: u32, height: u32, ha_status: &str, button_base: u32) -> Drawn {
        let s = &self.snapshot;
        let rows = [
            format!("Home Assistant: {ha_status}"),
            format!("Screen: {width} x {height}"),
            memory("Internal RAM", s.internal_free, s.internal_total),
            memory("PSRAM", s.psram_free, s.psram_total),
            match s.wifi {
                Some(1) => String::from("Wi-Fi: connected"),
                Some(0) => String::from("Wi-Fi: disconnected"),
                _ => String::from("Wi-Fi: unavailable"),
            },
            match (s.rssi, s.channel) {
                (Some(rssi), Some(channel)) => format!("Signal: {rssi} dBm  |  Channel: {channel}"),
                _ => String::from("Signal: unavailable"),
            },
            match s.ip {
                Some(ip) => {
                    let ip = (ip as u32).to_be_bytes();
                    format!("IP: {}.{}.{}.{}", ip[0], ip[1], ip[2], ip[3])
                }
                None => String::from("IP: unavailable"),
            },
        ];
        let brightness = s
            .brightness
            .filter(|v| (1..=10).contains(v))
            .map_or_else(|| String::from("Brightness: unavailable"), |v| format!("Brightness: {}%", v * 10));
        let timeout = s.timeout.filter(|v| TIMEOUTS.contains(v)).map_or_else(
            || String::from("Screen timeout: unavailable"),
            |v| if v == 0 { String::from("Screen timeout: Never") } else { format!("Screen timeout: {v} s") },
        );
        let autostart = match s.autostart {
            Some(0) => "Autostart: off",
            Some(1) => "Autostart: on",
            _ => "Autostart: n/a",
        };
        let reboot = if self.confirm_reboot { "Confirm reboot" } else { "Reboot" };
        Drawn {
            size: (width, height),
            button_base,
            rows,
            brightness,
            timeout,
            message: self.message.clone(),
            autostart,
            reboot,
        }
    }
}

fn line(app: &App<'_>, x: i32, y: i32, width: i32, color: u32, text: Option<&str>, clear: bool) -> Result<()> {
    if clear {
        app.rectangle(x, y, width as u32, 16, 0x101820)?;
    }
    if let Some(text) = text {
        let fitted: String = text.chars().take((width / 8).max(0) as usize).collect();
        app.text(x, y, color, &fitted)?;
    }
    Ok(())
}

fn button(app: &App<'_>, id: u32, x: i32, y: i32, width: u32, label: &str, color: u32) -> Result<()> {
    app.button(x, y, width, 40, id, color)?;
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
