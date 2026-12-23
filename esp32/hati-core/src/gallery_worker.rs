//! Bounded control messages between Desktop and its Gallery/Camera workers.

use crate::{document_wire, gallery};

const READY: u8 = 67;
const START_SD: u8 = 68;
const STOP: u8 = 69;
const FAILURE: u8 = 70;
const OPEN: u8 = 71;
const STOP_ALL: u8 = 72;
const SELECTION: u8 = 73;
const RESUME: u8 = 74;
const FULLSCREEN_START: u8 = 75;
const ACKNOWLEDGE: u8 = 76;
const OPEN_FAILURE: u8 = 77;
const START_HA: u8 = 92;
const FULLSCREEN_HA: u8 = 93;
const SD_HEADER: usize = 22;
pub const MAX_PREVIEW_PIXELS: usize = 1280 * 800;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AppKind { Gallery, Camera }

impl AppKind {
    pub fn path(self) -> &'static str {
        match self { Self::Gallery => "/sys/apps/hati-gallery.eapp", Self::Camera => "/sys/apps/hati-camera.eapp" }
    }

    pub fn title(self) -> &'static str {
        match self { Self::Gallery => "HATi Gallery", Self::Camera => "HATi Camera" }
    }

    pub fn preview_endpoint(self) -> &'static str {
        match self { Self::Gallery => "hati.gallery.worker", Self::Camera => "hati.camera.worker" }
    }

    pub fn fullscreen_endpoint(self) -> &'static str {
        match self { Self::Gallery => "hati.gallery.fullscreen", Self::Camera => "hati.camera.fullscreen" }
    }

    pub fn settings(self, tile: &serde_json::Value) -> Result<gallery::Settings<'_>, gallery::Error> {
        if self == Self::Gallery { return gallery::settings(tile); }
        if tile.get("type").and_then(serde_json::Value::as_i64) != Some(crate::tile::TILE_CAMERA) {
            return Err(gallery::Error::InvalidRequest);
        }
        let entity = crate::tile::tile_entity(tile).filter(|entity| valid_camera(entity))
            .ok_or(gallery::Error::InvalidImageEntity)?;
        Ok(gallery::Settings { source: gallery::Source::ImageEntity(entity), interval_seconds: 2 })
    }

    pub fn accepts(self, source: gallery::Source<'_>) -> bool {
        self == Self::Gallery || matches!(source, gallery::Source::ImageEntity(entity) if valid_camera(entity))
    }
}

pub fn valid_camera(entity: &str) -> bool {
    entity.starts_with("camera.") && crate::ha::valid_entity_id(entity)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Message<'a> {
    Ready,
    StartSd { generation: u64, width: u16, height: u16, interval: u32, folder: &'a str },
    StartHa { generation: u64, width: u16, height: u16, interval: u32, source: gallery::Source<'a> },
    Stop { generation: u64 },
    Failure { generation: u64, error: i32 },
    OpenFailure { generation: u64, error: i32 },
    Open { generation: u64 },
    StopAll,
    Selection { generation: u64, index: u32 },
    Resume { generation: u64, index: u32 },
    FullscreenStart { generation: u64, index: u32, interval: u32, folder: &'a str },
    FullscreenHa { generation: u64, index: u32, interval: u32, source: gallery::Source<'a> },
    Acknowledge { generation: u64 },
}

fn ha_source(source: gallery::Source<'_>) -> Option<(u8, &str)> {
    match source {
        gallery::Source::ImageEntity(s) if crate::ha::valid_entity_id(s) => Some((1, s)),
        gallery::Source::MediaFolder(s) if gallery::valid_media_id(s) => Some((2, s)),
        _ => None,
    }
}

fn valid_folder(folder: &str) -> bool {
    !folder.is_empty() && folder.len() <= 1024 && !folder.starts_with('/') && !folder.ends_with('/')
        && !folder.contains(['\\', ':']) && !folder.chars().any(char::is_control)
        && folder.split('/').all(|part| !part.is_empty() && part != "." && !part.contains(".."))
}

fn valid(message: Message<'_>) -> bool {
    match message {
        Message::Ready | Message::StopAll => true,
        Message::StartSd { generation, width, height, interval, folder } =>
            generation != 0 && width != 0 && height != 0
                && (1..=gallery::MAX_INTERVAL_SECONDS).contains(&interval) && valid_folder(folder),
        Message::StartHa { generation, width, height, interval, source } =>
            generation != 0 && width != 0 && height != 0
                && (1..=gallery::MAX_INTERVAL_SECONDS).contains(&interval) && ha_source(source).is_some(),
        Message::Stop { generation } | Message::Open { generation } => generation != 0,
        Message::Selection { generation, index } | Message::Resume { generation, index } =>
            generation != 0 && (index as usize) < gallery::MAX_MEDIA_IMAGES,
        Message::FullscreenStart { generation, index, interval, folder } =>
            generation != 0 && (index as usize) < gallery::MAX_SD_IMAGES
                && (1..=gallery::MAX_INTERVAL_SECONDS).contains(&interval) && valid_folder(folder),
        Message::FullscreenHa { generation, index, interval, source } =>
            generation != 0 && (index as usize) < gallery::MAX_MEDIA_IMAGES
                && (!matches!(source, gallery::Source::ImageEntity(_)) || index == 0)
                && (1..=gallery::MAX_INTERVAL_SECONDS).contains(&interval) && ha_source(source).is_some(),
        Message::Acknowledge { generation } => generation != 0,
        Message::Failure { generation, error } | Message::OpenFailure { generation, error } => generation != 0 && error < 0,
    }
}

pub fn encode(message: Message<'_>, output: &mut [u8]) -> Option<usize> {
    if !valid(message) { return None; }
    let (op, length) = match message {
        Message::Ready => (READY, 2),
        Message::StartSd { folder, .. } => (START_SD, SD_HEADER.checked_add(folder.len())?),
        Message::StartHa { source, .. } => (START_HA, (SD_HEADER + 1).checked_add(ha_source(source)?.1.len())?),
        Message::Stop { .. } => (STOP, 10),
        Message::Failure { .. } => (FAILURE, 14),
        Message::OpenFailure { .. } => (OPEN_FAILURE, 14),
        Message::Selection { .. } => (SELECTION, 14),
        Message::Resume { .. } => (RESUME, 14),
        Message::FullscreenStart { folder, .. } => (FULLSCREEN_START, SD_HEADER.checked_add(folder.len())?),
        Message::FullscreenHa { source, .. } => (FULLSCREEN_HA, (SD_HEADER + 1).checked_add(ha_source(source)?.1.len())?),
        Message::Acknowledge { .. } => (ACKNOWLEDGE, 10),
        Message::Open { .. } => (OPEN, 10),
        Message::StopAll => (STOP_ALL, 2),
    };
    if length > document_wire::MAX_FRAME { return None; }
    let out = output.get_mut(..length)?;
    out[0] = document_wire::VERSION;
    out[1] = op;
    match message {
        Message::StartHa { generation, width, height, interval, source } => {
            out[2..10].copy_from_slice(&generation.to_le_bytes());
            out[10..12].copy_from_slice(&width.to_le_bytes());
            out[12..14].copy_from_slice(&height.to_le_bytes());
            out[14..18].copy_from_slice(&interval.to_le_bytes());
            let (kind, value) = ha_source(source)?;
            out[18..22].copy_from_slice(&(value.len() as u32).to_le_bytes());
            out[22] = kind;
            out[23..].copy_from_slice(value.as_bytes());
        }
        Message::FullscreenHa { generation, index, interval, source } => {
            out[2..10].copy_from_slice(&generation.to_le_bytes());
            out[10..14].copy_from_slice(&index.to_le_bytes());
            out[14..18].copy_from_slice(&interval.to_le_bytes());
            let (kind, value) = ha_source(source)?;
            out[18..22].copy_from_slice(&(value.len() as u32).to_le_bytes());
            out[22] = kind;
            out[23..].copy_from_slice(value.as_bytes());
        }
        Message::StartSd { generation, width, height, interval, folder } => {
            out[2..10].copy_from_slice(&generation.to_le_bytes());
            out[10..12].copy_from_slice(&width.to_le_bytes());
            out[12..14].copy_from_slice(&height.to_le_bytes());
            out[14..18].copy_from_slice(&interval.to_le_bytes());
            out[18..22].copy_from_slice(&(folder.len() as u32).to_le_bytes());
            out[22..].copy_from_slice(folder.as_bytes());
        }
        Message::Stop { generation } | Message::Open { generation } | Message::Acknowledge { generation } =>
            out[2..10].copy_from_slice(&generation.to_le_bytes()),
        Message::Failure { generation, error } | Message::OpenFailure { generation, error } => {
            out[2..10].copy_from_slice(&generation.to_le_bytes());
            out[10..14].copy_from_slice(&error.to_le_bytes());
        }
        Message::Selection { generation, index } | Message::Resume { generation, index } => {
            out[2..10].copy_from_slice(&generation.to_le_bytes());
            out[10..14].copy_from_slice(&index.to_le_bytes());
        }
        Message::FullscreenStart { generation, index, interval, folder } => {
            out[2..10].copy_from_slice(&generation.to_le_bytes());
            out[10..14].copy_from_slice(&index.to_le_bytes());
            out[14..18].copy_from_slice(&interval.to_le_bytes());
            out[18..22].copy_from_slice(&(folder.len() as u32).to_le_bytes());
            out[22..].copy_from_slice(folder.as_bytes());
        }
        Message::Ready | Message::StopAll => {}
    }
    Some(length)
}

pub fn decode(bytes: &[u8]) -> Option<Message<'_>> {
    if bytes.len() < 2 || bytes.len() > document_wire::MAX_FRAME || bytes[0] != document_wire::VERSION {
        return None;
    }
    let message = match bytes[1] {
        START_HA | FULLSCREEN_HA if bytes.len() >= SD_HEADER + 1 => {
            let generation = u64::from_le_bytes(bytes[2..10].try_into().ok()?);
            let interval = u32::from_le_bytes(bytes[14..18].try_into().ok()?);
            let length = u32::from_le_bytes(bytes[18..22].try_into().ok()?) as usize;
            if length != bytes.len() - SD_HEADER - 1 { return None; }
            let value = core::str::from_utf8(&bytes[23..]).ok()?;
            let source = match bytes[22] {
                1 => gallery::Source::ImageEntity(value),
                2 => gallery::Source::MediaFolder(value),
                _ => return None,
            };
            if bytes[1] == START_HA {
                Message::StartHa { generation, interval, source,
                    width: u16::from_le_bytes(bytes[10..12].try_into().ok()?),
                    height: u16::from_le_bytes(bytes[12..14].try_into().ok()?) }
            } else {
                Message::FullscreenHa { generation, interval, source,
                    index: u32::from_le_bytes(bytes[10..14].try_into().ok()?) }
            }
        }
        READY if bytes.len() == 2 => Message::Ready,
        STOP_ALL if bytes.len() == 2 => Message::StopAll,
        START_SD if bytes.len() >= SD_HEADER => {
            let generation = u64::from_le_bytes(bytes[2..10].try_into().ok()?);
            let width = u16::from_le_bytes(bytes[10..12].try_into().ok()?);
            let height = u16::from_le_bytes(bytes[12..14].try_into().ok()?);
            let interval = u32::from_le_bytes(bytes[14..18].try_into().ok()?);
            let length = u32::from_le_bytes(bytes[18..22].try_into().ok()?) as usize;
            if length != bytes.len() - SD_HEADER { return None; }
            let folder = core::str::from_utf8(&bytes[SD_HEADER..]).ok()?;
            Message::StartSd { generation, width, height, interval, folder }
        }
        STOP | OPEN | ACKNOWLEDGE if bytes.len() == 10 => {
            let generation = u64::from_le_bytes(bytes[2..10].try_into().ok()?);
            match bytes[1] {
                STOP => Message::Stop { generation },
                OPEN => Message::Open { generation },
                _ => Message::Acknowledge { generation },
            }
        }
        FAILURE | OPEN_FAILURE if bytes.len() == 14 => {
            let generation = u64::from_le_bytes(bytes[2..10].try_into().ok()?);
            let error = i32::from_le_bytes(bytes[10..14].try_into().ok()?);
            if bytes[1] == FAILURE { Message::Failure { generation, error } }
            else { Message::OpenFailure { generation, error } }
        }
        SELECTION | RESUME if bytes.len() == 14 => {
            let generation = u64::from_le_bytes(bytes[2..10].try_into().ok()?);
            let index = u32::from_le_bytes(bytes[10..14].try_into().ok()?);
            if bytes[1] == SELECTION { Message::Selection { generation, index } }
            else { Message::Resume { generation, index } }
        }
        FULLSCREEN_START if bytes.len() >= SD_HEADER => {
            let generation = u64::from_le_bytes(bytes[2..10].try_into().ok()?);
            let index = u32::from_le_bytes(bytes[10..14].try_into().ok()?);
            let interval = u32::from_le_bytes(bytes[14..18].try_into().ok()?);
            let length = u32::from_le_bytes(bytes[18..22].try_into().ok()?) as usize;
            if length != bytes.len() - SD_HEADER { return None; }
            let folder = core::str::from_utf8(&bytes[SD_HEADER..]).ok()?;
            Message::FullscreenStart { generation, index, interval, folder }
        }
        _ => return None,
    };
    valid(message).then_some(message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camera_settings_preserve_type_18_and_require_camera_entities() {
        for tile in [
            serde_json::json!({"type":18,"entity_id":"camera.front"}),
            serde_json::json!({"type":18,"camera_entity":"camera.front"}),
        ] {
            let settings = AppKind::Camera.settings(&tile).unwrap();
            assert_eq!(settings.source, gallery::Source::ImageEntity("camera.front"));
            assert_eq!(settings.interval_seconds, 2);
            assert!(AppKind::Gallery.settings(&tile).is_err());
        }
        for tile in [
            serde_json::json!({"type":18,"entity_id":"sensor.front","camera_entity":"camera.front"}),
            serde_json::json!({"type":18,"entity_id":"camera.front/other"}),
            serde_json::json!({"type":22,"entity_id":"camera.front"}),
            serde_json::json!({"type":18}),
        ] {
            assert!(AppKind::Camera.settings(&tile).is_err());
        }
        assert!(!AppKind::Camera.accepts(gallery::Source::MediaFolder("media-source://")));
        assert!(!AppKind::Camera.accepts(gallery::Source::SdFolder("gallery")));
    }

    #[test]
    fn messages_round_trip_and_reject_invalid_fields() {
        let messages = [
            Message::Ready,
            Message::StartSd { generation: 1, width: 120, height: 80, interval: 10, folder: "photos/holiday" },
            Message::StartHa { generation: 2, width: 80, height: 120, interval: 5, source: gallery::Source::ImageEntity("camera.garden") },
            Message::StartHa { generation: 3, width: 80, height: 120, interval: 5, source: gallery::Source::MediaFolder("media-source://photos") },
            Message::Stop { generation: 1 },
            Message::Failure { generation: 1, error: -9 },
            Message::OpenFailure { generation: 1, error: -9 },
            Message::Open { generation: 1 },
            Message::StopAll,
            Message::Selection { generation: 1, index: 3 },
            Message::Resume { generation: 1, index: 3 },
            Message::FullscreenStart { generation: 1, index: 3, interval: 10, folder: "photos" },
            Message::FullscreenHa { generation: 3, index: 200, interval: 10, source: gallery::Source::MediaFolder("media-source://photos") },
            Message::FullscreenHa { generation: 2, index: 0, interval: 10, source: gallery::Source::ImageEntity("camera.garden") },
            Message::Acknowledge { generation: 1 },
        ];
        let mut bytes = [0; document_wire::MAX_FRAME];
        for message in messages {
            let size = encode(message, &mut bytes).unwrap();
            assert_eq!(decode(&bytes[..size]), Some(message));
            assert!(encode(message, &mut bytes[..size - 1]).is_none());
            assert!(decode(&bytes[..size - 1]).is_none());
        }
        for folder in ["", "/photos", "a/../b", "a\\b", "a//b", "a:", "."] {
            assert!(encode(Message::StartSd { generation: 1, width: 1, height: 1, interval: 1, folder }, &mut bytes).is_none());
        }
        assert!(encode(Message::Failure { generation: 1, error: 0 }, &mut bytes).is_none());
        assert!(encode(Message::Stop { generation: 0 }, &mut bytes).is_none());
        assert!(encode(Message::Resume { generation: 1, index: gallery::MAX_MEDIA_IMAGES as u32 }, &mut bytes).is_none());
        for source in [gallery::Source::SdFolder("photos"), gallery::Source::ImageEntity("invalid"),
            gallery::Source::MediaFolder("https://example.test/")] {
            assert!(encode(Message::StartHa { generation: 1, width: 1, height: 1, interval: 1, source }, &mut bytes).is_none());
        }
        assert!(encode(Message::FullscreenHa { generation: 1, index: 1, interval: 1,
            source: gallery::Source::ImageEntity("camera.garden") }, &mut bytes).is_none());
    }
}
