#![cfg(not(target_os = "none"))]

extern crate alloc;

#[allow(dead_code)]
#[path = "../src/ha.rs"]
mod ha;

#[allow(dead_code)]
#[path = "../src/ha_entity_complexity.rs"]
mod ha_entity_complexity;

#[allow(dead_code)]
#[path = "../src/ha_entity_json.rs"]
mod ha_entity_json;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! {
    static FAIL_AFTER: Cell<Option<usize>> = const { Cell::new(None) };
    static FAIL_SIZE: Cell<Option<usize>> = const { Cell::new(None) };
    static ENTITY_ALLOCATIONS: Cell<Option<usize>> = const { Cell::new(None) };
    static ENTITY_KEY_ALLOCATIONS: Cell<Option<usize>> = const { Cell::new(None) };
    static FAIL_LAYOUT: Cell<Option<(usize, usize)>> = const { Cell::new(None) };
    static ALLOCATION_COUNT: Cell<Option<usize>> = const { Cell::new(None) };
}

struct FailOnce;

unsafe impl GlobalAlloc for FailOnce {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = ALLOCATION_COUNT.try_with(|count| {
            if let Some(value) = count.get() {
                count.set(Some(value + 1));
            }
        });
        let fail_layout = FAIL_LAYOUT
            .try_with(|target| {
                if target.get() == Some((layout.size(), layout.align())) {
                    target.set(None);
                    true
                } else {
                    false
                }
            })
            .unwrap_or(false);
        if layout.size() == 9 && layout.align() == 1 {
            let _ = ENTITY_KEY_ALLOCATIONS.try_with(|count| {
                if let Some(value) = count.get() {
                    count.set(Some(value + 1));
                }
            });
        }
        if layout.size() == 188 && layout.align() == 1 {
            let _ = ENTITY_ALLOCATIONS.try_with(|count| {
                if let Some(value) = count.get() {
                    count.set(Some(value + 1));
                }
            });
        }
        let fail_size = FAIL_SIZE
            .try_with(|size| {
                if size.get() == Some(layout.size()) && layout.align() == 1 {
                    size.set(None);
                    true
                } else {
                    false
                }
            })
            .unwrap_or(false);
        let fail = fail_layout
            || fail_size
            || FAIL_AFTER
                .try_with(|count| match count.get() {
                    Some(0) => {
                        count.set(None);
                        true
                    }
                    Some(n) => {
                        count.set(Some(n - 1));
                        false
                    }
                    None => false,
                })
                .unwrap_or(false);
        if fail { core::ptr::null_mut() } else { unsafe { System.alloc(layout) } }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe { System.dealloc(pointer, layout) };
    }
}

#[global_allocator]
static ALLOCATOR: FailOnce = FailOnce;

#[test]
fn header_validation_reports_allocation_failure_without_panicking() {
    let data = br#"{"id":7,"type":"event","event":{"event_type":"state_changed","data":{"entity_id":"sensor.room","new_state":{"entity_id":"sensor.room","state":"on","attributes":{"ignored":[1,2,3]}}}}}"#;
    for fail_after in 0..64 {
        FAIL_AFTER.with(|count| count.set(Some(fail_after)));
        let result = ha::parse_message_header(data);
        let not_triggered = FAIL_AFTER.with(|count| count.replace(None).is_some());
        if not_triggered {
            assert_eq!(result, Ok(Some(ha::MessageHeader::StateChanged { subscription: 7 })));
            assert!(fail_after > 0);
            return;
        }
        assert_eq!(result, Err(ha::ProtocolError::NoMemory), "allocation {fail_after}");
    }
    panic!("header validation exceeded the allocation test limit");
}

#[test]
fn projection_reports_each_allocation_failure() {
    use serde_json::json;
    let states = [
        json!({"entity_id":"climate.room","state":"heat","attributes":{
            "unit_of_measurement":"C","hvac_action":"heating","hvac_modes":["heat","off"]
        }}),
        json!({"entity_id":"weather.home","state":"clear","attributes":{"condition":"sunny"}}),
        json!({"entity_id":"sensor.owm_onecall_daily","state":"ok","attributes":{
            "daily":[{"dt":1800000000,"temp":{"min":1,"max":2},"weather":[{"icon":"01d"}]}]
        }}),
        json!({"entity_id":"sensor.owm_onecall_hourly","state":"ok","attributes":{
            "hourly":[{"dt":1800000000,"temp":2}]
        }}),
        json!({"entity_id":"media_player.room","state":"playing","attributes":{
            "media_title":"title","media_artist":"artist"
        }}),
    ];
    for state in &states {
        let mut completed = false;
        for fail_after in 0..64 {
            FAIL_AFTER.with(|count| count.set(Some(fail_after)));
            let result = ha::entity_state(state);
            let not_triggered = FAIL_AFTER.with(|count| count.replace(None).is_some());
            if not_triggered {
                assert!(result.is_ok());
                assert!(fail_after > 0);
                completed = true;
                break;
            }

            assert_eq!(result, Err(ha::ProtocolError::NoMemory), "failure at allocation {fail_after}");
        }

        assert!(completed, "projection exceeded the allocation test limit");
    }
}

#[test]
fn initial_event_reuses_the_parsed_entity_name() {
    use hati_core::ha_entities::{EntitySubscription, Update};

    let entity = format!("sensor.{}", "x".repeat(181));
    let event = format!(r#"{{"id":2,"type":"event","event":{{"a":{{"{entity}":{{"s":"1"}}}}}}}}"#);
    let mut subscription = EntitySubscription::new(1, 2, &entity).unwrap();
    subscription.ingest(1, 1, br#"{"id":2,"type":"result","success":true}"#).unwrap();

    ENTITY_ALLOCATIONS.with(|count| count.set(Some(0)));
    let result = subscription.ingest(1, 2, event.as_bytes());
    let allocations = ENTITY_ALLOCATIONS.with(|count| count.replace(None).unwrap());

    assert_eq!(result, Ok(Update::Initial));
    assert_eq!(subscription.state().unwrap().entity_id, entity);
    assert_eq!(allocations, 2, "expected only the parsed key and projected entity name");
}

#[test]
fn initial_event_does_not_allocate_a_synthetic_entity_id_key() {
    use hati_core::ha_entities::{EntitySubscription, Update};

    let mut subscription = EntitySubscription::new(1, 2, "sensor.room").unwrap();
    subscription.ingest(1, 1, br#"{"id":2,"type":"result","success":true}"#).unwrap();
    let event = br#"{"id":2,"type":"event","event":{"a":{"sensor.room":{"s":"1"}}}}"#;

    ENTITY_KEY_ALLOCATIONS.with(|count| count.set(Some(0)));
    let result = subscription.ingest(1, 2, event);
    let allocations = ENTITY_KEY_ALLOCATIONS.with(|count| count.replace(None).unwrap());

    assert_eq!(result, Ok(Update::Initial));
    assert_eq!(subscription.state().unwrap().state, "1");
    assert_eq!(allocations, 0, "initial state must not allocate a synthetic entity_id key");
}

#[test]
fn initial_attribute_storage_failure_invalidates_the_entity_set() {
    use hati_core::{ha_entities::Error, ha_entity_set::EntitySet};

    let event = br#"{"id":2,"type":"event","event":{"a":{"sensor.room":{"s":"1","a":{"aa":1,"bb":2}}}}}"#;
    let mut completed = false;
    for fail_after in 0..64 {
        let mut set = EntitySet::new(1).unwrap();
        set.add(2, "sensor.room").unwrap();
        set.ingest(1, 1, br#"{"id":2,"type":"result","success":true}"#).unwrap();
        FAIL_AFTER.with(|count| count.set(Some(fail_after)));
        let result = set.ingest(1, 2, event);
        let not_triggered = FAIL_AFTER.with(|count| count.replace(None).is_some());
        if not_triggered {
            assert_eq!(result, Ok(true));
            completed = true;
            break;
        }

        assert_eq!(result, Err(Error::NoMemory), "failure at allocation {fail_after}");
        assert!(matches!(set.get("sensor.room"), Err(Error::Desynchronized)));
    }

    assert!(completed, "initial event with attributes exceeded the allocation test limit");
}

#[test]
fn attribute_growth_failure_invalidates_the_entity_set() {
    use hati_core::{ha_entities::Error, ha_entity_set::EntitySet};
    use crate::ha_entity_json::Value;

    let mut set = EntitySet::new(1).unwrap();
    set.add(2, "sensor.room").unwrap();
    set.ingest(1, 1, br#"{"id":2,"type":"result","success":true}"#).unwrap();
    set.ingest(1, 2, br#"{"id":2,"type":"event","event":{"a":{"sensor.room":{"s":"1","a":{"aa":1,"bb":2}}}}}"#)
        .unwrap();
    let event = br#"{"id":2,"type":"event","event":{"c":{"sensor.room":{"+":{"a":{"cc":3}}}}}}"#;
    let layout = Layout::array::<(String, Value)>(4).unwrap();
    FAIL_LAYOUT.with(|target| target.set(Some((layout.size(), layout.align()))));
    let result = set.ingest(1, 3, event);
    let triggered = FAIL_LAYOUT.with(|target| target.replace(None).is_none());
    assert!(triggered);
    assert_eq!(result, Err(Error::NoMemory));
    assert!(matches!(set.get("sensor.room"), Err(Error::Desynchronized)));
}

#[test]
fn simple_subscription_result_does_not_allocate() {
    use hati_core::{
        ha_entities::{EntitySubscription, Update},
        ha_entity_set::EntitySet,
    };

    let message = br#"{"id":2,"type":"result","success":true,"result":null}"#;
    let mut set = EntitySet::new(1).unwrap();
    set.add(2, "sensor.room").unwrap();
    ALLOCATION_COUNT.with(|count| count.set(Some(0)));
    let result = set.ingest(1, 1, message);
    let allocations = ALLOCATION_COUNT.with(|count| count.replace(None).unwrap());
    assert_eq!(result, Ok(false));
    assert_eq!(allocations, 0);

    let mut single = EntitySubscription::new(1, 2, "sensor.room").unwrap();
    ALLOCATION_COUNT.with(|count| count.set(Some(0)));
    let result = single.ingest(1, 1, message);
    let allocations = ALLOCATION_COUNT.with(|count| count.replace(None).unwrap());
    assert_eq!(result, Ok(Update::Subscribed));
    assert_eq!(allocations, 0);

    set.ingest(1, 2, br#"{"id":2,"type":"event","event":{"a":{"sensor.room":{"s":"ok"}}}}"#).unwrap();
    set.track_unsubscribe(2, 3).unwrap();
    ALLOCATION_COUNT.with(|count| count.set(Some(0)));
    let result = set.ingest(1, 3, br#"{"id":3,"type":"result","success":true}"#);
    let allocations = ALLOCATION_COUNT.with(|count| count.replace(None).unwrap());
    assert_eq!(result, Ok(true));
    assert!(set.get("sensor.room").unwrap().is_none());
    assert_eq!(allocations, 0);
}

#[test]
fn minimal_initial_state_reports_allocation_failures_without_partial_cache() {
    use hati_core::{ha_entities::Error, ha_entity_set::EntitySet};

    let message = br#"{"id":2,"type":"event","event":{"a":{"sensor.room":{"s":"on"}}}}"#;
    let mut completed = false;
    for fail_after in 0..16 {
        let mut set = EntitySet::new(1).unwrap();
        set.add(2, "sensor.room").unwrap();
        set.ingest(1, 1, br#"{"id":2,"type":"result","success":true}"#).unwrap();
        FAIL_AFTER.with(|count| count.set(Some(fail_after)));
        let result = set.ingest(1, 2, message);
        let not_triggered = FAIL_AFTER.with(|count| count.replace(None).is_some());
        if not_triggered {
            assert_eq!(result, Ok(true));
            completed = true;
            break;
        }

        assert_eq!(result, Err(Error::NoMemory), "failure at allocation {fail_after}");
        assert!(matches!(set.get("sensor.room"), Err(Error::Desynchronized)));
    }

    assert!(completed, "minimal initial event exceeded the allocation test limit");
}

#[test]
fn shallow_envelope_nesting_uses_inline_storage() {
    use hati_core::ha_entity_set::EntitySet;

    let mut set = EntitySet::new(1).unwrap();
    set.add(2, "sensor.room").unwrap();
    set.ingest(1, 1, br#"{"id":2,"type":"result","success":true}"#).unwrap();
    let message = br#"{"id":99,"type":"pong","ignored":{"small":[1,2,3]}}"#;

    ALLOCATION_COUNT.with(|count| count.set(Some(0)));
    let result = set.ingest(1, 2, message);
    let allocations = ALLOCATION_COUNT.with(|count| count.replace(None).unwrap());

    assert_eq!(result, Ok(false));
    assert_eq!(allocations, 0);
    assert!(!set.get("sensor.room").unwrap().unwrap().ready());
}

#[test]
fn subscription_message_reports_allocation_failure() {
    use hati_core::ha_entities::{self, Error};

    FAIL_AFTER.with(|count| count.set(Some(0)));
    let result = ha_entities::subscribe_message(u64::MAX, "sensor.room");
    let triggered = FAIL_AFTER.with(|count| count.replace(None).is_none());
    assert!(triggered);
    assert_eq!(result, Err(Error::NoMemory));

    FAIL_AFTER.with(|count| count.set(Some(0)));
    let result = ha_entities::unsubscribe_message(u64::MAX, u64::MAX);
    let triggered = FAIL_AFTER.with(|count| count.replace(None).is_none());
    assert!(triggered);
    assert_eq!(result, Err(Error::NoMemory));
}

#[test]
fn energy_messages_report_allocation_failure() {
    use hati_core::ha_energy::{self, MessageError, Request};
    let statistics =
        Request::Statistics { statistic: "sensor.energy", start: "2024-01-01T00:00:00Z", end: "2024-01-02T00:00:00Z" };
    for request in [&Request::Preferences, &statistics] {
        FAIL_AFTER.with(|count| count.set(Some(0)));
        let result = ha_energy::message(u64::MAX, request);
        let triggered = FAIL_AFTER.with(|count| count.replace(None).is_none());
        assert!(triggered);
        assert_eq!(result, Err(MessageError::NoMemory));
    }
}

#[test]
fn handshake_reports_allocation_failure_without_advancing() {
    use hati_core::{
        ha::MessageHeader,
        ha_handshake::{Handshake, HandshakeError},
    };
    let mut handshake = Handshake::default();
    for (message, token) in [(MessageHeader::AuthRequired, "token"), (MessageHeader::AuthOk, "token")] {
        FAIL_AFTER.with(|count| count.set(Some(0)));
        let result = handshake.accept(&message, token);
        let triggered = FAIL_AFTER.with(|count| count.replace(None).is_none());
        assert!(triggered);
        assert_eq!(result, Err(HandshakeError::NoMemory));
        assert!(handshake.accept(&message, token).unwrap().is_some());
    }
}

#[test]
fn service_commands_report_each_allocation_failure() {
    use hati_core::ha::{self, Command, LightCommand, ProtocolError};
    let commands = [
        ("light.room", Command::Light(LightCommand::TurnOn)),
        ("light.room", Command::Light(LightCommand::Brightness(50))),
        ("light.room", Command::Light(LightCommand::ColorTemperature(4000))),
        ("light.room", Command::Light(LightCommand::Rgb(3, 5, 9))),
        ("climate.room", Command::ClimateTemperature(f64::MAX)),
        ("climate.room", Command::ClimateRange { low: -f64::MAX, high: f64::MAX }),
        ("climate.room", Command::ClimateMode("heat".into())),
    ];
    for (entity, command) in commands {
        let mut completed = false;
        for fail_after in 0..64 {
            let command = command.clone();
            FAIL_AFTER.with(|count| count.set(Some(fail_after)));
            let result = ha::service_message(u64::MAX, entity, command);
            let not_triggered = FAIL_AFTER.with(|count| count.replace(None).is_some());
            if not_triggered {
                assert!(result.is_ok());
                completed = true;
                break;
            }
            assert_eq!(result, Err(ProtocolError::NoMemory), "failure at allocation {fail_after}");
        }
        assert!(completed, "command exceeded the allocation test limit");
    }
}

#[test]
fn typed_command_validation_does_not_allocate_and_decode_reports_exhaustion() {
    use hati_core::{
        document_wire::MAX_FRAME,
        ha::Command,
        ha_commands::{self, DecodeError},
    };
    let command = Command::ClimateMode("heat_cool".into());
    let mut frame = [0; MAX_FRAME];
    FAIL_AFTER.with(|count| count.set(Some(0)));
    let length = ha_commands::encode(1, "climate.room", &command, &mut frame);
    let not_triggered = FAIL_AFTER.with(|count| count.replace(None).is_some());
    assert!(not_triggered);
    let length = length.unwrap();

    FAIL_AFTER.with(|count| count.set(Some(0)));
    let decoded = ha_commands::decode(&frame[..length]);
    let triggered = FAIL_AFTER.with(|count| count.replace(None).is_none());
    assert!(triggered);
    assert_eq!(decoded, Err(DecodeError::NoMemory));
    assert_eq!(ha_commands::decode(&frame[..length]), Ok((1, "climate.room", command)));
    frame[length - 1] = b'!';
    FAIL_AFTER.with(|count| count.set(Some(0)));
    let decoded = ha_commands::decode(&frame[..length]);
    let not_triggered = FAIL_AFTER.with(|count| count.replace(None).is_some());
    assert!(not_triggered);
    assert_eq!(decoded, Err(DecodeError::Invalid));
}

#[test]
fn subscription_tracking_failure_discards_the_entity_set() {
    use core::convert::Infallible;
    use hati_core::{
        document_client::Transport,
        document_wire,
        ha_entities::Error,
        ha_entity_set::{EntitySet, QueueError},
        ha_subscriptions,
    };

    struct Queued {
        op: u8,
        calls: usize,
    }

    impl Transport for Queued {
        type Error = Infallible;

        fn exchange(&mut self, request: &[u8], output: &mut [u8]) -> Result<usize, Self::Error> {
            assert_eq!(request[1], self.op);
            self.calls += 1;
            Ok(document_wire::encode_response(output, self.op, 0, &3u64.to_le_bytes()).unwrap())
        }
    }

    fn ready_set() -> EntitySet {
        let mut set = EntitySet::new(1).unwrap();
        set.add(2, "sensor.room").unwrap();
        set.ingest(1, 1, br#"{"id":2,"type":"result","success":true}"#).unwrap();
        set.ingest(1, 2, br#"{"id":2,"type":"event","event":{"a":{"sensor.room":{"s":"ok"}}}}"#).unwrap();
        set
    }

    let mut set = ready_set();
    let mut transport = Queued { op: ha_subscriptions::SUBSCRIBE_FRESH, calls: 0 };
    FAIL_AFTER.with(|count| count.set(Some(0)));
    let result = set.subscribe(&mut transport, "sensor.other");
    let triggered = FAIL_AFTER.with(|count| count.replace(None).is_none());
    assert!(triggered);
    assert!(matches!(result, Err(QueueError::Cache(Error::NoMemory))));
    assert_eq!(transport.calls, 1);
    assert!(matches!(set.get("sensor.room"), Err(Error::Desynchronized)));
    assert!(matches!(set.subscribe(&mut transport, "sensor.other"), Err(QueueError::Cache(Error::Desynchronized))));
    assert_eq!(transport.calls, 1);

    let mut set = ready_set();
    let mut transport = Queued { op: ha_subscriptions::UNSUBSCRIBE, calls: 0 };
    FAIL_AFTER.with(|count| count.set(Some(0)));
    let result = set.unsubscribe(&mut transport, 2);
    let triggered = FAIL_AFTER.with(|count| count.replace(None).is_none());
    assert!(triggered);
    assert!(matches!(result, Err(QueueError::Cache(Error::NoMemory))));
    assert_eq!(transport.calls, 1);
    assert!(matches!(set.get("sensor.room"), Err(Error::Desynchronized)));
    assert!(matches!(set.unsubscribe(&mut transport, 2), Err(QueueError::Cache(Error::Desynchronized))));
    assert_eq!(transport.calls, 1);
}

#[test]
fn inbox_allocation_failure_invalidates_cache_without_acknowledging() {
    use core::convert::Infallible;
    use hati_core::{
        document_client::Transport,
        document_wire::{self, VERSION},
        ha_entities::Error,
        ha_entity_pump,
        ha_entity_set::EntitySet,
        ha_events,
    };

    struct Inbox {
        reads: usize,
        acknowledgements: usize,
    }

    impl Transport for Inbox {
        type Error = Infallible;

        fn exchange(&mut self, request: &[u8], output: &mut [u8]) -> Result<usize, Self::Error> {
            let op = request[1];
            let mut body = [0; 17];
            if op == ha_events::STATUS {
                body[0] = 2;
                body[1..9].copy_from_slice(&1u64.to_le_bytes());
                body[9..13].copy_from_slice(&3u32.to_le_bytes());
                body[13..17].copy_from_slice(&997u32.to_le_bytes());
            } else if op == ha_events::READ {
                self.reads += 1;
            } else if op == ha_events::ACK {
                self.acknowledgements += 1;
            }
            assert_eq!(request[0], VERSION);
            Ok(document_wire::encode_response(output, op, 0, if op == ha_events::STATUS { &body } else { &[] })
                .unwrap())
        }
    }

    let mut set = EntitySet::new(1).unwrap();
    set.add(2, "sensor.room").unwrap();
    set.ingest(1, 1, br#"{"id":2,"type":"result","success":true}"#).unwrap();
    set.ingest(1, 2, br#"{"id":2,"type":"event","event":{"a":{"sensor.room":{"s":"ok"}}}}"#).unwrap();
    assert!(set.get("sensor.room").unwrap().unwrap().ready());
    let mut inbox = Inbox { reads: 0, acknowledgements: 0 };

    FAIL_SIZE.with(|size| size.set(Some(997)));
    let result = ha_entity_pump::poll(&mut set, &mut inbox);
    let triggered = FAIL_SIZE.with(|size| size.replace(None).is_none());
    assert!(triggered);
    assert!(matches!(result, Err(ha_entity_pump::Error::NoMemory)));
    assert_eq!(inbox.reads, 0);
    assert_eq!(inbox.acknowledgements, 0);
    assert!(matches!(set.get("sensor.room"), Err(Error::Desynchronized)));
}

#[test]
fn envelope_stack_allocation_failure_invalidates_cached_state() {
    use hati_core::{
        ha_entities::{EntitySubscription, Error},
        ha_entity_set::EntitySet,
    };

    let depth = 33;
    let message = format!(r#"{{"type":"pong","ignored":{}1{}}}"#, "[".repeat(depth), "]".repeat(depth));
    let mut set = EntitySet::new(1).unwrap();
    set.add(2, "sensor.room").unwrap();
    set.ingest(1, 1, br#"{"id":2,"type":"result","success":true}"#).unwrap();
    set.ingest(1, 2, br#"{"id":2,"type":"event","event":{"a":{"sensor.room":{"s":"ok"}}}}"#).unwrap();
    FAIL_AFTER.with(|count| count.set(Some(0)));
    let result = set.ingest(1, 3, message.as_bytes());
    let triggered = FAIL_AFTER.with(|count| count.replace(None).is_none());
    assert!(triggered);
    assert_eq!(result, Err(Error::NoMemory));
    assert!(matches!(set.get("sensor.room"), Err(Error::Desynchronized)));

    let mut single = EntitySubscription::new(1, 2, "sensor.room").unwrap();
    FAIL_AFTER.with(|count| count.set(Some(0)));
    let result = single.ingest(1, 1, message.as_bytes());
    let triggered = FAIL_AFTER.with(|count| count.replace(None).is_none());
    assert!(triggered);
    assert_eq!(result, Err(Error::NoMemory));
    assert_eq!(single.ingest(1, 2, message.as_bytes()), Err(Error::Desynchronized));
}

#[test]
fn envelope_allocation_failure_is_not_acknowledged() {
    use core::convert::Infallible;
    use hati_core::{
        document_client::Transport,
        ha_entities::Error,
        ha_entity_pump,
        ha_entity_set::EntitySet,
        ha_events::{self, Connection, Inbox},
    };

    struct Loopback {
        inbox: Inbox,
        acknowledgements: usize,
    }

    impl Transport for Loopback {
        type Error = Infallible;

        fn exchange(&mut self, request: &[u8], output: &mut [u8]) -> Result<usize, Self::Error> {
            if request[1] == ha_events::ACK {
                self.acknowledgements += 1;
            }
            Ok(self.inbox.dispatch(Some(1), 1, Connection::Ready, request, output).unwrap())
        }
    }

    let mut inbox = Inbox::default();
    inbox.clear().unwrap();
    let mut transport = Loopback { inbox, acknowledgements: 0 };
    let mut set = EntitySet::new(1).unwrap();
    set.add(2, "sensor.room").unwrap();
    for data in [
        &br#"{"id":2,"type":"result","success":true}"#[..],
        br#"{"id":2,"type":"event","event":{"a":{"sensor.room":{"s":"ok"}}}}"#,
    ] {
        transport.inbox.push(data.into()).unwrap();
        ha_entity_pump::poll(&mut set, &mut transport).unwrap();
    }
    let depth = 33;
    let message = format!(r#"{{"type":"pong","ignored":{}1{}}}"#, "[".repeat(depth), "]".repeat(depth));
    transport.inbox.push(message.into_bytes()).unwrap();
    FAIL_AFTER.with(|count| count.set(Some(1)));
    let result = ha_entity_pump::poll(&mut set, &mut transport);
    let triggered = FAIL_AFTER.with(|count| count.replace(None).is_none());
    assert!(triggered);
    assert!(matches!(result, Err(ha_entity_pump::Error::Cache(Error::NoMemory))));
    assert_eq!(transport.acknowledgements, 2);
    assert!(!transport.inbox.is_empty());
    assert!(matches!(set.get("sensor.room"), Err(Error::Desynchronized)));
}

#[test]
fn projection_allocation_failure_invalidates_the_entire_entity_set() {
    use hati_core::{ha_entities::Error, ha_entity_set::EntitySet};

    let mut set = EntitySet::new(1).unwrap();
    set.add(2, "media_player.room").unwrap();
    set.add(3, "sensor.other").unwrap();
    set.ingest(1, 1, br#"{"id":2,"type":"result","success":true}"#).unwrap();
    let initial = format!(
        r#"{{"id":2,"type":"event","event":{{"a":{{"media_player.room":{{"s":"playing","a":{{"media_title":"{}"}}}}}}}}}}"#,
        "x".repeat(200)
    );
    set.ingest(1, 2, initial.as_bytes()).unwrap();
    set.ingest(1, 3, br#"{"id":3,"type":"result","success":true}"#).unwrap();
    set.ingest(1, 4, br#"{"id":3,"type":"event","event":{"a":{"sensor.other":{"s":"ok"}}}}"#).unwrap();
    assert!(set.get("media_player.room").unwrap().unwrap().ready());
    assert!(set.get("sensor.other").unwrap().unwrap().ready());

    FAIL_SIZE.with(|size| size.set(Some(96)));
    let result =
        set.ingest(1, 5, br#"{"id":2,"type":"event","event":{"c":{"media_player.room":{"+":{"s":"paused"}}}}}"#);
    let triggered = FAIL_SIZE.with(|size| size.replace(None).is_none());
    assert!(triggered, "the projected 96-byte media title allocation was not reached");
    assert_eq!(result, Err(Error::NoMemory));
    assert!(matches!(set.get("media_player.room"), Err(Error::Desynchronized)));
    assert!(matches!(set.get("sensor.other"), Err(Error::Desynchronized)));
    assert_eq!(set.ingest(1, 6, b"{}"), Err(Error::Desynchronized));
}
