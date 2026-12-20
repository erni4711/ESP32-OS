//! Transport-independent admin handling for HATi grid and folder documents.

use alloc::format;
use alloc::vec::Vec;
use core::fmt;
use crate::documents::{DocumentError, Documents, Storage};
use crate::folders::{FolderList, FolderListError, MAX_FOLDER_BYTES, MAX_FOLDERS};
use crate::grid::{Grid, GridError, MAX_GRID_BYTES};

#[derive(Debug, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    pub body: Vec<u8>,
}

#[derive(Debug)]
pub enum Cause<E> {
    Grid(GridError),
    Folders(FolderListError),
    Storage(DocumentError<E>),
}

impl<E: fmt::Display> fmt::Display for Cause<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Grid(error) => error.fmt(f),
            Self::Folders(error) => error.fmt(f),
            Self::Storage(error) => error.fmt(f),
        }
    }
}

#[derive(Debug)]
pub struct Fault<E> {
    pub action: &'static str,
    pub message: &'static str,
    pub cause: Cause<E>,
}

pub fn response(status: u16, body: Vec<u8>) -> Response {
    Response { status, body }
}

pub fn error(status: u16, message: &str) -> Response {
    response(status, format!(r#"{{"error":"{message}"}}"#).into_bytes())
}

fn fault<E>(action: &'static str, message: &'static str, cause: Cause<E>) -> Fault<E> {
    Fault { action, message, cause }
}

/// Returns `None` for unrelated routes. Authenticate requests before calling.
pub fn request<S: Storage>(
    storage: &S,
    method: &str,
    path: &str,
    query: &str,
    body: &[u8],
) -> Option<Result<Response, Fault<S::Error>>> {
    let documents = Documents::new(storage);
    match (method, path) {
        ("GET", "/admin/tiles") => Some((|| {
            let Some(id) = folder_id(query) else { return Ok(error(400, "invalid folder ID")) };
            let saved = documents.read_grid_json(id)
                .map_err(|e| fault("read tile grid", "could not read tile grid", Cause::Storage(e)))?;
            let Some(data) = saved else { return Ok(response(200, b"[]".to_vec())) };
            let grid = Grid::from_json(&data)
                .map_err(|e| fault("read tile grid", "stored tile grid is invalid", Cause::Grid(e)))?;
            let encoded = if query.split('&').any(|pair| pair == "document=1") {
                grid.to_json()
            } else {
                grid.to_api_json()
            };
            let encoded = encoded
                .map_err(|e| fault("serialize tile grid", "could not serialize tile grid", Cause::Grid(e)))?;
            Ok(response(200, encoded))
        })()),
        ("PUT", "/admin/tiles") => Some((|| {
            let Some(id) = folder_id(query) else { return Ok(error(400, "invalid folder ID")) };
            if body.len() > MAX_GRID_BYTES { return Ok(error(413, "tile JSON is too large")); }
            let grid = match Grid::from_json(body) {
                Ok(grid) => grid,
                Err(GridError::TooLarge) => return Ok(error(413, "tile JSON is too large")),
                Err(e @ (GridError::NoMemory | GridError::Serialization)) =>
                    return Err(fault("process tile grid", "could not process tile grid", Cause::Grid(e))),
                Err(_) => return Ok(error(400, "invalid tile JSON")),
            };
            match documents.write_grid(id, &grid) {
                Ok(()) => Ok(response(200, b"{\"success\":true}".to_vec())),
                Err(DocumentError::TooLarge { .. }) => Ok(error(413, "tile JSON exceeds storage limit")),
                Err(e) => Err(fault("save tile grid", "could not save tile grid", Cause::Storage(e))),
            }
        })()),
        ("GET", "/admin/folders") => Some((|| {
            let saved = documents.read_folder_list_json()
                .map_err(|e| fault("read folder list", "could not read folder list", Cause::Storage(e)))?;
            let Some(data) = saved else { return Ok(response(200, b"[]".to_vec())) };
            let folders = FolderList::from_json(&data)
                .map_err(|e| fault("read folder list", "stored folder list is invalid", Cause::Folders(e)))?;
            let encoded = folders.to_json()
                .map_err(|e| fault("serialize folder list", "could not serialize folder list", Cause::Folders(e)))?;
            Ok(response(200, encoded))
        })()),
        ("PUT", "/admin/folders") => Some((|| {
            if body.len() > MAX_FOLDER_BYTES { return Ok(error(413, "folder JSON is too large")); }
            let folders = match FolderList::from_json(body) {
                Ok(folders) => folders,
                Err(FolderListError::TooLarge) => return Ok(error(413, "folder JSON is too large")),
                Err(e @ (FolderListError::NoMemory | FolderListError::Serialization)) =>
                    return Err(fault("process folder list", "could not process folder list", Cause::Folders(e))),
                Err(_) => return Ok(error(400, "invalid folder JSON")),
            };
            match documents.write_folder_list(&folders) {
                Ok(()) => Ok(response(200, b"{\"success\":true}".to_vec())),
                Err(DocumentError::TooLarge { .. }) => Ok(error(413, "folder JSON exceeds storage limit")),
                Err(e) => Err(fault("save folder list", "could not save folder list", Cause::Storage(e))),
            }
        })()),
        (_, "/admin/tiles" | "/admin/folders") => Some(Ok(error(405, "method not allowed"))),
        _ => None,
    }
}

fn folder_id(query: &str) -> Option<u8> {
    let mut folder = None;
    for (key, value) in query.split('&').filter_map(|pair| pair.split_once('=')) {
        if key == "folder" {
            if folder.is_some() { return None; }
            folder = Some(value.parse::<u8>().ok().filter(|id| usize::from(*id) < MAX_FOLDERS)?);
        }
    }
    Some(folder.unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::collections::BTreeMap;
    use alloc::string::{String, ToString};
    use core::cell::{Cell, RefCell};

    #[derive(Default)]
    struct Memory {
        files: RefCell<BTreeMap<String, Vec<u8>>>,
        fail: Cell<bool>,
    }

    impl Storage for Memory {
        type Error = &'static str;
        fn read_bounded(&self, name: &str, limit: usize) -> Result<Option<Vec<u8>>, Self::Error> {
            if self.fail.get() { return Err("unavailable"); }
            match self.files.borrow().get(name) {
                Some(data) if data.len() > limit => Err("too large"),
                data => Ok(data.cloned()),
            }
        }
        fn replace(&self, name: &str, data: &[u8]) -> Result<(), Self::Error> {
            if self.fail.get() { return Err("unavailable"); }
            self.files.borrow_mut().insert(name.to_string(), data.to_vec());
            Ok(())
        }
    }

    #[test]
    fn document_requests_preserve_shapes_and_reject_bad_edits() {
        let storage = Memory::default();
        let put = |body: &[u8]| request(&storage, "PUT", "/admin/tiles", "folder=3", body).unwrap().unwrap();
        assert_eq!(put(br#"{"future":1,"tiles":[{"type":99}]}"#).status, 200);
        assert_eq!(put(br#"[{"col":7}]"#).status, 400);
        let get = request(&storage, "GET", "/admin/tiles", "folder=3&document=1", b"").unwrap().unwrap();
        let value: serde_json::Value = serde_json::from_slice(&get.body).unwrap();
        assert_eq!(value["future"], 1);
        assert_eq!(value["tiles"][0]["type"], 99);
        assert_eq!(request(&storage, "GET", "/admin/tiles", "folder=3&folder=4", b"")
            .unwrap().unwrap().status, 400);
        assert_eq!(request(&storage, "DELETE", "/admin/folders", "", b"").unwrap().unwrap().status, 405);
        assert!(request(&storage, "GET", "/unrelated", "", b"").is_none());
    }

    #[test]
    fn unavailable_storage_is_an_explicit_fault() {
        let storage = Memory::default();
        storage.fail.set(true);
        let fault = request(&storage, "GET", "/admin/folders", "", b"").unwrap().unwrap_err();
        assert_eq!(fault.action, "read folder list");
        assert_eq!(fault.message, "could not read folder list");
        assert!(matches!(fault.cause, Cause::Storage(DocumentError::Storage("unavailable"))));
    }
}
