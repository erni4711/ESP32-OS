//! Fallible JSON values for bounded Home Assistant entity messages.

use alloc::{string::String, vec::Vec};

pub(crate) const MAX_DEPTH: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Error {
    Invalid,
    TooLarge,
    NoMemory,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Value {
    Null,
    Bool(bool),
    Number(Number),
    String(String),
    Array(Vec<Value>),
    Object(Vec<(String, Value)>),
}

#[derive(Debug, PartialEq)]
pub(crate) struct Number {
    signed: Option<i64>,
    unsigned: Option<u64>,
    float: Option<f64>,
    serialized_len: usize,
}

impl Number {
    pub(crate) fn as_i64(&self) -> Option<i64> {
        self.signed
    }

    pub(crate) fn as_u64(&self) -> Option<u64> {
        self.unsigned
    }

    pub(crate) fn as_f64(&self) -> Option<f64> {
        self.float
    }
}

impl Value {
    pub(crate) fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(value) => Some(value),
            _ => None,
        }
    }

    pub(crate) fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            _ => None,
        }
    }

    pub(crate) fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Number(value) => value.as_i64(),
            _ => None,
        }
    }

    pub(crate) fn as_u64(&self) -> Option<u64> {
        match self {
            Self::Number(value) => value.as_u64(),
            _ => None,
        }
    }

    pub(crate) fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Number(value) => value.as_f64(),
            _ => None,
        }
    }

    pub(crate) fn as_array(&self) -> Option<&[Value]> {
        match self {
            Self::Array(values) => Some(values),
            _ => None,
        }
    }

    pub(crate) fn as_object(&self) -> Option<&[(String, Value)]> {
        match self {
            Self::Object(values) => Some(values),
            _ => None,
        }
    }

    pub(crate) fn as_object_mut(&mut self) -> Option<&mut Vec<(String, Value)>> {
        match self {
            Self::Object(values) => Some(values),
            _ => None,
        }
    }

    pub(crate) fn get(&self, name: &str) -> Option<&Value> {
        let entries = self.as_object()?;
        entries.binary_search_by(|(key, _)| key.as_str().cmp(name)).ok().map(|index| &entries[index].1)
    }

    pub(crate) fn remove(&mut self, name: &str) -> Option<Value> {
        let entries = self.as_object_mut()?;
        let index = entries.binary_search_by(|(key, _)| key.as_str().cmp(name)).ok()?;
        Some(entries.remove(index).1)
    }

    pub(crate) fn remove_entry(&mut self, name: &str) -> Option<(String, Value)> {
        let entries = self.as_object_mut()?;
        let index = entries.binary_search_by(|(key, _)| key.as_str().cmp(name)).ok()?;
        Some(entries.remove(index))
    }

    pub(crate) fn serialized_len(&self) -> Result<usize, Error> {
        match self {
            Self::Null => Ok(4),
            Self::Bool(true) => Ok(4),
            Self::Bool(false) => Ok(5),
            Self::Number(number) => Ok(number.serialized_len),
            Self::String(value) => string_len(value),
            Self::Array(values) => {
                let mut length = 2usize;
                for (index, value) in values.iter().enumerate() {
                    length = length.checked_add(usize::from(index != 0))
                        .and_then(|length| length.checked_add(value.serialized_len().ok()?))
                        .ok_or(Error::TooLarge)?;
                }
                Ok(length)
            }
            Self::Object(values) => {
                let mut length = 2usize;
                for (index, (key, value)) in values.iter().enumerate() {
                    length = length.checked_add(usize::from(index != 0))
                        .and_then(|length| length.checked_add(string_len(key).ok()?))
                        .and_then(|length| length.checked_add(1))
                        .and_then(|length| length.checked_add(value.serialized_len().ok()?))
                        .ok_or(Error::TooLarge)?;
                }
                Ok(length)
            }
        }
    }

    pub(crate) fn structure(&self) -> Option<usize> {
        match self {
            Self::Array(values) => {
                let mut total = 1usize.checked_add(values.len().saturating_sub(1))?;
                for value in values {
                    total = total.checked_add(value.structure()?)?;
                }
                Some(total)
            }
            Self::Object(values) => {
                let mut total = 1usize.checked_add(values.len())?
                    .checked_add(values.len().saturating_sub(1))?;
                for (_, value) in values {
                    total = total.checked_add(value.structure()?)?;
                }
                Some(total)
            }
            _ => Some(0),
        }
    }
}

fn string_len(value: &str) -> Result<usize, Error> {
    value.bytes().try_fold(2usize, |length, byte| {
        length.checked_add(match byte {
            b'"' | b'\\' | b'\x08' | b'\t' | b'\n' | b'\x0c' | b'\r' => 2,
            0..=0x1f => 6,
            _ => 1,
        })
    }).ok_or(Error::TooLarge)
}

struct Parser<'a> {
    data: &'a [u8],
    offset: usize,
}

impl Parser<'_> {
    fn whitespace(&mut self) {
        while matches!(self.data.get(self.offset), Some(b' ' | b'\n' | b'\r' | b'\t')) {
            self.offset += 1;
        }
    }

    fn consume(&mut self, expected: u8) -> Result<(), Error> {
        if self.data.get(self.offset) != Some(&expected) {
            return Err(Error::Invalid);
        }
        self.offset += 1;
        Ok(())
    }

    fn string(&mut self) -> Result<String, Error> {
        self.string_inner(true)
    }

    fn string_inner(&mut self, retain: bool) -> Result<String, Error> {
        self.consume(b'"')?;
        let mut output = String::new();
        loop {
            let byte = *self.data.get(self.offset).ok_or(Error::Invalid)?;
            self.offset += 1;
            let character = match byte {
                b'"' => return Ok(output),
                0..=0x1f => return Err(Error::Invalid),
                b'\\' => {
                    let escape = *self.data.get(self.offset).ok_or(Error::Invalid)?;
                    self.offset += 1;
                    match escape {
                        b'"' => '"',
                        b'\\' => '\\',
                        b'/' => '/',
                        b'b' => '\x08',
                        b'f' => '\x0c',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'u' => {
                            let high = self.hex_quad()?;
                            let code = if (0xd800..=0xdbff).contains(&high) {
                                if self.data.get(self.offset..self.offset + 2) != Some(&b"\\u"[..]) {
                                    return Err(Error::Invalid);
                                }
                                self.offset += 2;
                                let low = self.hex_quad()?;
                                if !(0xdc00..=0xdfff).contains(&low) {
                                    return Err(Error::Invalid);
                                }
                                0x1_0000 + ((u32::from(high) - 0xd800) << 10) + (u32::from(low) - 0xdc00)
                            } else if (0xdc00..=0xdfff).contains(&high) {
                                return Err(Error::Invalid);
                            } else {
                                u32::from(high)
                            };
                            char::from_u32(code).ok_or(Error::Invalid)?
                        }
                        _ => return Err(Error::Invalid),
                    }
                }
                0x20..=0x7f => char::from(byte),
                _ => {
                    let text = core::str::from_utf8(self.data.get(self.offset - 1..).ok_or(Error::Invalid)?)
                        .map_err(|_| Error::Invalid)?;
                    let character = text.chars().next().ok_or(Error::Invalid)?;
                    self.offset += character.len_utf8() - 1;
                    character
                }
            };
            if retain {
                output.try_reserve(character.len_utf8()).map_err(|_| Error::NoMemory)?;
                output.push(character);
            }
        }
    }

    fn hex_quad(&mut self) -> Result<u16, Error> {
        let bytes = self.data.get(self.offset..self.offset.checked_add(4).ok_or(Error::Invalid)?)
            .ok_or(Error::Invalid)?;
        let mut value = 0u16;
        for &byte in bytes {
            value = value.checked_mul(16).ok_or(Error::Invalid)?;
            value += match byte {
                b'0'..=b'9' => u16::from(byte - b'0'),
                b'a'..=b'f' => u16::from(byte - b'a' + 10),
                b'A'..=b'F' => u16::from(byte - b'A' + 10),
                _ => return Err(Error::Invalid),
            };
        }
        self.offset += 4;
        Ok(value)
    }

    fn number(&mut self) -> Result<Number, Error> {
        let start = self.offset;
        if self.data.get(self.offset) == Some(&b'-') {
            self.offset += 1;
        }
        match self.data.get(self.offset) {
            Some(b'0') => self.offset += 1,
            Some(b'1'..=b'9') => {
                self.offset += 1;
                while matches!(self.data.get(self.offset), Some(b'0'..=b'9')) {
                    self.offset += 1;
                }
            }
            _ => return Err(Error::Invalid),
        }
        let mut integer = true;
        if self.data.get(self.offset) == Some(&b'.') {
            integer = false;
            self.offset += 1;
            let first_digit = self.offset;
            while matches!(self.data.get(self.offset), Some(b'0'..=b'9')) {
                self.offset += 1;
            }
            if self.offset == first_digit {
                return Err(Error::Invalid);
            }
        }
        if matches!(self.data.get(self.offset), Some(b'e' | b'E')) {
            integer = false;
            self.offset += 1;
            if matches!(self.data.get(self.offset), Some(b'+' | b'-')) {
                self.offset += 1;
            }
            let first_digit = self.offset;
            while matches!(self.data.get(self.offset), Some(b'0'..=b'9')) {
                self.offset += 1;
            }
            if self.offset == first_digit {
                return Err(Error::Invalid);
            }
        }
        let raw = core::str::from_utf8(&self.data[start..self.offset]).map_err(|_| Error::Invalid)?;
        let (signed, unsigned) = if integer {
            if raw.starts_with('-') {
                (raw.parse::<i64>().ok(), None)
            } else {
                let unsigned = raw.parse::<u64>().ok();
                let signed = raw.parse::<i64>().ok();
                (signed, unsigned)
            }
        } else {
            (None, None)
        };
        let float = raw.parse::<f64>().ok().filter(|value| value.is_finite());
        let exponent_has_implicit_sign = raw.find(['e', 'E']).is_some_and(|index| {
            !matches!(raw.as_bytes().get(index + 1), Some(b'+' | b'-'))
        });
        let serialized_len = raw.len().checked_add(usize::from(exponent_has_implicit_sign)).ok_or(Error::TooLarge)?;
        Ok(Number { signed, unsigned, float, serialized_len })
    }

    fn value(&mut self, depth: usize) -> Result<Value, Error> {
        self.whitespace();
        match self.data.get(self.offset) {
            Some(b'n') => {
                self.literal(b"null")?;
                Ok(Value::Null)
            }
            Some(b't') => {
                self.literal(b"true")?;
                Ok(Value::Bool(true))
            }
            Some(b'f') => {
                self.literal(b"false")?;
                Ok(Value::Bool(false))
            }
            Some(b'"') => self.string().map(Value::String),
            Some(b'[') => self.array(depth),
            Some(b'{') => self.object(depth),
            Some(b'-' | b'0'..=b'9') => self.number().map(Value::Number),
            _ => Err(Error::Invalid),
        }
    }

    fn skip(&mut self, depth: usize) -> Result<(), Error> {
        self.whitespace();
        match self.data.get(self.offset).copied() {
            Some(b'"') => { self.string_inner(false)?; }
            Some(open @ (b'{' | b'[')) => {
                if depth >= MAX_DEPTH { return Err(Error::TooLarge); }
                self.offset += 1;
                let close = if open == b'{' { b'}' } else { b']' };
                self.whitespace();
                if self.data.get(self.offset) == Some(&close) {
                    self.offset += 1;
                    return Ok(());
                }
                loop {
                    if open == b'{' {
                        self.string_inner(false)?;
                        self.whitespace();
                        self.consume(b':')?;
                    }
                    self.skip(depth + 1)?;
                    self.whitespace();
                    if self.data.get(self.offset) == Some(&close) {
                        self.offset += 1;
                        break;
                    }
                    self.consume(b',')?;
                    self.whitespace();
                }
            }
            Some(b'n') => self.literal(b"null")?,
            Some(b't') => self.literal(b"true")?,
            Some(b'f') => self.literal(b"false")?,
            Some(b'-' | b'0'..=b'9') => { self.number()?; }
            _ => return Err(Error::Invalid),
        }
        Ok(())
    }

    fn header_object(&mut self, level: usize) -> Result<Value, Error> {
        self.whitespace();
        if self.data.get(self.offset) != Some(&b'{') {
            let null = self.data.get(self.offset) == Some(&b'n');
            self.skip(level)?;
            return Ok(if null { Value::Null } else { Value::Bool(false) });
        }
        self.offset += 1;
        let mut entries: Vec<(String, Value)> = Vec::new();
        self.whitespace();
        if self.data.get(self.offset) == Some(&b'}') {
            self.offset += 1;
            return Ok(Value::Object(entries));
        }
        loop {
            let key = self.string()?;
            self.whitespace();
            self.consume(b':')?;
            self.whitespace();
            let nested = matches!((level, key.as_str()),
                (0, "event") | (1, "data") | (2, "new_state"));
            let scalar = matches!((level, key.as_str()),
                (0, "type" | "id" | "success") | (1, "event_type")
                | (2, "entity_id") | (3, "entity_id" | "state"));
            let value = if nested {
                Some(self.header_object(level + 1)?)
            } else if scalar {
                if matches!(self.data.get(self.offset), Some(b'{' | b'[')) {
                    self.skip(level + 1)?;
                    Some(Value::Null)
                } else {
                    Some(self.value(level + 1)?)
                }
            } else {
                self.skip(level + 1)?;
                None
            };
            if let Some(value) = value {
                if let Some((_, previous)) = entries.iter_mut().find(|(name, _)| name == &key) {
                    *previous = value;
                } else {
                    entries.try_reserve(1).map_err(|_| Error::NoMemory)?;
                    entries.push((key, value));
                }
            }
            self.whitespace();
            if self.data.get(self.offset) == Some(&b'}') {
                self.offset += 1;
                entries.sort_unstable_by(|a, b| a.0.cmp(&b.0));
                return Ok(Value::Object(entries));
            }
            self.consume(b',')?;
            self.whitespace();
        }
    }

    fn literal(&mut self, literal: &[u8]) -> Result<(), Error> {
        if self.data.get(self.offset..self.offset + literal.len()) != Some(literal) {
            return Err(Error::Invalid);
        }
        self.offset += literal.len();
        Ok(())
    }

    fn array(&mut self, depth: usize) -> Result<Value, Error> {
        if depth >= MAX_DEPTH {
            return Err(Error::TooLarge);
        }
        self.consume(b'[')?;
        self.whitespace();
        let mut values = Vec::new();
        if self.data.get(self.offset) == Some(&b']') {
            self.offset += 1;
            return Ok(Value::Array(values));
        }
        loop {
            values.try_reserve(1).map_err(|_| Error::NoMemory)?;
            values.push(self.value(depth + 1)?);
            self.whitespace();
            match self.data.get(self.offset) {
                Some(b',') => self.offset += 1,
                Some(b']') => {
                    self.offset += 1;
                    return Ok(Value::Array(values));
                }
                _ => return Err(Error::Invalid),
            }
        }
    }

    fn object(&mut self, depth: usize) -> Result<Value, Error> {
        if depth >= MAX_DEPTH {
            return Err(Error::TooLarge);
        }
        self.consume(b'{')?;
        self.whitespace();
        let mut entries: Vec<(String, Value)> = Vec::new();
        if self.data.get(self.offset) == Some(&b'}') {
            self.offset += 1;
            return Ok(Value::Object(entries));
        }
        loop {
            let key = self.string()?;
            self.whitespace();
            self.consume(b':')?;
            let value = self.value(depth + 1)?;
            if let Some((_, previous)) = entries.iter_mut().find(|(name, _)| name == &key) {
                *previous = value;
            } else {
                entries.try_reserve(1).map_err(|_| Error::NoMemory)?;
                entries.push((key, value));
            }
            self.whitespace();
            match self.data.get(self.offset) {
                Some(b',') => {
                    self.offset += 1;
                    self.whitespace();
                }
                Some(b'}') => {
                    self.offset += 1;
                    entries.sort_unstable_by(|a, b| a.0.cmp(&b.0));
                    return Ok(Value::Object(entries));
                }
                _ => return Err(Error::Invalid),
            }
        }
    }
}

pub(crate) fn from_slice(data: &[u8]) -> Result<Value, Error> {
    if data.len() > crate::ha::MAX_MESSAGE_BYTES {
        return Err(Error::TooLarge);
    }
    if !crate::ha_entity_complexity::message_within_limit(data) {
        return Err(Error::TooLarge);
    }
    let mut parser = Parser { data, offset: 0 };
    let value = parser.value(0)?;
    parser.whitespace();
    if parser.offset != data.len() {
        return Err(Error::Invalid);
    }
    Ok(value)
}

pub(crate) fn header_from_slice(data: &[u8]) -> Result<Value, Error> {
    if data.len() > crate::ha::MAX_MESSAGE_BYTES { return Err(Error::TooLarge); }
    let mut parser = Parser { data, offset: 0 };
    let value = parser.header_object(0)?;
    parser.whitespace();
    if parser.offset != data.len() { return Err(Error::Invalid); }
    Ok(value)
}

#[cfg(test)]
#[path = "ha_entity_json_tests.rs"]
mod tests;
