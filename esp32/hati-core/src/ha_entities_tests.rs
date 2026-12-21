use super::*;
use alloc::{format, string::ToString, vec};
use crate::grid;
use serde_json::json;

fn subscription() -> EntitySubscription {
    EntitySubscription::new(4, 9, "light.room").unwrap()
}

fn subscribed(cache: &mut EntitySubscription) {
    assert_eq!(cache.ingest(4, 1, br#"{"id":9,"type":"result","success":true,"result":null}"#), Ok(Update::Subscribed));
}

#[test]
fn subscription_applies_initial_changes_removal_and_recreation_in_order() {
    let command = subscribe_message(9, "light.room").unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&command).unwrap(),
        json!({"id":9,"type":"subscribe_entities","entity_ids":["light.room"]})
    );
    assert_eq!(subscribe_message(9, "light/room"), Err(Error::Invalid));
    let longest_entity = format!("sensor.{}", "a".repeat(248));
    let command = subscribe_message(u64::MAX, &longest_entity).unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&command).unwrap(),
        json!({"id":u64::MAX,"type":"subscribe_entities","entity_ids":[longest_entity]})
    );
    let command = unsubscribe_message(u64::MAX, u64::MAX).unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&command).unwrap(),
        json!({"id":u64::MAX,"type":"unsubscribe_events","subscription":u64::MAX})
    );
    assert_eq!(unsubscribe_message(0, 1), Err(Error::Invalid));
    assert_eq!(unsubscribe_message(1, 0), Err(Error::Invalid));
    let mut cache = subscription();
    subscribed(&mut cache);
    assert!(!cache.ready());
    assert_eq!(cache.ingest(4, 2, br#"{"id":9,"type":"event","event":{"a":{"light.room":{"s":"on","a":{"brightness":35,"rgb_color":[1,2,3],"custom":{"nested":[1,2,3]}}}}}}"#), Ok(Update::Initial));
    assert_eq!(cache.state().unwrap().brightness, Some(35));
    assert_eq!(cache.state().unwrap().rgb, Some([1, 2, 3]));
    let diff = br#"{"id":9,"type":"event","event":{"c":{"light.room":{"+":{"s":"off","a":{"brightness":80,"custom":{"nested":[4,5]}}},"-":{"a":["rgb_color"]}}}}}"#;
    assert_eq!(cache.ingest(4, 3, diff), Ok(Update::Changed));
    assert_eq!(cache.state().unwrap().state, "off");
    assert_eq!(cache.state().unwrap().brightness, Some(80));
    assert_eq!(cache.state().unwrap().rgb, None);
    let attributes = &cache.raw.as_ref().unwrap().attributes;
    let nested = attributes.iter().find(|(key, _)| key == "custom").unwrap().1.get("nested").unwrap();
    assert_eq!(nested.as_array().unwrap().iter().map(Value::as_u64).collect::<Vec<_>>(), [Some(4), Some(5)]);
    assert_eq!(cache.ingest(4, 3, diff), Ok(Update::Duplicate));
    assert_eq!(cache.ingest(4, 4, br#"{"id":9,"type":"event","event":{"r":["light.room"]}}"#), Ok(Update::Changed));
    assert!(cache.ready() && cache.state().is_none());
    assert_eq!(
        cache.ingest(4, 5, br#"{"id":9,"type":"event","event":{"a":{"light.room":{"s":"unknown"}}}}"#),
        Ok(Update::Changed)
    );
    assert_eq!(cache.state().unwrap().state, "unknown");
}

#[test]
fn render_version_ignores_unrelated_and_duplicate_messages_but_tracks_removal() {
    let mut cache = subscription();
    subscribed(&mut cache);
    let initial = br#"{"id":9,"type":"event","event":{"a":{"light.room":{"s":"on"}}}}"#;
    cache.ingest(4, 2, initial).unwrap();
    let version = cache.state_version();
    cache.ingest(4, 2, initial).unwrap();
    cache.ingest(4, 3, br#"{"id":15,"type":"result","success":true}"#).unwrap();
    assert_eq!(cache.state_version(), version);
    cache.ingest(4, 4, br#"{"id":9,"type":"event","event":{"r":["light.room"]}}"#).unwrap();
    assert!(cache.state().is_none());
    assert_ne!(cache.state_version(), version);
    assert_ne!(cache.state_version(), EntitySubscription::new(5, 9, "light.room").unwrap().state_version());
}

#[test]
fn raw_entity_accounting_matches_serialized_json() {
    let controls: String = (0u8..=31).map(char::from).collect();
    for state in ["", "on", "ü\n\u{0001}\"\\\t\r\u{0008}\u{000c}", &controls] {
        let attributes = json!({
            "unknown":{"nested":[1,true,null,{"text":"a\nb"}]},
            "quote\"and\ncontrol": 7,
            "empty": {},
        });
        let parsed_attributes = ha_entity_json::from_slice(attributes.to_string().as_bytes()).unwrap();
        let raw = RawEntity {
            entity: "sensor.room".into(),
            state: state.into(),
            attributes: match parsed_attributes {
                Value::Object(attributes) => attributes,
                _ => unreachable!(),
            },
        };
        let previous = json!({"entity_id":"sensor.room","state":state,"attributes":attributes});
        let expected = grid::bounded_json_len(&previous, MAX_MESSAGE_BYTES).unwrap();
        assert_eq!(raw.serialized_len(), Ok(expected));
        assert_eq!(raw.structure(), crate::ha_entity_complexity::value_structure(&previous));
    }

    let mut raw = RawEntity { entity: "sensor.room".into(), state: String::new(), attributes: Vec::new() };
    let overhead = raw.serialized_len().unwrap();
    raw.state = "x".repeat(MAX_MESSAGE_BYTES - overhead);
    assert_eq!(raw.serialized_len(), Ok(MAX_MESSAGE_BYTES));
    raw.state.push('x');
    assert_eq!(raw.serialized_len(), Err(Error::TooLarge));
}

#[test]
fn attribute_changes_preserve_unknown_values_and_sorted_lookup() {
    let mut cache = subscription();
    subscribed(&mut cache);
    cache.ingest(4, 2, br#"{"id":9,"type":"event","event":{"a":{"light.room":{"s":"on","a":{"z":1,"brightness":10}}}}}"#).unwrap();
    cache.ingest(4, 3, br#"{"id":9,"type":"event","event":{"c":{"light.room":{"+":{"a":{"a":2,"brightness":20,"y":3}},"-":{"a":["z","missing"]}}}}}"#).unwrap();
    assert_eq!(cache.state().unwrap().brightness, Some(20));
    let entries = &cache.raw.as_ref().unwrap().attributes;
    assert_eq!(entries.iter().map(|(key, _)| key.as_str()).collect::<Vec<_>>(), ["a", "brightness", "y"]);
    assert_eq!(entries[0].1.as_u64(), Some(2));
    assert_eq!(entries[2].1.as_u64(), Some(3));
}

#[test]
fn initial_empty_and_unrelated_messages_do_not_invent_entity_state() {
    let mut cache = subscription();
    assert_eq!(cache.ingest(4, 1, br#"{"id":77,"type":"pong"}"#), Ok(Update::Ignored));
    assert_eq!(cache.ingest(4, 2, br#"{"id":9,"type":"result","success":true}"#), Ok(Update::Subscribed));
    assert_eq!(cache.ingest(4, 3, br#"{"id":9,"type":"event","event":{"a":{}}}"#), Ok(Update::Initial));
    assert!(cache.ready() && cache.state().is_none());
    assert_eq!(
        cache.ingest(4, 4, br#"{"id":9,"type":"event","event":{"c":{"light.room":{"+":{"s":"on"}}}}}"#),
        Err(Error::Desynchronized)
    );
    assert!(!cache.ready());
}

#[test]
fn stale_reordered_or_malformed_messages_invalidate_the_cache() {
    for (epoch, id, message, expected) in [
        (5, 3, &br#"{"id":9,"type":"event","event":{}}"#[..], Error::StaleEpoch),
        (4, 1, &br#"{"id":9,"type":"event","event":{}}"#[..], Error::OutOfOrder),
        (4, 4, &br#"{"id":9,"type":"event","event":{}}"#[..], Error::OutOfOrder),
        (4, 3, &br#"{"id":9,"type":"event","event":{"a":{"light.other":{"s":"on"}}}}"#[..], Error::Invalid),
        (4, 3, &br#"{"id":9,"type":"event","event":{"c":{"light.room":{"+":{"a":[]}}}}}"#[..], Error::Invalid),
    ] {
        let mut cache = subscription();
        subscribed(&mut cache);
        cache.ingest(4, 2, br#"{"id":9,"type":"event","event":{"a":{"light.room":{"s":"on","a":{}}}}}"#).unwrap();
        assert_eq!(cache.ingest(epoch, id, message), Err(expected));
        assert!(!cache.ready() && cache.state().is_none());
        assert_eq!(cache.ingest(4, 4, b"{}"), Err(Error::Desynchronized));
    }
}

#[test]
fn rejected_or_oversized_subscriptions_fail_closed() {
    let mut cache = subscription();
    assert_eq!(cache.ingest(4, 1, br#"{"id":9,"type":"result","success":false}"#), Err(Error::Rejected));
    let mut cache = subscription();
    subscribed(&mut cache);
    assert_eq!(cache.ingest(4, 2, &vec![b'x'; MAX_MESSAGE_BYTES + 1]), Err(Error::TooLarge));

    let mut cache = subscription();
    subscribed(&mut cache);
    let initial = format!(
        r#"{{"id":9,"type":"event","event":{{"a":{{"light.room":{{"s":"on","a":{{"first":"{}"}}}}}}}}}}"#,
        "x".repeat(18_000)
    );
    cache.ingest(4, 2, initial.as_bytes()).unwrap();
    let change = format!(
        r#"{{"id":9,"type":"event","event":{{"c":{{"light.room":{{"+":{{"a":{{"second":"{}"}}}}}}}}}}}}"#,
        "y".repeat(18_000)
    );
    assert_eq!(cache.ingest(4, 3, change.as_bytes()), Err(Error::TooLarge));
    assert!(!cache.ready() && cache.state().is_none());
}
