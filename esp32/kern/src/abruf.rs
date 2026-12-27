//! Q2: Text über HTTPS abrufen (Wetter-App). Die Firmware meldet ihren
//! Abrufer an (esp_http_client mit Zertifikatsprüfung, wie das Update); am
//! PC setzen die Tests einen eigenen. Neue Verbindungen nur mit genug
//! internem RAM (M3, wie `netz`).

use crate::schloss::Mutex;
use std::sync::{Arc, OnceLock};

/// Maximale Antwortgrösse für authentifizierte Abrufe.
pub const MAX_BEARER_RESPONSE_BYTES: usize = 8 * 1024;
/// Home Assistant state documents can contain bounded weather forecast arrays.
pub const MAX_HATI_TEXT_BYTES: usize = 32 * 1024;
/// Maximum compressed size of a Home Assistant camera snapshot.
pub const MAX_HATI_IMAGE_BYTES: usize = 256 * 1024;

/// Ein HTTPS-Abruf: (HTTP-Status, Inhalt) oder verständlicher Fehler.
pub trait Abrufer: Send + Sync {
    fn text(&self, url: &str) -> Result<(i32, String), String>;

    /// Begrenzter HTTPS-Abruf mit Bearer-Authentifizierung.
    ///
    /// Redirects sollen von der Implementierung nicht verfolgt werden, damit
    /// ein Authorization-Header nicht an einen anderen Host weitergereicht wird.
    fn bearer_text(&self, _url: &str, _token: &str, _max_bytes: usize) -> Result<(i32, String), String> {
        Err(crate::sprache::t("Authenticated HTTPS is unavailable", "Authentifiziertes HTTPS ist nicht verfügbar")
            .into())
    }

    /// Home Assistant may explicitly use unencrypted HTTP on a trusted network.
    fn hati_bearer_text(&self, url: &str, token: &str, max_bytes: usize) -> Result<(i32, String), String> {
        self.bearer_text(url, token, max_bytes)
    }

    fn hati_bearer_bytes(&self, _url: &str, _token: &str, _max_bytes: usize) -> Result<(i32, Vec<u8>), String> {
        Err("Authenticated image retrieval is unavailable".into())
    }
}

static ABRUFER: OnceLock<Box<dyn Abrufer>> = OnceLock::new();

/// Abrufer anmelden (Firmware bzw. Test, einmal).
pub fn abrufer_setzen(a: Box<dyn Abrufer>) -> bool {
    crate::kern_abschnitt(|| ABRUFER.set(a).is_ok())
}

/// Text holen. Ohne Abrufer (kein WLAN-Treiber) oder ohne internen RAM
/// für TLS: Fehler in Worten.
pub fn text(url: &str) -> Result<(i32, String), String> {
    request(|a| a.text(url))
}

/// Begrenzten, authentifizierten Text über HTTPS abrufen.
pub fn bearer_text(url: &str, token: &str, max_bytes: usize) -> Result<(i32, String), String> {
    validate_bearer_request(url, token, max_bytes, false)?;
    request(|a| a.bearer_text(url, token, max_bytes))
}

/// Home Assistant request: an explicit `http://` URL permits plaintext credentials.
pub fn hati_bearer_text(url: &str, token: &str, max_bytes: usize) -> Result<(i32, String), String> {
    validate_bearer_request_with_limit(url, token, max_bytes, true, MAX_HATI_TEXT_BYTES)?;
    request(|a| a.hati_bearer_text(url, token, max_bytes))
}

/// Bounded binary response for explicitly configured Home Assistant connections.
pub fn hati_bearer_bytes(url: &str, token: &str, max_bytes: usize) -> Result<(i32, Vec<u8>), String> {
    validate_bearer_request_with_limit(url, token, max_bytes, true, MAX_HATI_IMAGE_BYTES)?;
    request(|a| a.hati_bearer_bytes(url, token, max_bytes))
}

fn request<T>(f: impl FnOnce(&dyn Abrufer) -> Result<T, String>) -> Result<T, String> {
    let Some(a) = ABRUFER.get() else {
        return Err(crate::sprache::t("No network", "Kein Netzwerk").into());
    };
    let frei =
        crate::prozess::intern_frei().min(crate::netz::TEST_INTERN_FREI.load(std::sync::atomic::Ordering::Relaxed));
    if frei < crate::netz::NETZ_RESERVE_INTERN {
        return Err(
            crate::sprache::t("Not enough memory for a connection", "Zu wenig Speicher für eine Verbindung").into()
        );
    }
    // Geschützt wie Update und Sockets: ein Zwangsbeenden während TLS darf
    // den Faden nicht in esp_http_client/mbedTLS/lwIP anhalten (Sperren,
    // Socket, Puffer im Heap des Programms) – er endet nach dem Abruf
    crate::geschuetzt(|| f(a.as_ref()))
}

fn validate_bearer_request(url: &str, token: &str, max_bytes: usize, allow_http: bool) -> Result<(), String> {
    validate_bearer_request_with_limit(url, token, max_bytes, allow_http, MAX_BEARER_RESPONSE_BYTES)
}

fn validate_bearer_request_with_limit(url: &str, token: &str, max_bytes: usize, allow_http: bool, limit: usize) -> Result<(), String> {
    if !(url.starts_with("https://") || allow_http && url.starts_with("http://"))
        || url.bytes().any(|byte| byte.is_ascii_control() || byte.is_ascii_whitespace())
    {
        return Err(
            crate::sprache::t("A valid HTTPS URL is required", "Eine gültige HTTPS-Adresse ist erforderlich").into()
        );
    }
    if token.is_empty() || !token.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(crate::sprache::t("Invalid Home Assistant token", "Ungültiges Home-Assistant-Token").into());
    }
    if !(1..=limit).contains(&max_bytes) {
        return Err(crate::sprache::t("Invalid response size limit", "Ungültige Antwortgrössenbegrenzung").into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bearer_requests_require_https_safe_tokens_and_bounded_responses() {
        assert!(validate_bearer_request("https://ha.example/api/states/sensor.temp", "token", 1024, false).is_ok());
        assert!(validate_bearer_request("http://ha.example/api/states/sensor.temp", "token", 1024, false).is_err());
        assert!(validate_bearer_request("https://ha.example/\nmalformed", "token", 1024, false).is_err());
        assert!(
            validate_bearer_request("https://ha.example/api/states/sensor.temp", "bad\r\ntoken", 1024, false).is_err()
        );
        assert!(validate_bearer_request("https://ha.example/api/states/sensor.temp", "token", 0, false).is_err());
        assert!(
            validate_bearer_request(
                "https://ha.example/api/states/sensor.temp",
                "token",
                MAX_BEARER_RESPONSE_BYTES + 1,
                false
            )
            .is_err()
        );
    }

    #[test]
    fn home_assistant_opt_in_allows_http_without_weakening_generic_bearer_requests() {
        assert!(validate_bearer_request("http://ha.example/api/states/sensor.temp", "token", 1024, true).is_ok());
        assert!(validate_bearer_request("http://ha.example/api/states/sensor.temp", "token", 1024, false).is_err());
        assert!(validate_bearer_request("ftp://ha.example/api", "token", 1024, true).is_err());
    }

    #[test]
    fn image_limit_does_not_expand_text_limit() {
        let url = "https://ha.example/api/camera_proxy/camera.front";
        assert!(validate_bearer_request_with_limit(url, "token", MAX_HATI_IMAGE_BYTES, false, MAX_HATI_IMAGE_BYTES).is_ok());
        assert!(validate_bearer_request_with_limit(url, "token", MAX_HATI_IMAGE_BYTES + 1, false, MAX_HATI_IMAGE_BYTES).is_err());
        assert!(validate_bearer_request(url, "token", MAX_HATI_IMAGE_BYTES, false).is_err());
        assert!(validate_bearer_request_with_limit(url, "token", MAX_HATI_TEXT_BYTES, true, MAX_HATI_TEXT_BYTES).is_ok());
        assert!(validate_bearer_request_with_limit(url, "token", MAX_HATI_TEXT_BYTES + 1, true, MAX_HATI_TEXT_BYTES).is_err());
        assert!(validate_bearer_request(url, "token", MAX_HATI_TEXT_BYTES, false).is_err());
    }
}

/// Ein Abruf in einem eigenen Faden des Programms: Es zeichnet, rollt und
/// antwortet auf Tippen, während er läuft.
pub struct Nebenher<T>(Arc<Mutex<Option<T>>>);

/// So viel Stapel (KB) braucht TLS.
pub const STAPEL_TLS: usize = 192;

impl<T: Send + 'static> Nebenher<T> {
    /// `f` wartet auf das Netz und braucht dafür `stapel_kb` Stapel. Gibt es
    /// keinen Platz für einen Faden, läuft es gleich hier.
    pub fn neu(stapel_kb: usize, f: impl FnOnce() -> T + Send + 'static) -> Nebenher<T> {
        let platz = Arc::new(Mutex::new(None));
        // (kommt der Faden nicht zustande, ist `f` noch hier)
        let f = Arc::new(Mutex::new(Some(f)));
        let (ziel, arbeit) = (platz.clone(), f.clone());
        let los = move || {
            let f = arbeit.lock().unwrap_or_else(|e| e.into_inner()).take();
            if let Some(f) = f {
                let neu = f();
                *ziel.lock().unwrap_or_else(|e| e.into_inner()) = Some(neu);
            }
        };
        if crate::sys::faden(stapel_kb, Box::new(los)) < 0 {
            let f = f.lock().unwrap_or_else(|e| e.into_inner()).take();
            let neu = f.map(|f| f());
            *platz.lock().unwrap_or_else(|e| e.into_inner()) = neu;
        }
        Nebenher(platz)
    }

    /// Das Ergebnis, sobald es da ist (einmal).
    pub fn fertig(&self) -> Option<T> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).take()
    }
}
