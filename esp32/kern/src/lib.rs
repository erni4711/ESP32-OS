//! ESP32-OS – native Kernschicht.
//!
//! Baut die KolibriOS-Systemfunktionen (sysfuncs) mit gleichem Verhalten für
//! die ESP32-P4-Konsole nach. Dieses Crate ist plattformunabhängig (std):
//! am Board liefert die Firmware die [`Plattform`], am PC [`PC`].
//!
//! * K1: Prozess- und Speichermodell ([`prozess`], [`heap`], [`KernAlloc`]).
//! * K2: Systemfunktionen ([`sys`]): Fenster, Zeichnen, Text, Knöpfe,
//!   Ereignisse, Maus, Zeit, Fäden, Speicher ([`fenster`], [`grafik`],
//!   [`schrift`], [`zeit`]).
//! * K4: Original-Look: `.skn`-Skins ([`skin`]), für Touch vergrössert.
//! * K6: Dateisystem ([`datei`], Funktionen 30/70/80).
//! * D: WLAN ([`wlan`]): Treiber der Firmware bzw. Simulation am PC;
//!   Netzwerk der Funktionen 74/75/76 ([`netz`], auf `std::net`).
//! * K3: C-Schnittstelle `kos_syscall` (`abi`, nur 32 Bit) für die native ksys.h.

pub mod abgang;
#[cfg(target_pointer_width = "32")]
pub mod abi;
pub mod bereichspool;
pub mod atomic_file;
pub mod abruf;
pub mod aktualisierung;
pub mod bitmap_font;
mod native_font_cache;
mod native_image_buffer;
pub mod native_jpeg;
pub mod native_frame_copy;
pub mod native_scanout;
pub mod bewegung;
pub mod bildtakt;
pub mod blaettern;
mod blende;
pub mod ablegen;
mod aufsatz;
mod alloc;
#[cfg(feature = "native-global-heap")]
mod native_heap;
pub mod datei;
#[cfg(feature = "esphome-ota")]
pub mod esphome_ota;
pub mod dunkel;
pub mod fat_verlorene;
pub mod fenster;
pub mod gepackt;
pub mod glas;
pub mod glasbild;
pub mod glatt;
pub mod kopierer;
pub mod grafik;
#[cfg(not(target_os = "espidf"))]
pub mod handuhr;
/// Am Gerät gibt es nur die echte Uhr.
#[cfg(target_os = "espidf")]
mod handuhr {
    #[inline(always)]
    pub fn legt_sich() {}
    #[inline(always)]
    pub fn wach() {}
    #[inline(always)]
    pub fn warten(_ms: u64) -> bool {
        false
    }
}
pub mod kacheln;
pub mod mass;
pub mod umriss;
pub(crate) mod pinsel;
pub mod heap;
pub mod memory_stats;
pub mod nachher;
pub mod netz;
pub mod native;
pub mod native_http;
pub mod native_async_http;
pub mod native_stream_http;
pub mod native_async_websocket;
pub mod native_https;
pub mod native_device;
pub mod native_sd_media;
#[cfg(test)]
mod native_temp_media;
mod native_hati_cache;
mod native_hati_export;
pub mod native_image;
mod native_ipc;
pub use native_ipc::{
    discover as native_ipc_discover, BUSY as NATIVE_IPC_BUSY, NO_PEER as NATIVE_IPC_NO_PEER,
    PEER_GONE as NATIVE_IPC_PEER_GONE, TIMEOUT as NATIVE_IPC_TIMEOUT,
};
pub mod native_storage;
pub mod native_websocket;
pub mod journal;
mod packen;
pub mod ordnen;
pub mod dicht;
mod plattform;
pub mod prozess;
pub mod rollflaeche;
pub mod schau;
pub mod schloss;
pub mod schrift;
pub mod sicher;
pub mod skin;
pub mod sprache;
pub mod startbild;
pub mod sys;
pub mod thema;
pub mod ton;
pub mod vorschau;
pub mod vorrat;
pub mod wlan;
pub mod zahl;
pub mod zeit;
pub mod zeiger;
pub mod zufall;
pub mod zuzweit;

pub use alloc::{KernAlloc, aus_dem_weg, grosse_bloecke, im_pool_hoeher, letzte_volle_belegung, notbelegungen, regionen, system_belegt};
#[cfg(not(target_os = "espidf"))]
pub use alloc::spur::{AB_GROESSE as SPUR_AB_GROESSE, BEOBACHTER as SPUR_BEOBACHTER, pc_plattform_belegt, spur_offen, spur_starten};

/// Q4 (PC-Tests): Programme enden ohne Abwickeln wie am Board (Plattform
/// `PC`: der Faden parkt, keine Destruktoren) – findet Kopien im
/// System-Heap, die ein Programm bei seinem Ende noch hält.
pub static TEST_OHNE_ABWICKELN: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
#[cfg(not(target_os = "espidf"))]
pub use plattform::PC;
pub use plattform::{Lauf, Plattform, ProzessEnde};
pub use prozess::system_frei;
pub use prozess::{
    Ende, Faden, ProgrammEintrag, ProzessInfo, StartFehler, Zwang, aufraeumen, beende, beende_selbst, eigene_pid, geschuetzt, nach_ende, zwangsbeenden,
    hilfsfaden, hilfsfaden_setzen, start_laeuft, argumente, bibliothek, bibliothek_setzen, eigene_tid, hw_fehler_abfangen, hw_fehler_beenden, ende_von, ins_programm, neue_abstuerze, starte_mit, faden_starten, init, kern_abschnitt, liste, programme, pruefe_ende, starte, starte_name,
};
