//! Home Assistant authentication and state subscription handshake.
use alloc::string::String;
use crate::ha::{self, MessageHeader};

pub const SUBSCRIPTION: u64 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandshakeError {
    NoMemory,
    Protocol(&'static str),
}

impl HandshakeError {
    pub fn message(self) -> &'static str {
        match self {
            Self::NoMemory => "Not enough memory for Home Assistant handshake",
            Self::Protocol(message) => message,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    AwaitChallenge,
    AwaitAuthentication,
    AwaitSubscription,
    Ready,
}

pub struct Handshake {
    phase: Phase,
}

impl Default for Handshake {
    fn default() -> Self {
        Self { phase: Phase::AwaitChallenge }
    }
}

impl Handshake {
    pub fn ready(&self) -> bool {
        self.phase == Phase::Ready
    }

    /// The caller provides a bounded deadline and sends any returned message.
    /// The token is used only while generating the authentication message.
    pub fn accept(&mut self, message: &MessageHeader, token: &str) -> Result<Option<String>, HandshakeError> {
        match self.phase {
            Phase::AwaitChallenge if *message == MessageHeader::AuthRequired => {
                let message = ha::auth_message(token).map_err(|error| match error {
                    ha::ProtocolError::NoMemory => HandshakeError::NoMemory,
                    _ => HandshakeError::Protocol("Invalid Home Assistant token"),
                })?;
                self.phase = Phase::AwaitAuthentication;
                Ok(Some(message))
            }
            Phase::AwaitChallenge => Err(HandshakeError::Protocol("Home Assistant did not request authentication")),
            Phase::AwaitAuthentication if *message == MessageHeader::AuthOk => {
                let message = ha::subscribe_message(SUBSCRIPTION).map_err(|error| match error {
                    ha::ProtocolError::NoMemory => HandshakeError::NoMemory,
                    _ => HandshakeError::Protocol("Invalid subscription"),
                })?;
                self.phase = Phase::AwaitSubscription;
                Ok(Some(message))
            }
            Phase::AwaitAuthentication => Err(HandshakeError::Protocol("Home Assistant authentication failed")),
            Phase::AwaitSubscription if *message == (MessageHeader::Result { id: SUBSCRIPTION, success: true }) => {
                self.phase = Phase::Ready;
                Ok(None)
            }
            Phase::AwaitSubscription => Err(HandshakeError::Protocol("Home Assistant subscription failed")),
            Phase::Ready => Err(HandshakeError::Protocol("Home Assistant handshake already completed")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handshake_requires_authentication_and_matching_subscription() {
        let mut handshake = Handshake::default();
        assert_eq!(handshake.accept(&MessageHeader::AuthOk, "token"),
            Err(HandshakeError::Protocol("Home Assistant did not request authentication")));
        assert!(handshake.accept(&MessageHeader::AuthRequired, "").is_err());
        let auth = handshake.accept(&MessageHeader::AuthRequired, "token").unwrap().unwrap();
        assert_eq!(serde_json::from_str::<serde_json::Value>(&auth).unwrap()["access_token"], "token");
        let token: String = (b'!'..=b'~').map(char::from).collect();
        let escaped = ha::auth_message(&token).unwrap();
        assert_eq!(serde_json::from_str::<serde_json::Value>(&escaped).unwrap()["access_token"], token);
        let token = "\\".repeat(255);
        let escaped = ha::auth_message(&token).unwrap();
        assert_eq!(serde_json::from_str::<serde_json::Value>(&escaped).unwrap()["access_token"], token);
        let subscribe = handshake.accept(&MessageHeader::AuthOk, "unused").unwrap().unwrap();
        assert_eq!(serde_json::from_str::<serde_json::Value>(&subscribe).unwrap()["id"], SUBSCRIPTION);
        assert!(handshake.accept(&MessageHeader::Result { id: 2, success: true }, "unused").is_err());
        assert!(!handshake.ready());
        assert_eq!(handshake.accept(&MessageHeader::Result { id: SUBSCRIPTION, success: true }, "unused"), Ok(None));
        assert!(handshake.ready());
        assert!(handshake.accept(&MessageHeader::AuthOk, "unused").is_err());
    }
}
