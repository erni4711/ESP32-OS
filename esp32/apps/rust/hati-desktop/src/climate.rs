use crate::visual::{self, Surface};
use alloc::{format, string::String};
use esp32os_app::{App, EVENT_POINTER, Event, Result};
use hati_core::{
    document_client::Transport,
    ha::{self, ClimateState, Command, EntityState},
    ha_commands,
    layout::TileRect,
};
use hati_ipc::PointerPhase;
use serde_json::Value;

pub const CLOSE: u32 = 0;
pub const MINUS: u32 = 1;
pub const PLUS: u32 = 2;
pub const PRESET16: u32 = 3;
pub const PRESET21: u32 = 4;
pub const MODE: u32 = 5;
pub const LOW: u32 = 6;
pub const HIGH: u32 = 7;
pub const BUTTON_COUNT: u32 = 8;
pub const BODY_SLOT: u8 = 0;

#[derive(Clone, Copy, PartialEq)]
pub struct Limits {
    pub min: f64,
    pub max: f64,
    pub step: f64,
}

impl Limits {
    pub fn from_state(state: &ClimateState) -> core::result::Result<Self, &'static str> {
        let limits = Self {
            min: state.min_temp.unwrap_or(5.0),
            max: state.max_temp.unwrap_or(35.0),
            step: state.target_temp_step.unwrap_or(0.5),
        };
        let steps = (limits.max - limits.min) / limits.step;
        if !limits.min.is_finite()
            || !limits.max.is_finite()
            || !limits.step.is_finite()
            || limits.step <= 0.0
            || limits.max <= limits.min
            || !steps.is_finite()
            || !(1.0..=1e9).contains(&steps)
        {
            return Err("Invalid thermostat range or step");
        }
        Ok(limits)
    }

    fn snap(self, value: f64) -> f64 {
        let steps = (((value.clamp(self.min, self.max) - self.min) / self.step + 0.5) as u64)
            .min(((self.max - self.min) / self.step + 1e-8) as u64);
        self.min + steps as f64 * self.step
    }

    pub fn preset(self, value: f64) -> bool {
        value >= self.min && value <= self.max && (self.snap(value) - value).abs() <= self.step * 1e-6
    }
}

pub fn available(state: Option<&EntityState>) -> Option<&EntityState> {
    state.filter(|state| !matches!(state.state.as_str(), "unavailable" | "unknown") && state.climate.is_some())
}

pub fn range(state: Option<&EntityState>) -> bool {
    Targets::new(state).is_ok_and(|targets| targets.range.is_some())
}

#[derive(Clone, Copy, PartialEq)]
struct Targets {
    limits: Limits,
    single: Option<f64>,
    range: Option<(f64, f64)>,
}

impl Targets {
    fn new(state: Option<&EntityState>) -> core::result::Result<Self, &'static str> {
        let state = available(state).ok_or("Home Assistant or thermostat unavailable")?;
        let climate = state.climate.as_ref().ok_or("Thermostat data unavailable")?;
        let limits = Limits::from_state(climate)?;
        let valid = |value: f64| value.is_finite() && value >= limits.min && value <= limits.max;
        let range = climate
            .target_temp_low
            .zip(climate.target_temp_high)
            .filter(|&(low, high)| valid(low) && valid(high) && low <= high);
        let single = climate.temperature.filter(|&value| valid(value));
        if state.state == "heat_cool" || single.is_none() && range.is_some() {
            if range.is_none() {
                return Err("Thermostat range targets unavailable");
            }
            Ok(Self { limits, single: None, range })
        } else {
            single.ok_or("Target temperature unavailable")?;
            Ok(Self { limits, single, range: None })
        }
    }

    fn value(self, high: bool) -> f64 {
        self.range.map_or(self.single.unwrap_or(self.limits.min), |(low, upper)| if high { upper } else { low })
    }

    fn command(self, value: f64, high: bool) -> Command {
        let value = self.preview(value, high);
        match self.range {
            Some((low, _)) if high => Command::ClimateRange { low, high: value },
            Some((_, upper)) => Command::ClimateRange { low: value, high: upper },
            None => Command::ClimateTemperature(value),
        }
    }

    fn preview(self, value: f64, high: bool) -> f64 {
        let value = self.limits.snap(value);
        match self.range {
            Some((low, _)) if high => value.max(low),
            Some((_, upper)) => value.min(upper),
            None => value,
        }
    }
}

#[derive(Clone, Copy)]
pub struct Layout {
    pub rect: TileRect,
}

impl Layout {
    pub fn inline(rect: TileRect) -> bool {
        rect.width >= 220 && rect.height >= 180
    }
    pub fn arc(self) -> TileRect {
        let size = (self.rect.width.min(self.rect.height) - 40).min(400);
        TileRect {
            x: self.rect.x + (self.rect.width - size) / 2,
            y: self.rect.y + (self.rect.height - size) / 2 + 4,
            width: size,
            height: size,
        }
    }
    pub fn target(self) -> (i32, i32) {
        (self.rect.x + 8, self.rect.y + self.rect.height / 2 + 30)
    }
    pub fn button(self, id: u32) -> TileRect {
        let r = self.rect;
        match id {
            MINUS => TileRect { x: r.x + 8, y: r.y + r.height - 76, width: 34, height: 34 },
            PLUS => TileRect { x: r.x + r.width - 42, y: r.y + r.height - 76, width: 34, height: 34 },
            PRESET16 => TileRect { x: r.x + 8, y: r.y + r.height - 34, width: 62, height: 26 },
            PRESET21 => TileRect { x: r.x + r.width - 70, y: r.y + r.height - 34, width: 62, height: 26 },
            MODE => TileRect { x: r.x + 4, y: r.y + 4, width: 48, height: 48 },
            _ => TileRect { x: 0, y: 0, width: 0, height: 0 },
        }
    }
    fn hit(self, x: i32, y: i32) -> Option<Hit> {
        for id in [MODE, MINUS, PLUS, PRESET16, PRESET21] {
            if contains(self.button(id), x, y) {
                return Some(Hit::Button(id));
            }
        }
        let arc = self.arc();
        let dx = x - arc.x - arc.width / 2;
        let dy = y - arc.y - arc.height / 2;
        let distance = i64::from(dx) * i64::from(dx) + i64::from(dy) * i64::from(dy);
        let radius = arc.width / 2;
        let band = (arc.width / 8).max(12);
        if distance >= i64::from((radius - band).max(0)).pow(2)
            && distance <= i64::from(radius + 8).pow(2)
            && visual::arc_angle(dx, dy).is_some()
        {
            Some(Hit::Arc)
        } else {
            None
        }
    }
    fn fraction(self, x: i32, y: i32) -> f64 {
        let arc = self.arc();
        let dx = x - arc.x - arc.width / 2;
        let dy = y - arc.y - arc.height / 2;
        visual::arc_angle(dx, dy).map_or(if dx < 0 { 0.0 } else { 1.0 }, |angle| angle as f64 / 6144.0)
    }
}

fn contains(rect: TileRect, x: i32, y: i32) -> bool {
    x >= rect.x && y >= rect.y && x < rect.x + rect.width && y < rect.y + rect.height
}

#[derive(Clone, Copy, PartialEq)]
enum Hit {
    Button(u32),
    Arc,
}
struct Capture {
    hit: Hit,
    targets: Option<Targets>,
    value: Option<f64>,
}

#[derive(Debug)]
pub enum Action {
    Stay,
    Redraw,
    Close,
    Preview(f64),
    Command(Command),
    Message(&'static str),
}

#[derive(Default)]
pub struct Controls {
    high: bool,
    capture: Option<Capture>,
}

impl Controls {
    pub fn preview_ratio(&self, value: f64) -> Option<i16> {
        let limits = self.capture.as_ref()?.targets?.limits;
        Some((((value - limits.min) / (limits.max - limits.min)).clamp(0.0, 1.0) * 1000.0 + 0.5) as i16)
    }
    pub fn dragging(&self) -> bool {
        self.capture.as_ref().is_some_and(|capture| capture.hit == Hit::Arc)
    }
    pub fn cancel(&mut self) {
        self.capture = None;
    }
    pub fn action(&mut self, id: u32, state: Option<&EntityState>) -> Action {
        match id {
            CLOSE => return Action::Close,
            LOW | HIGH => {
                self.high = id == HIGH;
                self.cancel();
                return Action::Redraw;
            }
            MODE => {
                let Some(state) = available(state) else {
                    return Action::Message("Home Assistant or thermostat unavailable");
                };
                let Some(climate) = state.climate.as_ref() else {
                    return Action::Message("Thermostat data unavailable");
                };
                let mode = if state.state == "off" {
                    "heat"
                } else if state.state == "heat" {
                    "off"
                } else {
                    return Action::Message("Heat/off toggle unavailable in this mode");
                };
                return if ["heat", "off"].iter().all(|mode| climate.modes.iter().any(|value| value == mode)) {
                    Action::Command(Command::ClimateMode(mode.into()))
                } else {
                    Action::Message("Requested thermostat mode is not supported")
                };
            }
            MINUS | PLUS | PRESET16 | PRESET21 => {}
            _ => return Action::Stay,
        }
        let targets = match Targets::new(state) {
            Ok(targets) => targets,
            Err(error) => return Action::Message(error),
        };
        let old = targets.value(self.high);
        let value = match id {
            MINUS => old - targets.limits.step,
            PLUS => old + targets.limits.step,
            PRESET16 => 16.0,
            _ => 21.0,
        };
        if matches!(id, PRESET16 | PRESET21) && !targets.limits.preset(value) {
            return Action::Message("Preset is outside the thermostat range or step");
        }
        if matches!(id, PRESET16 | PRESET21)
            && targets.range.is_some_and(|(low, high)| if self.high { value < low } else { value > high })
        {
            return Action::Message("Preset would cross the other range target");
        }
        let command = targets.command(value, self.high);
        if (targets.preview(value, self.high) - old).abs() <= targets.limits.step * 1e-6 {
            Action::Message("Thermostat limit reached")
        } else {
            Action::Command(command)
        }
    }

    /// Only arcs consume pointer events in a popup; its buttons use LVGL click IDs.
    pub fn pointer(
        &mut self,
        event: Event,
        layout: Layout,
        state: Option<&EntityState>,
        inline: bool,
    ) -> Option<Action> {
        if event.kind != EVENT_POINTER || !(1..=3).contains(&event.value) {
            return None;
        }
        if event.value == PointerPhase::Press as u32 {
            self.cancel();
            let hit = layout.hit(event.x, event.y)?;
            if !inline && hit != Hit::Arc {
                return None;
            }
            let targets = Targets::new(state).ok();
            self.capture = Some(Capture { hit, targets, value: None });
        }
        let capture = self.capture.as_mut()?;
        if capture.hit == Hit::Arc {
            if let Some(targets) = capture.targets {
                capture.value = Some(targets.preview(
                    targets.limits.min + layout.fraction(event.x, event.y) * (targets.limits.max - targets.limits.min),
                    self.high,
                ));
            }
        }
        if event.value == PointerPhase::Release as u32 {
            let capture = self.capture.take()?;
            return Some(match capture.hit {
                Hit::Button(id) if layout.hit(event.x, event.y) == Some(capture.hit) => self.action(id, state),
                Hit::Button(_) => Action::Stay,
                Hit::Arc => match (capture.targets, Targets::new(state)) {
                    (Some(before), Ok(current)) if before == current => {
                        Action::Command(current.command(capture.value.unwrap_or(current.value(self.high)), self.high))
                    }
                    (_, Err(message)) => Action::Message(message),
                    _ => Action::Message("Thermostat changed while dragging; try again"),
                },
            });
        }
        Some(capture.value.map_or(Action::Stay, Action::Preview))
    }
}

pub struct Popup {
    pub index: usize,
    title: String,
    pub controls: Controls,
    message: &'static str,
    drawn: Option<Drawn>,
    preview_dirty: bool,
}

struct Drawn {
    size: (u32, u32),
    base: u32,
    state: Option<EntityState>,
    high: bool,
    message: &'static str,
}

impl Popup {
    pub fn new(index: usize, tile: &Value) -> Self {
        Self {
            index,
            title: tile.get("title").and_then(Value::as_str).unwrap_or("Climate").into(),
            controls: Controls::default(),
            message: "",
            drawn: None,
            preview_dirty: false,
        }
    }
    pub fn message(&mut self, message: &'static str) {
        self.message = message;
    }
    pub fn invalidate_preview(&mut self) {
        self.preview_dirty = true;
    }
    pub fn layout(size: (u32, u32)) -> Layout {
        let (width, height) = (size.0 as i32, size.1 as i32);
        Layout {
            rect: TileRect {
                x: (width - width.min(560)) / 2,
                y: 110,
                width: width.min(560),
                height: (height - 150).max(0),
            },
        }
    }
    fn draw_surface(
        &self,
        surface: &dyn Surface,
        fonts: &visual::Fonts<'_>,
        size: (u32, u32),
        state: Option<&EntityState>,
        base: u32,
    ) -> Result<()> {
        self.draw_chrome(surface, size, base)?;
        let layout = Self::layout(size);
        if !Layout::inline(layout.rect) {
            return self.draw_status(surface, size, state);
        }
        self.draw_body(surface, fonts, size, state, base)?;
        self.draw_selectors(surface, size, state, base)?;
        self.draw_status(surface, size, state)
    }

    fn draw_chrome(&self, surface: &dyn Surface, size: (u32, u32), base: u32) -> Result<()> {
        surface.rectangle(0, 0, size.0, size.1, visual::BACKGROUND)?;
        surface.text(12, 12, 0xFFFFFF, "Climate controls")?;
        surface.button(size.0 as i32 - 84, 8, 76, 36, base + CLOSE, 0x444444)?;
        surface.text(size.0 as i32 - 76, 16, 0xFFFFFF, "Back")?;
        surface.text(12, 48, 0xFFFFFF, &crate::fit_text(&self.title, size.0 as i32 - 24))
    }

    fn draw_body(
        &self, surface: &dyn Surface, fonts: &visual::Fonts<'_>, size: (u32, u32),
        state: Option<&EntityState>, base: u32,
    ) -> Result<()> {
        let layout = Self::layout(size);
        surface.rectangle(layout.rect.x, layout.rect.y, layout.rect.width as u32,
            layout.rect.height as u32, visual::BACKGROUND)?;
        for id in [MINUS, PLUS, PRESET16, PRESET21, MODE] {
            let rect = layout.button(id);
            surface.button(rect.x, rect.y, rect.width as u32, rect.height as u32, base + id, 0x303030)?;
        }
        let selected = state.filter(|_| Targets::new(state).is_ok_and(|targets| targets.range.is_some()))
            .map(|state| {
                let mut selected = state.clone();
                if let (Some(climate), Ok(targets)) = (selected.climate.as_mut(), Targets::new(Some(state))) {
                    climate.temperature = Some(targets.value(self.controls.high));
                }
                selected
            });
        visual::climate_tile(surface, fonts, layout.rect, &Value::Null, selected.as_ref().or(state), None)?;
        surface.feedback(hati_ipc::FEEDBACK_ARC, layout.arc())
    }

    fn draw_selectors(
        &self, surface: &dyn Surface, size: (u32, u32), state: Option<&EntityState>, base: u32,
    ) -> Result<()> {
        let layout = Self::layout(size);
        surface.rectangle(layout.rect.x, 74, layout.rect.width as u32, 30, visual::BACKGROUND)?;
        if Targets::new(state).is_ok_and(|targets| targets.range.is_some()) {
            let x = layout.rect.x + layout.rect.width / 2 - 90;
            for (id, offset, text) in [(LOW, 0, "Low"), (HIGH, 92, "High")] {
                let selected = self.controls.high == (id == HIGH);
                surface.button(x + offset, 74, 88, 30, base + id, if selected { 0xA06020 } else { 0x444444 })?;
                surface.text(x + offset + 18, 80, 0xFFFFFF, text)?;
            }
        }
        Ok(())
    }

    fn draw_status(&self, surface: &dyn Surface, size: (u32, u32), state: Option<&EntityState>) -> Result<()> {
        surface.rectangle(0, size.1 as i32 - 30, size.0, 30, visual::BACKGROUND)?;
        if !Layout::inline(Self::layout(size).rect) {
            return surface.text(12, size.1 as i32 - 26, 0xE2B96E, "Climate controls need a larger display");
        }
        let error = Targets::new(state).err();
        let message = if self.message.is_empty() {
            error.unwrap_or("Drag arc; release to send. Live state confirms changes.")
        } else {
            self.message
        };
        surface.text(12, size.1 as i32 - 26, 0xE2B96E, &crate::fit_text(message, size.0 as i32 - 24))
    }

    pub fn needs_full_draw(&self, size: (u32, u32), base: u32) -> bool {
        self.drawn.as_ref().is_none_or(|drawn| drawn.size != size || drawn.base != base)
    }

    pub fn needs_lvgl_draw(&self, size: (u32, u32), state: Option<&EntityState>, base: u32) -> bool {
        self.preview_dirty || self.needs_full_draw(size, base) || self.drawn.as_ref().is_some_and(|drawn|
            drawn.state.as_ref() != state || drawn.high != self.controls.high || drawn.message != self.message)
    }

    pub fn mark_drawn(&mut self, size: (u32, u32), state: Option<&EntityState>, base: u32) {
        self.drawn = Some(Drawn { size, base, state: state.cloned(), high: self.controls.high, message: self.message });
        self.preview_dirty = false;
    }
    pub fn draw(
        &self,
        app: &App<'_>,
        fonts: &visual::Fonts<'_>,
        size: (u32, u32),
        state: Option<&EntityState>,
        base: u32,
    ) -> Result<()> {
        app.redraw(true)?;
        let result = self.draw_surface(app, fonts, size, state, base);
        let end = app.redraw(false);
        result.and(end)
    }
    pub fn draw_lvgl(
        &self,
        app: &App<'_>,
        transport: &mut hati_ipc::DocumentTransport<'_, crate::PendingEvents<'_>>,
        scene: &hati_ipc::LvglScene,
        size: (u32, u32),
        fonts: &visual::Fonts<'_>,
        state: Option<&EntityState>,
        base: u32,
    ) -> Result<()> {
        let full = self.needs_full_draw(size, base);
        if full {
            let surface = visual::LvglSurface::at(app, scene, transport, 0, 0);
            self.draw_chrome(&surface, size, base)?;
            surface.finish()?;
        }
        let body = full || self.preview_dirty || self.drawn.as_ref().is_some_and(|drawn|
            drawn.state.as_ref() != state || drawn.high != self.controls.high);
        let layout = Self::layout(size);
        if body && Layout::inline(layout.rect) {
            draw_group(app, transport, scene, BODY_SLOT, layout.rect,
                |surface| self.draw_body(surface, fonts, size, state, base))?;
        }
        if body || self.drawn.as_ref().is_some_and(|drawn| drawn.high != self.controls.high) {
            draw_group(app, transport, scene, 1, TileRect {
                x: layout.rect.x, y: 74, width: layout.rect.width, height: 30,
            }, |surface| self.draw_selectors(surface, size, state, base))?;
        }
        if body || self.drawn.as_ref().is_some_and(|drawn| drawn.message != self.message) {
            draw_group(app, transport, scene, 2, TileRect {
                x: 0, y: size.1 as i32 - 30, width: size.0 as i32, height: 30,
            }, |surface| self.draw_status(surface, size, state))?;
        }
        Ok(())
    }
}

pub(super) fn draw_group(
    app: &App<'_>,
    transport: &mut hati_ipc::DocumentTransport<'_, crate::PendingEvents<'_>>,
    scene: &hati_ipc::LvglScene,
    slot: u8,
    rect: TileRect,
    draw: impl FnOnce(&dyn Surface) -> Result<()>,
) -> Result<()> {
    scene.begin_group(transport, slot,
        i16::try_from(rect.x).map_err(|_| esp32os_app::Error::INVALID)?,
        i16::try_from(rect.y).map_err(|_| esp32os_app::Error::INVALID)?,
        u16::try_from(rect.width).map_err(|_| esp32os_app::Error::INVALID)?,
        u16::try_from(rect.height).map_err(|_| esp32os_app::Error::INVALID)?,
    ).map_err(|error| error.cause)?;
    let result = {
        let surface = visual::LvglSurface::at(app, scene, transport, rect.x, rect.y);
        draw(&surface).and_then(|()| surface.finish())
    }.and_then(|()| scene.present_group(transport).map_err(|error| error.cause));
    if let Err(error) = result {
        if let Err(cleanup) = scene.abort_group(transport) {
            app.log(&format!("HATi Panel: popup group failed ({}), abort failed ({})", error.0, cleanup.cause.0))?;
            return Err(cleanup.cause);
        }
    }
    result
}

pub fn preview_text(value: f64) -> String {
    format!("Preview {value:.2}")
}

#[derive(Default)]
pub struct Commands {
    pending: Option<(u64, u64, u64, u8)>,
}

fn command_kind(command: &Command) -> u8 {
    if matches!(command, Command::MediaVolume(_) | Command::MediaPrevious | Command::MediaPlayPause
        | Command::MediaNext | Command::MediaMute(_))
    {
        1
    } else if matches!(command, Command::Light(_) | Command::SelectOption(_)) {
        2
    } else {
        0
    }
}

fn command_name(kind: u8) -> &'static str {
    match kind { 1 => "media", 2 => "WLED", _ => "climate" }
}

impl Commands {
    pub fn send<T: Transport>(
        &mut self,
        app: &App<'_>,
        transport: &mut T,
        epoch: Option<u64>,
        entity: Option<&str>,
        command: &Command,
        now: Option<u64>,
    ) -> Result<&'static str>
    where
        T::Error: core::fmt::Debug,
    {
        if let Some((_, _, _, kind)) = self.pending {
            return Ok(match kind {
                1 => "Waiting for the previous media command",
                2 => "Waiting for the previous WLED command",
                _ => "Waiting for the previous climate command",
            });
        }
        let kind = command_kind(command);
        let (Some(epoch), Some(entity), Some(now)) = (epoch.filter(|epoch| *epoch != 0), entity, now) else {
            app.log(&format!("HATi Panel: {} command unavailable without a live Home Assistant session", command_name(kind)))?;
            return Ok(match kind {
                1 => "Home Assistant or player unavailable",
                2 => "Home Assistant or WLED unavailable",
                _ => "Home Assistant or thermostat unavailable",
            });
        };
        match ha_commands::Client::new(transport).send(epoch, entity, command) {
            Ok(id) => {
                self.pending = Some((id, epoch, now, kind));
                Ok(match kind {
                    1 => "Media command queued; waiting for Home Assistant",
                    2 => "WLED command queued; waiting for Home Assistant",
                    _ => "Climate command queued; waiting for Home Assistant",
                })
            }
            Err(error) => {
                app.log(&format!("HATi Panel: {} command failed: {error:?}; outcome may be uncertain", command_name(kind)))?;
                Ok(match kind {
                    1 => "Media command failed; check live state before retrying",
                    2 => "WLED command failed; check live state before retrying",
                    _ => "Climate command failed; check live state before retrying",
                })
            }
        }
    }

    pub fn ingest(&mut self, data: &[u8]) -> Result<Option<&'static str>> {
        let Some((expected, _, _, kind)) = self.pending else { return Ok(None) };
        match ha::parse_message_header(data).map_err(|_| esp32os_app::Error::INVALID)? {
            Some(ha::MessageHeader::Result { id, success }) if id == expected => {
                self.pending = None;
                Ok(Some(match (kind, success) {
                    (1, true) => "Media command accepted; live state confirms changes",
                    (1, false) => "Media command rejected by Home Assistant",
                    (2, true) => "WLED command accepted; live state confirms changes",
                    (2, false) => "WLED command rejected by Home Assistant",
                    (_, true) => "Climate command accepted; live state confirms changes",
                    _ => "Climate command rejected by Home Assistant",
                }))
            }
            _ => Ok(None),
        }
    }

    pub fn tick(&mut self, epoch: Option<u64>, now: Option<u64>) -> Option<&'static str> {
        let (_, expected_epoch, since, kind) = self.pending?;
        if epoch != Some(expected_epoch) {
            self.pending = None;
            Some(match kind {
                1 => "Home Assistant disconnected; media command outcome unknown",
                2 => "Home Assistant disconnected; WLED command outcome unknown",
                _ => "Home Assistant disconnected; climate command outcome unknown",
            })
        } else if now.is_some_and(|now| now.saturating_sub(since) >= 30_000_000_000) {
            self.pending = None;
            Some(match kind {
                1 => "Media command timed out; check live state before retrying",
                2 => "WLED command timed out; check live state before retrying",
                _ => "Climate command timed out; check live state before retrying",
            })
        } else {
            None
        }
    }
}
