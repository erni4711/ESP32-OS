#![cfg_attr(not(test), no_std)]
#![cfg_attr(not(test), no_main)]

extern crate alloc;
mod gallery_browser;
use alloc::{format, vec, vec::Vec};
use esp32os_app::http_wire::{self, Header, RequestHead};
use esp32os_app::{App, ClockWithSleep, Error, HttpsListener, HttpsRequest, Result};
use hati_core::document_client::Transport;
use hati_core::{admin, admin_api, admin_documents, admin_security};
use hati_ipc::{DocumentTransport, Events};

#[cfg(not(test))]
#[global_allocator]
static ALLOCATOR: esp32os_app::AppAllocator = esp32os_app::AppAllocator::new();

esp32os_app::entry!(run);

#[cfg(test)]
mod integration_tests;

const HTML: &[u8] = include_bytes!("../../../../firmware/src/hati_admin.html");
const SCRIPT: &[u8] = include_bytes!("../../../../firmware/src/hati_admin.js");
const CAMERA_SCRIPT: &[u8] = include_bytes!("../../../../firmware/src/hati_admin_camera.js");
const TILE_SCRIPT: &[u8] = include_bytes!("../../../../firmware/src/hati_admin_tiles.js");
const REMOTE_HTML: &[u8] = include_bytes!("../../../../firmware/src/hati_admin_remote.html");
const REMOTE_SCRIPT: &[u8] = include_bytes!("../../../../firmware/src/hati_admin_remote.js");
const JSON: &str = "application/json; charset=utf-8";
const HTML_TYPE: &str = "text/html; charset=utf-8";
const CSP: &str = "default-src 'self'; style-src 'unsafe-inline'; script-src 'self'; connect-src 'self'; img-src 'self' blob:; base-uri 'none'; frame-ancestors 'none'; form-action 'self'";

enum Body {
    Static(&'static [u8]),
    Owned(Vec<u8>),
    Stream { epoch: u64, catalog: u32, length: u32, cached: bool },
    LiveStream { epoch: u64, catalog: u32 },
}

impl Body {
    fn bytes(&self) -> &[u8] {
        match self {
            Self::Static(bytes) => bytes,
            Self::Owned(bytes) => bytes,
            Self::Stream { .. } | Self::LiveStream { .. } => &[],
        }
    }
}

struct Response {
    status: u16,
    content_type: &'static str,
    body: Body,
}

fn error(status: u16, body: &'static [u8]) -> Response {
    Response { status, content_type: JSON, body: Body::Static(body) }
}

fn unavailable() -> Response {
    error(503, br#"{"error":"HATi Services unavailable"}"#)
}

fn path(uri: &str) -> &str {
    uri.split_once('?').map_or(uri, |(path, _)| path)
}

fn header<'a>(head: &RequestHead<'a>, name: &str) -> Option<&'a str> {
    head.headers.filter(|header| header.name.eq_ignore_ascii_case(name)).map(|header| header.value).next()
}

fn static_route(method: &str, uri: &str) -> Option<Response> {
    match (method, path(uri)) {
        ("GET", "/admin") => Some(Response { status: 200, content_type: HTML_TYPE, body: Body::Static(HTML) }),
        ("GET", "/admin/remote") => Some(Response { status: 200, content_type: HTML_TYPE, body: Body::Static(REMOTE_HTML) }),
        ("GET", "/hati_admin_remote.js") => Some(Response {
            status: 200, content_type: "text/javascript; charset=utf-8", body: Body::Static(REMOTE_SCRIPT),
        }),
        ("GET", "/hati_admin.js") => {
            Some(Response { status: 200, content_type: "text/javascript; charset=utf-8", body: Body::Static(SCRIPT) })
        }
        ("GET", "/hati_admin_camera.js") => Some(Response {
            status: 200,
            content_type: "text/javascript; charset=utf-8",
            body: Body::Static(CAMERA_SCRIPT),
        }),
        ("GET", "/hati_admin_tiles.js") => Some(Response {
            status: 200,
            content_type: "text/javascript; charset=utf-8",
            body: Body::Static(TILE_SCRIPT),
        }),
        (_, "/admin") => Some(error(404, br#"{"error":"not found"}"#)),
        (method, "/admin/status") if method != "GET" => Some(error(404, br#"{"error":"not found"}"#)),
        (method, "/admin/settings" | "/admin/tiles" | "/admin/folders") if matches!(method, "GET" | "PUT") => None,
        ("PUT", "/admin/gallery/browse") => None,
        ("PUT", "/admin/remote/start" | "/admin/remote/step" | "/admin/remote/close") => None,
        ("GET", "/admin/screenshot") => None,
        ("GET", "/admin/status") => None,
        _ => Some(error(404, br#"{"error":"not found"}"#)),
    }
}

fn screenshot_response() -> Response {
    Response { status: 204, content_type: "image/png", body: Body::Static(&[]) }
}

fn authorize<T: Transport>(transport: &mut T, head: &RequestHead<'_>) -> Option<Response> {
    let mut security = admin_security::Client::new(&mut *transport);
    if path(head.uri) == "/admin/status" {
        let Ok(pin_required) = security.pin_required() else { return Some(unavailable()) };
        let Ok(fingerprint) = security.fingerprint() else { return Some(unavailable()) };
        let Ok(fingerprint) = core::str::from_utf8(&fingerprint) else { return Some(unavailable()) };
        return Some(Response {
            status: 200,
            content_type: JSON,
            body: Body::Owned(
                format!(
                    "{{\"online\":true,\"version\":\"{}\",\"certificate_sha256\":\"{}\",\"pin_required\":{}}}",
                    env!("CARGO_PKG_VERSION"),
                    fingerprint,
                    pin_required,
                )
                .into_bytes(),
            ),
        });
    }
    match security.verify(header(head, "Authorization")) {
        Ok(admin::Access::Allowed) => {}
        Ok(admin::Access::Unauthorized) => return Some(error(401, br#"{"error":"Incorrect admin PIN"}"#)),
        Ok(admin::Access::Locked) => {
            return Some(error(429, br#"{"error":"Too many attempts; try again in one minute"}"#));
        }
        Err(_) => return Some(unavailable()),
    }
    if !admin::valid_request(head.method, header(head, "X-HATi-Admin")) {
        return Some(error(403, br#"{"error":"Missing admin request header"}"#));
    }
    None
}

fn service_route<T: Transport>(transport: &mut T, head: &RequestHead<'_>, body: &[u8]) -> Response {
    match admin_api::request(transport, head.method, head.uri, body) {
        Ok(admin_documents::Response { status, body }) => {
            Response { status, content_type: JSON, body: Body::Owned(body) }
        }
        Err(_) if head.method == "PUT" => {
            error(503, br#"{"error":"Service request failed; update may have been committed"}"#)
        }
        Err(_) => unavailable(),
    }
}

struct NoEvents;
impl Events for NoEvents {
    fn ui(&mut self, event: esp32os_app::Event) -> Result<()> {
        if event.kind == esp32os_app::EVENT_REDRAW { Ok(()) } else { Err(Error::INVALID) }
    }
    fn ipc(&mut self, _: esp32os_app::IpcMessage, _: &[u8]) -> Result<()> {
        Err(Error::INVALID)
    }
}

fn send(listener: &HttpsListener<'_>, request: u32, response: &Response) -> Result<()> {
    let mut headers = vec![
        Header { name: "Content-Type", value: response.content_type },
        Header { name: "Cache-Control", value: "no-store" },
        Header { name: "X-Content-Type-Options", value: "nosniff" },
        Header { name: "X-Frame-Options", value: "DENY" },
        Header { name: "Content-Security-Policy", value: CSP },
    ];
    if response.status == 204 && response.content_type == "image/png" {
        headers.push(Header { name: http_wire::SCREENSHOT_HEADER, value: http_wire::SCREENSHOT_VALUE });
    }
    if response.status == 200 && response.content_type == "application/x-esp32os-remote" {
        headers.push(Header { name: http_wire::REMOTE_HEADER, value: http_wire::REMOTE_VALUE });
    }
    let mut encoded = [0; 1024];
    let length = http_wire::encode_response_headers(&headers, &mut encoded).map_err(|_| Error::INVALID)?;
    let body = response.body.bytes();
    listener.begin_response(request, response.status, &encoded[..length], body.len())?;
    for (index, chunk) in body.chunks(8192).enumerate() {
        listener.write_response(request, (index * 8192) as u32, chunk)?;
    }
    listener.finish_response(request)
}

fn send_category<T: Transport>(
    listener: &HttpsListener<'_>, clock: &ClockWithSleep<'_>, request: u32, response: &Response,
    transport: &mut T, epoch: u64, catalog: u32, length: u32, cached: bool, live: bool,
) -> Result<()> {
    let mut headers = vec![
        Header { name: "Content-Type", value: response.content_type },
        Header { name: "Cache-Control", value: "no-store" },
        Header { name: "X-Content-Type-Options", value: "nosniff" },
        Header { name: "X-Frame-Options", value: "DENY" },
        Header { name: "Content-Security-Policy", value: CSP },
    ];
    if cached { headers.push(Header { name: "X-HATi-Discovery-Cache", value: "stale" }); }
    let mut encoded = [0; 1024];
    let size = http_wire::encode_response_headers(&headers, &mut encoded).map_err(|_| Error::INVALID)?;
    let body_length = if live { esp32os_app::HTTPS_STREAM_UNKNOWN_LENGTH } else { length as usize };
    if let Err(failure) = listener.begin_stream(request, response.status, &encoded[..size], body_length) {
        if failure != Error::NO_PEER && failure != Error::TIMEOUT && failure != Error::CANCELLED {
            send(listener, request, &error(503, br#"{"error":"Cannot start category stream"}"#))?;
        }
        return Err(failure);
    }
    let result = (|| {
        let mut offset = 0u32;
        let mut data = [0; 1024];
        let deadline = clock.monotonic_ns().saturating_add(110_000_000_000);
        while live || offset < length {
            if clock.monotonic_ns() >= deadline { return Err(Error::TIMEOUT); }
            let mut client = hati_core::gallery::MediaClient::new(&mut *transport);
            let (done, count) = if live {
                match client.live_read(epoch, catalog, offset, &mut data) {
                    Ok(result) => result,
                    Err(hati_core::gallery::MediaClientError::Remote(code)) if code == Error::BUSY.0 => {
                        clock.sleep_ms(10)?;
                        continue;
                    }
                    Err(_) => return Err(Error::IO),
                }
            } else {
                let (total, count) = if cached {
                    client.read_cached(catalog, offset, &mut data)
                } else {
                    client.catalog_bytes(epoch, catalog, offset, &mut data)
                }.map_err(|_| Error::IO)?;
                if total != length || count == 0 { return Err(Error::IO); }
                (offset + count as u32 == length, count)
            };
            if count == 0 && !done {
                clock.sleep_ms(10)?;
                continue;
            }
            loop {
                if count == 0 { break; }
                if clock.monotonic_ns() >= deadline { return Err(Error::TIMEOUT); }
                match listener.write_stream(request, offset, &data[..count]) {
                    Ok(()) => break,
                    Err(Error::BUSY) => clock.sleep_ms(5)?,
                    Err(error) => return Err(error),
                }
            }
            offset += count as u32;
            if done { break; }
        }
        listener.finish_stream(request)
    })();
    if result.is_err() {
        if let Err(error) = listener.abort_stream(request) {
            if error != Error::NO_PEER && error != Error::TIMEOUT && error != Error::CANCELLED {
                return Err(error);
            }
        }
    }
    result
}

fn read_body(
    listener: &HttpsListener<'_>,
    clock: &ClockWithSleep<'_>,
    request: HttpsRequest,
    head: &RequestHead<'_>,
) -> Result<Vec<u8>> {
    let mut body = Vec::new();
    body.try_reserve_exact(head.body_length).map_err(|_| Error(-30))?;
    body.resize(head.body_length, 0);
    if !body.is_empty() {
        listener.accept_body(request.id)?;
    }
    let mut at = 0;
    while at < body.len() {
        let end = (at + 8192).min(body.len());
        let offset = u32::try_from(head.body_offset + at).map_err(|_| Error::INVALID)?;
        let count = match listener.read(request.id, offset, &mut body[at..end]) {
            Ok(count) => count,
            Err(Error::EMPTY) => {
                clock.sleep_ms(20)?;
                continue;
            }
            Err(error) => return Err(error),
        };
        if count == 0 {
            return Err(Error::IO);
        }
        at += count;
    }
    Ok(body)
}

fn read_head_part(listener: &HttpsListener<'_>, request: HttpsRequest, offset: usize, output: &mut [u8]) -> Result<()> {
    let mut count = 0;
    while count < output.len() {
        let at = u32::try_from(offset + count).map_err(|_| Error::INVALID)?;
        let received = listener.read(request.id, at, &mut output[count..])?;
        if received == 0 {
            return Err(Error::INVALID);
        }
        count += received;
    }
    Ok(())
}

fn handle<'a>(
    app: &'a App<'a>,
    ipc: &esp32os_app::Ipc<'_>,
    listener: &HttpsListener<'_>,
    clock: &ClockWithSleep<'_>,
    request: HttpsRequest,
    next_id: &mut u32,
    browser: &mut gallery_browser::Browser,
) -> Result<()> {
    let mut bytes = [0; http_wire::MAX_REQUEST_HEAD];
    let total = request.length as usize;
    if total < http_wire::REQUEST_PREFIX {
        return send(listener, request.id, &error(400, br#"{"error":"Invalid request"}"#));
    }
    match read_head_part(listener, request, 0, &mut bytes[..http_wire::REQUEST_PREFIX]) {
        Ok(()) => {}
        Err(Error::INVALID) => return send(listener, request.id, &error(400, br#"{"error":"Invalid request"}"#)),
        Err(error) => return Err(error),
    }
    let head_len = match http_wire::request_head_len(&bytes[..http_wire::REQUEST_PREFIX], total) {
        Ok(length) => length,
        Err(_) => return send(listener, request.id, &error(400, br#"{"error":"Invalid request"}"#)),
    };
    match read_head_part(listener, request, http_wire::REQUEST_PREFIX, &mut bytes[http_wire::REQUEST_PREFIX..head_len])
    {
        Ok(()) => {}
        Err(Error::INVALID) => return send(listener, request.id, &error(400, br#"{"error":"Invalid request"}"#)),
        Err(error) => return Err(error),
    }
    let head = match http_wire::decode_request_head(&bytes[..head_len], total) {
        Ok(head) => head,
        Err(_) => return send(listener, request.id, &error(400, br#"{"error":"Invalid request"}"#)),
    };
    if let Some(response) = static_route(head.method, head.uri) {
        return send(listener, request.id, &response);
    }
    let peer = match ipc.discover("hati.documents.experimental", 1) {
        Ok(peer) => peer,
        Err(_) => return send(listener, request.id, &unavailable()),
    };
    let mut transport = match DocumentTransport::new(app, peer, *next_id, 5_000, NoEvents) {
        Ok(transport) => transport,
        Err(_) => return send(listener, request.id, &unavailable()),
    };
    let response = match authorize(&mut transport, &head) {
        Some(response) => response,
        None => {
            *next_id = transport.next_request_id();
            let body = if head.method == "PUT" {
                let limit = match path(head.uri) {
                    "/admin/settings" => hati_core::settings::MAX_ADMIN_SETTINGS_BYTES,
                    "/admin/folders" => hati_core::folders::MAX_FOLDER_BYTES,
                    "/admin/gallery/browse" => 4096,
                    "/admin/remote/start" | "/admin/remote/step" | "/admin/remote/close" => 4096,
                    _ => hati_core::documents::MAX_STORED_GRID_BYTES,
                };
                if head.body_length > limit {
                    return send(listener, request.id, &error(413, br#"{"error":"request body is too large"}"#));
                }
                match read_body(listener, clock, request, &head) {
                    Ok(body) => body,
                    Err(Error(-30)) => return send(listener, request.id, &unavailable()),
                    Err(error) => return Err(error),
                }
            } else {
                Vec::new()
            };
            if path(head.uri) == "/admin/screenshot" {
                screenshot_response()
            } else if matches!(head.uri, "/admin/remote/start" | "/admin/remote/step" | "/admin/remote/close") {
                Response { status: 200, content_type: "application/x-esp32os-remote", body: Body::Owned(body) }
            } else if path(head.uri) == "/admin/gallery/browse" {
                browser.request(app, &mut transport, clock.monotonic_ns(), &body)?
            } else {
                service_route(&mut transport, &head, &body)
            }
        }
    };
    let result = match response.body {
        Body::Stream { epoch, catalog, length, cached } => {
            let result = send_category(listener, clock, request.id, &response, &mut transport, epoch, catalog, length, cached, false);
            let released = browser.release(&mut transport);
            if released.is_err() { app.log("HATi Admin: Gallery stream lease release failed")?; }
            if result.is_err() { app.log("HATi Admin: Gallery category stream failed")?; }
            Ok(())
        }
        Body::LiveStream { epoch, catalog } => {
            let result = send_category(listener, clock, request.id, &response, &mut transport, epoch, catalog, 0, false, true);
            let released = browser.release(&mut transport);
            if released.is_err() { app.log("HATi Admin: Gallery stream lease release failed")?; }
            if result.is_err() { app.log("HATi Admin: Gallery category stream failed")?; }
            Ok(())
        }
        _ => send(listener, request.id, &response),
    };
    *next_id = transport.next_request_id();
    result
}

fn run<'a>(app: &'a App<'a>, arguments: &str) -> Result<()> {
    if !arguments.is_empty() {
        return Err(Error::INVALID);
    }
    #[cfg(not(test))]
    unsafe {
        ALLOCATOR.initialize(app)?;
    }
    let ipc = app.ipc()?;
    let clock = app.clock_with_sleep()?;
    let names = [Header { name: "Authorization", value: "" }, Header { name: "X-HATi-Admin", value: "" }];
    let mut encoded = [0; 128];
    let length = http_wire::encode_response_headers(&names, &mut encoded).map_err(|_| Error::INVALID)?;
    let listener = app.response_streaming_https_listener(&encoded[..length])?;
    ipc.publish("hati.admin.experimental", 1)?;
    let result = (|| -> Result<()> {
        app.log("HATi Admin ready (experimental)")?;
        let mut next_id = 1;
        let mut browser = gallery_browser::Browser::default();
        let mut next_expiry_check = 0;
        loop {
            let now = clock.monotonic_ns();
            if now >= next_expiry_check && browser.expired(now) {
                next_expiry_check = now.saturating_add(5_000_000_000);
                let released = if let Ok(peer) = ipc.discover("hati.documents.experimental", 1) {
                    if let Ok(mut transport) = DocumentTransport::new(app, peer, next_id, 5_000, NoEvents) {
                        let released = browser.release(&mut transport).is_ok();
                        next_id = transport.next_request_id();
                        released
                    } else {
                        false
                    }
                } else {
                    false
                };
                if !released {
                    app.log("HATi Admin: expired Gallery lease release failed")?;
                }
            }
            match listener.claim() {
                Ok(request) => {
                    if let Err(error) = handle(app, &ipc, &listener, &clock, request, &mut next_id, &mut browser) {
                        app.log("HATi Admin: request failed")?;
                        if error != Error::TIMEOUT && error != Error::NO_PEER && error != Error::CANCELLED {
                            return Err(error);
                        }
                    }
                }
                Err(Error::EMPTY) => clock.sleep_ms(20)?,
                Err(error) => return Err(error),
            }
        }
    })();
    if let Err(error) = listener.close() {
        app.log("HATi Admin: listener shutdown failed")?;
        return Err(error);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use hati_core::{document_wire, service_settings};

    struct Mock {
        access: u8,
        fail: Option<u8>,
        operations: Vec<u8>,
    }

    impl Transport for Mock {
        type Error = i32;
        fn exchange(&mut self, input: &[u8], output: &mut [u8]) -> core::result::Result<usize, i32> {
            let op = input[1];
            self.operations.push(op);
            if self.fail == Some(op) {
                return Err(-9);
            }
            let body: &[u8] = match op {
                admin_security::VERIFY => core::slice::from_ref(&self.access),
                admin_security::PIN_REQUIRED => &[1],
                admin_security::FINGERPRINT => &[b'a'; 64],
                service_settings::GET_HOME_ASSISTANT => {
                    br#"{"home_assistant_url":"","home_assistant_token_configured":false}"#
                }
                service_settings::SET_HOME_ASSISTANT => br#"{"success":true}"#,
                _ => return Err(-33),
            };
            document_wire::encode_response(output, op, 0, body).ok_or(-37)
        }
    }

    fn request(mock: &mut Mock, method: &str, uri: &str, headers: &[Header<'_>], body: &[u8]) -> Response {
        let mut frame = [0; 4096];
        let size = http_wire::encode_request(method, uri, headers, body, &mut frame).unwrap();
        let head = http_wire::decode_request_head(&frame[..size], size).unwrap();
        if let Some(response) = static_route(method, uri) {
            return response;
        }
        if let Some(response) = authorize(mock, &head) {
            return response;
        }
        if path(head.uri) == "/admin/screenshot" { screenshot_response() } else { service_route(mock, &head, body) }
    }

    #[test]
    fn authenticates_before_write_header_and_serves_status() {
        let mut mock = Mock { access: 0, fail: None, operations: vec![] };
        let page = request(&mut mock, "GET", "/admin", &[], &[]);
        assert_eq!(page.status, 200);
        assert!(
            page.body.bytes().windows(b"src=\"hati_admin.js\"".len()).any(|value| value == b"src=\"hati_admin.js\"")
        );
        let script = request(&mut mock, "GET", "/hati_admin.js", &[], &[]);
        assert_eq!(script.status, 200);
        assert_eq!(script.content_type, "text/javascript; charset=utf-8");
        assert_eq!(script.body.bytes(), SCRIPT);
        let camera_script = request(&mut mock, "GET", "/hati_admin_camera.js", &[], &[]);
        assert_eq!(camera_script.status, 200);
        assert_eq!(camera_script.body.bytes(), CAMERA_SCRIPT);
        let tile_script = request(&mut mock, "GET", "/hati_admin_tiles.js", &[], &[]);
        assert_eq!(tile_script.status, 200);
        assert_eq!(tile_script.body.bytes(), TILE_SCRIPT);
        assert_eq!(request(&mut mock, "POST", "/hati_admin_tiles.js", &[], &[]).status, 404);
        assert_eq!(request(&mut mock, "POST", "/hati_admin_camera.js", &[], &[]).status, 404);
        assert_eq!(request(&mut mock, "POST", "/hati_admin.js", &[], &[]).status, 404);
        assert!(CSP.contains("script-src 'self'"));
        assert!(mock.operations.is_empty());
        let status = request(&mut mock, "GET", "/admin/status", &[], &[]);
        assert_eq!(status.status, 200);
        assert!(
            status.body.bytes().windows(b"\"pin_required\":true".len()).any(|value| value == b"\"pin_required\":true")
        );
        assert_eq!(mock.operations, [35, 36]);
        mock.operations.clear();
        mock.access = 1;
        assert_eq!(request(&mut mock, "PUT", "/admin/settings", &[], b"{}").status, 401);
        assert_eq!(mock.operations, [34]);
        mock.operations.clear();
        mock.access = 0;
        assert_eq!(request(&mut mock, "PUT", "/admin/settings", &[], b"{}").status, 403);
        assert_eq!(mock.operations, [34]);
        mock.operations.clear();
        mock.access = 1;
        assert_eq!(request(&mut mock, "PUT", "/admin/gallery/browse", &[], b"{}").status, 401);
        assert_eq!(mock.operations, [admin_security::VERIFY]);
        mock.operations.clear();
        mock.access = 0;
        assert_eq!(request(&mut mock, "PUT", "/admin/gallery/browse", &[], b"{}").status, 403);
        assert_eq!(mock.operations, [admin_security::VERIFY]);
        assert_eq!(request(&mut mock, "GET", "/admin/gallery/browse", &[], &[]).status, 404);
        mock.access = 2;
        assert_eq!(request(&mut mock, "GET", "/admin/settings", &[], &[]).status, 429);
        assert_eq!(request(&mut mock, "GET", "/unknown", &[], &[]).status, 404);
    }

    #[test]
    fn screenshot_requires_the_same_admin_pin_as_other_data() {
        let mut mock = Mock { access: 1, fail: None, operations: vec![] };
        assert_eq!(request(&mut mock, "GET", "/admin/screenshot", &[], &[]).status, 401);
        assert_eq!(mock.operations, [admin_security::VERIFY]);
        mock.operations.clear();
        mock.access = 2;
        assert_eq!(request(&mut mock, "GET", "/admin/screenshot", &[], &[]).status, 429);
        mock.access = 0;
        let headers = [Header { name: "Authorization", value: "Bearer 0123" }];
        assert_eq!(request(&mut mock, "GET", "/admin/screenshot", &headers, &[]).status, 204);
        assert_eq!(request(&mut mock, "POST", "/admin/screenshot", &headers, &[]).status, 404);
        mock.fail = Some(admin_security::VERIFY);
        assert_eq!(request(&mut mock, "GET", "/admin/screenshot", &headers, &[]).status, 503);
    }

    #[test]
    fn services_failures_are_explicit_and_credentials_do_not_appear_in_replies() {
        let mut mock = Mock { access: 0, fail: None, operations: vec![] };
        let headers =
            [Header { name: "Authorization", value: "Bearer 0123" }, Header { name: "X-HATi-Admin", value: "1" }];
        let input = br#"{"home_assistant_url":"https://ha.test","home_assistant_token":"secret-token"}"#;
        let response = request(&mut mock, "PUT", "/admin/settings", &headers, input);
        assert_eq!(response.status, 200);
        assert!(!response.body.bytes().windows(4).any(|value| value == b"0123"));
        assert!(!response.body.bytes().windows(b"secret-token".len()).any(|value| value == b"secret-token"));
        assert_eq!(mock.operations, [admin_security::VERIFY, service_settings::SET_HOME_ASSISTANT]);
        mock.fail = Some(service_settings::SET_HOME_ASSISTANT);
        let failed = request(&mut mock, "PUT", "/admin/settings", &headers, input);
        assert_eq!(failed.status, 503);
        assert!(
            failed
                .body
                .bytes()
                .windows(b"may have been committed".len())
                .any(|value| value == b"may have been committed")
        );
        mock.fail = Some(admin_security::VERIFY);
        assert_eq!(request(&mut mock, "GET", "/admin/settings", &headers, &[]).status, 503);
    }
}
