//! Incremental validation and projection of one Home Assistant state object.

use alloc::string::String;
use crate::{gallery::MAX_MEDIA_ID_BYTES, gallery_media_json::EntityChoice};

const MAX_DEPTH: usize = 32;
const MAX_KEY_BYTES: usize = 32;
const MAX_NAME_BYTES: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Error {
    Invalid,
    TooLarge,
    NoMemory,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role { State, Attributes, Other }

#[derive(Clone, Copy, PartialEq, Eq)]
enum Field { EntityId, Attributes, FriendlyName, Other }

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase { ObjectFirst, ObjectKey, ObjectColon, ObjectValue, ObjectEnd, ArrayFirst, ArrayValue, ArrayEnd }

#[derive(Clone, Copy)]
struct Frame {
    role: Role,
    phase: Phase,
    field: Field,
}

const EMPTY: Frame = Frame { role: Role::Other, phase: Phase::ObjectFirst, field: Field::Other };

#[derive(Clone, Copy)]
enum StringTarget { Key, Id, Name, Ignore }

#[derive(Clone, Copy)]
enum StringState {
    Normal,
    Escape,
    Hex { value: u16, digits: u8, high: Option<u16> },
    LowSlash(u16),
    LowU(u16),
    Utf8 { bytes: [u8; 4], length: u8, have: u8 },
}

#[derive(Clone, Copy)]
enum Number {
    Minus, Zero, Integer, Dot, Fraction, Exponent, ExponentSign, ExponentDigits,
}

enum Token {
    None,
    String(StringTarget, StringState),
    Number(Number),
    Literal(&'static [u8], usize),
}

pub(crate) struct StateReader {
    frames: [Frame; MAX_DEPTH],
    depth: usize,
    token: Token,
    scratch: String,
    key_overflow: bool,
    id: Option<String>,
    name: String,
    seen_id: bool,
    seen_attributes: bool,
    seen_name: bool,
    require_id: bool,
}

impl StateReader {
    /// The caller has consumed the opening `{`.
    pub(crate) fn new() -> Self {
        let mut frames = [EMPTY; MAX_DEPTH];
        frames[0] = Frame { role: Role::State, ..EMPTY };
        Self {
            frames, depth: 1, token: Token::None, scratch: String::new(), key_overflow: false,
            id: None, name: String::new(), seen_id: false, seen_attributes: false, seen_name: false,
            require_id: true,
        }

    }

    fn push(&mut self, role: Role, phase: Phase) -> Result<(), Error> {
        if self.depth == MAX_DEPTH { return Err(Error::TooLarge); }
        self.frames[self.depth] = Frame { role, phase, field: Field::Other };
        self.depth += 1;
        Ok(())
    }

    fn close(&mut self) -> Result<Option<EntityChoice>, Error> {
        self.depth -= 1;
        if self.depth != 0 { return Ok(None); }
        Ok(Some(EntityChoice {
            id: match self.id.take() {
                Some(id) => id,
                None if !self.require_id => String::new(),
                None => return Err(Error::Invalid),
            },
            name: core::mem::take(&mut self.name),
        }))
    }

    fn start_string(&mut self, target: StringTarget) {
        self.scratch.clear();
        self.key_overflow = false;
        self.token = Token::String(target, StringState::Normal);
    }

    fn character(&mut self, target: StringTarget, character: char) -> Result<(), Error> {
        let limit = match target {
            StringTarget::Ignore => return Ok(()),
            StringTarget::Key => MAX_KEY_BYTES,
            StringTarget::Id => MAX_MEDIA_ID_BYTES,
            StringTarget::Name => MAX_NAME_BYTES,
        };
        if self.scratch.len().checked_add(character.len_utf8()).is_none_or(|length| length > limit) {
            return match target {
                StringTarget::Key => { self.key_overflow = true; Ok(()) }
                StringTarget::Name => Ok(()),
                StringTarget::Id => Err(Error::TooLarge),
                StringTarget::Ignore => Ok(()),
            };
        }
        self.scratch.try_reserve(character.len_utf8()).map_err(|_| Error::NoMemory)?;
        self.scratch.push(character);
        Ok(())
    }

    fn string_finished(&mut self, target: StringTarget) -> Result<(), Error> {
        match target {
            StringTarget::Id => self.id = Some(core::mem::take(&mut self.scratch)),
            StringTarget::Name => {
                self.scratch.retain(|character| !character.is_control());
                self.name = core::mem::take(&mut self.scratch);
            }
            StringTarget::Ignore => {}
            StringTarget::Key => {
                let frame = &mut self.frames[self.depth - 1];
                frame.field = match (frame.role, self.key_overflow, self.scratch.as_str()) {
                    (Role::State, false, "entity_id") => {
                        if self.seen_id { return Err(Error::Invalid); }
                        self.seen_id = true;
                        Field::EntityId
                    }
                    (Role::State, false, "attributes") => {
                        if self.seen_attributes { return Err(Error::Invalid); }
                        self.seen_attributes = true;
                        Field::Attributes
                    }
                    (Role::Attributes, false, "friendly_name") => {
                        if self.seen_name { return Err(Error::Invalid); }
                        self.seen_name = true;
                        Field::FriendlyName
                    }
                    _ => Field::Other,
                };
                frame.phase = Phase::ObjectColon;
            }
        }
        Ok(())
    }

    fn string_byte(&mut self, target: StringTarget, state: StringState, byte: u8) -> Result<(), Error> {
        let next = match state {
            StringState::Normal => match byte {
                b'"' => return self.string_finished(target),
                b'\\' => StringState::Escape,
                0..=0x1f => return Err(Error::Invalid),
                0x20..=0x7f => { self.character(target, char::from(byte))?; StringState::Normal }
                _ => {
                    let length = match byte {
                        0xc2..=0xdf => 2,
                        0xe0..=0xef => 3,
                        0xf0..=0xf4 => 4,
                        _ => return Err(Error::Invalid),
                    };
                    StringState::Utf8 { bytes: [byte, 0, 0, 0], length, have: 1 }
                }
            },
            StringState::Escape => match byte {
                b'u' => StringState::Hex { value: 0, digits: 0, high: None },
                _ => {
                    let character = match byte {
                        b'"' => '"', b'\\' => '\\', b'/' => '/', b'b' => '\x08',
                        b'f' => '\x0c', b'n' => '\n', b'r' => '\r', b't' => '\t',
                        _ => return Err(Error::Invalid),
                    };
                    self.character(target, character)?;
                    StringState::Normal
                }
            },
            StringState::Hex { value, digits, high } => {
                let digit = match byte {
                    b'0'..=b'9' => byte - b'0',
                    b'a'..=b'f' => byte - b'a' + 10,
                    b'A'..=b'F' => byte - b'A' + 10,
                    _ => return Err(Error::Invalid),
                };
                let value = (value << 4) | u16::from(digit);
                if digits != 3 {
                    StringState::Hex { value, digits: digits + 1, high }
                } else if let Some(high) = high {
                    if !(0xdc00..=0xdfff).contains(&value) { return Err(Error::Invalid); }
                    let code = 0x10000 + ((u32::from(high) - 0xd800) << 10) + u32::from(value) - 0xdc00;
                    self.character(target, char::from_u32(code).ok_or(Error::Invalid)?)?;
                    StringState::Normal
                } else if (0xd800..=0xdbff).contains(&value) {
                    StringState::LowSlash(value)
                } else {
                    self.character(target, char::from_u32(u32::from(value)).ok_or(Error::Invalid)?)?;
                    StringState::Normal
                }
            }
            StringState::LowSlash(high) => {
                if byte != b'\\' { return Err(Error::Invalid); }
                StringState::LowU(high)
            }
            StringState::LowU(high) => {
                if byte != b'u' { return Err(Error::Invalid); }
                StringState::Hex { value: 0, digits: 0, high: Some(high) }
            }
            StringState::Utf8 { mut bytes, length, have } => {
                if !(0x80..=0xbf).contains(&byte) { return Err(Error::Invalid); }
                bytes[have as usize] = byte;
                let have = have + 1;
                if have == length {
                    let text = core::str::from_utf8(&bytes[..length as usize]).map_err(|_| Error::Invalid)?;
                    self.character(target, text.chars().next().ok_or(Error::Invalid)?)?;
                    StringState::Normal
                } else {
                    StringState::Utf8 { bytes, length, have }
                }
            }
        };
        self.token = Token::String(target, next);
        Ok(())
    }

    fn value(&mut self, field: Field, byte: u8) -> Result<(), Error> {
        match field {
            Field::EntityId if byte != b'"' => return Err(Error::Invalid),
            Field::Attributes if !matches!(byte, b'{' | b'n') => return Err(Error::Invalid),
            Field::FriendlyName if !matches!(byte, b'"' | b'n') => return Err(Error::Invalid),
            _ => {}
        }
        match byte {
            b'{' => self.push(if field == Field::Attributes { Role::Attributes } else { Role::Other }, Phase::ObjectFirst),
            b'[' => self.push(Role::Other, Phase::ArrayFirst),
            b'"' => {
                self.start_string(match field {
                    Field::EntityId => StringTarget::Id,
                    Field::FriendlyName => StringTarget::Name,
                    _ => StringTarget::Ignore,
                });
                Ok(())
            }
            b't' => { self.token = Token::Literal(b"true", 1); Ok(()) }
            b'f' => { self.token = Token::Literal(b"false", 1); Ok(()) }
            b'n' => { self.token = Token::Literal(b"null", 1); Ok(()) }
            b'-' => { self.token = Token::Number(Number::Minus); Ok(()) }
            b'0' => { self.token = Token::Number(Number::Zero); Ok(()) }
            b'1'..=b'9' => { self.token = Token::Number(Number::Integer); Ok(()) }
            _ => Err(Error::Invalid),
        }
    }

    pub(crate) fn feed(&mut self, byte: u8) -> Result<Option<EntityChoice>, Error> {
        let token = core::mem::replace(&mut self.token, Token::None);
        match token {
            Token::String(target, state) => {
                self.string_byte(target, state, byte)?;
                return Ok(None);
            }
            Token::Literal(text, position) => {
                if text.get(position) != Some(&byte) { return Err(Error::Invalid); }
                if position + 1 < text.len() { self.token = Token::Literal(text, position + 1); }
                return Ok(None);
            }
            Token::Number(state) => {
                let next = match (state, byte) {
                    (Number::Minus, b'0') => Some(Number::Zero),
                    (Number::Minus, b'1'..=b'9') => Some(Number::Integer),
                    (Number::Integer, b'0'..=b'9') => Some(Number::Integer),
                    (Number::Zero | Number::Integer, b'.') => Some(Number::Dot),
                    (Number::Dot | Number::Fraction, b'0'..=b'9') => Some(Number::Fraction),
                    (Number::Zero | Number::Integer | Number::Fraction, b'e' | b'E') => Some(Number::Exponent),
                    (Number::Exponent, b'+' | b'-') => Some(Number::ExponentSign),
                    (Number::Exponent | Number::ExponentSign | Number::ExponentDigits, b'0'..=b'9') =>
                        Some(Number::ExponentDigits),
                    (Number::Zero | Number::Integer | Number::Fraction | Number::ExponentDigits, _) => None,
                    _ => return Err(Error::Invalid),
                };
                if let Some(next) = next {
                    self.token = Token::Number(next);
                    return Ok(None);
                }
            }
            Token::None => {}
        }
        if matches!(byte, b' ' | b'\n' | b'\r' | b'\t') { return Ok(None); }
        let frame = self.frames.get_mut(self.depth.checked_sub(1).ok_or(Error::Invalid)?).ok_or(Error::Invalid)?;
        match (frame.phase, byte) {
            (Phase::ObjectFirst, b'}') | (Phase::ObjectEnd, b'}')
            | (Phase::ArrayFirst, b']') | (Phase::ArrayEnd, b']') => self.close(),
            (Phase::ObjectFirst | Phase::ObjectKey, b'"') => {
                self.start_string(StringTarget::Key);
                Ok(None)
            }
            (Phase::ObjectColon, b':') => { frame.phase = Phase::ObjectValue; Ok(None) }
            (Phase::ObjectEnd, b',') => { frame.phase = Phase::ObjectKey; Ok(None) }
            (Phase::ArrayEnd, b',') => { frame.phase = Phase::ArrayValue; Ok(None) }
            (Phase::ObjectValue, _) => {
                let field = frame.field;
                frame.phase = Phase::ObjectEnd;
                self.value(field, byte)?;
                Ok(None)
            }
            (Phase::ArrayFirst | Phase::ArrayValue, _) => {
                frame.phase = Phase::ArrayEnd;
                self.value(Field::Other, byte)?;
                Ok(None)
            }
            _ => Err(Error::Invalid),
        }
    }
}

/// Validate and skip an arbitrary JSON value inside a surrounding object.
pub(crate) struct ValueSkipper(StateReader);

impl ValueSkipper {
    pub(crate) fn new() -> Self {
        let mut reader = StateReader::new();
        reader.require_id = false;
        reader.frames[0] = Frame { role: Role::Other, phase: Phase::ObjectValue, field: Field::Other };
        Self(reader)
    }

    /// Returns true before consuming the delimiter that follows the value.
    pub(crate) fn before(&mut self, byte: u8) -> Result<bool, Error> {
        let reader = &mut self.0;
        let delimiter = matches!(byte, b',' | b'}' | b' ' | b'\n' | b'\r' | b'\t');
        let complete = match &reader.token {
            Token::None => true,
            Token::Number(Number::Zero | Number::Integer | Number::Fraction | Number::ExponentDigits) => true,
            _ => false,
        };
        if delimiter && reader.depth == 1 && reader.frames[0].phase == Phase::ObjectEnd && complete {
            if reader.feed(b'}')?.is_none() { return Err(Error::Invalid); }
            return Ok(true);
        }
        if reader.feed(byte)?.is_some() { return Err(Error::Invalid); }
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;
    use crate::gallery_media_json::{self, Input};

    struct Bytes<'a>(&'a [u8]);
    impl Input for Bytes<'_> {
        type Error = ();
        fn read(&mut self, output: &mut [u8]) -> Result<usize, ()> {
            let count = self.0.len().min(output.len()).min(3);
            output[..count].copy_from_slice(&self.0[..count]);
            self.0 = &self.0[count..];
            Ok(count)
        }
    }

    fn parse(bytes: &[u8]) -> Result<EntityChoice, Error> {
        if bytes.first() != Some(&b'{') { return Err(Error::Invalid); }
        let mut reader = StateReader::new();
        let mut choice = None;
        for &byte in &bytes[1..] {
            if choice.is_some() { return Err(Error::Invalid); }
            choice = reader.feed(byte)?;
        }
        choice.ok_or(Error::Invalid)
    }

    #[test]
    fn projects_the_same_fields_as_the_existing_state_parser() {
        let cases: &[&[u8]] = &[
            br#"{"entity_id":"sensor.test"}"#,
            br#"{"attributes":null,"entity_id":"sensor.test"}"#,
            br#"{"attributes":{"friendly_name":null},"entity_id":"sensor.test"}"#,
            br#"{"attributes":{"friendly_name":"A \"quoted\" \uD83D\uDE80","nested":[true,null,-1.2e+3,{"x":"}"}]},"entity_id":"sensor.test"}"#,
            br#"{"entity_\u0069d":"sensor.test","attributes":{"friendly_\u006eame":"a\u000ab"}}"#,
            "{\"entity_id\":\"sensor.test\",\"attributes\":{\"friendly_name\":\"Wärmepumpe 🌡\"}}".as_bytes(),
        ];
        for bytes in cases {
            let expected = gallery_media_json::state_choice(&mut Bytes(bytes), 4096).unwrap();
            assert_eq!(parse(bytes).unwrap(), expected);
        }
    }

    #[test]
    fn rejects_invalid_json_and_duplicate_projected_fields() {
        let cases: &[&[u8]] = &[
            br#"{"entity_id":"sensor.a","entity_\u0069d":"sensor.b"}"#,
            br#"{"entity_id":"sensor.a","attributes":{},"attributes":null}"#,
            br#"{"entity_id":"sensor.a","attributes":{"friendly_name":"a","friendly_name":"b"}}"#,
            br#"{"entity_id":"sensor.a","ignored":[1,]}"#,
            br#"{"entity_id":"sensor.a","ignored":{"x":01}}"#,
            br#"{"entity_id":"sensor.a","ignored":1.e2}"#,
            br#"{"entity_id":"sensor.a","ignored":"\uD800x"}"#,
            br#"{"entity_id":"sensor.a","ignored":"\uDC00"}"#,
            b"{\"entity_id\":\"sensor.a\",\"ignored\":\"\xff\"}",
            br#"{"entity_id":"sensor.a","attributes":[]}"#,
        ];
        for bytes in cases {
            assert_eq!(parse(bytes), Err(Error::Invalid), "{:?}", bytes);
        }
    }

    #[test]
    fn mutations_match_existing_state_parser() {
        let fixtures: &[&[u8]] = &[
            br#"{"entity_id":"sensor.test","attributes":{"friendly_name":"A\uD83D\uDE80","ignored":[-123.4e+5,true,null,{"nested":"ok"}]}}"#,
            br#"{"attributes":null,"entity_id":"switch.test","state":"off","context":{}}"#,
        ];
        for fixture in fixtures {
            for index in 0..fixture.len() {
                for replacement in [b'"', b'\\', b',', b':', b']', b'}', b'0', b'n', 0xff] {
                    let mut mutated = fixture.to_vec();
                    mutated[index] = replacement;
                    let reference = gallery_media_json::state_choice(&mut Bytes(&mutated), 4096);
                    let actual = parse(&mutated);
                    match (reference, actual) {
                        (Ok(expected), Ok(actual)) => assert_eq!(actual, expected),
                        (Err(_), Err(_)) => {}
                        (reference, actual) => panic!("parser mismatch at {index}: {mutated:?}, {reference:?}, {actual:?}"),
                    }
                }
            }
        }
    }

    #[test]
    fn skips_large_irrelevant_values_without_growing_scratch() {
        let mut reader = StateReader::new();
        for &byte in br#""attributes":{"unused":""# { assert_eq!(reader.feed(byte), Ok(None)); }
        let chunk = [b'x'; 4096];
        for _ in 0..512 {
            for byte in chunk { assert_eq!(reader.feed(byte), Ok(None)); }
            assert!(reader.scratch.capacity() <= 128);
        }
        let mut output = Vec::new();
        for &byte in br#"","friendly_name":"Live"},"entity_id":"sensor.test"}"# {
            if let Some(choice) = reader.feed(byte).unwrap() { output.push(choice); }
        }
        assert_eq!(output, [EntityChoice { id: "sensor.test".into(), name: "Live".into() }]);
    }
}
