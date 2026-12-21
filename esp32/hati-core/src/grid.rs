//! Shared bounds and validation for persisted HATi tile grids.

use alloc::vec::Vec;
use core::fmt::{self, Write};
use serde_json::Value;

pub const GRID_COLUMNS: usize = 7;
pub const GRID_ROWS: usize = 5;
pub const MAX_GRID_BYTES: usize = 128 * 1024;
pub const MAX_TILES: usize = GRID_COLUMNS * GRID_ROWS;

#[derive(Debug)]
pub enum GridError {
    TooLarge,
    InvalidJson(serde_json::Error),
    MissingTiles,
    TooManyTiles,
    InvalidTile { index: usize, field: &'static str },
    NoMemory,
    Serialization,
}

impl fmt::Display for GridError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge => write!(f, "tile JSON exceeds {MAX_GRID_BYTES} bytes"),
            Self::InvalidJson(err) => write!(f, "invalid tile JSON: {err}"),
            Self::MissingTiles => write!(f, "expected a tile array or an object containing a tiles array"),
            Self::TooManyTiles => write!(f, "tile grid exceeds {MAX_TILES} entries"),
            Self::InvalidTile { index, field } => write!(f, "invalid {field} in tile {index}"),
            Self::NoMemory => write!(f, "not enough memory to serialize JSON"),
            Self::Serialization => write!(f, "could not serialize JSON"),
        }
    }
}

pub(crate) fn bounded_json_len(value: &Value, limit: usize) -> Result<usize, GridError> {
    struct Counter {
        len: usize,
        limit: usize,
        too_large: bool,
    }

    impl Write for Counter {
        fn write_str(&mut self, text: &str) -> fmt::Result {
            if text.len() > self.limit.saturating_sub(self.len) {
                self.too_large = true;
                return Err(fmt::Error);
            }
            self.len += text.len();
            Ok(())
        }
    }

    let mut counter = Counter { len: 0, limit, too_large: false };
    if write!(&mut counter, "{value}").is_err() {
        return Err(if counter.too_large { GridError::TooLarge } else { GridError::Serialization });
    }
    Ok(counter.len)
}

pub fn bounded_json(value: &Value, limit: usize) -> Result<Vec<u8>, GridError> {
    struct Output {
        bytes: Vec<u8>,
        limit: usize,
        error: Option<GridError>,
    }

    impl Write for Output {
        fn write_str(&mut self, text: &str) -> fmt::Result {
            if text.len() > self.limit.saturating_sub(self.bytes.len()) {
                self.error = Some(GridError::TooLarge);
                return Err(fmt::Error);
            }
            if self.bytes.try_reserve(text.len()).is_err() {
                self.error = Some(GridError::NoMemory);
                return Err(fmt::Error);
            }
            self.bytes.extend_from_slice(text.as_bytes());
            Ok(())
        }
    }

    let mut output = Output { bytes: Vec::new(), limit, error: None };
    if write!(&mut output, "{value}").is_err() {
        return Err(output.error.unwrap_or(GridError::Serialization));
    }
    Ok(output.bytes)
}

impl core::error::Error for GridError {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        match self {
            Self::InvalidJson(err) => Some(err),
            _ => None,
        }
    }
}

/// A single grid. Unknown tile fields and numeric tile types are retained.
#[derive(Debug, Clone, PartialEq)]
pub struct Grid {
    document: Value,
}

impl Grid {
    /// Reads a bare array or the legacy `{"tiles": [...]}` form.
    pub fn from_json(data: &[u8]) -> Result<Self, GridError> {
        if data.len() > MAX_GRID_BYTES {
            return Err(GridError::TooLarge);
        }
        let document: Value = serde_json::from_slice(data).map_err(GridError::InvalidJson)?;
        let tiles = match &document {
            Value::Array(tiles) => tiles,
            Value::Object(object) => object.get("tiles").and_then(Value::as_array).ok_or(GridError::MissingTiles)?,
            _ => return Err(GridError::MissingTiles),
        };
        validate_tiles(tiles)?;
        let grid = Self { document };
        bounded_json_len(&grid.document, MAX_GRID_BYTES)?;
        Ok(grid)
    }

    pub fn tiles(&self) -> &[Value] {
        match &self.document {
            Value::Array(tiles) => tiles,
            Value::Object(object) => object["tiles"].as_array().expect("validated tile array"),
            _ => unreachable!("validated grid document"),
        }
    }

    fn tiles_mut(&mut self) -> &mut Vec<Value> {
        match &mut self.document {
            Value::Array(tiles) => tiles,
            Value::Object(object) => {
                object.get_mut("tiles").and_then(Value::as_array_mut).expect("validated tile array")
            }
            _ => unreachable!("validated grid document"),
        }
    }

    /// Revalidates before replacing anything, so an invalid edit leaves the
    /// original grid unchanged.
    pub fn replace_tile(&mut self, index: usize, tile: Value) -> Result<(), GridError> {
        if index >= self.tiles().len() {
            return Err(GridError::InvalidTile { index, field: "index" });
        }
        validate_tile(index, &tile)?;
        let previous = core::mem::replace(&mut self.tiles_mut()[index], tile);
        if let Err(error) = self.to_json() {
            self.tiles_mut()[index] = previous;
            return Err(error);
        }
        Ok(())
    }

    /// Preserves the input document shape and unknown wrapper fields.
    pub fn to_json(&self) -> Result<Vec<u8>, GridError> {
        bounded_json(&self.document, MAX_GRID_BYTES)
    }

    /// Serializes just the tile array, as returned by the tile API.
    pub fn to_api_json(&self) -> Result<Vec<u8>, GridError> {
        let value = match &self.document {
            Value::Array(_) => &self.document,
            Value::Object(object) => &object["tiles"],
            _ => unreachable!("validated grid document"),
        };
        bounded_json(value, MAX_GRID_BYTES)
    }
}

pub fn validate_tiles(tiles: &[Value]) -> Result<(), GridError> {
    if tiles.len() > MAX_TILES {
        return Err(GridError::TooManyTiles);
    }
    for (index, tile) in tiles.iter().enumerate() {
        validate_tile(index, tile)?;
    }
    Ok(())
}

pub fn validate_tile(index: usize, tile: &Value) -> Result<(), GridError> {
    let object = tile.as_object().ok_or(GridError::InvalidTile { index, field: "tile object" })?;
    if let Some(value) = object.get("type")
        && !value.is_null()
        && value.as_i64().is_none()
    {
        return Err(GridError::InvalidTile { index, field: "type" });
    }
    let number = |field, default| match object.get(field) {
        None | Some(Value::Null) => Ok(default),
        Some(value) => value.as_u64().ok_or(GridError::InvalidTile { index, field }),
    };
    let col = number("col", (index % GRID_COLUMNS) as u64)?;
    let row = number("row", (index / GRID_COLUMNS) as u64)?;
    let width = number("span_w", 1)?;
    let height = number("span_h", 1)?;
    if col >= GRID_COLUMNS as u64 {
        return Err(GridError::InvalidTile { index, field: "col" });
    }
    if row >= GRID_ROWS as u64 {
        return Err(GridError::InvalidTile { index, field: "row" });
    }
    if width == 0 || width > GRID_COLUMNS as u64 - col {
        return Err(GridError::InvalidTile { index, field: "span_w" });
    }
    if height == 0 || height > GRID_ROWS as u64 - row {
        return Err(GridError::InvalidTile { index, field: "span_h" });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::String;
    use serde_json::json;

    #[test]
    fn bounded_json_matches_standard_output_and_exact_limits() {
        let value: Value = serde_json::from_str(
            r#"{"text":"ü\n\u0001\"\\","number":123456789012345678901234567890,"tiles":[{},null,true,-1.25]}"#,
        ).unwrap();
        let expected = serde_json::to_vec(&value).unwrap();
        assert_eq!(bounded_json(&value, expected.len()).unwrap(), expected);
        assert_eq!(bounded_json_len(&value, expected.len()).unwrap(), expected.len());
        assert!(matches!(bounded_json_len(&value, expected.len() - 1), Err(GridError::TooLarge)));
        assert!(matches!(bounded_json(&value, expected.len() - 1), Err(GridError::TooLarge)));
        assert!(matches!(bounded_json(&json!(String::from("a").repeat(2048)), 20), Err(GridError::TooLarge)));
        assert!(matches!(bounded_json(&Value::Null, 0), Err(GridError::TooLarge)));
    }

    #[test]
    fn grid_preserves_wrapper_and_invalid_edits() {
        let input = br#"{"unknown":42,"tiles":[{"type":99,"col":0,"custom":"keep"}]}"#;
        let mut grid = Grid::from_json(input).unwrap();
        let before: Value = serde_json::from_slice(&grid.to_json().unwrap()).unwrap();
        assert_eq!(before["unknown"], 42);
        assert_eq!(before["tiles"][0]["custom"], "keep");
        assert!(grid.replace_tile(0, json!({"col": 7})).is_err());
        let after: Value = serde_json::from_slice(&grid.to_json().unwrap()).unwrap();
        assert_eq!(after, before);
    }
}
