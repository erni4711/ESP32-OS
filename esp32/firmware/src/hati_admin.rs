use core::ffi::c_int;
use konsole::start::Speicher;
use std::time::Duration;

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
        return Ok(Identity { certificate, private_key });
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

    Ok(Identity { certificate, private_key })
}

fn server_pem(bytes: &[u8]) -> X509<'static> {
    // SAFETY: esp-idf-svc's HTTPS server copies PEM data into internal buffers in `new`.
    unsafe { std::mem::transmute(X509::pem_until_nul(bytes)) }
}

fn valid_pem(data: &[u8], prefix: &[u8]) -> bool {
    data.starts_with(prefix) && data.last() == Some(&0)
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
        409 => "Conflict",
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
