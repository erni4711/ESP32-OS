//! Portable validation and editing of HATi exports.

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt;
use serde_json::Value;
use crate::folders::{FolderListError, MAX_FOLDERS, folder_entries, validate_folder_document};
use crate::grid::{GridError, MAX_GRID_BYTES, bounded_json, validate_tiles};

pub const MAX_BACKUP_BYTES: usize = MAX_GRID_BYTES * 12;

#[derive(Debug)]
pub enum BackupError {
    TooLarge,
    InvalidJson(serde_json::Error),
    MissingGrids,
    FolderMetadata(FolderListError),
    InvalidGridId(String),
    GridMissingFolder(u8),
    Grid { folder_id: u8, source: GridError },
    GridNotInFolder(u8),
    InvalidDocument,
    InvalidScreensaver(&'static str),
    NoMemory,
    Serialization,
}

impl fmt::Display for BackupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge => write!(f, "HATi backup exceeds {MAX_BACKUP_BYTES} bytes"),
            Self::InvalidJson(err) => write!(f, "invalid HATi backup JSON: {err}"),
            Self::MissingGrids => write!(f, "expected a HATi backup object containing a grids object"),
            Self::FolderMetadata(err) => write!(f, "invalid folder metadata: {err}"),
            Self::InvalidGridId(id) => write!(f, "invalid folder grid ID {id:?}"),
            Self::GridMissingFolder(id) => write!(f, "grid {id} has no matching folder metadata"),
            Self::Grid { folder_id, source } => write!(f, "invalid grid for folder {folder_id}: {source}"),
            Self::GridNotInFolder(id) => write!(f, "folder {id} is not present in the backup"),
            Self::InvalidDocument => write!(f, "invalid HATi backup document"),
            Self::InvalidScreensaver(field) => write!(f, "invalid screensaver {field}"),
            Self::NoMemory => write!(f, "not enough memory to serialize HATi backup"),
            Self::Serialization => write!(f, "could not serialize HATi backup"),
        }
    }
}

impl core::error::Error for BackupError {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        match self {
            Self::InvalidJson(err) => Some(err),
            Self::FolderMetadata(err) => Some(err),
            Self::Grid { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// Full HATi export, including folder metadata and the separate screensaver.
/// Peak memory use has not been measured on the ESP32-P4; do not connect
/// this parser to device input yet.
#[derive(Debug, Clone, PartialEq)]
pub struct Backup {
    document: Value,
}

impl Backup {
    pub fn from_json(data: &[u8]) -> Result<Self, BackupError> {
        if data.len() > MAX_BACKUP_BYTES {
            return Err(BackupError::TooLarge);
        }
        let document: Value = serde_json::from_slice(data).map_err(BackupError::InvalidJson)?;
        let object = document.as_object().ok_or(BackupError::MissingGrids)?;
        let grids = object.get("grids").and_then(Value::as_object).ok_or(BackupError::MissingGrids)?;
        let mut grid_ids = [false; MAX_FOLDERS];
        for (key, grid) in grids {
            let folder_id = key
                .parse::<usize>()
                .ok()
                .filter(|id| *id < MAX_FOLDERS)
                .ok_or_else(|| BackupError::InvalidGridId(key.clone()))?;
            if grid_ids[folder_id] {
                return Err(BackupError::InvalidGridId(key.clone()));
            }
            grid_ids[folder_id] = true;
            validate_backup_grid(folder_id as u8, grid)?;
        }
        if let Some(folder_data) = object.get("folders") {
            let folder_ids = validate_folder_document(folder_data).map_err(BackupError::FolderMetadata)?;
            if let Some(id) =
                grid_ids.iter().enumerate().find_map(|(id, present)| (*present && !folder_ids[id]).then_some(id))
            {
                return Err(BackupError::GridMissingFolder(id as u8));
            }
        }
        if let Some(screensaver) = object.get("screensaver") {
            let screensaver = screensaver.as_object().ok_or(BackupError::InvalidScreensaver("object"))?;
            if let Some(config) = screensaver.get("config")
                && !config.is_object()
            {
                return Err(BackupError::InvalidScreensaver("config"));
            }
            if let Some(grid) = screensaver.get("grid") {
                validate_backup_grid(100, grid)?;
            }
            if screensaver.get("source_layout").is_some_and(|layout| !layout.is_object()) {
                return Err(BackupError::InvalidScreensaver("source_layout"));
            }
        }
        if let Some(config) = object.get("screensaver_config")
            && !config.is_object()
        {
            return Err(BackupError::InvalidScreensaver("config"));
        }
        if let Some(grid) = object.get("screensaver_grid") {
            validate_backup_grid(100, grid)?;
        }
        let backup = Self { document };
        backup.to_json()?;
        Ok(backup)
    }

    pub fn grid_tiles(&self, folder_id: u8) -> Option<&[Value]> {
        if folder_id as usize >= MAX_FOLDERS {
            return None;
        }
        self.document["grids"][folder_id.to_string()].as_array().map(Vec::as_slice)
    }

    pub fn folders(&self) -> Option<&[Value]> {
        folder_entries(&self.document["folders"]).map(Vec::as_slice)
    }

    /// Revalidates before replacing a folder so a failed edit preserves it.
    pub fn replace_grid(&mut self, folder_id: u8, tiles: Vec<Value>) -> Result<(), BackupError> {
        if folder_id as usize >= MAX_FOLDERS
            || self.folders().is_some_and(|folders| {
                !folders.iter().any(|folder| folder["id"].as_u64() == Some(u64::from(folder_id)))
            })
        {
            return Err(BackupError::GridNotInFolder(folder_id));
        }
        let grid = Value::Array(tiles);
        validate_backup_grid(folder_id, &grid)?;
        let key = folder_id.to_string();
        let previous =
            self.document["grids"].as_object_mut().expect("validated grids object").insert(key.clone(), grid);
        if let Err(error) = self.to_json() {
            let grids = self.document["grids"].as_object_mut().expect("validated grids object");
            match previous {
                Some(previous) => {
                    grids.insert(key.clone(), previous);
                }
                None => {
                    grids.remove(&key);
                }
            }
            return Err(error);
        }
        Ok(())
    }

    /// Serializes the full export without dropping unknown fields.
    pub fn to_json(&self) -> Result<Vec<u8>, BackupError> {
        bounded_json(&self.document, MAX_BACKUP_BYTES).map_err(|error| match error {
            GridError::TooLarge => BackupError::TooLarge,
            GridError::InvalidJson(error) => BackupError::InvalidJson(error),
            GridError::NoMemory => BackupError::NoMemory,
            GridError::Serialization => BackupError::Serialization,
            GridError::MissingTiles | GridError::TooManyTiles | GridError::InvalidTile { .. } => BackupError::InvalidDocument,
        })
    }
}

fn validate_backup_grid(folder_id: u8, grid: &Value) -> Result<(), BackupError> {
    let tiles = grid.as_array().ok_or_else(|| BackupError::Grid { folder_id, source: GridError::MissingTiles })?;
    validate_tiles(tiles).map_err(|source| BackupError::Grid { folder_id, source })?;
    bounded_json(grid, MAX_GRID_BYTES).map_err(|source| BackupError::Grid { folder_id, source })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use alloc::vec;

    #[test]
    fn backup_round_trip_and_failed_edit_preserve_unknown_data() {
        let input = br#"{"future":{"id":1234567890123456789012345},"folders":[{"id":0}],"grids":{"0":[{"type":99,"extra":"kept"}]}}"#;
        let mut backup = Backup::from_json(input).unwrap();
        let before: Value = serde_json::from_slice(&backup.to_json().unwrap()).unwrap();
        assert_eq!(before, serde_json::from_slice::<Value>(input).unwrap());
        assert!(backup.replace_grid(0, vec![json!({"col": 7})]).is_err());
        let after: Value = serde_json::from_slice(&backup.to_json().unwrap()).unwrap();
        assert_eq!(after, before);
    }
}
