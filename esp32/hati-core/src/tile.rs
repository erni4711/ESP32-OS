//! Persisted tile IDs and the entities needed by visible tiles.
use alloc::{borrow::ToOwned, format, string::String, vec::Vec};
use serde_json::Value;
use crate::{folders::MAX_FOLDERS, gallery, grid::Grid, ha::valid_entity_id, layout::layout_tiles};

pub const TILE_EMPTY: i64 = 0;
pub const TILE_SENSOR: i64 = 1;
pub const TILE_SCENE: i64 = 2;
pub const TILE_NAVIGATE: i64 = 4;
pub const TILE_SWITCH: i64 = 5;
pub const TILE_SETTINGS: i64 = 7;
pub const TILE_BACK: i64 = 8;
pub const TILE_CLOCK: i64 = 9;
pub const TILE_TEXT: i64 = 10;
pub const TILE_WEATHER: i64 = 12;
pub const TILE_ENERGY: i64 = 14;
pub const TILE_MEDIA: i64 = 15;
pub const TILE_ANIMATE: i64 = 16;
pub const TILE_CLIMATE: i64 = 17;
pub const TILE_CAMERA: i64 = 18;
pub const TILE_COVER: i64 = 19;
pub const TILE_DART: i64 = 20;
pub const TILE_WLED: i64 = 21;

pub fn navigation_target(tile: &Value) -> Option<u8> {
    match tile.get("type").and_then(Value::as_i64) {
        Some(TILE_BACK) => Some(0),
        Some(TILE_NAVIGATE) => tile
            .get("navigate_target")
            .and_then(|value| value.as_i64().or_else(|| value.as_str().and_then(|text| text.parse().ok())))
            .filter(|target| (0..MAX_FOLDERS as i64).contains(target))
            .map(|target| target as u8),
        _ => None,
    }
}

pub fn tile_entity(tile: &Value) -> Option<&str> {
    let tile_type = tile.get("type").and_then(Value::as_i64)?;
    if tile_type == gallery::TILE_GALLERY {
        return match gallery::settings(tile).ok()?.source {
            gallery::Source::ImageEntity(entity) => Some(entity),
            _ => None,
        };
    }
    let legacy = match tile_type {
        TILE_SENSOR => "sensor_entity",
        TILE_SCENE => "scene_alias",
        TILE_SWITCH => "switch_entity",
        TILE_CLIMATE => "climate_entity",
        TILE_WEATHER => "weather_entity",
        TILE_MEDIA => "media_entity",
        TILE_CAMERA => "camera_entity",
        TILE_COVER => "cover_entity",
        TILE_WLED => "wled_entity",
        _ => return None,
    };
    let entity = tile.get("entity_id").or_else(|| tile.get(legacy));
    entity.or_else(|| if tile_type == TILE_SCENE { tile.get("scene_entity") } else { None })
        .and_then(Value::as_str)
}

pub fn wled_preset_entity(tile: &Value) -> Option<String> {
    if let Some(preset) = tile.get("wled_preset_entity").and_then(Value::as_str).filter(|value| !value.is_empty()) {
        return (preset.starts_with("select.") && valid_entity_id(preset)).then(|| preset.to_owned());
    }
    let light = tile_entity(tile).filter(|entity| valid_entity_id(entity))?;
    let name = light.strip_prefix("light.")?;
    let digits = name.trim_end_matches(|character: char| character.is_ascii_digit()).len();
    let (stem, suffix) = if digits < name.len() && digits > 0 && name.as_bytes()[digits - 1] == b'_' {
        (&name[..digits - 1], &name[digits - 1..])
    } else {
        (name, "")
    };
    let preset = format!("select.{stem}_preset{suffix}");
    valid_entity_id(&preset).then_some(preset)
}

pub fn visible_entities(grid: Option<&Grid>, width: i32, height: i32) -> Vec<String> {
    let mut entities = Vec::new();
    if let Some(grid) = grid {
        for tile in layout_tiles(grid, width, height) {
            if let Some(entity) = tile_entity(tile.data)
                && valid_entity_id(entity)
                && !entities.iter().any(|existing| existing == entity)
            {
                entities.push(entity.to_owned());
            }
            if tile.data.get("type").and_then(Value::as_i64) == Some(TILE_CLIMATE)
                && let Some(climate) = tile_entity(tile.data).filter(|entity| valid_entity_id(entity))
                && let Some(entity) = climate.strip_prefix("climate.")
            {
                let battery = format!("sensor.{entity}_battery");
                if valid_entity_id(&battery) && !entities.contains(&battery) {
                    entities.push(battery);
                }
            }
            if tile.data.get("type").and_then(Value::as_i64) == Some(TILE_WLED)
                && let Some(preset) = wled_preset_entity(tile.data)
                && !entities.contains(&preset)
            {
                entities.push(preset);
            }
            if tile.data.get("type").and_then(Value::as_i64) == Some(TILE_WEATHER) {
                let forecasts: &[&str] = if tile.rect.width >= 800 && tile.rect.height >= 480 {
                    &["sensor.owm_onecall_daily", "sensor.owm_onecall_hourly"]
                } else {
                    &["sensor.owm_onecall_daily"]
                };
                for &forecast in forecasts {
                    if !entities.iter().any(|entity| entity == forecast) {
                        entities.push(forecast.into());
                    }
                }
            }
        }
    }
    entities
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use serde_json::json;

    #[test]
    fn visible_entities_include_legacy_and_derived_entities_once() {
        let grid = Grid::from_json(br#"[
            {"type":17,"climate_entity":"climate.room","col":0},
            {"type":21,"wled_entity":"light.strip_2","col":1},
            {"type":2,"scene_alias":"scene.evening","col":2},
            {"type":1,"sensor_entity":"sensor.room_battery","col":3},
            {"type":1,"sensor_entity":"sensor.hidden","col":3}
        ]"#).unwrap();
        assert_eq!(
            visible_entities(Some(&grid), 1280, 800),
            vec!["climate.room", "sensor.room_battery", "light.strip_2", "select.strip_preset_2", "scene.evening"]
        );
        assert!(visible_entities(Some(&grid), 1, 1).is_empty());
        assert!(visible_entities(None, 1280, 800).is_empty());
    }

    #[test]
    fn wled_preset_override_does_not_fall_back_when_invalid() {
        assert_eq!(wled_preset_entity(&json!({"type":21,"entity_id":"light.strip","wled_preset_entity":"select.custom"})).as_deref(), Some("select.custom"));
        assert_eq!(wled_preset_entity(&json!({"type":21,"entity_id":"light.strip","wled_preset_entity":"button.restart"})), None);
        assert_eq!(wled_preset_entity(&json!({"type":21,"entity_id":"switch.strip"})), None);
    }

    #[test]
    fn cover_entities_use_current_and_legacy_fields() {
        let grid = Grid::from_json(br#"[
            {"type":19,"entity_id":"cover.living","col":0},
            {"type":19,"cover_entity":"cover.bedroom","col":1}
        ]"#).unwrap();
        assert_eq!(visible_entities(Some(&grid), 1280, 800), vec!["cover.living", "cover.bedroom"]);
    }

    #[test]
    fn visible_gallery_subscribes_only_to_its_image_entity() {
        let grid = Grid::from_json(br#"[
            {"type":22,"gallery_source":1,"gallery_entity":"image.front","col":0},
            {"type":22,"gallery_source":0,"entity_id":"image.unused_sd","col":1},
            {"type":22,"gallery_source":2,"entity_id":"image.unused_media","col":2}
        ]"#).unwrap();
        assert_eq!(visible_entities(Some(&grid), 1280, 800), vec!["image.front"]);
    }
}
