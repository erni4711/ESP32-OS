//! Home Assistant WebSocket messages used by the experimental HATi panel.

use alloc::{borrow::ToOwned, string::String, vec::Vec};
use core::fmt::{self, Write};
use serde_json::Value;
#[cfg(test)]
use alloc::string::ToString;
#[cfg(test)]
use serde_json::json;

pub const MAX_MESSAGE_BYTES: usize = 32 * 1024;
pub const MAX_CA_CERTIFICATE_BYTES: usize = 8192;
const MAX_ENTITY_ID_BYTES: usize = 255;

/// Check the stored trust anchor's size and PEM envelope before TLS parsing.
pub fn valid_ca_certificate(bytes: &[u8]) -> bool {
    bytes.len() <= MAX_CA_CERTIFICATE_BYTES
        && bytes.starts_with(b"-----BEGIN CERTIFICATE-----")
        && bytes.windows(b"-----END CERTIFICATE-----".len()).any(|part| part == b"-----END CERTIFICATE-----")
        && !bytes.contains(&0)
}

#[derive(Debug, Clone, PartialEq)]
pub struct EntityState {
    pub entity_id: String,
    pub state: String,
    pub unit: Option<String>,
    pub brightness: Option<u8>,
    pub color_temperature: Option<u16>,
    pub rgb: Option<[u8; 3]>,
    pub climate: Option<ClimateState>,
    pub detail: Option<EntityDetail>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum EntityDetail {
    Weather { temperature: Option<f64>, condition: String },
    DailyForecast(Vec<ForecastDay>),
    HourlyForecast(Vec<ForecastHour>),
    Media { title: String, artist: String, volume: Option<f64>, muted: Option<bool> },
    Select { options: Vec<String> },
}

#[derive(Debug, Clone, PartialEq)]
pub struct ForecastDay {
    pub timestamp: i64,
    pub low: f64,
    pub high: f64,
    pub icon: String,
    pub precipitation: Option<f64>,
    pub probability: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ForecastHour {
    pub timestamp: i64,
    pub temperature: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ClimateState {
    pub current_temperature: Option<f64>,
    pub temperature: Option<f64>,
    pub target_temp_low: Option<f64>,
    pub target_temp_high: Option<f64>,
    pub min_temp: Option<f64>,
    pub max_temp: Option<f64>,
    pub target_temp_step: Option<f64>,
    pub action: Option<String>,
    pub modes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    AuthRequired,
    AuthOk,
    AuthInvalid,
    StateChanged { subscription: u64, entity_id: String, state: Option<EntityState> },
    Result { id: u64, success: bool },
    Pong { id: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageHeader {
    AuthRequired,
    AuthOk,
    AuthInvalid,
    StateChanged { subscription: u64 },
    Result { id: u64, success: bool },
    Pong { id: u64 },
}

impl Message {
    pub fn header(&self) -> MessageHeader {
        match self {
            Self::AuthRequired => MessageHeader::AuthRequired,
            Self::AuthOk => MessageHeader::AuthOk,
            Self::AuthInvalid => MessageHeader::AuthInvalid,
            Self::StateChanged { subscription, .. } => MessageHeader::StateChanged { subscription: *subscription },
            Self::Result { id, success } => MessageHeader::Result { id: *id, success: *success },
            Self::Pong { id } => MessageHeader::Pong { id: *id },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtocolError {
    TooLarge,
    NoMemory,
    InvalidJson,
    InvalidMessage,
    InvalidEntity,
    InvalidCommand,
}

fn try_text(value: &str) -> Result<String, ProtocolError> {
    let mut result = String::new();
    result.try_reserve_exact(value.len()).map_err(|_| ProtocolError::NoMemory)?;
    result.push_str(value);
    Ok(result)
}

fn try_text_prefix(value: &str, chars: usize) -> Result<String, ProtocolError> {
    let end = value.char_indices().nth(chars).map_or(value.len(), |(offset, _)| offset);
    try_text(&value[..end])
}

fn try_push<T>(values: &mut Vec<T>, value: T) -> Result<(), ProtocolError> {
    values.try_reserve(1).map_err(|_| ProtocolError::NoMemory)?;
    values.push(value);
    Ok(())
}

pub fn valid_entity_id(entity: &str) -> bool {
    if entity.len() > MAX_ENTITY_ID_BYTES {
        return false;
    }
    let Some((domain, name)) = entity.split_once('.') else { return false };
    !domain.is_empty()
        && !name.is_empty()
        && domain
            .bytes()
            .chain(name.bytes())
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

#[derive(Clone, Copy)]
enum JsonRef<'a> {
    Serde(&'a Value),
    Bounded(&'a crate::ha_entity_json::Value),
}

impl<'a> JsonRef<'a> {
    fn is_object(self) -> bool {
        match self {
            Self::Serde(value) => value.is_object(),
            Self::Bounded(value) => matches!(value, crate::ha_entity_json::Value::Object(_)),
        }
    }

    fn is_null(self) -> bool {
        match self {
            Self::Serde(value) => value.is_null(),
            Self::Bounded(value) => matches!(value, crate::ha_entity_json::Value::Null),
        }
    }

    fn as_str(self) -> Option<&'a str> {
        match self {
            Self::Serde(value) => value.as_str(),
            Self::Bounded(value) => value.as_str(),
        }
    }

    fn as_i64(self) -> Option<i64> {
        match self {
            Self::Serde(value) => value.as_i64(),
            Self::Bounded(value) => value.as_i64(),
        }
    }

    fn as_u64(self) -> Option<u64> {
        match self {
            Self::Serde(value) => value.as_u64(),
            Self::Bounded(value) => value.as_u64(),
        }
    }

    fn as_f64(self) -> Option<f64> {
        match self {
            Self::Serde(value) => value.as_f64(),
            Self::Bounded(value) => value.as_f64(),
        }
    }

    fn as_bool(self) -> Option<bool> {
        match self {
            Self::Serde(value) => value.as_bool(),
            Self::Bounded(value) => value.as_bool(),
        }
    }

    fn get(self, name: &str) -> Option<Self> {
        match self {
            Self::Serde(value) => value.get(name).map(Self::Serde),
            Self::Bounded(value) => value.get(name).map(Self::Bounded),
        }
    }

    fn as_array(self) -> Option<JsonArray<'a>> {
        match self {
            Self::Serde(value) => value.as_array().map(|values| JsonArray::Serde(values.as_slice())),
            Self::Bounded(value) => value.as_array().map(JsonArray::Bounded),
        }
    }
}

#[derive(Clone, Copy)]
enum JsonArray<'a> {
    Serde(&'a [Value]),
    Bounded(&'a [crate::ha_entity_json::Value]),
}

impl<'a> JsonArray<'a> {
    fn len(self) -> usize {
        match self {
            Self::Serde(values) => values.len(),
            Self::Bounded(values) => values.len(),
        }
    }

    fn get(self, index: usize) -> Option<JsonRef<'a>> {
        match self {
            Self::Serde(values) => values.get(index).map(JsonRef::Serde),
            Self::Bounded(values) => values.get(index).map(JsonRef::Bounded),
        }
    }

    fn first(self) -> Option<JsonRef<'a>> {
        self.get(0)
    }

    fn iter(self) -> JsonArrayIter<'a> {
        JsonArrayIter { values: self, index: 0 }
    }
}

struct JsonArrayIter<'a> {
    values: JsonArray<'a>,
    index: usize,
}

impl<'a> Iterator for JsonArrayIter<'a> {
    type Item = JsonRef<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        let value = self.values.get(self.index)?;
        self.index += 1;
        Some(value)
    }
}

fn weather_number(value: JsonRef<'_>) -> Option<f64> {
    let number = match value {
        JsonRef::Serde(value) => match value {
            Value::String(value) => value.parse().ok(),
            Value::Object(object) => ["1h", "3h", "24h", "amount"].iter()
                .find_map(|key| object.get(*key).map(JsonRef::Serde).and_then(weather_number)),
            _ => value.as_f64(),
        },
        JsonRef::Bounded(value) => match value {
            crate::ha_entity_json::Value::String(value) => value.parse().ok(),
            crate::ha_entity_json::Value::Object(_) => ["1h", "3h", "24h", "amount"].iter()
                .find_map(|key| value.get(*key).map(JsonRef::Bounded).and_then(weather_number)),
            _ => value.as_f64(),
        },
    }?;
    number.is_finite().then_some(number)
}

fn entity_fields(value: &Value) -> Result<(&str, &str), ProtocolError> {
    entity_fields_ref(JsonRef::Serde(value))
}

fn entity_fields_ref(value: JsonRef<'_>) -> Result<(&str, &str), ProtocolError> {
    let entity_id = value.get("entity_id").and_then(JsonRef::as_str).ok_or(ProtocolError::InvalidMessage)?;
    let state = value.get("state").and_then(JsonRef::as_str).ok_or(ProtocolError::InvalidMessage)?;
    if !valid_entity_id(entity_id) {
        return Err(ProtocolError::InvalidEntity);
    }
    Ok((entity_id, state))
}

pub(crate) fn entity_state(value: &Value) -> Result<EntityState, ProtocolError> {
    let (entity_id, state) = entity_fields(value)?;
    entity_state_fields(entity_id, state, value.get("attributes").map(Attributes::Json))
}

#[derive(Clone, Copy)]
pub(crate) enum Attributes<'a> {
    Json(&'a Value),
    #[cfg_attr(feature = "desktop-preview", allow(dead_code))]
    Bounded(&'a [(String, crate::ha_entity_json::Value)]),
}

impl<'a> Attributes<'a> {
    fn get(self, name: &str) -> Option<JsonRef<'a>> {
        match self {
            Self::Json(value) => value.get(name).map(JsonRef::Serde),
            Self::Bounded(entries) => entries.binary_search_by(|(key, _)| key.as_str().cmp(name))
                .ok().map(|index| JsonRef::Bounded(&entries[index].1)),
        }
    }
}

pub(crate) fn entity_state_fields(
    entity_id: &str, state: &str, attributes: Option<Attributes<'_>>,
) -> Result<EntityState, ProtocolError> {
    let unit = attributes
        .and_then(|attributes| attributes.get("native_temperature_unit")
            .or_else(|| attributes.get("temperature_unit"))
            .or_else(|| attributes.get("unit_of_measurement")))
        .and_then(JsonRef::as_str)
        .map(try_text).transpose()?;
    let brightness = attributes
        .and_then(|attributes| attributes.get("brightness"))
        .and_then(JsonRef::as_u64)
        .and_then(|value| u8::try_from(value).ok());
    let color_temperature = attributes
        .and_then(|attributes| attributes.get("color_temp_kelvin"))
        .and_then(JsonRef::as_u64)
        .and_then(|value| u16::try_from(value).ok());
    let rgb = attributes
        .and_then(|attributes| attributes.get("rgb_color"))
        .and_then(JsonRef::as_array)
        .filter(|rgb| rgb.len() == 3)
        .and_then(|rgb| {
            Some([
                u8::try_from(rgb.get(0)?.as_u64()?).ok()?,
                u8::try_from(rgb.get(1)?.as_u64()?).ok()?,
                u8::try_from(rgb.get(2)?.as_u64()?).ok()?,
            ])
        });
    let climate = if entity_id.starts_with("climate.") {
        let number = |name| {
            attributes.and_then(|a| a.get(name)).and_then(JsonRef::as_f64).filter(|n| n.is_finite())
        };
        let action = attributes
            .and_then(|a| a.get("hvac_action"))
            .and_then(JsonRef::as_str)
            .filter(|action| valid_hvac_mode(action))
            .map(try_text).transpose()?;
        let mut modes = Vec::new();
        if let Some(input) = attributes.and_then(|a| a.get("hvac_modes")).and_then(JsonRef::as_array) {
            for mode in input.iter().filter_map(JsonRef::as_str).filter(|mode| valid_hvac_mode(mode)).take(16) {
                try_push(&mut modes, try_text(mode)?)?;
            }
        }
        Some(ClimateState {
            current_temperature: number("current_temperature"),
            temperature: number("temperature"),
            target_temp_low: number("target_temp_low"),
            target_temp_high: number("target_temp_high"),
            min_temp: number("min_temp"),
            max_temp: number("max_temp"),
            target_temp_step: number("target_temp_step"),
            action,
            modes,
        })
    } else {
        None
    };
    let detail = if entity_id.starts_with("weather.") {
        let temperature = attributes.and_then(|a| a.get("native_temperature").or_else(|| a.get("temperature")))
            .and_then(JsonRef::as_f64).filter(|n| n.is_finite());
        let condition = try_text_prefix(attributes.and_then(|a| a.get("condition")).and_then(JsonRef::as_str)
            .filter(|s| !s.is_empty()).unwrap_or(state), 64)?;
        Some(EntityDetail::Weather { temperature, condition })
    } else if entity_id == "sensor.owm_onecall_daily" {
        if let Some(days) = attributes.and_then(|a| a.get("daily")).and_then(JsonRef::as_array) {
            let mut output = Vec::new();
            for day in days.iter().take(8) {
                let fields = (|| {
                    let temperature = day.get("temp")?;
                    let low = temperature.get("min")?.as_f64()?;
                    let high = temperature.get("max")?.as_f64()?;
                    let timestamp = day.get("dt")?.as_i64()?;
                    (low.is_finite() && high.is_finite() && (1..=4_102_444_800).contains(&timestamp))
                        .then_some((low, high, timestamp))
                })();
                let Some((low, high, timestamp)) = fields else { continue };
                let icon = try_text_prefix(day.get("weather").and_then(JsonRef::as_array).and_then(JsonArray::first)
                    .and_then(|weather| weather.get("icon")).and_then(JsonRef::as_str).unwrap_or(""), 8)?;
                let precipitation = ["precipitation", "rain", "snow"].iter()
                    .find_map(|key| day.get(*key).and_then(weather_number))
                    .filter(|value| *value >= 0.0);
                let probability = day.get("precipitation_probability").and_then(weather_number)
                    .or_else(|| day.get("pop").and_then(weather_number))
                    .map(|value| if value <= 1.0 { value * 100.0 } else { value })
                    .filter(|value| (0.0..=100.0).contains(value));
                try_push(&mut output, ForecastDay { timestamp, low, high, icon, precipitation, probability })?;
            }
            Some(EntityDetail::DailyForecast(output))
        } else {
            None
        }
    } else if entity_id == "sensor.owm_onecall_hourly" {
        if let Some(hours) = attributes.and_then(|a| a.get("hourly")).and_then(JsonRef::as_array) {
            let mut output = Vec::new();
            for hour in hours.iter().take(48) {
                let Some(timestamp) = hour.get("dt").and_then(JsonRef::as_i64)
                    .filter(|timestamp| (1..=4_102_444_800).contains(timestamp)) else { continue };
                let Some(temperature) = hour.get("temp").and_then(weather_number) else { continue };
                try_push(&mut output, ForecastHour { timestamp, temperature })?;
            }
            Some(EntityDetail::HourlyForecast(output))
        } else {
            None
        }
    } else if entity_id.starts_with("select.") {
        attributes
            .and_then(|attributes| attributes.get("options"))
            .and_then(JsonRef::as_array)
            .map(|options| {
                let mut values = Vec::new();
                for option in options.iter() {
                    if let Some(value) = option.as_str() {
                        try_push(&mut values, try_text_prefix(value, 96)?)?;
                    }
                }
                Ok(EntityDetail::Select { options: values })
            })
            .transpose()?
    } else if entity_id.starts_with("media_player.") {
        let text = |name| attributes.and_then(|a| a.get(name)).and_then(JsonRef::as_str)
            .unwrap_or("");
        let volume = attributes.and_then(|a| a.get("volume_level")).and_then(JsonRef::as_f64)
            .filter(|n| n.is_finite() && (0.0..=1.0).contains(n));
        Some(EntityDetail::Media {
            title: try_text_prefix(text("media_title"), 96)?,
            artist: try_text_prefix(text("media_artist"), 96)?,
            volume,
            muted: attributes.and_then(|a| a.get("is_volume_muted")).and_then(JsonRef::as_bool),
        })
    } else {
        None
    };
    Ok(EntityState {
        entity_id: try_text(entity_id)?, state: try_text(state)?, unit, brightness, color_temperature, rgb,
        climate, detail,
    })
}

pub(crate) fn valid_hvac_mode(mode: &str) -> bool {
    !mode.is_empty() && mode.len() <= 32 && mode.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
}

fn valid_option(option: &str) -> bool {
    !option.is_empty()
        && option.len() <= 96
        && option.chars().all(|character| !character.is_control() && !matches!(character, '"' | '\\'))
}

fn header(value: JsonRef<'_>) -> Result<Option<MessageHeader>, ProtocolError> {
    let kind = value.get("type").and_then(JsonRef::as_str).ok_or(ProtocolError::InvalidMessage)?;
    let id = || value.get("id").and_then(JsonRef::as_u64).filter(|id| *id != 0).ok_or(ProtocolError::InvalidMessage);
    let message = match kind {
        "auth_required" => MessageHeader::AuthRequired,
        "auth_ok" => MessageHeader::AuthOk,
        "auth_invalid" => MessageHeader::AuthInvalid,
        "pong" => MessageHeader::Pong { id: id()? },
        "result" => MessageHeader::Result {
            id: id()?,
            success: value.get("success").and_then(JsonRef::as_bool).ok_or(ProtocolError::InvalidMessage)?,
        },
        "event" => {
            let event = value.get("event").filter(|value| value.is_object()).ok_or(ProtocolError::InvalidMessage)?;
            if event.get("event_type").and_then(JsonRef::as_str) != Some("state_changed") {
                return Ok(None);
            }
            let data = event.get("data").filter(|value| value.is_object()).ok_or(ProtocolError::InvalidMessage)?;
            let entity_id = data.get("entity_id").and_then(JsonRef::as_str).ok_or(ProtocolError::InvalidMessage)?;
            if !valid_entity_id(entity_id) {
                return Err(ProtocolError::InvalidEntity);
            }
            match data.get("new_state") {
                Some(state) if state.is_null() => {}
                Some(state) => {
                    let (state_entity, _) = entity_fields_ref(state)?;
                    if state_entity != entity_id {
                        return Err(ProtocolError::InvalidMessage);
                    }
                }
                None => return Err(ProtocolError::InvalidMessage),
            }
            MessageHeader::StateChanged { subscription: id()? }
        }
        _ => return Ok(None),
    };
    Ok(Some(message))
}

/// Validate a message without allocating decoded tile state.
pub fn parse_message_header(data: &[u8]) -> Result<Option<MessageHeader>, ProtocolError> {
    let value = crate::ha_entity_json::header_from_slice(data).map_err(|error| match error {
        crate::ha_entity_json::Error::Invalid => ProtocolError::InvalidJson,
        crate::ha_entity_json::Error::TooLarge => ProtocolError::TooLarge,
        crate::ha_entity_json::Error::NoMemory => ProtocolError::NoMemory,
    })?;
    header(JsonRef::Bounded(&value))
}

/// Parse one bounded WebSocket message; unrelated event types are ignored.
pub fn parse_message(data: &[u8]) -> Result<Option<Message>, ProtocolError> {
    if data.len() > MAX_MESSAGE_BYTES { return Err(ProtocolError::TooLarge); }
    let value: Value = serde_json::from_slice(data).map_err(|_| ProtocolError::InvalidJson)?;
    Ok(match header(JsonRef::Serde(&value))? {
        None => None,
        Some(MessageHeader::AuthRequired) => Some(Message::AuthRequired),
        Some(MessageHeader::AuthOk) => Some(Message::AuthOk),
        Some(MessageHeader::AuthInvalid) => Some(Message::AuthInvalid),
        Some(MessageHeader::Pong { id }) => Some(Message::Pong { id }),
        Some(MessageHeader::Result { id, success }) => Some(Message::Result { id, success }),
        Some(MessageHeader::StateChanged { subscription }) => {
            let data = value.get("event").and_then(|event| event.get("data")).ok_or(ProtocolError::InvalidMessage)?;
            let entity_id = data.get("entity_id").and_then(Value::as_str).ok_or(ProtocolError::InvalidMessage)?;
            let state = match data.get("new_state") {
                Some(Value::Null) => None,
                Some(state) => Some(entity_state(state)?),
                None => return Err(ProtocolError::InvalidMessage),
            };
            Some(Message::StateChanged { subscription, entity_id: entity_id.to_owned(), state })
        }
    })
}

/// Validate a complete state response without decoding its optional tile attributes.
pub fn validate_initial_state(data: &[u8], expected_entity: &str) -> Result<(), ProtocolError> {
    if data.len() > MAX_MESSAGE_BYTES { return Err(ProtocolError::TooLarge); }
    let value: Value = serde_json::from_slice(data).map_err(|_| ProtocolError::InvalidJson)?;
    let (entity_id, _) = entity_fields(&value)?;
    if entity_id != expected_entity { return Err(ProtocolError::InvalidMessage); }
    Ok(())
}

/// Parse the bounded response to `/api/states/<entity_id>`.
pub fn parse_initial_state(data: &[u8], expected_entity: &str) -> Result<EntityState, ProtocolError> {
    if data.len() > MAX_MESSAGE_BYTES {
        return Err(ProtocolError::TooLarge);
    }
    let value = serde_json::from_slice(data).map_err(|_| ProtocolError::InvalidJson)?;
    let state = entity_state(&value)?;
    if state.entity_id != expected_entity {
        return Err(ProtocolError::InvalidMessage);
    }
    Ok(state)
}

pub fn auth_message(token: &str) -> Result<String, ProtocolError> {
    if token.is_empty() || token.len() > 255 || !token.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(ProtocolError::InvalidCommand);
    }
    const PREFIX: &str = r#"{"access_token":""#;
    const SUFFIX: &str = r#"","type":"auth"}"#;
    let mut output = String::new();
    output.try_reserve_exact(PREFIX.len() + token.len() * 2 + SUFFIX.len())
        .map_err(|_| ProtocolError::NoMemory)?;
    output.push_str(PREFIX);
    push_json_graphic(&mut output, token);
    output.push_str(SUFFIX);
    Ok(output)
}

pub(crate) fn push_json_graphic(output: &mut String, value: &str) {
    for byte in value.bytes() {
        if matches!(byte, b'"' | b'\\') {
            output.push('\\');
        }
        output.push(char::from(byte));
    }
}

pub fn subscribe_message(id: u64) -> Result<String, ProtocolError> {
    if id == 0 {
        return Err(ProtocolError::InvalidCommand);
    }
    const PREFIX: &str = r#"{"event_type":"state_changed","id":"#;
    const SUFFIX: &str = r#","type":"subscribe_events"}"#;
    let mut output = String::new();
    output.try_reserve_exact(PREFIX.len() + 20 + SUFFIX.len()).map_err(|_| ProtocolError::NoMemory)?;
    output.push_str(PREFIX);
    write!(output, "{id}").map_err(|_| ProtocolError::InvalidCommand)?;
    output.push_str(SUFFIX);
    Ok(output)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LightCommand {
    TurnOn,
    TurnOff,
    Brightness(u8),
    ColorTemperature(u16),
    Rgb(u8, u8, u8),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Light(LightCommand),
    SceneRun,
    ClimateTemperature(f64),
    ClimateRange { low: f64, high: f64 },
    ClimateMode(String),
    SelectOption(String),
    MediaVolume(u8),
    MediaPrevious,
    MediaPlayPause,
    MediaNext,
    MediaMute(bool),
}

impl From<LightCommand> for Command {
    fn from(command: LightCommand) -> Self {
        Self::Light(command)
    }
}

fn command_service(entity_id: &str, command: &Command) -> Result<&'static str, ProtocolError> {
    if !valid_entity_id(entity_id) {
        return Err(ProtocolError::InvalidCommand);
    }
    let domain = entity_id.split_once('.').map(|(domain, _)| domain).ok_or(ProtocolError::InvalidEntity)?;
    Ok(match command {
        Command::SceneRun if matches!(domain, "scene" | "script") => "turn_on",
        Command::Light(LightCommand::TurnOn) if matches!(domain, "light" | "switch" | "input_boolean") => "turn_on",
        Command::Light(LightCommand::TurnOff) if matches!(domain, "light" | "switch" | "input_boolean") => "turn_off",
        Command::Light(LightCommand::Brightness(value)) if domain == "light" && (1..=100).contains(value) => "turn_on",
        Command::Light(LightCommand::ColorTemperature(value)) if domain == "light" && *value > 0 => "turn_on",
        Command::Light(LightCommand::Rgb(_, _, _)) if domain == "light" => "turn_on",
        Command::ClimateTemperature(value) if domain == "climate" && value.is_finite() => "set_temperature",
        Command::ClimateRange { low, high } if domain == "climate" && low.is_finite() && high.is_finite() && low <= high => {
            "set_temperature"
        }
        Command::ClimateMode(mode) if domain == "climate" && valid_hvac_mode(mode) => "set_hvac_mode",
        Command::SelectOption(option) if domain == "select" && valid_option(option) => "select_option",
        Command::MediaVolume(value) if domain == "media_player" && *value <= 100 => "volume_set",
        Command::MediaPrevious if domain == "media_player" => "media_previous_track",
        Command::MediaPlayPause if domain == "media_player" => "media_play_pause",
        Command::MediaNext if domain == "media_player" => "media_next_track",
        Command::MediaMute(_) if domain == "media_player" => "volume_mute",
        _ => return Err(ProtocolError::InvalidCommand),
    })
}

pub fn validate_service_command(entity_id: &str, command: &Command) -> Result<(), ProtocolError> {
    command_service(entity_id, command).map(|_| ())
}

pub fn service_message(id: u64, entity_id: &str, command: impl Into<Command>) -> Result<String, ProtocolError> {
    if id == 0 {
        return Err(ProtocolError::InvalidCommand);
    }
    let command = command.into();
    let service = command_service(entity_id, &command)?;
    let domain = entity_id.split_once('.').map(|(domain, _)| domain).ok_or(ProtocolError::InvalidEntity)?;
    struct Output(String);
    impl Write for Output {
        fn write_str(&mut self, value: &str) -> fmt::Result {
            self.0.try_reserve(value.len()).map_err(|_| fmt::Error)?;
            self.0.push_str(value);
            Ok(())
        }
    }

    let mut output = Output(String::new());
    write!(output, r#"{{"domain":"{domain}","id":{id},"service":"{service}","service_data":{{"entity_id":"{entity_id}""#)
        .map_err(|_| ProtocolError::NoMemory)?;
    let extra = match command {
        Command::Light(LightCommand::Brightness(value)) => write!(output, r#","brightness_pct":{value}"#),
        Command::Light(LightCommand::ColorTemperature(value)) => write!(output, r#","color_temp_kelvin":{value}"#),
        Command::Light(LightCommand::Rgb(red, green, blue)) => write!(output, r#","rgb_color":[{red},{green},{blue}]"#),
        Command::ClimateTemperature(value) => {
            let mut buffer = zmij::Buffer::new();
            write!(output, r#","temperature":{}"#, buffer.format_finite(value))
        }
        Command::MediaVolume(value) => {
            let mut buffer = zmij::Buffer::new();
            write!(output, r#","volume_level":{}"#, buffer.format_finite(f64::from(value) / 100.0))
        }
        Command::MediaMute(value) => write!(output, r#","is_volume_muted":{value}"#),
        Command::ClimateRange { low, high } => {
            let mut low_buffer = zmij::Buffer::new();
            let mut high_buffer = zmij::Buffer::new();
            write!(output, r#","target_temp_low":{},"target_temp_high":{}"#,
                low_buffer.format_finite(low), high_buffer.format_finite(high))
        }
        Command::ClimateMode(mode) => write!(output, r#","hvac_mode":"{mode}""#),
        Command::SelectOption(option) => write!(output, r#","option":"{option}""#),
        _ => Ok(()),
    };
    extra.map_err(|_| ProtocolError::NoMemory)?;
    output.write_str(r#"},"type":"call_service"}"#).map_err(|_| ProtocolError::NoMemory)?;
    Ok(output.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn boolean_helpers_use_their_own_on_off_services_only() {
        for (command, service) in [(LightCommand::TurnOn, "turn_on"), (LightCommand::TurnOff, "turn_off")] {
            let message: Value = serde_json::from_str(
                &service_message(4, "input_boolean.guest_mode", command).unwrap()
            ).unwrap();
            assert_eq!(message["domain"], "input_boolean");
            assert_eq!(message["service"], service);
            assert_eq!(message["service_data"], json!({"entity_id":"input_boolean.guest_mode"}));
        }
        for command in [LightCommand::Brightness(50), LightCommand::ColorTemperature(4000), LightCommand::Rgb(1, 2, 3)] {
            assert_eq!(
                service_message(4, "input_boolean.guest_mode", command),
                Err(ProtocolError::InvalidCommand)
            );
        }
        assert_eq!(
            service_message(4, "binary_sensor.door", LightCommand::TurnOn),
            Err(ProtocolError::InvalidCommand)
        );
    }

    #[test]
    fn climate_command_numbers_match_json_float_semantics() {
        for value in [0.0, -0.0, 1.0, -2.5, 1e-300, f64::from_bits(1), f64::MAX, -f64::MAX] {
            let actual: Value = serde_json::from_str(
                &service_message(u64::MAX, "climate.room", Command::ClimateTemperature(value)).unwrap()
            ).unwrap();
            let expected: Value = serde_json::from_str(&json!(value).to_string()).unwrap();
            assert_eq!(actual["service_data"]["temperature"].as_f64().unwrap().to_bits(),
                expected.as_f64().unwrap().to_bits());
        }
    }

    #[test]
    fn projected_text_limits_preserve_utf8_character_boundaries() {
        let weather = json!({
            "entity_id": "weather.home", "state": "ok",
            "attributes": {"condition": "☀".repeat(65)}
        });
        assert!(matches!(entity_state(&weather).unwrap().detail,
            Some(EntityDetail::Weather { condition, .. }) if condition == "☀".repeat(64)));
        let media = json!({
            "entity_id": "media_player.room", "state": "playing",
            "attributes": {"media_title": "🎵".repeat(97), "media_artist": ""}
        });
        assert!(matches!(entity_state(&media).unwrap().detail,
            Some(EntityDetail::Media { title, artist, .. }) if title == "🎵".repeat(96) && artist.is_empty()));
    }

    #[test]
    fn optional_ca_validation_preserves_existing_file_limits() {
        let certificate = b"-----BEGIN CERTIFICATE-----\nvalid\n-----END CERTIFICATE-----\n";
        assert!(valid_ca_certificate(certificate));
        assert!(!valid_ca_certificate(b"invalid"));
        assert!(!valid_ca_certificate(b"-----BEGIN CERTIFICATE-----\0-----END CERTIFICATE-----"));
        let mut largest = certificate.to_vec();
        largest.resize(MAX_CA_CERTIFICATE_BYTES, b'\n');
        assert!(valid_ca_certificate(&largest));
        largest.push(b'\n');
        assert!(!valid_ca_certificate(&largest));
    }

    #[test]
    fn state_events_validate_entity_and_support_removal() {
        let changed = br#"{"id":7,"type":"event","event":{"event_type":"state_changed","data":{"entity_id":"sensor.room","new_state":{"entity_id":"sensor.room","state":"23.1","attributes":{"unit_of_measurement":"C"}}}}}"#;
        assert_eq!(
            parse_message(changed).unwrap(),
            Some(Message::StateChanged {
                subscription: 7,
                entity_id: "sensor.room".into(),
                state: Some(EntityState {
                    entity_id: "sensor.room".into(),
                    state: "23.1".into(),
                    unit: Some("C".into()),
                    brightness: None,
                    color_temperature: None,
                    rgb: None,
                    climate: None,
                    detail: None,
                }),
            })
        );
        let removed = br#"{"id":7,"type":"event","event":{"event_type":"state_changed","data":{"entity_id":"sensor.room","new_state":null}}}"#;
        assert_eq!(
            parse_message(removed).unwrap(),
            Some(Message::StateChanged { subscription: 7, entity_id: "sensor.room".into(), state: None })
        );
        let mismatch = br#"{"id":7,"type":"event","event":{"event_type":"state_changed","data":{"entity_id":"sensor.room","new_state":{"entity_id":"sensor.other","state":"1"}}}}"#;
        assert_eq!(parse_message(mismatch), Err(ProtocolError::InvalidMessage));
        assert_eq!(parse_message(&vec![b' '; MAX_MESSAGE_BYTES + 1]), Err(ProtocolError::TooLarge));
    }

    #[test]
    fn initial_state_checks_entity_identity() {
        let data = br#"{"entity_id":"light.room","state":"off","attributes":{}}"#;
        assert_eq!(parse_initial_state(data, "light.room").unwrap().state, "off");
        assert_eq!(parse_initial_state(data, "light.other"), Err(ProtocolError::InvalidMessage));
    }

    #[test]
    fn lightweight_validation_matches_full_state_and_message_parsing() {
        for data in [
            &br#"{"entity_id":"light.room","state":"off","attributes":{"brightness":123}}"#[..],
            br#"{"entity_id":"light.other","state":"on"}"#,
            br#"{"entity_id":"light.room","state":2}"#,
            br#"{"entity_id":"bad/id","state":"on"}"#,
            br#"{"entity_id":"light.room""#,
        ] {
            assert_eq!(
                validate_initial_state(data, "light.room"),
                parse_initial_state(data, "light.room").map(|_| ()),
            );
        }
        for data in [
            &br#"{"type":"auth_required"}"#[..],
            br#"{"type":"result","id":2,"success":false}"#,
            br#"{"type":"event","id":1,"event":{"event_type":"state_changed","data":{"entity_id":"light.room","new_state":{"entity_id":"light.room","state":"on"}}}}"#,
            br#"{"type":"event","id":1,"event":{"event_type":"state_changed","data":{"entity_id":"light.room","new_state":null}}}"#,
            br#"{"type":"event","id":1,"event":{"event_type":"state_changed","data":{"entity_id":"light.room","new_state":[]}}}"#,
            br#"{"type":"event","id":1,"event":{"event_type":"state_changed","data":{"entity_id":"light.room","new_state":false}}}"#,
            br#"{"type":"event","id":1,"event":{"event_type":"state_changed","data":{"entity_id":"light.room","new_state":{"entity_id":"light.other","state":"on"}}}}"#,
            br#"{"type":"event","id":0,"event":{"event_type":"state_changed","data":{"entity_id":"light.room","new_state":null}}}"#,
            br#"{"type":"event","event":{"event_type":"other"}}"#,
            br#"{"type":"result","id":2}"#,
            br#"{"type":"pong","id":2.0}"#,
            br#"{"type":"event","event":{"a":{"sensor.room":{"s":"1"}}}}"#,
            br#"{"type":"result","id":2,"success":true,"result":{"ignored":[1,]}}"#,
            br#"{"type":"result","id":2,"success":true,"result":{"ignored":"\uD800"}}"#,
            br#"{"type":"result","id":1,"id":2,"success":true,"result":[null,{"type":"secret"}]}"#,
            br#"{"type":"result""#,
        ] {
            assert_eq!(parse_message_header(data), parse_message(data).map(|message| message.map(|m| m.header())));
        }
    }

    #[test]
    fn weather_forecast_and_media_details_are_bounded_and_parsed() {
        let weather = parse_initial_state(
            br#"{"entity_id":"weather.home","state":"clear-night","attributes":{"temperature":5.8,"native_temperature_unit":"\u00b0C"}}"#,
            "weather.home",
        ).unwrap();
        assert_eq!(weather.unit.as_deref(), Some("°C"));
        assert_eq!(weather.detail, Some(EntityDetail::Weather { temperature: Some(5.8), condition: "clear-night".into() }));
        let forecast = parse_initial_state(
            br#"{"entity_id":"sensor.owm_onecall_daily","state":"ok","attributes":{"daily":[{"dt":1800000000,"temp":{"min":3.6,"max":8},"weather":[{"icon":"10d"}],"rain":{"24h":0.2},"pop":0.61},{"dt":0,"temp":{"min":1,"max":2}}]}}"#,
            "sensor.owm_onecall_daily",
        ).unwrap();
        assert_eq!(forecast.detail, Some(EntityDetail::DailyForecast(vec![ForecastDay {
            timestamp: 1800000000, low: 3.6, high: 8.0, icon: "10d".into(), precipitation: Some(0.2), probability: Some(61.0),
        }])));
        let hourly = parse_initial_state(
            br#"{"entity_id":"sensor.owm_onecall_hourly","state":"ok","attributes":{"hourly":[{"dt":1800000000,"temp":5.5},{"dt":1800003600,"temp":6.2},{"dt":0,"temp":7}]}}"#,
            "sensor.owm_onecall_hourly",
        ).unwrap();
        assert_eq!(hourly.detail, Some(EntityDetail::HourlyForecast(vec![
            ForecastHour { timestamp: 1800000000, temperature: 5.5 },
            ForecastHour { timestamp: 1800003600, temperature: 6.2 },
        ])));
        let media = parse_initial_state(
            br#"{"entity_id":"media_player.office","state":"playing","attributes":{"media_title":"Track","media_artist":"Artist","volume_level":0.5}}"#,
            "media_player.office",
        ).unwrap();
        assert_eq!(media.detail, Some(EntityDetail::Media { title: "Track".into(), artist: "Artist".into(), volume: Some(0.5), muted: None }));
    }

    #[test]
    fn hourly_forecast_accepts_bounded_large_payloads_without_faking_missing_rain() {
        let hours: Vec<_> = (0..48).map(|i| json!({"dt": 1800000000i64 + i * 3600, "temp": 5.0, "extra": "x".repeat(200)})).collect();
        let data = json!({"entity_id":"sensor.owm_onecall_hourly","state":"ok","attributes":{"hourly":hours}}).to_string();
        assert!(data.len() > 8192 && data.len() < MAX_MESSAGE_BYTES);
        let state = parse_initial_state(data.as_bytes(), "sensor.owm_onecall_hourly").unwrap();
        assert!(matches!(state.detail, Some(EntityDetail::HourlyForecast(hours)) if hours.len() == 48));
        let daily = parse_initial_state(br#"{"entity_id":"sensor.owm_onecall_daily","state":"ok","attributes":{"daily":[{"dt":1800000000,"temp":{"min":1,"max":2},"pop":-1}]}}"#, "sensor.owm_onecall_daily").unwrap();
        assert!(matches!(daily.detail, Some(EntityDetail::DailyForecast(days)) if days[0].precipitation.is_none() && days[0].probability.is_none()));
    }

    #[test]
    fn climate_state_and_commands_support_single_and_range_targets() {
        let data = br#"{"entity_id":"climate.room","state":"heat","attributes":{"current_temperature":19.2,"temperature":21.5,"target_temp_low":18,"target_temp_high":24,"min_temp":5,"max_temp":30,"target_temp_step":1,"hvac_action":"heating","hvac_modes":["off","heat","cool"]}}"#;
        let state = parse_initial_state(data, "climate.room").unwrap();
        let climate = state.climate.unwrap();
        assert_eq!(climate.current_temperature, Some(19.2));
        assert_eq!(climate.temperature, Some(21.5));
        assert_eq!((climate.target_temp_low, climate.target_temp_high), (Some(18.0), Some(24.0)));
        assert_eq!((climate.min_temp, climate.max_temp), (Some(5.0), Some(30.0)));
        assert_eq!(climate.target_temp_step, Some(1.0));
        assert_eq!(climate.action.as_deref(), Some("heating"));
        assert_eq!(climate.modes, ["off", "heat", "cool"]);

        let single: Value = serde_json::from_str(
            &service_message(2, "climate.room", Command::ClimateTemperature(21.5)).unwrap(),
        ).unwrap();
        assert_eq!(single["domain"], "climate");
        assert_eq!(single["service"], "set_temperature");
        assert_eq!(single["service_data"]["temperature"], 21.5);
        let range: Value = serde_json::from_str(
            &service_message(3, "climate.room", Command::ClimateRange { low: 18.0, high: 24.0 }).unwrap(),
        ).unwrap();
        assert_eq!(range["service_data"]["target_temp_low"], 18.0);
        assert_eq!(range["service_data"]["target_temp_high"], 24.0);
        let mode: Value =
            serde_json::from_str(&service_message(4, "climate.room", Command::ClimateMode("heat_cool".into())).unwrap()).unwrap();
        assert_eq!(mode["service"], "set_hvac_mode");
        assert_eq!(mode["service_data"]["hvac_mode"], "heat_cool");
        assert!(service_message(5, "light.room", Command::ClimateTemperature(20.0)).is_err());
        assert!(service_message(5, "climate.room", Command::ClimateTemperature(f64::NAN)).is_err());
        assert!(service_message(5, "climate.room", Command::ClimateRange { low: 25.0, high: 20.0 }).is_err());
        assert!(service_message(5, "climate.room", Command::ClimateMode("heat\n".into())).is_err());
    }

    #[test]
    fn service_commands_are_bounded_and_target_only_switches_and_lights() {
        let message: Value =
            serde_json::from_str(&service_message(3, "light.room", LightCommand::Rgb(3, 5, 9)).unwrap()).unwrap();
        assert_eq!(message["service"], "turn_on");
        assert_eq!(message["service_data"]["rgb_color"], json!([3, 5, 9]));
        assert!(service_message(4, "switch.room", LightCommand::TurnOff).is_ok());
        assert!(service_message(4, "switch.room", LightCommand::Brightness(50)).is_err());
        assert!(service_message(4, "light.room", LightCommand::Brightness(101)).is_err());
        assert!(service_message(4, "light.room", LightCommand::ColorTemperature(0)).is_err());
        assert!(service_message(4, "light.room/other", LightCommand::TurnOn).is_err());
    }

    #[test]
    fn select_options_are_parsed_and_emit_bounded_service_commands() {
        let state = parse_initial_state(
            br#"{"entity_id":"select.strip_preset","state":"Relax","attributes":{"options":["Relax","Party","Night"]}}"#,
            "select.strip_preset",
        ).unwrap();
        assert_eq!(
            state.detail,
            Some(EntityDetail::Select { options: vec!["Relax".into(), "Party".into(), "Night".into()] }),
        );
        let message: Value = serde_json::from_str(
            &service_message(3, "select.strip_preset", Command::SelectOption("Party".into())).unwrap(),
        ).unwrap();
        assert_eq!(message["domain"], "select");
        assert_eq!(message["service"], "select_option");
        assert_eq!(message["service_data"]["option"], "Party");
        assert!(service_message(3, "select.strip_preset", Command::SelectOption("bad\"option".into())).is_err());
    }

    #[test]
    fn volume_commands_use_normalized_levels_and_only_target_media_players() {
        for percent in [0, 35, 100] {
            let message: Value = serde_json::from_str(
                &service_message(2, "media_player.room", Command::MediaVolume(percent)).unwrap()).unwrap();
            assert_eq!(message["domain"], "media_player");
            assert_eq!(message["service"], "volume_set");
            assert_eq!(message["service_data"]["volume_level"].as_f64(), Some(f64::from(percent) / 100.0));
        }

        assert!(service_message(2, "media_player.room", Command::MediaVolume(101)).is_err());
        assert!(service_message(2, "light.room", Command::MediaVolume(50)).is_err());
    }

    #[test]
    fn media_transport_and_mute_use_home_assistant_services() {
        for (command, service, muted) in [
            (Command::MediaPrevious, "media_previous_track", None),
            (Command::MediaPlayPause, "media_play_pause", None),
            (Command::MediaNext, "media_next_track", None),
            (Command::MediaMute(true), "volume_mute", Some(true)),
            (Command::MediaMute(false), "volume_mute", Some(false)),
        ] {
            let message: Value = serde_json::from_str(&service_message(2, "media_player.room", command.clone()).unwrap()).unwrap();
            assert_eq!(message["service"], service);
            assert_eq!(message["service_data"]["is_volume_muted"].as_bool(), muted);
            assert!(service_message(2, "light.room", command).is_err());
        }
        for muted in [true, false] {
            let data = serde_json::to_vec(&json!({
                "entity_id":"media_player.room", "state":"playing", "attributes":{"is_volume_muted":muted}
            })).unwrap();
            let state = parse_initial_state(&data, "media_player.room").unwrap();
            assert!(matches!(state.detail, Some(EntityDetail::Media { muted: Some(value), .. }) if value == muted));
        }
    }

    #[test]
    fn scene_run_targets_only_scene_and_script_entities() {
        let message: Value =
            serde_json::from_str(&service_message(2, "scene.evening", Command::SceneRun).unwrap()).unwrap();
        assert_eq!(message["domain"], "scene");
        assert_eq!(message["service"], "turn_on");
        assert_eq!(message["service_data"]["entity_id"], "scene.evening");
        assert!(service_message(3, "script.goodnight", Command::SceneRun).is_ok());
        assert!(service_message(2, "light.room", Command::SceneRun).is_err());
        assert!(service_message(2, "sensor.room", Command::SceneRun).is_err());
    }

    #[test]
    fn authentication_and_result_messages_are_checked() {
        assert_eq!(parse_message(br#"{"type":"auth_required"}"#).unwrap(), Some(Message::AuthRequired));
        assert_eq!(
            parse_message(br#"{"type":"result","id":9,"success":false}"#).unwrap(),
            Some(Message::Result { id: 9, success: false })
        );
        assert_eq!(parse_message(br#"{"type":"result","id":0,"success":true}"#), Err(ProtocolError::InvalidMessage));
        assert!(auth_message("secret\r\nbad").is_err());
        assert!(subscribe_message(0).is_err());
        let subscription: Value = serde_json::from_str(&subscribe_message(u64::MAX).unwrap()).unwrap();
        assert_eq!(subscription["id"], json!(u64::MAX));
        assert_eq!(subscription["event_type"], "state_changed");
    }
}
