//! Home Assistant WebSocket transport; HTTPS verifies the server certificate.

use desktop::hati_ha::{Connection, MAX_MESSAGE_BYTES};
use std::ffi::{CString, c_char, c_int, c_void};

unsafe extern "C" {
    fn hati_ws_connect(url: *const c_char, ca: *const c_char) -> *mut c_void;
    fn hati_ws_close(socket: *mut c_void);
    fn hati_ws_send(socket: *mut c_void, message: *mut c_char, len: c_int) -> c_int;
    fn hati_ws_receive(socket: *mut c_void, buffer: *mut c_char, capacity: c_int) -> c_int;
}

struct Socket {
    handle: *mut c_void,
    buffer: Vec<u8>,
    _ca: Option<CString>,
}

// Each transport is owned and used by one worker thread.
unsafe impl Send for Socket {}

impl Drop for Socket {
    fn drop(&mut self) {
        // SAFETY: the handle is owned exclusively by this Socket.
        unsafe { hati_ws_close(self.handle) };
    }
}

impl Connection for Socket {
    fn send(&mut self, message: &str) -> Result<(), String> {
        if message.is_empty() || message.len() > 8 * 1024 {
            return Err("Invalid WebSocket message size".into());
        }
        let mut bytes = message.as_bytes().to_vec();
        // SAFETY: the buffer is writable, since the IDF transport masks it in place.
        if unsafe { hati_ws_send(self.handle, bytes.as_mut_ptr().cast(), bytes.len() as c_int) } != 0 {
            return Err("Home Assistant WebSocket send failed".into());
        }
        Ok(())
    }

    fn receive(&mut self) -> Result<Option<Vec<u8>>, String> {
        // SAFETY: the buffer and its length match and the handle is valid.
        let length =
            unsafe { hati_ws_receive(self.handle, self.buffer.as_mut_ptr().cast(), self.buffer.len() as c_int) };
        if length < 0 {
            return Err("Home Assistant WebSocket receive failed".into());
        }
        if length == 0 {
            return Ok(None);
        }
        let mut message = Vec::new();
        message.try_reserve_exact(length as usize).map_err(|_| "Not enough memory for WebSocket message")?;
        message.extend_from_slice(&self.buffer[..length as usize]);
        Ok(Some(message))
    }
}

fn connect(url: &str) -> Result<Box<dyn Connection>, String> {
    if !kern::wlan::zustand().verbunden {
        return Err("Wi-Fi is not connected".into());
    }
    let mut buffer = Vec::new();
    buffer.try_reserve_exact(MAX_MESSAGE_BYTES).map_err(|_| "Not enough memory for WebSocket buffer")?;
    buffer.resize(MAX_MESSAGE_BYTES, 0);
    let ca = if url.starts_with("https://") { crate::hati_ca::load()? } else { None };
    let url = CString::new(url).map_err(|_| "Invalid Home Assistant URL")?;
    // SAFETY: the URL is NUL-terminated and the C function returns an owned handle.
    let handle = unsafe { hati_ws_connect(url.as_ptr(), ca.as_ref().map_or(std::ptr::null(), |ca| ca.as_ptr())) };
    if handle.is_null() {
        return Err("Home Assistant WebSocket connection failed".into());
    }
    Ok(Box::new(Socket { handle, buffer, _ca: ca }))
}

pub fn register() {
    if !desktop::hati_ha::set_connector(connect) {
        kern::sys::debug_text("HATi: WebSocket connector was already registered");
    }
}
