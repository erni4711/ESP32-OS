//! Shared validation for persisted HATi folder metadata.

use alloc::vec::Vec;
use core::fmt;
use serde_json::Value;
use crate::grid::{GridError, bounded_json};

pub const MAX_FOLDERS: usize = 10;
pub const MAX_FOLDER_BYTES: usize = 8 * 1024 - 1;

#[derive(Debug)]
pub enum FolderListError {
    TooLarge,
    InvalidJson(serde_json::Error),
    MissingFolders,
    TooManyFolders,
    InvalidFolder { index: usize, field: &'static str },
    DuplicateFolder(u8),
    InvalidDocument,
    NoMemory,
    Serialization,
}

impl fmt::Display for FolderListError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge => write!(f, "folder JSON exceeds {MAX_FOLDER_BYTES} bytes"),
            Self::InvalidJson(err) => write!(f, "invalid folder JSON: {err}"),
            Self::MissingFolders => write!(f, "expected a folder array or an object containing a folders array"),
            Self::TooManyFolders => write!(f, "folder list exceeds {MAX_FOLDERS} entries"),
            Self::InvalidFolder { index, field } => write!(f, "invalid {field} in folder {index}"),
            Self::DuplicateFolder(id) => write!(f, "duplicate folder ID {id}"),
            Self::InvalidDocument => write!(f, "invalid folder document"),
            Self::NoMemory => write!(f, "not enough memory to serialize folder document"),
            Self::Serialization => write!(f, "could not serialize folder document"),
        }
    }
}

impl core::error::Error for FolderListError {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        match self {
            Self::InvalidJson(err) => Some(err),
            _ => None,
        }
    }
}

/// Folder metadata in either the persisted array wrapper or API response form.
#[derive(Debug, Clone, PartialEq)]
pub struct FolderList {
    document: Value,
}

impl FolderList {
    pub fn from_json(data: &[u8]) -> Result<Self, FolderListError> {
        if data.len() > MAX_FOLDER_BYTES {
            return Err(FolderListError::TooLarge);
        }
        let document: Value = serde_json::from_slice(data).map_err(FolderListError::InvalidJson)?;
        validate_folder_document(&document)?;
        let list = Self { document };
        list.to_json()?;
        Ok(list)
    }

    pub fn entries(&self) -> &[Value] {
        folder_entries(&self.document).expect("validated folder document")
    }

    pub fn name(&self, folder_id: u8) -> Option<&str> {
        self.entries()
            .iter()
            .find(|folder| folder.get("id").and_then(Value::as_u64) == Some(u64::from(folder_id)))
            .and_then(|folder| folder.get("name"))
            .and_then(Value::as_str)
            .filter(|name| !name.trim().is_empty())
    }

    /// Preserves the original array/object response shape and unknown fields.
    pub fn to_json(&self) -> Result<Vec<u8>, FolderListError> {
        bounded_json(&self.document, MAX_FOLDER_BYTES).map_err(|error| match error {
            GridError::TooLarge => FolderListError::TooLarge,
            GridError::InvalidJson(error) => FolderListError::InvalidJson(error),
            GridError::NoMemory => FolderListError::NoMemory,
            GridError::Serialization => FolderListError::Serialization,
            GridError::MissingTiles | GridError::TooManyTiles | GridError::InvalidTile { .. } => FolderListError::InvalidDocument,
        })
    }
}

pub fn folder_entries(value: &Value) -> Option<&Vec<Value>> {
    value.as_array().or_else(|| value.get("folders").and_then(Value::as_array))
}

pub fn validate_folder_document(document: &Value) -> Result<[bool; MAX_FOLDERS], FolderListError> {
    let entries = folder_entries(document).ok_or(FolderListError::MissingFolders)?;
    if entries.len() > MAX_FOLDERS {
        return Err(FolderListError::TooManyFolders);
    }
    if document
        .as_object()
        .and_then(|object| object.get("success"))
        .is_some_and(|success| success.as_bool() != Some(true))
    {
        return Err(FolderListError::InvalidDocument);
    }
    let mut ids = [false; MAX_FOLDERS];
    for (index, folder) in entries.iter().enumerate() {
        let folder = folder.as_object().ok_or(FolderListError::InvalidFolder { index, field: "object" })?;
        let id = folder
            .get("id")
            .and_then(Value::as_u64)
            .filter(|id| *id < MAX_FOLDERS as u64)
            .ok_or(FolderListError::InvalidFolder { index, field: "id" })? as usize;
        if ids[id] {
            return Err(FolderListError::DuplicateFolder(id as u8));
        }
        ids[id] = true;
        if let Some(parent_id) = folder.get("parent_id")
            && parent_id.as_u64().is_none_or(|parent| parent >= MAX_FOLDERS as u64)
        {
            return Err(FolderListError::InvalidFolder { index, field: "parent_id" });
        }
        for field in ["name", "icon_name"] {
            if folder.get(field).is_some_and(|value| !value.is_string()) {
                return Err(FolderListError::InvalidFolder { index, field });
            }
        }
        if folder.get("pin_enabled").is_some_and(|value| !value.is_boolean()) {
            return Err(FolderListError::InvalidFolder { index, field: "pin_enabled" });
        }
    }
    Ok(ids)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_list_keeps_shape_and_rejects_duplicate_ids() {
        let input = br#"{"success":true,"future":123,"folders":[{"id":1,"name":"Living","extra":true}]}"#;
        let folders = FolderList::from_json(input).unwrap();
        assert_eq!(folders.name(1), Some("Living"));
        assert_eq!(serde_json::from_slice::<Value>(&folders.to_json().unwrap()).unwrap(),
                   serde_json::from_slice::<Value>(input).unwrap());
        assert!(matches!(FolderList::from_json(br#"[{"id":1},{"id":1}]"#),
                         Err(FolderListError::DuplicateFolder(1))));
    }
}
