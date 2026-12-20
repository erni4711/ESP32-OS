use core::ffi::c_int;
use konsole::start::Speicher;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use desktop::hati::{MAX_ADMIN_SETTINGS_BYTES, MAX_FOLDER_BYTES, MAX_STORED_GRID_BYTES, Store, admin_api_request};
use desktop::hati_admin_auth::{Auth, RequestAccess};
use esp_idf_svc::http::Method;
use esp_idf_svc::http::server::{Configuration, EspHttpConnection, EspHttpServer, Request};
use esp_idf_svc::sys::EspError;
use esp_idf_svc::tls::X509;

mod eapp;
pub use eapp::register_transport as register_eapp_transport;

const CERTIFICATE_KEY: &str = "hati_cert";
const PRIVATE_KEY_KEY: &str = "hati_key";
const ADDRESS_KEY: &str = "hati_ip";
const FINGERPRINT_KEY: &str = "hati_fp";
const MAX_CERTIFICATE_BYTES: usize = 2048;
const MAX_PRIVATE_KEY_BYTES: usize = 1024;
const MAX_REQUEST_BODY_BYTES: usize = MAX_STORED_GRID_BYTES;
const RETRY_DELAY: Duration = Duration::from_secs(30);

unsafe extern "C" {
    fn esp32os_hati_generate_identity(
        ip: *const u8,
        certificate: *mut u8,
        certificate_capacity: usize,
        certificate_len: *mut usize,
        private_key: *mut u8,
        private_key_capacity: usize,
        private_key_len: *mut usize,
        fingerprint: *mut u8,
    ) -> c_int;
}

struct Identity {
    certificate: Vec<u8>,
    private_key: Vec<u8>,
    fingerprint: String,
}

pub fn start() {
    if let Err(error) = std::thread::Builder::new().name("hati_https".into()).stack_size(12 * 1024).spawn(service_loop)
    {
        log::error!("HATi admin: could not start service thread: {error}");
    }
}

fn service_loop() {
    loop {
        let state = kern::wlan::zustand();
        if !state.verbunden || state.ip == [0; 4] {
            std::thread::sleep(Duration::from_secs(1));
            continue;
        }

        match serve(state.ip) {
            Ok(()) => {}
            Err(error) => {
                log::error!("HATi admin: service stopped: {error}");
                std::thread::sleep(RETRY_DELAY);
            }
        }
    }
}

fn serve(ip: [u8; 4]) -> Result<(), String> {
    let identity = load_or_create_identity(ip)?;
    desktop::konfig::hati_admin_pin().map_err(str::to_owned)?;
    let fingerprint = identity.fingerprint.clone();

    let configuration = Configuration {
        https_port: 443,
        max_sessions: 1,
        max_open_sockets: 2,
        max_uri_handlers: 10,
        session_timeout: Duration::from_secs(120),
        server_certificate: Some(server_pem(&identity.certificate)),
        private_key: Some(server_pem(&identity.private_key)),
        ..Default::default()
    };
    let mut server = EspHttpServer::new(&configuration).map_err(|error| error.to_string())?;
    register_handlers(&mut server, Arc::new(Store::device()), Arc::new(Mutex::new(Auth::default())), Arc::new(fingerprint))
        .map_err(|error| error.to_string())?;

    log::info!("HATi admin HTTPS listening on {}.{}.{}.{}:443", ip[0], ip[1], ip[2], ip[3]);
    loop {
        std::thread::sleep(Duration::from_secs(2));
        let state = kern::wlan::zustand();
        if state.verbunden && state.ip != ip {
            drop(server);
            return Ok(());
        }
    }
}

fn load_or_create_identity(ip: [u8; 4]) -> Result<Identity, String> {
    let nvs = crate::store::Nvs::open().map_err(|error| format!("could not open NVS: {error}"))?;
    let saved_ip = nvs.lesen(ADDRESS_KEY);
    let certificate = nvs.lesen(CERTIFICATE_KEY);
    let private_key = nvs.lesen(PRIVATE_KEY_KEY);
    let fingerprint = nvs.lesen(FINGERPRINT_KEY);

    if saved_ip.as_deref() == Some(ip.as_slice())
        && let (Some(certificate), Some(private_key), Some(fingerprint)) = (certificate, private_key, fingerprint)
        && valid_pem(&certificate, b"-----BEGIN CERTIFICATE-----")
        && valid_pem(&private_key, b"-----BEGIN")
        && fingerprint.len() == 32
    {
        let configured_fingerprint =
            hex_string(&fingerprint).ok_or_else(|| "stored certificate fingerprint is invalid".to_owned())?;
        if !desktop::konfig::hati_admin_fingerprint_setzen(&configured_fingerprint) {
            return Err("could not save certificate fingerprint in system settings".to_owned());
        }
        return Ok(Identity { certificate, private_key, fingerprint: configured_fingerprint });
    }

    let mut certificate = vec![0u8; MAX_CERTIFICATE_BYTES];
    let mut private_key = vec![0u8; MAX_PRIVATE_KEY_BYTES];
    let mut certificate_len = 0usize;
    let mut private_key_len = 0usize;
    let mut fingerprint = [0u8; 32];
    // SAFETY: all buffers are writable and their capacities are passed to C.
    let result = unsafe {
        esp32os_hati_generate_identity(
            ip.as_ptr(),
            certificate.as_mut_ptr(),
            certificate.len(),
            &mut certificate_len,
            private_key.as_mut_ptr(),
            private_key.len(),
            &mut private_key_len,
            fingerprint.as_mut_ptr(),
        )
    };
    if result != 0 {
        return Err(format!("could not create device certificate ({result})"));
    }
    if certificate_len >= certificate.len() || private_key_len >= private_key.len() {
        return Err("generated certificate data exceeded its buffer".to_owned());
    }
    certificate.truncate(certificate_len + 1);
    private_key.truncate(private_key_len + 1);
    let fingerprint_text = hex(&fingerprint);

    nvs.schreiben(CERTIFICATE_KEY, &certificate);
    nvs.schreiben(PRIVATE_KEY_KEY, &private_key);
    nvs.schreiben(ADDRESS_KEY, &ip);
    nvs.schreiben(FINGERPRINT_KEY, &fingerprint);
    if nvs.lesen(CERTIFICATE_KEY).as_deref() != Some(certificate.as_slice())
        || nvs.lesen(PRIVATE_KEY_KEY).as_deref() != Some(private_key.as_slice())
        || nvs.lesen(ADDRESS_KEY).as_deref() != Some(ip.as_slice())
        || nvs.lesen(FINGERPRINT_KEY).as_deref() != Some(fingerprint.as_slice())
    {
        return Err("could not persist device certificate in NVS".to_owned());
    }
    if !desktop::konfig::hati_admin_fingerprint_setzen(&fingerprint_text) {
        return Err("could not save certificate fingerprint in system settings".to_owned());
    }

    Ok(Identity { certificate, private_key, fingerprint: fingerprint_text })
}

fn server_pem(bytes: &[u8]) -> X509<'static> {
    // SAFETY: esp-idf-svc's HTTPS server copies PEM data into internal buffers in `new`.
    unsafe { std::mem::transmute(X509::pem_until_nul(bytes)) }
}

fn valid_pem(data: &[u8], prefix: &[u8]) -> bool {
    data.starts_with(prefix) && data.last() == Some(&0)
}

fn register_handlers(
    server: &mut EspHttpServer<'static>,
    store: Arc<Store>,
    auth: Arc<Mutex<Auth>>,
    fingerprint: Arc<String>,
) -> Result<(), EspError> {
    server.fn_handler("/admin", Method::Get, |request| {
        respond(request, 200, "text/html; charset=utf-8", include_bytes!("hati_admin.html"))
    })?;
    server.fn_handler("/hati_admin.js", Method::Get, |request| {
        respond(request, 200, "text/javascript; charset=utf-8", include_bytes!("hati_admin.js"))
    })?;
    server.fn_handler("/admin/status", Method::Get, move |request| {
        let pin_required = match desktop::konfig::hati_admin_pin() {
            Ok(pin) => pin.is_some(),
            Err(error) => {
                log::error!("HATi admin: {error}");
                return respond(request, 503, "application/json; charset=utf-8", br#"{"error":"Admin PIN settings unavailable"}"#);
            }
        };
        let body = format!(
            "{{\"online\":true,\"version\":\"{}\",\"certificate_sha256\":\"{}\",\"pin_required\":{}}}",
            env!("CARGO_PKG_VERSION"),
            fingerprint,
            pin_required
        );
        respond(request, 200, "application/json; charset=utf-8", body.as_bytes())
    })?;

    let api_auth = Arc::clone(&auth);
    let api_store = Arc::clone(&store);
    server.fn_handler("/admin/settings", Method::Get, move |request| {
        handle_api(request, "GET", &api_store, &api_auth, MAX_ADMIN_SETTINGS_BYTES)
    })?;
    let api_auth = Arc::clone(&auth);
    let api_store = Arc::clone(&store);
    server.fn_handler("/admin/settings", Method::Put, move |request| {
        handle_api(request, "PUT", &api_store, &api_auth, MAX_ADMIN_SETTINGS_BYTES)
    })?;

    let api_auth = Arc::clone(&auth);
    let api_store = Arc::clone(&store);
    server.fn_handler("/admin/tiles", Method::Get, move |request| {
        handle_api(request, "GET", &api_store, &api_auth, MAX_REQUEST_BODY_BYTES)
    })?;
    let api_auth = Arc::clone(&auth);
    let api_store = Arc::clone(&store);
    server.fn_handler("/admin/tiles", Method::Put, move |request| {
        handle_api(request, "PUT", &api_store, &api_auth, MAX_REQUEST_BODY_BYTES)
    })?;
    let api_auth = Arc::clone(&auth);
    let api_store = Arc::clone(&store);
    server.fn_handler("/admin/folders", Method::Get, move |request| {
        handle_api(request, "GET", &api_store, &api_auth, MAX_FOLDER_BYTES)
    })?;
    let api_auth = Arc::clone(&auth);
    let api_store = Arc::clone(&store);
    server.fn_handler("/admin/folders", Method::Put, move |request| {
        handle_api(request, "PUT", &api_store, &api_auth, MAX_FOLDER_BYTES)
    })?;
    let api_auth = Arc::clone(&auth);
    let api_store = Arc::clone(&store);
    server.fn_handler("/admin/gallery/browse", Method::Put, move |request| {
        handle_api(request, "PUT", &api_store, &api_auth, 4096)
    })?;
    Ok(())
}

fn handle_api(
    mut request: Request<&mut EspHttpConnection<'_>>,
    method: &str,
    store: &Store,
    auth: &Mutex<Auth>,
    body_limit: usize,
) -> Result<(), String> {
    let pin = match desktop::konfig::hati_admin_pin() {
        Ok(pin) => pin,
        Err(error) => {
            log::error!("HATi admin: {error}");
            return respond(request, 503, "application/json; charset=utf-8", br#"{"error":"Admin PIN settings unavailable"}"#);
        }
    };
    let access = auth.lock().unwrap_or_else(|error| error.into_inner()).authorize(
        pin, request.header("Authorization"), method, request.header("X-HATi-Admin"), Instant::now(),
    );
    match access {
        RequestAccess::Unauthorized => return respond(request, 401, "application/json; charset=utf-8", br#"{"error":"Incorrect admin PIN"}"#),
        RequestAccess::Locked => return respond(request, 429, "application/json; charset=utf-8", br#"{"error":"Too many attempts; try again in one minute"}"#),
        RequestAccess::MissingAdminHeader => return respond(request, 403, "application/json; charset=utf-8", br#"{"error":"Missing admin request header"}"#),
        RequestAccess::Allowed => {}
    }
    if request.uri().split('?').next() == Some("/admin/gallery/browse") {
        return respond(request, 503, "application/json; charset=utf-8",
            br#"{"error":"Gallery folder browsing requires the HATi Admin EApp"}"#);
    }

    let uri = request.uri().to_owned();
    let body = if method == "PUT" {
        match read_request_body(&mut request, body_limit) {
            Ok(body) => body,
            Err((status, message)) => {
                return respond(
                    request,
                    status,
                    "application/json; charset=utf-8",
                    format!("{{\"error\":\"{message}\"}}").as_bytes(),
                );
            }
        }
    } else {
        Vec::new()
    };
    let response = admin_api_request(store, method, &uri, &body);
    respond(request, response.status, "application/json; charset=utf-8", &response.body)
}

fn read_request_body(
    request: &mut Request<&mut EspHttpConnection<'_>>,
    limit: usize,
) -> Result<Vec<u8>, (u16, &'static str)> {
    let length = request.header("Content-Length").ok_or((411, "Content-Length is required"))?;
    let length = length.parse::<usize>().map_err(|_| (400, "invalid Content-Length"))?;
    if length > limit {
        return Err((413, "request body is too large"));
    }

    let mut body = Vec::with_capacity(length);
    let mut chunk = [0u8; 512];
    while body.len() < length {
        let chunk_len = chunk.len().min(length - body.len());
        let count = request.read(&mut chunk[..chunk_len]).map_err(|_| (400, "could not read request body"))?;
        if count == 0 {
            return Err((400, "request body ended early"));
        }
        body.extend_from_slice(&chunk[..count]);
    }
    Ok(body)
}

fn respond(
    request: Request<&mut EspHttpConnection<'_>>,
    status: u16,
    content_type: &str,
    body: &[u8],
) -> Result<(), String> {
    let headers = [
        ("Content-Type", content_type),
        ("Cache-Control", "no-store"),
        ("X-Content-Type-Options", "nosniff"),
        ("X-Frame-Options", "DENY"),
        (
            "Content-Security-Policy",
            "default-src 'self'; style-src 'unsafe-inline'; script-src 'self'; connect-src 'self'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'",
        ),
    ];
    let mut response =
        request.into_response(status, Some(status_text(status)), &headers).map_err(|error| error.to_string())?;
    let mut written = 0;
    while written < body.len() {
        let count = response.write(&body[written..]).map_err(|error| error.to_string())?;
        if count == 0 {
            return Err("HTTP response accepted a zero-byte write".to_owned());
        }
        written += count;
    }
    Ok(())
}

fn status_text(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        411 => "Length Required",
        413 => "Payload Too Large",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        _ => "Error",
    }
}

fn hex(data: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut output = String::with_capacity(data.len() * 2);
    for byte in data {
        output.push(DIGITS[(byte >> 4) as usize] as char);
        output.push(DIGITS[(byte & 0x0f) as usize] as char);
    }
    output
}

fn hex_string(data: &[u8]) -> Option<String> {
    (data.len() == 32).then(|| hex(data))
}
