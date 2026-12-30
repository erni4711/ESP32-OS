//! Experimental HTTPS transport; registration is controlled by eapp selection.
use super::{Configuration, Duration, EspError, EspHttpConnection, EspHttpServer, Method, Request};
use esp_idf_svc::handle::RawHandle;
use esp32os_http_wire::{
    FramingError, Header, decode_response_headers, encode_request_head, encoded_request_len, request_body_length,
};
use std::sync::{Arc, Mutex, mpsc};

static LIFECYCLE: kern::native_https::TransportLifecycle = kern::native_https::TransportLifecycle::new();

/// Register the native app's HTTPS transport without starting a listener.
pub fn register_transport() -> bool {
    if esp_idf_svc::sys::CONFIG_LOG_MAXIMUM_LEVEL > 3 {
        log::error!("eapp HTTPS: refusing registration with ESP-IDF debug logging enabled");
        return false;
    }
    kern::native_https::set_streaming_transport(kern::native_https::Transport { start, stop })
}

fn start(listener: u32, encoded_names: &[u8]) -> Result<(), i32> {
    let names = decode_response_headers(encoded_names).map_err(|_| -33)?;
    let mut owned = Vec::new();
    owned.try_reserve_exact(names.clone().count()).map_err(|_| -30)?;
    for header in names {
        let mut name = String::new();
        name.try_reserve_exact(header.name.len()).map_err(|_| -30)?;
        name.push_str(header.name);
        owned.push(name);
    }
    use esp_idf_svc::sys;
    let mut previous = unsafe { sys::esp_pthread_get_default_config() };
    let status = unsafe { sys::esp_pthread_get_cfg(&mut previous) };
    if status == sys::ESP_ERR_NOT_FOUND as i32 {
        previous = unsafe { sys::esp_pthread_get_default_config() };
    } else if status != sys::ESP_OK {
        log::error!("eapp HTTPS: cannot read pthread configuration ({status})");
        return Err(-9);
    }
    let mut config = previous;
    config.inherit_cfg = false;
    config.stack_alloc_caps = sys::MALLOC_CAP_SPIRAM | sys::MALLOC_CAP_8BIT;
    let status = unsafe { sys::esp_pthread_set_cfg(&config) };
    if status != sys::ESP_OK {
        log::error!("eapp HTTPS: cannot configure PSRAM thread stack ({status})");
        return Err(-30);
    }
    let result = LIFECYCLE.start(listener, move |ready, stop| worker(listener, Arc::new(owned), ready, stop));
    let status = unsafe { sys::esp_pthread_set_cfg(&previous) };
    if status != sys::ESP_OK {
        log::error!("eapp HTTPS: cannot restore pthread configuration ({status})");
        if result.is_ok() {
            if let Err(error) = LIFECYCLE.stop(listener) {
                log::error!("eapp HTTPS: cannot stop listener after configuration failure ({error})");
            }
        }
        return Err(-9);
    }
    result
}

fn stop(listener: u32) -> Result<(), i32> {
    LIFECYCLE.stop(listener)
}

fn worker(
    listener: u32, names: Arc<Vec<String>>, ready: mpsc::SyncSender<Result<(), i32>>, stop: mpsc::Receiver<()>,
) {
    let mut ip = loop {
        match stop.recv_timeout(Duration::from_secs(1)) {
            Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                let _ = ready.send(Err(kern::native::UNSUPPORTED));
                return;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        let state = kern::wlan::zustand();
        if state.verbunden && state.ip != [0; 4] {
            break state.ip;
        }
    };
    let remote = Arc::new(Mutex::new(desktop::fern_admin::AdminRemote::default()));
    let mut server = match create_server(ip, listener, &names, &remote) {
        Ok(server) => server,
        Err(error) => {
            log::error!("eapp HTTPS: listener start failed: {error}");
            let _ = ready.send(Err(-9));
            return;
        }
    };
    if ready.send(Ok(())).is_err() { return; }
    loop {
        match stop.recv_timeout(Duration::from_secs(2)) {
            Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => return,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        remote.lock().expect("Admin remote lock").expire();
        let state = kern::wlan::zustand();
        if state.verbunden && state.ip == ip { continue; }
        drop(server);
        *remote.lock().expect("Admin remote lock") = desktop::fern_admin::AdminRemote::default();
        loop {
            match stop.recv_timeout(Duration::from_secs(2)) {
                Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => return,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            let state = kern::wlan::zustand();
            if !state.verbunden || state.ip == [0; 4] { continue; }
            match create_server(state.ip, listener, &names, &remote) {
                Ok(restarted) => {
                    server = restarted;
                    ip = state.ip;
                    break;
                }
                Err(error) => log::error!("eapp HTTPS: listener restart failed: {error}"),
            }
        }
    }
}

fn create_server(
    ip: [u8; 4], listener: u32, names: &Arc<Vec<String>>,
    remote: &Arc<Mutex<desktop::fern_admin::AdminRemote>>,
) -> Result<EspHttpServer<'static>, String> {
    let identity = super::load_or_create_identity(ip)?;
    let config = Configuration {
        https_port: 443,
        max_sessions: 1,
        max_open_sockets: 2,
        max_uri_handlers: 5,
        max_resp_headers: esp32os_http_wire::MAX_HEADERS + 1,
        uri_match_wildcard: true,
        session_timeout: Duration::from_secs(120),
        task_caps: esp_idf_svc::sys::MALLOC_CAP_SPIRAM | esp_idf_svc::sys::MALLOC_CAP_8BIT,
        server_certificate: Some(super::server_pem(&identity.certificate)),
        private_key: Some(super::server_pem(&identity.private_key)),
        ..Default::default()
    };
    let mut server = EspHttpServer::new(&config).map_err(|error| error.to_string())?;
    for (method, name) in [
        (Method::Get, "GET"), (Method::Post, "POST"), (Method::Put, "PUT"),
        (Method::Delete, "DELETE"), (Method::Patch, "PATCH"),
    ] {
        let names = Arc::clone(names);
        let remote = Arc::clone(remote);
        server.fn_handler("/*", method, move |request| handle_request(request, listener, name, &names, &remote))
            .map_err(|error: EspError| error.to_string())?;
    }
    Ok(server)
}

unsafe extern "C" fn reject_recv(
    _: esp_idf_svc::sys::httpd_handle_t, _: i32, _: *mut core::ffi::c_char, _: usize, _: i32,
) -> i32 {
    esp_idf_svc::sys::HTTPD_SOCK_ERR_FAIL
}

fn prevent_drain(request: &mut Request<&mut EspHttpConnection<'_>>) -> Result<(), String> {
    let raw = request.connection().handle();
    let socket = unsafe { esp_idf_svc::sys::httpd_req_to_sockfd(raw) };
    if socket < 0 { return Err("HTTPS request has no socket".into()); }
    let server = unsafe { (*raw).handle };
    let result = unsafe { esp_idf_svc::sys::httpd_sess_set_recv_override(server, socket, Some(reject_recv)) };
    if result != esp_idf_svc::sys::ESP_OK as i32 {
        log::error!("eapp HTTPS: cannot prevent unread request drain ({result})");
        let shutdown = unsafe { esp_idf_svc::sys::lwip_shutdown(socket, esp_idf_svc::sys::SHUT_RD as i32) };
        if shutdown != 0 { return Err("Cannot stop rejected HTTPS request body".into()); }
    }
    Ok(())
}

fn reject_unread(
    mut request: Request<&mut EspHttpConnection<'_>>, status: u16, body: &'static [u8],
) -> Result<(), String> {
    prevent_drain(&mut request)?;
    let headers = [("Content-Type", "text/plain"), ("Cache-Control", "no-store"), ("Connection", "close")];
    let mut response = request.into_response(status, Some(super::status_text(status)), &headers)
        .map_err(|error| error.to_string())?;
    let mut offset = 0;
    while offset < body.len() {
        let count = response.write(&body[offset..]).map_err(|error| error.to_string())?;
        if count == 0 { return Err("HTTP response accepted a zero-byte write".into()); }
        offset += count;
    }
    Ok(())
}

fn client_alive(socket: i32) -> Result<bool, i32> {
    let mut byte = 0u8;
    let flags = (esp_idf_svc::sys::MSG_PEEK | esp_idf_svc::sys::MSG_DONTWAIT) as i32;
    let count = unsafe { esp_idf_svc::sys::lwip_recv(socket, core::ptr::from_mut(&mut byte).cast(), 1, flags) };
    if count > 0 { return Ok(true); }
    if count == 0 { return Ok(false); }
    let error = std::io::Error::last_os_error();
    match error.kind() {
        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted => Ok(true),
        std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionAborted
        | std::io::ErrorKind::NotConnected => Ok(false),
        _ => Err(-9),
    }
}

fn header_present(raw: *mut esp_idf_svc::sys::httpd_req_t, name: &core::ffi::CStr) -> Result<bool, String> {
    let mut value = [0; 1];
    let result = unsafe {
        esp_idf_svc::sys::httpd_req_get_hdr_value_str(raw, name.as_ptr(), value.as_mut_ptr(), value.len())
    };
    match result {
        esp_idf_svc::sys::ESP_OK | esp_idf_svc::sys::ESP_ERR_HTTPD_RESULT_TRUNC => Ok(true),
        esp_idf_svc::sys::ESP_ERR_NOT_FOUND => Ok(false),
        _ => Err("Cannot inspect HTTPS request framing".into()),
    }
}

fn handle_request(
    mut request: Request<&mut EspHttpConnection<'_>>, listener: u32, method: &str, names: &[String],
    remote: &Mutex<desktop::fern_admin::AdminRemote>,
) -> Result<(), String> {
    let raw = request.connection().handle();
    if raw.is_null() { return Err("HTTPS request is unavailable".into()); }
    // The request and its parsed length remain valid for this handler.
    let parsed_length = unsafe { (*raw).content_len };
    let content_length = match request.header("Content-Length") {
        Some(value) => Some(value),
        None if header_present(raw, c"Content-Length")? => Some(""),
        None => None,
    };
    let length = match request_body_length(
        method, content_length, header_present(raw, c"Transfer-Encoding")?, parsed_length,
    ) {
        Ok(length) => length,
        Err(FramingError::Unsupported) => return reject_unread(request, 400, b"Unsupported request framing"),
        Err(FramingError::LengthRequired) => return reject_unread(request, 411, b"Content-Length required"),
        Err(FramingError::Invalid) => return reject_unread(request, 400, b"Invalid request framing"),
        Err(FramingError::TooLarge) => return reject_unread(request, 413, b"Request body is too large"),
    };
    let socket = unsafe { esp_idf_svc::sys::httpd_req_to_sockfd(raw) };
    if socket < 0 {
        return super::respond(request, 503, "text/plain", b"Connection unavailable");
    }
    let mut headers = Vec::new();
    if headers.try_reserve_exact(names.len()).is_err() {
        return reject_unread(request, 503, b"Request header allocation failed");
    }
    for name in names {
        if let Some(value) = request.header(name) {
            headers.push(Header { name, value });
        }
    }
    let mut frame = Vec::new();
    let total = match encoded_request_len(method, request.uri(), &headers, length) {
        Ok(length) => length,
        Err(_) => return reject_unread(request, 400, b"Invalid request metadata"),
    };
    let head_len = total - length;
    if frame.try_reserve_exact(head_len).is_err() {
        return reject_unread(request, 503, b"Request allocation failed");
    }
    frame.resize(head_len, 0);
    let size = match encode_request_head(method, request.uri(), &headers, length, &mut frame) {
        Ok(size) => size,
        Err(_) => return reject_unread(request, 400, b"Invalid request metadata"),
    };
    let timeout = if request.uri().split('?').next() == Some("/admin/gallery/browse") { 120_000 } else { 30_000 };
    let pending = match kern::native_https::BROKER.enqueue_request_head(listener, &frame[..size], total, timeout) {
        Ok(pending) => pending,
        Err(-35) => return reject_unread(request, 503, b"Server busy"),
        Err(_) => return reject_unread(request, 503, b"Service unavailable"),
    };
    drop(frame);
    let mut received = 0;
    let mut chunk = [0; 512];
    loop {
        match pending.wait_input(&mut || client_alive(socket)) {
            Ok(kern::native_https::InputAction::Response) => break,
            Ok(kern::native_https::InputAction::Stream) => {
                if received < length { prevent_drain(&mut request)?; }
                let (status, metadata, expected) = pending.stream_head().map_err(|error| error.to_string())?;
                let decoded = decode_response_headers(&metadata).map_err(|_| "Invalid response headers".to_owned())?;
                let mut outgoing = Vec::new();
                outgoing.try_reserve_exact(decoded.clone().count() + usize::from(received < length))
                    .map_err(|_| "Response header allocation failed".to_owned())?;
                outgoing.extend(decoded.map(|header| (header.name, header.value)));
                if received < length { outgoing.push(("Connection", "close")); }
                let mut output = request.into_response(status, Some(super::status_text(status)), &outgoing)
                    .map_err(|error| error.to_string())?;
                let mut sent = 0usize;
                let mut data = [0u8; 1024];
                loop {
                    let size = pending.read_stream(&mut data, &mut || client_alive(socket))
                        .map_err(|error| format!("HTTPS response stream failed ({error})"))?;
                    if size == 0 { break; }
                    let mut offset = 0;
                    while offset < size {
                        let written = output.write(&data[offset..size]).map_err(|error| error.to_string())?;
                        if written == 0 { return Err("HTTP response accepted a zero-byte write".to_owned()); }
                        offset += written;
                    }
                    sent += size;
                }
                if expected != kern::native_https::STREAM_LENGTH_UNKNOWN && sent != expected {
                    return Err("Truncated HTTPS response stream".to_owned());
                }
                return Ok(());
            }
            Ok(kern::native_https::InputAction::ReadBody { capacity }) => {
                let limit = chunk.len().min(capacity);
                let count = match request.read(&mut chunk[..limit]) {
                    Ok(count) if count > 0 => count,
                    _ => return reject_unread(request, 400, b"Could not read request body"),
                };
                received += count;
                match pending.push_body(&chunk[..count]) {
                    Ok(()) | Err(-35) => {}
                    Err(error) => {
                        log::error!("eapp HTTPS: body delivery failed ({error})");
                        return reject_unread(request, 503, b"Service unavailable");
                    }
                }
            }
            Err(kern::native_https::CANCELLED) => {
                prevent_drain(&mut request)?;
                return Err("HTTPS client disconnected".to_owned());
            }
            Err(-38) => return reject_unread(request, 504, b"Service timed out"),
            Err(_) => return reject_unread(request, 503, b"Service unavailable"),
        }
    }
    if received < length { prevent_drain(&mut request)?; }
    let response = match pending.wait_checked(&mut || client_alive(socket)) {
        Ok(response) => response,
        Err(kern::native_https::CANCELLED) => return Err("HTTPS client disconnected".to_owned()),
        Err(-38) => return super::respond(request, 504, "text/plain", b"Service timed out"),
        Err(_) => return super::respond(request, 503, "text/plain", b"Service unavailable"),
    };
    if matches!(response.status, 204 | 205 | 304) && !response.body.is_empty() {
        return super::respond(request, 500, "text/plain", b"Invalid response");
    }
    let decoded = match decode_response_headers(&response.metadata) {
        Ok(decoded) => decoded,
        Err(_) => return super::respond(request, 500, "text/plain", b"Invalid response headers"),
    };
    if esp32os_http_wire::is_screenshot_response(
        method, request.uri(), length, response.status, response.body.len(), decoded,
    ) {
        return crate::screenshot_http::screenshot(request);
    }
    if received == length && esp32os_http_wire::is_remote_response(
        method, request.uri(), length, response.status, response.body.len(), decoded,
    ) {
        return handle_remote(request, &response.body, remote);
    }
    let mut outgoing = Vec::new();
    if outgoing.try_reserve_exact(decoded.clone().count() + usize::from(received < length)).is_err() {
        return super::respond(request, 503, "text/plain", b"Response header allocation failed");
    }
    outgoing.extend(decoded.map(|header| (header.name, header.value)));
    if received < length {
        outgoing.push(("Connection", "close"));
    }
    let mut output = request.into_response(response.status, Some(super::status_text(response.status)), &outgoing)
        .map_err(|error| error.to_string())?;
    let mut offset = 0;
    while offset < response.body.len() {
        let count = output.write(&response.body[offset..]).map_err(|error| error.to_string())?;
        if count == 0 { return Err("HTTP response accepted a zero-byte write".to_owned()); }
        offset += count;
    }
    Ok(())
}

fn handle_remote(
    request: Request<&mut EspHttpConnection<'_>>, body: &[u8],
    remote: &Mutex<desktop::fern_admin::AdminRemote>,
) -> Result<(), String> {
    use desktop::fern_admin::Error;
    let step = request.uri() == "/admin/remote/step";
    let jpeg = if step {
        match crate::hardware_jpeg::scanout(55) {
            Ok(image) => image,
            Err(error) => {
                log::warn!("Admin remote hardware JPEG unavailable: {error}");
                None
            }
        }
    } else {
        None
    };
    let mut remote = remote.lock().expect("Admin remote lock");
    let result = match request.uri() {
        "/admin/remote/start" if body.is_empty() => {
            let mut random = [0u8; 16];
            unsafe { esp_idf_svc::sys::esp_fill_random(random.as_mut_ptr().cast(), random.len()); }
            let id = super::hex(&random);
            remote.start(id.clone()).map(|(width, height)| {
                ("application/json", format!("{{\"id\":\"{id}\",\"width\":{width},\"height\":{height}}}").into_bytes())
            })
        }
        "/admin/remote/step" => remote.step(body).map(|data| ("application/octet-stream", data.to_vec())),
        "/admin/remote/close" => std::str::from_utf8(body).map_err(|_| Error::Invalid)
            .and_then(|id| remote.close(id)).map(|()| ("application/json", b"{}".to_vec())),
        _ => Err(Error::Invalid),
    };
    drop(remote);
    match result {
        Ok((content_type, data)) if step => {
            match jpeg {
                Some(image) => super::respond(request, 200, "image/jpeg", image.bytes()),
                None => super::respond(request, 200, content_type, &data),
            }
        }
        Ok((content_type, data)) => super::respond(request, 200, content_type, &data),
        Err(Error::Invalid) => super::respond(request, 400, "text/plain", b"Invalid remote request"),
        Err(Error::Ended | Error::OutOfOrder) => super::respond(request, 409, "text/plain", b"Remote session ended or was replaced"),
        Err(Error::Capture(error)) => {
            log::error!("Admin remote screen capture failed: {error}");
            super::respond(request, 503, "text/plain", b"Remote screen capture failed")
        }
    }
}
