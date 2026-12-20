//! Bounded, serialized document transfers for the future HATi Services app.

use crate::documents::{DocumentError, Documents, MAX_STORED_GRID_BYTES, Storage};
use crate::folders::{FolderList, FolderListError, MAX_FOLDER_BYTES, MAX_FOLDERS};
use crate::grid::{Grid, GridError};
use alloc::vec::Vec;

/// Leaves room for a versioned frame header in a 2048-byte IPC message.
pub const MAX_CHUNK_BYTES: usize = 1984;
pub const IDLE_TIMEOUT_NS: u64 = 15_000_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Document {
    Grid(u8),
    Folders,
}

#[derive(Debug)]
pub enum Error<E> {
    Invalid,
    Busy,
    NotFound,
    TooLarge,
    NoMemory,
    InvalidGrid(GridError),
    InvalidFolders(FolderListError),
    Storage(DocumentError<E>),
    TokensExhausted,
}

enum Mode {
    Read(Vec<u8>),
    Write { length: usize, bytes: Vec<u8> },
}

struct Transfer {
    peer: u32,
    token: u32,
    document: Document,
    deadline: u64,
    mode: Mode,
}

/// One active transfer bounds memory and ensures an admin write cannot
/// interleave with a desktop snapshot. Call `expire` even when idle.
pub struct Service<S: Storage> {
    storage: S,
    transfer: Option<Transfer>,
    next_token: u32,
}

impl<S: Storage> Service<S> {
    pub fn new(storage: S) -> Self {
        Self { storage, transfer: None, next_token: 1 }
    }

    pub fn expire(&mut self, now: u64) {
        if self.transfer.as_ref().is_some_and(|transfer| now >= transfer.deadline) {
            self.transfer = None;
        }
    }

    pub fn cancel_peer(&mut self, peer: u32) {
        if peer != 0 && self.transfer.as_ref().is_some_and(|transfer| transfer.peer == peer) {
            self.transfer = None;
        }
    }

    pub fn active_peer(&self) -> Option<u32> {
        self.transfer.as_ref().map(|transfer| transfer.peer)
    }

    fn prepare(&mut self, peer: u32, document: Document, now: u64) -> Result<(), Error<S::Error>> {
        self.expire(now);
        if peer == 0 || matches!(document, Document::Grid(id) if usize::from(id) >= MAX_FOLDERS) {
            return Err(Error::Invalid);
        }
        if self.transfer.is_some() {
            return Err(Error::Busy);
        }
        if self.next_token == 0 {
            return Err(Error::TokensExhausted);
        }
        Ok(())
    }

    fn install(&mut self, peer: u32, document: Document, now: u64, mode: Mode) -> u32 {
        let token = self.next_token;
        self.next_token = self.next_token.wrapping_add(1);
        self.transfer = Some(Transfer { peer, token, document, deadline: now.saturating_add(IDLE_TIMEOUT_NS), mode });
        token
    }

    pub fn begin_read(&mut self, peer: u32, document: Document, now: u64) -> Result<(u32, usize), Error<S::Error>> {
        self.prepare(peer, document, now)?;
        let documents = Documents::new(&self.storage);
        let data = match document {
            Document::Grid(id) => documents.read_grid_json(id),
            Document::Folders => documents.read_folder_list_json(),
        }
        .map_err(Error::Storage)?
        .ok_or(Error::NotFound)?;
        let length = data.len();
        if length > document_limit(document) {
            return Err(Error::TooLarge);
        }
        let token = self.install(peer, document, now, Mode::Read(data));
        Ok((token, length))
    }

    pub fn begin_write(
        &mut self,
        peer: u32,
        document: Document,
        length: usize,
        now: u64,
    ) -> Result<u32, Error<S::Error>> {
        self.prepare(peer, document, now)?;
        if length > document_limit(document) {
            return Err(Error::TooLarge);
        }
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(length).map_err(|_| Error::NoMemory)?;
        Ok(self.install(peer, document, now, Mode::Write { length, bytes }))
    }

    fn transfer(&mut self, peer: u32, token: u32, now: u64) -> Result<&mut Transfer, Error<S::Error>> {
        self.expire(now);
        self.transfer.as_mut().filter(|transfer| transfer.peer == peer && transfer.token == token).ok_or(Error::Invalid)
    }

    pub fn read_chunk(
        &mut self,
        peer: u32,
        token: u32,
        offset: usize,
        output: &mut [u8],
        now: u64,
    ) -> Result<(usize, bool), Error<S::Error>> {
        if output.len() > MAX_CHUNK_BYTES {
            return Err(Error::TooLarge);
        }
        let transfer = self.transfer(peer, token, now)?;
        let Mode::Read(bytes) = &transfer.mode else { return Err(Error::Invalid) };
        if offset > bytes.len() || (output.is_empty() && offset < bytes.len()) {
            return Err(Error::Invalid);
        }
        let count = output.len().min(bytes.len() - offset);
        output[..count].copy_from_slice(&bytes[offset..offset + count]);
        let finished = offset + count == bytes.len();
        transfer.deadline = now.saturating_add(IDLE_TIMEOUT_NS);
        Ok((count, finished))
    }

    pub fn write_chunk(
        &mut self,
        peer: u32,
        token: u32,
        offset: usize,
        data: &[u8],
        now: u64,
    ) -> Result<(), Error<S::Error>> {
        if data.is_empty() || data.len() > MAX_CHUNK_BYTES {
            return Err(Error::Invalid);
        }
        let transfer = self.transfer(peer, token, now)?;
        let Mode::Write { length, bytes } = &mut transfer.mode else { return Err(Error::Invalid) };
        if offset != bytes.len() || data.len() > length.saturating_sub(bytes.len()) {
            return Err(Error::Invalid);
        }
        bytes.extend_from_slice(data);
        transfer.deadline = now.saturating_add(IDLE_TIMEOUT_NS);
        Ok(())
    }
}

fn document_limit(document: Document) -> usize {
    match document {
        Document::Grid(_) => MAX_STORED_GRID_BYTES,
        Document::Folders => MAX_FOLDER_BYTES,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::collections::BTreeMap;
    use alloc::string::{String, ToString};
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
    fn chunked_round_trip_preserves_data_and_serializes_clients() {
        let mut service = Service::new(Memory::default());
        let body = br#"{"future":123,"tiles":[{"type":99}]}"#;
        let token = service.begin_write(1, Document::Grid(2), body.len(), 0).unwrap();
        assert!(matches!(service.begin_read(2, Document::Folders, 1), Err(Error::Busy)));
        assert!(matches!(service.write_chunk(2, token, 0, body, 1), Err(Error::Invalid)));
        assert!(matches!(service.write_chunk(1, token, 1, body, 1), Err(Error::Invalid)));
        service.write_chunk(1, token, 0, &body[..5], 2).unwrap();
        service.write_chunk(1, token, 5, &body[5..], 3).unwrap();
        service.commit(1, token, 4).unwrap();
        let (token, len) = service.begin_read(2, Document::Grid(2), 5).unwrap();
        let mut output = [0; MAX_CHUNK_BYTES];
        let (count, end) = service.read_chunk(2, token, 0, &mut output, 6).unwrap();
        assert!(end);
        assert_eq!(count, len);
        let value: serde_json::Value = serde_json::from_slice(&output[..count]).unwrap();
        assert_eq!(value["future"], 123);
        assert_eq!(value["tiles"][0]["type"], 99);
        service.finish_read(2, token, 7).unwrap();
    }

    #[test]
    fn invalid_edits_do_not_commit_and_abandoned_transfers_expire() {
        let mut service = Service::new(Memory::default());
        let original = br#"[{"type":1}]"#;
        service.storage.replace("t_f0.json", original).unwrap();
        let invalid = br#"[{"col":7}]"#;
        let token = service.begin_write(1, Document::Grid(0), invalid.len(), 0).unwrap();
        service.write_chunk(1, token, 0, invalid, 1).unwrap();
        assert!(matches!(service.commit(1, token, 2), Err(Error::InvalidGrid(_))));
        assert_eq!(service.storage.read_bounded("t_f0.json", MAX_STORED_GRID_BYTES).unwrap().unwrap(), original);
        let token = service.begin_write(1, Document::Folders, 1, 3).unwrap();
        assert!(matches!(service.write_chunk(1, token, 1, b"x", IDLE_TIMEOUT_NS + 2), Err(Error::Invalid)));
        assert!(service.begin_read(2, Document::Grid(0), IDLE_TIMEOUT_NS + 3).is_ok());
        service.cancel_peer(2);
        assert!(matches!(service.begin_write(1, Document::Grid(10), 0, IDLE_TIMEOUT_NS + 4), Err(Error::Invalid)));
        assert!(matches!(
            service.begin_write(1, Document::Folders, MAX_FOLDER_BYTES + 1, IDLE_TIMEOUT_NS + 4),
            Err(Error::TooLarge)
        ));
    }

    #[test]
    fn grid_limit_and_chunk_limit_are_exact() {
        let mut service = Service::new(Memory::default());
        assert!(matches!(
            service.begin_write(1, Document::Grid(0), MAX_STORED_GRID_BYTES + 1, 0),
            Err(Error::TooLarge)
        ));
        let prefix = br#"[{"future":""#;
        let suffix = br#""}]"#;
        let mut document = Vec::from(prefix.as_slice());
        document.resize(MAX_STORED_GRID_BYTES - suffix.len(), b'x');
        document.extend_from_slice(suffix);
        assert_eq!(document.len(), MAX_STORED_GRID_BYTES);
        let token = service.begin_write(1, Document::Grid(0), document.len(), 1).unwrap();
        assert!(matches!(
            service.write_chunk(1, token, 0, &document[..MAX_CHUNK_BYTES + 1], 2),
            Err(Error::Invalid)
        ));
        for (index, chunk) in document.chunks(MAX_CHUNK_BYTES).enumerate() {
            service.write_chunk(1, token, index * MAX_CHUNK_BYTES, chunk, 3).unwrap();
        }
        service.commit(1, token, 4).unwrap();
        let (token, length) = service.begin_read(2, Document::Grid(0), 5).unwrap();
        assert_eq!(length, MAX_STORED_GRID_BYTES);
        let mut out = [0; MAX_CHUNK_BYTES];
        let (count, eof) = service.read_chunk(2, token, length - 1, &mut out, 6).unwrap();
        assert_eq!((count, eof, out[0]), (1, true, b']'));
        service.finish_read(2, token, 7).unwrap();
    }
}

impl<S: Storage> Service<S> {
    pub fn finish_read(&mut self, peer: u32, token: u32, now: u64) -> Result<(), Error<S::Error>> {
        if !matches!(self.transfer(peer, token, now)?.mode, Mode::Read(_)) {
            return Err(Error::Invalid);
        }
        self.transfer = None;
        Ok(())
    }

    pub fn commit(&mut self, peer: u32, token: u32, now: u64) -> Result<(), Error<S::Error>> {
        let transfer = self.transfer(peer, token, now)?;
        match &transfer.mode {
            Mode::Write { length, bytes } if *length == bytes.len() => {}
            _ => return Err(Error::Invalid),
        }
        let transfer = self.transfer.take().expect("checked transfer");
        let Mode::Write { bytes, .. } = transfer.mode else { unreachable!() };
        let documents = Documents::new(&self.storage);
        match transfer.document {
            Document::Grid(id) => {
                let grid = Grid::from_json(&bytes).map_err(Error::InvalidGrid)?;
                documents.write_grid(id, &grid).map_err(Error::Storage)
            }
            Document::Folders => {
                let folders = FolderList::from_json(&bytes).map_err(Error::InvalidFolders)?;
                documents.write_folder_list(&folders).map_err(Error::Storage)
            }
        }
    }

    pub fn cancel(&mut self, peer: u32, token: u32, now: u64) -> Result<(), Error<S::Error>> {
        self.transfer(peer, token, now)?;
        self.transfer = None;
        Ok(())
    }
}
