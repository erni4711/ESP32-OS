//! Einstellungen des Systems in `/sys/settings/esp32os.ini` (bleiben nach dem
//! Neustart erhalten): Sprache und Tastaturlayout (Auftrag 12.1),
//! Helligkeit, Lautstärke, Touchpad-Modus, Hintergrund (P3) und die zuletzt
//! bekannte Uhrzeit (Rückfall, wenn die Uhr nach dem Ausschalten bei 1970
//! steht). Gelesen beim Start, geschrieben beim Ändern.

use core::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};
use kern::sprache::{self, Sprache};
use kolibri::libini;
use std::sync::Mutex;

pub const DATEI: &str = "/sys/settings/esp32os.ini";
const ORDNER: &str = "/sys/settings";
const SEKTION: &str = "system";

/// Helligkeit 1..=10 (Anzeigeschleife liest sie über `Spiel::helligkeit`).
pub static HELLIGKEIT: AtomicU8 = AtomicU8::new(8);
/// Bildschirm um 180° gedreht (Y10; Anzeigeschleife liest es über
/// `Spiel::gedreht`, Touch folgt dort).
pub static GEDREHT: AtomicBool = AtomicBool::new(false);
/// Freien PSRAM in der Taskleiste anzeigen.
pub static TASKLEISTE_SPEICHER: AtomicBool = AtomicBool::new(false);
/// Browser-Zustand für den aktuellen und den nächsten Start.
pub static BROWSER_AKTIV: AtomicBool = AtomicBool::new(true);
pub static BROWSER_NAECHSTER_START: AtomicBool = AtomicBool::new(true);
/// Lautstärke 0..=10 (Desktop schickt sie an den Synth).
pub static LAUTSTAERKE: AtomicU8 = AtomicU8::new(6);
/// Probeton nach dem Ändern der Lautstärke.
pub static TON_PROBE: AtomicBool = AtomicBool::new(false);
/// Angeforderte Signaltöne der Uhr (Wecker/Timer, A3); der Desktop schickt
/// sie an den Synth.
pub static SIGNAL: AtomicU32 = AtomicU32::new(0);
/// Wecker (A3): Minute des Tages (0..1440), Bit 16 = an. Standard 07:00 aus.
pub static WECKER: AtomicU32 = AtomicU32::new(7 * 60);
/// Sekunden ohne Eingabe bis Bildschirm aus (0 = nie).
pub static BILDSCHIRM_AUS: AtomicU32 = AtomicU32::new(120);
/// Sekunden nach „Bildschirm aus“ bis zum Ruhezustand (0 = nie).
pub static RUHE_NACH: AtomicU32 = AtomicU32::new(300);
/// Ruhezustand sofort (Startmenü).
pub static RUHE_JETZT: AtomicBool = AtomicBool::new(false);

/// Entwicklung: ein Autopilot spielt Berührungen ein (Desktop::autopilot).
/// Dann startet kein Spiel – ein Tipp, der wegen eines fehlenden Fensters
/// auf ein Desktop-Symbol fällt, würde den Messlauf in ein Spiel umleiten
/// (Dauertest M4: Pudding-Panik).
pub static AUTOPILOT_AKTIV: AtomicBool = AtomicBool::new(false);
/// Extremtest: Autopilot-Zeit in ms (die Firmware merkt sie sich beim
/// Wechsel in ein Spiel, danach geht es dort weiter).
pub static AUTOPILOT_MS: AtomicU32 = AtomicU32::new(0);
/// Extremtest: Bildschirmfoto gewünscht (`!foto n` → n + 1; 0 = keins).
pub static FOTO_WUNSCH: AtomicU32 = AtomicU32::new(0);
/// Y10, Autopilot `!panel x y`: Tipp in Panel-Koordinaten (Bit 31 = neu,
/// x in Bit 16..30, y in Bit 0..15); die Firmware nimmt ihn ab und rechnet
/// ihn wie eine echte Berührung mit der Drehung ins Raster um.
pub static PANEL_TIPP: AtomicU32 = AtomicU32::new(0);
/// Extremtest: Spielstarts unter Autopilot erlaubt (der Ablauf hat
/// Wiederaufsetzpunkte für die Rückkehr aus Doom/Quake).
pub static AUTOPILOT_SPIELE: AtomicBool = AtomicBool::new(false);

/// Auswahl „Bildschirm aus nach“ (Sekunden, 0 = nie).
pub const AUS_WAHL: [u32; 6] = [30, 60, 120, 300, 600, 0];
/// Auswahl „Ruhezustand nach“ (Sekunden nach dem Abschalten, 0 = nie).
pub const RUHE_WAHL: [u32; 5] = [60, 300, 900, 1800, 0];

/// Touchpad-Modus beim Laden nicht einschalten (Autopilot-Läufe tippen
/// direkt; die gespeicherte Einstellung bleibt).
pub static TOUCHPAD_GESPERRT: AtomicBool = AtomicBool::new(false);

/// Akkustand in Prozent von der Firmware; 255 = nicht messbar.
pub static AKKU: AtomicU8 = AtomicU8::new(255);

/// Hintergrund des Desktops.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hintergrund {
    /// Senkrechter Verlauf aus [`VERLAEUFE`].
    Verlauf(usize),
    /// Bilddatei (KolibriOS-Pfad), auf den Bildschirm skaliert.
    Bild(String),
}

/// Verläufe: (englisch, deutsch, oben, unten).
pub const VERLAEUFE: [(&str, &str, u32, u32); 4] = [
    ("Blue", "Blau", 0x3A6EA5, 0x12304F),
    ("Green", "Grün", 0x3F8F5A, 0x123F25),
    ("Grey", "Grau", 0x707A84, 0x2A3038),
    ("Purple", "Violett", 0x7A4FA0, 0x2A1640),
];

/// Liegt im System-Heap (überlebt das Programm, das ihn setzt).
static HINTERGRUND: Mutex<Option<Hintergrund>> = Mutex::new(None);

/// 2020-01-01: davor gilt die Uhr als nicht gestellt.
pub const UHR_GUELTIG_AB: i64 = 1_577_836_800;

fn lesen(schluessel: &str) -> Option<String> {
    libini::lesen(DATEI, SEKTION, schluessel)
}

fn zahl(schluessel: &str) -> Option<i64> {
    lesen(schluessel)?.trim().parse().ok()
}

/// D3: im App-Store entfernte Programme speichern.
pub fn ausgeblendet_speichern(wert: &str) -> bool {
    speichern("hidden_apps", wert)
}

fn speichern(schluessel: &str, wert: &str) -> bool {
    let _ = kern::datei::ordner_erstellen(ORDNER);
    libini::schreiben(DATEI, SEKTION, schluessel, wert)
}

#[cfg(feature = "esphome-ota")]
static OTA_PASSWORD: Mutex<Option<Option<String>>> = Mutex::new(None);

#[cfg(feature = "esphome-ota")]
pub fn ota_password_valid(password: &str) -> bool {
    (16..=64).contains(&password.len()) && password.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

#[cfg(feature = "esphome-ota")]
pub fn ota_password() -> Result<Option<String>, &'static str> {
    crate::shell::sperre_vorbereiten(&OTA_PASSWORD);
    kern::geschuetzt(|| {
        let mut cached = OTA_PASSWORD.lock().unwrap_or_else(|error| error.into_inner());
        if cached.is_none() {
            let password = match libini::lesen_geprueft(DATEI, SEKTION, "ota_password").map_err(|_| "Could not read OTA settings")? {
                None => None,
                Some(password) if password == "off" => None,
                Some(password) if ota_password_valid(&password) => Some(password),
                Some(_) => return Err("Invalid stored OTA password"),
            };
            kern::kern_abschnitt(|| *cached = Some(password.as_deref().map(str::to_string)));
        }
        Ok(cached.as_ref().cloned().flatten())
    })
}

#[cfg(feature = "esphome-ota")]
pub fn ota_password_setzen(password: Option<&str>) -> Result<(), &'static str> {
    if password.is_some_and(|value| !ota_password_valid(value)) {
        return Err("OTA password must be 16-64 ASCII letters or digits");
    }
    crate::shell::sperre_vorbereiten(&OTA_PASSWORD);
    kern::geschuetzt(|| {
        let mut cached = OTA_PASSWORD.lock().unwrap_or_else(|error| error.into_inner());
        if speichern("ota_password", password.unwrap_or("off")) {
            kern::kern_abschnitt(|| *cached = Some(password.map(str::to_string)));
            Ok(())
        } else {
            Err("Could not save OTA password")
        }
    })
}

#[cfg(feature = "esphome-ota")]
pub fn ota_password_ausfuehren<R>(password: &str, action: impl FnOnce() -> R) -> Option<R> {
    crate::shell::sperre_vorbereiten(&OTA_PASSWORD);
    kern::geschuetzt(|| {
        let cached = OTA_PASSWORD.lock().unwrap_or_else(|error| error.into_inner());
        if cached.as_ref().and_then(Option::as_deref) == Some(password) {
            Some(action())
        } else {
            None
        }
    })
}

#[cfg(feature = "hati")]
pub fn hati_autostart() -> bool {
    zahl("hati_autostart").is_some_and(|wert| wert != 0)
}

#[cfg(feature = "hati")]
pub fn hati_autostart_setzen(an: bool) -> bool {
    speichern("hati_autostart", if an { "1" } else { "0" })
}

#[cfg(feature = "experimental-hati-eapps")]
pub(crate) fn hati_autostart_geprueft() -> Result<bool, i32> {
    match libini::lesen_geprueft(DATEI, SEKTION, "hati_autostart").map_err(|_| -9)? {
        None => Ok(false),
        Some(value) => value.trim().parse::<i64>().map(|value| value != 0).map_err(|_| -33),
    }
}

#[cfg(feature = "hati")]
pub fn hati_home_assistant() -> Result<Option<(String, String)>, serde_json::Error> {
    let Some(value) = lesen("hati_home_assistant") else {
        return Ok(None);
    };
    let (url, token): (String, String) = serde_json::from_str(&value)?;
    if url.is_empty() || token.is_empty() { Ok(None) } else { Ok(Some((url, token))) }
}

#[cfg(feature = "hati")]
pub fn hati_home_assistant_setzen(url: &str, token: &str) -> bool {
    serde_json::to_string(&(url, token)).is_ok_and(|value| speichern("hati_home_assistant", &value))
}

#[cfg(feature = "hati")]
static HATI_ADMIN_PIN: AtomicU32 = AtomicU32::new(u32::MAX);
#[cfg(feature = "hati")]
static HATI_ADMIN_PIN_LOCK: Mutex<()> = Mutex::new(());

#[cfg(feature = "hati")]
pub fn hati_admin_pin_code(pin: &str) -> Option<u32> {
    hati_core::admin::pin_code(pin)
}

#[cfg(feature = "hati")]
pub fn hati_admin_pin() -> Result<Option<u32>, &'static str> {
    kern::geschuetzt(|| {
        let _guard = HATI_ADMIN_PIN_LOCK.lock().unwrap_or_else(|error| error.into_inner());
        let mut code = HATI_ADMIN_PIN.load(Ordering::Acquire);
        if code == u32::MAX {
            code = match libini::lesen_geprueft(DATEI, SEKTION, "hati_admin_pin")
                .map_err(|_| "Could not read admin PIN settings")?
            {
                None => 0,
                Some(pin) if pin == "off" => 0,
                Some(pin) => hati_admin_pin_code(&pin).ok_or("Invalid stored admin PIN")?,
            };
            HATI_ADMIN_PIN.store(code, Ordering::Release);
        }
        Ok((code != 0).then_some(code))
    })
}

#[cfg(feature = "hati")]
pub fn hati_admin_pin_setzen(pin: Option<&str>) -> Result<(), &'static str> {
    let code = match pin {
        Some(pin) => hati_admin_pin_code(pin).ok_or("PIN must contain 4 to 8 digits")?,
        None => 0,
    };
    kern::geschuetzt(|| {
        let _guard = HATI_ADMIN_PIN_LOCK.lock().unwrap_or_else(|error| error.into_inner());
        if !speichern("hati_admin_pin", pin.unwrap_or("off")) {
            return Err("Could not save admin PIN");
        }
        HATI_ADMIN_PIN.store(code, Ordering::Release);
        Ok(())
    })
}

#[cfg(feature = "hati")]
pub fn hati_admin_fingerprint() -> Option<String> {
    lesen("hati_admin_fingerprint").filter(|fingerprint| ist_sha256_hex(fingerprint))
}

#[cfg(feature = "hati")]
pub fn hati_admin_fingerprint_setzen(fingerprint: &str) -> bool {
    ist_sha256_hex(fingerprint) && speichern("hati_admin_fingerprint", fingerprint)
}

/// Call only after selecting the eapp implementation and stopping all other
/// HATi readers and writers. The fallback must not run while it is registered.
#[cfg(feature = "hati")]
pub fn hati_eapp_storage_registrieren() -> Result<(), i32> {
    if !cfg!(feature = "experimental-hati-eapps") {
        return Err(kern::native::UNSUPPORTED);
    }
    kern::native_storage::register_with_settings(
        "hati", "/sys/hati",
        kern::native_storage::Settings { read: hati_eapp_setting_read, write: hati_eapp_setting_write },
    )
}

#[cfg(feature = "hati")]
fn hati_eapp_setting_read(name: &str, output: &mut [u8]) -> Result<Option<usize>, i32> {
    if !matches!(name, "hati_autostart" | "hati_home_assistant" | "hati_admin_pin" | "hati_admin_fingerprint") {
        return Err(-33);
    }
    let value = libini::lesen_geprueft(DATEI, SEKTION, name).map_err(|_| -9)?;
    let Some(value) = value else { return Ok(None) };
    if value.len() > output.len() { return Err(-37); }
    output[..value.len()].copy_from_slice(value.as_bytes());
    Ok(Some(value.len()))
}

#[cfg(feature = "hati")]
fn hati_eapp_setting_write(name: &str, value: &[u8]) -> Result<(), i32> {
    let value = core::str::from_utf8(value).map_err(|_| -33)?;
    let saved = match name {
        "hati_autostart" => match value {
            "0" => hati_autostart_setzen(false),
            "1" => hati_autostart_setzen(true),
            _ => return Err(-33),
        },
        "hati_home_assistant" => {
            let (url, token): (String, String) = serde_json::from_str(value).map_err(|_| -33)?;
            if !(url.is_empty() && token.is_empty())
                && (hati_core::settings::normalize_ha_base_url(&url).as_deref() != Some(&url)
                    || token.is_empty() || !hati_core::settings::valid_ha_token(&token))
            {
                return Err(-33);
            }
            hati_home_assistant_setzen(&url, &token)
        }
        "hati_admin_pin" => {
            let pin = if value == "off" { None } else {
                if hati_admin_pin_code(value).is_none() { return Err(-33); }
                Some(value)
            };
            return hati_admin_pin_setzen(pin).map_err(|_| -9);
        }
        "hati_admin_fingerprint" => {
            if !ist_sha256_hex(value) { return Err(-33); }
            hati_admin_fingerprint_setzen(value)
        }
        _ => return Err(-33),
    };
    if saved { Ok(()) } else { Err(-9) }
}

#[cfg(feature = "hati")]
fn ist_sha256_hex(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// Q2: Ort der Wetter-App (Name, Breite, Länge), `None` ohne Auswahl.
pub fn wetter_ort() -> Option<crate::wetter::Ort> {
    let name = lesen("wetter_ort")?;
    let lat = lesen("wetter_lat")?.trim().parse().ok()?;
    let lon = lesen("wetter_lon")?.trim().parse().ok()?;
    Some(crate::wetter::Ort { name, lat, lon })
}

/// Q2: Ort der Wetter-App speichern.
pub fn wetter_ort_setzen(o: &crate::wetter::Ort) -> bool {
    speichern("wetter_ort", &o.name)
        && speichern("wetter_lat", &format!("{:.4}", o.lat))
        && speichern("wetter_lon", &format!("{:.4}", o.lon))
}

/// Gespeicherte Einstellungen übernehmen (Standard: Englisch, Layout CH,
/// Helligkeit 8, Lautstärke 6, Touchpad aus, blauer Verlauf).
pub fn laden() {
    // D3: im App-Store entfernte Programme
    crate::appstore::laden(&lesen("hidden_apps").unwrap_or_default());
    // Entwicklungs-Builds (`ESP32OS_SPRACHE=en`, z. B. Pressefotos): feste
    // Sprache, die gespeicherte Einstellung bleibt unverändert
    let s = option_env!("ESP32OS_SPRACHE")
        .and_then(sprache::aus_kuerzel)
        .or_else(|| lesen("language").and_then(|k| sprache::aus_kuerzel(&k)))
        .unwrap_or(Sprache::Englisch);
    sprache::setzen(s);
    let l =
        lesen("keyboard").and_then(|k| crate::tastatur::Layout::aus_kuerzel(&k)).unwrap_or(crate::tastatur::Layout::Ch);
    crate::tastatur::layout_setzen(l);
    if let Some(h) = zahl("brightness") {
        HELLIGKEIT.store(h.clamp(1, 10) as u8, Ordering::Relaxed);
    }
    GEDREHT.store(zahl("rotate_180").is_some_and(|d| d != 0), Ordering::Relaxed);
    TASKLEISTE_SPEICHER.store(zahl("taskbar_memory").is_some_and(|d| d != 0), Ordering::Relaxed);
    let browser = zahl("browser_enabled").is_none_or(|d| d != 0);
    BROWSER_NAECHSTER_START.store(browser, Ordering::Relaxed);
    if let Some(v) = zahl("volume") {
        LAUTSTAERKE.store(v.clamp(0, 10) as u8, Ordering::Relaxed);
    }
    if let Some(s) = zahl("screen_off") {
        BILDSCHIRM_AUS.store(s.clamp(0, 86_400) as u32, Ordering::Relaxed);
    }
    if let Some(s) = zahl("sleep_after") {
        RUHE_NACH.store(s.clamp(0, 86_400) as u32, Ordering::Relaxed);
    }
    // Wecker „HH:MM“ und an/aus (A3)
    if let Some((h, m)) = lesen("alarm").and_then(|w| {
        let (h, m) = w.trim().split_once(':')?;
        Some((h.parse::<u32>().ok()?, m.parse::<u32>().ok()?))
    }) && h < 24
        && m < 60
    {
        let an = zahl("alarm_on").is_some_and(|a| a != 0);
        WECKER.store(h * 60 + m | u32::from(an) << 16, Ordering::Relaxed);
    }
    // Internetzeit (W3b), Standard an
    kern::zeit::ntp_an_setzen(zahl("ntp").is_none_or(|n| n != 0));
    if let Some(t) = zahl("touchpad") {
        kern::sys::eingabe::touchpad_setzen(t != 0 && !TOUCHPAD_GESPERRT.load(Ordering::Relaxed));
    }
    let hg = match lesen("wallpaper") {
        Some(w) if w.starts_with('/') => Hintergrund::Bild(w),
        Some(w) => Hintergrund::Verlauf(w.trim().parse::<usize>().unwrap_or(0).min(VERLAEUFE.len() - 1)),
        None => Hintergrund::Verlauf(0),
    };
    kern::kern_abschnitt(|| *HINTERGRUND.lock().unwrap_or_else(|e| e.into_inner()) = Some(hg));
    // Uhr nach dem Ausschalten (1970) → zuletzt gesicherte Zeit
    if kern::zeit::unix() < UHR_GUELTIG_AB
        && let Some(t) = zahl("clock")
        && t >= UHR_GUELTIG_AB
    {
        kern::zeit::unix_setzen(t);
    }
}

/// Internetzeit (NTP) ein/aus und speichern.
pub fn ntp_setzen(an: bool) -> bool {
    kern::zeit::ntp_an_setzen(an);
    speichern("ntp", if an { "1" } else { "0" })
}

/// Sprache umschalten, speichern, alle Fenster neu zeichnen.
pub fn sprache_setzen(s: Sprache) -> bool {
    sprache::setzen(s);
    let ok = speichern("language", sprache::kuerzel(s));
    kern::sys::alle_neu_zeichnen();
    ok
}

/// Tastaturlayout umschalten und speichern.
pub fn layout_setzen(l: crate::tastatur::Layout) -> bool {
    crate::tastatur::layout_setzen(l);
    speichern("keyboard", l.kuerzel())
}

pub fn helligkeit_setzen(h: u8) -> bool {
    let h = h.clamp(1, 10);
    HELLIGKEIT.store(h, Ordering::Relaxed);
    speichern("brightness", &h.to_string())
}

/// Bildschirm um 180° drehen (Y10) und speichern; gilt ab dem nächsten Bild.
pub fn gedreht_setzen(an: bool) -> bool {
    GEDREHT.store(an, Ordering::Relaxed);
    speichern("rotate_180", if an { "1" } else { "0" })
}

pub fn taskleiste_speicher_setzen(an: bool) -> bool {
    TASKLEISTE_SPEICHER.store(an, Ordering::Relaxed);
    speichern("taskbar_memory", if an { "1" } else { "0" })
}

pub fn browser_setzen(an: bool) -> bool {
    if !speichern("browser_enabled", if an { "1" } else { "0" }) {
        return false;
    }
    BROWSER_NAECHSTER_START.store(an, Ordering::Relaxed);
    true
}

pub fn browser_beim_start_uebernehmen() {
    BROWSER_AKTIV.store(BROWSER_NAECHSTER_START.load(Ordering::Relaxed), Ordering::Relaxed);
}

/// FTP-Server aktivieren; der Standard ist aus.
pub fn ftp_aktiv() -> bool {
    zahl("ftp_enabled").is_some_and(|wert| wert != 0)
}

/// FTP-Server dauerhaft aktivieren oder deaktivieren.
pub fn ftp_aktiv_setzen(an: bool) -> bool {
    speichern("ftp_enabled", if an { "1" } else { "0" })
}

pub fn lautstaerke_setzen(v: u8) -> bool {
    let v = v.min(10);
    LAUTSTAERKE.store(v, Ordering::Relaxed);
    TON_PROBE.store(true, Ordering::Relaxed);
    speichern("volume", &v.to_string())
}

/// Rekord im Zahlenschieber (0 ohne Eintrag).
pub fn rekord_zahlenschieber() -> u32 {
    zahl("best_number_slide").map_or(0, |v| v.clamp(0, u32::MAX as i64) as u32)
}

pub fn rekord_zahlenschieber_setzen(punkte: u32) -> bool {
    speichern("best_number_slide", &punkte.to_string())
}

/// Z7: Rekord der Schlange (Äpfel).
pub fn rekord_schlange() -> u32 {
    zahl("best_snake").map_or(0, |v| v.clamp(0, u32::MAX as i64) as u32)
}

pub fn rekord_schlange_setzen(punkte: u32) -> bool {
    speichern("best_snake", &punkte.to_string())
}

/// Z8: wenigste Züge bei „Paare“ (0 = noch keiner).
pub fn bestwert_paare() -> u32 {
    zahl("best_pairs").map_or(0, |v| v.clamp(0, u32::MAX as i64) as u32)
}

pub fn bestwert_paare_setzen(zuege: u32) -> bool {
    speichern("best_pairs", &zuege.to_string())
}

/// Z11: kürzeste Zeit (Sekunden) bei „Solitär“ (0 = noch keine).
pub fn bestzeit_solitaer() -> u32 {
    zahl("best_solitaire").map_or(0, |v| v.clamp(0, u32::MAX as i64) as u32)
}

pub fn bestzeit_solitaer_setzen(sekunden: u32) -> bool {
    speichern("best_solitaire", &sekunden.to_string())
}

/// Z14: Umrechner – zuletzt gewählter Bereich und Einheiten
/// (`Umrechner::als_text`), `None` vor dem ersten Schliessen.
pub fn umrechner() -> Option<String> {
    lesen("converter")
}

pub fn umrechner_setzen(wert: &str) -> bool {
    speichern("converter", wert)
}

/// Wecker stellen (Minute des Tages) und speichern.
pub fn wecker_setzen(minute: u32, an: bool) -> bool {
    let minute = minute % (24 * 60);
    WECKER.store(minute | u32::from(an) << 16, Ordering::Relaxed);
    speichern("alarm", &format!("{:02}:{:02}", minute / 60, minute % 60))
        && speichern("alarm_on", if an { "1" } else { "0" })
}

pub fn bildschirm_aus_setzen(s: u32) -> bool {
    BILDSCHIRM_AUS.store(s, Ordering::Relaxed);
    speichern("screen_off", &s.to_string())
}

pub fn native_device_registrieren() {
    static REGISTER: std::sync::Once = std::sync::Once::new();
    REGISTER.call_once(|| {
        if !kern::native_device::register(kern::native_device::Adapter {
            read: native_device_read, write: native_device_write,
        }) {
            kern::sys::debug_text("Native app: device adapter was already registered");
        }
    });
}

fn native_device_read(key: u32) -> Result<i32, i32> {
    use kern::native_device as device;
    Ok(match key {
        device::LANGUAGE => i32::from(sprache::aktuell() == Sprache::Deutsch),
        device::WIFI_CONNECTED => i32::from(kern::wlan::zustand().verbunden),
        device::BATTERY_PERCENT => i32::from(AKKU.load(Ordering::Relaxed)),
        device::BRIGHTNESS => i32::from(HELLIGKEIT.load(Ordering::Relaxed)),
        device::SCREEN_TIMEOUT => i32::try_from(BILDSCHIRM_AUS.load(Ordering::Relaxed)).map_err(|_| -33)?,
        #[cfg(feature = "experimental-hati-eapps")]
        device::HATI_AUTOSTART => i32::from(hati_autostart_geprueft()?),
        device::WIFI_IPV4 => {
            let state = kern::wlan::zustand();
            if state.verbunden { u32::from_be_bytes(state.ip) as i32 } else { 0 }
        }
        device::WIFI_RSSI | device::WIFI_CHANNEL => {
            let state = kern::wlan::zustand();
            if !state.verbunden { return Err(-5); }
            if key == device::WIFI_RSSI { state.rssi } else { i32::from(state.kanal) }
        }
        device::INTERNAL_FREE_KIB | device::INTERNAL_TOTAL_KIB |
        device::PSRAM_FREE_KIB | device::PSRAM_TOTAL_KIB => {
            let memory = crate::taskmanager::speicher_status().ok_or(-34)?;
            let bytes = match key {
                device::INTERNAL_FREE_KIB => memory[0].0,
                device::INTERNAL_TOTAL_KIB => memory[0].1,
                device::PSRAM_FREE_KIB => memory[1].0,
                _ => memory[1].1,
            };
            i32::try_from(bytes / 1024).map_err(|_| -33)?
        }
        _ => return Err(-33),
    })
}

fn native_device_write(key: u32, value: i32) -> Result<(), i32> {
    use kern::native_device as device;
    let saved = match key {
        device::LANGUAGE => match value {
            0 => sprache_setzen(Sprache::Englisch),
            1 => sprache_setzen(Sprache::Deutsch),
            _ => return Err(-33),
        },
        device::BRIGHTNESS if (1..=10).contains(&value) => helligkeit_setzen(value as u8),
        device::SCREEN_TIMEOUT if value >= 0 && AUS_WAHL.contains(&(value as u32)) =>
            bildschirm_aus_setzen(value as u32),
        #[cfg(feature = "experimental-hati-eapps")]
        device::HATI_AUTOSTART if matches!(value, 0 | 1) => hati_autostart_setzen(value == 1),
        device::REBOOT if value == 1 => {
            return if crate::shell::neustart_anfordern() { Ok(()) } else { Err(-34) };
        }
        _ => return Err(-33),
    };
    if saved { Ok(()) } else { Err(-9) }
}

pub fn ruhe_nach_setzen(s: u32) -> bool {
    RUHE_NACH.store(s, Ordering::Relaxed);
    speichern("sleep_after", &s.to_string())
}

pub fn touchpad_setzen(an: bool) -> bool {
    kern::sys::eingabe::touchpad_setzen(an);
    speichern("touchpad", if an { "1" } else { "0" })
}

pub fn hintergrund() -> Hintergrund {
    // Nur im Kern-Abschnitt sperren (pthread-Objekt im System-Heap; ein
    // zwangsweise angehaltenes Programm hält die Sperre nie)
    // Kopie im Heap des Aufrufers (M8, wie shell::symbol)
    crate::shell::sperre_vorbereiten(&HINTERGRUND);
    kern::geschuetzt(|| HINTERGRUND.lock().unwrap_or_else(|e| e.into_inner()).clone())
        .unwrap_or(Hintergrund::Verlauf(0))
}

/// Vorbereitetes Hintergrundbild: halbe Bildschirmgrösse in RGB565 (Kopf:
/// Breite, Höhe als u32 LE). 320×180 = 115 KB – die interne Partition hat
/// nur 1 MB (bis B0); `@icon` skaliert es beim Zeichnen aus dieser Quelle.
pub const HG_DATEI: &str = "/sys/settings/wallpaper.rgb";

/// Bild füllend auf halbe Bildschirmgrösse bringen und speichern.
pub fn hintergrund_vorbereiten(b: &kolibri::dekoder::Rgba, w: u32, h: u32) -> bool {
    let (w, h) = (w / 2, h / 2);
    let g = crate::shell::fuellend(b, w, h);
    let mut d = Vec::with_capacity(8 + (w * h * 2) as usize);
    d.extend_from_slice(&w.to_le_bytes());
    d.extend_from_slice(&h.to_le_bytes());
    for p in &g.px {
        d.extend_from_slice(&kern::grafik::zu565(*p).to_le_bytes());
    }
    let _ = kern::datei::ordner_erstellen(ORDNER);
    kern::datei::erstellen(HG_DATEI, &d).0 == kern::datei::OK
}

/// Hintergrundbild in Bildschirmgrösse, RGB565 (wie der Fensterpuffer).
pub struct Bild565 {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u16>,
}

/// Vorbereitetes Hintergrundbild, beim Zeichnen skaliert und mittig beschnitten.
pub struct HintergrundBild {
    bw: u32,
    bh: u32,
    w: u32,
    h: u32,
    sx: f32,
    sy: f32,
    ox: f32,
    oy: f32,
    daten: Vec<u8>,
}

impl HintergrundBild {
    pub(crate) fn lesen(w: u32, h: u32) -> Option<Self> {
        if w / 2 == 0 || h / 2 == 0 {
            return None;
        }
        let mut kopf = [0u8; 8];
        let (c, n) = kern::datei::lesen(HG_DATEI, 0, &mut kopf);
        if c != kern::datei::OK || n as usize != kopf.len() {
            return None;
        }
        let bw = u32::from_le_bytes(kopf[..4].try_into().ok()?);
        let bh = u32::from_le_bytes(kopf[4..].try_into().ok()?);
        let pixel = (bw as usize).checked_mul(bh as usize)?;
        // Auch nach einem Wechsel zurück zu 640×360 darf der native Cache
        // (640×400) gelesen werden; ungültige Grössen bleiben begrenzt.
        let max_pixel = ((w / 2) as usize).checked_mul((h / 2) as usize)?.max(640 * 400);
        if bw == 0 || bh == 0 || pixel > max_pixel {
            return None;
        }
        let groesse = pixel.checked_mul(2)?.checked_add(8)?;
        if kern::sys::programm_speicher_groesster_block().is_some_and(|n| n < groesse.saturating_add(4096)) {
            return None;
        }
        let mut daten = vec![0u8; groesse];
        let (c, n) = kern::datei::lesen(HG_DATEI, 0, &mut daten);
        if (c != kern::datei::OK && c != kern::datei::EOF) || n as usize != daten.len() || daten[..8] != kopf {
            return None;
        }
        let (crop_w, crop_h) = if bw == w / 2 && bh == h / 2 {
            (bw as f32, bh as f32)
        } else if u64::from(bw) * u64::from(h) > u64::from(bh) * u64::from(w) {
            (bh as f32 * w as f32 / h as f32, bh as f32)
        } else {
            (bw as f32, bw as f32 * h as f32 / w as f32)
        };
        Some(Self {
            bw,
            bh,
            w,
            h,
            sx: crop_w / w as f32,
            sy: crop_h / h as f32,
            ox: (bw as f32 - crop_w) / 2.0,
            oy: (bh as f32 - crop_h) / 2.0,
            daten,
        })
    }

    pub(crate) fn pixel(&self, x: u32, y: u32) -> u16 {
        let (bw, bh, w, h) = (self.bw, self.bh, self.w, self.h);
        let klein = |x: u32, y: u32| {
            let i = 8 + 2 * (y * bw + x) as usize;
            kern::grafik::von565(u16::from_le_bytes([self.daten[i], self.daten[i + 1]]))
        };
        if (bw < 2 || bh < 2) && bw == w / 2 && bh == h / 2 {
            return kern::grafik::zu565(klein(x * bw / w, y * bh / h));
        }
        let fx = ((x as f32 + 0.5) * self.sx + self.ox - 0.5).clamp(0.0, (bw - 1) as f32);
        let fy = ((y as f32 + 0.5) * self.sy + self.oy - 0.5).clamp(0.0, (bh - 1) as f32);
        let (x0, y0) = (fx as u32, fy as u32);
        let (x1, y1) = ((x0 + 1).min(bw - 1), (y0 + 1).min(bh - 1));
        let (ax, ay) = (fx - x0 as f32, fy - y0 as f32);
        let (a, b, c, e) = (klein(x0, y0), klein(x1, y0), klein(x0, y1), klein(x1, y1));
        let mut v = 0u32;
        for s in 0..3 {
            let k = |q: u32| (q >> (8 * s) & 255) as f32;
            let o = k(a) * (1.0 - ax) + k(b) * ax;
            let u = k(c) * (1.0 - ax) + k(e) * ax;
            v |= ((o * (1.0 - ay) + u * ay).round() as u32 & 255) << (8 * s);
        }
        kern::grafik::zu565(v)
    }
}

/// Vorbereitetes Hintergrundbild bilinear auf Bildschirmgrösse vergrössern.
pub fn hintergrund_lesen(w: u32, h: u32) -> Option<Bild565> {
    let b = HintergrundBild::lesen(w, h)?;
    let mut px = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            px.push(b.pixel(x, y));
        }
    }
    Some(Bild565 { w, h, px })
}

/// Hintergrund setzen, speichern, Desktop neu zeichnen.
pub fn hintergrund_setzen(h: Hintergrund) -> bool {
    let wert = match &h {
        Hintergrund::Verlauf(i) => i.to_string(),
        Hintergrund::Bild(p) => p.clone(),
    };
    kern::kern_abschnitt(|| *HINTERGRUND.lock().unwrap_or_else(|e| e.into_inner()) = Some(h.clone()));
    let ok = speichern("wallpaper", &wert);
    kern::sys::alle_neu_zeichnen();
    ok
}

/// Ist die Ersteinrichtung (P4) schon abgeschlossen?
pub fn einrichtung_fertig() -> bool {
    zahl("setup") == Some(1)
}

/// Ersteinrichtung zeigen? Nur wenn `/sys` eingehängt ist (sonst lässt sich
/// nichts speichern) und sie noch nicht abgeschlossen wurde.
pub fn einrichtung_noetig() -> bool {
    kern::datei::einhaengungen().iter().any(|(p, _)| p == "sys") && !einrichtung_fertig()
}

/// Ersteinrichtung abschliessen (nicht mehr beim Start zeigen).
pub fn einrichtung_abschliessen() -> bool {
    speichern("setup", "1")
}

/// Uhr stellen (UTC) und die Zeit als Rückfall sichern.
pub fn uhr_setzen(utc: i64) -> bool {
    kern::zeit::unix_setzen(utc);
    uhr_sichern()
}

/// Aktuelle Zeit sichern (nur wenn gestellt).
pub fn uhr_sichern() -> bool {
    let t = kern::zeit::unix();
    t >= UHR_GUELTIG_AB && speichern("clock", &t.to_string())
}
