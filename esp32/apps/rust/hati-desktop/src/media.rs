use alloc::string::String;
use esp32os_app::{App, EVENT_POINTER, Event, Result};
use hati_core::{gallery_frame::Frame, ha::{Command, EntityDetail, EntityState}, layout::TileRect};
use hati_ipc::PointerPhase;
use serde_json::Value;
use crate::{gallery_preview::PreviewAccess, visual::{self, Surface}};

pub const CLOSE: u32 = 0;
const BODY_SLOT: u8 = 0;

pub fn track(rect: TileRect) -> TileRect {
    TileRect { x: rect.x + 72, y: rect.y + rect.height - 64, width: rect.width - 148, height: 12 }
}

pub fn label(rect: TileRect) -> TileRect {
    TileRect { x: rect.x + rect.width - 65, y: rect.y + rect.height - 71, width: 57, height: 26 }
}

pub fn mute_rect(rect: TileRect) -> TileRect {
    TileRect { x: rect.x, y: rect.y + rect.height - 80, width: 45, height: 42 }
}

pub fn button_rect(rect: TileRect, index: i32) -> TileRect {
    let center = rect.x + rect.width * (index + 1) / 4;
    TileRect { x: center - 24, y: rect.y + rect.height - 45, width: 49, height: 45 }
}

fn contains(rect: TileRect, x: i32, y: i32) -> bool {
    x >= rect.x && x < rect.x + rect.width && y >= rect.y && y < rect.y + rect.height
}

pub fn supports(rect: TileRect) -> bool { rect.width >= 220 && rect.height >= 180 }

pub fn artwork(rect: TileRect) -> Option<TileRect> {
    if !supports(rect) { return None; }
    let side = 150.min(rect.width / 2 - 16).min(rect.height / 2 - 38);
    (side > 0).then_some(TileRect { x: rect.x + 8, y: rect.y + 8, width: side, height: side })
}

pub(super) fn volume(state: Option<&EntityState>) -> Option<f64> {
    let state = state.filter(|state| !matches!(state.state.as_str(), "unavailable" | "unknown"))?;
    let Some(EntityDetail::Media { volume, .. }) = &state.detail else { return None };
    volume.filter(|value| value.is_finite() && (0.0..=1.0).contains(value))
}

#[derive(Debug)]
pub enum Action {
    Stay,
    Preview(u8),
    Command(Command),
    Message(&'static str),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hit { Volume, Mute, Previous, PlayPause, Next }

fn hit(rect: TileRect, x: i32, y: i32) -> Option<Hit> {
    let track = track(rect);
    if track.width >= 12 && x >= track.x - 10 && x < track.x + track.width + 10
        && y >= track.y - 10 && y < track.y + track.height + 10 {
        return Some(Hit::Volume);
    }
    if contains(mute_rect(rect), x, y) {
        return Some(Hit::Mute);
    }
    for (index, action) in [Hit::Previous, Hit::PlayPause, Hit::Next].into_iter().enumerate() {
        if contains(button_rect(rect, index as i32), x, y) { return Some(action); }
    }
    None
}

#[derive(Default)]
pub struct Controls {
    capture: Option<(Hit, Option<f64>)>,
}

impl Controls {
    pub fn dragging(&self) -> bool { self.capture.is_some() }
    pub fn cancel(&mut self) { self.capture = None; }

    pub fn pointer(&mut self, event: Event, rect: TileRect, state: Option<&EntityState>) -> Option<Action> {
        if event.kind != EVENT_POINTER || !(1..=3).contains(&event.value) || !supports(rect) { return None; }
        let track = track(rect);
        if track.width < 12 { return None; }
        if event.value == PointerPhase::Press as u32 {
            self.capture = None;
            let target = hit(rect, event.x, event.y)?;
            let before = volume(state);
            if target == Hit::Volume && before.is_none() {
                return Some(Action::Message("Home Assistant or player volume unavailable"));
            }
            self.capture = Some((target, before));
        }
        let (target, before) = self.capture?;
        if target != Hit::Volume {
            if event.value != PointerPhase::Release as u32 { return Some(Action::Stay); }
            self.capture = None;
            if hit(rect, event.x, event.y) != Some(target) { return Some(Action::Stay); }
            let state = match state.filter(|state| !matches!(state.state.as_str(), "unavailable" | "unknown")) {
                Some(state) => state,
                None => return Some(Action::Message("Home Assistant or player unavailable")),
            };
            return Some(match target {
                Hit::Previous => Action::Command(Command::MediaPrevious),
                Hit::PlayPause => Action::Command(Command::MediaPlayPause),
                Hit::Next => Action::Command(Command::MediaNext),
                Hit::Mute => match &state.detail {
                    Some(EntityDetail::Media { muted: Some(muted), .. }) => Action::Command(Command::MediaMute(!muted)),
                    _ => Action::Message("Player mute state unavailable"),
                },
                Hit::Volume => unreachable!(),
            });
        }
        let before = before?;
        let value = (((i64::from(event.x) - i64::from(track.x)).clamp(0, i64::from(track.width)) * 100
            + i64::from(track.width) / 2) / i64::from(track.width)) as u8;
        if event.value != PointerPhase::Release as u32 { return Some(Action::Preview(value)); }
        self.capture = None;
        Some(if volume(state) == Some(before) {
            Action::Command(Command::MediaVolume(value))
        } else {
            Action::Message("Player volume changed while dragging; try again")
        })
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
    message: &'static str,
    artwork: (Option<Frame>, Option<i32>),
}

impl Popup {
    pub fn new(index: usize, tile: &Value) -> Self {
        Self { index, title: tile.get("title").and_then(Value::as_str).unwrap_or("Media").into(),
            controls: Controls::default(), message: "", drawn: None, preview_dirty: false }
    }
    pub fn layout(size: (u32, u32)) -> TileRect {
        let width = (size.0 as i32).min(520);
        let height = ((size.1 as i32) - 100).clamp(0, 420);
        TileRect { x: (size.0 as i32 - width) / 2, y: 58, width, height }
    }
    pub fn invalidate(&mut self) { self.drawn = None; }
    pub fn message(&mut self, message: &'static str) { self.message = message; }
    pub fn invalidate_preview(&mut self) { self.preview_dirty = true; }
    fn artwork_version(&self, previews: Option<&dyn PreviewAccess>) -> (Option<Frame>, Option<i32>) {
        let error = previews.and_then(|previews| previews.error(self.index));
        let frame = if error.is_none() {
            previews.and_then(|previews| previews.image(self.index)).map(|image| image.frame)
        } else { None };
        (frame, error)
    }
    pub fn needs_full_draw(&self, size: (u32, u32), base: u32) -> bool {
        self.drawn.as_ref().is_none_or(|old| old.size != size || old.base != base)
    }
    pub fn needs_lvgl_draw(&self, size: (u32, u32), state: Option<&EntityState>, base: u32,
        previews: Option<&dyn PreviewAccess>) -> bool {
        self.preview_dirty || self.needs_full_draw(size, base)
            || self.drawn.as_ref().is_some_and(|old| old.state.as_ref() != state
                || old.message != self.message || old.artwork != self.artwork_version(previews))
    }
    pub fn mark_drawn(&mut self, size: (u32, u32), state: Option<&EntityState>, base: u32,
        previews: Option<&dyn PreviewAccess>) {
        self.drawn = Some(Drawn { size, base, state: state.cloned(), message: self.message,
            artwork: self.artwork_version(previews) });
        self.preview_dirty = false;
    }
    fn chrome(&self, surface: &dyn Surface, size: (u32, u32), base: u32) -> Result<()> {
        surface.rectangle(0, 0, size.0, size.1, visual::BACKGROUND)?;
        surface.text(12, 12, 0xFFFFFF, "Media controls")?;
        surface.button(size.0 as i32 - 84, 8, 76, 36, base + CLOSE, 0x444444)?;
        surface.text(size.0 as i32 - 76, 16, 0xFFFFFF, "Back")?;
        Ok(())
    }
    fn body(&self, surface: &dyn Surface, fonts: &visual::Fonts<'_>, rect: TileRect, state: Option<&EntityState>,
        previews: Option<&dyn PreviewAccess>) -> Result<()> {
        if !supports(rect) {
            return surface.text(rect.x + 8, rect.y + 8, 0xFFFFFF, "Media controls need a larger display");
        }
        surface.rounded(rect, 0x2A1A3A, 10)?;
        surface.text(rect.x + rect.width / 2, rect.y + 12, 0xA7B2BD,
            &crate::fit_text(&self.title, rect.width / 2 - 8))?;
        visual::media_tile(surface, fonts, rect, &Value::Null, state)?;
        if let Some(art) = artwork(rect) {
            if let Some(error) = previews.and_then(|previews| previews.error(self.index)) {
                surface.text(art.x, art.y + 32, 0xA7B2BD,
                    &crate::fit_text(&alloc::format!("Art unavailable ({error})"), art.width))?;
            } else if let Some(image) = previews.and_then(|previews| previews.image(self.index)) {
                surface.image(art, self.index, &image)?;
            }
        }
        Ok(())
    }
    fn status(&self, surface: &dyn Surface, size: (u32, u32)) -> Result<()> {
        surface.rectangle(0, size.1 as i32 - 28, size.0, 28, visual::BACKGROUND)?;
        surface.text(12, size.1 as i32 - 24, 0xE2B96E, &crate::fit_text(self.message, size.0 as i32 - 24))
    }
    pub fn draw(&self, app: &App<'_>, fonts: &visual::Fonts<'_>, size: (u32, u32), state: Option<&EntityState>,
        base: u32, previews: Option<&dyn PreviewAccess>) -> Result<()> {
        app.redraw(true)?;
        let result = self.chrome(app, size, base).and_then(|()| self.body(app, fonts, Self::layout(size), state, previews))
            .and_then(|()| self.status(app, size));
        result.and(app.redraw(false))
    }
    pub fn draw_lvgl(
        &self, app: &App<'_>, transport: &mut hati_ipc::DocumentTransport<'_, crate::PendingEvents<'_>>,
        scene: &hati_ipc::LvglScene, size: (u32, u32), fonts: &visual::Fonts<'_>,
        state: Option<&EntityState>, base: u32, previews: Option<&dyn PreviewAccess>,
    ) -> Result<()> {
        if self.needs_full_draw(size, base) {
            let surface = visual::LvglSurface::at(app, scene, transport, 0, 0);
            self.chrome(&surface, size, base)?;
            surface.finish()?;
        }
        let rect = Self::layout(size);
        if self.needs_full_draw(size, base) || self.preview_dirty
            || self.drawn.as_ref().is_some_and(|old| old.state.as_ref() != state
                || old.artwork != self.artwork_version(previews)) {
            crate::climate::draw_group(app, transport, scene, BODY_SLOT, rect,
                |surface| self.body(surface, fonts, rect, state, previews))?;
        }
        if self.needs_full_draw(size, base) || self.drawn.as_ref().is_some_and(|old| old.message != self.message) {
            crate::climate::draw_group(app, transport, scene, 1, TileRect {
                x: 0, y: size.1 as i32 - 28, width: size.0 as i32, height: 28,
            }, |surface| self.status(surface, size))?;
        }
        Ok(())
    }
}
