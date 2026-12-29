//! Updates über WLAN (U1): GitHub-Release als `kern::aktualisierung::Quelle`.
//! Abfrage `https://api.github.com/repos/<REPO>/releases/latest`, Dateien
//! `esp32os.bin` und `esp32os.bin.sha256` des Releases; HTTPS immer mit
//! Zertifikatsprüfung (`komponenten/esp32os/update.c`).

use core::ffi::{c_char, c_int, c_void};
use kern::aktualisierung::{Fortschritt, abgebrochen};
use std::ffi::CString;

/// Release repository, per board ([`crate::board::UPDATE_REPO`]); override at
/// build time with `ESP32OS_UPDATE_REPO=owner/name`. Without one there are no
/// updates over Wi-Fi. Each board only takes its own files
/// ([`crate::board::DATEI_PRAEFIX`]: `esp32os.bin` resp.
/// `guition-esp32os.bin`, the same for the app store images).
pub const REPO: Option<&str> = match option_env!("ESP32OS_UPDATE_REPO") {
    Some(r) => Some(r),
    None => crate::board::UPDATE_REPO,
};

/// Development builds only (`ESP32OS_UPDATE_QUELLE=http://PC:PORT`): local
/// test source instead of GitHub – `<QUELLE>/releases/latest` answers like
/// the GitHub API, plain HTTP is allowed for it. `bauen_flashen.ps1
/// -Release` refuses every `ESP32OS_*` variable, so a release never has it.
pub const QUELLE: Option<&str> = option_env!("ESP32OS_UPDATE_QUELLE");

/// Updates and app store available (repository or local test source)?
pub fn verfuegbar() -> bool {
    REPO.is_some() || QUELLE.is_some()
}

/// Address of the newest release (GitHub API or the local test source).
fn neueste_url() -> Result<String, String> {
    match (QUELLE, REPO) {
        (Some(q), _) => Ok(format!("{}/releases/latest", q.trim_end_matches('/'))),
        (None, Some(r)) => Ok(format!("https://api.github.com/repos/{r}/releases/latest")),
        (None, None) => Err(kern::sprache::t("Updates are not available here.", "Updates gibt es hier nicht.").into()),
    }
}

unsafe extern "C" {
    fn esp32os_https_text(
        url: *const c_char,
        json: c_int,
        puffer: *mut c_char,
        max: c_int,
        status: *mut c_int,
    ) -> c_int;
    fn esp32os_https_bearer_text(
        url: *const c_char,
        authorization: *const c_char,
        ca: *const c_char,
        allow_http: c_int,
        binary: c_int,
        puffer: *mut c_char,
        max: c_int,
        status: *mut c_int,
    ) -> c_int;
    fn esp32os_https_bearer_controlled(
        url: *const c_char,
        authorization: *const c_char,
        ca: *const c_char,
        allow_http: c_int,
        binary: c_int,
        puffer: *mut c_char,
        max: c_int,
        status: *mut c_int,
        active: unsafe extern "C" fn(*mut c_void) -> c_int,
        context: *mut c_void,
    ) -> c_int;
    fn esp32os_https_bearer_stream(
        url: *const c_char,
        authorization: *const c_char,
        ca: *const c_char,
        allow_http: c_int,
        binary: c_int,
        max: c_int,
        status: *mut c_int,
        active: unsafe extern "C" fn(*mut c_void) -> c_int,
        headers: unsafe extern "C" fn(*mut c_void, c_int, i64) -> c_int,
        data: unsafe extern "C" fn(*mut c_void, *const c_void, c_int) -> c_int,
        context: *mut c_void,
    ) -> c_int;
    fn esp32os_https_public_stream(
        url: *const c_char,
        ca: *const c_char,
        allow_http: c_int,
        binary: c_int,
        max: c_int,
        status: *mut c_int,
        active: unsafe extern "C" fn(*mut c_void) -> c_int,
        headers: unsafe extern "C" fn(*mut c_void, c_int, i64) -> c_int,
        data: unsafe extern "C" fn(*mut c_void, *const c_void, c_int) -> c_int,
        context: *mut c_void,
    ) -> c_int;
    fn esp32os_ota_von_url(
        url: *const c_char,
        label: *const c_char,
        sha: *const u8,
        fortschritt: unsafe extern "C" fn(c_int, *mut c_void) -> c_int,
        kontext: *mut c_void,
    ) -> c_int;
    fn esp32os_boot_platz(aus: *mut c_char, n: c_int) -> c_int;
    fn esp32os_bild_von_url(
        url: *const c_char,
        label: *const c_char,
        sha: *const u8,
        fortschritt: unsafe extern "C" fn(c_int, *mut c_void) -> c_int,
        kontext: *mut c_void,
        startplatz: c_int,
    ) -> c_int;
    fn esp32os_bild_loeschen(label: *const c_char) -> c_int;
    fn esp32os_bild_vorhanden(label: *const c_char, fassung: *mut c_char) -> c_int;
}

/// Startplatz für den nächsten Neustart (sicher auch aus Fäden mit
/// PSRAM-Stapel, siehe update.c).
pub fn boot_platz() -> String {
    let mut b = [0 as c_char; 20];
    // SAFETY: Puffer und Länge passen.
    unsafe { esp32os_boot_platz(b.as_mut_ptr(), b.len() as c_int) };
    let t: Vec<u8> = b.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
    String::from_utf8_lossy(&t).into_owned()
}

/// Was ein negativer Fehler aus `esp32os_https_text` (negierter esp_err_t von
/// esp_http_client_open bzw. -1/-2 aus update.c) für den Nutzer heisst; die
/// Zahl steht nur im Log. Alle Sätze passen in eine Zeile (App-Store).
fn verbindungsfehler(n: c_int) -> &'static str {
    use kern::sprache::t;
    match n {
        // ESP_ERR_HTTP_CONNECT: Namensauflösung, TCP oder TLS gescheitert
        -0x7002 => t(
            "The server cannot be reached. Does this Wi-Fi have internet access?",
            "Der Server ist nicht erreichbar. Hat dieses WLAN Internet?",
        ),
        // ESP_ERR_HTTP_CONNECTING / ESP_ERR_HTTP_EAGAIN
        -0x7006 | -0x7007 => t("The server is not answering. Try again later.", "Der Server antwortet nicht. Versuche es später nochmals."),
        // zu viele Weiterleitungen, zu grosse Antwort
        -0x7001 | -2 | ZU_GROSS => unerwartet(),
        _ => unterbrochen(),
    }
}

fn unterbrochen() -> &'static str {
    kern::sprache::t("The connection was interrupted. Try again.", "Die Verbindung brach ab. Versuche es nochmals.")
}

fn unerwartet() -> &'static str {
    kern::sprache::t("Unexpected answer from the server. Try again later.", "Unerwartete Antwort vom Server. Versuche es später nochmals.")
}

/// Text zu einem HTTP-Status, mit dem es nicht weitergeht; die Zahl steht nur
/// im Log.
fn statusfehler(status: i32) -> String {
    log::warn!("UPDATE: HTTP {status}");
    match status {
        // GitHub zählt die Anfragen je Stunde und Anschluss
        403 | 429 => kern::sprache::t("Too many requests. Try again in an hour.", "Zu viele Anfragen. Versuche es in einer Stunde nochmals."),
        500..=599 => kern::sprache::t("The server has a problem. Try again later.", "Der Server hat eine Störung. Versuche es später nochmals."),
        _ => unerwartet(),
    }
    .into()
}

/// Die Prüfsumme fehlt oder ist unlesbar.
fn ungeprueft() -> String {
    kern::sprache::t("The download cannot be verified right now. Try again later.", "Der Download lässt sich gerade nicht prüfen. Versuche es später.").into()
}

/// Text zu Fehlern, die nur ein falscher Aufruf auslöst.
fn fehlgeschlagen() -> String {
    kern::sprache::t("Could not be installed. Try again.", "Liess sich nicht installieren. Versuche es nochmals.").into()
}

/// Antwort passte nicht in den Puffer (update.c, ESP32OS_ZU_GROSS).
const ZU_GROSS: c_int = -0x7F01;

/// Text über HTTPS holen: (HTTP-Status, Inhalt).
pub fn https_text(url: &str, json: bool) -> Result<(i32, String), String> {
    let u = CString::new(url).map_err(|_| kern::sprache::t("The address is not valid.", "Die Adresse ist ungültig.").to_string())?;
    // Über 16 KB: im PSRAM (Release-JSON mit Dateiliste wird gross). Z21:
    // passt die Antwort nicht, einmal mit 512 KB – nie still abgeschnitten
    let mut puffer = Vec::new();
    let mut status = 0;
    let mut n = ZU_GROSS;
    for groesse in [64 * 1024, 512 * 1024] {
        puffer = vec![0u8; groesse];
        // SAFETY: Puffer und Länge passen, Zeichenkette gültig.
        n = unsafe { esp32os_https_text(u.as_ptr(), c_int::from(json), puffer.as_mut_ptr().cast(), puffer.len() as c_int, &mut status) };
        if n != ZU_GROSS {
            break;
        }
    }
    if n < 0 {
        log::warn!("HTTPS: Fehler {n}");
        return Err(verbindungsfehler(n).into());
    }
    puffer.truncate(n as usize);
    // (ältere Nachrichten-Feeds kommen in ISO-8859-1 oder Windows-1252)
    Ok((status, desktop::musikinfo::fremder_text(&puffer)))
}

/// Bounded HTTPS text retrieval with a Bearer header. Redirects are not
/// followed so the credential cannot be forwarded to another host.
pub fn https_bearer_text(url: &str, token: &str, max_bytes: usize) -> Result<(i32, String), String> {
    authenticated_text(url, token, max_bytes, false)
}

fn authenticated_text(url: &str, token: &str, max_bytes: usize, allow_http: bool) -> Result<(i32, String), String> {
    let limit = if allow_http { kern::abruf::MAX_HATI_TEXT_BYTES } else { kern::abruf::MAX_BEARER_RESPONSE_BYTES };
    let (status, data) = authenticated_bytes(url, token, max_bytes, allow_http, limit, false)?;
    Ok((status, String::from_utf8_lossy(&data).into_owned()))
}

fn authenticated_bytes(url: &str, token: &str, max_bytes: usize, allow_http: bool, limit: usize, binary: bool) -> Result<(i32, Vec<u8>), String> {
    if !(url.starts_with("https://") || allow_http && url.starts_with("http://"))
        || url.bytes().any(|byte| byte.is_ascii_control() || byte.is_ascii_whitespace())
        || token.is_empty()
        || !token.bytes().all(|byte| byte.is_ascii_graphic())
        || !(1..=limit).contains(&max_bytes)
    {
        return Err(kern::sprache::t(
            "Invalid authenticated HTTP request",
            "Ungültige authentifizierte HTTP-Anfrage",
        )
        .into());
    }
    #[cfg(feature = "hati")]
    let ca = if url.starts_with("https://") { crate::hati_ca::load()? } else { None };
    #[cfg(not(feature = "hati"))]
    let ca: Option<CString> = None;
    let url = CString::new(url).map_err(|_| "URL".to_string())?;
    let authorization = CString::new(format!("Bearer {token}")).map_err(|_| "Authorization".to_string())?;
    let mut puffer = Vec::new();
    puffer.try_reserve_exact(max_bytes + 1).map_err(|_| "Not enough memory for authenticated response")?;
    puffer.resize(max_bytes + 1, 0);
    let mut status = 0;
    // SAFETY: strings are NUL-terminated; buffer and length match.
    let n = unsafe {
        esp32os_https_bearer_text(
            url.as_ptr(),
            authorization.as_ptr(),
            ca.as_ref().map_or(std::ptr::null(), |ca| ca.as_ptr()),
            c_int::from(allow_http),
            c_int::from(binary),
            puffer.as_mut_ptr().cast(),
            puffer.len() as c_int,
            &mut status,
        )
    };
    if n == -3 {
        if binary {
            return Err(kern::sprache::t("Camera image too large", "Kamerabild zu gross").into());
        }
        return Err(kern::sprache::t(
            "Authenticated response exceeds the size limit",
            "Authentifizierte Antwort überschreitet die Grössenbegrenzung",
        )
        .into());
    }
    if n < 0 {
        return Err(format!("{} ({n})", verbindungsfehler(n)));
    }
    puffer.truncate(n as usize);
    Ok((status, puffer))
}

pub fn native_authenticated_get(
    url: &str, token: &str, ca: Option<&[u8]>, image: bool, output: &mut [u8],
) -> Result<(u16, usize), i32> {
    native_authenticated_get_impl(url, token, ca, image, output, None)
}

pub fn native_authenticated_get_controlled(
    url: &str, token: &str, ca: Option<&[u8]>, image: bool, output: &mut [u8], active: &dyn Fn() -> bool,
) -> Result<(u16, usize), i32> {
    native_authenticated_get_impl(url, token, ca, image, output, Some(active))
}

struct StreamContext<'a> {
    active: &'a dyn Fn() -> bool,
    event: &'a mut dyn FnMut(kern::native_stream_http::Event<'_>) -> Result<(), i32>,
}

unsafe extern "C" fn native_stream_active(context: *mut c_void) -> c_int {
    let context = unsafe { &*context.cast::<StreamContext<'_>>() };
    c_int::from((context.active)())
}

unsafe extern "C" fn native_stream_headers(context: *mut c_void, status: c_int, _: i64) -> c_int {
    let context = unsafe { &mut *context.cast::<StreamContext<'_>>() };
    let Ok(status) = u16::try_from(status) else { return -33 };
    (context.event)(kern::native_stream_http::Event::Headers(status)).map_or_else(|error| error, |()| 0)
}

unsafe extern "C" fn native_stream_data(context: *mut c_void, bytes: *const c_void, len: c_int) -> c_int {
    if bytes.is_null() || !(1..=2048).contains(&len) { return -33; }
    let context = unsafe { &mut *context.cast::<StreamContext<'_>>() };
    let bytes = unsafe { core::slice::from_raw_parts(bytes.cast::<u8>(), len as usize) };
    (context.event)(kern::native_stream_http::Event::Data(bytes)).map_or_else(|error| error, |()| 0)
}

pub fn native_authenticated_get_streamed(
    url: &str, token: &str, ca: &[u8], image: bool, limit: usize, active: &dyn Fn() -> bool,
    event: &mut dyn FnMut(kern::native_stream_http::Event<'_>) -> Result<(), i32>,
) -> Result<(), i32> {
    if !kern::wlan::zustand().verbunden { return Err(-9); }
    let url = CString::new(url).map_err(|_| -33)?;
    let authorization = CString::new(format!("Bearer {token}")).map_err(|_| -33)?;
    let ca = (!ca.is_empty()).then(|| CString::new(ca)).transpose().map_err(|_| -33)?;
    let limit = c_int::try_from(limit).map_err(|_| -33)?;
    let mut status = 0;
    let mut context = StreamContext { active, event };
    // The C adapter calls these callbacks synchronously and retains no references.
    let result = unsafe {
        esp32os_https_bearer_stream(
            url.as_ptr(), authorization.as_ptr(), ca.as_ref().map_or(core::ptr::null(), |ca| ca.as_ptr()),
            1, c_int::from(image), limit, &mut status, native_stream_active, native_stream_headers,
            native_stream_data, (&mut context as *mut StreamContext<'_>).cast(),
        )
    };
    native_stream_result(result)
}

fn native_stream_result(result: c_int) -> Result<(), i32> {
    match result {
        0 => Ok(()),
        -3 => Err(-37),
        -30 | -33 | -34 | -35 | -36 | -38 | -43 => Err(result),
        _ => Err(-9),
    }
}

fn fallible_cstring(bytes: &[u8]) -> Result<CString, i32> {
    if bytes.contains(&0) { return Err(-33); }
    let mut buffer = Vec::new();
    buffer.try_reserve_exact(bytes.len().checked_add(1).ok_or(-30)?).map_err(|_| -30)?;
    buffer.extend_from_slice(bytes);
    buffer.push(0);
    CString::from_vec_with_nul(buffer).map_err(|_| -33)
}

pub fn native_public_get_streamed(
    url: &str, ca: &[u8], image: bool, limit: usize, active: &dyn Fn() -> bool,
    event: &mut dyn FnMut(kern::native_stream_http::Event<'_>) -> Result<(), i32>,
) -> Result<(), i32> {
    if !kern::wlan::zustand().verbunden { return Err(-9); }
    let url = fallible_cstring(url.as_bytes())?;
    let ca = if ca.is_empty() { None } else { Some(fallible_cstring(ca)?) };
    let limit = c_int::try_from(limit).map_err(|_| -33)?;
    let mut status = 0;
    let mut context = StreamContext { active, event };
    // The C adapter calls these callbacks synchronously and retains no references.
    let result = unsafe {
        esp32os_https_public_stream(
            url.as_ptr(), ca.as_ref().map_or(core::ptr::null(), |ca| ca.as_ptr()),
            1, c_int::from(image), limit, &mut status, native_stream_active, native_stream_headers,
            native_stream_data, (&mut context as *mut StreamContext<'_>).cast(),
        )
    };
    native_stream_result(result)
}

unsafe extern "C" fn native_get_active(context: *mut c_void) -> c_int {
    // The C adapter calls this synchronously and never retains the reference.
    let active = unsafe { &*(context.cast::<&dyn Fn() -> bool>()) };
    c_int::from(active())
}

fn native_authenticated_get_impl(
    url: &str, token: &str, ca: Option<&[u8]>, image: bool, output: &mut [u8],
    mut active: Option<&dyn Fn() -> bool>,
) -> Result<(u16, usize), i32> {
    if !kern::wlan::zustand().verbunden { return Err(-9); }
    let url = CString::new(url).map_err(|_| -33)?;
    let authorization = CString::new(format!("Bearer {token}")).map_err(|_| -33)?;
    let ca = ca.map(CString::new).transpose().map_err(|_| -33)?;
    let mut status = 0;
    let length = unsafe {
        let ca_ptr = ca.as_ref().map_or(core::ptr::null(), |ca| ca.as_ptr());
        match active.as_mut() {
            Some(active) => esp32os_https_bearer_controlled(
                url.as_ptr(), authorization.as_ptr(), ca_ptr, 1, c_int::from(image),
                output.as_mut_ptr().cast(), output.len() as c_int, &mut status, native_get_active,
                (active as *mut &dyn Fn() -> bool).cast(),
            ),
            None => esp32os_https_bearer_text(
                url.as_ptr(), authorization.as_ptr(), ca_ptr, 1, c_int::from(image),
                output.as_mut_ptr().cast(), output.len() as c_int, &mut status,
            ),
        }
    };
    if length == -3 { return Err(-37); }
    if matches!(length, -33 | -34 | -35) || length == kern::native_https::CANCELLED { return Err(length); }
    if length < 0 { return Err(-9); }
    let status = u16::try_from(status).map_err(|_| -9)?;
    Ok((status, length as usize))
}

/// Rückgabe ungleich 0: abbrechen.
unsafe extern "C" fn fortschritt_c(p: c_int, kontext: *mut c_void) -> c_int {
    // SAFETY: Kontext ist der `Fortschritt` aus `installieren` (lebt während des Aufrufs).
    let f = unsafe { &mut *(kontext as *mut Fortschritt) };
    c_int::from(f(p.clamp(0, 100) as u32))
}

pub struct GitHub;

/// Q2: HTTPS-Abruf für Programme (Wetter-App), gleiche Zertifikatsprüfung
/// wie das Update; ohne WLAN-Verbindung sofort ein Fehler in Worten.
pub struct Https;

impl kern::abruf::Abrufer for Https {
    fn text(&self, url: &str) -> Result<(i32, String), String> {
        if !kern::wlan::zustand().verbunden {
            return Err(kern::sprache::t("No Wi-Fi connection", "Keine WLAN-Verbindung").into());
        }
        https_text(url, true)
    }

    fn bearer_text(&self, url: &str, token: &str, max_bytes: usize) -> Result<(i32, String), String> {
        if !kern::wlan::zustand().verbunden {
            return Err(kern::sprache::t("No Wi-Fi connection", "Keine WLAN-Verbindung").into());
        }
        https_bearer_text(url, token, max_bytes)
    }

    fn hati_bearer_text(&self, url: &str, token: &str, max_bytes: usize) -> Result<(i32, String), String> {
        if !kern::wlan::zustand().verbunden {
            return Err(kern::sprache::t("No Wi-Fi connection", "Keine WLAN-Verbindung").into());
        }
        authenticated_text(url, token, max_bytes, true)
    }

    fn hati_bearer_bytes(&self, url: &str, token: &str, max_bytes: usize) -> Result<(i32, Vec<u8>), String> {
        if !kern::wlan::zustand().verbunden {
            return Err(kern::sprache::t("No Wi-Fi connection", "Keine WLAN-Verbindung").into());
        }
        authenticated_bytes(url, token, max_bytes, true, kern::abruf::MAX_HATI_IMAGE_BYTES, true)
    }
}

impl kern::aktualisierung::Quelle for GitHub {
    fn neueste(&self) -> Result<kern::aktualisierung::Freigabe, String> {
        if !kern::wlan::zustand().verbunden {
            return Err(kern::sprache::t("No Wi-Fi connection", "Keine WLAN-Verbindung").into());
        }
        let url = neueste_url()?;
        let (status, json) = https_text(&url, true)?;
        log::info!("UPDATE: Abfrage {url}: HTTP {status}, {} Byte", json.len());
        match status {
            200 => kern::aktualisierung::freigabe_fuer_board(&json, crate::board::DATEI_PRAEFIX, QUELLE.is_some()),
            404 => Err(kern::sprache::t("There is no update yet.", "Es gibt noch kein Update.").into()),
            s => Err(statusfehler(s)),
        }
    }

    fn installieren(&self, f: &kern::aktualisierung::Freigabe, fortschritt: Fortschritt) -> Result<(), String> {
        let (status, text) = https_text(&f.pruef_url, false)?;
        if status != 200 {
            log::warn!("UPDATE: Prüfsumme: HTTP {status}");
            return Err(ungeprueft());
        }
        let sha = kern::aktualisierung::sha256_aus_text(&text).ok_or_else(ungeprueft)?;
        log::info!("UPDATE: {} → {} (laufend {})", f.version, crate::slots::update_platz().to_string_lossy(), crate::slots::laufend());
        installieren_mit_sha(f, &sha, fortschritt)?;
        crate::slots::update_vormerken();
        log::info!("UPDATE: {} geschrieben und geprüft, Neustart in den neuen Platz", f.version);
        Ok(())
    }
}

/// D3 (App-Store): Programme mit eigenem Abbild (Doom, Quake) aus dem
/// neuesten Release: Datei genau nach Namen, SHA-256 aus `SHA256SUMS`, HTTPS
/// mit Zertifikatsprüfung; geschrieben wird ohne Startplatz-Wechsel.
pub struct GitHubAbbilder;

impl kern::aktualisierung::Abbilder for GitHubAbbilder {
    fn vorhanden(&self, platz: &str) -> Option<bool> {
        let c = CString::new(platz).ok()?;
        // SAFETY: gültige C-Zeichenkette; Flash-Zugriff im Schreib-Task (update.c).
        match unsafe { esp32os_bild_vorhanden(c.as_ptr(), core::ptr::null_mut()) } {
            1 => Some(true),
            0 => Some(false),
            _ => None,
        }
    }

    fn fassung(&self, platz: &str) -> Option<String> {
        let c = CString::new(platz).ok()?;
        let mut f = [0u8; 16];
        // SAFETY: wie oben; schreibt genau 16 Byte.
        (unsafe { esp32os_bild_vorhanden(c.as_ptr(), f.as_mut_ptr().cast()) } == 1).then_some(())?;
        // (Abbilder von vor 1.4 haben dort irgendetwas)
        let text = f.strip_prefix(b"OS ").map(|t| t.split(|b| *b == 0).next().unwrap_or(t));
        Some(String::from_utf8_lossy(text.unwrap_or(b"")).into_owned())
    }

    fn installieren(&self, platz: &str, datei: &str, mut fortschritt: Fortschritt) -> Result<(), String> {
        if !kern::wlan::zustand().verbunden {
            return Err(kern::sprache::t("No Wi-Fi connection", "Keine WLAN-Verbindung").into());
        }
        // nur die Dateien dieses Boards (Guition: guition-doomapp.bin und
        // guition-SHA256SUMS)
        let (status, json) = https_text(&neueste_url()?, true)?;
        if status != 200 {
            return Err(statusfehler(status));
        }
        let http = QUELLE.is_some();
        let datei = format!("{}{datei}", crate::board::DATEI_PRAEFIX);
        let summen_name = format!("{}SHA256SUMS", crate::board::DATEI_PRAEFIX);
        let bild = kern::aktualisierung::datei_url_fuer(&json, &datei, http).ok_or_else(|| {
            log::warn!("APP-STORE: Release ohne {datei}");
            kern::sprache::t("Not available for this device yet.", "Für dieses Gerät noch nicht verfügbar.").to_string()
        })?;
        let summen_url = kern::aktualisierung::datei_url_fuer(&json, &summen_name, http).ok_or_else(ungeprueft)?;
        // während der Abfrage angetippt?
        if fortschritt(0) {
            return Err(abgebrochen());
        }
        let (status, summen) = https_text(&summen_url, false)?;
        if status != 200 {
            log::warn!("APP-STORE: {summen_name}: HTTP {status}");
            return Err(ungeprueft());
        }
        let sha = kern::aktualisierung::sha256_fuer(&summen, &datei).ok_or_else(ungeprueft)?;
        log::info!("APP-STORE: {datei} → {platz}");
        let (url, label) = (CString::new(bild).map_err(|_| fehlgeschlagen())?, CString::new(platz).map_err(|_| fehlgeschlagen())?);
        // SAFETY: Zeiger leben während des Aufrufs; Rückruf nur synchron.
        let r = unsafe { esp32os_bild_von_url(url.as_ptr(), label.as_ptr(), sha.as_ptr(), fortschritt_c, (&raw mut fortschritt).cast(), 0) };
        ota_fehler(r)?;
        log::info!("APP-STORE: {datei} installiert und geprüft");
        Ok(())
    }

    fn entfernen(&self, platz: &str) -> Result<(), String> {
        let c = CString::new(platz).map_err(|_| fehlgeschlagen())?;
        // SAFETY: gültige C-Zeichenkette; Flash-Zugriff im Schreib-Task.
        match unsafe { esp32os_bild_loeschen(c.as_ptr()) } {
            0 => {
                log::info!("APP-STORE: {platz} entfernt");
                Ok(())
            }
            e => {
                log::warn!("APP-STORE: {platz} nicht entfernt: {e}");
                Err(kern::sprache::t("Could not be removed. Try again.", "Liess sich nicht entfernen. Versuche es nochmals.").into())
            }
        }
    }
}

/// Faden mit Stapel im PSRAM starten (TLS braucht viel Stapel, der interne
/// RAM ist neben Anzeige und WLAN knapp – siehe W7).
pub fn psram_faden(name: &'static core::ffi::CStr, stapel: usize, f: impl FnOnce() + Send + 'static) -> bool {
    use esp_idf_svc::sys;
    let mut previous = unsafe { sys::esp_pthread_get_default_config() };
    let status = unsafe { sys::esp_pthread_get_cfg(&mut previous) };
    if status == sys::ESP_ERR_NOT_FOUND as i32 {
        previous = unsafe { sys::esp_pthread_get_default_config() };
    } else if status != sys::ESP_OK {
        log::error!("PSRAM worker: cannot read pthread configuration ({status})");
        return false;
    }
    let mut cfg = previous;
    cfg.stack_size = stapel;
    cfg.stack_alloc_caps = sys::MALLOC_CAP_SPIRAM | sys::MALLOC_CAP_8BIT;
    cfg.inherit_cfg = false;
    cfg.thread_name = name.as_ptr();
    let status = unsafe { sys::esp_pthread_set_cfg(&cfg) };
    if status != sys::ESP_OK {
        log::error!("PSRAM worker: cannot configure pthread stack ({status})");
        return false;
    }

    let mut verified = unsafe { sys::esp_pthread_get_default_config() };
    let status = unsafe { sys::esp_pthread_get_cfg(&mut verified) };
    if status != sys::ESP_OK || verified.stack_alloc_caps != cfg.stack_alloc_caps || verified.stack_size != stapel {
        log::error!("PSRAM worker: configured pthread stack could not be verified ({status})");
        let restore = unsafe { sys::esp_pthread_set_cfg(&previous) };
        if restore != sys::ESP_OK {
            log::error!("PSRAM worker: cannot restore pthread configuration ({restore})");
        }
        return false;
    }

    let ok = std::thread::Builder::new().stack_size(stapel).spawn(f).is_ok();
    let status = unsafe { sys::esp_pthread_set_cfg(&previous) };
    if status != sys::ESP_OK {
        log::error!("PSRAM worker: cannot restore pthread configuration ({status})");
    }
    ok
}

/// SHA-256 über mbedTLS (Selbsttest).
fn sha256(d: &[u8]) -> [u8; 32] {
    let mut aus = [0u8; 32];
    // SAFETY: Eingabe und Ausgabe passend gross.
    unsafe { esp_idf_svc::sys::mbedtls_sha256(d.as_ptr(), d.len(), aus.as_mut_ptr(), 0) };
    aus
}

/// Entwicklungs-Selbsttest (`ESP32OS_UPDATE_TEST=1`, nach der ersten
/// Verbindung): belegt HTTPS mit Zertifikatsprüfung zu GitHub, die Ablehnung
/// eines ungültigen Zertifikats und dass Prüfsumme und Abbildprüfung fremde
/// Daten nicht installieren (der Startplatz bleibt unverändert).
pub fn selbsttest() {
    log::info!(
        "UPDATE-TEST: laufende Version {}, Platz {}, Ziel {}",
        desktop::shell::VERSION,
        crate::slots::laufend(),
        crate::slots::update_platz().to_string_lossy()
    );
    // 1) Release-Abfrage über HTTPS (Zertifikat geprüft)
    match kern::aktualisierung::pruefen(desktop::shell::VERSION) {
        Ok(Some(f)) => log::info!("UPDATE-TEST: neuere Version {} gefunden", f.version),
        Ok(None) => log::info!("UPDATE-TEST: Version aktuell"),
        Err(e) => log::info!("UPDATE-TEST: Abfrage: {e}"),
    }
    // 2) Ungültiges Zertifikat muss scheitern
    match https_text("https://expired.badssl.com/", false) {
        Ok((s, _)) => log::error!("UPDATE-TEST: abgelaufenes Zertifikat ANGENOMMEN (HTTP {s}) – Fehler!"),
        Err(e) => log::info!("UPDATE-TEST: abgelaufenes Zertifikat abgelehnt wie verlangt ({e})"),
    }
    match https_text("https://self-signed.badssl.com/", false) {
        Ok((s, _)) => log::error!("UPDATE-TEST: selbst signiertes Zertifikat ANGENOMMEN (HTTP {s}) – Fehler!"),
        Err(e) => log::info!("UPDATE-TEST: selbst signiertes Zertifikat abgelehnt wie verlangt ({e})"),
    }
    // 3) Fremde Datei als „Abbild“: falsche Prüfsumme, dann richtige
    //    Prüfsumme, aber kein ESP32-Abbild → beides nicht installiert
    let url = "https://raw.githubusercontent.com/espressif/esp-idf/v5.5/README.md";
    let laufend_vorher = crate::slots::laufend();
    match https_text(url, false) {
        Ok((200, text)) => {
            let echt = sha256(text.as_bytes());
            let mut falsch = echt;
            falsch[0] ^= 0xFF;
            let mut ohne = |_p: u32| false;
            for (name, sha) in [("fremde Datei, falsche Prüfsumme", falsch), ("fremde Datei, richtige Prüfsumme", echt)] {
                let f = kern::aktualisierung::Freigabe { version: "test".into(), bild_url: url.into(), pruef_url: String::new() };
                let r = installieren_mit_sha(&f, &sha, &mut ohne);
                log::info!(
                    "UPDATE-TEST: {name}: {}",
                    match r {
                        Ok(()) => "INSTALLIERT – Fehler!".to_string(),
                        Err(e) => format!("abgelehnt ({e})"),
                    }
                );
            }
            let name = boot_platz();
            log::info!(
                "UPDATE-TEST: Startplatz danach {name} (läuft {laufend_vorher}) – {}",
                if name == laufend_vorher { "unverändert" } else { "GEÄNDERT – Fehler!" }
            );
        }
        r => log::warn!("UPDATE-TEST: Testdatei nicht geladen: {:?}", r.map(|(s, _)| s)),
    }
}

/// OTA mit bekannter Prüfsumme (Kern von `installieren`).
fn installieren_mit_sha(f: &kern::aktualisierung::Freigabe, sha: &[u8; 32], mut fortschritt: Fortschritt) -> Result<(), String> {
    let ziel = crate::slots::update_platz();
    let url = CString::new(f.bild_url.as_str()).map_err(|_| fehlgeschlagen())?;
    // SAFETY: Zeiger leben während des Aufrufs; Rückruf nur synchron.
    let r = unsafe { esp32os_ota_von_url(url.as_ptr(), ziel.as_ptr(), sha.as_ptr(), fortschritt_c, (&raw mut fortschritt).cast()) };
    ota_fehler(r)
}

/// Ergebnis von `esp32os_ota_von_url`/`esp32os_bild_von_url` in Worten; die
/// Zahl steht nur im Log.
fn ota_fehler(r: c_int) -> Result<(), String> {
    use kern::sprache::t;
    if r == 0 {
        return Ok(());
    }
    log::warn!("UPDATE: nicht installiert: {r} (0x{r:x})");
    Err(match r {
        -5 => abgebrochen(),
        // Prüfsumme falsch
        -4 => t("Download damaged, not installed. Try again.", "Download beschädigt, nicht installiert. Versuche es nochmals.").into(),
        -3 => t("Download incomplete, not installed. Try again.", "Download unvollständig, nicht installiert. Versuche es nochmals.").into(),
        -2 => unterbrochen().into(),
        // Partition fehlt oder ist belegt, Speicher knapp
        -1 => t("No room right now. Restart the device and try again.", "Gerade kein Platz. Starte das Gerät neu und versuche es nochmals.").into(),
        // update.c: Board-Kennung im Abbild passt nicht (ESP_ERR_INVALID_VERSION)
        0x10A => t("This file is for another device and was not installed.", "Diese Datei ist für ein anderes Gerät, nicht installiert.").into(),
        _ => fehlgeschlagen(),
    })
}
