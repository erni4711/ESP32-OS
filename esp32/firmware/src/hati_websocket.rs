//! Home Assistant WebSocket transport; HTTPS verifies the server certificate.

use std::ffi::{CString, c_char, c_int, c_void};

unsafe extern "C" {
    fn esp32os_ws_connect_controlled(
        url: *const c_char, ca: *const c_char, active: unsafe extern "C" fn(*mut c_void) -> c_int,
        context: *mut c_void, output: *mut *mut c_void,
    ) -> c_int;
    fn hati_ws_close(socket: *mut c_void);
    fn esp32os_ws_set_streaming(socket: *mut c_void, enabled: c_int) -> c_int;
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
    fn esp32os_ws_receive_chunk_controlled(
        socket: *mut c_void, buffer: *mut c_char, capacity: c_int, length: *mut c_int, flags: *mut c_int,
        active: unsafe extern "C" fn(*mut c_void) -> c_int, context: *mut c_void,
    ) -> c_int;
}

struct NativeSocket {
    handle: *mut c_void,
    _ca: Option<CString>,
    trace: hati_core::websocket_diagnostics::Fragments,
}

fn trace_receive(data: &[u8], start: bool, end: bool) {
    let length = data.len();
    if option_env!("ESP32OS_TOUCH_EVENTS").is_some() && length != 0 {
        log::info!("[DEBUG-touch] stage=websocket boot_us={} kernel_us={} bytes={length} start={start} end={end}",
            crate::hw::now_us(), kern::zeit::nanos() / 1000);
        if start && end { trace_message(data, length); }
    }
}

fn trace_message(data: &[u8], length: usize) {
    if let Some(metadata) = hati_core::websocket_diagnostics::metadata(data) {
        log::info!("[DEBUG-touch] stage=websocket-message boot_us={} kernel_us={} bytes={length} type={} event={} entity={} entities={}",
            crate::hw::now_us(), kern::zeit::nanos() / 1000, metadata.kind, metadata.event,
            metadata.entity.unwrap_or("none"), metadata.entities);
    } else {
        log::info!("[DEBUG-touch] stage=websocket-message boot_us={} kernel_us={} bytes={length} type=unavailable event=unavailable entity=unavailable entities=unavailable",
            crate::hw::now_us(), kern::zeit::nanos() / 1000);
    }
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
        if result < 0 || result as usize > output.len() { Err(-9) } else {
            trace_receive(&output[..result as usize], true, true);
            Ok(result as usize)
        }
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
        if result == -43 { Err(result) } else if result < 0 || result as usize > output.len() { Err(-9) } else {
            trace_receive(&output[..result as usize], true, true);
            Ok(result as usize)
        }
    }

    fn receive_chunk_controlled(
        &mut self, output: &mut [u8], mut active: &dyn Fn() -> bool,
    ) -> Result<Option<kern::native_websocket::ReceiveChunk>, i32> {
        if !(4..=4096).contains(&output.len()) { return Err(-33); }
        let mut length = 0;
        let mut flags = 0;
        let result = unsafe {
            esp32os_ws_receive_chunk_controlled(
                self.handle, output.as_mut_ptr().cast(), output.len() as c_int, &mut length, &mut flags,
                websocket_active, (&mut active as *mut &dyn Fn() -> bool).cast(),
            )
        };
        match result {
            0 => Ok(None),
            1 if length >= 0 && length as usize <= output.len() && flags & !3 == 0 => {
                let data = &output[..length as usize];
                let start = flags & 1 != 0;
                let end = flags & 2 != 0;
                trace_receive(data, start, end);
                if start && end {
                    self.trace = Default::default();
                } else if option_env!("ESP32OS_TOUCH_EVENTS").is_some() {
                    match self.trace.push(data, start, end) {
                        Ok(Some((message, bytes))) => trace_message(message, bytes),
                        Ok(None) => {}
                        Err(()) => log::warn!("[DEBUG-touch] stage=websocket-message metadata unavailable: invalid chunk sequence"),
                    }
                    if end { self.trace = Default::default(); }
                }
                Ok(Some(kern::native_websocket::ReceiveChunk {
                    length: length as usize, start: flags & 1 != 0, end: flags & 2 != 0,
                }))
            }
            -43 => Err(result),
            _ => Err(-9),
        }
    }

    fn set_streaming(&mut self, enabled: bool) -> Result<(), i32> {
        let result = unsafe { esp32os_ws_set_streaming(self.handle, c_int::from(enabled)) };
        if result == 0 { Ok(()) } else if result == -33 { Err(result) } else { Err(-9) }
    }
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
    Ok(Box::new(NativeSocket { handle, _ca: ca, trace: Default::default() }))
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
