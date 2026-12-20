//! Bounded Home Assistant Energy Dashboard statistics.

use serde_json::json;
pub use hati_core::energy::{Cycle, Entry, MAX_SOURCES, valid_id};

fn utc_from_local(local: i64) -> i64 {
    let mut utc = local;
    for _ in 0..3 {
        utc = local - (kern::zeit::lokal(utc) - utc);
    }
    utc
}

fn iso_utc(seconds: i64) -> String {
    let (year, month, day) = kern::zeit::datum_aus_tagen(seconds.div_euclid(86_400));
    let time = seconds.rem_euclid(86_400);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", time / 3600, time / 60 % 60, time % 60)
}

pub fn request(id: u64, statistic: &str, now: i64) -> Result<String, String> {
    if id == 0 || !valid_id(statistic) || now < 1_700_000_000 {
        return Err("Energy statistics require a valid ID and clock".into());
    }
    let midnight = kern::zeit::lokal(now).div_euclid(86_400) * 86_400;
    let start = utc_from_local(midnight);
    let end = utc_from_local(midnight + 86_400);
    Ok(json!({
        "id": id, "type": "recorder/statistics_during_period",
        "start_time": iso_utc(start), "end_time": iso_utc(end),
        "statistic_ids": [statistic], "period": "hour", "types": ["change"]
    }).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use hati_core::energy::{sources, total};
    use serde_json::Value;

    #[test]
    fn energy_preferences_and_signed_daily_changes() {
        let input = json!({"energy_sources":[
            {"type":"grid","flow_from":[{"stat_energy_from":"sensor.import"}],"flow_to":[{"stat_energy_to":"sensor.export"}]},
            {"type":"solar","stat_energy_from":"sensor.solar"}
        ]});
        let sources = sources(&input).unwrap();
        assert_eq!(sources.len(), 3);
        let export = sources.iter().find(|source| source.id == "sensor.export").unwrap();
        let data = json!({"sensor.export":[{"start":1800000000000i64,"change":1.1},{"start":1800003600000i64,"change":2.0}]});
        assert_eq!(total(&data, export).unwrap(), -3.1);
        assert!(total(&json!({"sensor.export":[]}), export).is_err());
        assert!(total(&json!({"sensor.export":[{"start":1800000000000i64,"change":1.1},{"start":1800003600000i64,"change":null}]}), export).is_err());
        let request: Value = serde_json::from_str(&request(5, "sensor.export", 1800000000).unwrap()).unwrap();
        assert_eq!(request["period"], "hour");
        assert_eq!(request["statistic_ids"][0], "sensor.export");
        assert!(request["start_time"].as_str().unwrap().ends_with('Z'));
    }
}
