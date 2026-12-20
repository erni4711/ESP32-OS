//! Home Assistant WebSocket transport; HTTPS verifies the server certificate.

use desktop::hati_ha::{Connection, MAX_MESSAGE_BYTES};
use std::ffi::{CString, c_char, c_int, c_void};

unsafe extern "C" {
    fn hati_ws_connect(url: *const c_char, ca: *const c_char) -> *mut c_void;
    fn esp32os_ws_connect(url: *const c_char, ca: *const c_char) -> *mut c_void;
    fn esp32os_ws_connect_controlled(
        url: *const c_char, ca: *const c_char, active: unsafe extern "C" fn(*mut c_void) -> c_int,
        context: *mut c_void, output: *mut *mut c_void,
    ) -> c_int;
    fn hati_ws_close(socket: *mut c_void);
    fn hati_ws_send(socket: *mut c_void, message: *mut c_char, len: c_int) -> c_int;
    fn hati_ws_receive(socket: *mut c_void, buffer: *mut c_char, capacity: c_int) -> c_int;
    fn esp32os_ws_send_controlled(
        socket: *mut c_void, message: *mut c_char, len: c_int,
        active: unsafe extern "C" fn(*mut c_void) -> c_int, context: *mut c_void,
    ) -> c_int;
    fn esp32os_ws_receive_controlled(
        socket: *mut c_void, buffer: *mut c_char, capacity: c_int,
        active: unsafe extern "C" fn(*mut c_void) -> c_int, context: *mut c_void,
    ) -> c_int;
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

struct NativeSocket {
    handle: *mut c_void,
    _ca: Option<CString>,
}

// The kernel serializes operations on each process-owned native socket.
unsafe impl Send for NativeSocket {}

impl Drop for NativeSocket {
    fn drop(&mut self) {
        unsafe { hati_ws_close(self.handle) };
    }
}

impl kern::native_websocket::Socket for NativeSocket {
    fn send(&mut self, data: &[u8]) -> Result<(), i32> {
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(data.len()).map_err(|_| -30)?;
        bytes.extend_from_slice(data);
        let result = unsafe { hati_ws_send(self.handle, bytes.as_mut_ptr().cast(), bytes.len() as c_int) };
        if result == 0 { Ok(()) } else { Err(-9) }
    }

    fn receive(&mut self, output: &mut [u8]) -> Result<usize, i32> {
        let result = unsafe { hati_ws_receive(self.handle, output.as_mut_ptr().cast(), output.len() as c_int) };
        if result < 0 { Err(-9) } else { Ok(result as usize) }
    }

    fn send_controlled(&mut self, data: &[u8], mut active: &dyn Fn() -> bool) -> Result<(), i32> {
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(data.len()).map_err(|_| -30)?;
        bytes.extend_from_slice(data);
        let result = unsafe {
            esp32os_ws_send_controlled(self.handle, bytes.as_mut_ptr().cast(), bytes.len() as c_int,
                websocket_active, (&mut active as *mut &dyn Fn() -> bool).cast())
        };
        if result == 0 { Ok(()) } else if result == -43 { Err(result) } else { Err(-9) }
    }

    fn receive_controlled(&mut self, output: &mut [u8], mut active: &dyn Fn() -> bool) -> Result<usize, i32> {
        let result = unsafe {
            esp32os_ws_receive_controlled(self.handle, output.as_mut_ptr().cast(), output.len() as c_int,
                websocket_active, (&mut active as *mut &dyn Fn() -> bool).cast())
        };
        if result == -43 { Err(result) } else if result < 0 { Err(-9) } else { Ok(result as usize) }
    }
}

fn native_connect(url: &str, ca: Option<&[u8]>) -> Result<Box<dyn kern::native_websocket::Socket>, i32> {
    if !kern::wlan::zustand().verbunden { return Err(-9); }
    let url = CString::new(url).map_err(|_| -33)?;
    let ca = ca.map(CString::new).transpose().map_err(|_| -33)?;
    let handle = unsafe { esp32os_ws_connect(url.as_ptr(), ca.as_ref().map_or(core::ptr::null(), |ca| ca.as_ptr())) };
    if handle.is_null() { return Err(-9); }
    Ok(Box::new(NativeSocket { handle, _ca: ca }))
}

unsafe extern "C" fn websocket_active(context: *mut c_void) -> c_int {
    let active = unsafe { &*context.cast::<&dyn Fn() -> bool>() };
    c_int::from(active())
}

fn native_connect_controlled(
    url: &str, ca: Option<&[u8]>, mut active: &dyn Fn() -> bool,
) -> Result<Box<dyn kern::native_websocket::Socket>, i32> {
    if !kern::wlan::zustand().verbunden { return Err(-9); }
    let url = CString::new(url).map_err(|_| -33)?;
    let ca = ca.map(CString::new).transpose().map_err(|_| -33)?;
    let mut handle = core::ptr::null_mut();
    let result = unsafe {
        esp32os_ws_connect_controlled(
            url.as_ptr(), ca.as_ref().map_or(core::ptr::null(), |ca| ca.as_ptr()), websocket_active,
            (&mut active as *mut &dyn Fn() -> bool).cast(), &mut handle,
        )
    };
    if result != 0 { return Err(if result < 0 { result } else { -9 }); }
    if handle.is_null() { return Err(-9); }
    Ok(Box::new(NativeSocket { handle, _ca: ca }))
}

pub fn register() {
    if !desktop::hati_ha::set_connector(connect) {
        kern::sys::debug_text("HATi: WebSocket connector was already registered");
    }
    if !kern::native_websocket::set_connector(native_connect) {
        kern::sys::debug_text("Native app: WebSocket connector was already registered");
    }
    if !kern::native_websocket::set_controlled_connector(native_connect_controlled) {
        kern::sys::debug_text("Native app: controlled WebSocket connector was already registered");
    }
}

/// Enable only the experimental, controlled native-app WebSocket transport.
pub fn register_eapp_async() -> bool {
    if !kern::native_websocket::set_controlled_connector(native_connect_controlled) {
        log::error!("Native app: controlled WebSocket connector registration failed");
        return false;
    }
    if !kern::native_async_websocket::enable_experimental() {
        log::error!("Native app: experimental WebSocket activation failed");
        return false;
    }
    kern::native_async_websocket::available()
}
