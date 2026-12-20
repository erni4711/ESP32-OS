//! Adapter for existing document routes backed by the document client.
use alloc::vec::Vec;
use core::cell::RefCell;
use core::fmt;
use crate::document_client::{Client, Error as ClientError, Failure, Transport};
use crate::document_service::Document;
use crate::documents::Storage;

#[derive(Debug)]
pub enum Error<E> {
    InvalidName,
    Busy,
    TooLarge,
    Client(ClientError<E>),
}

impl<E> fmt::Display for Error<E> {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidName => output.write_str("unsupported document name"),
            Self::Busy => output.write_str("document client is already in use"),
            Self::TooLarge => output.write_str("document exceeds requested limit"),
            Self::Client(error) => {
                match &error.failure {
                    Failure::Remote(code) => write!(output, "document service failed ({code})")?,
                    Failure::Transport(_) => output.write_str("document transport failed")?,
                    Failure::Protocol => output.write_str("invalid document service reply")?,
                    Failure::TooLarge => output.write_str("document exceeds service limit")?,
                    Failure::NoMemory => output.write_str("not enough memory for document")?,
                }
                if error.commit_uncertain { output.write_str("; commit outcome uncertain")?; }
                if error.cleanup.is_some() { output.write_str("; transfer cleanup failed")?; }
                Ok(())
            }
        }
    }
}

pub struct RemoteDocuments<T: Transport> {
    client: RefCell<Client<T>>,
}

impl<T: Transport> RemoteDocuments<T> {
    pub fn new(client: Client<T>) -> Self {
        Self { client: RefCell::new(client) }
    }

    pub fn into_client(self) -> Client<T> {
        self.client.into_inner()
    }
}

fn document(name: &str) -> Option<Document> {
    if name == "t_folders.json" {
        return Some(Document::Folders);
    }
    let bytes = name.as_bytes();
    if bytes.len() == 9 && &bytes[..3] == b"t_f" && bytes[3].is_ascii_digit() && &bytes[4..] == b".json" {
        return Some(Document::Grid(bytes[3] - b'0'));
    }
    None
}

impl<T: Transport> Storage for RemoteDocuments<T> {
    type Error = Error<T::Error>;

    fn read_bounded(&self, name: &str, limit: usize) -> Result<Option<Vec<u8>>, Self::Error> {
        let document = document(name).ok_or(Error::InvalidName)?;
        let mut client = self.client.try_borrow_mut().map_err(|_| Error::Busy)?;
        match client.read(document) {
            Ok(data) if data.len() > limit => Err(Error::TooLarge),
            Ok(data) => Ok(Some(data)),
            Err(error) if matches!(error.failure, Failure::Remote(-5)) && error.cleanup.is_none() =>
                Ok(None),
            Err(error) => Err(Error::Client(error)),
        }
    }

    fn replace(&self, name: &str, data: &[u8]) -> Result<(), Self::Error> {
        let document = document(name).ok_or(Error::InvalidName)?;
        self.client.try_borrow_mut().map_err(|_| Error::Busy)?
            .write(document, data).map_err(Error::Client)
    }
}
