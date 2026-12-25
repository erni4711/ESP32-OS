use esp32os_app::{EVENT_POINTER, Event};
use hati_core::{ha::{Command, EntityDetail, EntityState}, layout::TileRect};
use hati_ipc::PointerPhase;

pub fn track(rect: TileRect) -> TileRect {
    TileRect { x: rect.x + 72, y: rect.y + rect.height - 64, width: rect.width - 148, height: 12 }
}

pub fn label(rect: TileRect) -> TileRect {
    TileRect { x: rect.x + rect.width - 65, y: rect.y + rect.height - 71, width: 57, height: 26 }
}

fn volume(state: Option<&EntityState>) -> Option<f64> {
    let state = state.filter(|state| !matches!(state.state.as_str(), "unavailable" | "unknown"))?;
    let Some(EntityDetail::Media { volume, .. }) = &state.detail else { return None };
    volume.filter(|value| value.is_finite() && (0.0..=1.0).contains(value))
}

#[derive(Debug)]
pub enum Action {
    Preview(u8),
    Command(Command),
    Message(&'static str),
}

#[derive(Default)]
pub struct Controls {
    before: Option<f64>,
}

impl Controls {
    pub fn dragging(&self) -> bool { self.before.is_some() }

    pub fn pointer(&mut self, event: Event, rect: TileRect, state: Option<&EntityState>) -> Option<Action> {
        if event.kind != EVENT_POINTER || !(1..=3).contains(&event.value) { return None; }
        let track = track(rect);
        if track.width < 12 { return None; }
        if event.value == PointerPhase::Press as u32 {
            self.before = None;
            if event.x < track.x - 10 || event.x >= track.x + track.width + 10 ||
                event.y < track.y - 10 || event.y >= track.y + track.height + 10 {
                return None;
            }
            self.before = volume(state);
            if self.before.is_none() {
                return Some(Action::Message("Home Assistant or player volume unavailable"));
            }
        }
        let before = self.before?;
        let value = (((i64::from(event.x) - i64::from(track.x)).clamp(0, i64::from(track.width)) * 100
            + i64::from(track.width) / 2) / i64::from(track.width)) as u8;
        if event.value != PointerPhase::Release as u32 { return Some(Action::Preview(value)); }
        self.before = None;
        Some(if volume(state) == Some(before) {
            Action::Command(Command::MediaVolume(value))
        } else {
            Action::Message("Player volume changed while dragging; try again")
        })
    }
}
