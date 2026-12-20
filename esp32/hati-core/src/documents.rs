//! Portable access to the existing HATi grid and folder documents.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;
use crate::folders::{FolderList, FolderListError, MAX_FOLDER_BYTES, MAX_FOLDERS};
use crate::grid::{Grid, GridError};

pub const MAX_STORED_GRID_BYTES: usize = 64 * 1024;
const FOLDERS_FILE: &str = "t_folders.json";

/// The adapter must serialize and recover accesses to the same file.
/// A read must reject a file larger than `limit` instead of truncating it.
pub trait Storage {
    type Error;

    fn read_bounded(&self, name: &str, limit: usize) -> Result<Option<Vec<u8>>, Self::Error>;
    fn replace(&self, name: &str, data: &[u8]) -> Result<(), Self::Error>;
}

#[derive(Debug)]
pub enum DocumentError<E> {
    InvalidGridId(u8),
    Grid(GridError),
    FolderList(FolderListError),
    TooLarge { name: String, limit: usize },
    Storage(E),
}

impl<E: fmt::Display> fmt::Display for DocumentError<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidGridId(id) => write!(f, "invalid HATi folder ID {id}"),
            Self::Grid(error) => write!(f, "invalid tile grid: {error}"),
            Self::FolderList(error) => write!(f, "invalid folder list: {error}"),
            Self::TooLarge { name, limit } => write!(f, "{name} exceeds {limit} bytes"),
            Self::Storage(error) => error.fmt(f),
        }
    }
}

pub struct Documents<'a, S: Storage> {
    storage: &'a S,
}

impl<'a, S: Storage> Documents<'a, S> {
    pub fn new(storage: &'a S) -> Self {
        Self { storage }
    }

    pub fn read_grid_json(&self, folder_id: u8) -> Result<Option<Vec<u8>>, DocumentError<S::Error>> {
        let name = grid_name(folder_id)?;
        self.storage.read_bounded(&name, MAX_STORED_GRID_BYTES).map_err(DocumentError::Storage)
    }

    pub fn write_grid(&self, folder_id: u8, grid: &Grid) -> Result<(), DocumentError<S::Error>> {
        let name = grid_name(folder_id)?;
        let data = grid.to_json().map_err(DocumentError::Grid)?;
        if data.len() > MAX_STORED_GRID_BYTES {
            return Err(DocumentError::TooLarge { name, limit: MAX_STORED_GRID_BYTES });
        }
        self.storage.replace(&name, &data).map_err(DocumentError::Storage)
    }

    pub fn read_folder_list_json(&self) -> Result<Option<Vec<u8>>, DocumentError<S::Error>> {
        self.storage.read_bounded(FOLDERS_FILE, MAX_FOLDER_BYTES).map_err(DocumentError::Storage)
    }

    pub fn write_folder_list(&self, folders: &FolderList) -> Result<(), DocumentError<S::Error>> {
        let data = folders.to_json().map_err(DocumentError::FolderList)?;
        self.storage.replace(FOLDERS_FILE, &data).map_err(DocumentError::Storage)
    }
}

fn grid_name<E>(folder_id: u8) -> Result<String, DocumentError<E>> {
    if usize::from(folder_id) >= MAX_FOLDERS {
        return Err(DocumentError::InvalidGridId(folder_id));
    }
    Ok(format!("t_f{folder_id}.json"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::collections::BTreeMap;
    use alloc::string::ToString;
    use core::cell::RefCell;

    #[derive(Default)]
    struct Memory(RefCell<BTreeMap<String, Vec<u8>>>);

    impl Storage for Memory {
        type Error = &'static str;
        fn read_bounded(&self, name: &str, limit: usize) -> Result<Option<Vec<u8>>, Self::Error> {
            match self.0.borrow().get(name) {
                Some(data) if data.len() > limit => Err("too large"),
                data => Ok(data.cloned()),
            }
        }
        fn replace(&self, name: &str, data: &[u8]) -> Result<(), Self::Error> {
            self.0.borrow_mut().insert(name.to_string(), data.to_vec());
            Ok(())
        }
    }

    #[test]
    fn documents_use_legacy_names_and_reject_invalid_or_oversized_writes() {
        let storage = Memory::default();
        let docs = Documents::new(&storage);
        let grid = Grid::from_json(br#"{"future":4,"tiles":[{"type":99}]}"#).unwrap();
        docs.write_grid(9, &grid).unwrap();
        let saved = docs.read_grid_json(9).unwrap().unwrap();
        assert_eq!(storage.0.borrow().get("t_f9.json"), Some(&saved));
        assert!(matches!(docs.write_grid(10, &grid), Err(DocumentError::InvalidGridId(10))));
        let long = format!(r#"[{{"custom":"{}"}}]"#, "x".repeat(MAX_STORED_GRID_BYTES));
        let oversized = Grid::from_json(long.as_bytes()).unwrap();
        assert!(matches!(docs.write_grid(9, &oversized), Err(DocumentError::TooLarge { .. })));
        assert_eq!(docs.read_grid_json(9).unwrap().unwrap(), saved);
        let folders = FolderList::from_json(br#"[{"id":9}]"#).unwrap();
        docs.write_folder_list(&folders).unwrap();
        assert_eq!(docs.read_folder_list_json().unwrap().unwrap(), br#"[{"id":9}]"#);
    }
}
