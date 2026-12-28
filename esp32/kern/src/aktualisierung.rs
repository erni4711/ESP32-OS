//! Updates über WLAN (U1, Auftrag 12.7): neueste Version vom GitHub-Release
//! holen. Die Firmware meldet ihre [`Quelle`] an (HTTPS mit
//! Zertifikatsprüfung, Prüfsumme, OTA in den zweiten ESP32-OS-Platz,
//! Rückfall per Bootloader-Rollback); am PC gibt es die [`Simulation`].
//! Versionsvergleich hier ([`neuer`]), damit er testbar ist.

use crate::abruf::{Nebenher, STAPEL_TLS};
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

/// Eine gefundene neuere Version.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Freigabe {
    /// Tag des Releases, z. B. „v1.0.1“.
    pub version: String,
    /// Abbild (`esp32os.bin`).
    pub bild_url: String,
    /// Prüfsumme (`esp32os.bin.sha256`, SHA-256 hexadezimal).
    pub pruef_url: String,
}

/// Rückruf während eines Downloads mit dem Stand in Prozent, auch ohne
/// Fortschritt; `true` bricht ab (Ergebnis dann [`abgebrochen`]).
pub type Fortschritt<'a> = &'a mut dyn FnMut(u32) -> bool;

/// Fehlertext, wenn [`Fortschritt`] abgebrochen hat.
pub fn abgebrochen() -> String {
    crate::sprache::t("Cancelled.", "Abgebrochen.").to_string()
}

/// Quelle der Updates (Board: GitHub über HTTPS).
pub trait Quelle: Send + Sync {
    /// Neueste Freigabe holen (ohne Vergleich mit der laufenden Version).
    fn neueste(&self) -> Result<Freigabe, String>;
    /// Herunterladen, Prüfsumme prüfen, in den zweiten Platz schreiben und
    /// als Startplatz setzen. Danach startet die
    /// Firmware neu (Rückfall, wenn die neue Version sich nicht meldet).
    fn installieren(&self, f: &Freigabe, fortschritt: Fortschritt) -> Result<(), String>;
}

static QUELLE: OnceLock<Box<dyn Quelle>> = OnceLock::new();
/// Nur ein Vorgang zur Zeit.
static BETRIEB: Mutex<()> = Mutex::new(());

/// Quelle anmelden (Firmware, einmal).
pub fn quelle_setzen(q: Box<dyn Quelle>) -> bool {
    crate::kern_abschnitt(|| QUELLE.set(q).is_ok())
}

pub fn vorhanden() -> bool {
    QUELLE.get().is_some()
}

/// Zahlen einer Version: „v1.2.3“ → [1, 2, 3]; „1.0-dev (…)“ → [1, 0] +
/// Vorabversion. Leer, wenn nichts Zahlenartiges vorne steht.
fn teile(v: &str) -> (Vec<u32>, bool) {
    let v = v.trim().trim_start_matches(['v', 'V']);
    let kern_teil: String = v.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    // Z19: zu grosse Stellen zählen als u32::MAX – vorher fielen sie weg und
    // die folgenden Stellen rutschten nach vorn
    let zahlen: Vec<u32> = kern_teil.split('.').filter(|s| !s.is_empty()).map(|s| s.parse().unwrap_or(u32::MAX)).collect();
    let rest = &v[kern_teil.len()..];
    let vorab = rest.starts_with('-');
    (zahlen, vorab)
}

/// Ist `kandidat` neuer als `aktuell`? Fehlende Stellen zählen als 0, eine
/// Vorabversion (`-dev`, `-rc1`) ist älter als dieselbe Freigabe.
pub fn neuer(aktuell: &str, kandidat: &str) -> bool {
    let ((a, a_vorab), (k, k_vorab)) = (teile(aktuell), teile(kandidat));
    if k.is_empty() {
        return false;
    }
    let n = a.len().max(k.len());
    for i in 0..n {
        let (x, y) = (a.get(i).copied().unwrap_or(0), k.get(i).copied().unwrap_or(0));
        if y != x {
            return y > x;
        }
    }
    a_vorab && !k_vorab
}

fn quelle() -> Result<&'static dyn Quelle, String> {
    QUELLE.get().map(|q| &**q).ok_or_else(|| crate::sprache::t("Updates are not available here.", "Updates gibt es hier nicht.").to_string())
}

/// Nach Updates suchen: `Ok(Some(..))` = neuere Version, `Ok(None)` =
/// aktuell.
fn pruefen_innen(aktuell: &str) -> Result<Option<Freigabe>, String> {
    let q = quelle()?;
    let _b = betrieb_sperren()?;
    let f = q.neueste()?;
    Ok(neuer(aktuell, &f.version).then_some(f))
}

/// Ein Download in einem eigenen Faden (geschützt: `BETRIEB`, HTTPS und
/// Flash). Hier läuft derweil `fortschritt` weiter, auch solange der Server
/// noch gar nicht geantwortet hat: Das Fenster bleibt bedienbar.
#[cfg_attr(target_os = "espidf", optimize(size))]
fn laden(was: Box<dyn FnOnce(Fortschritt) -> Result<(), String> + Send>, fortschritt: Fortschritt) -> Result<(), String> {
    let stand = Arc::new((AtomicU32::new(0), AtomicBool::new(false)));
    let dort = stand.clone();
    let arbeit = Nebenher::neu(STAPEL_TLS, move || {
        crate::geschuetzt(|| {
            let _b = betrieb_sperren()?;
            was(&mut |p| {
                dort.0.store(p, Relaxed);
                dort.1.load(Relaxed) || crate::prozess::ende_angefordert()
            })
        })
    });
    let mut halt = None;
    loop {
        if let Some(r) = arbeit.fertig() {
            return r;
        }
        let p = stand.0.load(Relaxed);
        if fortschritt(p) {
            stand.1.store(true, Relaxed);
            let seit = *halt.get_or_insert_with(crate::sys::zeitzaehler);
            // Auf einen Server, der schweigt, wartet nur der Faden. (Ist alles
            // da, wird es noch geprüft und gilt dann)
            if p < 100 && crate::sys::zeitzaehler().wrapping_sub(seit) > 200 {
                return Err(abgebrochen());
            }
        }
        crate::sys::warten(1);
    }
}

/// Z19: nicht im Kern-Abschnitt auf einen laufenden Download warten (dort
/// wäre das Programm nicht zu beenden) – wie bei den Abbildern sofort melden.
fn betrieb_sperren() -> Result<std::sync::MutexGuard<'static, ()>, String> {
    crate::kern_abschnitt(|| match BETRIEB.try_lock() {
        Ok(g) => Some(g),
        Err(std::sync::TryLockError::Poisoned(e)) => Some(e.into_inner()),
        Err(std::sync::TryLockError::WouldBlock) => None,
    })
    .ok_or_else(|| crate::sprache::t("Another download is still running. Try again afterwards.", "Ein anderer Download läuft noch. Versuche es danach nochmals.").to_string())
}

/// Werte eines Schlüssels im JSON (nur einfache Zeichenketten, wie die
/// GitHub-API sie liefert; Escapes kommen in Tags/URLs nicht vor).
fn json_texte<'a>(json: &'a str, schluessel: &str) -> Vec<&'a str> {
    let muster = format!("\"{schluessel}\"");
    let mut v = Vec::new();
    let mut rest = json;
    while let Some(i) = rest.find(&muster) {
        rest = &rest[i + muster.len()..];
        let Some(nach) = rest.trim_start().strip_prefix(':') else { continue };
        let Some(wert) = nach.trim_start().strip_prefix('"') else { continue };
        if let Some(ende) = wert.find('"') {
            v.push(&wert[..ende]);
        }
    }
    v
}

/// Antwort von `releases/latest` → Freigabe (Tag, `esp32os.bin`,
/// `esp32os.bin.sha256`). Nur HTTPS-Adressen werden angenommen.
pub fn freigabe_aus_json(json: &str) -> Result<Freigabe, String> {
    freigabe_fuer_board(json, "", false)
}

/// Wie [`freigabe_aus_json`] für ein Board: Dateien mit dem Präfix des
/// Boards (`""` Waveshare, `"guition-"` Guition: `guition-esp32os.bin` und
/// `guition-esp32os.bin.sha256`) – nie die eines anderen Boards, weil der
/// Name genau nach dem letzten `/` verglichen wird. `http_erlaubt` nur für
/// die lokale Testquelle der Entwicklungs-Builds.
pub fn freigabe_fuer_board(json: &str, praefix: &str, http_erlaubt: bool) -> Result<Freigabe, String> {
    // unlesbare Antwort, oder im Release fehlt etwas für dieses Board
    let fehlt = || crate::sprache::t("There is no update for this device yet.", "Für dieses Gerät gibt es noch kein Update.").to_string();
    let version = json_texte(json, "tag_name").first().ok_or_else(fehlt)?.to_string();
    let bild = format!("{praefix}esp32os.bin");
    let pruef = format!("{bild}.sha256");
    Ok(Freigabe {
        version,
        bild_url: datei_url_fuer(json, &bild, http_erlaubt).ok_or_else(fehlt)?,
        pruef_url: datei_url_fuer(json, &pruef, http_erlaubt).ok_or_else(fehlt)?,
    })
}

// ------------------------------------------------------------ D3 App-Store

/// D3: Programme, die als eigenes Abbild im Release liegen (Doom, Quake):
/// Platz (Partition) und Dateiname im Release.
pub trait Abbilder: Send + Sync {
    /// Liegt ein gültiges Abbild im Platz? None = Platz fehlt / unbekannt.
    fn vorhanden(&self, platz: &str) -> Option<bool>;
    /// Version des Abbilds; leer: von vor 1.4, None: unbekannt.
    fn fassung(&self, platz: &str) -> Option<String>;
    /// Aus dem neuesten Release laden (HTTPS, Zertifikat geprüft), SHA-256
    /// gegen `SHA256SUMS`, in den Platz schreiben – ohne Startplatz-Wechsel.
    fn installieren(&self, platz: &str, datei: &str, fortschritt: Fortschritt) -> Result<(), String>;
    /// Kopf des Abbilds löschen (startet danach nicht, gilt als entfernt).
    fn entfernen(&self, platz: &str) -> Result<(), String>;
}

static ABBILDER: OnceLock<Box<dyn Abbilder>> = OnceLock::new();

/// Quelle der Abbilder anmelden (Firmware bzw. Test, einmal).
pub fn abbilder_setzen(a: Box<dyn Abbilder>) -> bool {
    crate::kern_abschnitt(|| ABBILDER.set(a).is_ok())
}

pub fn abbild_vorhanden(platz: &str) -> Option<bool> {
    ABBILDER.get()?.vorhanden(platz)
}

/// K284: Das Abbild im Platz ist älter als `version` (ein Update über WLAN
/// erneuert nur das System, nicht die Spiele).
pub fn abbild_alt(platz: &str, version: &str) -> bool {
    ABBILDER.get().is_some_and(|a| a.vorhanden(platz) == Some(true) && a.fassung(platz).is_some_and(|f| neuer(&f, version)))
}

fn abbilder() -> Result<&'static dyn Abbilder, String> {
    ABBILDER.get().map(|a| &**a).ok_or_else(|| crate::sprache::t("Downloads are not available here.", "Downloads gibt es hier nicht.").to_string())
}

/// Installieren (ein Vorgang zur Zeit, wie beim Update).
pub fn abbild_installieren(platz: &'static str, datei: &'static str, fortschritt: Fortschritt) -> Result<(), String> {
    let a = abbilder()?;
    laden(Box::new(move |p| a.installieren(platz, datei, p)), fortschritt)
}

pub fn abbild_entfernen(platz: &str) -> Result<(), String> {
    let a = abbilder()?;
    crate::geschuetzt(|| {
        let _b = betrieb_sperren()?;
        a.entfernen(platz)
    })
}

/// URL der Release-Datei mit genau diesem Namen (nur HTTPS; `…/doomapp.bin`,
/// nie `…/guition-doomapp.bin`).
pub fn datei_url(json: &str, datei: &str) -> Option<String> {
    datei_url_fuer(json, datei, false)
}

/// Wie [`datei_url`]; `http_erlaubt` nur für die lokale Testquelle.
pub fn datei_url_fuer(json: &str, datei: &str, http_erlaubt: bool) -> Option<String> {
    let endung = format!("/{datei}");
    json_texte(json, "browser_download_url")
        .into_iter()
        .find(|u| (u.starts_with("https://") || (http_erlaubt && u.starts_with("http://"))) && u.ends_with(&endung))
        .map(|u| u.to_string())
}

/// Prüfsumme einer Datei aus `SHA256SUMS` (Zeilen „hex  name“ oder
/// „hex *name“).
pub fn sha256_fuer(summen: &str, datei: &str) -> Option<[u8; 32]> {
    summen.lines().find_map(|z| {
        let (hex, name) = z.trim().split_once(char::is_whitespace)?;
        (name.trim().trim_start_matches('*') == datei).then(|| sha256_aus_text(hex)).flatten()
    })
}

/// Prüfsummendatei (`sha256sum`-Format: 64 Hex-Ziffern, dann Name) → Bytes.
pub fn sha256_aus_text(t: &str) -> Option<[u8; 32]> {
    // Z19: genau 64 Hex-Ziffern, danach Ende oder Leerraum (vorher ging
    // „+a“ als 0x0a durch und ein 65. Zeichen fiel nicht auf)
    let t = t.trim().as_bytes();
    let hex = t.get(..64)?;
    if !hex.iter().all(u8::is_ascii_hexdigit) || t.get(64).is_some_and(|c| !c.is_ascii_whitespace()) {
        return None;
    }
    let mut sha = [0u8; 32];
    for (i, b) in sha.iter_mut().enumerate() {
        *b = u8::from_str_radix(core::str::from_utf8(&hex[2 * i..2 * i + 2]).ok()?, 16).ok()?;
    }
    Some(sha)
}

/// Simulierte Quelle (PC-Tests): feste neueste Version; Installieren meldet
/// Fortschritt und merkt sich die Version.
pub struct Simulation {
    pub neueste: Freigabe,
    pub installiert: Mutex<Option<String>>,
}

impl Quelle for Simulation {
    fn neueste(&self) -> Result<Freigabe, String> {
        Ok(self.neueste.clone())
    }

    fn installieren(&self, f: &Freigabe, fortschritt: Fortschritt) -> Result<(), String> {
        for p in [0, 25, 50, 75, 100] {
            if fortschritt(p) {
                return Err(abgebrochen());
            }
        }
        let v = f.version.clone();
        crate::kern_abschnitt(|| *self.installiert.lock().unwrap_or_else(|e| e.into_inner()) = Some(v));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{datei_url, freigabe_aus_json, neuer, sha256_aus_text, sha256_fuer};

    /// D3: Datei genau nach Namen (nie die eines anderen Boards), Prüfsumme
    /// aus SHA256SUMS, nur HTTPS.
    #[test]
    fn app_store_datei_und_pruefsumme() {
        let json = r#"{"tag_name":"v1.0.5","assets":[{"browser_download_url":"https://x/guition-doomapp.bin"},{"browser_download_url":"https://x/doomapp.bin"},{"browser_download_url":"http://y/quakeapp.bin"},{"browser_download_url":"https://x/SHA256SUMS"}]}"#;
        assert_eq!(datei_url(json, "doomapp.bin").as_deref(), Some("https://x/doomapp.bin"));
        assert_eq!(datei_url(json, "quakeapp.bin"), None, "nur HTTPS");
        assert_eq!(datei_url(json, "fehlt.bin"), None);
        let a = "ab".repeat(32);
        let b = "cd".repeat(32);
        let summen = format!("{a}  guition-doomapp.bin\n{b}  doomapp.bin\n{a} *quakeapp.bin\n");
        assert_eq!(sha256_fuer(&summen, "doomapp.bin"), Some([0xCD; 32]));
        assert_eq!(sha256_fuer(&summen, "quakeapp.bin"), Some([0xAB; 32]));
        assert_eq!(sha256_fuer(&summen, "esp32os.bin"), None);
        assert_eq!(sha256_fuer("kaputt  doomapp.bin", "doomapp.bin"), None);
    }

    #[test]
    fn release_json_und_pruefsumme() {
        let json = r#"{"url":"x","tag_name": "v1.0.1","name":"ESP32-OS 1.0.1","assets":[
            {"name":"esp32os.bin.sha256","browser_download_url":"https://github.com/o/r/releases/download/v1.0.1/esp32os.bin.sha256"},
            {"name":"esp32os.bin","browser_download_url":"https://github.com/o/r/releases/download/v1.0.1/esp32os.bin"},
            {"name":"doom.zip","browser_download_url":"https://github.com/o/r/releases/download/v1.0.1/doom.zip"}]}"#;
        let f = freigabe_aus_json(json).unwrap();
        assert_eq!(f.version, "v1.0.1");
        assert!(f.bild_url.ends_with("/v1.0.1/esp32os.bin"));
        assert!(f.pruef_url.ends_with("/esp32os.bin.sha256"));
        // nur HTTPS
        let unsicher = json.replace("https://github.com/o/r/releases/download/v1.0.1/esp32os.bin\"", "http://x/esp32os.bin\"");
        assert!(freigabe_aus_json(&unsicher).is_err());
        assert!(freigabe_aus_json(r#"{"message":"Not Found"}"#).is_err());
        let sha = sha256_aus_text("5816b69f00112233445566778899aabbccddeeff00112233445566778899aabb  esp32os.bin
").unwrap();
        assert_eq!(sha[0], 0x58);
        assert_eq!(sha[31], 0xbb);
        assert!(sha256_aus_text("zu kurz").is_none());
        assert!(sha256_aus_text(&"zz".repeat(32)).is_none());
        // Z19: kein Vorzeichen als Ziffer, keine 65. Ziffer
        assert!(sha256_aus_text(&format!("+a{}", "00".repeat(31))).is_none());
        assert!(sha256_aus_text(&format!("{}0  esp32os.bin", "00".repeat(32))).is_none());
        assert!(sha256_aus_text(&"00".repeat(32)).is_some());
    }

    #[test]
    fn versionen_vergleichen() {
        assert!(neuer("1.0-dev (2026-11-21)", "v1.0.0"), "Freigabe neuer als Vorabversion");
        assert!(neuer("1.0-dev (2026-11-21)", "v1.0"));
        assert!(!neuer("1.0.0", "v1.0.0"));
        assert!(neuer("1.0.0", "v1.0.1"));
        assert!(neuer("", "1.4") && !neuer("1.4", "1.4"), "Spiele (abbild_alt)");
        assert!(neuer("1.9.9", "v1.10.0"), "Zahlen, nicht Text");
        assert!(!neuer("1.10.0", "v1.9.9"));
        assert!(!neuer("1.0.0", "v1.0.0-rc1"), "Vorabversion älter");
        assert!(neuer("1.0.0-rc1", "v1.0.0"));
        assert!(!neuer("2.0", "v1.99"));
        assert!(!neuer("1.0", "kaputt"), "kein Tag");
        assert!(!neuer("1.0", ""));
        // Z19: übergrosse Stelle bleibt an ihrem Platz (vorher wurde
        // „1.99999999999.0“ zu [1, 0] und war älter als 1.5.0)
        assert!(neuer("1.5.0", "v1.99999999999.0"), "grosse Stelle zählt als sehr gross");
        assert!(!neuer("2.0.0", "v1.99999999999.9"));
    }
}

// ---- Öffentliche Einstiege: geschützt (Zwangsbeenden, A6)

/// [`pruefen_innen`] im geschützten Abschnitt (`BETRIEB`, HTTPS und Flash).
pub fn pruefen(aktuell: &str) -> Result<Option<Freigabe>, String> {
    crate::geschuetzt(|| pruefen_innen(aktuell))
}

/// Freigabe installieren (gilt ab dem nächsten Neustart).
pub fn installieren(f: &Freigabe, fortschritt: Fortschritt) -> Result<(), String> {
    let (q, f) = (quelle()?, f.clone());
    laden(Box::new(move |p| q.installieren(&f, p)), fortschritt)
}

#[cfg(test)]
mod board_asset_tests {
    use super::*;

    /// A release may also carry the Guition files ("guition-..."): the updater
    /// must never pick one of them.
    #[test]
    fn updater_ignores_other_boards_assets() {
        let asset = |n: &str| format!("{{\"browser_download_url\": \"https://x/{n}\"}}");
        let json = |names: &[&str]| {
            format!(
                "{{\"tag_name\": \"v9\", \"assets\": [{}]}}",
                names.iter().map(|n| asset(n)).collect::<Vec<_>>().join(",")
            )
        };
        // Guition: nur die eigenen Dateien, nie die des Waveshare
        let waveshare_only = ["esp32os.bin", "esp32os.bin.sha256"];
        assert!(freigabe_fuer_board(&json(&waveshare_only), "guition-", false).is_err());
        let g = freigabe_fuer_board(&json(&["esp32os.bin", "esp32os.bin.sha256", "guition-esp32os.bin", "guition-esp32os.bin.sha256"]), "guition-", false).expect("Guition files");
        assert_eq!(
            (g.bild_url.as_str(), g.pruef_url.as_str()),
            ("https://x/guition-esp32os.bin", "https://x/guition-esp32os.bin.sha256")
        );
        // App-Store: Abbilder und Prüfsummenliste je Board
        let alle = json(&["doomapp.bin", "guition-doomapp.bin", "SHA256SUMS", "guition-SHA256SUMS"]);
        assert_eq!(datei_url(&alle, "guition-doomapp.bin").as_deref(), Some("https://x/guition-doomapp.bin"));
        assert_eq!(datei_url(&alle, "doomapp.bin").as_deref(), Some("https://x/doomapp.bin"));
        assert_eq!(datei_url(&alle, "guition-SHA256SUMS").as_deref(), Some("https://x/guition-SHA256SUMS"));
        assert_eq!(datei_url(&json(&["doomapp.bin"]), "guition-doomapp.bin"), None);
        assert_eq!(datei_url(&json(&["guition-doomapp.bin"]), "doomapp.bin"), None);
        // lokale Testquelle: HTTP nur, wenn ausdrücklich erlaubt
        let lokal = "{\"tag_name\": \"v9\", \"assets\": [{\"browser_download_url\": \"http://192.168.1.2:8765/guition-esp32os.bin\"}, {\"browser_download_url\": \"http://192.168.1.2:8765/guition-esp32os.bin.sha256\"}]}";
        assert!(freigabe_fuer_board(lokal, "guition-", false).is_err());
        assert!(freigabe_fuer_board(lokal, "guition-", true).is_ok());
        assert!(freigabe_fuer_board(lokal, "", true).is_err());
        let guition_only = ["guition-esp32os.bin", "guition-esp32os.bin.sha256"];
        assert!(freigabe_aus_json(&json(&guition_only)).is_err());
        let both = ["guition-esp32os.bin", "guition-esp32os.bin.sha256", "esp32os.bin", "esp32os.bin.sha256"];
        let f = freigabe_aus_json(&json(&both)).expect("Waveshare files");
        assert_eq!(
            (f.bild_url.as_str(), f.pruef_url.as_str()),
            ("https://x/esp32os.bin", "https://x/esp32os.bin.sha256")
        );
    }
}
