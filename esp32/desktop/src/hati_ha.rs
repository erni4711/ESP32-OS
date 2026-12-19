//! Home Assistant WebSocket messages used by the experimental HATi panel.

use serde_json::{Value, json};
use std::sync::OnceLock;

pub const MAX_MESSAGE_BYTES: usize = 32 * 1024;
const MAX_ENTITY_ID_BYTES: usize = 255;

/// Device-specific WebSocket connection. HTTPS connections verify the server.
/// The implementation owns the socket and must close it when dropped.
pub trait Connection: Send {
    fn send(&mut self, message: &str) -> Result<(), String>;
    fn receive(&mut self) -> Result<Option<Vec<u8>>, String>;
}

pub type Connector = fn(&str) -> Result<Box<dyn Connection>, String>;
static CONNECTOR: OnceLock<Connector> = OnceLock::new();

pub fn set_connector(connector: Connector) -> bool {
    CONNECTOR.set(connector).is_ok()
}

pub fn connect(base_url: &str) -> Result<Box<dyn Connection>, String> {
    let connector = CONNECTOR.get().ok_or_else(|| "Home Assistant WebSocket is unavailable".to_owned())?;
    connector(base_url)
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
    Media { title: String, artist: String, volume: Option<f64> },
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtocolError {
    TooLarge,
    InvalidJson,
    InvalidMessage,
    InvalidEntity,
    InvalidCommand,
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

fn weather_number(value: &Value) -> Option<f64> {
    let number = match value {
        Value::String(value) => value.parse().ok(),
        Value::Object(object) => ["1h", "3h", "24h", "amount"].iter()
            .find_map(|key| object.get(*key).and_then(weather_number)),
        _ => value.as_f64(),
    }?;
    number.is_finite().then_some(number)
}

fn entity_state(value: &Value) -> Result<EntityState, ProtocolError> {
    let entity_id = value.get("entity_id").and_then(Value::as_str).ok_or(ProtocolError::InvalidMessage)?;
    let state = value.get("state").and_then(Value::as_str).ok_or(ProtocolError::InvalidMessage)?;
    if !valid_entity_id(entity_id) {
        return Err(ProtocolError::InvalidEntity);
    }
    let attributes = value.get("attributes");
    let unit = attributes
        .and_then(|attributes| attributes.get("native_temperature_unit")
            .or_else(|| attributes.get("temperature_unit"))
            .or_else(|| attributes.get("unit_of_measurement")))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let brightness = attributes
        .and_then(|attributes| attributes.get("brightness"))
        .and_then(Value::as_u64)
        .and_then(|value| u8::try_from(value).ok());
    let color_temperature = attributes
        .and_then(|attributes| attributes.get("color_temp_kelvin"))
        .and_then(Value::as_u64)
        .and_then(|value| u16::try_from(value).ok());
    let rgb = attributes
        .and_then(|attributes| attributes.get("rgb_color"))
        .and_then(Value::as_array)
        .filter(|rgb| rgb.len() == 3)
        .and_then(|rgb| {
            Some([
                u8::try_from(rgb[0].as_u64()?).ok()?,
                u8::try_from(rgb[1].as_u64()?).ok()?,
                u8::try_from(rgb[2].as_u64()?).ok()?,
            ])
        });
    let climate = if entity_id.starts_with("climate.") {
        let number = |name| {
            attributes.and_then(|a| a.get(name)).and_then(Value::as_f64).filter(|n| n.is_finite())
        };
        let action = attributes
            .and_then(|a| a.get("hvac_action"))
            .and_then(Value::as_str)
            .filter(|action| valid_hvac_mode(action))
            .map(str::to_owned);
        let modes = attributes
            .and_then(|a| a.get("hvac_modes"))
            .and_then(Value::as_array)
            .map(|modes| {
                modes.iter().filter_map(Value::as_str).filter(|mode| valid_hvac_mode(mode))
                    .take(16).map(str::to_owned).collect()
            })
            .unwrap_or_default();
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
            .and_then(Value::as_f64).filter(|n| n.is_finite());
        let condition = attributes.and_then(|a| a.get("condition")).and_then(Value::as_str)
            .filter(|s| !s.is_empty()).unwrap_or(state).chars().take(64).collect();
        Some(EntityDetail::Weather { temperature, condition })
    } else if entity_id == "sensor.owm_onecall_daily" {
        let days = attributes.and_then(|a| a.get("daily")).and_then(Value::as_array).map(|days| {
            days.iter().take(8).filter_map(|day| {
                let temperature = day.get("temp")?;
                let low = temperature.get("min")?.as_f64()?;
                let high = temperature.get("max")?.as_f64()?;
                let timestamp = day.get("dt")?.as_i64()?;
                if !low.is_finite() || !high.is_finite() || !(1..=4_102_444_800).contains(&timestamp) { return None; }
                let icon = day.get("weather").and_then(Value::as_array).and_then(|a| a.first())
                    .and_then(|weather| weather.get("icon")).and_then(Value::as_str).unwrap_or("")
                    .chars().take(8).collect();
                let precipitation = ["precipitation", "rain", "snow"].iter()
                    .find_map(|key| day.get(*key).and_then(weather_number))
                    .filter(|value| *value >= 0.0);
                let probability = day.get("precipitation_probability").and_then(weather_number)
                    .or_else(|| day.get("pop").and_then(weather_number))
                    .map(|value| if value <= 1.0 { value * 100.0 } else { value })
                    .filter(|value| (0.0..=100.0).contains(value));
                Some(ForecastDay { timestamp, low, high, icon, precipitation, probability })
            }).collect()
        });
        days.map(EntityDetail::DailyForecast)
    } else if entity_id == "sensor.owm_onecall_hourly" {
        attributes.and_then(|a| a.get("hourly")).and_then(Value::as_array).map(|hours| {
            EntityDetail::HourlyForecast(hours.iter().take(48).filter_map(|hour| {
                let timestamp = hour.get("dt")?.as_i64().filter(|timestamp| (1..=4_102_444_800).contains(timestamp))?;
                let temperature = hour.get("temp").and_then(weather_number)?;
                Some(ForecastHour { timestamp, temperature })
            }).collect())
        })
    } else if entity_id.starts_with("media_player.") {
        let text = |name| attributes.and_then(|a| a.get(name)).and_then(Value::as_str)
            .unwrap_or("").chars().take(96).collect();
        let volume = attributes.and_then(|a| a.get("volume_level")).and_then(Value::as_f64)
            .filter(|n| n.is_finite() && (0.0..=1.0).contains(n));
        Some(EntityDetail::Media { title: text("media_title"), artist: text("media_artist"), volume })
    } else {
        None
    };
    Ok(EntityState {
        entity_id: entity_id.to_owned(), state: state.to_owned(), unit, brightness, color_temperature, rgb, climate, detail,
    })
}

fn valid_hvac_mode(mode: &str) -> bool {
    !mode.is_empty() && mode.len() <= 32 && mode.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
}

/// Parse one bounded WebSocket message; unrelated event types are ignored.
pub fn parse_message(data: &[u8]) -> Result<Option<Message>, ProtocolError> {
    if data.len() > MAX_MESSAGE_BYTES {
        return Err(ProtocolError::TooLarge);
    }
    let value: Value = serde_json::from_slice(data).map_err(|_| ProtocolError::InvalidJson)?;
    let kind = value.get("type").and_then(Value::as_str).ok_or(ProtocolError::InvalidMessage)?;
    let id = || value.get("id").and_then(Value::as_u64).filter(|id| *id != 0).ok_or(ProtocolError::InvalidMessage);
    let message = match kind {
        "auth_required" => Message::AuthRequired,
        "auth_ok" => Message::AuthOk,
        "auth_invalid" => Message::AuthInvalid,
        "pong" => Message::Pong { id: id()? },
        "result" => Message::Result {
            id: id()?,
            success: value.get("success").and_then(Value::as_bool).ok_or(ProtocolError::InvalidMessage)?,
        },
        "event" => {
            let event = value.get("event").and_then(Value::as_object).ok_or(ProtocolError::InvalidMessage)?;
            if event.get("event_type").and_then(Value::as_str) != Some("state_changed") {
                return Ok(None);
            }
            let data = event.get("data").and_then(Value::as_object).ok_or(ProtocolError::InvalidMessage)?;
            let entity_id = data.get("entity_id").and_then(Value::as_str).ok_or(ProtocolError::InvalidMessage)?;
            if !valid_entity_id(entity_id) {
                return Err(ProtocolError::InvalidEntity);
            }
            let state = match data.get("new_state") {
                Some(Value::Null) => None,
                Some(state) => {
                    let state = entity_state(state)?;
                    if state.entity_id != entity_id {
                        return Err(ProtocolError::InvalidMessage);
                    }
                    Some(state)
                }
                None => return Err(ProtocolError::InvalidMessage),
            };
            Message::StateChanged { subscription: id()?, entity_id: entity_id.to_owned(), state }
        }
        _ => return Ok(None),
    };
    Ok(Some(message))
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
    Ok(json!({"type": "auth", "access_token": token}).to_string())
}

pub fn subscribe_message(id: u64) -> Result<String, ProtocolError> {
    if id == 0 {
        return Err(ProtocolError::InvalidCommand);
    }
    Ok(json!({"id": id, "type": "subscribe_events", "event_type": "state_changed"}).to_string())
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
}

impl From<LightCommand> for Command {
    fn from(command: LightCommand) -> Self {
        Self::Light(command)
    }
}

pub fn service_message(id: u64, entity_id: &str, command: impl Into<Command>) -> Result<String, ProtocolError> {
    if id == 0 || !valid_entity_id(entity_id) {
        return Err(ProtocolError::InvalidCommand);
    }
    let domain = entity_id.split_once('.').map(|(domain, _)| domain).ok_or(ProtocolError::InvalidEntity)?;
    let mut service_data = json!({"entity_id": entity_id});
    let service = match command.into() {
        Command::SceneRun if matches!(domain, "scene" | "script") => "turn_on",
        Command::Light(LightCommand::TurnOn) if matches!(domain, "light" | "switch") => "turn_on",
        Command::Light(LightCommand::TurnOff) if matches!(domain, "light" | "switch") => "turn_off",
        Command::Light(LightCommand::Brightness(value)) if domain == "light" && (1..=100).contains(&value) => {
            service_data["brightness_pct"] = json!(value);
            "turn_on"
        }
        Command::Light(LightCommand::ColorTemperature(value)) if domain == "light" && value > 0 => {
            service_data["color_temp_kelvin"] = json!(value);
            "turn_on"
        }
        Command::Light(LightCommand::Rgb(red, green, blue)) if domain == "light" => {
            service_data["rgb_color"] = json!([red, green, blue]);
            "turn_on"
        }
        Command::ClimateTemperature(value) if domain == "climate" && value.is_finite() => {
            service_data["temperature"] = json!(value);
            "set_temperature"
        }
        Command::ClimateRange { low, high } if domain == "climate" && low.is_finite() && high.is_finite() && low <= high => {
            service_data["target_temp_low"] = json!(low);
            service_data["target_temp_high"] = json!(high);
            "set_temperature"
        }
        Command::ClimateMode(mode) if domain == "climate" && valid_hvac_mode(&mode) => {
            service_data["hvac_mode"] = json!(mode);
            "set_hvac_mode"
        }
        _ => return Err(ProtocolError::InvalidCommand),
    };
    Ok(json!({"id": id, "type": "call_service", "domain": domain, "service": service, "service_data": service_data})
        .to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(media.detail, Some(EntityDetail::Media { title: "Track".into(), artist: "Artist".into(), volume: Some(0.5) }));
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
    }
}
