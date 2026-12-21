use super::*;
use crate::ha_entity_driver::{EntityDriver, Error as DriverError};
use crate::{
    ha_entity_set::Reconcile,
    ha_events::{ACK, Inbox, READ},
    ha_subscriptions,
};
use alloc::{format, string::String};
use core::cell::Cell;

struct Loopback {
    inbox: Inbox,
    change_epoch_on_read: bool,
    lose_ack_reply: bool,
    chunks: usize,
    connection: Connection,
    next_request: u64,
}

impl Loopback {
    fn new() -> Self {
        let mut inbox = Inbox::default();
        inbox.clear().unwrap();
        Self {
            inbox,
            change_epoch_on_read: false,
            lose_ack_reply: false,
            chunks: 0,
            connection: Connection::Ready,
            next_request: 2,
        }
    }

    fn push(&mut self, data: &[u8]) {
        self.inbox.push(data.into()).unwrap();
    }
}

impl Transport for Loopback {
    type Error = &'static str;

    fn exchange(&mut self, request: &[u8], output: &mut [u8]) -> Result<usize, Self::Error> {
        let op = request[1];
        if matches!(op, ha_subscriptions::SUBSCRIBE | ha_subscriptions::SUBSCRIBE_FRESH | ha_subscriptions::UNSUBSCRIBE)
        {
            assert!(ha_subscriptions::decode(request).is_some());
            let id = self.next_request;
            self.next_request += 1;
            return Ok(crate::document_wire::encode_response(output, op, 0, &id.to_le_bytes()).unwrap());
        }
        let size = self.inbox.dispatch(Some(1), 1, self.connection, request, output).unwrap();
        if op == READ {
            self.chunks += 1;
            if self.change_epoch_on_read {
                self.change_epoch_on_read = false;
                self.inbox.clear().unwrap();
            }
        }
        if op == ACK && self.lose_ack_reply {
            return Err("lost acknowledgement");
        }
        Ok(size)
    }
}

struct Busy;
impl Transport for Busy {
    type Error = &'static str;
    fn exchange(&mut self, request: &[u8], output: &mut [u8]) -> Result<usize, Self::Error> {
        Ok(crate::document_wire::encode_response(output, request[1], -35, &[]).unwrap())
    }
}

#[test]
fn reconciliation_and_inbox_preserve_order_across_folder_change() {
    let mut transport = Loopback::new();
    let mut set = EntitySet::new(1).unwrap();
    let light = [String::from("light.room")];
    let sensor = [String::from("sensor.room")];
    assert_eq!(set.reconcile(&mut transport, &light).unwrap(), Reconcile::Queued);
    transport.push(br#"{"id":2,"type":"result","success":true}"#);
    poll(&mut set, &mut transport).unwrap();
    transport.push(br#"{"id":2,"type":"event","event":{"a":{"light.room":{"s":"on"}}}}"#);
    poll(&mut set, &mut transport).unwrap();
    assert_eq!(set.reconcile(&mut transport, &sensor).unwrap(), Reconcile::Queued);
    assert_eq!(set.reconcile(&mut transport, &sensor).unwrap(), Reconcile::Waiting);
    transport.push(br#"{"id":3,"type":"result","success":true}"#);
    poll(&mut set, &mut transport).unwrap();
    assert_eq!(set.reconcile(&mut transport, &sensor).unwrap(), Reconcile::Queued);
    transport.push(br#"{"id":4,"type":"result","success":true}"#);
    poll(&mut set, &mut transport).unwrap();
    transport.push(br#"{"id":4,"type":"event","event":{"a":{"sensor.room":{"s":"23"}}}}"#);
    poll(&mut set, &mut transport).unwrap();
    assert_eq!(set.reconcile(&mut transport, &sensor).unwrap(), Reconcile::Ready);
    assert_eq!(set.get("sensor.room").unwrap().unwrap().state().unwrap().state, "23");
    assert!(transport.inbox.is_empty());
}

#[test]
fn large_unrelated_result_is_delivered_unchanged_and_preserves_entity_order() {
    let mut transport = Loopback::new();
    let mut set = EntitySet::new(1).unwrap();
    set.add(2, "sensor.room").unwrap();
    let values = "0,".repeat(11_999) + "0";
    let message = format!(r#"{{"id":99,"type":"result","success":true,"result":[{values}]}}"#);
    transport.push(message.as_bytes());
    let outcome = poll(&mut set, &mut transport).unwrap();
    assert!(!outcome.changed);
    assert_eq!(outcome.message.unwrap().data, message.as_bytes());
    transport.push(br#"{"id":2,"type":"result","success":true}"#);
    poll(&mut set, &mut transport).unwrap();
    transport.push(br#"{"id":2,"type":"event","event":{"a":{"sensor.room":{"s":"23"}}}}"#);
    poll(&mut set, &mut transport).unwrap();
    assert_eq!(set.get("sensor.room").unwrap().unwrap().state().unwrap().state, "23");
}

#[test]
fn excessive_matching_message_is_not_acknowledged() {
    let mut transport = Loopback::new();
    let mut set = EntitySet::new(1).unwrap();
    set.add(2, "sensor.room").unwrap();
    transport.push(br#"{"id":2,"type":"result","success":true}"#);
    poll(&mut set, &mut transport).unwrap();
    let values = "0,".repeat(crate::ha_entity_complexity::MAX_JSON_STRUCTURE) + "0";
    let message =
        format!(r#"{{"id":2,"type":"event","event":{{"a":{{"sensor.room":{{"s":"1","a":{{"data":[{values}]}}}}}}}}}}"#);
    transport.push(message.as_bytes());
    assert!(matches!(poll(&mut set, &mut transport), Err(Error::Cache(ha_entities::Error::TooLarge))));
    assert!(!transport.inbox.is_empty());
    assert!(matches!(set.get("sensor.room"), Err(ha_entities::Error::Desynchronized)));
}

#[test]
fn malformed_unicode_in_unrelated_message_is_not_acknowledged() {
    let mut transport = Loopback::new();
    let mut set = EntitySet::new(1).unwrap();
    set.add(2, "sensor.room").unwrap();
    transport.push(br#"{"id":2,"type":"result","success":true}"#);
    poll(&mut set, &mut transport).unwrap();
    transport.push(br#"{"id":2,"type":"event","event":{"a":{"sensor.room":{"s":"23"}}}}"#);
    poll(&mut set, &mut transport).unwrap();

    transport.push(br#"{"id":99,"type":"result","result":{"ignored":"\ud800"}}"#);
    assert!(matches!(poll(&mut set, &mut transport), Err(Error::Cache(ha_entities::Error::Invalid))));
    assert!(!transport.inbox.is_empty());
    assert!(matches!(set.get("sensor.room"), Err(ha_entities::Error::Desynchronized)));
}

#[test]
fn driver_serializes_subscriptions_and_does_not_extend_initial_deadline() {
    let mut transport = Loopback::new();
    let mut driver = EntityDriver::new(1, 10).unwrap();
    let now = Cell::new(0);
    let mut clock = || now.get();
    let desired = [String::from("light.room"), String::from("sensor.room")];
    assert_eq!(driver.reconcile(&mut transport, &desired, &mut clock).unwrap(), Reconcile::Queued);
    assert_eq!(driver.reconcile(&mut transport, &desired, &mut clock).unwrap(), Reconcile::Waiting);
    assert!(matches!(
        driver.reconcile(&mut transport, &[String::from("invalid")], &mut clock),
        Err(DriverError::Cache(ha_entities::Error::Invalid))
    ));
    assert_eq!(transport.next_request, 3);
    now.set(8);
    transport.push(br#"{"type":"pong"}"#);
    assert!(driver.poll(&mut transport, &mut clock).unwrap().message.is_some());
    now.set(9);
    transport.push(br#"{"id":2,"type":"result","success":true}"#);
    driver.poll(&mut transport, &mut clock).unwrap();
    transport.push(br#"{"id":2,"type":"event","event":{"a":{"light.room":{"s":"on"}}}}"#);
    now.set(10);
    assert!(matches!(driver.poll(&mut transport, &mut clock), Err(DriverError::Timeout)));
    assert!(matches!(driver.get("light.room"), Err(ha_entities::Error::Desynchronized)));
    assert!(matches!(
        driver.reconcile(&mut transport, &desired, &mut clock),
        Err(DriverError::Cache(ha_entities::Error::Desynchronized))
    ));
    assert!(!transport.inbox.is_empty());
}

#[test]
fn driver_times_out_an_unconfirmed_unsubscribe() {
    let mut transport = Loopback::new();
    let mut driver = EntityDriver::new(1, 10).unwrap();
    let now = Cell::new(0);
    let mut clock = || now.get();
    let light = [String::from("light.room")];
    let sensor = [String::from("sensor.room")];
    driver.reconcile(&mut transport, &light, &mut clock).unwrap();
    transport.push(br#"{"id":2,"type":"result","success":true}"#);
    driver.poll(&mut transport, &mut clock).unwrap();
    transport.push(br#"{"id":2,"type":"event","event":{"a":{"light.room":{"s":"on"}}}}"#);
    driver.poll(&mut transport, &mut clock).unwrap();
    now.set(2);
    assert_eq!(driver.reconcile(&mut transport, &sensor, &mut clock).unwrap(), Reconcile::Queued);
    now.set(12);
    assert!(matches!(driver.reconcile(&mut transport, &sensor, &mut clock), Err(DriverError::Timeout)));
    assert_eq!(transport.next_request, 4);
    assert!(matches!(driver.get("light.room"), Err(ha_entities::Error::Desynchronized)));
}

#[test]
fn driver_preserves_messages_and_waits_for_each_ordered_transition() {
    let mut transport = Loopback::new();
    let mut driver = EntityDriver::new(1, 10).unwrap();
    let mut clock = || 0;
    let light = [String::from("light.room")];
    let sensor = [String::from("sensor.room")];
    assert_eq!(driver.reconcile(&mut transport, &light, &mut clock).unwrap(), Reconcile::Queued);
    transport.push(br#"{"id":2,"type":"result","success":true}"#);
    assert!(driver.poll(&mut transport, &mut clock).unwrap().message.is_some());
    assert_eq!(driver.reconcile(&mut transport, &sensor, &mut clock).unwrap(), Reconcile::Waiting);
    transport.push(br#"{"id":2,"type":"event","event":{"a":{"light.room":{"s":"on"}}}}"#);
    driver.poll(&mut transport, &mut clock).unwrap();
    assert_eq!(driver.reconcile(&mut transport, &sensor, &mut clock).unwrap(), Reconcile::Queued);
    assert_eq!(driver.reconcile(&mut transport, &light, &mut clock).unwrap(), Reconcile::Waiting);
    transport.push(br#"{"id":3,"type":"result","success":true}"#);
    assert!(driver.poll(&mut transport, &mut clock).unwrap().message.is_some());
    assert_eq!(driver.reconcile(&mut transport, &sensor, &mut clock).unwrap(), Reconcile::Queued);
    transport.push(br#"{"id":4,"type":"result","success":true}"#);
    driver.poll(&mut transport, &mut clock).unwrap();
    transport.push(br#"{"id":4,"type":"event","event":{"a":{"sensor.room":{"s":"23"}}}}"#);
    driver.poll(&mut transport, &mut clock).unwrap();
    assert_eq!(driver.reconcile(&mut transport, &sensor, &mut clock).unwrap(), Reconcile::Ready);
    assert_eq!(driver.get("sensor.room").unwrap().unwrap().state().unwrap().state, "23");
}

#[test]
fn driver_refresh_hides_old_state_and_requests_fresh_ids_without_waiting_for_initial_state() {
    for initial in [false, true] {
        let mut transport = Loopback::new();
        let mut driver = EntityDriver::new(1, 10).unwrap();
        let mut clock = || 0;
        let desired = [String::from("light.room")];
        driver.reconcile(&mut transport, &desired, &mut clock).unwrap();
        transport.push(br#"{"id":2,"type":"result","success":true}"#);
        driver.poll(&mut transport, &mut clock).unwrap();
        if initial {
            transport.push(br#"{"id":2,"type":"event","event":{"a":{"light.room":{"s":"on"}}}}"#);
            driver.poll(&mut transport, &mut clock).unwrap();
        }
        driver.refresh();
        assert!(driver.get("light.room").unwrap().is_none());
        assert_eq!(driver.reconcile(&mut transport, &desired, &mut clock).unwrap(), Reconcile::Queued);
        assert_eq!(transport.next_request, 4, "retire the accepted old subscription without awaiting its initial state");
        driver.refresh();
        assert_eq!(driver.reconcile(&mut transport, &desired, &mut clock).unwrap(), Reconcile::Waiting);
        transport.push(if initial {
            br#"{"id":2,"type":"event","event":{"c":{"light.room":{"+":{"s":"off"}}}}}"#
        } else {
            br#"{"id":2,"type":"event","event":{"a":{"light.room":{"s":"off"}}}}"#
        });
        assert!(!driver.poll(&mut transport, &mut clock).unwrap().changed);
        assert!(driver.get("light.room").unwrap().is_none());
        transport.push(br#"{"id":3,"type":"result","success":true}"#);
        assert!(!driver.poll(&mut transport, &mut clock).unwrap().changed);
        assert_eq!(driver.reconcile(&mut transport, &desired, &mut clock).unwrap(), Reconcile::Queued);
        assert_eq!(transport.next_request, 5, "a shared entity must receive a fresh subscription");
        transport.push(br#"{"id":4,"type":"result","success":true}"#);
        driver.poll(&mut transport, &mut clock).unwrap();
        transport.push(br#"{"id":2,"type":"event","event":{"c":{"light.room":{"+":{"s":"off"}}}}}"#);
        assert!(!driver.poll(&mut transport, &mut clock).unwrap().changed);
        assert!(driver.get("light.room").unwrap().unwrap().state().is_none());
        transport.push(br#"{"id":4,"type":"event","event":{"a":{"light.room":{"s":"on"}}}}"#);
        assert!(driver.poll(&mut transport, &mut clock).unwrap().changed);
        assert_eq!(driver.get("light.room").unwrap().unwrap().state().unwrap().state, "on");
    }
}

#[test]
fn driver_rejects_late_acknowledged_results_and_clock_regressions() {
    let mut transport = Loopback::new();
    let mut driver = EntityDriver::new(1, 10).unwrap();
    let desired = [String::from("light.room")];
    let mut clock = || 0;
    driver.reconcile(&mut transport, &desired, &mut clock).unwrap();
    transport.push(br#"{"id":2,"type":"result","success":true}"#);
    let samples = Cell::new(8);
    let mut late_clock = || {
        let value = samples.get();
        samples.set(10);
        value
    };
    assert!(matches!(driver.poll(&mut transport, &mut late_clock), Err(DriverError::Timeout)));
    assert!(transport.inbox.is_empty());
    assert!(matches!(driver.get("light.room"), Err(ha_entities::Error::Desynchronized)));

    let mut driver = EntityDriver::new(1, 10).unwrap();
    let samples = Cell::new(3);
    let mut backwards = || {
        let value = samples.get();
        samples.set(2);
        value
    };
    assert!(matches!(driver.reconcile(&mut transport, &desired, &mut backwards), Err(DriverError::Clock)));
    assert!(matches!(driver.get("light.room"), Err(ha_entities::Error::Desynchronized)));
}

#[test]
fn driver_bounds_backpressure_and_queued_operation_with_one_deadline() {
    let mut driver = EntityDriver::new(1, 10).unwrap();
    let now = Cell::new(0);
    let mut clock = || now.get();
    let desired = [String::from("light.room")];
    assert!(matches!(
        driver.reconcile(&mut Busy, &desired, &mut clock),
        Err(DriverError::Queue(crate::ha_entity_set::QueueError::Request(ha_subscriptions::ClientError::Remote(-35))))
    ));
    now.set(9);
    let mut transport = Loopback::new();
    assert_eq!(driver.reconcile(&mut transport, &desired, &mut clock).unwrap(), Reconcile::Queued);
    now.set(10);
    assert!(matches!(driver.poll(&mut transport, &mut clock), Err(DriverError::Timeout)));
    assert!(matches!(driver.get("light.room"), Err(ha_entities::Error::Desynchronized)));

    let mut driver = EntityDriver::new(1, 10).unwrap();
    now.set(0);
    assert!(matches!(
        driver.reconcile(&mut Busy, &desired, &mut clock),
        Err(DriverError::Queue(crate::ha_entity_set::QueueError::Request(ha_subscriptions::ClientError::Remote(-35))))
    ));
    now.set(9);
    transport.push(br#"{"type":"pong"}"#);
    driver.poll(&mut transport, &mut clock).unwrap();
    now.set(10);
    assert!(matches!(driver.reconcile(&mut Busy, &desired, &mut clock), Err(DriverError::Timeout)));
}

#[test]
fn driver_clears_backpressure_when_no_change_is_needed() {
    let mut driver = EntityDriver::new(1, 10).unwrap();
    let now = Cell::new(0);
    let mut clock = || now.get();
    let desired = [String::from("light.room")];
    assert!(matches!(
        driver.reconcile(&mut Busy, &desired, &mut clock),
        Err(DriverError::Queue(crate::ha_entity_set::QueueError::Request(ha_subscriptions::ClientError::Remote(-35))))
    ));
    now.set(9);
    let mut transport = Loopback::new();
    assert_eq!(driver.reconcile(&mut transport, &[], &mut clock).unwrap(), Reconcile::Ready);
    now.set(100);
    assert_eq!(driver.reconcile(&mut transport, &desired, &mut clock).unwrap(), Reconcile::Queued);
}

#[test]
fn reads_chunks_updates_state_and_acknowledges_in_order() {
    let mut transport = Loopback::new();
    let mut set = EntitySet::new(1).unwrap();
    set.add(9, "light.room").unwrap();
    transport.push(br#"{"id":9,"type":"result","success":true}"#);
    let result = poll(&mut set, &mut transport).unwrap();
    assert!(!result.changed);
    assert_eq!(result.message.unwrap().data, br#"{"id":9,"type":"result","success":true}"#);
    let message = format!(
        r#"{{"id":9,"type":"event","event":{{"a":{{"light.room":{{"s":"on","a":{{"note":"{}"}}}}}}}}}}"#,
        "x".repeat(4000)
    );
    transport.push(message.as_bytes());
    let result = poll(&mut set, &mut transport).unwrap();
    assert!(result.changed);
    assert_eq!(result.message.unwrap().data, message.as_bytes());
    assert_eq!(set.get("light.room").unwrap().unwrap().state().unwrap().state, "on");
    assert!(transport.chunks > 2);
    assert!(transport.inbox.is_empty());
    let result = poll(&mut set, &mut transport).unwrap();
    assert!(!result.changed && result.message.is_none());
}

#[test]
fn epoch_change_during_read_never_publishes_partial_state() {
    let mut transport = Loopback::new();
    let mut set = EntitySet::new(1).unwrap();
    set.add(9, "light.room").unwrap();
    transport.push(br#"{"id":9,"type":"result","success":true}"#);
    transport.change_epoch_on_read = true;
    assert!(matches!(poll(&mut set, &mut transport), Err(Error::ChangedDuringRead)));
    assert!(matches!(set.get("light.room"), Err(ha_entities::Error::Desynchronized)));
    assert!(matches!(poll(&mut set, &mut transport), Err(Error::Cache(ha_entities::Error::Desynchronized))));
}

#[test]
fn lost_acknowledgement_invalidates_state_even_if_the_message_was_consumed() {
    let mut transport = Loopback::new();
    let mut set = EntitySet::new(1).unwrap();
    set.add(9, "light.room").unwrap();
    transport.push(br#"{"id":9,"type":"result","success":true}"#);
    transport.lose_ack_reply = true;
    assert!(matches!(
        poll(&mut set, &mut transport),
        Err(Error::Inbox(ha_events::ClientError::Transport("lost acknowledgement")))
    ));
    assert!(transport.inbox.is_empty());
    assert!(matches!(set.get("light.room"), Err(ha_entities::Error::Desynchronized)));
}

#[test]
fn disconnect_does_not_leave_ready_entity_state_available() {
    let mut transport = Loopback::new();
    let mut set = EntitySet::new(1).unwrap();
    set.add(9, "light.room").unwrap();
    transport.connection = Connection::Connecting;
    assert!(!poll(&mut set, &mut transport).unwrap().changed);
    transport.connection = Connection::Ready;
    transport.push(br#"{"id":9,"type":"result","success":true}"#);
    poll(&mut set, &mut transport).unwrap();
    transport.push(br#"{"id":9,"type":"event","event":{"a":{"light.room":{"s":"on"}}}}"#);
    poll(&mut set, &mut transport).unwrap();
    transport.connection = Connection::Offline;
    assert!(matches!(poll(&mut set, &mut transport), Err(Error::Disconnected)));
    assert!(matches!(set.get("light.room"), Err(ha_entities::Error::Desynchronized)));
}

#[test]
fn initial_state_is_not_published_while_connecting() {
    let mut transport = Loopback::new();
    let mut set = EntitySet::new(1).unwrap();
    set.add(9, "light.room").unwrap();
    transport.connection = Connection::Connecting;
    transport.push(br#"{"id":9,"type":"result","success":true}"#);
    poll(&mut set, &mut transport).unwrap();
    transport.push(br#"{"id":9,"type":"event","event":{"a":{"light.room":{"s":"on"}}}}"#);
    assert!(matches!(poll(&mut set, &mut transport), Err(Error::Disconnected)));
    assert!(!transport.inbox.is_empty());
    assert!(matches!(set.get("light.room"), Err(ha_entities::Error::Desynchronized)));
}

#[test]
fn malformed_message_is_not_acknowledged_and_invalidates_the_set() {
    let mut transport = Loopback::new();
    let mut set = EntitySet::new(1).unwrap();
    set.add(9, "light.room").unwrap();
    transport.push(b"not json");
    assert!(matches!(poll(&mut set, &mut transport), Err(Error::Cache(ha_entities::Error::Invalid))));
    assert!(!transport.inbox.is_empty());
    assert!(matches!(set.get("light.room"), Err(ha_entities::Error::Desynchronized)));
}

#[test]
fn cache_limit_failure_does_not_acknowledge_the_offending_message() {
    let mut transport = Loopback::new();
    let mut set = EntitySet::new(1).unwrap();
    for (index, id) in (2..=5).enumerate() {
        let entity = format!("sensor.e{index}");
        set.add(id, &entity).unwrap();
        let result = format!(r#"{{"id":{id},"type":"result","success":true}}"#);
        transport.push(result.as_bytes());
        poll(&mut set, &mut transport).unwrap();
        let event = format!(
            r#"{{"id":{id},"type":"event","event":{{"a":{{"{entity}":{{"s":"on","a":{{"data":"{}"}}}}}}}}}}"#,
            "x".repeat(17_000),
        );
        transport.push(event.as_bytes());
        if id < 5 {
            assert!(poll(&mut set, &mut transport).unwrap().changed);
        } else {
            assert!(matches!(poll(&mut set, &mut transport), Err(Error::Cache(ha_entities::Error::TooLarge))));
            assert!(!transport.inbox.is_empty());
            assert!(matches!(set.get("sensor.e0"), Err(ha_entities::Error::Desynchronized)));
        }
    }
}

#[test]
fn unsubscribe_result_is_processed_before_acknowledgement() {
    let mut transport = Loopback::new();
    let mut set = EntitySet::new(1).unwrap();
    set.add(9, "light.room").unwrap();
    transport.push(br#"{"id":9,"type":"result","success":true}"#);
    poll(&mut set, &mut transport).unwrap();
    transport.push(br#"{"id":9,"type":"event","event":{"a":{"light.room":{"s":"on"}}}}"#);
    poll(&mut set, &mut transport).unwrap();
    set.track_unsubscribe(9, 10).unwrap();
    transport.push(br#"{"id":10,"type":"result","success":true}"#);
    assert!(poll(&mut set, &mut transport).unwrap().changed);
    assert!(set.get("light.room").unwrap().is_none());
    assert!(transport.inbox.is_empty());

    set.add(11, "light.room").unwrap();
    set.track_unsubscribe(11, 12).unwrap();
    transport.push(br#"{"id":12,"type":"result","success":false}"#);
    assert!(matches!(poll(&mut set, &mut transport), Err(Error::Cache(ha_entities::Error::Rejected))));
    assert!(!transport.inbox.is_empty());
    assert!(matches!(set.get("light.room"), Err(ha_entities::Error::Desynchronized)));
}
