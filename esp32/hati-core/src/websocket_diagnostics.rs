//! Bounded metadata for opt-in WebSocket diagnostics.

use core::fmt;
use alloc::vec::Vec;
use serde::{Deserialize, Deserializer, de::{IgnoredAny, MapAccess, SeqAccess, Visitor}};
use serde_json::value::RawValue;

const MAX_CAPTURE_BYTES: usize = 32 * 1024;

#[derive(Default)]
pub struct Fragments {
    data: Vec<u8>,
    bytes: usize,
    active: bool,
    unavailable: bool,
}

impl Fragments {
    pub fn push(&mut self, data: &[u8], start: bool, end: bool) -> Result<Option<(&[u8], usize)>, ()> {
        if start {
            *self = Self { active: true, ..Self::default() };
        }
        if !self.active { return Err(()); }
        self.bytes = self.bytes.checked_add(data.len()).ok_or(())?;
        if !self.unavailable {
            if self.bytes > MAX_CAPTURE_BYTES || self.data.try_reserve(data.len()).is_err() {
                self.unavailable = true;
                self.data = Vec::new();
            } else {
                self.data.extend_from_slice(data);
            }
        }
        Ok(end.then_some((&self.data, self.bytes)))
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Metadata<'a> {
    pub kind: &'static str,
    pub event: &'static str,
    pub entity: Option<&'a str>,
    pub entities: usize,
}

#[derive(Deserialize)]
struct Envelope<'a> {
    #[serde(rename = "type", borrow)]
    kind: Option<&'a str>,
    #[serde(borrow)]
    event: Option<&'a RawValue>,
}

#[derive(Deserialize)]
struct Event<'a> {
    #[serde(borrow)]
    event_type: Option<&'a str>,
    #[serde(borrow)]
    data: Option<&'a RawValue>,
    #[serde(borrow)]
    a: Option<&'a RawValue>,
    #[serde(borrow)]
    c: Option<&'a RawValue>,
    #[serde(borrow)]
    r: Option<&'a RawValue>,
}

#[derive(Deserialize)]
struct EventData<'a> {
    #[serde(borrow)]
    entity_id: Option<&'a str>,
}

struct Entities<'a> {
    first: Option<&'a str>,
    count: usize,
}

impl<'de> Deserialize<'de> for Entities<'de> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct EntityVisitor;
        impl<'de> Visitor<'de> for EntityVisitor {
            type Value = Entities<'de>;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("an entity map")
            }

            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
                let mut entities = Entities { first: None, count: 0 };
                while let Some(key) = map.next_key::<&str>()? {
                    map.next_value::<IgnoredAny>()?;
                    if valid_entity(key) {
                        entities.first.get_or_insert(key);
                        entities.count += 1;
                    }
                }
                Ok(entities)
            }

            fn visit_seq<S: SeqAccess<'de>>(self, mut sequence: S) -> Result<Self::Value, S::Error> {
                let mut entities = Entities { first: None, count: 0 };
                while let Some(entity) = sequence.next_element::<&str>()? {
                    if valid_entity(entity) {
                        entities.first.get_or_insert(entity);
                        entities.count += 1;
                    }
                }
                Ok(entities)
            }
        }
        deserializer.deserialize_any(EntityVisitor)
    }
}

fn valid_entity(value: &str) -> bool {
    value.len() <= 255 && crate::ha::valid_entity_id(value)
}

/// Returns only recognized message types and valid entity IDs, never payload values.
pub fn metadata(data: &[u8]) -> Option<Metadata<'_>> {
    if data.len() > MAX_CAPTURE_BYTES { return None; }
    let envelope: Envelope<'_> = serde_json::from_slice(data).ok()?;
    let kind = match envelope.kind? {
        "auth_required" => "auth_required",
        "auth_ok" => "auth_ok",
        "auth_invalid" => "auth_invalid",
        "event" => "event",
        "result" => "result",
        "pong" => "pong",
        _ => "other",
    };
    let mut result = Metadata { kind, event: "none", entity: None, entities: 0 };
    if kind != "event" { return Some(result); }
    let Some(event) = envelope.event.and_then(|value| serde_json::from_str::<Event<'_>>(value.get()).ok()) else {
        result.event = "unavailable";
        return Some(result);
    };
    result.event = match event.event_type {
        Some("state_changed") => "state_changed",
        Some(_) => "other",
        None => "none",
    };
    if let Some(data) = event.data {
        if let Ok(data) = serde_json::from_str::<EventData<'_>>(data.get()) {
            if let Some(entity) = data.entity_id.filter(|value| valid_entity(value)) {
                result.entity = Some(entity);
                result.entities = 1;
            }
        }
    }
    for raw in [event.a, event.c, event.r].into_iter().flatten() {
        if let Ok(entities) = serde_json::from_str::<Entities<'_>>(raw.get()) {
            if result.entity.is_none() { result.entity = entities.first; }
            result.entities += entities.count;
        }
    }
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn reports_standard_and_compact_events_without_payload_values() {
        let standard = br#"{"type":"event","event":{"event_type":"state_changed","data":{"entity_id":"sensor.room","new_state":{"state":"secret"}}}}"#;
        assert_eq!(metadata(standard), Some(Metadata {
            kind: "event", event: "state_changed", entity: Some("sensor.room"), entities: 1,
        }));
        let compact = br#"{"id":4,"type":"event","event":{"a":{"light.a":{"s":"on"},"sensor.b":{"s":"secret"}},"c":{"switch.c":{}}}}"#;
        assert_eq!(metadata(compact), Some(Metadata {
            kind: "event", event: "none", entity: Some("light.a"), entities: 3,
        }));
        let removed = br#"{"type":"event","event":{"r":["light.a","sensor.b"]}}"#;
        assert_eq!(metadata(removed), Some(Metadata {
            kind: "event", event: "none", entity: Some("light.a"), entities: 2,
        }));
    }

    #[test]
    fn handles_large_messages_and_never_treats_payload_fields_as_metadata() {
        let payload = alloc::format!(r#"{{"result":{{"type":"secret","entity_id":"sensor.hidden","value":"{}"}},"type":"result"}}"#, "x".repeat(28_000));
        assert_eq!(metadata(payload.as_bytes()), Some(Metadata {
            kind: "result", event: "none", entity: None, entities: 0,
        }));
        assert_eq!(metadata(br#"{"type":"auth_required","access_token":"secret"}"#).unwrap().kind, "auth_required");
        assert!(metadata(br#"{"type":"event","event":{"data":"#).is_none());
        assert!(metadata(&vec![b' '; MAX_CAPTURE_BYTES + 1]).is_none());
        assert!(metadata(br#"{"type":"event","event":{"data":{"entity_id":"sensor.invalid secret"}}}"#).unwrap().entity.is_none());
    }

    #[test]
    fn fragmented_messages_preserve_total_size_and_limit_capture() {
        let mut fragments = Fragments::default();
        assert!(fragments.push(b"x", false, false).is_err());
        assert_eq!(fragments.push(br#"{"type":"#, true, false), Ok(None));
        let (data, size) = fragments.push(br#""event","event":{"a":{"sensor.room":{}}}}"#, false, true).unwrap().unwrap();
        assert_eq!(size, data.len());
        assert_eq!(metadata(data).unwrap().entity, Some("sensor.room"));
        assert_eq!(fragments.push(&vec![b'x'; MAX_CAPTURE_BYTES], true, false), Ok(None));
        let (data, size) = fragments.push(b"x", false, true).unwrap().unwrap();
        assert!(data.is_empty());
        assert_eq!(size, MAX_CAPTURE_BYTES + 1);
    }
}
