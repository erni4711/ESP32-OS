//! Validate an inbox envelope without expanding unrelated message bodies.
use alloc::vec::Vec;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Error {
    Invalid,
    NoMemory,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Kind,
    Id,
    Result,
    Success,
    Other,
}

#[derive(Clone, Copy)]
enum Frame {
    Empty,
    Array { first: bool },
    Object { first: bool },
}

const INLINE_STACK: usize = 32;

struct Stack {
    inline: [Frame; INLINE_STACK],
    overflow: Vec<Frame>,
    len: usize,
}

impl Stack {
    fn new() -> Self {
        Self { inline: [Frame::Empty; INLINE_STACK], overflow: Vec::new(), len: 0 }
    }

    fn push(&mut self, frame: Frame) -> Result<(), Error> {
        if self.len < INLINE_STACK {
            self.inline[self.len] = frame;
        } else {
            self.overflow.try_reserve(1).map_err(|_| Error::NoMemory)?;
            self.overflow.push(frame);
        }
        self.len += 1;
        Ok(())
    }

    fn last_mut(&mut self) -> Option<&mut Frame> {
        if self.len > INLINE_STACK {
            self.overflow.last_mut()
        } else {
            self.inline.get_mut(self.len.checked_sub(1)?)
        }
    }

    fn pop(&mut self) -> Option<Frame> {
        if self.len == 0 { return None; }
        self.len -= 1;
        if self.len >= INLINE_STACK {
            self.overflow.pop()
        } else {
            Some(core::mem::replace(&mut self.inline[self.len], Frame::Empty))
        }
    }

    fn is_empty(&self) -> bool {
        self.len == 0
    }
}

struct Scanner<'a> {
    data: &'a [u8],
    offset: usize,
    stack: Stack,
}

impl<'a> Scanner<'a> {
    fn whitespace(&mut self) {
        while matches!(self.data.get(self.offset), Some(b' ' | b'\n' | b'\r' | b'\t')) {
            self.offset += 1;
        }
    }

    fn consume(&mut self, byte: u8) -> Result<(), Error> {
        if self.data.get(self.offset) != Some(&byte) { return Err(Error::Invalid); }
        self.offset += 1;
        Ok(())
    }

    fn string(&mut self) -> Result<Field, Error> {
        self.consume(b'"')?;
        let mut key = [0u8; 7];
        let mut length = 0usize;
        loop {
            let byte = *self.data.get(self.offset).ok_or(Error::Invalid)?;
            self.offset += 1;
            let decoded = match byte {
                b'"' => break,
                0..=0x1f => return Err(Error::Invalid),
                b'\\' => {
                    let escape = *self.data.get(self.offset).ok_or(Error::Invalid)?;
                    self.offset += 1;
                    match escape {
                        b'"' | b'\\' | b'/' => escape,
                        b'b' => 8,
                        b'f' => 12,
                        b'n' => b'\n',
                        b'r' => b'\r',
                        b't' => b'\t',
                        b'u' => {
                            let code = hex_quad(&self.data[self.offset..]).ok_or(Error::Invalid)?;
                            self.offset += 4;
                            if (0xd800..=0xdbff).contains(&code) {
                                if self.data.get(self.offset..self.offset + 2) != Some(&b"\\u"[..]) {
                                    return Err(Error::Invalid);
                                }
                                let low = hex_quad(&self.data[self.offset + 2..]).ok_or(Error::Invalid)?;
                                if !(0xdc00..=0xdfff).contains(&low) { return Err(Error::Invalid); }
                                self.offset += 6;
                            } else if (0xdc00..=0xdfff).contains(&code) {
                                return Err(Error::Invalid);
                            }
                            u8::try_from(code).unwrap_or(0xff)
                        }
                        _ => return Err(Error::Invalid),
                    }
                }
                _ => byte,
            };
            if length < key.len() { key[length] = decoded; }
            length = length.saturating_add(1);
        }
        Ok(match (length, &key) {
            (4, [b't', b'y', b'p', b'e', _, _, _]) => Field::Kind,
            (2, [b'i', b'd', _, _, _, _, _]) => Field::Id,
            (6, [b'r', b'e', b's', b'u', b'l', b't', _]) => Field::Result,
            (7, b"success") => Field::Success,
            _ => Field::Other,
        })
    }

    fn number(&mut self) -> Result<(), Error> {
        if self.data.get(self.offset) == Some(&b'-') { self.offset += 1; }
        match self.data.get(self.offset) {
            Some(b'0') => {
                self.offset += 1;
                if matches!(self.data.get(self.offset), Some(b'0'..=b'9')) { return Err(Error::Invalid); }
            }
            Some(b'1'..=b'9') => {
                self.offset += 1;
                while matches!(self.data.get(self.offset), Some(b'0'..=b'9')) { self.offset += 1; }
            }
            _ => return Err(Error::Invalid),
        }
        if self.data.get(self.offset) == Some(&b'.') {
            self.offset += 1;
            let start = self.offset;
            while matches!(self.data.get(self.offset), Some(b'0'..=b'9')) { self.offset += 1; }
            if self.offset == start { return Err(Error::Invalid); }
        }
        if matches!(self.data.get(self.offset), Some(b'e' | b'E')) {
            self.offset += 1;
            if matches!(self.data.get(self.offset), Some(b'+' | b'-')) { self.offset += 1; }
            let start = self.offset;
            while matches!(self.data.get(self.offset), Some(b'0'..=b'9')) { self.offset += 1; }
            if self.offset == start { return Err(Error::Invalid); }
        }
        Ok(())
    }

    fn literal(&mut self, text: &[u8]) -> Result<(), Error> {
        if self.data.get(self.offset..self.offset + text.len()) != Some(text) { return Err(Error::Invalid); }
        self.offset += text.len();
        Ok(())
    }

    fn string_char(&mut self) -> Result<Option<char>, Error> {
        let byte = *self.data.get(self.offset).ok_or(Error::Invalid)?;
        self.offset += 1;
        match byte {
            b'"' => Ok(None),
            0..=0x1f => Err(Error::Invalid),
            b'\\' => {
                let escape = *self.data.get(self.offset).ok_or(Error::Invalid)?;
                self.offset += 1;
                let character = match escape {
                    b'"' => '"',
                    b'\\' => '\\',
                    b'/' => '/',
                    b'b' => '\x08',
                    b'f' => '\x0c',
                    b'n' => '\n',
                    b'r' => '\r',
                    b't' => '\t',
                    b'u' => {
                        let high = hex_quad(&self.data[self.offset..]).ok_or(Error::Invalid)?;
                        self.offset += 4;
                        let code = if (0xd800..=0xdbff).contains(&high) {
                            if self.data.get(self.offset..self.offset + 2) != Some(&b"\\u"[..]) {
                                return Err(Error::Invalid);
                            }
                            self.offset += 2;
                            let low = hex_quad(&self.data[self.offset..]).ok_or(Error::Invalid)?;
                            self.offset += 4;
                            if !(0xdc00..=0xdfff).contains(&low) { return Err(Error::Invalid); }
                            0x1_0000 + ((u32::from(high) - 0xd800) << 10) + (u32::from(low) - 0xdc00)
                        } else if (0xdc00..=0xdfff).contains(&high) {
                            return Err(Error::Invalid);
                        } else {
                            u32::from(high)
                        };
                        char::from_u32(code).ok_or(Error::Invalid)?
                    }
                    _ => return Err(Error::Invalid),
                };
                Ok(Some(character))
            }
            0x20..=0x7f => Ok(Some(char::from(byte))),
            _ => {
                let text = core::str::from_utf8(&self.data[self.offset - 1..]).map_err(|_| Error::Invalid)?;
                let character = text.chars().next().ok_or(Error::Invalid)?;
                self.offset += character.len_utf8() - 1;
                Ok(Some(character))
            }
        }
    }

    fn string_matches(&mut self, expected: &str) -> Result<bool, Error> {
        self.consume(b'"')?;
        let mut expected = expected.chars();
        loop {
            match self.string_char()? {
                Some(actual) if expected.next() == Some(actual) => {}
                Some(_) => return Ok(false),
                None => return Ok(expected.next().is_none()),
            }
        }
    }

    fn string_owned(&mut self) -> Result<alloc::string::String, Error> {
        use core::fmt::Write as _;
        let mut output = alloc::string::String::new();
        self.consume(b'"')?;
        while let Some(character) = self.string_char()? {
            output.try_reserve(character.len_utf8()).map_err(|_| Error::NoMemory)?;
            output.write_char(character).map_err(|_| Error::Invalid)?;
        }
        Ok(output)
    }

    fn value(&mut self) -> Result<(), Error> {
        let mut need_value = true;
        loop {
            if need_value {
                self.whitespace();
                match self.data.get(self.offset) {
                    Some(b'"') => { self.string()?; }
                    Some(b'-' | b'0'..=b'9') => self.number()?,
                    Some(b't') => self.literal(b"true")?,
                    Some(b'f') => self.literal(b"false")?,
                    Some(b'n') => self.literal(b"null")?,
                    Some(b'[' | b'{') => {
                        let frame = if self.data[self.offset] == b'[' {
                            Frame::Array { first: true }
                        } else {
                            Frame::Object { first: true }
                        };
                        self.stack.push(frame)?;
                        self.offset += 1;
                    }
                    _ => return Err(Error::Invalid),
                }
                need_value = false;
            }
            if self.stack.is_empty() { return Ok(()); }
            self.whitespace();
            let Some(frame) = self.stack.last_mut() else { return Err(Error::Invalid); };
            let (first, end, object) = match frame {
                Frame::Array { first } => (first, b']', false),
                Frame::Object { first } => (first, b'}', true),
                Frame::Empty => return Err(Error::Invalid),
            };
            if self.data.get(self.offset) == Some(&end) {
                self.offset += 1;
                self.stack.pop();
                continue;
            }
            if !*first {
                self.consume(b',')?;
                self.whitespace();
            } else {
                *first = false;
            }
            if object {
                self.string()?;
                self.whitespace();
                self.consume(b':')?;
            }
            need_value = true;
        }
    }
}

fn hex_quad(data: &[u8]) -> Option<u16> {
    data.get(..4)?.iter().try_fold(0u16, |value, byte| {
        let digit = match byte {
            b'0'..=b'9' => byte - b'0',
            b'a'..=b'f' => byte - b'a' + 10,
            b'A'..=b'F' => byte - b'A' + 10,
            _ => return None,
        };
        Some((value << 4) | u16::from(digit))
    })
}

pub(crate) fn message_id(data: &[u8]) -> Result<Option<u64>, Error> {
    if core::str::from_utf8(data).is_err() { return Err(Error::Invalid); }
    let mut scanner = Scanner { data, offset: 0, stack: Stack::new() };
    scanner.whitespace();
    scanner.consume(b'{')?;
    let mut kind_is_string = false;
    let mut id = None;
    scanner.whitespace();
    if scanner.data.get(scanner.offset) != Some(&b'}') {
        loop {
            let field = scanner.string()?;
            scanner.whitespace();
            scanner.consume(b':')?;
            scanner.whitespace();
            let start = scanner.offset;
            let is_string = scanner.data.get(start) == Some(&b'"');
            scanner.value()?;
            match field {
                Field::Kind => kind_is_string = is_string,
                Field::Id => {
                    id = core::str::from_utf8(&data[start..scanner.offset]).ok().and_then(|value| value.parse().ok());
                }
                _ => {}
            }
            scanner.whitespace();
            match scanner.data.get(scanner.offset) {
                Some(b',') => {
                    scanner.offset += 1;
                    scanner.whitespace();
                }
                Some(b'}') => break,
                _ => return Err(Error::Invalid),
            }
        }
    }
    scanner.consume(b'}')?;
    scanner.whitespace();
    if scanner.offset != data.len() || !kind_is_string { return Err(Error::Invalid); }
    Ok(id)
}

/// Recognize only flat result messages after `message_id` has validated them.
pub(crate) fn simple_result(data: &[u8]) -> Option<(u64, bool)> {
    let mut scanner = Scanner { data, offset: 0, stack: Stack::new() };
    scanner.whitespace();
    scanner.consume(b'{').ok()?;
    let mut id = None;
    let mut is_result = false;
    let mut success = None;
    loop {
        scanner.whitespace();
        let field = scanner.string().ok()?;
        scanner.whitespace();
        scanner.consume(b':').ok()?;
        scanner.whitespace();
        let start = scanner.offset;
        if matches!(data.get(start), Some(b'[' | b'{')) { return None; }
        let kind = if field == Field::Kind && data.get(start) == Some(&b'"') {
            Some(scanner.string().ok()?)
        } else {
            scanner.value().ok()?;
            None
        };
        let raw = &data[start..scanner.offset];
        match field {
            Field::Kind => is_result = kind == Some(Field::Result),
            Field::Id => id = core::str::from_utf8(raw).ok().and_then(|value| value.parse::<u64>().ok()),
            Field::Success => success = match raw {
                b"true" => Some(true),
                b"false" => Some(false),
                _ => return None,
            },
            Field::Result if raw == b"null" => {}
            _ => return None,
        }
        scanner.whitespace();
        match data.get(scanner.offset) {
            Some(b',') => scanner.offset += 1,
            Some(b'}') => break,
            _ => return None,
        }
    }
    if is_result { Some((id?, success?)) } else { None }
}

/// Parse a minimal initial entity event without constructing a JSON DOM.
pub(crate) fn simple_initial_state(data: &[u8], id: u64, entity: &str) -> Result<Option<alloc::string::String>, Error> {
    let mut scanner = Scanner { data, offset: 0, stack: Stack::new() };
    let parse = (|| {
        scanner.whitespace();
        scanner.consume(b'{')?;
        scanner.whitespace();
        if !scanner.string_matches("id")? { return Err(Error::Invalid); }
        scanner.whitespace();
        scanner.consume(b':')?;
        scanner.whitespace();
        let start = scanner.offset;
        scanner.number()?;
        if core::str::from_utf8(&data[start..scanner.offset]).ok().and_then(|value| value.parse::<u64>().ok()) != Some(id) {
            return Err(Error::Invalid);
        }
        scanner.whitespace();
        scanner.consume(b',')?;
        scanner.whitespace();
        if !scanner.string_matches("type")? { return Err(Error::Invalid); }
        scanner.whitespace();
        scanner.consume(b':')?;
        scanner.whitespace();
        if !scanner.string_matches("event")? { return Err(Error::Invalid); }
        scanner.whitespace();
        scanner.consume(b',')?;
        scanner.whitespace();
        if !scanner.string_matches("event")? { return Err(Error::Invalid); }
        scanner.whitespace();
        scanner.consume(b':')?;
        scanner.whitespace();
        scanner.consume(b'{')?;
        scanner.whitespace();
        if !scanner.string_matches("a")? { return Err(Error::Invalid); }
        scanner.whitespace();
        scanner.consume(b':')?;
        scanner.whitespace();
        scanner.consume(b'{')?;
        scanner.whitespace();
        if !scanner.string_matches(entity)? { return Err(Error::Invalid); }
        scanner.whitespace();
        scanner.consume(b':')?;
        scanner.whitespace();
        scanner.consume(b'{')?;
        scanner.whitespace();
        if !scanner.string_matches("s")? { return Err(Error::Invalid); }
        scanner.whitespace();
        scanner.consume(b':')?;
        scanner.whitespace();
        let state = scanner.string_owned()?;
        scanner.whitespace();
        scanner.consume(b'}')?;
        scanner.whitespace();
        scanner.consume(b'}')?;
        scanner.whitespace();
        scanner.consume(b'}')?;
        scanner.whitespace();
        scanner.consume(b'}')?;
        scanner.whitespace();
        if scanner.offset != data.len() { return Err(Error::Invalid); }
        Ok(state)
    })();
    match parse {
        Ok(state) => Ok(Some(state)),
        Err(Error::NoMemory) => Err(Error::NoMemory),
        Err(Error::Invalid) => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::format;
    use serde_json::Value;

    fn expected(data: &[u8]) -> Result<Option<u64>, Error> {
        serde_json::from_slice::<Value>(data).map_err(|_| Error::Invalid).and_then(|value| {
            let object = value.as_object().ok_or(Error::Invalid)?;
            object.get("type").and_then(Value::as_str).ok_or(Error::Invalid)?;
            Ok(object.get("id").and_then(Value::as_u64))
        })
    }

    #[test]
    fn envelope_matches_value_parsing_for_ids_and_message_types() {
        for data in [
            &br#"{"type":"pong","id":9}"#[..],
            br#"{"t\u0079pe":"re\u0073ult","\u0069d":2,"body":[{"x":true}]}"#,
            br#"{"type":"pong","\u0074ype":null,"id":2}"#,
            br#"{"type":null,"\u0074ype":"pong","id":2}"#,
            br#"{"type":"pong","id":7,"\u0069d":3}"#,
            br#"{"type":"pong","\u0069d":3,"id":null}"#,
            br#"{"type":"\ud83d\ude00","id":3,"body":{"escaped\"key":"value\\end"}}"#,
            br#"{"type":null,"type":"pong","id":1,"id":2}"#,
            br#"{"type":"pong","id":2,"id":null}"#,
            br#"{"type":"pong","id":-0}"#,
            br#"{"type":"pong","id":2.0}"#,
            br#"{"type":"pong","id":2e0}"#,
            br#"{"type":"pong","id":9223372036854775808}"#,
            br#"{"type":"pong","id":18446744073709551616}"#,
            br#"{"type":"pong","id":"2"}"#,
            br#"{"type":"pong","id":[2]}"#,
            br#"{"type":"pong","ignored":1e9999}"#,
            br#"{"type":"pong","ignored":123456789012345678901234567890}"#,
            br#"{"type":[],"id":2}"#,
            br#"{"type":123456789012345678901234567890,"id":2}"#,
            br#"{"type":"pong","type":null,"id":2}"#,
            br#"{"id":2}"#,
            br#"{"type":"pong","ignored":[1,]}"#,
            br#"{"type":"pong","id":2,"ignored":{"nested":[true,{"bad":}]}}"#,
            br#"{"type":"pong","id":2,"ignored":"bad\q"}"#,
            br#"{"type":"pong","id":2,"ignored":"\ud800"}"#,
            br#"{"type":"pong","id":2,"ignored":"\udc00"}"#,
            br#"{"type":"pong","id":2,"ignored":"\ud800\u0041"}"#,
            br#"{"type":"pong","id":2,"ignored":"\ud800\ud800"}"#,
            br#"{"type":"pong","id":2,"ignored":"\\ud800"}"#,
            br#"{"type":"pong","id":2,"ignored":{"\ud83d\ude00":"\ud83d\ude00"}}"#,
            br#"{"type":"pong","id":2,"ignored":{"\ud800":"value"}}"#,
            br#"{"type":"pong","id":2} trailing"#,
            br#"{"type":"pong","id":2,"ignored":"unterminated}"#,
            br#"{"type":"pong","id":01}"#,
            br#"[]"#,
        ] {
            assert_eq!(message_id(data), expected(data), "input: {}", core::str::from_utf8(data).unwrap());
        }

        let invalid_utf8 = b"{\"type\":\"pong\",\"ignored\":\"\xff\"}";
        assert!(serde_json::from_slice::<Value>(invalid_utf8).is_err());
        assert_eq!(message_id(invalid_utf8), Err(Error::Invalid));
    }

    #[test]
    fn mutations_match_full_parser() {
        for original in [
            &br#"{"type":"event","id":123,"event":{"a":[true,null,{"k":"escaped\\\""}]}}"#[..],
            br#"{"\u0074ype":"pong","id":-0,"id":2.5e+4,"ignored":{"x":[]}}"#,
            br#"{"type":"pong","id":18446744073709551615,"ignored":"\ud83d\ude00"}"#,
        ] {
            for index in 0..original.len() {
                let mut removed = original.to_vec();
                removed.remove(index);
                assert_eq!(message_id(&removed), expected(&removed), "deleted byte {index}: {removed:?}");
                for replacement in 0..=127u8 {
                    let mut changed = original.to_vec();
                    changed[index] = replacement;
                    assert_eq!(message_id(&changed), expected(&changed), "byte {index}: {changed:?}");
                }
            }
        }
    }

    #[test]
    fn deeply_nested_unrelated_values_do_not_use_the_call_stack() {
        let depth = 4_000;
        let input = format!(r#"{{"type":"pong","ignored":{}0{}}}"#, "[".repeat(depth), "]".repeat(depth));
        assert_eq!(message_id(input.as_bytes()), Ok(None));
        let invalid = format!(r#"{{"type":"pong","ignored":{}0{}}}"#, "[".repeat(depth), "]".repeat(depth - 1));
        assert_eq!(message_id(invalid.as_bytes()), Err(Error::Invalid));
    }

    #[test]
    fn ignored_unicode_escapes_match_full_parser_at_surrogate_boundaries() {
        for first in [0xd7ffu16, 0xd800, 0xdbff, 0xdc00, 0xdfff, 0xe000] {
            for second in [None, Some(0xd7ffu16), Some(0xd800), Some(0xdbff), Some(0xdc00), Some(0xdfff), Some(0xe000)] {
                let suffix = second.map_or_else(Default::default, |value| format!("\\u{value:04x}"));
                let input = format!(r#"{{"type":"pong","ignored":"\u{first:04x}{suffix}"}}"#);
                assert_eq!(
                    message_id(input.as_bytes()).is_ok(),
                    serde_json::from_str::<Value>(&input).is_ok(),
                    "input: {input}"
                );
            }
        }
    }

    #[test]
    fn minimal_initial_state_parser_only_accepts_exact_flat_events() {
        for data in [
            &br#"{"id":2,"type":"event","event":{"a":{"sensor.room":{"s":"on"}}}}"#[..],
            br#" { "i\u0064" : 2 , "type" : "event" , "event" : { "a" : { "sensor.room" : { "s" : "snowman \u2603 \ud83d\ude00" } } } } "#,
            br#"{"id":2,"type":"event","event":{"a":{"sensor.\u0072oom":{"s":"line\nbreak \"quoted\""}}}}"#,
        ] {
            let parsed = serde_json::from_slice::<Value>(data).unwrap();
            let expected = parsed["event"]["a"]["sensor.room"]["s"].as_str().unwrap();
            assert_eq!(simple_initial_state(data, 2, "sensor.room").unwrap().as_deref(), Some(expected));
        }

        for data in [
            &br#"{"type":"event","id":2,"event":{"a":{"sensor.room":{"s":"on"}}}}"#[..],
            br#"{"id":2,"type":"event","event":{"a":{"sensor.room":{"s":"on","a":{}}}}}"#,
            br#"{"id":2,"type":"event","event":{"a":{"sensor.room":{"s":"first","s":"last"}}}}"#,
            br#"{"id":2,"type":"event","event":{"a":{"sensor.room":{"s":"on"}}},"extra":null}"#,
            br#"{"id":2,"type":"event","event":{"a":{"sensor.other":{"s":"on"}}}}"#,
            br#"{"id":2,"type":"event","event":{"a":{"sensor.room":{"s":"bad\q"}}}}"#,
        ] {
            assert_eq!(simple_initial_state(data, 2, "sensor.room").unwrap(), None);
        }
    }
}
