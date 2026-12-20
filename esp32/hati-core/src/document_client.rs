//! Bounded client for the experimental document protocol.
use alloc::vec::Vec;
use crate::document_service::{Document, MAX_CHUNK_BYTES};
use crate::document_wire::{self, Request, MAX_FRAME};
use crate::documents::MAX_STORED_GRID_BYTES;
use crate::folders::MAX_FOLDER_BYTES;

/// One request/reply exchange. Implementations must impose a finite deadline,
/// correlate the peer and request ID, and return errors for peer loss.
pub trait Transport {
    type Error;
    fn exchange(&mut self, request: &[u8], response: &mut [u8]) -> Result<usize, Self::Error>;
}

impl<T: Transport + ?Sized> Transport for &mut T {
    type Error = T::Error;
    fn exchange(&mut self, request: &[u8], response: &mut [u8]) -> Result<usize, Self::Error> {
        (**self).exchange(request, response)
    }
}

#[derive(Debug)]
pub enum Failure<E> {
    Transport(E),
    Remote(i32),
    Protocol,
    TooLarge,
    NoMemory,
}

#[derive(Debug)]
pub struct Error<E> {
    pub failure: Failure<E>,
    /// A failed cancellation means the transfer may remain busy until expiry.
    pub cleanup: Option<Failure<E>>,
    /// A failed commit exchange or storage error may have installed the data.
    pub commit_uncertain: bool,
}

pub struct Client<T> {
    transport: T,
}

impl<T: Transport> Client<T> {
    pub fn new(transport: T) -> Self {
        Self { transport }
    }

    pub fn into_transport(self) -> T {
        self.transport
    }

    fn exchange(&mut self, request: Request<'_>, output: &mut [u8; MAX_FRAME]) -> Result<usize, Failure<T::Error>> {
        let mut frame = [0; MAX_FRAME];
        let length = document_wire::encode(&request, &mut frame).ok_or(Failure::Protocol)?;
        let op = frame[1];
        let received = self.transport.exchange(&frame[..length], output).map_err(Failure::Transport)?;
        let response = output.get(..received).ok_or(Failure::Protocol)?;
        let (status, body) = document_wire::decode_response(response, op).ok_or(Failure::Protocol)?;
        if status != 0 {
            return if status < 0 && body.is_empty() { Err(Failure::Remote(status)) } else { Err(Failure::Protocol) };
        }
        let body_len = body.len();
        output.copy_within(document_wire::RESPONSE_HEADER..document_wire::RESPONSE_HEADER + body_len, 0);
        Ok(body_len)
    }

    fn failure(&mut self, failure: Failure<T::Error>, token: Option<u32>, commit_uncertain: bool) -> Error<T::Error> {
        let cleanup = token.and_then(|token| {
            let mut response = [0; MAX_FRAME];
            match self.exchange(Request::Cancel(token), &mut response) {
                Ok(0) => None,
                Ok(_) => Some(Failure::Protocol),
                Err(error) => Some(error),
            }
        });
        Error { failure, cleanup, commit_uncertain }
    }

    pub fn read(&mut self, document: Document) -> Result<Vec<u8>, Error<T::Error>> {
        self.read_optional(document)?.ok_or_else(|| Error {
            failure: Failure::Remote(document_wire::NOT_FOUND), cleanup: None, commit_uncertain: false,
        })
    }

    /// Missing documents are normal only if the initial read request reports
    /// not-found. A lost transfer during chunking remains an error.
    pub fn read_optional(&mut self, document: Document) -> Result<Option<Vec<u8>>, Error<T::Error>> {
        let mut response = [0; MAX_FRAME];
        let length = match self.exchange(Request::BeginRead(document), &mut response) {
            Ok(length) => length,
            Err(Failure::Remote(document_wire::NOT_FOUND)) => return Ok(None),
            Err(failure) => return Err(self.failure(failure, None, false)),
        };
        if length != 8 {
            let token = token_prefix(&response[..length]);
            return Err(self.failure(Failure::Protocol, token, false));
        }
        let token = u32::from_le_bytes(response[..4].try_into().expect("fixed length"));
        let total = u32::from_le_bytes(response[4..8].try_into().expect("fixed length")) as usize;
        if token == 0 { return Err(self.failure(Failure::Protocol, None, false)); }
        if total > limit(document) { return Err(self.failure(Failure::TooLarge, Some(token), false)); }
        let mut bytes = Vec::new();
        if bytes.try_reserve_exact(total).is_err() {
            return Err(self.failure(Failure::NoMemory, Some(token), false));
        }
        while bytes.len() < total {
            let capacity = (total - bytes.len()).min(MAX_CHUNK_BYTES) as u16;
            let request = Request::Read { token, offset: bytes.len() as u32, capacity };
            let size = match self.exchange(request, &mut response) {
                Ok(size) => size,
                Err(error) => return Err(self.failure(error, Some(token), false)),
            };
            let Some((&done, data)) = response[..size].split_first() else {
                return Err(self.failure(Failure::Protocol, Some(token), false));
            };
            if done > 1 || data.is_empty() || data.len() > usize::from(capacity)
                || (done == 1) != (bytes.len() + data.len() == total)
            {
                return Err(self.failure(Failure::Protocol, Some(token), false));
            }
            bytes.extend_from_slice(data);
        }
        match self.exchange(Request::FinishRead(token), &mut response) {
            Ok(0) => Ok(Some(bytes)),
            Ok(_) => Err(self.failure(Failure::Protocol, Some(token), false)),
            Err(error) => Err(self.failure(error, Some(token), false)),
        }
    }

    pub fn write(&mut self, document: Document, data: &[u8]) -> Result<(), Error<T::Error>> {
        if data.len() > limit(document) {
            return Err(self.failure(Failure::TooLarge, None, false));
        }
        let mut response = [0; MAX_FRAME];
        let size = self.exchange(Request::BeginWrite(document, data.len() as u32), &mut response)
            .map_err(|failure| self.failure(failure, None, false))?;
        if size != 4 {
            let token = token_prefix(&response[..size]);
            return Err(self.failure(Failure::Protocol, token, false));
        }
        let token = u32::from_le_bytes(response[..4].try_into().expect("fixed length"));
        if token == 0 { return Err(self.failure(Failure::Protocol, None, false)); }
        for (index, chunk) in data.chunks(MAX_CHUNK_BYTES).enumerate() {
            let request = Request::Write { token, offset: (index * MAX_CHUNK_BYTES) as u32, data: chunk };
            match self.exchange(request, &mut response) {
                Ok(0) => {}
                Ok(_) => return Err(self.failure(Failure::Protocol, Some(token), false)),
                Err(error) => return Err(self.failure(error, Some(token), false)),
            }
        }
        match self.exchange(Request::Commit(token), &mut response) {
            Ok(0) => Ok(()),
            Ok(_) => Err(self.failure(Failure::Protocol, None, true)),
            Err(error) => Err(self.failure(error, None, true)),
        }
    }
}

fn limit(document: Document) -> usize {
    match document {
        Document::Grid(_) => MAX_STORED_GRID_BYTES,
        Document::Folders => MAX_FOLDER_BYTES,
    }
}

fn token_prefix(data: &[u8]) -> Option<u32> {
    let token = u32::from_le_bytes(data.get(..4)?.try_into().ok()?);
    (token != 0).then_some(token)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::collections::BTreeMap;
    use alloc::format;
    use alloc::rc::Rc;
    use alloc::string::{String, ToString};
    use core::cell::RefCell;
    use crate::document_dispatch::{self, Fault};
    use crate::document_service::Service;
    use crate::documents::Storage;

    #[derive(Clone, Default)]
    struct Memory(Rc<RefCell<BTreeMap<String, Vec<u8>>>>);
    impl Storage for Memory {
        type Error = ();
        fn read_bounded(&self, name: &str, _: usize) -> Result<Option<Vec<u8>>, ()> {
            Ok(self.0.borrow().get(name).cloned())
        }
        fn replace(&self, name: &str, data: &[u8]) -> Result<(), ()> {
            self.0.borrow_mut().insert(name.to_string(), data.to_vec());
            Ok(())
        }
    }

    struct Loopback {
        service: Service<Memory>,
        drop_commit: bool,
        corrupt_read: bool,
        corrupt_begin: bool,
        fail_cancel: bool,
        missing_chunk: bool,
    }

    impl Transport for Loopback {
        type Error = &'static str;
        fn exchange(&mut self, request: &[u8], response: &mut [u8]) -> Result<usize, Self::Error> {
            if request[1] == 7 && self.fail_cancel { return Err("cancel failed"); }
            if request[1] == 3 && self.missing_chunk {
                return Ok(document_wire::encode_response(response, 3, document_wire::NOT_FOUND, &[]).unwrap());
            }
            let size = match document_dispatch::dispatch(&mut self.service, 17, 0, request, response) {
                Ok(size) => size,
                Err(Fault::Service { op, error: crate::document_service::Error::NotFound }) =>
                    document_wire::encode_response(response, op, document_wire::NOT_FOUND, &[]).unwrap(),
                Err(Fault::Service { op, .. }) => document_wire::encode_response(response, op, -33, &[]).unwrap(),
                Err(_) => return Err("bad request"),
            };
            if request[1] == 5 && self.drop_commit { return Err("lost commit reply"); }
            if request[1] == 1 && self.corrupt_begin { return Ok(size - 1); }
            if request[1] == 3 && self.corrupt_read { response[6] = 2; }
            Ok(size)
        }
    }

    fn client(memory: Memory) -> Client<Loopback> {
        Client::new(Loopback {
            service: Service::new(memory), drop_commit: false, corrupt_read: false,
            corrupt_begin: false, fail_cancel: false, missing_chunk: false,
        })
    }

    #[test]
    fn transfers_large_documents_through_real_dispatch() {
        let memory = Memory::default();
        let mut client = client(memory);
        let input = format!(r#"[{{"type":99,"future":"{}"}}]"#, "a".repeat(9000)).into_bytes();
        client.write(Document::Grid(0), &input).unwrap();
        let saved = client.read(Document::Grid(0)).unwrap();
        assert_eq!(serde_json::from_slice::<serde_json::Value>(&saved).unwrap(),
            serde_json::from_slice::<serde_json::Value>(&input).unwrap());
        let oversized = alloc::vec![0; MAX_STORED_GRID_BYTES + 1];
        assert!(matches!(client.write(Document::Grid(0), &oversized).unwrap_err().failure, Failure::TooLarge));
        assert_eq!(client.read(Document::Grid(0)).unwrap(), saved);
    }

    #[test]
    fn optional_read_distinguishes_absent_document_from_lost_transfer() {
        let mut client = client(Memory::default());
        assert!(client.read_optional(Document::Grid(0)).unwrap().is_none());
        assert!(matches!(client.read(Document::Grid(0)).unwrap_err().failure, Failure::Remote(document_wire::NOT_FOUND)));
        client.write(Document::Grid(0), br#"[{"type":3}]"#).unwrap();
        client.transport.missing_chunk = true;
        let error = client.read_optional(Document::Grid(0)).unwrap_err();
        assert!(matches!(error.failure, Failure::Remote(document_wire::NOT_FOUND)));
        assert!(error.cleanup.is_none());
        client.transport.missing_chunk = false;
        assert!(client.read_optional(Document::Grid(0)).unwrap().is_some());
    }

    #[test]
    fn lost_commit_is_uncertain_and_can_be_inspected() {
        let memory = Memory::default();
        let mut client = client(memory);
        client.transport.drop_commit = true;
        let error = client.write(Document::Grid(0), br#"[{"type":3}]"#).unwrap_err();
        assert!(matches!(error.failure, Failure::Transport("lost commit reply")));
        assert!(error.commit_uncertain);
        client.transport.drop_commit = false;
        assert_eq!(client.read(Document::Grid(0)).unwrap(), br#"[{"type":3}]"#);
    }

    #[test]
    fn malformed_chunks_cancel_and_report_cleanup_failures() {
        let memory = Memory::default();
        let mut client = client(memory);
        client.write(Document::Grid(0), br#"[{"type":3}]"#).unwrap();
        client.transport.corrupt_begin = true;
        let error = client.read(Document::Grid(0)).unwrap_err();
        assert!(matches!(error.failure, Failure::Protocol));
        assert!(error.cleanup.is_none());
        client.transport.corrupt_begin = false;
        assert!(client.read(Document::Grid(0)).is_ok());
        client.transport.corrupt_read = true;
        let error = client.read(Document::Grid(0)).unwrap_err();
        assert!(matches!(error.failure, Failure::Protocol));
        assert!(error.cleanup.is_none());
        client.transport.corrupt_read = false;
        assert!(client.read(Document::Grid(0)).is_ok());
        client.transport.corrupt_read = true;
        client.transport.fail_cancel = true;
        let error = client.read(Document::Grid(0)).unwrap_err();
        assert!(matches!(error.cleanup, Some(Failure::Transport("cancel failed"))));
    }
}
