//! Bounded Home Assistant Energy Dashboard statistics.

use serde_json::{Value, json};

pub const MAX_SOURCES: usize = 70;

#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub id: String,
    pub sign: i8,
    pub electricity: bool,
}

pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 255 && id.bytes().all(|b| b.is_ascii_graphic())
}

pub fn sources(preferences: &Value) -> Result<Vec<Source>, String> {
    let rows = preferences.get("energy_sources").and_then(Value::as_array).ok_or("Missing energy sources")?;
    let mut result: Vec<Source> = Vec::new();
    let mut add = |value: &Value, key: &str, sign, electricity| -> Result<(), String> {
        let Some(id) = value.get(key).and_then(Value::as_str).filter(|id| !id.is_empty()) else { return Ok(()) };
        if !valid_id(id) {
            return Err("Invalid energy statistic ID".into());
        }
        if let Some(old) = result.iter().find(|source| source.id == id) {
            if old.sign != sign || old.electricity != electricity {
                return Err("Conflicting energy statistic configuration".into());
            }
        } else {
            if result.len() >= MAX_SOURCES { return Err("Too many energy statistics".into()); }
            result.push(Source { id: id.into(), sign, electricity });
        }
        Ok(())
    };
    for row in rows {
        let category = row.get("type").and_then(Value::as_str).unwrap_or("");
        let electricity = matches!(category, "grid" | "battery" | "solar");
        if matches!(category, "grid" | "battery" | "solar" | "gas" | "water") {
            add(row, "stat_energy_from", 1, electricity)?;
        }
        if matches!(category, "grid" | "battery") {
            add(row, "stat_energy_to", -1, electricity)?;
        }
        if category == "grid" {
            for flow in row.get("flow_from").and_then(Value::as_array).into_iter().flatten() {
                add(flow, "stat_energy_from", 1, true)?;
            }
            for flow in row.get("flow_to").and_then(Value::as_array).into_iter().flatten() {
                add(flow, "stat_energy_to", -1, true)?;
            }
        }
    }
    for field in ["device_consumption", "device_consumption_water"] {
        for row in preferences.get(field).and_then(Value::as_array).into_iter().flatten() {
            add(row, "stat_consumption", 1, false)?;
        }
    }
    Ok(result)
}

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

pub fn total(result: &Value, source: &Source) -> Result<f64, String> {
    let rows = result.get(&source.id).and_then(Value::as_array).ok_or("Energy statistic unavailable")?;
    if rows.len() > 25 { return Err("Too many hourly energy statistics".into()); }
    let mut sum = 0.0;
    let mut found = false;
    for row in rows {
        let change = row.get("change").and_then(Value::as_f64).filter(|v| v.is_finite())
            .ok_or("Incomplete energy statistics")?;
        if row.get("start").and_then(Value::as_i64).is_none_or(|start| start <= 0) {
            return Err("Invalid energy statistic timestamp".into());
        }
        sum += change * f64::from(source.sign);
        found = true;
    }
    if !found || !sum.is_finite() { return Err("No energy statistics available".into()); }
    Ok(sum)
}

#[cfg(test)]
mod tests {
    use super::*;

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
