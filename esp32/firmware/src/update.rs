//! Updates über WLAN (U1): GitHub-Release als `kern::aktualisierung::Quelle`.
//! Abfrage `https://api.github.com/repos/<REPO>/releases/latest`, Dateien
//! `esp32os.bin` und `esp32os.bin.sha256` des Releases; HTTPS immer mit
//! Zertifikatsprüfung (`komponenten/esp32os/update.c`).

use core::ffi::{c_char, c_int, c_void};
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
        (None, None) => Err("ESP32OS_UPDATE_REPO".into()),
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
    fn esp32os_ota_von_url(
        url: *const c_char,
        label: *const c_char,
        sha: *const u8,
        fortschritt: Option<unsafe extern "C" fn(c_int, *mut c_void)>,
        kontext: *mut c_void,
    ) -> c_int;
    fn esp32os_boot_platz(aus: *mut c_char, n: c_int) -> c_int;
    fn esp32os_bild_von_url(
        url: *const c_char,
        label: *const c_char,
        sha: *const u8,
        fortschritt: Option<unsafe extern "C" fn(c_int, *mut c_void)>,
        kontext: *mut c_void,
        startplatz: c_int,
    ) -> c_int;
    fn esp32os_bild_loeschen(label: *const c_char) -> c_int;
    fn esp32os_bild_vorhanden(label: *const c_char) -> c_int;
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

/// Lesbarer Text zu einem negativen Fehler aus `esp32os_https_text`
/// (negierter esp_err_t von esp_http_client_open bzw. -1/-2 aus update.c).
fn verbindungsfehler(n: c_int) -> &'static str {
    use kern::sprache::t;
    match n {
        // ESP_ERR_HTTP_CONNECT: Namensauflösung, TCP oder TLS gescheitert
        -0x7002 => t(
            "Server not reachable - does this Wi-Fi have internet access (login page)?",
            "Server nicht erreichbar - hat dieses WLAN Internet (Anmeldeseite)?",
        ),
        // ESP_ERR_HTTP_CONNECTING / ESP_ERR_HTTP_EAGAIN
        -0x7006 | -0x7007 => t("Server not answering (timeout)", "Server antwortet nicht (Zeitüberschreitung)"),
        -0x7001 | -2 => t("Too many redirects", "Zu viele Weiterleitungen"),
        _ => t("Connection failed", "Verbindung fehlgeschlagen"),
    }
}

/// Text über HTTPS holen: (HTTP-Status, Inhalt).
pub fn https_text(url: &str, json: bool) -> Result<(i32, String), String> {
    let u = CString::new(url).map_err(|_| "URL".to_string())?;
    // Über 16 KB: im PSRAM (Release-JSON mit Dateiliste wird gross)
    let mut puffer = vec![0u8; 64 * 1024];
    let mut status = 0;
    // SAFETY: Puffer und Länge passen, Zeichenkette gültig.
    let n = unsafe {
        esp32os_https_text(
            u.as_ptr(),
            c_int::from(json),
            puffer.as_mut_ptr().cast(),
            puffer.len() as c_int,
            &mut status,
        )
    };
    if n < 0 {
        return Err(format!("{} ({n})", verbindungsfehler(n)));
    }
    puffer.truncate(n as usize);
    Ok((status, String::from_utf8_lossy(&puffer).into_owned()))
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

unsafe extern "C" fn fortschritt_c(p: c_int, kontext: *mut c_void) {
    // SAFETY: Kontext ist der &mut dyn FnMut aus `installieren` (lebt während des Aufrufs).
    let f = unsafe { &mut *(kontext as *mut &mut dyn FnMut(u32)) };
    f(p.clamp(0, 100) as u32);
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
            404 => Err(kern::sprache::t("No release published yet", "Noch kein Release veröffentlicht").into()),
            s => Err(format!("HTTP {s}")),
        }
    }

    fn installieren(&self, f: &kern::aktualisierung::Freigabe, fortschritt: &mut dyn FnMut(u32)) -> Result<(), String> {
        let (status, text) = https_text(&f.pruef_url, false)?;
        if status != 200 {
            return Err(format!("Prüfsumme: HTTP {status}"));
        }
        let sha = kern::aktualisierung::sha256_aus_text(&text).ok_or("Prüfsummendatei unlesbar")?;
        log::info!(
            "UPDATE: {} → {} (laufend {})",
            f.version,
            crate::slots::update_platz().to_string_lossy(),
            crate::slots::laufend()
        );
        installieren_mit_sha(f, &sha, fortschritt)?;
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
        match unsafe { esp32os_bild_vorhanden(c.as_ptr()) } {
            1 => Some(true),
            0 => Some(false),
            _ => None,
        }
    }

    fn installieren(&self, platz: &str, datei: &str, fortschritt: &mut dyn FnMut(u32)) -> Result<(), String> {
        if !kern::wlan::zustand().verbunden {
            return Err(kern::sprache::t("No Wi-Fi connection", "Keine WLAN-Verbindung").into());
        }
        // nur die Dateien dieses Boards (Guition: guition-doomapp.bin und
        // guition-SHA256SUMS)
        let (status, json) = https_text(&neueste_url()?, true)?;
        if status != 200 {
            return Err(format!("HTTP {status}"));
        }
        let http = QUELLE.is_some();
        let datei = format!("{}{datei}", crate::board::DATEI_PRAEFIX);
        let summen_name = format!("{}SHA256SUMS", crate::board::DATEI_PRAEFIX);
        let bild = kern::aktualisierung::datei_url_fuer(&json, &datei, http)
            .ok_or_else(|| format!("{} {datei}", kern::sprache::t("Release without", "Release ohne")))?;
        let summen_url = kern::aktualisierung::datei_url_fuer(&json, &summen_name, http)
            .ok_or_else(|| format!("Release ohne {summen_name}"))?;
        let (status, summen) = https_text(&summen_url, false)?;
        if status != 200 {
            return Err(format!("{summen_name}: HTTP {status}"));
        }
        let sha =
            kern::aktualisierung::sha256_fuer(&summen, &datei).ok_or_else(|| format!("{summen_name} ohne {datei}"))?;
        log::info!("APP-STORE: {datei} → {platz}");
        let (url, label) = (CString::new(bild).map_err(|_| "URL")?, CString::new(platz).map_err(|_| "Platz")?);
        let mut f_ref: &mut dyn FnMut(u32) = fortschritt;
        // SAFETY: Zeiger leben während des Aufrufs; Rückruf nur synchron.
        let r = unsafe {
            esp32os_bild_von_url(
                url.as_ptr(),
                label.as_ptr(),
                sha.as_ptr(),
                Some(fortschritt_c),
                (&mut f_ref as *mut &mut dyn FnMut(u32)).cast(),
                0,
            )
        };
        ota_fehler(r)?;
        log::info!("APP-STORE: {datei} installiert und geprüft");
        Ok(())
    }

    fn entfernen(&self, platz: &str) -> Result<(), String> {
        let c = CString::new(platz).map_err(|_| "Platz")?;
        // SAFETY: gültige C-Zeichenkette; Flash-Zugriff im Schreib-Task.
        match unsafe { esp32os_bild_loeschen(c.as_ptr()) } {
            0 => {
                log::info!("APP-STORE: {platz} entfernt");
                Ok(())
            }
            e => Err(format!("{} ({e})", kern::sprache::t("Could not remove", "Entfernen fehlgeschlagen"))),
        }
    }
}

/// Faden mit Stapel im PSRAM starten (TLS braucht viel Stapel, der interne
/// RAM ist neben Anzeige und WLAN knapp – siehe W7).
pub fn psram_faden(name: &'static core::ffi::CStr, stapel: usize, f: impl FnOnce() + Send + 'static) -> bool {
    use esp_idf_svc::sys;
    // SAFETY: Konfiguration nur für das folgende pthread_create dieses Fadens.
    unsafe {
        let mut cfg = sys::esp_pthread_get_default_config();
        cfg.stack_size = stapel;
        cfg.stack_alloc_caps = sys::MALLOC_CAP_SPIRAM | sys::MALLOC_CAP_8BIT;
        cfg.thread_name = name.as_ptr();
        sys::esp_pthread_set_cfg(&cfg);
    }
    let ok = std::thread::Builder::new().stack_size(stapel).spawn(f).is_ok();
    // SAFETY: zurück auf die Vorgabe.
    unsafe {
        let d = sys::esp_pthread_get_default_config();
        sys::esp_pthread_set_cfg(&d);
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
            let mut ohne = |_p: u32| {};
            for (name, sha) in [("fremde Datei, falsche Prüfsumme", falsch), ("fremde Datei, richtige Prüfsumme", echt)]
            {
                let f = kern::aktualisierung::Freigabe {
                    version: "test".into(),
                    bild_url: url.into(),
                    pruef_url: String::new(),
                };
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
fn installieren_mit_sha(
    f: &kern::aktualisierung::Freigabe,
    sha: &[u8; 32],
    fortschritt: &mut dyn FnMut(u32),
) -> Result<(), String> {
    let ziel = crate::slots::update_platz();
    let url = CString::new(f.bild_url.as_str()).map_err(|_| "URL".to_string())?;
    let mut f_ref: &mut dyn FnMut(u32) = fortschritt;
    // SAFETY: Zeiger leben während des Aufrufs; Rückruf nur synchron.
    let r = unsafe {
        esp32os_ota_von_url(
            url.as_ptr(),
            ziel.as_ptr(),
            sha.as_ptr(),
            Some(fortschritt_c),
            (&mut f_ref as *mut &mut dyn FnMut(u32)).cast(),
        )
    };
    ota_fehler(r)
}

/// Ergebnis von `esp32os_ota_von_url`/`esp32os_bild_von_url` in Worten.
fn ota_fehler(r: c_int) -> Result<(), String> {
    match r {
        0 => Ok(()),
        -4 => Err(kern::sprache::t("Checksum mismatch - not installed", "Prüfsumme falsch - nicht installiert").into()),
        -3 => Err(kern::sprache::t("Download incomplete", "Download unvollständig").into()),
        -2 => Err(kern::sprache::t("Connection failed", "Verbindung fehlgeschlagen").into()),
        -1 => Err(kern::sprache::t("No update slot", "Kein Update-Platz").into()),
        // update.c: Board-Kennung im Abbild passt nicht (ESP_ERR_INVALID_VERSION)
        0x10A => Err(kern::sprache::t(
            "Image is for another board - not installed",
            "Abbild für ein anderes Board - nicht installiert",
        )
        .into()),
        e => Err(format!("{} (0x{e:x})", kern::sprache::t("Image rejected", "Abbild abgelehnt"))),
    }
}
