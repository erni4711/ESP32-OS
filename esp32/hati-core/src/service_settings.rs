//! Bounded admin Home Assistant settings operations for the Services app.

use alloc::{string::String, vec::Vec};
use sha2::{Digest, Sha256};
use crate::document_wire::{self, RESPONSE_HEADER, VERSION};
use crate::documents::Storage;
use crate::ha::{self, MAX_CA_CERTIFICATE_BYTES};
use crate::settings::{self, AdminHomeAssistantChange};

pub const GET_HOME_ASSISTANT: u8 = 32;
pub const SET_HOME_ASSISTANT: u8 = 33;
pub const MAX_STORED: usize = 2048;

pub trait Store {
    type Error;
    fn read_home_assistant(&self, output: &mut [u8]) -> Result<Option<usize>, Self::Error>;
    fn write_home_assistant(&self, value: &[u8]) -> Result<(), Self::Error>;
}

#[derive(Debug)]
pub enum Error<E> {
    Malformed,
    Invalid(&'static str),
    TooLarge,
    InvalidStored,
    Storage(E),
    Serialization,
    OutputTooSmall,
}

fn stored_pair<S: Store>(store: &S) -> Result<Option<(String, String)>, Error<S::Error>> {
    let mut buffer = [0; MAX_STORED];
    let Some(size) = store.read_home_assistant(&mut buffer).map_err(Error::Storage)? else { return Ok(None) };
    let data = buffer.get(..size).ok_or(Error::InvalidStored)?;
    let (url, token): (String, String) = serde_json::from_slice(data).map_err(|_| Error::InvalidStored)?;
    Ok(Some((url, token)))
}

fn current<S: Store>(store: &S) -> Result<Option<(String, String)>, Error<S::Error>> {
    Ok(stored_pair(store)?.filter(|(url, token)| !url.is_empty() && !token.is_empty()))
}

pub struct ConnectionConfig {
    pub websocket_url: String,
    pub token: String,
    pub ca: Option<Vec<u8>>,
}

fn source_digest(base: &str, token: &str) -> [u8; 32] {
    let mut digest = Sha256::new();
    digest.update(b"HATi discovery cache source v1\0");
    digest.update(base.as_bytes());
    digest.update(b"\0");
    digest.update(token.as_bytes());
    digest.finalize().into()
}

/// Bind persisted discovery data to the configured endpoint and credentials.
pub fn cache_source<S: Store>(store: &S) -> Result<Option<[u8; 32]>, Error<S::Error>> {
    let Some((url, token)) = current(store)? else { return Ok(None) };
    let base = settings::normalize_ha_base_url(&url).ok_or(Error::InvalidStored)?;
    if !settings::valid_ha_token(&token) { return Err(Error::InvalidStored); }
    Ok(Some(source_digest(&base, &token)))
}

pub fn connection_cache_source(config: &ConnectionConfig) -> Option<[u8; 32]> {
    let base = config.websocket_url.strip_suffix("/api/websocket")?;
    Some(source_digest(base, &config.token))
}

#[derive(Debug)]
pub enum ConnectionError<S, D> {
    Settings(Error<S>),
    CertificateStorage(D),
    InvalidSettings,
    InvalidCertificate,
    NoMemory,
}

/// Read connection secrets only inside Services; callers must not log or
/// serialize the result. Plain HTTP deliberately does not load a TLS CA.
pub fn connection_config<S: Store, D: Storage>(
    store: &S, storage: &D,
) -> Result<Option<ConnectionConfig>, ConnectionError<S::Error, D::Error>> {
    let Some((url, token)) = stored_pair(store).map_err(ConnectionError::Settings)? else { return Ok(None) };
    if url.is_empty() && token.is_empty() { return Ok(None); }
    let mut websocket_url = settings::normalize_ha_base_url(&url).ok_or(ConnectionError::InvalidSettings)?;
    if token.is_empty() || !settings::valid_ha_token(&token) {
        return Err(ConnectionError::InvalidSettings);
    }
    const PATH: &str = "/api/websocket";
    let ca = if websocket_url.starts_with("https://") {
        let ca = storage.read_bounded("ha-ca.pem", MAX_CA_CERTIFICATE_BYTES)
            .map_err(ConnectionError::CertificateStorage)?;
        if ca.as_deref().is_some_and(|bytes| !ha::valid_ca_certificate(bytes)) {
            return Err(ConnectionError::InvalidCertificate);
        }
        ca
    } else {
        None
    };
    websocket_url.try_reserve_exact(PATH.len()).map_err(|_| ConnectionError::NoMemory)?;
    websocket_url.push_str(PATH);
    Ok(Some(ConnectionConfig { websocket_url, token, ca }))
}

pub fn dispatch<S: Store>(store: &S, input: &[u8], output: &mut [u8]) -> Result<usize, Error<S::Error>> {
    if input.len() < 2 || input.len() > document_wire::MAX_FRAME || input[0] != VERSION {
        return Err(Error::Malformed);
    }
    let op = input[1];
    let body: Vec<u8> = match op {
        GET_HOME_ASSISTANT if input.len() == 2 => {
            let settings = current(store)?;
            settings::home_assistant_settings_json(settings.as_ref()).map_err(|_| Error::Serialization)?
        }
        SET_HOME_ASSISTANT => {
            if output.len() < RESPONSE_HEADER + b"{\"success\":true}".len() { return Err(Error::OutputTooSmall); }
            let body = &input[2..];
            if body.len() > settings::MAX_ADMIN_SETTINGS_BYTES { return Err(Error::TooLarge); }
            let change = settings::parse_admin_home_assistant_settings(body).map_err(Error::Invalid)?;
            let existing = if matches!(&change, AdminHomeAssistantChange::Set { token: None, .. }) {
                current(store)?
            } else {
                None
            };
            let resolved = settings::resolve_admin_home_assistant_settings(change, existing).map_err(Error::Invalid)?;
            let pair = resolved.unwrap_or_else(|| (String::new(), String::new()));
            let value = serde_json::to_vec(&pair).map_err(|_| Error::Serialization)?;
            if value.len() > MAX_STORED { return Err(Error::TooLarge); }
            store.write_home_assistant(&value).map_err(Error::Storage)?;
            Vec::from(&b"{\"success\":true}"[..])
        }
        _ => return Err(Error::Malformed),
    };
    if body.len() > output.len().saturating_sub(RESPONSE_HEADER) { return Err(Error::OutputTooSmall); }
    document_wire::encode_response(output, op, 0, &body).ok_or(Error::OutputTooSmall)
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::{Cell, RefCell};

    #[derive(Default)]
    struct Memory(RefCell<Option<Vec<u8>>>);
    impl Store for Memory {
        type Error = i32;
        fn read_home_assistant(&self, output: &mut [u8]) -> Result<Option<usize>, i32> {
            let state = self.0.borrow();
            let Some(value) = state.as_ref() else { return Ok(None) };
            output.get_mut(..value.len()).ok_or(-37)?.copy_from_slice(value);
            Ok(Some(value.len()))
        }
        fn write_home_assistant(&self, value: &[u8]) -> Result<(), i32> {
            *self.0.borrow_mut() = Some(value.into());
            Ok(())
        }
    }

    struct Certificate {
        contents: Option<Vec<u8>>,
        reads: Cell<usize>,
    }

    #[test]
    fn discovery_cache_source_changes_with_endpoint_or_credentials() {
        let store = Memory::default();
        let storage = Certificate { contents: None, reads: Cell::new(0) };
        assert_eq!(cache_source(&store).unwrap(), None);
        *store.0.borrow_mut() = Some(br#"["http://ha.example/","first-token"]"#.to_vec());
        let source = cache_source(&store).unwrap().unwrap();
        let config = connection_config(&store, &storage).unwrap().unwrap();
        assert_eq!(connection_cache_source(&config), Some(source));
        *store.0.borrow_mut() = Some(br#"["http://ha.example","second-token"]"#.to_vec());
        assert_ne!(cache_source(&store).unwrap(), Some(source));
        *store.0.borrow_mut() = Some(br#"["http://other.example","first-token"]"#.to_vec());
        assert_ne!(cache_source(&store).unwrap(), Some(source));
    }

    impl Storage for Certificate {
        type Error = i32;

        fn read_bounded(&self, name: &str, limit: usize) -> Result<Option<Vec<u8>>, i32> {
            assert_eq!(name, "ha-ca.pem");
            self.reads.set(self.reads.get() + 1);
            match &self.contents {
                Some(bytes) if bytes.len() > limit => Err(-37),
                bytes => Ok(bytes.clone()),
            }
        }

        fn replace(&self, _: &str, _: &[u8]) -> Result<(), i32> { unreachable!() }
    }

    #[test]
    fn connection_settings_load_the_existing_optional_ca_without_exposing_secrets() {
        let store = Memory::default();
        let mut storage = Certificate { contents: None, reads: Cell::new(0) };
        assert!(connection_config(&store, &storage).unwrap().is_none());
        *store.0.borrow_mut() = Some(br#"["https://ha.example/base/","private-token"]"#.to_vec());
        let config = connection_config(&store, &storage).unwrap().unwrap();
        assert_eq!(config.websocket_url, "https://ha.example/base/api/websocket");
        assert_eq!(config.token, "private-token");
        assert_eq!(config.ca, None);
        storage.contents = Some(b"-----BEGIN CERTIFICATE-----\nvalid\n-----END CERTIFICATE-----\n".to_vec());
        let config = connection_config(&store, &storage).unwrap().unwrap();
        assert_eq!(config.ca, storage.contents);
        storage.contents = Some(b"invalid".to_vec());
        assert!(matches!(connection_config(&store, &storage), Err(ConnectionError::InvalidCertificate)));
        storage.contents = Some(alloc::vec![0; MAX_CA_CERTIFICATE_BYTES + 1]);
        assert!(matches!(connection_config(&store, &storage), Err(ConnectionError::CertificateStorage(-37))));
        let reads = storage.reads.get();
        *store.0.borrow_mut() = Some(br#"["http://ha.example","private-token"]"#.to_vec());
        let config = connection_config(&store, &storage).unwrap().unwrap();
        assert_eq!(config.websocket_url, "http://ha.example/api/websocket");
        assert_eq!(config.ca, None);
        assert_eq!(storage.reads.get(), reads);
        *store.0.borrow_mut() = Some(br#"["https://ha.example","bad token"]"#.to_vec());
        assert!(matches!(connection_config(&store, &storage), Err(ConnectionError::InvalidSettings)));
        *store.0.borrow_mut() = Some(br#"["https://ha.example",""]"#.to_vec());
        assert!(matches!(connection_config(&store, &storage), Err(ConnectionError::InvalidSettings)));
        *store.0.borrow_mut() = Some(br#"["",""]"#.to_vec());
        assert!(connection_config(&store, &storage).unwrap().is_none());
        storage.contents = None;
        let url = alloc::format!("https://ha.example/{}", "x".repeat(236));
        assert_eq!(url.len(), 255);
        *store.0.borrow_mut() = Some(serde_json::to_vec(&(&url, "token")).unwrap());
        let config = connection_config(&store, &storage).unwrap().unwrap();
        assert_eq!(config.websocket_url.len(), 269);
        assert!(config.websocket_url.ends_with("/api/websocket"));
        *store.0.borrow_mut() = Some(serde_json::to_vec(&(url + "x", "token")).unwrap());
        assert!(matches!(connection_config(&store, &storage), Err(ConnectionError::InvalidSettings)));
        *store.0.borrow_mut() = Some(b"invalid".to_vec());
        assert!(matches!(connection_config(&store, &storage), Err(ConnectionError::Settings(Error::InvalidStored))));
    }

    #[test]
    fn settings_updates_preserve_tokens_and_never_return_them() {
        let store = Memory::default();
        let mut output = [0; 2048];
        let get = [VERSION, GET_HOME_ASSISTANT];
        let len = dispatch(&store, &get, &mut output).unwrap();
        let (_, body) = document_wire::decode_response(&output[..len], GET_HOME_ASSISTANT).unwrap();
        assert_eq!(serde_json::from_slice::<serde_json::Value>(body).unwrap()["home_assistant_token_configured"], false);
        let mut set = Vec::from([VERSION, SET_HOME_ASSISTANT]);
        set.extend_from_slice(br#"{"home_assistant_url":"https://ha.test","home_assistant_token":"private-token"}"#);
        assert!(matches!(dispatch(&store, &set, &mut [0; 8]), Err(Error::OutputTooSmall)));
        assert!(store.0.borrow().is_none());
        dispatch(&store, &set, &mut output).unwrap();
        let len = dispatch(&store, &get, &mut output).unwrap();
        let (_, body) = document_wire::decode_response(&output[..len], GET_HOME_ASSISTANT).unwrap();
        assert!(!body.windows(b"private-token".len()).any(|part| part == b"private-token"));
        assert_eq!(serde_json::from_slice::<serde_json::Value>(body).unwrap()["home_assistant_token_configured"], true);
        set.truncate(2);
        set.extend_from_slice(br#"{"home_assistant_url":"https://new.test"}"#);
        dispatch(&store, &set, &mut output).unwrap();
        assert_eq!(store.0.borrow().as_deref(), Some(&br#"["https://new.test","private-token"]"#[..]));
        set.truncate(2);
        set.extend_from_slice(br#"{"clear":true}"#);
        dispatch(&store, &set, &mut output).unwrap();
        assert_eq!(store.0.borrow().as_deref(), Some(&br#"["",""]"#[..]));
        set.truncate(2);
        set.extend_from_slice(br#"{"home_assistant_url":"https://ha.test"}"#);
        assert!(matches!(dispatch(&store, &set, &mut output), Err(Error::Invalid("Home Assistant token is required"))));
        assert_eq!(store.0.borrow().as_deref(), Some(&br#"["",""]"#[..]));
        *store.0.borrow_mut() = Some(b"invalid".to_vec());
        assert!(matches!(dispatch(&store, &get, &mut output), Err(Error::InvalidStored)));
        assert!(matches!(dispatch(&store, &[VERSION, GET_HOME_ASSISTANT, 0], &mut output), Err(Error::Malformed)));
        let oversized = alloc::vec![b' '; settings::MAX_ADMIN_SETTINGS_BYTES + 3];
        let mut frame = oversized;
        frame[0] = VERSION;
        frame[1] = SET_HOME_ASSISTANT;
        assert!(matches!(dispatch(&store, &frame, &mut output), Err(Error::TooLarge)));
    }
}
