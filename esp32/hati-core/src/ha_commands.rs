//! Experimental typed Home Assistant command requests.
use crate::document_client::Transport;
use crate::document_wire::{self, MAX_FRAME, VERSION};
use crate::ha::{self, Command, LightCommand};
use alloc::string::String;

pub const SEND: u8 = 45;

pub fn encode(epoch: u64, entity: &str, command: &Command, output: &mut [u8]) -> Option<usize> {
    if epoch == 0 {
        return None;
    }
    ha::validate_service_command(entity, command).ok()?;
    let entity_len = u8::try_from(entity.len()).ok()?;
    let (kind, parameter_len) = match command {
        Command::Light(LightCommand::TurnOn) => (0, 0),
        Command::Light(LightCommand::TurnOff) => (1, 0),
        Command::Light(LightCommand::Brightness(_)) => (2, 1),
        Command::Light(LightCommand::ColorTemperature(_)) => (3, 2),
        Command::Light(LightCommand::Rgb(..)) => (4, 3),
        Command::SceneRun => (5, 0),
        Command::ClimateTemperature(_) => (6, 8),
        Command::ClimateRange { .. } => (7, 16),
        Command::ClimateMode(mode) => (8, mode.len()),
        Command::MediaVolume(_) => (9, 1),
        Command::MediaPrevious => (10, 0),
        Command::MediaPlayPause => (11, 0),
        Command::MediaNext => (12, 0),
        Command::MediaMute(_) => (13, 1),
        Command::SelectOption(option) => (14, option.len().checked_add(1)?),
    };
    let length = 12usize.checked_add(entity.len())?.checked_add(parameter_len)?;
    if length > MAX_FRAME {
        return None;
    }
    let output = output.get_mut(..length)?;
    output[..4].copy_from_slice(&[VERSION, SEND, kind, entity_len]);
    output[4..12].copy_from_slice(&epoch.to_le_bytes());
    output[12..12 + entity.len()].copy_from_slice(entity.as_bytes());
    let parameters = &mut output[12 + entity.len()..];
    match command {
        Command::Light(LightCommand::Brightness(value)) => parameters[0] = *value,
        Command::Light(LightCommand::ColorTemperature(value)) => parameters.copy_from_slice(&value.to_le_bytes()),
        Command::Light(LightCommand::Rgb(r, g, b)) => parameters.copy_from_slice(&[*r, *g, *b]),
        Command::ClimateTemperature(value) => parameters.copy_from_slice(&value.to_le_bytes()),
        Command::ClimateRange { low, high } => {
            parameters[..8].copy_from_slice(&low.to_le_bytes());
            parameters[8..].copy_from_slice(&high.to_le_bytes());
        }
        Command::ClimateMode(mode) => parameters.copy_from_slice(mode.as_bytes()),
        Command::MediaVolume(value) => parameters[0] = *value,
        Command::MediaMute(value) => parameters[0] = u8::from(*value),
        Command::SelectOption(option) => {
            parameters[0] = u8::try_from(option.len()).ok()?;
            parameters[1..].copy_from_slice(option.as_bytes());
        }
        _ => {}
    }
    Some(length)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeError {
    Invalid,
    NoMemory,
}

pub fn decode(frame: &[u8]) -> Result<(u64, &str, Command), DecodeError> {
    if frame.len() < 12 || frame.len() > MAX_FRAME || frame[..2] != [VERSION, SEND] {
        return Err(DecodeError::Invalid);
    }
    let epoch = u64::from_le_bytes(frame[4..12].try_into().map_err(|_| DecodeError::Invalid)?);
    if epoch == 0 {
        return Err(DecodeError::Invalid);
    }
    let end = 12usize.checked_add(frame[3] as usize).ok_or(DecodeError::Invalid)?;
    let entity = core::str::from_utf8(frame.get(12..end).ok_or(DecodeError::Invalid)?).map_err(|_| DecodeError::Invalid)?;
    if !ha::valid_entity_id(entity) {
        return Err(DecodeError::Invalid);
    }
    let parameter = frame.get(end..).ok_or(DecodeError::Invalid)?;
    let command = match frame[2] {
        0 if parameter.is_empty() => Command::Light(LightCommand::TurnOn),
        1 if parameter.is_empty() => Command::Light(LightCommand::TurnOff),
        2 if parameter.len() == 1 => Command::Light(LightCommand::Brightness(parameter[0])),
        3 if parameter.len() == 2 => {
            Command::Light(LightCommand::ColorTemperature(u16::from_le_bytes(parameter.try_into().map_err(|_| DecodeError::Invalid)?)))
        }
        4 if parameter.len() == 3 => Command::Light(LightCommand::Rgb(parameter[0], parameter[1], parameter[2])),
        5 if parameter.is_empty() => Command::SceneRun,
        9 if parameter.len() == 1 => Command::MediaVolume(parameter[0]),
        10 if parameter.is_empty() => Command::MediaPrevious,
        11 if parameter.is_empty() => Command::MediaPlayPause,
        12 if parameter.is_empty() => Command::MediaNext,
        13 if parameter == [0] => Command::MediaMute(false),
        13 if parameter == [1] => Command::MediaMute(true),
        14 if !parameter.is_empty() && parameter[0] as usize == parameter.len() - 1 => {
            let option = core::str::from_utf8(&parameter[1..]).map_err(|_| DecodeError::Invalid)?;
            let mut owned = String::new();
            owned.try_reserve_exact(option.len()).map_err(|_| DecodeError::NoMemory)?;
            owned.push_str(option);
            Command::SelectOption(owned)
        }
        6 if parameter.len() == 8 => Command::ClimateTemperature(f64::from_le_bytes(parameter.try_into().map_err(|_| DecodeError::Invalid)?)),
        7 if parameter.len() == 16 => Command::ClimateRange {
            low: f64::from_le_bytes(parameter[..8].try_into().map_err(|_| DecodeError::Invalid)?),
            high: f64::from_le_bytes(parameter[8..].try_into().map_err(|_| DecodeError::Invalid)?),
        },
        8 => {
            let mode = core::str::from_utf8(parameter).map_err(|_| DecodeError::Invalid)?;
            if !ha::valid_hvac_mode(mode) || !entity.starts_with("climate.") {
                return Err(DecodeError::Invalid);
            }
            let mut owned = String::new();
            owned.try_reserve_exact(mode.len()).map_err(|_| DecodeError::NoMemory)?;
            owned.push_str(mode);
            Command::ClimateMode(owned)
        }
        _ => return Err(DecodeError::Invalid),
    };
    ha::validate_service_command(entity, &command).map_err(|_| DecodeError::Invalid)?;
    Ok((epoch, entity, command))
}

#[derive(Debug)]
pub enum ClientError<E> {
    Transport(E),
    Remote(i32),
    Protocol,
}

pub struct Client<T> {
    transport: T,
}

impl<T: Transport> Client<T> {
    pub fn new(transport: T) -> Self {
        Self { transport }
    }
    pub fn into_transport(self) -> T {
        self.transport
    }

    /// Success means queued, not executed. A lost reply has an uncertain outcome.
    pub fn send(&mut self, epoch: u64, entity: &str, command: &Command) -> Result<u64, ClientError<T::Error>> {
        let mut request = [0; MAX_FRAME];
        let length = encode(epoch, entity, command, &mut request).ok_or(ClientError::Protocol)?;
        let mut response = [0; MAX_FRAME];
        let size = self.transport.exchange(&request[..length], &mut response).map_err(ClientError::Transport)?;
        let frame = response.get(..size).ok_or(ClientError::Protocol)?;
        let (status, body) = document_wire::decode_response(frame, SEND).ok_or(ClientError::Protocol)?;
        if status < 0 && body.is_empty() {
            return Err(ClientError::Remote(status));
        }
        if status != 0 || body.len() != 8 {
            return Err(ClientError::Protocol);
        }
        let id = u64::from_le_bytes(body.try_into().map_err(|_| ClientError::Protocol)?);
        if id < 2 {
            return Err(ClientError::Protocol);
        }
        Ok(id)
    }
}

#[cfg(test)]
#[path = "ha_commands_tests.rs"]
mod tests;
