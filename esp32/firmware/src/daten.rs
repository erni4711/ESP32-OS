//! FAT-Partition „daten“ (16 MB im Flash ab B0, mit Verschleissausgleich)
//! unter `/daten`: ESP32-OS-Einstellungen (`/sys`), Doom-WAD,
//! -Konfiguration und -Spielstände, Quake-Konfiguration, die Würfelwelt.

use crate::hw::zeroed;
use esp_idf_svc::sys::{self, esp};
use kern::journal::{Flash, Journal, SEKTOR, Umzug};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

static EINGEBUNDEN: AtomicBool = AtomicBool::new(false);

/// Z77: Journal für einzelne Sektoren (`kern::journal`). Es liegt in der
/// Lücke zwischen `otadata` und `esp32os_a`, die in beiden
/// Partitionstabellen frei ist – kein Umbau, auch nicht nach einem Update.
/// Dazu der Stand des Verschleissausgleichs: Er verrät, ob seit einem
/// unterbrochenen Schreiben eine Version ohne Journal lief.
static JOURNAL: Mutex<Option<(Journal, Umzug)>> = Mutex::new(None);

unsafe extern "C" {
    fn esp32os_journal_anschliessen(wl: sys::wl_handle_t) -> i32;
    fn esp32os_daten_oeffnen() -> i32;
    fn esp32os_daten_schliessen();
    fn esp32os_daten_lesen(sektor: u32, ziel: *mut u8) -> i32;
    fn esp32os_daten_schreiben(sektor: u32, daten: *const u8) -> i32;
}

/// Roher Flash (Hauptchip) für das Journal.
struct Roh;

impl Flash for Roh {
    fn lesen(&self, adresse: u32, ziel: &mut [u8]) -> bool {
        // SAFETY: gültiger Puffer; Adresse liegt in der freien Lücke.
        unsafe { sys::esp_flash_read(core::ptr::null_mut(), ziel.as_mut_ptr().cast(), adresse, ziel.len() as u32) == 0 }
    }
    fn loeschen(&self, adresse: u32) -> bool {
        // SAFETY: ein Sektor in der freien Lücke.
        unsafe { sys::esp_flash_erase_region(core::ptr::null_mut(), adresse, SEKTOR as u32) == 0 }
    }
    fn schreiben(&self, adresse: u32, daten: &[u8]) -> bool {
        // SAFETY: gültiger Puffer; Adresse liegt in der freien Lücke.
        unsafe { sys::esp_flash_write(core::ptr::null_mut(), daten.as_ptr().cast(), adresse, daten.len() as u32) == 0 }
    }
}

/// Lücke hinter `otadata` bis `esp32os_a`: (Adresse, Sektoren).
fn luecke() -> Option<(u32, usize)> {
    use sys::{esp_partition_find_first as finden, *};
    // SAFETY: Abfrage der Partitionstabelle; die Zeiger bleiben gültig.
    unsafe {
        let ota = finden(esp_partition_type_t_ESP_PARTITION_TYPE_DATA, esp_partition_subtype_t_ESP_PARTITION_SUBTYPE_DATA_OTA, core::ptr::null()).as_ref()?;
        let app = finden(esp_partition_type_t_ESP_PARTITION_TYPE_APP, esp_partition_subtype_t_ESP_PARTITION_SUBTYPE_APP_OTA_0, core::ptr::null()).as_ref()?;
        let ab = ota.address + ota.size;
        let n = app.address.checked_sub(ab)? as usize / SEKTOR;
        (n >= 3).then_some((ab, n.min(14)))
    }
}

/// Partition „daten“: (Adresse, Grösse).
fn partition() -> Option<(u32, u32)> {
    use sys::*;
    // SAFETY: Abfrage der Partitionstabelle; der Zeiger bleibt gültig.
    let p = unsafe { esp_partition_find_first(esp_partition_type_t_ESP_PARTITION_TYPE_DATA, esp_partition_subtype_t_ESP_PARTITION_SUBTYPE_DATA_FAT, c"daten".as_ptr()).as_ref()? };
    Some((p.address, p.size))
}

fn journal<R>(f: impl FnOnce(&mut Journal, &mut Umzug) -> R) -> Option<R> {
    JOURNAL.lock().unwrap_or_else(|e| e.into_inner()).as_mut().map(|(j, u)| f(j, u))
}

/// Von FATFS (daten_journal.c), vor dem Überschreiben eines Sektors.
#[unsafe(no_mangle)]
extern "C" fn esp32os_journal_sichern(sektor: u32, daten: *const u8) -> i32 {
    // SAFETY: FATFS übergibt einen ganzen Sektor.
    let d = unsafe { core::slice::from_raw_parts(daten, SEKTOR) };
    journal(|j, u| j.sichern(&Roh, u.epoche(&Roh), sektor, d)).flatten().map_or(-1, |s| s.nummer() as i32)
}

#[unsafe(no_mangle)]
extern "C" fn esp32os_journal_fertig(satz: i32) {
    journal(|j, _| j.fertig(&Roh, kern::journal::Satz::von(satz as usize)));
}

/// Nebenher (alle paar Sekunden): benutzte Plätze im Voraus löschen, damit
/// das nächste Speichern nicht darauf wartet.
pub fn journal_vorbereiten() {
    journal(|j, _| j.vorbereiten(&Roh));
}

/// Vor dem Einbinden: Unterbrochenes Schreiben nachholen; beschädigte Teile
/// der Dateitabelle aus ihrer Kopie ergänzen (Schaden von Versionen ohne
/// Journal); Platz freigeben, den ein Abbruch belegt zurückliess.
fn journal_start() {
    let Some((ab, n)) = luecke() else {
        log::warn!("Journal: keine freien Sektoren – der interne Speicher ist nicht gegen Stromausfall gesichert");
        return;
    };
    let Some(mut j) = Journal::oeffnen(&Roh, ab, n) else {
        log::error!("Journal: Sektoren ab 0x{ab:x} nicht lesbar");
        return;
    };
    // SAFETY: Verschleissausgleich allein geöffnet, noch ohne Dateisystem.
    if unsafe { esp32os_daten_oeffnen() } != 0 {
        log::error!("Journal: Partition nicht lesbar");
        return;
    }
    if let Some(mut u) = partition().and_then(|(a, l)| Umzug::lesen(&Roh, a, l)) {
        // SAFETY: ganzer Sektor aus dem Puffer.
        let schreiben = |s: u32, d: &[u8]| unsafe { esp32os_daten_schreiben(s, d.as_ptr()) == 0 };
        // SAFETY: ganzer Sektor in den Puffer.
        let lesen = |s: u32, z: &mut [u8]| unsafe { esp32os_daten_lesen(s, z.as_mut_ptr()) == 0 };
        let r = j.nachholen(&Roh, u.epoche(&Roh), schreiben);
        if r != Default::default() {
            log::warn!("Journal: {} unterbrochene Schreibvorgänge nachgeholt, {} veraltet", r.sektoren, r.veraltet);
        }
        // auch diese Änderungen über das Journal
        let mut ersetzen = |s: u32, d: &[u8]| {
            let satz = j.sichern(&Roh, u.epoche(&Roh), s, d);
            let ok = schreiben(s, d);
            if let Some(satz) = satz.filter(|_| ok) {
                j.fertig(&Roh, satz);
            }
            ok
        };
        for (s, d) in kern::fat_verlorene::tabelle_heilen(lesen) {
            let ok = ersetzen(s, &d);
            log::warn!("Dateitabelle: Sektor {s} war beschädigt, aus der anderen Kopie geholt: {ok}");
        }
        if let Some((n, sektoren)) = kern::fat_verlorene::freigeben(lesen) {
            let ok = sektoren.iter().all(|(s, d)| ersetzen(*s, d));
            log::info!("Interner Speicher: {n} verlorene Cluster freigegeben: {ok}");
        }
        *JOURNAL.lock().unwrap_or_else(|e| e.into_inner()) = Some((j, u));
    } else {
        log::error!("Journal: Stand des Verschleissausgleichs unbekannt – Schreiben ohne Schutz");
    }
    // SAFETY: oben geöffnet.
    unsafe { esp32os_daten_schliessen() };
}

/// Vor dem Neustart in ein anderes Programm (Doom, Quake – womöglich eine
/// ältere Version ohne Journal): Unterbrochenes noch hier nachholen.
pub fn vor_dem_wechsel() {
    if !EINGEBUNDEN.load(Ordering::Relaxed) {
        journal_start();
    }
}

/// Was beim Einbinden schiefging: 1 = das Dateisystem war beschädigt und ist
/// neu angelegt (alles weg), 2 = der Speicher antwortet nicht.
pub static VERLOREN: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);

/// ESP-IDF legt ein beschädigtes Dateisystem still neu an. Ob vorher schon
/// Einstellungen da waren, weiss nur ein Merker im NVS.
fn verlust_pruefen() {
    use konsole::start::Speicher;
    const MERKER: &str = "daten_da";
    let Ok(n) = crate::store::Nvs::open() else { return };
    let (gemerkt, da) = (n.lesen(MERKER).is_some(), std::path::Path::new("/daten/settings").exists());
    if gemerkt && !da {
        log::error!("Interner Speicher war beschädigt und ist neu angelegt");
        VERLOREN.store(1, Ordering::Relaxed);
        n.loeschen(MERKER);
    } else if da && !gemerkt {
        n.schreiben(MERKER, &[1]);
    }
}

/// Einbinden (beim ersten Mal formatieren); mehrfacher Aufruf schadet nicht.
pub fn einbinden() -> bool {
    if EINGEBUNDEN.load(Ordering::Relaxed) {
        return true;
    }
    let mut cfg: sys::esp_vfs_fat_mount_config_t = zeroed();
    cfg.format_if_mount_failed = !cfg!(feature = "experimental-hati-layout-12m");
    cfg.max_files = 8;
    let mut wl: sys::wl_handle_t = 0;
    journal_start();
    // SAFETY: gültige Zeichenketten und Konfiguration.
    let r = unsafe { esp!(sys::esp_vfs_fat_spiflash_mount_rw_wl(c"/daten".as_ptr(), c"daten".as_ptr(), &cfg, &mut wl)) };
    match r {
        Ok(()) => {
            // SAFETY: `wl` ist gerade eingebunden worden.
            if unsafe { esp32os_journal_anschliessen(wl) } != 0 {
                log::error!("Journal: nicht angeschlossen – Schreiben ohne Schutz");
            }
            EINGEBUNDEN.store(true, Ordering::Relaxed);
            verlust_pruefen();
            true
        }
        Err(e) => {
            log::error!("FAT-Partition „daten“: {e} – es wird nichts gespeichert");
            VERLOREN.store(2, Ordering::Relaxed);
            false
        }
    }
}
