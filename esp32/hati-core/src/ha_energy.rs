//! Typed bounded Home Assistant energy requests.
use crate::{
    document_client::Transport,
    document_wire::{self, MAX_FRAME, VERSION},
    energy,
};
use alloc::string::String;
use core::fmt::Write;
use serde_json::Value;

pub const SEND: u8 = 52;
pub const START_CYCLE: u8 = 53;
pub const CYCLE_STATUS: u8 = 54;
pub const RELEASE_CYCLE: u8 = 55;
const TIME_LEN: usize = 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request<'a> {
    Preferences,
    Statistics { statistic: &'a str, start: &'a str, end: &'a str },
}

fn timestamp(value: &str) -> Option<(i32, i32)> {
    let b = value.as_bytes();
    if b.len() != TIME_LEN
        || b[4] != b'-'
        || b[7] != b'-'
        || b[10] != b'T'
        || b[13] != b':'
        || b[16] != b':'
        || b[19] != b'Z'
    {
        return None;
    }
    let number = |start: usize, end: usize| -> Option<i32> {
        b[start..end]
            .iter()
            .try_fold(0i32, |n, d| if d.is_ascii_digit() { Some(n * 10 + i32::from(d - b'0')) } else { None })
    };
    let (year, month, day, hour, minute, second) =
        (number(0, 4)?, number(5, 7)?, number(8, 10)?, number(11, 13)?, number(14, 16)?, number(17, 19)?);
    if year < 2023 || !(1..=12).contains(&month) || hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let month_days = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    if day < 1 || day > month_days[month as usize - 1] {
        return None;
    }
    let previous = year - 1;
    let days = previous * 365 + previous / 4 - previous / 100
        + previous / 400
        + month_days[..month as usize - 1].iter().sum::<i32>()
        + day
        - 1;
    Some((days, hour * 3600 + minute * 60 + second))
}

fn valid(request: &Request<'_>) -> bool {
    match request {
        Request::Preferences => true,
        Request::Statistics { statistic, start, end } => {
            if !energy::valid_id(statistic) {
                return false;
            }
            match (timestamp(start), timestamp(end)) {
                (Some((start_day, start_time)), Some((end_day, end_time))) => {
                    let days = end_day - start_day;
                    (0..=2).contains(&days) && (1..=25 * 3600).contains(&(days * 86400 + end_time - start_time))
                }
                _ => false,
            }

        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageError {
    Invalid,
    NoMemory,
}

pub fn message(id: u64, request: &Request<'_>) -> Result<String, MessageError> {
    if id == 0 || !valid(request) {
        return Err(MessageError::Invalid);
    }
    match request {
        Request::Preferences => preferences_message(id),
        Request::Statistics { statistic, start, end } => {
            const PREFIX: &str = r#"{"id":"#;
            const START: &str = r#","type":"recorder/statistics_during_period","start_time":""#;
            const END: &str = r#"","end_time":""#;
            const STATISTIC: &str = r#"","statistic_ids":[""#;
            const SUFFIX: &str = r#""],"period":"hour","types":["change"]}"#;
            let capacity = PREFIX.len() + 20 + START.len() + start.len() + END.len()
                + end.len() + STATISTIC.len() + statistic.len() * 2 + SUFFIX.len();
            let mut output = String::new();
            output.try_reserve_exact(capacity).map_err(|_| MessageError::NoMemory)?;
            output.push_str(PREFIX);
            write!(output, "{id}").map_err(|_| MessageError::Invalid)?;
            output.push_str(START);
            output.push_str(start);
            output.push_str(END);
            output.push_str(end);
            output.push_str(STATISTIC);
            crate::ha::push_json_graphic(&mut output, statistic);
            output.push_str(SUFFIX);
            Ok(output)
        }
    }
}

pub fn preferences_message(id: u64) -> Result<String, MessageError> {
    if id == 0 {
        return Err(MessageError::Invalid);
    }
    const PREFIX: &str = r#"{"id":"#;
    const SUFFIX: &str = r#","type":"energy/get_prefs"}"#;
    let mut output = String::new();
    output.try_reserve_exact(PREFIX.len() + 20 + SUFFIX.len()).map_err(|_| MessageError::NoMemory)?;
    output.push_str(PREFIX);
    write!(output, "{id}").map_err(|_| MessageError::Invalid)?;
    output.push_str(SUFFIX);
    Ok(output)
}

/// Extract only the matching result; unrelated inbox messages remain untouched.
pub fn result(data: &[u8], expected: u64) -> Result<Option<(bool, Value)>, ()> {
    if data.len() > crate::ha::MAX_MESSAGE_BYTES || expected == 0 { return Err(()); }
    if !matches!(crate::ha::parse_message_header(data).map_err(|_| ())?,
        Some(crate::ha::MessageHeader::Result { id, .. }) if id == expected) {
        return Ok(None);
    }
    let mut value: Value = serde_json::from_slice(data).map_err(|_| ())?;
    if value.get("type").and_then(Value::as_str) != Some("result")
        || value.get("id").and_then(Value::as_u64) != Some(expected)
    {
        return Ok(None);
    }
    let success = value.get("success").and_then(Value::as_bool).ok_or(())?;
    let result = value.get_mut("result").map(Value::take).unwrap_or(Value::Null);
    Ok(Some((success, result)))
}

pub fn decode(frame: &[u8]) -> Option<(u64, Request<'_>)> {
    decode_operation(frame, SEND)
}

pub fn decode_cycle_start(frame: &[u8]) -> Option<(u64, &str, &str, &str)> {
    match decode_operation(frame, START_CYCLE)? {
        (epoch, Request::Statistics { statistic, start, end }) => Some((epoch, statistic, start, end)),
        _ => None,
    }
}

fn decode_operation(frame: &[u8], op: u8) -> Option<(u64, Request<'_>)> {
    if frame.len() < 11 || frame[..2] != [VERSION, op] {
        return None;
    }
    let epoch = u64::from_le_bytes(frame[2..10].try_into().ok()?);
    if epoch == 0 {
        return None;
    }
    let request = match frame[10] {
        0 if frame.len() == 11 => Request::Preferences,
        1 if frame.len() >= 12 + TIME_LEN * 2 => {
            let end = 12 + usize::from(frame[11]);
            if end + TIME_LEN * 2 != frame.len() {
                return None;
            }
            Request::Statistics {
                statistic: core::str::from_utf8(&frame[12..end]).ok()?,
                start: core::str::from_utf8(&frame[end..end + TIME_LEN]).ok()?,
                end: core::str::from_utf8(&frame[end + TIME_LEN..]).ok()?,
            }
        }
        _ => return None,
    };
    if !valid(&request) {
        return None;
    }
    Some((epoch, request))
}

#[derive(Debug)]
pub enum ClientError<E> {
    Transport(E),
    Remote(i32),
    Protocol,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CycleStatus {
    Running,
    Ready(f64),
    Failed(i32),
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

    /// Returns an HA ID for a queued request, not the result.
    pub fn send(&mut self, epoch: u64, request: &Request<'_>) -> Result<u64, ClientError<T::Error>> {
        let mut frame = [0; MAX_FRAME];
        let length = encode(epoch, request, &mut frame).ok_or(ClientError::Protocol)?;
        let mut output = [0; MAX_FRAME];
        let size = self.transport.exchange(&frame[..length], &mut output).map_err(ClientError::Transport)?;
        let response = output.get(..size).ok_or(ClientError::Protocol)?;
        let (status, body) = document_wire::decode_response(response, SEND).ok_or(ClientError::Protocol)?;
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

    pub fn start_cycle(&mut self, epoch: u64, target: &str, start: &str, end: &str) -> Result<u32, ClientError<T::Error>> {
        let mut frame = [0; MAX_FRAME];
        let length = encode(epoch, &Request::Statistics { statistic: target, start, end }, &mut frame)
            .ok_or(ClientError::Protocol)?;
        frame[1] = START_CYCLE;
        let mut body = [0; MAX_FRAME];
        let size = self.exchange(&frame[..length], &mut body)?;
        if size != 4 { return Err(ClientError::Protocol); }
        let token = u32::from_le_bytes(body[..4].try_into().map_err(|_| ClientError::Protocol)?);
        if token == 0 { return Err(ClientError::Protocol); }
        Ok(token)
    }

    pub fn cycle_status(&mut self, epoch: u64, token: u32) -> Result<CycleStatus, ClientError<T::Error>> {
        let frame = cycle_token(CYCLE_STATUS, epoch, token).ok_or(ClientError::Protocol)?;
        let mut body = [0; MAX_FRAME];
        if self.exchange(&frame, &mut body)? != 13 { return Err(ClientError::Protocol); }
        let error = i32::from_le_bytes(body[1..5].try_into().map_err(|_| ClientError::Protocol)?);
        let value = f64::from_le_bytes(body[5..13].try_into().map_err(|_| ClientError::Protocol)?);
        match body[0] {
            1 if error == 0 && value.to_bits() == 0 => Ok(CycleStatus::Running),
            2 if error == 0 && value.is_finite() => Ok(CycleStatus::Ready(value)),
            3 if error < 0 && value.to_bits() == 0 => Ok(CycleStatus::Failed(error)),
            _ => Err(ClientError::Protocol),
        }
    }

    pub fn release_cycle(&mut self, epoch: u64, token: u32) -> Result<(), ClientError<T::Error>> {
        let frame = cycle_token(RELEASE_CYCLE, epoch, token).ok_or(ClientError::Protocol)?;
        let mut body = [0; MAX_FRAME];
        if self.exchange(&frame, &mut body)? != 0 { return Err(ClientError::Protocol); }
        Ok(())
    }

    fn exchange(&mut self, request: &[u8], output: &mut [u8; MAX_FRAME]) -> Result<usize, ClientError<T::Error>> {
        let mut frame = [0; MAX_FRAME];
        let length = self.transport.exchange(request, &mut frame).map_err(ClientError::Transport)?;
        let frame = frame.get(..length).ok_or(ClientError::Protocol)?;
        let (status, body) = document_wire::decode_response(frame, request[1]).ok_or(ClientError::Protocol)?;
        if status < 0 && body.is_empty() { return Err(ClientError::Remote(status)); }
        if status != 0 { return Err(ClientError::Protocol); }
        output[..body.len()].copy_from_slice(body);
        Ok(body.len())
    }
}

pub fn cycle_token(op: u8, epoch: u64, token: u32) -> Option<[u8; 14]> {
    if !matches!(op, CYCLE_STATUS | RELEASE_CYCLE) || epoch == 0 || token == 0 { return None; }
    let mut frame = [0; 14];
    frame[..2].copy_from_slice(&[VERSION, op]);
    frame[2..10].copy_from_slice(&epoch.to_le_bytes());
    frame[10..].copy_from_slice(&token.to_le_bytes());
    Some(frame)
}

pub fn encode(epoch: u64, request: &Request<'_>, output: &mut [u8]) -> Option<usize> {
    if epoch == 0 || !valid(request) {
        return None;
    }
    let length = match request {
        Request::Preferences => 11,
        Request::Statistics { statistic, .. } => 12 + statistic.len() + TIME_LEN * 2,
    };
    if length > MAX_FRAME {
        return None;
    }
    let output = output.get_mut(..length)?;
    output[..2].copy_from_slice(&[VERSION, SEND]);
    output[2..10].copy_from_slice(&epoch.to_le_bytes());
    match request {
        Request::Preferences => output[10] = 0,
        Request::Statistics { statistic, start, end } => {
            output[10] = 1;
            output[11] = u8::try_from(statistic.len()).ok()?;
            let pos = 12 + statistic.len();
            output[12..pos].copy_from_slice(statistic.as_bytes());
            output[pos..pos + TIME_LEN].copy_from_slice(start.as_bytes());
            output[pos + TIME_LEN..].copy_from_slice(end.as_bytes());
        }
    }
    Some(length)
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::convert::Infallible;
    use serde_json::{Value, json};

    struct Loopback;
    impl Transport for Loopback {
        type Error = Infallible;
        fn exchange(&mut self, request: &[u8], output: &mut [u8]) -> Result<usize, Infallible> {
            assert_eq!(decode(request), Some((5, Request::Preferences)));
            Ok(document_wire::encode_response(output, SEND, 0, &9u64.to_le_bytes()).unwrap())
        }
    }

    struct CycleLoopback;
    impl Transport for CycleLoopback {
        type Error = Infallible;
        fn exchange(&mut self, request: &[u8], output: &mut [u8]) -> Result<usize, Infallible> {
            let mut body = [0; 13];
            let size = match request[1] {
                START_CYCLE => {
                    let (epoch, target, _, _) = decode_cycle_start(request).unwrap();
                    assert_eq!((epoch, target), (5, "sensor.energy"));
                    body[..4].copy_from_slice(&7u32.to_le_bytes());
                    4
                }
                CYCLE_STATUS => {
                    assert_eq!(request, cycle_token(CYCLE_STATUS, 5, 7).unwrap());
                    body[0] = 2;
                    body[5..].copy_from_slice(&1.5f64.to_le_bytes());
                    13
                }
                RELEASE_CYCLE => {
                    assert_eq!(request, cycle_token(RELEASE_CYCLE, 5, 7).unwrap());
                    0
                }
                _ => panic!("unexpected operation"),
            };
            Ok(document_wire::encode_response(output, request[1], 0, &body[..size]).unwrap())
        }
    }

    #[test]
    fn cycle_client_checks_typed_status_and_release() {
        let mut client = Client::new(CycleLoopback);
        assert_eq!(client.start_cycle(5, "sensor.energy", "2024-01-01T00:00:00Z", "2024-01-02T00:00:00Z").unwrap(), 7);
        assert_eq!(client.cycle_status(5, 7).unwrap(), CycleStatus::Ready(1.5));
        client.release_cycle(5, 7).unwrap();
    }

    #[test]
    fn energy_requests_round_trip_and_escape_statistic_ids() {
        let request = Request::Statistics {
            statistic: "sensor.energy\"\\test",
            start: "2024-10-26T22:00:00Z",
            end: "2024-10-27T23:00:00Z",
        };
        let mut frame = [0; MAX_FRAME];
        let len = encode(4, &request, &mut frame).unwrap();
        assert_eq!(decode(&frame[..len]), Some((4, request.clone())));
        let value: Value = serde_json::from_str(&message(7, &request).unwrap()).unwrap();
        assert_eq!(value["statistic_ids"], json!(["sensor.energy\"\\test"]));
        assert_eq!(value["types"], json!(["change"]));
        let all_graphic: String = (b'!'..=b'~').map(char::from).collect();
        let escaped = "\\".repeat(255);
        for statistic in [&all_graphic, &escaped] {
            let request = Request::Statistics {
                statistic,
                start: "2024-10-26T22:00:00Z",
                end: "2024-10-27T23:00:00Z",
            };
            let value: Value = serde_json::from_str(&message(u64::MAX, &request).unwrap()).unwrap();
            assert_eq!(value["id"], json!(u64::MAX));
            assert_eq!(value["statistic_ids"], json!([statistic]));
        }
        assert_eq!(decode(&frame[..len - 1]), None);
        frame[2..10].fill(0);
        assert_eq!(decode(&frame[..len]), None);
        let len = encode(5, &Request::Preferences, &mut frame).unwrap();
        assert_eq!(decode(&frame[..len]), Some((5, Request::Preferences)));
        assert_eq!(
            serde_json::from_str::<Value>(&message(2, &Request::Preferences).unwrap()).unwrap()["type"],
            "energy/get_prefs"
        );
        assert_eq!(Client::new(Loopback).send(5, &Request::Preferences).unwrap(), 9);
    }

    #[test]
    fn statistics_reject_invalid_times_and_ranges() {
        let check = |start, end| message(2, &Request::Statistics { statistic: "sensor.a", start, end }).is_ok();
        assert!(check("2024-02-29T00:00:00Z", "2024-03-01T00:00:00Z"));
        assert!(check("2024-03-31T00:00:00Z", "2024-03-31T23:00:00Z"));
        assert!(!check("2023-02-29T00:00:00Z", "2023-03-01T00:00:00Z"));
        assert!(!check("2024-01-01T00:00:00Z", "2024-01-02T01:00:01Z"));
        assert!(!check("2024-01-01T00:00:00Z", "2024-01-01T00:00:00Z"));
        assert!(!check("2024-01-01T00:00:00Z", "2024-01-00T00:00:00Z"));
        assert!(!check("2024-01-01T00:00:00Z", "2024-01-02T00:00:0/Z"));
        assert!(
            message(
                2,
                &Request::Statistics {
                    statistic: "bad id",
                    start: "2024-01-01T00:00:00Z",
                    end: "2024-01-02T00:00:00Z",
                }
            )
            .is_err()
        );
    }

    #[test]
    fn statistics_wire_enforces_id_length_and_exact_frame_length() {
        let id = "s".repeat(255);
        let request = Request::Statistics {
            statistic: &id,
            start: "2024-12-31T23:00:00Z",
            end: "2025-01-02T00:00:00Z",
        };
        let mut frame = [0; MAX_FRAME];
        let len = encode(1, &request, &mut frame).unwrap();
        assert_eq!(decode(&frame[..len]), Some((1, request)));
        assert!(decode(&frame[..len + 1]).is_none());
        let oversized = "s".repeat(256);
        assert!(encode(
            1,
            &Request::Statistics {
                statistic: &oversized,
                start: "2024-12-31T23:00:00Z",
                end: "2025-01-02T00:00:00Z",
            },
            &mut frame,
        ).is_none());
    }
}
