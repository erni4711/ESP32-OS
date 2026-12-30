//! Doom auf dem Board: Die WAD liegt seit B0 als Datei auf der internen
//! FAT-Partition (`/daten/doom/DOOM1.WAD`, frühere Versionen) oder auf der
//! SD-Karte (`ESP32-OS/doom/`, seit 13.12. ohne Kopie nach /daten) und wird
//! beim Start in den PSRAM geladen;
//! Konfiguration und Spielstände liegen daneben unter `/daten/doom/`.

use esp_idf_svc::sys;

/// Ordner für Doom (Konfiguration, Spielstände), mit „/“ am Ende.
pub const ORDNER: &str = "/daten/doom/";

/// WAD auf der internen FAT-Partition (ab B0).
pub const WAD_DATEI: &str = "/daten/doom/DOOM1.WAD";
/// Auf der SD-Karte (fehlt sie in /daten, wird sie von hier geladen).
pub const WAD_SD: &str = "/sdcard/ESP32-OS/doom/DOOM1.WAD";

/// Platz für Dooms Bild (`N` Byte, genullt) im internen RAM: Wände zeichnet
/// Doom Spalte um Spalte, fast jeder Punkt liegt in einer anderen Cachezeile
/// (K366). Zu holen, bevor die Bildstreifen ihn zerstückeln.
pub fn bild_platz<const N: usize>() -> Option<&'static mut [u8; N]> {
    // SAFETY: genullte Bytes sind ein gültiges Feld; niemand gibt sie frei.
    unsafe { (sys::heap_caps_aligned_calloc(128, 1, N, sys::MALLOC_CAP_INTERNAL | sys::MALLOC_CAP_8BIT) as *mut [u8; N]).as_mut() }
}

/// DOOM1.WAD in den PSRAM laden: aus /daten, sonst von der SD-Karte.
/// Prüft den WAD-Kopf.
pub fn wad_laden() -> Option<&'static [u8]> {
    if !crate::daten::einbinden() {
        return None;
    }
    let t0 = crate::hw::now_us();
    let v = match std::fs::read(WAD_DATEI) {
        Ok(v) => v,
        Err(_) => {
            log::warn!("Doom: {WAD_DATEI} fehlt – lade {WAD_SD}");
            if crate::speicher::sd_einbinden() != 0 {
                log::error!("Doom: keine SD-Karte – DOOM1.WAD (Shareware) nach ESP32-OS/doom/ auf die SD legen");
                return None;
            }
            // Direkt von der SD-Karte laden (wie das Quake-PAK): das Kopieren
            // nach /daten dauerte am Waveshare 39 s ohne Bild (Extremtest
            // 13.12.), Laden von der SD 1,9 s. Liegt sie schon in /daten
            // (frühere Versionen), wird sie weiter von dort geladen.
            let v = std::fs::read(WAD_SD).inspect_err(|e| log::error!("Doom: {WAD_SD}: {e}")).ok()?;
            log::info!("Doom: WAD von der SD-Karte ({} KB)", v.len() / 1024);
            v
        }
    };
    pruefen(v, t0)
}

/// WAD-Kopf prüfen und die Daten für die ganze Laufzeit behalten.
fn pruefen(v: Vec<u8>, t0: i64) -> Option<&'static [u8]> {
    // Z21: auch Verzeichnis und Lumps (abgeschnitten kopierte Datei)
    if !konsole::spieldaten::wad_gueltig(&v) {
        log::error!("Doom: DOOM1.WAD ist keine vollständige WAD");
        return None;
    }
    log::info!("Doom: WAD {} KB in {} ms geladen", v.len() / 1024, (crate::hw::now_us() - t0) / 1000);
    Some(Box::leak(v.into_boxed_slice()))
}

pub fn ordner_anlegen() -> bool {
    if !crate::daten::einbinden() {
        return false;
    }
    match std::fs::create_dir_all("/daten/doom/saves") {
        Ok(()) => true,
        Err(e) => {
            log::error!("Doom: Ordner /daten/doom: {e}");
            false
        }
    }
}
