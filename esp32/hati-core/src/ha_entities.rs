//! Ordered single-entity Home Assistant subscriptions.
//!
//! The caller must pass every inbox message in ID order, even unrelated ones,
//! and discard this cache when the Services endpoint changes.
use crate::{
    ha::{self, EntityState, MAX_MESSAGE_BYTES},
    ha_entity_json::{self, Value},
};
use alloc::{string::String, vec::Vec};
use core::fmt::Write;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Invalid,
    TooLarge,
    NoMemory,
    Rejected,
    StaleEpoch,
    OutOfOrder,
    Desynchronized,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Update {
    Ignored,
    Duplicate,
    Subscribed,
    Initial,
    Changed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Subscribing,
    Initial,
    Live,
    Failed,
}

struct RawEntity {
    entity: String,
    state: String,
    attributes: Vec<(String, Value)>,
}

impl RawEntity {
    fn serialized_len(&self) -> Result<usize, Error> {
        fn string_len(value: &str) -> Option<usize> {
            value.bytes().try_fold(2usize, |length, byte| {
                length.checked_add(match byte {
                    b'"' | b'\\' | b'\x08' | b'\t' | b'\n' | b'\x0c' | b'\r' => 2,
                    0..=0x1f => 6,
                    _ => 1,
                })
            })
        }

        let mut attributes = 2usize;
        for (index, (name, value)) in self.attributes.iter().enumerate() {
            let value_len = value.serialized_len().map_err(|error| match error {
                ha_entity_json::Error::TooLarge => Error::TooLarge,
                ha_entity_json::Error::NoMemory => Error::NoMemory,
                ha_entity_json::Error::Invalid => Error::Invalid,
            })?;
            attributes = attributes.checked_add(usize::from(index != 0))
                .and_then(|length| length.checked_add(string_len(name)?))
                .and_then(|length| length.checked_add(1))
                .and_then(|length| length.checked_add(value_len))
                .ok_or(Error::TooLarge)?;
            if attributes > MAX_MESSAGE_BYTES { return Err(Error::TooLarge); }
        }
        let fixed = r#"{"entity_id":"#.len() + r#","state":"#.len() + r#","attributes":"#.len() + 1;
        let total = fixed.checked_add(string_len(&self.entity).ok_or(Error::TooLarge)?)
            .and_then(|length| length.checked_add(string_len(&self.state)?))
            .and_then(|length| length.checked_add(attributes))
            .ok_or(Error::TooLarge)?;
        if total > MAX_MESSAGE_BYTES { return Err(Error::TooLarge); }
        Ok(total)
    }

    fn structure(&self) -> Option<usize> {
        let mut total = 7usize.checked_add(self.attributes.len())?
            .checked_add(self.attributes.len().saturating_sub(1))?;
        for (_, value) in &self.attributes {
            total = total.checked_add(value.structure()?)?;
            if total > crate::ha_entity_complexity::MAX_JSON_STRUCTURE { return None; }
        }
        (total <= crate::ha_entity_complexity::MAX_JSON_STRUCTURE).then_some(total)
    }
}

fn project_state(raw: &RawEntity) -> Result<EntityState, Error> {
    #[cfg(feature = "desktop-preview")]
    {
        fn copy(value: &str) -> Result<String, Error> {
            let mut result = String::new();
            result.try_reserve_exact(value.len()).map_err(|_| Error::NoMemory)?;
            result.push_str(value);
            Ok(result)
        }

        Ok(EntityState {
            entity_id: copy(&raw.entity)?,
            state: copy(&raw.state)?,
            unit: None,
            brightness: None,
            color_temperature: None,
            rgb: None,
            climate: None,
            detail: None,
        })
    }
    #[cfg(not(feature = "desktop-preview"))]
    {
        ha::entity_state_fields(&raw.entity, &raw.state, Some(ha::Attributes::Bounded(&raw.attributes)))
            .map_err(|error| match error {
                ha::ProtocolError::NoMemory => Error::NoMemory,
                _ => Error::Invalid,
            })
    }
}

pub fn subscribe_message(id: u64, entity: &str) -> Result<String, Error> {
    if id == 0 || !ha::valid_entity_id(entity) {
        return Err(Error::Invalid);
    }
    const PREFIX: &str = r#"{"entity_ids":[""#;
    const MIDDLE: &str = r#""],"id":"#;
    const SUFFIX: &str = r#","type":"subscribe_entities"}"#;
    let mut message = String::new();
    message.try_reserve_exact(PREFIX.len() + entity.len() + MIDDLE.len() + 20 + SUFFIX.len())
        .map_err(|_| Error::NoMemory)?;
    message.push_str(PREFIX);
    message.push_str(entity);
    message.push_str(MIDDLE);
    write!(message, "{id}").map_err(|_| Error::Invalid)?;
    message.push_str(SUFFIX);
    Ok(message)
}

pub fn unsubscribe_message(id: u64, subscription: u64) -> Result<String, Error> {
    if id == 0 || subscription == 0 {
        return Err(Error::Invalid);
    }
    const PREFIX: &str = r#"{"id":"#;
    const MIDDLE: &str = r#","type":"unsubscribe_events","subscription":"#;
    const SUFFIX: &str = "}";
    let mut message = String::new();
    message.try_reserve_exact(PREFIX.len() + 20 + MIDDLE.len() + 20 + SUFFIX.len())
        .map_err(|_| Error::NoMemory)?;
    message.push_str(PREFIX);
    write!(message, "{id}").map_err(|_| Error::Invalid)?;
    message.push_str(MIDDLE);
    write!(message, "{subscription}").map_err(|_| Error::Invalid)?;
    message.push_str(SUFFIX);
    Ok(message)
}

/// One subscription's state. Malformed or out-of-order input invalidates it.
pub struct EntitySubscription {
    epoch: u64,
    id: u64,
    entity: String,
    phase: Phase,
    last_message: u32,
    state_message: u32,
    raw: Option<RawEntity>,
    raw_bytes: usize,
    raw_structure: usize,
    state: Option<EntityState>,
}

impl EntitySubscription {
    pub fn new(epoch: u64, id: u64, entity: &str) -> Result<Self, Error> {
        if epoch == 0 || id == 0 || !ha::valid_entity_id(entity) {
            return Err(Error::Invalid);
        }
        let mut name = String::new();
        name.try_reserve_exact(entity.len()).map_err(|_| Error::NoMemory)?;
        name.push_str(entity);
        Ok(Self {
            epoch,
            id,
            entity: name,
            phase: Phase::Subscribing,
            last_message: 0,
            state_message: 0,
            raw: None,
            raw_bytes: 0,
            raw_structure: 0,
            state: None,
        })
    }

    pub fn ready(&self) -> bool {
        self.phase == Phase::Live
    }
    pub(crate) fn accepted(&self) -> bool {
        matches!(self.phase, Phase::Initial | Phase::Live)
    }
    pub fn state(&self) -> Option<&EntityState> {
        self.state.as_ref()
    }

    /// State identity for render invalidation, including removals and new sessions.
    /// Unrelated inbox messages and duplicate delivery do not change it.
    pub fn state_version(&self) -> (u64, u64, u32) {
        (self.epoch, self.id, self.state_message)
    }

    pub fn entity(&self) -> &str {
        &self.entity
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    pub(crate) fn raw_bytes(&self) -> usize {
        self.raw_bytes
    }

    pub(crate) fn raw_structure(&self) -> usize {
        self.raw_structure
    }

    pub fn ingest(&mut self, epoch: u64, message_id: u32, message: &[u8]) -> Result<Update, Error> {
        self.ingest_ordered(epoch, message_id, |subscription| {
            if message.len() > MAX_MESSAGE_BYTES {
                return Err(Error::TooLarge);
            }
            let id = crate::ha_entity_envelope::message_id(message).map_err(|error| match error {
                crate::ha_entity_envelope::Error::Invalid => Error::Invalid,
                crate::ha_entity_envelope::Error::NoMemory => Error::NoMemory,
            })?;
            if id != Some(subscription.id) {
                return Ok(Update::Ignored);
            }
            if !crate::ha_entity_complexity::message_within_limit(message) {
                return Err(Error::TooLarge);
            }
            if let Some((_, success)) = crate::ha_entity_envelope::simple_result(message) {
                return subscription.apply_result(success);
            }
            if subscription.phase == Phase::Initial {
                match crate::ha_entity_envelope::simple_initial_state(message, subscription.id, &subscription.entity) {
                    Ok(Some(state)) => return subscription.apply_initial_state(state),
                    Ok(None) => {}
                    Err(crate::ha_entity_envelope::Error::NoMemory) => return Err(Error::NoMemory),
                    Err(crate::ha_entity_envelope::Error::Invalid) => {}
                }
            }
            let mut value = ha_entity_json::from_slice(message).map_err(map_json_error)?;
            subscription.ingest_message(&mut value)
        })
    }

    pub(crate) fn ingest_parsed(&mut self, epoch: u64, message_id: u32, message: &mut Value) -> Result<Update, Error> {
        self.ingest_ordered(epoch, message_id, |subscription| subscription.ingest_message(message))
    }

    pub(crate) fn ingest_unrelated(&mut self, epoch: u64, message_id: u32) -> Result<(), Error> {
        self.ingest_ordered(epoch, message_id, |_| Ok(Update::Ignored)).map(|_| ())
    }

    pub(crate) fn ingest_simple_result(
        &mut self, epoch: u64, message_id: u32, id: u64, success: bool,
    ) -> Result<Update, Error> {
        self.ingest_ordered(epoch, message_id, |subscription| {
            if subscription.id == id { subscription.apply_result(success) } else { Ok(Update::Ignored) }
        })
    }

    pub(crate) fn ingest_simple_initial_state(
        &mut self, epoch: u64, message_id: u32, id: u64, state: String,
    ) -> Result<Update, Error> {
        self.ingest_ordered(epoch, message_id, |subscription| {
            if subscription.id != id { return Ok(Update::Ignored); }
            let update = match subscription.phase {
                Phase::Initial => Update::Initial,
                Phase::Live => Update::Changed,
                _ => return Err(Error::Invalid),
            };
            subscription.apply_state(state, update)
        })
    }

    fn ingest_ordered(
        &mut self, epoch: u64, message_id: u32, ingest: impl FnOnce(&mut Self) -> Result<Update, Error>,
    ) -> Result<Update, Error> {
        if self.phase == Phase::Failed {
            return Err(Error::Desynchronized);
        }
        let result = if epoch != self.epoch {
            Err(Error::StaleEpoch)
        } else if message_id == 0 || message_id < self.last_message {
            Err(Error::OutOfOrder)
        } else if message_id == self.last_message {
            return Ok(Update::Duplicate);
        } else if self.last_message != 0 && self.last_message.checked_add(1) != Some(message_id) {
            Err(Error::OutOfOrder)
        } else {
            ingest(self)
        };
        match result {
            Ok(update) => {
                self.last_message = message_id;
                if matches!(update, Update::Initial | Update::Changed) {
                    self.state_message = message_id;
                }
                Ok(update)
            }
            Err(error) => {
                self.phase = Phase::Failed;
                self.raw = None;
                self.raw_bytes = 0;
                self.raw_structure = 0;
                self.state = None;
                Err(error)
            }
        }
    }

    fn ingest_message(&mut self, value: &mut Value) -> Result<Update, Error> {
        value.as_object().ok_or(Error::Invalid)?;
        let kind = value.get("type").and_then(Value::as_str).ok_or(Error::Invalid)?;
        let id = value.get("id").and_then(Value::as_u64);
        if id != Some(self.id) {
            return Ok(Update::Ignored);
        }
        match kind {
            "result" if self.phase == Phase::Subscribing => {
                self.apply_result(value.get("success").and_then(Value::as_bool).ok_or(Error::Invalid)?)
            }
            "event" if matches!(self.phase, Phase::Initial | Phase::Live) => {
                let event = value.remove("event").ok_or(Error::Invalid)?;
                let initial = self.phase == Phase::Initial;
                let (raw, raw_bytes) = self.apply_event(event, initial)?;
                let raw_structure = match &raw {
                    Some(raw) => raw.structure().ok_or(Error::TooLarge)?,
                    None => 0,
                };
                let state = raw.as_ref().map(project_state).transpose()?;
                self.raw = raw;
                self.raw_bytes = raw_bytes;
                self.raw_structure = raw_structure;
                self.state = state;
                self.phase = Phase::Live;
                Ok(if initial { Update::Initial } else { Update::Changed })
            }
            _ => Err(Error::Invalid),
        }
    }

    fn apply_result(&mut self, success: bool) -> Result<Update, Error> {
        if self.phase != Phase::Subscribing { return Err(Error::Invalid); }
        if !success { return Err(Error::Rejected); }
        self.phase = Phase::Initial;
        Ok(Update::Subscribed)
    }

    fn apply_initial_state(&mut self, state: String) -> Result<Update, Error> {
        self.apply_state(state, Update::Initial)
    }

    fn apply_state(&mut self, state: String, update: Update) -> Result<Update, Error> {
        if !matches!(self.phase, Phase::Initial | Phase::Live) { return Err(Error::Invalid); }
        let mut entity = String::new();
        entity.try_reserve_exact(self.entity.len()).map_err(|_| Error::NoMemory)?;
        entity.push_str(&self.entity);
        let raw = RawEntity { entity, state, attributes: Vec::new() };
        let raw_bytes = raw.serialized_len()?;
        let raw_structure = raw.structure().ok_or(Error::TooLarge)?;
        let state = project_state(&raw)?;
        self.raw = Some(raw);
        self.raw_bytes = raw_bytes;
        self.raw_structure = raw_structure;
        self.state = Some(state);
        self.phase = Phase::Live;
        Ok(update)
    }

    fn apply_event(&mut self, mut event: Value, initial: bool) -> Result<(Option<RawEntity>, usize), Error> {
        let event_entries = event.as_object().ok_or(Error::Invalid)?;
        if event_entries.iter().any(|(key, _)| !matches!(key.as_str(), "a" | "c" | "r")) {
            return Err(Error::Invalid);
        }
        let added = object_for_entity(event.remove("a"), &self.entity)?;
        let changed = object_for_entity(event.remove("c"), &self.entity)?;
        let removed = match event.remove("r") {
            None => false,
            Some(Value::Array(entities)) => {
                if entities.len() > 1 || entities.iter().any(|item| item.as_str() != Some(&self.entity)) {
                    return Err(Error::Invalid);
                }
                !entities.is_empty()
            }
            _ => return Err(Error::Invalid),
        };
        if usize::from(added.is_some()) + usize::from(changed.is_some()) + usize::from(removed) > 1
            || (initial && (changed.is_some() || removed))
        {
            return Err(Error::Invalid);
        }
        let raw = if let Some((entity, added)) = added {
            let mut compressed = match added {
                Value::Object(compressed) => compressed,
                _ => return Err(Error::Invalid),
            };
            if compressed.iter().any(|(key, _)| !matches!(key.as_str(), "s" | "a" | "c" | "lc" | "lu")) {
                return Err(Error::Invalid);
            }
            let state = match compressed
                .binary_search_by(|(key, _)| key.as_str().cmp("s"))
                .ok()
                .map(|index| compressed.remove(index).1)
            {
                Some(Value::String(state)) => state,
                _ => return Err(Error::Invalid),
            };
            let attributes = match compressed
                .binary_search_by(|(key, _)| key.as_str().cmp("a"))
                .ok()
                .map(|index| compressed.remove(index).1)
            {
                None => Vec::new(),
                Some(Value::Object(attributes)) => attributes,
                _ => return Err(Error::Invalid),
            };
            Some(RawEntity { entity, state, attributes })
        } else if removed {
            None
        } else if let Some((_, changed)) = changed {
            let mut raw = self.raw.take().ok_or(Error::Desynchronized)?;
            apply_diff(&mut raw, changed)?;
            Some(raw)
        } else if initial {
            None
        } else {
            self.raw.take()
        };
        let raw_bytes = if let Some(value) = raw.as_ref() {
            value.serialized_len()?
        } else {
            0
        };
        Ok((raw, raw_bytes))
    }
}

fn object_for_entity(value: Option<Value>, entity: &str) -> Result<Option<(String, Value)>, Error> {
    let Some(mut value) = value else { return Ok(None) };
    let entries = value.as_object().ok_or(Error::Invalid)?;
    if entries.iter().any(|(key, _)| key != entity) {
        return Err(Error::Invalid);
    }
    let Some((entity, value)) = value.remove_entry(entity) else { return Ok(None) };
    Ok(Some((entity, value)))
}

fn apply_diff(raw: &mut RawEntity, diff: Value) -> Result<(), Error> {
    let mut diff = diff;
    let entries = diff.as_object().ok_or(Error::Invalid)?;
    if entries.iter().any(|(key, _)| !matches!(key.as_str(), "+" | "-")) {
        return Err(Error::Invalid);
    }
    let (state, attributes) = if let Some(mut add) = diff.remove("+") {
        let add_entries = add.as_object().ok_or(Error::Invalid)?;
        if add_entries.iter().any(|(key, _)| !matches!(key.as_str(), "s" | "a" | "c" | "lc" | "lu")) {
            return Err(Error::Invalid);
        }
        let state = match add.remove("s") {
            Some(Value::String(state)) => Some(state),
            Some(_) => return Err(Error::Invalid),
            None => None,
        };
        let attributes = match add.remove("a") {
            Some(Value::Object(attributes)) => Some(attributes),
            Some(_) => return Err(Error::Invalid),
            None => None,
        };
        (state, attributes)
    } else {
        (None, None)
    };
    let removed = match diff.remove("-") {
        None => None,
        Some(mut remove) if remove.as_object().is_some() => {
            if remove.as_object().is_some_and(|entries| entries.iter().any(|(key, _)| key != "a")) {
                return Err(Error::Invalid);
            }
            match remove.remove("a") {
                None => None,
                Some(Value::Array(attributes)) if attributes.iter().all(|value| value.as_str().is_some()) => Some(attributes),
                _ => return Err(Error::Invalid),
            }
        }
        _ => return Err(Error::Invalid),
    };
    if let Some(state) = state {
        raw.state = state;
    }
    if let Some(attributes) = attributes {
        for (name, value) in attributes {
            match raw.attributes.binary_search_by(|(key, _)| key.cmp(&name)) {
                Ok(index) => raw.attributes[index].1 = value,
                Err(index) => {
                    raw.attributes.try_reserve(1).map_err(|_| Error::NoMemory)?;
                    raw.attributes.insert(index, (name, value));
                }
            }
        }
    }
    if let Some(removed) = removed {
        for name in removed {
            let name = name.as_str().ok_or(Error::Invalid)?;
            if let Ok(index) = raw.attributes.binary_search_by(|(key, _)| key.as_str().cmp(name)) {
                raw.attributes.remove(index);
            }
        }
    }
    Ok(())
}

fn map_json_error(error: ha_entity_json::Error) -> Error {
    match error {
        ha_entity_json::Error::Invalid => Error::Invalid,
        ha_entity_json::Error::TooLarge => Error::TooLarge,
        ha_entity_json::Error::NoMemory => Error::NoMemory,
    }
}

#[cfg(test)]
#[path = "ha_entities_tests.rs"]
mod tests;
