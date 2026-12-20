//! Home Assistant transport adapter for the HATi panel.

use std::sync::OnceLock;

pub use hati_core::ha::*;

/// Device-specific WebSocket connection. HTTPS connections verify the server.
/// The implementation owns the socket and must close it when dropped.
pub trait Connection: Send {
    fn send(&mut self, message: &str) -> Result<(), String>;
    fn receive(&mut self) -> Result<Option<Vec<u8>>, String>;
}

pub type Connector = fn(&str) -> Result<Box<dyn Connection>, String>;
static CONNECTOR: OnceLock<Connector> = OnceLock::new();

pub fn set_connector(connector: Connector) -> bool {
    CONNECTOR.set(connector).is_ok()
}

pub fn connect(base_url: &str) -> Result<Box<dyn Connection>, String> {
    let connector = CONNECTOR.get().ok_or_else(|| "Home Assistant WebSocket is unavailable".to_owned())?;
    connector(base_url)
}
