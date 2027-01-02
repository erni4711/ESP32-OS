#![cfg(not(target_os = "none"))]

use hati_core::{
    ha_entities::{EntitySubscription, Update},
    ha_entity_set::EntitySet,
};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

struct Counted;
static CURRENT: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let pointer = unsafe { System.alloc(layout) };
        if !pointer.is_null() {
            let current = CURRENT.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
            PEAK.fetch_max(current, Ordering::Relaxed);
        }
        pointer
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe { System.dealloc(pointer, layout) };
        CURRENT.fetch_sub(layout.size(), Ordering::Relaxed);
    }
}

#[global_allocator]
static ALLOCATOR: Counted = Counted;

#[test]
fn small_delta_does_not_duplicate_a_large_retained_array() {
    let hour = r#"{"dt":1800000000,"temp":5.0,"feels_like":4.5,"pressure":1010,"humidity":80,"dew_point":2.1,"uvi":0,"clouds":100,"visibility":10000,"wind_speed":3,"wind_deg":90,"weather":[{"id":800,"main":"Clear","description":"clear sky","icon":"01d"}],"pop":0}"#;
    let hours = std::iter::repeat_n(hour, 48).collect::<Vec<_>>().join(",");
    let state = format!(r#"{{"entity_id":"sensor.owm_onecall_hourly","state":"ok","attributes":{{"hourly":[{hours}]}}}}"#);
    let mut forecast = format!(r#"{{"id":7,"type":"event","event":{{"event_type":"state_changed","data":{{"entity_id":"sensor.owm_onecall_hourly","old_state":{state},"new_state":{state}}}}}}}"#);
    assert!(forecast.len() < 27_912);
    forecast.extend(std::iter::repeat_n(' ', 27_912 - forecast.len()));
    let baseline = CURRENT.load(Ordering::Relaxed);
    PEAK.store(baseline, Ordering::Relaxed);
    let header = hati_core::ha::parse_message_header(forecast.as_bytes());
    let peak = PEAK.load(Ordering::Relaxed).saturating_sub(baseline);
    assert_eq!(header, Ok(Some(hati_core::ha::MessageHeader::StateChanged { subscription: 7 })));
    assert!(peak < 8_192, "forecast header allocated {peak} bytes");
    println!("27,912-byte forecast header: peak additional {peak} bytes");
    let baseline = CURRENT.load(Ordering::Relaxed);
    PEAK.store(baseline, Ordering::Relaxed);
    let result = hati_core::ha_energy::result(forecast.as_bytes(), 9);
    let peak = PEAK.load(Ordering::Relaxed).saturating_sub(baseline);
    assert_eq!(result, Ok(None));
    assert!(peak < 8_192, "energy filter allocated {peak} bytes for a forecast event");

    let items = "0,".repeat(1_999) + "0";
    let initial =
        format!(r#"{{"id":2,"type":"event","event":{{"a":{{"sensor.room":{{"s":"1","a":{{"data":[{items}]}}}}}}}}}}"#);
    let mut set = EntitySet::new(1).unwrap();
    set.add(2, "sensor.room").unwrap();
    set.ingest(1, 1, br#"{"id":2,"type":"result","success":true}"#).unwrap();
    let baseline = CURRENT.load(Ordering::Relaxed);
    PEAK.store(baseline, Ordering::Relaxed);
    set.ingest(1, 2, initial.as_bytes()).unwrap();
    let retained = CURRENT.load(Ordering::Relaxed).saturating_sub(baseline);
    let initial_peak = PEAK.load(Ordering::Relaxed).saturating_sub(baseline);
    assert!(retained > 10_000);
    assert!(initial_peak < retained * 8 / 5, "initial event allocated {initial_peak} bytes with {retained} retained");

    let baseline = CURRENT.load(Ordering::Relaxed);
    PEAK.store(baseline, Ordering::Relaxed);
    let delta = br#"{"id":2,"type":"event","event":{"c":{"sensor.room":{"+":{"s":"2"}}}}}"#;
    assert_eq!(set.ingest(1, 3, delta), Ok(true));
    let peak = PEAK.load(Ordering::Relaxed).saturating_sub(baseline);
    assert!(peak < retained / 2, "small delta allocated {peak} bytes with {retained} retained");
    assert_eq!(set.get("sensor.room").unwrap().unwrap().state().unwrap().state, "2");

    let values = "0,".repeat(11_999) + "0";
    let unrelated = format!(r#"{{"id":99,"type":"result","success":true,"result":[{values}]}}"#);
    let baseline = CURRENT.load(Ordering::Relaxed);
    PEAK.store(baseline, Ordering::Relaxed);
    assert_eq!(set.ingest(1, 4, unrelated.as_bytes()), Ok(false));
    let peak = PEAK.load(Ordering::Relaxed).saturating_sub(baseline);
    assert!(peak < 8_192, "unrelated result allocated {peak} bytes");
    assert_eq!(set.get("sensor.room").unwrap().unwrap().state().unwrap().state, "2");

    let mut single = EntitySubscription::new(1, 2, "sensor.room").unwrap();
    let baseline = CURRENT.load(Ordering::Relaxed);
    PEAK.store(baseline, Ordering::Relaxed);
    assert_eq!(single.ingest(1, 1, unrelated.as_bytes()), Ok(Update::Ignored));
    let peak = PEAK.load(Ordering::Relaxed).saturating_sub(baseline);
    assert!(peak < 8_192, "single subscription allocated {peak} bytes for an unrelated result");
    assert_eq!(single.ingest(1, 2, br#"{"id":2,"type":"result","success":true}"#), Ok(Update::Subscribed));

    let matching =
        format!(r#"{{"id":2,"type":"event","event":{{"a":{{"sensor.room":{{"s":"1","a":{{"data":[{values}]}}}}}}}}}}"#);
    let baseline = CURRENT.load(Ordering::Relaxed);
    PEAK.store(baseline, Ordering::Relaxed);
    assert_eq!(single.ingest(1, 3, matching.as_bytes()), Err(hati_core::ha_entities::Error::TooLarge));
    let peak = PEAK.load(Ordering::Relaxed).saturating_sub(baseline);
    assert!(peak < 8_192, "excessive matching message allocated {peak} bytes");

    let replacement =
        format!(r#"{{"id":2,"type":"event","event":{{"c":{{"sensor.room":{{"+":{{"a":{{"data":[{items}]}}}}}}}}}}}}"#);
    let baseline = CURRENT.load(Ordering::Relaxed);
    PEAK.store(baseline, Ordering::Relaxed);
    assert_eq!(set.ingest(1, 5, replacement.as_bytes()), Ok(true));
    let peak = PEAK.load(Ordering::Relaxed).saturating_sub(baseline);
    assert!(peak < retained * 8 / 5, "replacement allocated {peak} bytes with {retained} retained");

    let escaped_key = "\\u0061".repeat(4_000);
    let unrelated = format!(r#"{{"id":99,"type":"pong","{escaped_key}":0}}"#);
    let baseline = CURRENT.load(Ordering::Relaxed);
    PEAK.store(baseline, Ordering::Relaxed);
    assert_eq!(set.ingest(1, 6, unrelated.as_bytes()), Ok(false));
    let peak = PEAK.load(Ordering::Relaxed).saturating_sub(baseline);
    assert!(peak < 256, "escaped unrelated key allocated {peak} bytes");

    let minimal = br#"{"id":2,"type":"event","event":{"a":{"sensor.room":{"s":"on"}}}}"#;
    let fallback = br#"{"id":2,"type":"event","event":{"a":{"sensor.room":{"s":"on"}}},"ignored":null}"#;
    let mut fast = EntitySet::new(1).unwrap();
    fast.add(2, "sensor.room").unwrap();
    fast.ingest(1, 1, br#"{"id":2,"type":"result","success":true}"#).unwrap();
    let baseline = CURRENT.load(Ordering::Relaxed);
    PEAK.store(baseline, Ordering::Relaxed);
    assert_eq!(fast.ingest(1, 2, minimal), Ok(true));
    let fast_peak = PEAK.load(Ordering::Relaxed).saturating_sub(baseline);

    let mut full = EntitySet::new(1).unwrap();
    full.add(2, "sensor.room").unwrap();
    full.ingest(1, 1, br#"{"id":2,"type":"result","success":true}"#).unwrap();
    let baseline = CURRENT.load(Ordering::Relaxed);
    PEAK.store(baseline, Ordering::Relaxed);
    assert_eq!(full.ingest(1, 2, fallback), Ok(true));
    let full_peak = PEAK.load(Ordering::Relaxed).saturating_sub(baseline);
    assert!(
        fast_peak + 128 < full_peak,
        "minimal initial event peaked at {fast_peak} bytes; full parsing peaked at {full_peak}",
    );
    assert_eq!(fast.get("sensor.room").unwrap().unwrap().state(), full.get("sensor.room").unwrap().unwrap().state());

    let items = "0,".repeat(3_999) + "0";
    let initial =
        format!(r#"{{"id":2,"type":"event","event":{{"a":{{"sensor.large":{{"s":"1","a":{{"data":[{items}]}}}}}}}}}}"#);
    let mut expanded = EntitySet::new(1).unwrap();
    expanded.add(2, "sensor.large").unwrap();
    expanded.ingest(1, 1, br#"{"id":2,"type":"result","success":true}"#).unwrap();
    let baseline = CURRENT.load(Ordering::Relaxed);
    PEAK.store(baseline, Ordering::Relaxed);
    expanded.ingest(1, 2, initial.as_bytes()).unwrap();
    let retained = CURRENT.load(Ordering::Relaxed).saturating_sub(baseline);
    let peak = PEAK.load(Ordering::Relaxed).saturating_sub(baseline);
    println!("4,000-element cache: retained {retained} bytes, peak additional {peak} bytes");
    assert!(peak < 400_000, "expanded cache requested {peak} bytes");
}
