use super::*;
use alloc::{
    format,
    string::{String, ToString},
};

struct Requests {
    next: u64,
    count: usize,
    lose_reply: bool,
    busy: bool,
}

impl Transport for Requests {
    type Error = &'static str;

    fn exchange(&mut self, request: &[u8], output: &mut [u8]) -> Result<usize, Self::Error> {
        assert!(ha_subscriptions::decode(request).is_some());
        self.count += 1;
        if self.lose_reply {
            return Err("reply lost");
        }
        if self.busy {
            return Ok(crate::document_wire::encode_response(output, request[1], -35, &[]).unwrap());
        }
        let id = self.next;
        self.next += 1;
        Ok(crate::document_wire::encode_response(output, request[1], 0, &id.to_le_bytes()).unwrap())
    }
}

#[test]
fn reconciliation_waits_for_ordered_unsubscribe_before_replacing_entities() {
    let mut set = EntitySet::new(1).unwrap();
    let mut requests = Requests { next: 2, count: 0, lose_reply: false, busy: false };
    let light = [String::from("light.room")];
    let sensor = [String::from("sensor.room")];
    assert_eq!(set.reconcile(&mut requests, &light).unwrap(), Reconcile::Queued);
    assert_eq!(set.reconcile(&mut requests, &sensor).unwrap(), Reconcile::Waiting);
    set.ingest(1, 1, br#"{"id":2,"type":"result","success":true}"#).unwrap();
    set.ingest(1, 2, br#"{"id":2,"type":"event","event":{"a":{"light.room":{"s":"on"}}}}"#).unwrap();
    assert_eq!(set.reconcile(&mut requests, &sensor).unwrap(), Reconcile::Queued);
    assert_eq!(set.reconcile(&mut requests, &light).unwrap(), Reconcile::Waiting);
    assert_eq!(set.reconcile(&mut requests, &sensor).unwrap(), Reconcile::Waiting);
    assert_eq!(requests.count, 2);
    set.ingest(1, 3, br#"{"id":3,"type":"result","success":true}"#).unwrap();
    assert_eq!(set.reconcile(&mut requests, &sensor).unwrap(), Reconcile::Queued);
    assert_eq!(set.reconcile(&mut requests, &sensor).unwrap(), Reconcile::Waiting);
    set.ingest(1, 4, br#"{"id":4,"type":"result","success":true}"#).unwrap();
    set.ingest(1, 5, br#"{"id":4,"type":"event","event":{"a":{"sensor.room":{"s":"23"}}}}"#).unwrap();
    assert_eq!(set.reconcile(&mut requests, &sensor).unwrap(), Reconcile::Ready);
    assert_eq!(set.get("sensor.room").unwrap().unwrap().state().unwrap().state, "23");
}

#[test]
fn initial_entity_events_accept_home_assistant_metadata() {
    for event in [
        &br#"{"id":2,"type":"event","event":{"a":{"sensor.room":{"s":"23","a":{"unit_of_measurement":"C"},"lc":1700000000.5,"lu":1700000001.0,"c":"context-id"}}}}"#[..],
        br#"{"id":2,"type":"event","event":{"a":{"sensor.room":{"s":"23","lc":1700000000.5,"c":{"id":"context-id","parent_id":null,"user_id":null}}}}}"#,
    ] {
        let mut set = EntitySet::new(1).unwrap();
        set.add(2, "sensor.room").unwrap();
        set.ingest(1, 1, br#"{"id":2,"type":"result","success":true,"result":null}"#).unwrap();
        assert_eq!(set.ingest(1, 2, event), Ok(true));
        assert_eq!(set.get("sensor.room").unwrap().unwrap().state().unwrap().state, "23");
        assert_eq!(set.ingest(1, 3, br#"{"id":2,"type":"event","event":{"c":{"sensor.room":{"+":{"s":"24","lc":1700000002.0,"c":"next-context"}}}}}"#), Ok(true));
        assert_eq!(set.get("sensor.room").unwrap().unwrap().state().unwrap().state, "24");
    }
}

#[test]
fn simple_results_match_full_parsing_with_duplicates_and_escapes() {
    for message in [
        r#"{"id":2,"type":"res\u0075lt","success":true}"#,
        r#"{"id":1,"\u0069d":2,"type":"pong","type":"result","success":false,"success":true}"#,
        r#"{"id":2,"type":"result","success":true,"success":false}"#,
        r#"{"id":2,"type":"result","result":null,"success":true}"#,
        r#"{"id":2,"type":"result","success":true,"success":null}"#,
    ] {
        let fallback = format!(r#"{}, "extra":null}}"#, &message[..message.len() - 1]);
        let mut simple = EntitySet::new(1).unwrap();
        let mut full = EntitySet::new(1).unwrap();
        simple.add(2, "sensor.room").unwrap();
        full.add(2, "sensor.room").unwrap();
        assert_eq!(simple.ingest(1, 1, message.as_bytes()), full.ingest(1, 1, fallback.as_bytes()));
        assert_eq!(
            simple.ingest(1, 2, br#"{"id":2,"type":"event","event":{"a":{"sensor.room":{"s":"ok"}}}}"#),
            full.ingest(1, 2, br#"{"id":2,"type":"event","event":{"a":{"sensor.room":{"s":"ok"}}}}"#),
        );
    }

    for success in [true, false] {
        let message = format!(r#"{{"id":3,"type":"result","success":{success}}}"#);
        let fallback = format!(r#"{}, "extra":null}}"#, &message[..message.len() - 1]);
        let mut simple = EntitySet::new(1).unwrap();
        let mut full = EntitySet::new(1).unwrap();
        for set in [&mut simple, &mut full] {
            set.add(2, "sensor.room").unwrap();
            set.ingest(1, 1, br#"{"id":2,"type":"result","success":true}"#).unwrap();
            set.ingest(1, 2, br#"{"id":2,"type":"event","event":{"a":{"sensor.room":{"s":"ok"}}}}"#).unwrap();
            set.track_unsubscribe(2, 3).unwrap();
        }
        assert_eq!(simple.ingest(1, 3, message.as_bytes()), full.ingest(1, 3, fallback.as_bytes()));
        assert_eq!(simple.get("sensor.room").map(|entry| entry.is_some()), full.get("sensor.room").map(|entry| entry.is_some()));
    }
}

#[test]
fn minimal_initial_events_match_the_full_parser_or_fall_back() {
    for event in [
        &br#"{"id":2,"type":"event","event":{"a":{"sensor.room":{"s":"on"}}}}"#[..],
        br#" { "i\u0064" : 2 , "type" : "event" , "event" : { "a" : { "sensor.room" : { "s" : "snowman \u2603 \ud83d\ude00" } } } } "#,
        br#"{"id":2,"type":"event","event":{"a":{"sensor.\u0072oom":{"s":"line\nbreak \"quoted\""}}}}"#,
        br#"{"type":"event","id":2,"event":{"a":{"sensor.room":{"s":"reordered"}}}}"#,
        br#"{"id":2,"type":"event","event":{"a":{"sensor.room":{"s":"on","a":{"brightness":10}}}}}"#,
        br#"{"id":2,"type":"event","event":{"a":{"sensor.room":{"s":"first","s":"last"}}}}"#,
    ] {
        let event_text = core::str::from_utf8(event).unwrap();
        let end = event_text.rfind('}').unwrap();
        let fallback = format!("{},\"ignored\":null{}", &event_text[..end], &event_text[end..]);
        let mut fast = EntitySet::new(1).unwrap();
        let mut full = EntitySet::new(1).unwrap();
        for set in [&mut fast, &mut full] {
            set.add(2, "sensor.room").unwrap();
            set.ingest(1, 1, br#"{"id":2,"type":"result","success":true}"#).unwrap();
        }

        assert_eq!(
            fast.ingest(1, 2, event),
            full.ingest(1, 2, fallback.as_bytes()),
            "event: {event_text}; fallback: {fallback}",
        );
        assert_eq!(
            fast.get("sensor.room").unwrap().unwrap().state(),
            full.get("sensor.room").unwrap().unwrap().state(),
        );
        let change = br#"{"id":2,"type":"event","event":{"c":{"sensor.room":{"+":{"s":"updated"}}}}}"#;
        assert_eq!(fast.ingest(1, 3, change), full.ingest(1, 3, change));
        assert_eq!(
            fast.get("sensor.room").unwrap().unwrap().state(),
            full.get("sensor.room").unwrap().unwrap().state(),
        );
    }

    for malformed in [
        &br#"{"id":2,"type":"event","event":{"a":{"sensor.room":{"s":"bad\q"}}}}"#[..],
        br#"{"id":2,"type":"event","event":{"a":{"sensor.room":{"s":"unterminated}}}}"#,
    ] {
        let mut set = EntitySet::new(1).unwrap();
        set.add(2, "sensor.room").unwrap();
        set.ingest(1, 1, br#"{"id":2,"type":"result","success":true}"#).unwrap();
        assert_eq!(set.ingest(1, 2, malformed), Err(Error::Invalid));
        assert!(matches!(set.get("sensor.room"), Err(Error::Desynchronized)));
    }
}

#[test]
fn reconciliation_validates_targets_before_queueing_and_retries_busy() {
    let mut set = EntitySet::new(1).unwrap();
    let mut requests = Requests { next: 2, count: 0, lose_reply: false, busy: true };
    let light = [String::from("light.room")];
    let duplicate = [String::from("light.room"), String::from("light.room")];
    assert!(matches!(set.reconcile(&mut requests, &duplicate), Err(QueueError::Cache(Error::Invalid))));
    assert!(matches!(set.reconcile(&mut requests, &[String::from("invalid")]), Err(QueueError::Cache(Error::Invalid))));
    assert_eq!(requests.count, 0);
    assert!(matches!(
        set.reconcile(&mut requests, &light),
        Err(QueueError::Request(ha_subscriptions::ClientError::Remote(-35)))
    ));
    requests.busy = false;
    assert_eq!(set.reconcile(&mut requests, &light).unwrap(), Reconcile::Queued);
}

#[test]
fn queue_helpers_keep_subscriptions_until_confirmed() {
    let mut set = EntitySet::new(1).unwrap();
    let mut requests = Requests { next: 2, count: 0, lose_reply: false, busy: false };
    assert_eq!(set.subscribe(&mut requests, "light.room").unwrap(), 2);
    assert!(matches!(set.subscribe(&mut requests, "light.room"), Err(QueueError::Cache(Error::Invalid))));
    assert_eq!(requests.count, 1);
    set.ingest(1, 1, br#"{"id":2,"type":"result","success":true}"#).unwrap();
    set.ingest(1, 2, br#"{"id":2,"type":"event","event":{"a":{"light.room":{"s":"on"}}}}"#).unwrap();
    assert_eq!(set.unsubscribe(&mut requests, 2).unwrap(), 3);
    assert!(matches!(set.unsubscribe(&mut requests, 2), Err(QueueError::Cache(Error::Invalid))));
    assert_eq!(requests.count, 2);
    assert!(set.get("light.room").unwrap().unwrap().ready());
    set.ingest(1, 3, br#"{"id":3,"type":"result","success":true}"#).unwrap();
    assert!(set.get("light.room").unwrap().is_none());
}

#[test]
fn uncertain_queue_reply_or_colliding_id_invalidates_the_set() {
    let mut requests = Requests { next: 2, count: 0, lose_reply: false, busy: false };
    let mut set = EntitySet::new(1).unwrap();
    set.subscribe(&mut requests, "light.room").unwrap();
    requests.lose_reply = true;
    assert!(matches!(
        set.unsubscribe(&mut requests, 2),
        Err(QueueError::Request(ha_subscriptions::ClientError::Transport("reply lost")))
    ));
    assert!(matches!(set.get("light.room"), Err(Error::Desynchronized)));

    let mut set = EntitySet::new(1).unwrap();
    requests.lose_reply = false;
    requests.next = 2;
    set.subscribe(&mut requests, "light.room").unwrap();
    requests.next = 2;
    assert!(matches!(set.subscribe(&mut requests, "sensor.other"), Err(QueueError::Cache(Error::Invalid))));
    assert!(matches!(set.get("light.room"), Err(Error::Desynchronized)));
}

#[test]
fn surviving_remote_subscription_invalidates_local_cache() {
    struct Existing;
    impl crate::document_client::Transport for Existing {
        type Error = core::convert::Infallible;
        fn exchange(&mut self, request: &[u8], response: &mut [u8]) -> Result<usize, Self::Error> {
            assert_eq!(request[1], ha_subscriptions::SUBSCRIBE_FRESH);
            Ok(crate::document_wire::encode_response(response, request[1], -33, &[]).unwrap())
        }
    }

    let mut set = EntitySet::new(1).unwrap();
    assert!(matches!(
        set.subscribe(&mut Existing, "light.room"),
        Err(QueueError::Request(ha_subscriptions::ClientError::Remote(-33)))
    ));
    assert!(matches!(set.get("light.room"), Err(Error::Desynchronized)));
}

#[test]
fn service_backpressure_can_be_retried_without_losing_cached_state() {
    let mut set = EntitySet::new(1).unwrap();
    let mut requests = Requests { next: 2, count: 0, lose_reply: false, busy: false };
    set.subscribe(&mut requests, "light.room").unwrap();
    set.ingest(1, 1, br#"{"id":2,"type":"result","success":true}"#).unwrap();
    set.ingest(1, 2, br#"{"id":2,"type":"event","event":{"a":{"light.room":{"s":"on"}}}}"#).unwrap();
    requests.busy = true;
    assert!(matches!(
        set.subscribe(&mut requests, "sensor.other"),
        Err(QueueError::Request(ha_subscriptions::ClientError::Remote(-35)))
    ));
    assert!(matches!(
        set.unsubscribe(&mut requests, 2),
        Err(QueueError::Request(ha_subscriptions::ClientError::Remote(-35)))
    ));
    assert_eq!(set.get("light.room").unwrap().unwrap().state().unwrap().state, "on");
    requests.busy = false;
    assert_eq!(set.unsubscribe(&mut requests, 2).unwrap(), 3);
    set.ingest(1, 3, br#"{"id":3,"type":"result","success":true}"#).unwrap();
    assert!(set.get("light.room").unwrap().is_none());
}

#[test]
fn interleaved_messages_update_only_their_own_entity() {
    let mut set = EntitySet::new(4).unwrap();
    set.add(9, "light.room").unwrap();
    set.add(10, "sensor.temp").unwrap();
    assert_eq!(set.ingest(4, 20, br#"{"id":9,"type":"result","success":true}"#), Ok(false));
    assert_eq!(set.ingest(4, 21, br#"{"id":10,"type":"result","success":true}"#), Ok(false));
    assert_eq!(set.ingest(4, 22, br#"{"id":9,"type":"event","event":{"a":{"light.room":{"s":"on"}}}}"#), Ok(true));
    assert_eq!(set.ingest(4, 23, br#"{"type":"event","id":1,"event":{}}"#), Ok(false));
    assert_eq!(set.ingest(4, 24, br#"{"id":10,"type":"event","event":{"a":{"sensor.temp":{"s":"21"}}}}"#), Ok(true));
    assert_eq!(set.get("light.room").unwrap().unwrap().state().unwrap().state, "on");
    assert_eq!(set.get("sensor.temp").unwrap().unwrap().state().unwrap().state, "21");
    let diff = br#"{"id":9,"type":"event","event":{"c":{"light.room":{"+":{"s":"off"}}}}}"#;
    assert_eq!(set.ingest(4, 25, diff), Ok(true));
    assert_eq!(set.ingest(4, 25, diff), Ok(false));
    assert_eq!(set.get("light.room").unwrap().unwrap().state().unwrap().state, "off");
    assert_eq!(set.get("sensor.temp").unwrap().unwrap().state().unwrap().state, "21");
}

#[test]
fn rejection_gap_or_epoch_change_discards_the_whole_set() {
    for (epoch, id, message, error) in [
        (4, 4, &br#"{"id":10,"type":"result","success":false}"#[..], Error::Rejected),
        (4, 5, &br#"{"type":"pong"}"#[..], Error::OutOfOrder),
        (5, 4, &br#"{"type":"pong"}"#[..], Error::StaleEpoch),
    ] {
        let mut set = EntitySet::new(4).unwrap();
        set.add(9, "light.room").unwrap();
        set.add(10, "sensor.temp").unwrap();
        set.ingest(4, 1, br#"{"id":9,"type":"result","success":true}"#).unwrap();
        set.ingest(4, 2, br#"{"id":9,"type":"event","event":{"a":{"light.room":{"s":"on"}}}}"#).unwrap();
        set.ingest(4, 3, br#"{"type":"pong"}"#).unwrap();
        assert_eq!(set.ingest(epoch, id, message), Err(error));
        assert!(matches!(set.get("light.room"), Err(Error::Desynchronized)));
        assert_eq!(set.add(11, "sensor.other"), Err(Error::Desynchronized));
    }
}

#[test]
fn registration_is_bounded_unique_and_can_follow_inbox_messages() {
    let mut set = EntitySet::new(4).unwrap();
    set.ingest(4, 50, br#"{"type":"pong"}"#).unwrap();
    set.add(2, "light.room").unwrap();
    assert_eq!(set.add(2, "light.other"), Err(Error::Invalid));
    assert_eq!(set.add(3, "light.room"), Err(Error::Invalid));
    set.ingest(4, 51, br#"{"id":2,"type":"result","success":true}"#).unwrap();
    set.ingest(4, 52, br#"{"id":2,"type":"event","event":{"a":{}}}"#).unwrap();
    assert!(set.get("light.room").unwrap().unwrap().ready());
    for index in 1..MAX_SUBSCRIPTIONS {
        set.add(index as u64 + 2, &format!("sensor.s{index}")).unwrap();
    }

    assert_eq!(set.add(1000, "sensor.extra"), Err(Error::TooLarge));
}

#[test]
fn confirmed_removal_preserves_other_entities_and_allows_a_fresh_subscription() {
    let mut set = EntitySet::new(1).unwrap();
    set.add(2, "light.room").unwrap();
    set.add(3, "sensor.temp").unwrap();
    set.ingest(1, 1, br#"{"id":2,"type":"result","success":true}"#).unwrap();
    set.ingest(1, 2, br#"{"id":3,"type":"result","success":true}"#).unwrap();
    set.ingest(1, 3, br#"{"id":3,"type":"event","event":{"a":{"sensor.temp":{"s":"21"}}}}"#).unwrap();
    set.track_unsubscribe(2, 4).unwrap();
    set.ingest(1, 4, br#"{"id":4,"type":"result","success":true}"#).unwrap();
    assert_eq!(set.track_unsubscribe(2, 6), Err(Error::Invalid));
    assert!(set.get("light.room").unwrap().is_none());
    assert_eq!(set.get("sensor.temp").unwrap().unwrap().state().unwrap().state, "21");
    set.add(5, "light.room").unwrap();
    set.ingest(1, 5, br#"{"id":5,"type":"result","success":true}"#).unwrap();
    set.ingest(1, 6, br#"{"id":5,"type":"event","event":{"a":{"light.room":{"s":"off"}}}}"#).unwrap();
    assert_eq!(set.get("light.room").unwrap().unwrap().state().unwrap().state, "off");
}

#[test]
fn aggregate_cache_limit_invalidates_instead_of_retaining_partial_updates() {
    let mut set = EntitySet::new(1).unwrap();
    for (index, id) in (2..=5).enumerate() {
        let entity = format!("sensor.e{index}");
        set.add(id, &entity).unwrap();
        let result = format!(r#"{{"id":{id},"type":"result","success":true}}"#);
        set.ingest(1, (index * 2 + 1) as u32, result.as_bytes()).unwrap();
        let event = format!(
            r#"{{"id":{id},"type":"event","event":{{"a":{{"{entity}":{{"s":"on","a":{{"data":"{}"}}}}}}}}}}"#,
            "x".repeat(17_000),
        );
        let outcome = set.ingest(1, (index * 2 + 2) as u32, event.as_bytes());
        if id < 5 {
            assert_eq!(outcome, Ok(true));
        } else {
            assert_eq!(outcome, Err(Error::TooLarge));
        }
    }
    assert!(matches!(set.get("sensor.e0"), Err(Error::Desynchronized)));
}

#[test]
fn removed_entity_releases_aggregate_cache_budget() {
    let mut set = EntitySet::new(1).unwrap();
    let mut message_id = 0;
    for (index, id) in (2..=4).enumerate() {
        let entity = format!("sensor.e{index}");
        set.add(id, &entity).unwrap();
        let result = format!(r#"{{"id":{id},"type":"result","success":true}}"#);
        message_id += 1;
        set.ingest(1, message_id, result.as_bytes()).unwrap();
        let event = format!(
            r#"{{"id":{id},"type":"event","event":{{"a":{{"{entity}":{{"s":"on","a":{{"data":"{}"}}}}}}}}}}"#,
            "x".repeat(22_000),
        );
        if index == 2 {
            set.track_unsubscribe(2, 10).unwrap();
            message_id += 1;
            set.ingest(1, message_id, br#"{"id":10,"type":"result","success":true}"#).unwrap();
        }
        message_id += 1;
        assert_eq!(set.ingest(1, message_id, event.as_bytes()), Ok(true));
    }
    assert!(set.get("sensor.e0").unwrap().is_none());
    assert!(set.get("sensor.e2").unwrap().unwrap().ready());
}

#[test]
fn aggregate_limit_accepts_exact_size_and_rejects_growth() {
    let mut set = EntitySet::new(1).unwrap();
    for (index, id) in (2..=4).enumerate() {
        let entity = format!("sensor.e{index}");
        set.add(id, &entity).unwrap();
        let result = format!(r#"{{"id":{id},"type":"result","success":true}}"#);
        set.ingest(1, (index * 2 + 1) as u32, result.as_bytes()).unwrap();
        let size = if index < 2 {
            30_000
        } else {
            let used: usize = set.entries.iter().map(EntitySubscription::raw_bytes).sum();
            let empty = serde_json::json!({
                "entity_id": entity, "state": "on", "attributes": {"data": ""}
            })
            .to_string()
            .len();
            MAX_CACHED_JSON_BYTES - used - empty
        };
        let event = format!(
            r#"{{"id":{id},"type":"event","event":{{"a":{{"{entity}":{{"s":"on","a":{{"data":"{}"}}}}}}}}}}"#,
            "x".repeat(size),
        );
        assert_eq!(set.ingest(1, (index * 2 + 2) as u32, event.as_bytes()), Ok(true));
        if index == 2 {
            assert_eq!(set.entries.iter().map(EntitySubscription::raw_bytes).sum::<usize>(), MAX_CACHED_JSON_BYTES);
            let growth = format!(
                r#"{{"id":4,"type":"event","event":{{"c":{{"sensor.e2":{{"+":{{"a":{{"data":"{}"}}}}}}}}}}}}"#,
                "x".repeat(size + 1),
            );
            assert_eq!(set.ingest(1, 7, growth.as_bytes()), Err(Error::TooLarge));
            assert!(matches!(set.get("sensor.e2"), Err(Error::Desynchronized)));
        }
    }
}

#[test]
fn aggregate_structure_limit_accepts_exact_boundary_and_rejects_growth() {
    use crate::ha_entity_complexity::{MAX_JSON_STRUCTURE, value_structure};

    let mut set = EntitySet::new(1).unwrap();
    set.add(2, "sensor.e0").unwrap();
    set.add(3, "sensor.e1").unwrap();
    set.ingest(1, 1, br#"{"id":2,"type":"result","success":true}"#).unwrap();
    set.ingest(1, 2, br#"{"id":3,"type":"result","success":true}"#).unwrap();
    let first = format!(
        r#"{{"id":2,"type":"event","event":{{"a":{{"sensor.e0":{{"s":"1","a":{{"data":[{}0]}}}}}}}}}}"#,
        "0,".repeat(999)
    );
    set.ingest(1, 3, first.as_bytes()).unwrap();
    let used = set.entries[0].raw_structure();
    let empty = serde_json::json!({"entity_id":"sensor.e1","state":"1","attributes":{"data":[]}});
    let overhead = value_structure(&empty).unwrap();
    let count = MAX_JSON_STRUCTURE - used - overhead + 1;
    let second = format!(
        r#"{{"id":3,"type":"event","event":{{"a":{{"sensor.e1":{{"s":"1","a":{{"data":[{}0]}}}}}}}}}}"#,
        "0,".repeat(count - 1)
    );
    set.ingest(1, 4, second.as_bytes()).unwrap();
    assert_eq!(set.entries.iter().map(EntitySubscription::raw_structure).sum::<usize>(), MAX_JSON_STRUCTURE);
    let growth = format!(
        r#"{{"id":3,"type":"event","event":{{"c":{{"sensor.e1":{{"+":{{"a":{{"data":[{}0]}}}}}}}}}}}}"#,
        "0,".repeat(count)
    );
    assert_eq!(set.ingest(1, 5, growth.as_bytes()), Err(Error::TooLarge));
    assert!(matches!(set.get("sensor.e0"), Err(Error::Desynchronized)));
}

#[test]
fn full_hourly_forecast_remains_supported_under_structure_limit() {
    let hours: alloc::vec::Vec<_> = (0..48)
        .map(|index| serde_json::json!({"dt": 1800000000i64 + index * 3600, "temp": 5.0, "extra": "x".repeat(200)}))
        .collect();
    let event = serde_json::json!({
        "id": 2, "type": "event",
        "event": {"a": {"sensor.owm_onecall_hourly": {"s": "ok", "a": {"hourly": hours}}}}
    })
    .to_string();
    let mut set = EntitySet::new(1).unwrap();
    set.add(2, "sensor.owm_onecall_hourly").unwrap();
    set.ingest(1, 1, br#"{"id":2,"type":"result","success":true}"#).unwrap();
    set.ingest(1, 2, event.as_bytes()).unwrap();
    assert!(matches!(
        set.get("sensor.owm_onecall_hourly").unwrap().unwrap().state().unwrap().detail.as_ref(),
        Some(crate::ha::EntityDetail::HourlyForecast(hours)) if hours.len() == 48
    ));
}

#[test]
fn realistic_hourly_and_daily_forecasts_fit_together() {
    let hours: alloc::vec::Vec<_> = (0..48).map(|index| serde_json::json!({
        "dt": 1800000000i64 + index * 3600, "temp": 12.5, "feels_like": 11.0,
        "pressure": 1012, "humidity": 82, "dew_point": 8.3, "uvi": 0.1,
        "clouds": 64, "visibility": 10000, "wind_speed": 2.1, "wind_deg": 185,
        "wind_gust": 3.5, "weather": [{"id": 804, "main": "Clouds",
            "description": "overcast clouds", "icon": "04d"}],
        "pop": 0.15, "rain": {"1h": 0.25}
    })).collect();
    let days: alloc::vec::Vec<_> = (0..8).map(|index| serde_json::json!({
        "dt": 1800000000i64 + index * 86400,
        "temp": {"min": 2.0, "max": 12.0},
        "weather": [{"icon": "04d"}], "pop": 0.2
    })).collect();
    let daily = serde_json::json!({"id": 2, "type": "event", "event": {
        "a": {"sensor.owm_onecall_daily": {"s": "ok", "a": {"daily": days}}}
    }}).to_string();
    let hourly = serde_json::json!({"id": 3, "type": "event", "event": {
        "a": {"sensor.owm_onecall_hourly": {"s": "ok", "a": {"hourly": hours}}}
    }}).to_string();
    assert!(hourly.len() > 13_000 && hourly.len() < MAX_MESSAGE_BYTES);
    let mut set = EntitySet::new(1).unwrap();
    set.add(2, "sensor.owm_onecall_daily").unwrap();
    set.add(3, "sensor.owm_onecall_hourly").unwrap();
    set.ingest(1, 1, br#"{"id":2,"type":"result","success":true}"#).unwrap();
    set.ingest(1, 2, br#"{"id":3,"type":"result","success":true}"#).unwrap();
    set.ingest(1, 3, daily.as_bytes()).unwrap();
    assert_eq!(set.ingest(1, 4, hourly.as_bytes()), Ok(true));
    assert!(matches!(
        set.get("sensor.owm_onecall_hourly").unwrap().unwrap().state().unwrap().detail.as_ref(),
        Some(crate::ha::EntityDetail::HourlyForecast(hours)) if hours.len() == 48
    ));
}

#[test]
fn tracked_unsubscribe_removes_only_after_ordered_success() {
    let mut set = EntitySet::new(1).unwrap();
    set.add(2, "light.room").unwrap();
    set.ingest(1, 1, br#"{"id":2,"type":"result","success":true}"#).unwrap();
    set.ingest(1, 2, br#"{"id":2,"type":"event","event":{"a":{"light.room":{"s":"on"}}}}"#).unwrap();
    set.track_unsubscribe(2, 3).unwrap();
    assert_eq!(set.add(3, "sensor.other"), Err(Error::Invalid));
    assert_eq!(set.track_unsubscribe(2, 4), Err(Error::Invalid));
    assert_eq!(set.ingest(1, 3, br#"{"type":"pong"}"#), Ok(false));
    assert!(set.get("light.room").unwrap().unwrap().ready());
    assert_eq!(set.ingest(1, 4, br#"{"id":3,"type":"result","success":true}"#), Ok(true));
    assert!(set.get("light.room").unwrap().is_none());
    set.add(4, "light.room").unwrap();
}

#[test]
fn failed_or_malformed_unsubscribe_discards_all_cached_state() {
    for (reply, expected) in [
        (&br#"{"id":3,"type":"result","success":false}"#[..], Error::Rejected),
        (&br#"{"id":3,"type":"result"}"#[..], Error::Invalid),
        (&br#"{"id":3,"type":"event"}"#[..], Error::Invalid),
    ] {
        let mut set = EntitySet::new(1).unwrap();
        set.add(2, "light.room").unwrap();
        set.track_unsubscribe(2, 3).unwrap();
        assert_eq!(set.ingest(1, 1, reply), Err(expected));
        assert!(matches!(set.get("light.room"), Err(Error::Desynchronized)));
    }
}
