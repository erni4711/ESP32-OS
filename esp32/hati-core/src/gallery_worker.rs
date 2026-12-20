//! Bounded control messages between Desktop and its Gallery worker.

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
const SD_HEADER: usize = 22;
pub const MAX_PREVIEW_PIXELS: usize = 30_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Message<'a> {
    Ready,
    StartSd { generation: u64, width: u16, height: u16, interval: u32, folder: &'a str },
    Stop { generation: u64 },
    Failure { generation: u64, error: i32 },
    OpenFailure { generation: u64, error: i32 },
    Open { generation: u64 },
    StopAll,
    Selection { generation: u64, index: u32 },
    Resume { generation: u64, index: u32 },
    FullscreenStart { generation: u64, index: u32, interval: u32, folder: &'a str },
    Acknowledge { generation: u64 },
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
        Message::Stop { generation } | Message::Open { generation } => generation != 0,
        Message::Selection { generation, index } | Message::Resume { generation, index } =>
            generation != 0 && (index as usize) < gallery::MAX_SD_IMAGES,
        Message::FullscreenStart { generation, index, interval, folder } =>
            generation != 0 && (index as usize) < gallery::MAX_SD_IMAGES
                && (1..=gallery::MAX_INTERVAL_SECONDS).contains(&interval) && valid_folder(folder),
        Message::Acknowledge { generation } => generation != 0,
        Message::Failure { generation, error } | Message::OpenFailure { generation, error } => generation != 0 && error < 0,
    }
}

pub fn encode(message: Message<'_>, output: &mut [u8]) -> Option<usize> {
    if !valid(message) { return None; }
    let (op, length) = match message {
        Message::Ready => (READY, 2),
        Message::StartSd { folder, .. } => (START_SD, SD_HEADER.checked_add(folder.len())?),
        Message::Stop { .. } => (STOP, 10),
        Message::Failure { .. } => (FAILURE, 14),
        Message::OpenFailure { .. } => (OPEN_FAILURE, 14),
        Message::Selection { .. } => (SELECTION, 14),
        Message::Resume { .. } => (RESUME, 14),
        Message::FullscreenStart { folder, .. } => (FULLSCREEN_START, SD_HEADER.checked_add(folder.len())?),
        Message::Acknowledge { .. } => (ACKNOWLEDGE, 10),
        Message::Open { .. } => (OPEN, 10),
        Message::StopAll => (STOP_ALL, 2),
    };
    if length > document_wire::MAX_FRAME { return None; }
    let out = output.get_mut(..length)?;
    out[0] = document_wire::VERSION;
    out[1] = op;
    match message {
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
    fn messages_round_trip_and_reject_invalid_fields() {
        let messages = [
            Message::Ready,
            Message::StartSd { generation: 1, width: 120, height: 80, interval: 10, folder: "photos/holiday" },
            Message::Stop { generation: 1 },
            Message::Failure { generation: 1, error: -9 },
            Message::OpenFailure { generation: 1, error: -9 },
            Message::Open { generation: 1 },
            Message::StopAll,
            Message::Selection { generation: 1, index: 3 },
            Message::Resume { generation: 1, index: 3 },
            Message::FullscreenStart { generation: 1, index: 3, interval: 10, folder: "photos" },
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
        assert!(encode(Message::Resume { generation: 1, index: gallery::MAX_SD_IMAGES as u32 }, &mut bytes).is_none());
    }
}
