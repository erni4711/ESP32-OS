//! Incremental parsing of one Home Assistant media browse response.

use alloc::{string::String, vec::Vec};
use crate::gallery::{MAX_MEDIA_BROWSE_MESSAGE_BYTES, MAX_MEDIA_ID_BYTES, MAX_REQUEST_URL_BYTES};
use crate::gallery_scan::{self, Item, Scanner, Store};

const BUFFER: usize = 512;
const MAX_DEPTH: usize = 32;

pub trait Input {
    type Error;
    /// Return zero only at the end of the message.
    fn read(&mut self, output: &mut [u8]) -> Result<usize, Self::Error>;
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error<I, S> {
    Input(I),
    Scan(gallery_scan::Error<S>),
    Invalid,
    TooLarge,
    NoMemory,
    RemoteFailure,
}

struct Parser<'a, I: Input, S> {
    input: &'a mut I,
    buffer: [u8; BUFFER],
    offset: usize,
    length: usize,
    total: usize,
    limit: usize,
    marker: core::marker::PhantomData<S>,
}

impl<I: Input, S> Parser<'_, I, S> {
    fn peek(&mut self) -> Result<Option<u8>, Error<I::Error, S>> {
        if self.offset == self.length {
            let capacity = BUFFER.min(self.limit.saturating_sub(self.total) + 1);
            let count = self.input.read(&mut self.buffer[..capacity]).map_err(Error::Input)?;
            if count > capacity { return Err(Error::Invalid); }
            if count > self.limit.saturating_sub(self.total) {
                return Err(Error::TooLarge);
            }
            self.offset = 0;
            self.length = count;
            self.total += count;
        }
        Ok(self.buffer.get(self.offset).copied().filter(|_| self.offset < self.length))
    }

    fn take(&mut self) -> Result<u8, Error<I::Error, S>> {
        let value = self.peek()?.ok_or(Error::Invalid)?;
        self.offset += 1;
        Ok(value)
    }

    fn whitespace(&mut self) -> Result<(), Error<I::Error, S>> {
        while matches!(self.peek()?, Some(b' ' | b'\n' | b'\r' | b'\t')) {
            self.offset += 1;
        }
        Ok(())
    }

    fn expect(&mut self, expected: u8) -> Result<(), Error<I::Error, S>> {
        self.whitespace()?;
        if self.take()? != expected { return Err(Error::Invalid); }
        Ok(())
    }

    fn append(output: &mut Option<(&mut String, bool)>, prefix: &mut Option<&mut String>, text: &str) -> Result<(), Error<I::Error, S>> {
        if let Some(prefix) = prefix {
            if prefix.len() + text.len() <= 128 {
                prefix.try_reserve(text.len()).map_err(|_| Error::NoMemory)?;
                prefix.push_str(text);
            }
        }
        if let Some((output, tail)) = output {
            if *tail {
                while output.len() + text.len() > 5 {
                    output.remove(0);
                }
            }
            if output.len().checked_add(text.len()).is_none_or(|length| length > MAX_MEDIA_ID_BYTES) {
                return Err(Error::TooLarge);
            }
            output.try_reserve(text.len()).map_err(|_| Error::NoMemory)?;
            output.push_str(text);
        }
        Ok(())
    }

    fn hex(&mut self) -> Result<u16, Error<I::Error, S>> {
        let mut value = 0u16;
        for _ in 0..4 {
            let digit = self.take()?;
            value = (value << 4) | u16::from(match digit {
                b'0'..=b'9' => digit - b'0',
                b'a'..=b'f' => digit - b'a' + 10,
                b'A'..=b'F' => digit - b'A' + 10,
                _ => return Err(Error::Invalid),
            });
        }
        Ok(value)
    }

    fn string(&mut self, mut output: Option<(&mut String, bool)>) -> Result<(), Error<I::Error, S>> {
        self.string_with_prefix(output.take(), None)
    }

    fn string_with_prefix(&mut self, mut output: Option<(&mut String, bool)>, mut prefix: Option<&mut String>) -> Result<(), Error<I::Error, S>> {
        self.expect(b'"')?;
        loop {
            let byte = self.take()?;
            match byte {
                b'"' => return Ok(()),
                0..=0x1f => return Err(Error::Invalid),
                b'\\' => {
                    let escaped = self.take()?;
                    let character = match escaped {
                        b'"' => '"', b'\\' => '\\', b'/' => '/', b'b' => '\x08',
                        b'f' => '\x0c', b'n' => '\n', b'r' => '\r', b't' => '\t',
                        b'u' => {
                            let high = self.hex()?;
                            let code = if (0xd800..=0xdbff).contains(&high) {
                                if self.take()? != b'\\' || self.take()? != b'u' { return Err(Error::Invalid); }
                                let low = self.hex()?;
                                if !(0xdc00..=0xdfff).contains(&low) { return Err(Error::Invalid); }
                                0x10000 + ((u32::from(high) - 0xd800) << 10) + u32::from(low) - 0xdc00
                            } else {
                                u32::from(high)
                            };
                            char::from_u32(code).ok_or(Error::Invalid)?
                        }
                        _ => return Err(Error::Invalid),
                    };
                    Self::append(&mut output, &mut prefix, character.encode_utf8(&mut [0; 4]))?;
                }
                0x20..=0x7f => Self::append(&mut output, &mut prefix, core::str::from_utf8(&[byte]).map_err(|_| Error::Invalid)?)?,
                _ => {
                    let count = match byte {
                        0xc2..=0xdf => 2,
                        0xe0..=0xef => 3,
                        0xf0..=0xf4 => 4,
                        _ => return Err(Error::Invalid),
                    };
                    let mut bytes = [0; 4];
                    bytes[0] = byte;
                    for target in &mut bytes[1..count] { *target = self.take()?; }
                    Self::append(&mut output, &mut prefix, core::str::from_utf8(&bytes[..count]).map_err(|_| Error::Invalid)?)?;
                }
            }
        }
    }

    fn literal(&mut self, literal: &[u8]) -> Result<(), Error<I::Error, S>> {
        for expected in literal {
            if self.take()? != *expected { return Err(Error::Invalid); }
        }
        Ok(())
    }

    fn boolean(&mut self) -> Result<bool, Error<I::Error, S>> {
        self.whitespace()?;
        match self.peek()? {
            Some(b't') => { self.literal(b"true")?; Ok(true) }
            Some(b'f') => { self.literal(b"false")?; Ok(false) }
            _ => Err(Error::Invalid),
        }
    }

    fn request_id(&mut self) -> Result<u64, Error<I::Error, S>> {
        self.whitespace()?;
        let mut value = 0u64;
        let mut digits = 0;
        while let Some(digit @ b'0'..=b'9') = self.peek()? {
            if digits == 1 && value == 0 { return Err(Error::Invalid); }
            value = value.checked_mul(10).and_then(|v| v.checked_add(u64::from(digit - b'0'))).ok_or(Error::Invalid)?;
            self.take()?;
            digits += 1;
        }
        if digits == 0 { return Err(Error::Invalid); }
        Ok(value)
    }

    fn number(&mut self) -> Result<(), Error<I::Error, S>> {
        if self.peek()? == Some(b'-') { self.take()?; }
        match self.take()? {
            b'0' => {}
            b'1'..=b'9' => while matches!(self.peek()?, Some(b'0'..=b'9')) { self.take()?; },
            _ => return Err(Error::Invalid),
        }
        if self.peek()? == Some(b'.') {
            self.take()?;
            if !matches!(self.take()?, b'0'..=b'9') { return Err(Error::Invalid); }
            while matches!(self.peek()?, Some(b'0'..=b'9')) { self.take()?; }
        }
        if matches!(self.peek()?, Some(b'e' | b'E')) {
            self.take()?;
            if matches!(self.peek()?, Some(b'+' | b'-')) { self.take()?; }
            if !matches!(self.take()?, b'0'..=b'9') { return Err(Error::Invalid); }
            while matches!(self.peek()?, Some(b'0'..=b'9')) { self.take()?; }
        }
        Ok(())
    }

    fn skip(&mut self, depth: usize) -> Result<(), Error<I::Error, S>> {
        if depth > MAX_DEPTH { return Err(Error::TooLarge); }
        self.whitespace()?;
        match self.peek()? {
            Some(b'"') => self.string(None),
            Some(b't') => self.literal(b"true"),
            Some(b'f') => self.literal(b"false"),
            Some(b'n') => self.literal(b"null"),
            Some(b'-' | b'0'..=b'9') => self.number(),
            Some(b'[') => {
                self.take()?;
                self.whitespace()?;
                if self.peek()? == Some(b']') { self.take()?; return Ok(()); }
                loop {
                    self.skip(depth + 1)?;
                    self.whitespace()?;
                    match self.take()? {
                        b']' => return Ok(()),
                        b',' => {}
                        _ => return Err(Error::Invalid),
                    }
                }
            }
            Some(b'{') => {
                self.take()?;
                self.whitespace()?;
                if self.peek()? == Some(b'}') { self.take()?; return Ok(()); }
                loop {
                    self.string(None)?;
                    self.expect(b':')?;
                    self.skip(depth + 1)?;
                    self.whitespace()?;
                    match self.take()? {
                        b'}' => return Ok(()),
                        b',' => {}
                        _ => return Err(Error::Invalid),
                    }
                }
            }
            _ => Err(Error::Invalid),
        }
    }

    fn object(&mut self, mut field: impl FnMut(&mut Self, &str) -> Result<(), Error<I::Error, S>>) -> Result<(), Error<I::Error, S>> {
        self.expect(b'{')?;
        self.whitespace()?;
        if self.peek()? == Some(b'}') { self.take()?; return Ok(()); }
        loop {
            let mut key = String::new();
            self.string(Some((&mut key, false)))?;
            self.expect(b':')?;
            field(self, &key)?;
            self.whitespace()?;
            match self.take()? {
                b'}' => return Ok(()),
                b',' => {}
                _ => return Err(Error::Invalid),
            }
        }
    }

    fn entity_choice(&mut self) -> Result<EntityChoice, Error<I::Error, S>> {
        let mut entity = None;
        let mut name = String::new();
        let mut attributes = false;
        self.object(|parser, key| {
            if key == "entity_id" {
                if entity.is_some() { return Err(Error::Invalid); }
                let mut value = String::new();
                parser.string(Some((&mut value, false)))?;
                entity = Some(value);
                Ok(())
            } else if key == "attributes" {
                if attributes { return Err(Error::Invalid); }
                attributes = true;
                parser.whitespace()?;
                if parser.peek()? == Some(b'n') { return parser.literal(b"null"); }
                let mut named = false;
                parser.object(|parser, key| {
                    if key != "friendly_name" { return parser.skip(4); }
                    if named { return Err(Error::Invalid); }
                    named = true;
                    parser.whitespace()?;
                    if parser.peek()? == Some(b'n') { parser.literal(b"null") }
                    else { parser.string_with_prefix(None, Some(&mut name)) }
                })
            } else { parser.skip(3) }
        })?;
        name.retain(|character| !character.is_control());
        Ok(EntityChoice { id: entity.ok_or(Error::Invalid)?, name })
    }

    fn child<T: Store<Error = S>>(&mut self, scanner: &mut Scanner, store: &mut T) -> Result<(), Error<I::Error, S>> {
        let mut id = String::new();
        let mut title = String::new();
        let mut title_prefix = String::new();
        let mut kind = String::new();
        let mut expand = false;
        let mut play = false;
        let mut seen = 0u8;
        self.object(|parser, key| {
            let bit = match key {
                "media_content_id" => 1,
                "title" => 2,
                "media_content_type" => 4,
                "can_expand" => 8,
                "can_play" => 16,
                _ => return parser.skip(4),
            };
            if seen & bit != 0 { return Err(Error::Invalid); }
            seen |= bit;
            match bit {
                1 => parser.string(Some((&mut id, false))),
                2 => parser.string_with_prefix(Some((&mut title, true)), Some(&mut title_prefix)),
                4 => parser.string(Some((&mut kind, false))),
                8 => { expand = parser.boolean()?; Ok(()) }
                _ => { play = parser.boolean()?; Ok(()) }
            }
        })?;
        if seen & 1 == 0 { return Err(Error::Invalid); }
        scanner.item_named(store, Item { id: &id, title: &title, media_type: &kind, can_expand: expand, can_play: play }, &title_prefix)
            .map_err(Error::Scan)
    }

    fn children<T: Store<Error = S>>(&mut self, scanner: &mut Scanner, store: &mut T) -> Result<(), Error<I::Error, S>> {
        self.expect(b'[')?;
        self.whitespace()?;
        if self.peek()? == Some(b']') { self.take()?; return Ok(()); }
        loop {
            self.child(scanner, store)?;
            self.whitespace()?;
            match self.take()? {
                b']' => return Ok(()),
                b',' => {}
                _ => return Err(Error::Invalid),
            }
        }
    }

    fn result<T: Store<Error = S>>(&mut self, scanner: &mut Scanner, store: &mut T) -> Result<(), Error<I::Error, S>> {
        let mut children = false;
        self.object(|parser, key| {
            if key == "children" {
                if children { return Err(Error::Invalid); }
                children = true;
                parser.children(scanner, store)
            } else {
                parser.skip(2)
            }
        })?;
        if !children { return Err(Error::Invalid); }
        Ok(())
    }
}

/// Validate a large result without retaining it, so the shared socket can
/// route it to the request owner before exposing bounded reads.
pub fn result_header<I: Input>(input: &mut I) -> Result<(u64, bool), Error<I::Error, ()>> {
    let mut parser = Parser { input, buffer: [0; BUFFER], offset: 0, length: 0, total: 0, limit: MAX_MEDIA_BROWSE_MESSAGE_BYTES, marker: core::marker::PhantomData };
    let mut id = None;
    let mut success = None;
    let mut kind = None;
    parser.object(|parser, key| match key {
        "id" => {
            if id.is_some() { return Err(Error::Invalid); }
            id = Some(parser.request_id()?);
            Ok(())
        }
        "success" => {
            if success.is_some() { return Err(Error::Invalid); }
            success = Some(parser.boolean()?);
            Ok(())
        }
        "type" => {
            if kind.is_some() { return Err(Error::Invalid); }
            let mut value = String::new();
            parser.string(Some((&mut value, false)))?;
            kind = Some(value);
            Ok(())
        }
        _ => parser.skip(1),
    })?;
    parser.whitespace()?;
    if parser.peek()?.is_some() || kind.as_deref() != Some("result") { return Err(Error::Invalid); }
    match (id, success) {
        (Some(id), Some(success)) if id != 0 => Ok((id, success)),
        _ => Err(Error::Invalid),
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct EntityChoice {
    pub id: String,
    pub name: String,
}

pub fn state_choice<I: Input>(input: &mut I, limit: usize) -> Result<EntityChoice, Error<I::Error, ()>> {
    let mut parser = Parser {
        input, buffer: [0; BUFFER], offset: 0, length: 0, total: 0, limit,
        marker: core::marker::PhantomData,
    };
    let choice = parser.entity_choice()?;
    parser.whitespace()?;
    if parser.peek()?.is_some() { return Err(Error::Invalid); }
    Ok(choice)
}

#[derive(Clone, Copy)]
enum EntityStage {
    Open,
    FirstField,
    Field,
    FieldSeparator,
    FirstEntity,
    Entity,
    EntitySeparator,
    Done,
}

pub enum EntityStep {
    Progress,
    Choice(EntityChoice),
    Complete,
}

/// Incrementally parse a seekable `get_states` result. Each input must begin
/// at `offset()`; a returned choice is provisional until `Complete`.
pub struct EntityReader {
    offset: usize,
    expected_id: u64,
    stage: EntityStage,
    id: Option<u64>,
    success: Option<bool>,
    kind: Option<String>,
    result: bool,
}

impl EntityReader {
    pub fn new(expected_id: u64) -> Result<Self, Error<(), ()>> {
        if expected_id == 0 { return Err(Error::Invalid); }
        Ok(Self {
            offset: 0,
            expected_id,
            stage: EntityStage::Open,
            id: None,
            success: None,
            kind: None,
            result: false,
        })
    }

    pub fn offset(&self) -> usize {
        self.offset
    }

    pub fn step<I: Input>(&mut self, input: &mut I) -> Result<EntityStep, Error<I::Error, ()>> {
        let mut parser = Parser {
            input,
            buffer: [0; BUFFER],
            offset: 0,
            length: 0,
            total: 0,
            limit: MAX_MEDIA_BROWSE_MESSAGE_BYTES.saturating_sub(self.offset),
            marker: core::marker::PhantomData,
        };
        let outcome = match self.stage {
            EntityStage::Open => {
                parser.expect(b'{')?;
                self.stage = EntityStage::FirstField;
                EntityStep::Progress
            }
            EntityStage::FirstField | EntityStage::Field => {
                parser.whitespace()?;
                if matches!(self.stage, EntityStage::FirstField) && parser.peek()? == Some(b'}') {
                    return Err(Error::Invalid);
                }
                let mut key = String::new();
                parser.string(Some((&mut key, false)))?;
                parser.expect(b':')?;
                self.stage = EntityStage::FieldSeparator;
                match key.as_str() {
                    "id" => {
                        if self.id.is_some() { return Err(Error::Invalid); }
                        self.id = Some(parser.request_id()?);
                    }
                    "success" => {
                        if self.success.is_some() { return Err(Error::Invalid); }
                        self.success = Some(parser.boolean()?);
                    }
                    "type" => {
                        if self.kind.is_some() { return Err(Error::Invalid); }
                        let mut kind = String::new();
                        parser.string(Some((&mut kind, false)))?;
                        self.kind = Some(kind);
                    }
                    "result" => {
                        if self.result { return Err(Error::Invalid); }
                        self.result = true;
                        parser.expect(b'[')?;
                        self.stage = EntityStage::FirstEntity;
                    }
                    _ => parser.skip(1)?,
                }
                EntityStep::Progress
            }
            EntityStage::FieldSeparator => {
                parser.whitespace()?;
                match parser.take()? {
                    b',' => self.stage = EntityStage::Field,
                    b'}' => {
                        parser.whitespace()?;
                        if parser.peek()?.is_some() || self.id != Some(self.expected_id)
                            || self.kind.as_deref() != Some("result") || self.success.is_none() || !self.result
                        {
                            return Err(Error::Invalid);
                        }
                        if self.success != Some(true) { return Err(Error::RemoteFailure); }
                        self.stage = EntityStage::Done;
                    }
                    _ => return Err(Error::Invalid),
                }
                if matches!(self.stage, EntityStage::Done) { EntityStep::Complete } else { EntityStep::Progress }
            }
            EntityStage::FirstEntity | EntityStage::Entity => {
                parser.whitespace()?;
                if matches!(self.stage, EntityStage::FirstEntity) && parser.peek()? == Some(b']') {
                    parser.take()?;
                    self.stage = EntityStage::FieldSeparator;
                    EntityStep::Progress
                } else {
                    let entity = parser.entity_choice()?;
                    self.stage = EntityStage::EntitySeparator;
                    EntityStep::Choice(entity)
                }
            }
            EntityStage::EntitySeparator => {
                parser.whitespace()?;
                match parser.take()? {
                    b',' => self.stage = EntityStage::Entity,
                    b']' => self.stage = EntityStage::FieldSeparator,
                    _ => return Err(Error::Invalid),
                }
                EntityStep::Progress
            }
            EntityStage::Done => return Err(Error::Invalid),
        };
        let consumed = parser.total - (parser.length - parser.offset);
        self.offset = self.offset.checked_add(consumed).ok_or(Error::TooLarge)?;
        Ok(outcome)
    }
}

/// Extract camera IDs and display names without exposing unrelated entity state.
pub fn cameras<I: Input>(input: &mut I, expected_id: u64) -> Result<Vec<EntityChoice>, Error<I::Error, ()>> {
    entity_ids(input, expected_id, &["camera."], crate::gallery::MAX_CAMERAS)
}

/// Extract switch/light/boolean-helper IDs and friendly names; other attributes stay in Services.
pub fn switches<I: Input>(input: &mut I, expected_id: u64) -> Result<Vec<EntityChoice>, Error<I::Error, ()>> {
    entity_ids(input, expected_id, &["switch.", "light.", "input_boolean."], crate::gallery::MAX_SWITCHES)
}

pub fn climates<I: Input>(input: &mut I, expected_id: u64) -> Result<Vec<EntityChoice>, Error<I::Error, ()>> {
    entity_ids(input, expected_id, &["climate."], crate::gallery::MAX_CLIMATES)
}

pub fn sensors<I: Input>(input: &mut I, expected_id: u64) -> Result<Vec<EntityChoice>, Error<I::Error, ()>> {
    entity_ids(input, expected_id, &["sensor.", "binary_sensor."], crate::gallery::MAX_SENSORS)
}

pub fn media_players<I: Input>(input: &mut I, expected_id: u64) -> Result<Vec<EntityChoice>, Error<I::Error, ()>> {
    entity_ids(input, expected_id, &["media_player."], crate::gallery::MAX_MEDIA_PLAYERS)
}

pub fn other_entities<I: Input>(input: &mut I, expected_id: u64) -> Result<Vec<EntityChoice>, Error<I::Error, ()>> {
    entity_ids(
        input,
        expected_id,
        &["scene.", "script.", "weather.", "cover.", "image.", "camera.", "select.", "button."],
        512,
    )
}

fn entity_ids<I: Input>(
    input: &mut I, expected_id: u64, prefixes: &[&str], limit: usize,
) -> Result<Vec<EntityChoice>, Error<I::Error, ()>> {
    let mut entities = Vec::new();
    visit_entities(input, expected_id, |entity, name| {
        if prefixes.iter().any(|prefix| entity.starts_with(prefix)) {
            if !crate::ha::valid_entity_id(&entity) { return Err(Error::Invalid); }
            if entities.len() == limit { return Err(Error::TooLarge); }
            entities.try_reserve(1).map_err(|_| Error::NoMemory)?;
            entities.push(EntityChoice { id: entity, name });
        }
        Ok(())
    })?;
    Ok(entities)
}

/// Visit state IDs and names as they are decoded. Callers must not publish
/// output until this function validates the entire response.
pub fn visit_entities<I: Input>(
    input: &mut I,
    expected_id: u64,
    mut visit: impl FnMut(String, String) -> Result<(), Error<I::Error, ()>>,
) -> Result<(), Error<I::Error, ()>> {
    if expected_id == 0 { return Err(Error::Invalid); }
    let mut parser = Parser { input, buffer: [0; BUFFER], offset: 0, length: 0, total: 0, limit: MAX_MEDIA_BROWSE_MESSAGE_BYTES, marker: core::marker::PhantomData };
    let mut id = None;
    let mut success = None;
    let mut kind = None;
    let mut result = None;
    parser.object(|parser, key| match key {
        "id" => {
            if id.is_some() { return Err(Error::Invalid); }
            id = Some(parser.request_id()?);
            Ok(())
        }
        "success" => {
            if success.is_some() { return Err(Error::Invalid); }
            success = Some(parser.boolean()?);
            Ok(())
        }
        "type" => {
            if kind.is_some() { return Err(Error::Invalid); }
            let mut value = String::new();
            parser.string(Some((&mut value, false)))?;
            kind = Some(value);
            Ok(())
        }
        "result" => {
            if result.is_some() { return Err(Error::Invalid); }
            parser.expect(b'[')?;
            parser.whitespace()?;
            if parser.peek()? != Some(b']') {
                loop {
                    let entity = parser.entity_choice()?;
                    visit(entity.id, entity.name)?;
                    parser.whitespace()?;
                    match parser.peek()? {
                        Some(b',') => { parser.take()?; }
                        Some(b']') => break,
                        _ => return Err(Error::Invalid),
                    }
                }
            }
            parser.expect(b']')?;
            result = Some(());
            Ok(())
        }
        _ => parser.skip(1),
    })?;
    parser.whitespace()?;
    if parser.peek()?.is_some() || id != Some(expected_id) || kind.as_deref() != Some("result") || success.is_none() {
        return Err(Error::Invalid);
    }
    if success != Some(true) { return Err(Error::RemoteFailure); }
    result.ok_or(Error::Invalid)
}

/// The scanner must have an active directory. It is cancelled on every error,
/// including a truncated response or one belonging to a different request.
pub fn browse<I: Input, S: Store>(
    input: &mut I, scanner: &mut Scanner, store: &mut S, expected_id: u64,
) -> Result<(), Error<I::Error, S::Error>> {
    let result = (|| {
        if expected_id == 0 { return Err(Error::Invalid); }
        let mut parser = Parser { input, buffer: [0; BUFFER], offset: 0, length: 0, total: 0, limit: MAX_MEDIA_BROWSE_MESSAGE_BYTES, marker: core::marker::PhantomData };
        let mut id = None;
        let mut success = None;
        let mut kind = String::new();
        let mut seen_type = false;
        let mut result = false;
        parser.object(|parser, key| match key {
            "id" => {
                if id.is_some() { return Err(Error::Invalid); }
                id = Some(parser.request_id()?);
                Ok(())
            }
            "success" => {
                if success.is_some() { return Err(Error::Invalid); }
                success = Some(parser.boolean()?);
                Ok(())
            }
            "type" => {
                if seen_type { return Err(Error::Invalid); }
                seen_type = true;
                parser.string(Some((&mut kind, false)))
            }
            "result" => {
                if result { return Err(Error::Invalid); }
                result = true;
                parser.result(scanner, store)
            }
            _ => parser.skip(1),
        })?;
        parser.whitespace()?;
        if parser.peek()?.is_some() || id != Some(expected_id) || kind != "result" || success.is_none() {
            return Err(Error::Invalid);
        }
        if success != Some(true) { return Err(Error::RemoteFailure); }
        if !result { return Err(Error::Invalid); }
        scanner.end_directory().map_err(Error::Scan)
    })();
    if result.is_err() { scanner.cancel(); }
    result
}

#[derive(PartialEq, Eq)]
pub struct Resolved {
    pub url: String,
    pub mime_type: Option<String>,
}

impl core::fmt::Debug for Resolved {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.debug_struct("Resolved")
            .field("url", &"<redacted>")
            .field("has_mime_type", &self.mime_type.is_some())
            .finish()
    }
}

/// Parse a complete resolve reply inside Services. Resolved URLs may contain
/// credentials; never send them over IPC or attach a bearer token before
/// validating the URL's origin.
pub fn resolve<I: Input>(input: &mut I, expected_id: u64) -> Result<Resolved, Error<I::Error, core::convert::Infallible>> {
    if expected_id == 0 { return Err(Error::Invalid); }
    let mut parser = Parser { input, buffer: [0; BUFFER], offset: 0, length: 0, total: 0, limit: MAX_MEDIA_BROWSE_MESSAGE_BYTES, marker: core::marker::PhantomData };
    let mut id = None;
    let mut success = None;
    let mut kind = None;
    let mut resolved = None;
    parser.object(|parser, key| match key {
        "id" => {
            if id.is_some() { return Err(Error::Invalid); }
            id = Some(parser.request_id()?);
            Ok(())
        }
        "success" => {
            if success.is_some() { return Err(Error::Invalid); }
            success = Some(parser.boolean()?);
            Ok(())
        }
        "type" => {
            if kind.is_some() { return Err(Error::Invalid); }
            let mut value = String::new();
            parser.string(Some((&mut value, false)))?;
            kind = Some(value);
            Ok(())
        }
        "result" => {
            if resolved.is_some() { return Err(Error::Invalid); }
            let mut url = None;
            let mut mime_type = None;
            parser.object(|parser, key| match key {
                "url" | "mime_type" => {
                    let target = if key == "url" { &mut url } else { &mut mime_type };
                    if target.is_some() { return Err(Error::Invalid); }
                    let mut value = String::new();
                    parser.string(Some((&mut value, false)))?;
                    *target = Some(value);
                    Ok(())
                }
                _ => parser.skip(2),
            })?;
            let url = url.ok_or(Error::Invalid)?;
            if url.is_empty() { return Err(Error::Invalid); }
            if url.len() > MAX_REQUEST_URL_BYTES { return Err(Error::TooLarge); }
            resolved = Some(Resolved { url, mime_type });
            Ok(())
        }
        _ => parser.skip(1),
    })?;
    parser.whitespace()?;
    if parser.peek()?.is_some() || id != Some(expected_id) || kind.as_deref() != Some("result") || success.is_none() {
        return Err(Error::Invalid);
    }
    if success != Some(true) { return Err(Error::RemoteFailure); }
    resolved.ok_or(Error::Invalid)
}

/// Parse private artwork metadata from a complete, bounded HA state response.
pub fn entity_picture<I: Input>(
    input: &mut I, expected_entity: &str,
) -> Result<Option<String>, Error<I::Error, core::convert::Infallible>> {
    if !crate::ha::valid_entity_id(expected_entity) { return Err(Error::Invalid); }
    let mut parser = Parser {
        input, buffer: [0; BUFFER], offset: 0, length: 0, total: 0,
        limit: crate::ha::MAX_MESSAGE_BYTES, marker: core::marker::PhantomData,
    };
    let mut entity = None;
    let mut state = false;
    let mut attributes = false;
    let mut picture = None;
    parser.object(|parser, key| match key {
        "entity_id" => {
            if entity.is_some() { return Err(Error::Invalid); }
            let mut value = String::new();
            parser.string(Some((&mut value, false)))?;
            entity = Some(value);
            Ok(())
        }
        "state" => {
            if state { return Err(Error::Invalid); }
            state = true;
            parser.string(None)
        }
        "attributes" => {
            if attributes { return Err(Error::Invalid); }
            attributes = true;
            parser.whitespace()?;
            if parser.peek()? != Some(b'{') { return parser.skip(1); }
            let mut seen = false;
            parser.object(|parser, key| {
                if key != "entity_picture" { return parser.skip(2); }
                if seen { return Err(Error::Invalid); }
                seen = true;
                parser.whitespace()?;
                if parser.peek()? == Some(b'n') { return parser.literal(b"null"); }
                let mut value = String::new();
                parser.string(Some((&mut value, false)))?;
                if value.len() > MAX_REQUEST_URL_BYTES { return Err(Error::TooLarge); }
                if !value.is_empty() { picture = Some(value); }
                Ok(())
            })
        }
        _ => parser.skip(1),
    })?;
    parser.whitespace()?;
    if parser.peek()?.is_some() || entity.as_deref() != Some(expected_entity) || !state {
        return Err(Error::Invalid);
    }
    Ok(picture)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{collections::BTreeSet, string::ToString, vec::Vec};

    struct Bytes<'a> {
        data: &'a [u8],
        offset: usize,
        chunk: usize,
        fail_after: Option<usize>,
    }

    impl Input for Bytes<'_> {
        type Error = u8;
        fn read(&mut self, output: &mut [u8]) -> Result<usize, u8> {
            if self.fail_after.is_some_and(|offset| self.offset >= offset) { return Err(7); }
            let count = output.len().min(self.chunk).min(self.data.len() - self.offset);
            output[..count].copy_from_slice(&self.data[self.offset..self.offset + count]);
            self.offset += count;
            Ok(count)
        }
    }

    #[test]
    fn entity_reader_resumes_across_chunks_and_validates_the_complete_result() {
        let body = br#"{"result":[{"entity_id":"sensor.one","attributes":{"friendly_name":"One"}},{"entity_id":"camera.front"}],"success":true,"id":7,"type":"result"}"#;
        for chunk in [1, 7, 512] {
            let mut reader = EntityReader::new(7).unwrap();
            let mut choices = Vec::new();
            loop {
                let mut input = Bytes { data: body, offset: reader.offset(), chunk, fail_after: None };
                match reader.step(&mut input).unwrap() {
                    EntityStep::Progress => {}
                    EntityStep::Choice(choice) => choices.push(choice),
                    EntityStep::Complete => break,
                }
            }
            assert_eq!(reader.offset(), body.len());
            assert_eq!(choices.len(), 2);
            assert_eq!(choices[0].name, "One");
            assert_eq!(choices[1].id, "camera.front");
        }
        for body in [
            br#"{"id":7,"type":"result","success":true,"result":[{"entity_id":"sensor.one"},]}"#.as_slice(),
            br#"{"id":7,"type":"result","success":true,"result":[],"id":7}"#.as_slice(),
            br#"{"id":7,"type":"result","success":true,"result":["#.as_slice(),
        ] {
            let mut reader = EntityReader::new(7).unwrap();
            loop {
                let mut input = Bytes { data: body, offset: reader.offset(), chunk: 5, fail_after: None };
                match reader.step(&mut input) {
                    Ok(EntityStep::Complete) => panic!("malformed result was accepted"),
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
        }
    }

    #[derive(Default)]
    struct Memory {
        directories: BTreeSet<String>,
        images: BTreeSet<String>,
        pending: Vec<String>,
    }
    impl Store for Memory {
        type Error = ();
        fn reset(&mut self) -> Result<(), ()> {
            self.directories.clear();
            self.images.clear();
            self.pending.clear();
            Ok(())
        }
        fn has_directory(&self, id: &str) -> Result<bool, ()> { Ok(self.directories.contains(id)) }
        fn has_image(&self, id: &str) -> Result<bool, ()> { Ok(self.images.contains(id)) }
        fn add_directory(&mut self, id: &str) -> Result<(), ()> {
            self.directories.insert(id.to_string());
            self.pending.push(id.to_string());
            Ok(())
        }
        fn add_image(&mut self, id: &str) -> Result<(), ()> {
            self.images.insert(id.to_string());
            Ok(())
        }
        fn pop_directory(&mut self, output: &mut [u8]) -> Result<Option<usize>, ()> {
            let Some(id) = self.pending.pop() else { return Ok(None) };
            output.get_mut(..id.len()).ok_or(())?.copy_from_slice(id.as_bytes());
            Ok(Some(id.len()))
        }
    }

    fn scan() -> (Scanner, Memory) {
        let mut store = Memory::default();
        let mut scanner = Scanner::start(&mut store, "media-source://root").unwrap();
        scanner.next_directory(&mut store, &mut [0; 1024]).unwrap();
        (scanner, store)
    }

    fn input(data: &[u8], chunk: usize) -> Bytes<'_> {
        Bytes { data, offset: 0, chunk, fail_after: None }
    }

    #[test]
    fn entity_choices_extract_only_bounded_friendly_names_and_keep_ids() {
        let data = br#"{"id":42,"type":"result","success":true,"result":[{"attributes":{"friendly_name":"Kitchen \u00e4","private":"secret"},"entity_id":"light.kitchen"},{"entity_id":"switch.fan","attributes":{"friendly_name":null}},{"entity_id":"switch.office"},{"entity_id":"camera.front","attributes":{"friendly_name":"Front door"}}]}"#;
        for chunk in [1, 7, 512] {
            let entries = switches(&mut input(data, chunk), 42).unwrap();
            assert_eq!(entries[0].id, "light.kitchen");
            assert_eq!(entries[0].name, "Kitchen \u{e4}");
            assert_eq!(entries[1].name, "");
            assert_eq!(entries[2].name, "");
            assert_eq!(cameras(&mut input(data, chunk), 42).unwrap()[0].name, "Front door");
        }
        let name = "\u{e4}".repeat(200);
        let data = alloc::format!(r#"{{"id":42,"type":"result","success":true,"result":[{{"entity_id":"switch.long","attributes":{{"friendly_name":"{name}"}}}}]}}"#);
        let entries = switches(&mut input(data.as_bytes(), 7), 42).unwrap();
        assert_eq!(entries[0].id, "switch.long");
        assert!(!entries[0].name.is_empty() && entries[0].name.len() <= 128);
        assert!(entries[0].name.chars().all(|character| character == '\u{e4}'));
    }

    #[test]
    fn switch_catalog_includes_boolean_helpers_but_not_binary_sensors() {
        let data = br#"{"id":42,"type":"result","success":true,"result":[{"entity_id":"switch.fan"},{"entity_id":"light.kitchen"},{"entity_id":"input_boolean.guest_mode","attributes":{"friendly_name":"Guest mode","private":"secret"}},{"entity_id":"binary_sensor.door"},{"entity_id":"input_boolean_bad.helper"}]}"#;
        for chunk in [1, 7, 512] {
            let entries = switches(&mut input(data, chunk), 42).unwrap();
            assert_eq!(
                entries.iter().map(|entity| entity.id.as_str()).collect::<Vec<_>>(),
                ["switch.fan", "light.kitchen", "input_boolean.guest_mode"]
            );
            assert_eq!(entries[2].name, "Guest mode");
        }
        assert_eq!(
            switches(&mut input(br#"{"id":42,"type":"result","success":true,"result":[{"entity_id":"input_boolean.bad name"}]}"#, 7), 42),
            Err(Error::Invalid)
        );
    }

    #[test]
    fn switch_catalog_accepts_512_entities_for_large_installations() {
        let mut data = String::from(r#"{"id":42,"type":"result","success":true,"result":["#);
        for index in 0..512 {
            if index > 0 { data.push(','); }
            data.push_str(&alloc::format!(r#"{{"entity_id":"switch.s{index}"}}"#));
        }
        data.push_str("]}");
        let entities = switches(&mut input(data.as_bytes(), 7), 42).unwrap();
        assert_eq!(entities.len(), 512);
        assert_eq!(entities.last().map(|entity| entity.id.as_str()), Some("switch.s511"));
    }

    #[test]
    fn switch_catalog_filters_fragmented_states_and_rejects_invalid_or_excess_results() {
        let data = br#"{"id":42,"type":"result","success":true,"result":[{"entity_id":"sensor.private","state":"secret"},{"entity_id":"camera.front"},{"entity_id":"switch.fan","attributes":{"private":"not exposed"}},{"entity_id":"light.kitchen"}]}"#;
        for chunk in [1, 7, 512] {
            assert_eq!(switches(&mut input(data, chunk), 42).unwrap().iter().map(|entity| entity.id.as_str()).collect::<Vec<_>>(), ["switch.fan", "light.kitchen"]);
        }
        assert_eq!(switches(&mut input(data, 7), 43), Err(Error::Invalid));
        for invalid in [
            br#"{"id":42,"type":"result","success":true,"result":[{"entity_id":"switch.invalid name"}]}"#.as_slice(),
            br#"{"id":42,"type":"result","success":true,"result":[{"entity_id":"light."}]}"#.as_slice(),
            br#"{"id":42,"type":"result","success":true,"result":[{"entity_id":"light.ok","entity_id":"switch.x"}]}"#.as_slice(),
            &data[..data.len() - 1],
        ] {
            assert_eq!(switches(&mut input(invalid, 3), 42), Err(Error::Invalid));
        }
        assert_eq!(switches(&mut input(br#"{"id":42,"type":"result","success":false,"error":{}}"#, 7), 42), Err(Error::RemoteFailure));
        let mut data = String::from(r#"{"id":42,"type":"result","success":true,"result":["#);
        for index in 0..crate::gallery::MAX_SWITCHES {
            if index > 0 { data.push(','); }
            data.push_str(&alloc::format!(r#"{{"entity_id":"switch.s{index}"}}"#));
        }
        let exact = alloc::format!("{data}]}}");
        assert_eq!(switches(&mut input(exact.as_bytes(), 7), 42).unwrap().len(), crate::gallery::MAX_SWITCHES);
        data.push_str(r#",{"entity_id":"light.extra"}]}"#);
        assert_eq!(switches(&mut input(data.as_bytes(), 7), 42), Err(Error::TooLarge));
    }

    #[test]
    fn climate_catalog_filters_fragmented_states_names_and_bounded_results() {
        let data = br#"{"id":42,"type":"result","success":true,"result":[{"entity_id":"light.private","attributes":{"friendly_name":"Hidden"}},{"attributes":{"friendly_name":"Office"},"entity_id":"climate.office"},{"entity_id":"climate.bedroom"}]}"#;
        for chunk in [1, 7, 512] {
            let entries = climates(&mut input(data, chunk), 42).unwrap();
            assert_eq!(entries.len(), 2);
            assert_eq!(entries[0], EntityChoice { id: String::from("climate.office"), name: String::from("Office") });
            assert_eq!(entries[1].id, "climate.bedroom");
            assert_eq!(entries[1].name, "");
        }
        assert_eq!(climates(&mut input(data, 7), 43), Err(Error::Invalid));
        let invalid = br#"{"id":42,"type":"result","success":true,"result":[{"entity_id":"climate.bad name"}]}"#;
        assert_eq!(climates(&mut input(invalid, 7), 42), Err(Error::Invalid));
        let mut data = String::from(r#"{"id":42,"type":"result","success":true,"result":["#);
        for index in 0..512 {
            if index > 0 { data.push(','); }
            data.push_str(&alloc::format!(r#"{{"entity_id":"climate.c{index}"}}"#));
        }
        assert_eq!(climates(&mut input(alloc::format!("{data}]}}").as_bytes(), 7), 42).unwrap().len(), 512);
        data.push_str(r#",{"entity_id":"climate.extra"}]}"#);
        assert_eq!(climates(&mut input(data.as_bytes(), 7), 42), Err(Error::TooLarge));
    }

    #[test]
    fn media_player_catalog_filters_domains_and_enforces_the_limit() {
        let data = br#"{"id":42,"type":"result","success":true,"result":[{"entity_id":"sensor.private"},{"entity_id":"media_player.lounge","attributes":{"friendly_name":"Lounge"}},{"entity_id":"media_player.office"}]}"#;
        for chunk in [1, 7, 512] {
            let entries = media_players(&mut input(data, chunk), 42).unwrap();
            assert_eq!(entries.iter().map(|entity| entity.id.as_str()).collect::<Vec<_>>(), ["media_player.lounge", "media_player.office"]);
            assert_eq!(entries[0].name, "Lounge");
        }
        assert_eq!(media_players(&mut input(data, 7), 43), Err(Error::Invalid));
        assert_eq!(media_players(&mut input(br#"{"id":42,"type":"result","success":true,"result":[{"entity_id":"media_player.bad name"}]}"#, 7), 42), Err(Error::Invalid));
        let mut data = String::from(r#"{"id":42,"type":"result","success":true,"result":["#);
        for index in 0..crate::gallery::MAX_MEDIA_PLAYERS {
            if index > 0 { data.push(','); }
            data.push_str(&alloc::format!(r#"{{"entity_id":"media_player.p{index}"}}"#));
        }
        assert_eq!(media_players(&mut input(alloc::format!("{data}]}}").as_bytes(), 7), 42).unwrap().len(), crate::gallery::MAX_MEDIA_PLAYERS);
        data.push_str(r#",{"entity_id":"media_player.extra"}]}"#);
        assert_eq!(media_players(&mut input(data.as_bytes(), 7), 42), Err(Error::TooLarge));
    }

    #[test]
    fn other_entities_include_wled_preset_and_restart_companions() {
        let data = br#"{"id":42,"type":"result","success":true,"result":[{"entity_id":"light.private"},{"entity_id":"select.desk_preset","attributes":{"friendly_name":"Desk Preset"}},{"entity_id":"button.desk_restart","attributes":{"friendly_name":"Desk Restart"}},{"entity_id":"scene.movie"}]}"#;
        let entries = other_entities(&mut input(data, 11), 42).unwrap();
        assert_eq!(
            entries.iter().map(|entity| entity.id.as_str()).collect::<Vec<_>>(),
            ["select.desk_preset", "button.desk_restart", "scene.movie"],
        );
        assert_eq!(entries[0].name, "Desk Preset");
    }

    #[test]
    fn sensor_catalog_filters_domains_and_enforces_the_limit() {
        let data = br#"{"id":42,"type":"result","success":true,"result":[{"entity_id":"light.private"},{"entity_id":"sensor.room","attributes":{"friendly_name":"Room"}},{"entity_id":"binary_sensor.door"}]}"#;
        for chunk in [1, 7, 512] {
            let entries = sensors(&mut input(data, chunk), 42).unwrap();
            assert_eq!(entries.iter().map(|entity| entity.id.as_str()).collect::<Vec<_>>(), ["sensor.room", "binary_sensor.door"]);
            assert_eq!(entries[0].name, "Room");
        }
        assert_eq!(sensors(&mut input(data, 7), 43), Err(Error::Invalid));
        assert_eq!(sensors(&mut input(br#"{"id":42,"type":"result","success":true,"result":[{"entity_id":"sensor.bad name"}]}"#, 7), 42), Err(Error::Invalid));
        let mut data = String::from(r#"{"id":42,"type":"result","success":true,"result":["#);
        for index in 0..crate::gallery::MAX_SENSORS {
            if index > 0 { data.push(','); }
            data.push_str(&alloc::format!(r#"{{"entity_id":"sensor.s{index}"}}"#));
        }
        assert_eq!(sensors(&mut input(alloc::format!("{data}]}}").as_bytes(), 7), 42).unwrap().len(), crate::gallery::MAX_SENSORS);
        data.push_str(r#",{"entity_id":"binary_sensor.extra"}]}"#);
        assert_eq!(sensors(&mut input(data.as_bytes(), 7), 42), Err(Error::TooLarge));
    }

    #[test]
    fn sensor_catalog_supports_large_home_assistant_installations() {
        let mut data = String::from(r#"{"id":42,"type":"result","success":true,"result":["#);
        for index in 0..951 {
            if index > 0 { data.push(','); }
            let domain = if index < 828 { "sensor" } else { "binary_sensor" };
            data.push_str(&alloc::format!(r#"{{"entity_id":"{domain}.entity_{index}","attributes":{{"friendly_name":"Entity {index}"}}}}"#));
        }
        data.push_str("]}");
        let entities = sensors(&mut input(data.as_bytes(), 512), 42).unwrap();
        assert_eq!(entities.len(), 951);
        assert_eq!(entities[950].id, "binary_sensor.entity_950");
    }

    #[test]
    fn camera_catalog_filters_fragmented_states_and_rejects_bad_results() {
        let data = br#"{"id":42,"type":"result","success":true,"result":[{"entity_id":"light.kitchen","attributes":{"secret":"not exposed"}},{"entity_id":"camera.front","attributes":{"entity_picture":"private"}},{"entity_id":"camera.garden"}]}"#;
        for chunk in [1, 7, 512] {
            assert_eq!(cameras(&mut input(data, chunk), 42).unwrap().iter().map(|entity| entity.id.as_str()).collect::<Vec<_>>(), ["camera.front", "camera.garden"]);
        }
        assert_eq!(cameras(&mut input(data, 7), 43), Err(Error::Invalid));
        for data in [
            br#"{"id":42,"type":"result","success":true,"result":[{"entity_id":"camera.ok"},{"entity_id":"camera.ok","entity_id":"camera.x"}]}"#.as_slice(),
            br#"{"id":42,"type":"result","success":true,"result":[{"entity_id":"camera.invalid name"}]}"#.as_slice(),
            br#"{"id":42,"type":"result","success":true,"result":[{"entity_id":"camera.front"}"#.as_slice(),
        ] {
            assert_eq!(cameras(&mut input(data, 3), 42), Err(Error::Invalid));
        }
        assert_eq!(cameras(&mut input(br#"{"id":42,"type":"result","success":false,"error":{"code":"unknown"}}"#, 7), 42), Err(Error::RemoteFailure));
    }

    #[test]
    fn camera_catalog_rejects_more_than_the_limit_without_partial_results() {
        let mut data = String::from(r#"{"id":42,"type":"result","success":true,"result":["#);
        for index in 0..crate::gallery::MAX_CAMERAS {
            if index > 0 { data.push(','); }
            data.push_str(&alloc::format!(r#"{{"entity_id":"camera.c{index}"}}"#));
        }
        let mut exact = data.clone();
        exact.push_str("]}");
        assert_eq!(cameras(&mut input(exact.as_bytes(), 7), 42).unwrap().len(), crate::gallery::MAX_CAMERAS);
        data.push_str(r#",{"entity_id":"camera.extra"}]}"#);
        assert_eq!(cameras(&mut input(data.as_bytes(), 7), 42), Err(Error::TooLarge));
    }

    #[test]
    fn entity_artwork_metadata_is_private_bounded_and_identity_checked() {
        let data = br#"{"entity_id":"image.front","state":"ok","attributes":{"entity_picture":"/api/image?token=private","other":[1,{"x":true}]}}"#;
        for chunk in [1, 7, 512] {
            assert_eq!(entity_picture(&mut input(data, chunk), "image.front").unwrap().as_deref(),
                Some("/api/image?token=private"));
        }
        assert_eq!(entity_picture(&mut input(data, 7), "image.other"), Err(Error::Invalid));
        for data in [
            br#"{"entity_id":"image.front","state":"ok"}"#.as_slice(),
            br#"{"entity_id":"image.front","state":"ok","attributes":{"entity_picture":null}}"#.as_slice(),
            br#"{"entity_id":"image.front","state":"ok","attributes":{"entity_picture":""}}"#.as_slice(),
        ] {
            assert_eq!(entity_picture(&mut input(data, 3), "image.front"), Ok(None));
        }
        for data in [
            br#"{"entity_id":"image.front","state":"ok","attributes":{"entity_picture":"x","entity_picture":"y"}}"#.as_slice(),
            br#"{"entity_id":"image.front","state":false}"#.as_slice(),
            br#"{"entity_id":"image.front","state":"ok"} trailing"#.as_slice(),
        ] {
            assert_eq!(entity_picture(&mut input(data, 5), "image.front"), Err(Error::Invalid));
        }
        let mut bounded = br#"{"entity_id":"image.front","state":"ok"}"#.to_vec();
        bounded.resize(crate::ha::MAX_MESSAGE_BYTES, b' ');
        assert_eq!(entity_picture(&mut input(&bounded, 512), "image.front"), Ok(None));
        bounded.push(b' ');
        assert_eq!(entity_picture(&mut input(&bounded, 512), "image.front"), Err(Error::TooLarge));
        let mut failed = Bytes { data, offset: 0, chunk: 7, fail_after: Some(data.len()) };
        assert_eq!(entity_picture(&mut failed, "image.front"), Err(Error::Input(7)));
    }

    #[test]
    fn parses_fragmented_browse_and_unicode_without_buffering_the_message() {
        let data = br#"{"result":{"other":[1,{"x":true}],"children":[{"can_play":true,"media_content_id":"media-source://root/\uD83D\uDCF7","title":"Photo.PNG"},{"can_expand":true,"media_content_id":"media-source://album"}]},"id":42,"success":true,"type":"result"}"#;
        for chunk in [1, 2, 7, 512] {
            let (mut scanner, mut store) = scan();
            browse(&mut input(data, chunk), &mut scanner, &mut store, 42).unwrap();
            assert!(store.images.contains("media-source://root/📷"));
            assert!(store.directories.contains("media-source://album"));
            assert_eq!(scanner.image_count(), None);
            assert!(scanner.next_directory(&mut store, &mut [0; 1024]).unwrap().is_some());
        }
    }

    #[test]
    fn validates_large_result_header_across_fragment_boundaries() {
        let data = br#"{"result":{"children":[{"title":"photo"}]},"id":42,"success":true,"type":"result"}"#;
        for chunk in [1, 7, 512] {
            assert_eq!(result_header(&mut input(data, chunk)), Ok((42, true)));
        }
        for invalid in [
            br#"{"id":42,"id":43,"success":true,"type":"result"}"#.as_slice(),
            br#"{"id":42,"success":true,"type":"event"}"#,
            br#"{"id":42,"success":true,"type":"result","result":[1,]}"#,
            br#"{"id":0,"success":true,"type":"result"}"#,
        ] {
            assert_eq!(result_header(&mut input(invalid, 3)), Err(Error::Invalid));
        }
    }

    #[test]
    fn resolves_fragmented_media_reply_and_rejects_stale_or_invalid_results() {
        let response = br#"{"type":"result","id":43,"success":true,"result":{"url":"/api/media/a%20b.jpg?token=redacted","mime_type":"image/jpeg","unused":{"x":1}}}"#;
        for chunk in [1, 7, 512] {
            assert_eq!(resolve(&mut input(response, chunk), 43), Ok(Resolved {
                url: "/api/media/a%20b.jpg?token=redacted".to_string(),
                mime_type: Some("image/jpeg".to_string()),
            }));
        }
        assert_eq!(resolve(&mut input(response, 2), 44), Err(Error::Invalid));
        let failure = br#"{"id":43,"type":"result","success":false,"error":{"message":"failed"}}"#;
        assert_eq!(resolve(&mut input(failure, 1), 43), Err(Error::RemoteFailure));
        for invalid in [
            br#"{"id":43,"type":"result","success":true,"result":{"url":""}}"#.as_slice(),
            br#"{"id":43,"type":"result","success":true,"result":{"url":"/a","url":"/b"}}"#,
            br#"{"id":43,"type":"result","success":true,"result":{"url":"/a"}} trailing"#,
        ] {
            assert_eq!(resolve(&mut input(invalid, 3), 43), Err(Error::Invalid));
        }
    }

    #[test]
    fn resolved_media_debug_does_not_expose_sensitive_fields() {
        let response = Resolved {
            url: "https://example.test/image?token=secret".to_string(),
            mime_type: Some("private-metadata".to_string()),
        };
        let debug = alloc::format!("{response:?}");
        assert!(!debug.contains("secret"));
        assert!(!debug.contains("private-metadata"));
    }

    #[test]
    fn malformed_stale_and_interrupted_responses_cancel_the_scan() {
        let messages: &[&[u8]] = &[
            br#"{"id":1,"type":"result","success":true,"result":{"children":[{"media_content_id":"media-source://a","can_play":true,"title":"a.png"}]},"bad":[1,]}"#,
            br#"{"id":2,"type":"result","success":true,"result":{"children":[]}}"#,
            br#"{"id":1,"type":"result","success":true,"result":{"children":[]},"id":1}"#,
            br#"{"id":1,"type":"result","success":true,"result":{"children":[{"media_content_id":"media-source://\uD800"}]}}"#,
            br#"{"id":1,"type":"result","success":true,"result":{"children":[]}} trailing"#,
        ];
        for message in messages {
            let (mut scanner, mut store) = scan();
            assert!(browse(&mut input(message, 3), &mut scanner, &mut store, 1).is_err());
            assert_eq!(scanner.image_count(), None);
            assert!(scanner.next_directory(&mut store, &mut [0; 1024]).is_err());
        }
        let (mut scanner, mut store) = scan();
        let mut reader = input(messages[1], 1);
        reader.fail_after = Some(8);
        assert_eq!(browse(&mut reader, &mut scanner, &mut store, 1), Err(Error::Input(7)));
        assert_eq!(scanner.image_count(), None);

        let (mut scanner, mut store) = scan();
        let failure = br#"{"id":1,"type":"result","success":false,"error":{"message":"failed"}}"#;
        assert_eq!(browse(&mut input(failure, 1), &mut scanner, &mut store, 1), Err(Error::RemoteFailure));
    }

    #[test]
    fn accepts_the_exact_message_limit_and_rejects_one_more_byte() {
        let prefix = br#"{"id":1,"type":"result","success":true,"result":{"children":[]},"padding":""#;
        let suffix = br#""}"#;
        let mut message = Vec::new();
        message.extend_from_slice(prefix);
        message.resize(MAX_MEDIA_BROWSE_MESSAGE_BYTES - suffix.len(), b'a');
        message.extend_from_slice(suffix);
        let (mut scanner, mut store) = scan();
        assert_eq!(browse(&mut input(&message, 73), &mut scanner, &mut store, 1), Ok(()));
        assert_eq!(scanner.next_directory(&mut store, &mut [0; 1024]), Ok(None));
        assert_eq!(scanner.image_count(), Some(0));
        message.push(b' ');
        let (mut scanner, mut store) = scan();
        assert_eq!(browse(&mut input(&message, 73), &mut scanner, &mut store, 1), Err(Error::TooLarge));
        assert_eq!(scanner.image_count(), None);
    }

    #[test]
    fn accepts_long_titles_without_retaining_them() {
        let mut message = String::from(r#"{"id":1,"type":"result","success":true,"result":{"children":[{"media_content_id":"media-source://photo","can_play":true,"title":""#);
        for _ in 0..2048 { message.push('📷'); }
        message.push_str(r#".jpeg"}]}}"#);
        let (mut scanner, mut store) = scan();
        browse(&mut input(message.as_bytes(), 5), &mut scanner, &mut store, 1).unwrap();
        assert!(store.images.contains("media-source://photo"));
    }
}
