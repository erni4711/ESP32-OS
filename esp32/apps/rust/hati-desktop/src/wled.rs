use alloc::string::String;
use esp32os_app::{App, EVENT_POINTER, Event, Result};
use hati_core::{
    ha::{Command, EntityDetail, EntityState, LightCommand},
    layout::TileRect,
};
use hati_ipc::PointerPhase;
use serde_json::Value;

use crate::visual::{self, Surface};

pub const CLOSE: u32 = 0;
pub const POWER: u32 = 1;
pub const PRESET: u32 = 2;
pub const COLOR_START: u32 = 3;
pub const COLOR_COUNT: u32 = 8;
pub const BUTTON_COUNT: u32 = COLOR_START + COLOR_COUNT;
pub const PRESET_OPTION_START: u32 = 32;
const PRESET_OPTIONS_PER_PAGE: usize = 12;
const PRESET_PAGE_PREVIOUS: u32 = 64;
const PRESET_PAGE_NEXT: u32 = 65;

const COLORS: [[u8; 3]; COLOR_COUNT as usize] = [
    [255, 255, 255],
    [255, 180, 80],
    [255, 80, 50],
    [80, 150, 255],
    [60, 220, 140],
    [170, 80, 255],
    [255, 50, 180],
    [0, 220, 255],
];

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Stay,
    Command(Command),
    Preset(String),
    Message(&'static str),
}

#[derive(Default)]
pub struct Controls {
    brightness: Option<(u8, u8)>,
}

fn contains(rect: TileRect, x: i32, y: i32) -> bool {
    x >= rect.x && x < rect.x + rect.width && y >= rect.y && y < rect.y + rect.height
}

impl Controls {
    pub fn dragging(&self) -> bool {
        self.brightness.is_some()
    }

    pub fn cancel(&mut self) {
        self.brightness = None;
    }

    pub fn preview(&self) -> Option<u8> {
        self.brightness.map(|(_, preview)| preview)
    }

    pub fn pointer(
        &mut self,
        event: Event,
        rect: TileRect,
        light: Option<&EntityState>,
        _preset: Option<&EntityState>,
    ) -> Option<Action> {
        if event.kind != EVENT_POINTER || !(1..=3).contains(&event.value) {
            return None;
        }
        let track = brightness_rect(rect);
        if event.value == PointerPhase::Press as u32 {
            self.brightness = None;
            if contains(track, event.x, event.y) {
                let _ = light?;
                let initial = brightness(light).unwrap_or(0);
                self.brightness = Some((initial, initial));
                return Some(Action::Stay);
            }
            return None;
        }
        if let Some((initial, _)) = self.brightness {
            let value = slider_value(track, event.x);
            self.brightness = Some((initial, value));
            if event.value != PointerPhase::Release as u32 {
                return Some(Action::Stay);
            }
            self.brightness = None;
            return Some(if brightness(light) == Some(initial) {
                Action::Command(Command::Light(LightCommand::Brightness(value.max(1))))
            } else {
                Action::Message("WLED brightness changed while dragging; try again")
            });
        }
        if event.value != PointerPhase::Release as u32 {
            return Some(Action::Stay);
        }
        if contains(power_rect(rect), event.x, event.y) {
            return Some(Action::Command(Command::Light(if light.is_some_and(|state| state.state == "on") {
                LightCommand::TurnOff
            } else {
                LightCommand::TurnOn
            })));
        }
        for (index, color) in COLORS.iter().enumerate() {
            if contains(color_rect(rect, index), event.x, event.y) {
                return Some(Action::Command(Command::Light(LightCommand::Rgb(color[0], color[1], color[2]))));
            }
        }
        Some(Action::Stay)
    }
}

fn preset_options(state: Option<&EntityState>) -> Option<&[String]> {
    let EntityDetail::Select { options } = state?.detail.as_ref()? else { return None };
    Some(options)
}

fn slider_value(rect: TileRect, x: i32) -> u8 {
    if rect.width <= 0 {
        return 0;
    }
    (((i64::from(x - rect.x).clamp(0, i64::from(rect.width))) * 100
        + i64::from(rect.width) / 2)
        / i64::from(rect.width)) as u8
}

fn brightness(state: Option<&EntityState>) -> Option<u8> {
    let state = state?;
    match state.state.as_str() {
        "off" => Some(0),
        "on" => state.brightness.map(|value| ((u32::from(value) * 100 + 127) / 255) as u8),
        _ => None,
    }
}

pub fn layout(size: (u32, u32)) -> TileRect {
    let width = (size.0 as i32).min(560);
    let height = ((size.1 as i32) - 110).min(460).max(0);
    TileRect { x: (size.0 as i32 - width) / 2, y: 72, width, height }
}

fn power_rect(rect: TileRect) -> TileRect {
    TileRect { x: rect.x + rect.width - 150, y: rect.y + 18, width: 132, height: 54 }
}

fn brightness_rect(rect: TileRect) -> TileRect {
    TileRect { x: rect.x + 28, y: rect.y + 118, width: rect.width - 120, height: 20 }
}

fn preset_rect(rect: TileRect) -> TileRect {
    TileRect { x: rect.x + 28, y: rect.y + 190, width: rect.width - 56, height: 46 }
}

fn color_rect(rect: TileRect, index: usize) -> TileRect {
    let gap = 10;
    let size = ((rect.width - 56 - gap * 7) / 8).max(24);
    TileRect {
        x: rect.x + 28 + index as i32 * (size + gap),
        y: rect.y + 290,
        width: size,
        height: size,
    }
}

pub struct Popup {
    pub index: usize,
    pub controls: Controls,
    title: String,
    message: &'static str,
    drawn: Option<Drawn>,
    preset_open: bool,
    preset_page: usize,
}

struct Drawn {
    size: (u32, u32),
    base: u32,
    light: Option<EntityState>,
    preset: Option<EntityState>,
    preview: Option<u8>,
    message: &'static str,
}

impl Popup {
    pub fn new(index: usize, tile: &Value) -> Self {
        Self {
            index,
            controls: Controls::default(),
            title: tile.get("title").and_then(Value::as_str).unwrap_or("WLED").into(),
            message: "",
            drawn: None,
            preset_open: false,
            preset_page: 0,
        }
    }

    pub fn message(&mut self, message: &'static str) {
        self.message = message;
    }

    pub fn invalidate(&mut self) {
        self.drawn = None;
    }

    pub fn needs_draw(
        &self,
        size: (u32, u32),
        base: u32,
        light: Option<&EntityState>,
        preset: Option<&EntityState>,
    ) -> bool {
        self.drawn.as_ref().is_none_or(|old| {
            old.size != size
                || old.base != base
                || old.light.as_ref() != light
                || old.preset.as_ref() != preset
                || old.preview != self.controls.preview()
                || old.message != self.message
        })
    }

    pub fn mark_drawn(
        &mut self,
        size: (u32, u32),
        base: u32,
        light: Option<&EntityState>,
        preset: Option<&EntityState>,
    ) {
        self.drawn = Some(Drawn {
            size,
            base,
            light: light.cloned(),
            preset: preset.cloned(),
            preview: self.controls.preview(),
            message: self.message,
        });
    }

    pub fn draw(
        &self,
        app: &App<'_>,
        fonts: &visual::Fonts<'_>,
        size: (u32, u32),
        base: u32,
        light: Option<&EntityState>,
        preset: Option<&EntityState>,
    ) -> Result<()> {
        let surface = app;
        app.redraw(true)?;
        let result = self.draw_surface(surface, fonts, size, base, light, preset);
        result.and(app.redraw(false))
    }

    fn draw_surface(
        &self,
        surface: &dyn Surface,
        fonts: &visual::Fonts<'_>,
        size: (u32, u32),
        base: u32,
        light: Option<&EntityState>,
        preset: Option<&EntityState>,
    ) -> Result<()> {
        surface.rectangle(0, 0, size.0, size.1, visual::BACKGROUND)?;
        surface.text(12, 12, 0xFFFFFF, "WLED controls")?;
        surface.button(size.0 as i32 - 84, 8, 76, 36, base + CLOSE, 0x444444)?;
        surface.text(size.0 as i32 - 76, 16, 0xFFFFFF, "Back")?;
        let rect = layout(size);
        surface.rounded(rect, 0x202E3A, 10)?;
        surface.text(rect.x + 20, rect.y + 20, 0xFFFFFF, &crate::fit_text(&self.title, rect.width - 190))?;
        let on = light.is_some_and(|state| state.state == "on");
        let power = power_rect(rect);
        surface.button(power.x, power.y, power.width as u32, power.height as u32, base + POWER,
            if on { 0x2E7D32 } else { 0x555555 })?;
        surface.text(power.x + 34, power.y + 16, 0xFFFFFF, if on { "ON" } else { "OFF" })?;

        let percent = self.controls.preview().or_else(|| brightness(light)).unwrap_or(0);
        let track = brightness_rect(rect);
        surface.text(rect.x + 28, rect.y + 88, 0xA7B2BD, &alloc::format!("Brightness: {percent}%"))?;
        surface.rounded(track, 0x111820, 10)?;
        let fill = ((track.width as u32) * u32::from(percent)) / 100;
        if fill != 0 {
            surface.rounded(TileRect { width: fill as i32, ..track }, 0x42A5F5, 10)?;
        }
        surface.feedback(hati_ipc::FEEDBACK_RECT, track)?;

        let preset_name = preset
            .map(|state| state.state.as_str())
            .filter(|name| !matches!(*name, "unknown" | "unavailable"))
            .unwrap_or("No preset");
        let preset_button = preset_rect(rect);
        surface.button(preset_button.x, preset_button.y, preset_button.width as u32, preset_button.height as u32,
            base + PRESET, 0x444444)?;
        fonts.text(surface, TileRect {
            x: preset_button.x + 12,
            y: preset_button.y + 6,
            width: preset_button.width - 24,
            height: 34,
        }, preset_name, 0xFFFFFF, false, true)?;
        if self.preset_open {
            let options = preset.and_then(|state| preset_options(Some(state))).unwrap_or(&[]);
            let first = self.preset_page.saturating_mul(PRESET_OPTIONS_PER_PAGE).min(options.len());
            let visible = options.get(first..).unwrap_or(&[]).iter().take(PRESET_OPTIONS_PER_PAGE);
            let option_width = (rect.width - 66) / 2;
            for (index, option) in visible.enumerate() {
                let x = rect.x + 28 + (index % 2) as i32 * (option_width + 10);
                let y = rect.y + 238 + (index / 2) as i32 * 30;
                let active = *option == preset_name;
                surface.button(x, y, option_width as u32, 26, base + PRESET_OPTION_START + (first + index) as u32,
                    if active { 0x2E7D32 } else { 0x384957 })?;
                surface.text(x + 8, y + 5, 0xFFFFFF, &crate::fit_text(option, option_width - 16))?;
            }
            let pages = options.len().div_ceil(PRESET_OPTIONS_PER_PAGE);
            if pages > 1 {
                if self.preset_page > 0 {
                    surface.button(rect.x + 28, rect.y + 414, 70, 34, base + PRESET_PAGE_PREVIOUS, 0x444444)?;
                    surface.text(rect.x + 52, rect.y + 422, 0xFFFFFF, "<")?;
                }
                if self.preset_page + 1 < pages {
                    surface.button(rect.x + rect.width - 98, rect.y + 414, 70, 34,
                        base + PRESET_PAGE_NEXT, 0x444444)?;
                    surface.text(rect.x + rect.width - 74, rect.y + 422, 0xFFFFFF, ">")?;
                }
            }
        } else {
            for (index, color) in COLORS.iter().enumerate() {
                let color = (u32::from(color[0]) << 16) | (u32::from(color[1]) << 8) | u32::from(color[2]);
                let swatch = color_rect(rect, index);
                surface.button(swatch.x, swatch.y, swatch.width as u32, swatch.height as u32,
                    base + COLOR_START + index as u32, color)?;
            }
        }
        let message = if self.message.is_empty() {
            "Drag brightness; release to send. Tap a color or preset control."
        } else {
            self.message
        };
        surface.text(12, size.1 as i32 - 26, 0xE2B96E, &crate::fit_text(message, size.0 as i32 - 24))
    }

    pub fn action(&mut self, id: u32, light: Option<&EntityState>, preset: Option<&EntityState>) -> Action {
        let _ = (light, preset);
        match id {
            CLOSE => Action::Stay,
            POWER => Action::Command(Command::Light(if light.is_some_and(|state| state.state == "on") {
                LightCommand::TurnOff
            } else {
                LightCommand::TurnOn
            })),
            PRESET => {
                self.preset_open = !self.preset_open;
                self.preset_page = 0;
                self.invalidate();
                if preset_options(preset).is_none_or(|options| options.is_empty()) {
                    self.preset_open = false;
                    Action::Message("No WLED presets available")
                } else {
                    Action::Stay
                }
            }
            PRESET_PAGE_PREVIOUS if self.preset_open => {
                self.preset_page = self.preset_page.saturating_sub(1);
                self.invalidate();
                Action::Stay
            }
            PRESET_PAGE_NEXT if self.preset_open => {
                self.preset_page = self.preset_page.saturating_add(1);
                self.invalidate();
                Action::Stay
            }
            value if (COLOR_START..BUTTON_COUNT).contains(&value) => {
                let color = COLORS[(value - COLOR_START) as usize];
                Action::Command(Command::Light(LightCommand::Rgb(color[0], color[1], color[2])))
            }
            value if value >= PRESET_OPTION_START && self.preset_open => {
                let index = (value - PRESET_OPTION_START) as usize;
                self.preset_open = false;
                self.invalidate();
                preset_options(preset).and_then(|options| options.get(index).cloned())
                    .map_or(Action::Message("WLED preset is no longer available"), Action::Preset)
            }
            _ => Action::Stay,
        }
    }

    pub fn draw_lvgl(
        &self,
        app: &App<'_>,
        transport: &mut hati_ipc::DocumentTransport<'_, crate::PendingEvents<'_>>,
        scene: &hati_ipc::LvglScene,
        size: (u32, u32),
        fonts: &visual::Fonts<'_>,
        base: u32,
        light: Option<&EntityState>,
        preset: Option<&EntityState>,
    ) -> Result<()> {
        let surface = visual::LvglSurface::at(app, scene, transport, 0, 0);
        self.draw_surface(&surface, fonts, size, base, light, preset)?;
        surface.finish()
    }
}

pub fn valid_action_id(id: u32) -> bool {
    id < BUTTON_COUNT
        || (PRESET_OPTION_START..PRESET_OPTION_START + 256).contains(&id)
        || matches!(id, PRESET_PAGE_PREVIOUS | PRESET_PAGE_NEXT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hati_core::ha::{EntityDetail, parse_initial_state};

    fn point(value: u32, x: i32, y: i32) -> Event {
        Event { kind: EVENT_POINTER, value, x, y, ..Event::default() }
    }

    #[test]
    fn brightness_sends_once_on_release_and_presets_wrap() {
        let rect = TileRect { x: 100, y: 72, width: 520, height: 420 };
        let light = parse_initial_state(
            br#"{"entity_id":"light.strip","state":"on","attributes":{"brightness":128}}"#,
            "light.strip",
        ).unwrap();
        let preset = parse_initial_state(
            br#"{"entity_id":"select.strip_preset","state":"Night","attributes":{"options":["Relax","Night","Party"]}}"#,
            "select.strip_preset",
        ).unwrap();
        let mut controls = Controls::default();
        let track = brightness_rect(rect);
        assert_eq!(controls.pointer(point(PointerPhase::Press as u32, track.x, track.y), rect, Some(&light), Some(&preset)),
            Some(Action::Stay));
        assert!(controls.dragging());
        assert_eq!(
            controls.pointer(point(PointerPhase::Move as u32, track.x + track.width * 3 / 4, track.y),
                rect, Some(&light), Some(&preset)),
            Some(Action::Stay),
        );
        assert_eq!(
            controls.pointer(point(PointerPhase::Release as u32, track.x + track.width, track.y),
                rect, Some(&light), Some(&preset)),
            Some(Action::Command(Command::Light(LightCommand::Brightness(100)))),
        );
        assert!(!controls.dragging());
    }

    #[test]
    fn preset_dropdown_opens_and_selects_advertised_option() {
        let preset = EntityState {
            entity_id: "select.strip_preset".into(),
            state: "Night".into(),
            unit: None,
            brightness: None,
            color_temperature: None,
            rgb: None,
            climate: None,
            detail: Some(EntityDetail::Select {
                options: vec!["Relax".into(), "Night".into(), "Party".into()],
            }),
        };
        let mut popup = Popup::new(0, &serde_json::json!({"title":"Desk"}));

        assert_eq!(popup.action(PRESET, None, Some(&preset)), Action::Stay);
        assert!(popup.preset_open);
        assert_eq!(
            popup.action(PRESET_OPTION_START + 2, None, Some(&preset)),
            Action::Preset("Party".into()),
        );
        assert!(!popup.preset_open);
    }
}
