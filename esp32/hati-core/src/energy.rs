//! Bounded Home Assistant energy source and statistics validation.

use alloc::{string::String, vec::Vec};
use serde_json::Value;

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

#[inline(never)]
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

#[inline(never)]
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

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: String,
    pub total: Option<f64>,
    pub error: Option<String>,
}

/// One bounded preferences/statistics cycle. Only one statistic may be outstanding.
pub struct Cycle {
    ids: Vec<String>,
    sources: Vec<Source>,
    values: Vec<Result<f64, String>>,
    pending: bool,
}

impl Cycle {
    #[inline(never)]
    pub fn from_preferences(ids: Vec<String>, preferences: &Value) -> Result<Self, String> {
        if ids.len() > MAX_SOURCES || ids.iter().any(|id| !valid_id(id)) {
            return Err("Invalid energy statistic list".into());
        }
        let sources = sources(preferences)?.into_iter().filter(|source| {
            ids.iter().any(|id| id == &source.id || id == "consumption_total" && source.electricity)
        }).collect();
        Ok(Self { ids, sources, values: Vec::new(), pending: false })
    }

    pub fn next(&mut self) -> Result<Option<&Source>, &'static str> {
        if self.pending { return Err("Energy statistic already pending"); }
        let source = self.sources.get(self.values.len());
        self.pending = source.is_some();
        Ok(source)
    }

    pub fn pending_source(&self) -> Option<&Source> {
        if self.pending { self.sources.get(self.values.len()) } else { None }
    }

    pub fn record(&mut self, success: bool, result: &Value) -> Result<(), &'static str> {
        if !self.pending { return Err("No energy statistic pending"); }
        let source = self.sources.get(self.values.len()).ok_or("Invalid energy cycle")?;
        let value = if success { total(result, source) } else { Err("Energy statistic request failed".into()) };
        self.values.push(value);
        self.pending = false;
        Ok(())
    }

    #[inline(never)]
    pub fn finish(self) -> Result<Vec<Entry>, &'static str> {
        if self.pending || self.values.len() != self.sources.len() {
            return Err("Energy cycle incomplete");
        }
        Ok(self.ids.into_iter().map(|id| {
            let mut found = false;
            let mut sum = 0.0;
            let mut valid = true;
            for (source, value) in self.sources.iter().zip(&self.values) {
                if source.id == id || id == "consumption_total" && source.electricity {
                    found = true;
                    match value {
                        Ok(value) => sum += value,
                        Err(_) => valid = false,
                    }
                }
            }
            valid &= found && sum.is_finite();
            Entry {
                id,
                total: valid.then_some(sum),
                error: (!valid).then(|| "Energy statistic unavailable".into()),
            }
        }).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{format, vec, vec::Vec};
    use serde_json::json;

    #[test]
    fn energy_source_limits_and_conflicts_are_enforced() {
        let conflict = json!({"energy_sources": [{
            "type": "grid",
            "stat_energy_from": "sensor.energy",
            "stat_energy_to": "sensor.energy"
        }]});
        assert!(sources(&conflict).is_err());
        let rows: Vec<_> = (0..=MAX_SOURCES)
            .map(|index| json!({"stat_consumption": format!("sensor.{index}")}))
            .collect();
        assert!(sources(&json!({"energy_sources": [], "device_consumption": rows})).is_err());
        assert!(sources(&json!({"energy_sources": [{"type": "solar", "stat_energy_from": "bad id"}]})).is_err());
    }

    #[test]
    fn statistics_require_bounded_complete_rows() {
        let source = Source { id: "sensor.energy".into(), sign: -1, electricity: true };
        assert_eq!(total(&json!({"sensor.energy": [{"start": 1, "change": 2.5}]}), &source).unwrap(), -2.5);
        assert!(total(&json!({"sensor.energy": vec![json!({"start": 1, "change": 1}); 26]}), &source).is_err());
        assert!(total(&json!({"sensor.energy": [{"start": 0, "change": 2}]}), &source).is_err());
        assert!(total(&json!({"sensor.energy": [{"start": 1, "change": null}]}), &source).is_err());
    }

    #[test]
    fn cycle_filters_sources_serializes_results_and_aggregates() {
        let prefs = json!({"energy_sources":[
            {"type":"grid","flow_from":[{"stat_energy_from":"sensor.import"}],
             "flow_to":[{"stat_energy_to":"sensor.export"}]},
            {"type":"gas","stat_energy_from":"sensor.gas"}
        ]});
        let mut cycle = Cycle::from_preferences(
            vec!["consumption_total".into(), "sensor.gas".into(), "sensor.missing".into()], &prefs,
        ).unwrap();
        assert_eq!(cycle.next().unwrap().unwrap().id, "sensor.import");
        assert!(cycle.next().is_err());
        cycle.record(true, &json!({"sensor.import":[{"start":1,"change":4.0}]})).unwrap();
        assert_eq!(cycle.next().unwrap().unwrap().id, "sensor.export");
        cycle.record(true, &json!({"sensor.export":[{"start":1,"change":1.5}]})).unwrap();
        assert_eq!(cycle.next().unwrap().unwrap().id, "sensor.gas");
        cycle.record(false, &Value::Null).unwrap();
        assert!(cycle.next().unwrap().is_none());
        assert!(cycle.record(true, &Value::Null).is_err());
        let entries = cycle.finish().unwrap();
        assert_eq!(entries[0].total, Some(2.5));
        assert!(entries[1].error.is_some());
        assert!(entries[2].error.is_some());
    }

    #[test]
    fn cycle_rejects_bad_preferences_and_incomplete_results() {
        assert!(Cycle::from_preferences(vec!["bad id".into()], &json!({"energy_sources":[]})).is_err());
        assert!(Cycle::from_preferences(vec!["sensor.a".into()], &json!({})).is_err());
        let prefs = json!({"energy_sources":[{"type":"solar","stat_energy_from":"sensor.a"}]});
        let mut cycle = Cycle::from_preferences(vec!["sensor.a".into()], &prefs).unwrap();
        assert!(cycle.next().unwrap().is_some());
        assert!(cycle.finish().is_err());
    }
}
