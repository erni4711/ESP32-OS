//! Client for the experimental Services admin settings operations.

use alloc::string::{String, ToString};
use crate::document_client::Transport;
use crate::document_wire::{self, MAX_FRAME, VERSION};
use crate::service_settings::{GET_HOME_ASSISTANT, SET_HOME_ASSISTANT};
use crate::settings::{MAX_ADMIN_SETTINGS_BYTES, parse_admin_home_assistant_settings};

#[derive(Debug, PartialEq, Eq)]
pub struct HomeAssistantStatus {
    pub url: String,
    pub token_configured: bool,
}

#[derive(Debug)]
pub enum Failure<E> {
    Invalid(&'static str),
    TooLarge,
    Transport(E),
    Remote(i32),
    Protocol,
}

#[derive(Debug)]
pub struct Error<E> {
    pub failure: Failure<E>,
    /// An update may have been stored despite a failed reply or storage error.
    pub commit_uncertain: bool,
}

pub struct Client<T> {
    transport: T,
}

impl<T: Transport> Client<T> {
    pub fn new(transport: T) -> Self { Self { transport } }
    pub fn into_transport(self) -> T { self.transport }

    fn exchange(&mut self, frame: &[u8], response: &mut [u8; MAX_FRAME], write: bool) -> Result<usize, Error<T::Error>> {
        let error = |failure, commit_uncertain| Error { failure, commit_uncertain };
        let length = self.transport.exchange(frame, response).map_err(|e| error(Failure::Transport(e), write))?;
        let bytes = response.get(..length).ok_or_else(|| error(Failure::Protocol, write))?;
        let (status, body) = document_wire::decode_response(bytes, frame[1])
            .ok_or_else(|| error(Failure::Protocol, write))?;
        if status != 0 {
            if status == -33 && body == b"Home Assistant token is required" {
                return Err(error(Failure::Invalid("Home Assistant token is required"), write));
            }
            return if status < 0 {
                Err(error(Failure::Remote(status), write))
            } else {
                Err(error(Failure::Protocol, write))
            };
        }
        let size = body.len();
        response.copy_within(document_wire::RESPONSE_HEADER..document_wire::RESPONSE_HEADER + size, 0);
        Ok(size)
    }

    pub fn home_assistant(&mut self) -> Result<HomeAssistantStatus, Error<T::Error>> {
        let mut response = [0; MAX_FRAME];
        let size = self.exchange(&[VERSION, GET_HOME_ASSISTANT], &mut response, false)?;
        let value: serde_json::Value = serde_json::from_slice(&response[..size])
            .map_err(|_| Error { failure: Failure::Protocol, commit_uncertain: false })?;
        let object = value.as_object().filter(|object| object.len() == 2)
            .ok_or(Error { failure: Failure::Protocol, commit_uncertain: false })?;
        let url = object.get("home_assistant_url").and_then(serde_json::Value::as_str)
            .ok_or(Error { failure: Failure::Protocol, commit_uncertain: false })?;
        let token_configured = object.get("home_assistant_token_configured").and_then(serde_json::Value::as_bool)
            .ok_or(Error { failure: Failure::Protocol, commit_uncertain: false })?;
        Ok(HomeAssistantStatus { url: url.to_string(), token_configured })
    }

    pub fn update_home_assistant(&mut self, body: &[u8]) -> Result<(), Error<T::Error>> {
        if body.len() > MAX_ADMIN_SETTINGS_BYTES {
            return Err(Error { failure: Failure::TooLarge, commit_uncertain: false });
        }
        parse_admin_home_assistant_settings(body)
            .map_err(|detail| Error { failure: Failure::Invalid(detail), commit_uncertain: false })?;
        let mut frame = [0; MAX_FRAME];
        frame[0] = VERSION;
        frame[1] = SET_HOME_ASSISTANT;
        frame[2..2 + body.len()].copy_from_slice(body);
        let mut response = [0; MAX_FRAME];
        let size = self.exchange(&frame[..2 + body.len()], &mut response, true)?;
        if &response[..size] != b"{\"success\":true}" {
            return Err(Error { failure: Failure::Protocol, commit_uncertain: true });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;
    use crate::service_settings::{self, Store};

    #[derive(Default)]
    struct Loopback {
        value: core::cell::RefCell<Option<Vec<u8>>>,
        lose_reply: bool,
    }
    impl Store for Loopback {
        type Error = i32;
        fn read_home_assistant(&self, out: &mut [u8]) -> Result<Option<usize>, i32> {
            let value = self.value.borrow();
            let Some(value) = value.as_ref() else { return Ok(None) };
            out[..value.len()].copy_from_slice(value);
            Ok(Some(value.len()))
        }
        fn write_home_assistant(&self, value: &[u8]) -> Result<(), i32> {
            *self.value.borrow_mut() = Some(value.into());
            Ok(())
        }
    }
    impl Transport for Loopback {
        type Error = i32;
        fn exchange(&mut self, request: &[u8], output: &mut [u8]) -> Result<usize, i32> {
            let result = match service_settings::dispatch(self, request, output) {
                Ok(size) => size,
                Err(service_settings::Error::Invalid(detail)) =>
                    document_wire::encode_response(output, request[1], -33, detail.as_bytes()).ok_or(-9)?,
                Err(_) => return Err(-9),
            };
            if self.lose_reply { return Err(-38); }
            Ok(result)
        }
    }
    #[test]
    fn status_updates_and_lost_replies_use_the_real_dispatch() {
        let mut transport = Loopback::default();
        {
            let mut client = Client::new(&mut transport);
            assert!(!client.home_assistant().unwrap().token_configured);
            client.update_home_assistant(br#"{"home_assistant_url":"https://ha.test","home_assistant_token":"private-token"}"#).unwrap();
            let status = client.home_assistant().unwrap();
            assert_eq!(status.url, "https://ha.test");
            assert!(status.token_configured);
            assert!(matches!(client.update_home_assistant(b"invalid"), Err(Error { failure: Failure::Invalid(_), commit_uncertain: false })));
        }
        transport.lose_reply = true;
        let mut client = Client::new(&mut transport);
        let error = client.update_home_assistant(br#"{"clear":true}"#).unwrap_err();
        assert!(matches!(error.failure, Failure::Transport(-38)));
        assert!(error.commit_uncertain);
        assert_eq!(transport.value.borrow().as_deref(), Some(&br#"["",""]"#[..]));
        transport.lose_reply = false;
        let mut client = Client::new(&mut transport);
        assert!(matches!(
            client.update_home_assistant(br#"{"home_assistant_url":"https://ha.test"}"#),
            Err(Error { failure: Failure::Invalid("Home Assistant token is required"), .. })
        ));
    }
}
