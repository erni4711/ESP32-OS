//! Spielekonsole (Pudding-Panik, Doom, Würfelwelt) – Firmware für das
//! Waveshare ESP32-P4-WIFI6-Touch-LCD-5.
//!
//! * **Start:** Das Startziel steht im NVS (gesetzt vor einem Neustart, beim
//!   Lesen gelöscht) – ohne Ziel startet das Konsolen-Menü. Jedes Spiel
//!   läuft so mit frischem Speicher; Spielwechsel = Ziel merken + Neustart.
//!
//! * **Kern 0:** Knöpfe und Touch lesen, Spiel simulieren (fest 120 Schritte
//!   pro Sekunde, angezeigt wird zwischen den Schritten interpoliert), die
//!   geraden Bildstreifen rendern, Spielstand speichern.
//! * **Kern 1:** gleichzeitig die ungeraden Bildstreifen und – mit höherer
//!   Priorität – den Ton (Synthesizer → I²S → ES8311).
//! * **PPA:** vergrössert und dreht jeden fertigen Streifen in den
//!   Bildspeicher; umgeschaltet wird mit dem nächsten Bildanfang (VSync).
//! * **Takt:** Die Spielzeit rückt pro Bild um die Zahl der Bildwechsel des
//!   Panels vor (nicht um die schwankende CPU-Zeit); wie gross die Szene
//!   gezeichnet wird und ob jeder oder jeder zweite Bildwechsel ein neues Bild
//!   bringt, wählt die gemessene Bildzeit ([`konsole::Taktwahl`]).
//!
//! Die Spiele (`konsole`, `pudding-core`) sind dieselben, am PC getesteten
//! Bibliotheken wie in der PC-Simulation.

use core::sync::atomic::{AtomicU32, Ordering};
use konsole::start::{self, Speicher};
use konsole::messlauf::Weiter;
use konsole::{Rahmen, Spiel, SpielId, Wechsel};
use pudding_core::app::{FrameData, Perf};
use pudding_core::audio::Synth;
use pudding_core::bildfolge::Bildfolge;
use pudding_core::gfx::hex;
use pudding_core::input::{Input, panel_to_raster};
use pudding_core::present::{FramePacer, Geaendert};
use pudding_fw::board::{BATTERY, BUTTONS_ENABLED, I2C_PORT, I2C_SCL, I2C_SDA, LCD_H, LCD_W, PANEL_HZ};
use pudding_fw::display::{DirectTrace, Display};
use pudding_fw::pipeline::{Frame, FrameStats, Pipeline};
use pudding_fw::{audio, battery, codec, hw, i2c, slots, store, touch};
#[cfg(feature = "doom")]
use pudding_fw::doom_board;
#[cfg(feature = "quake")]
use pudding_fw::quake_board;

/// ESP32-OS: Programme belegen aus ihrem eigenen Heap (Kern K1).
#[global_allocator]
static ALLOC: kern::KernAlloc = kern::KernAlloc;

/// Autopilot (eingespielte Berührungen, Entwicklung): aus der Datei
/// `ESP32OS_AUTOPILOT_DATEI` (lange Abläufe – eine Umgebungsvariable darf
/// unter Windows höchstens 32767 Zeichen haben) oder `ESP32OS_AUTOPILOT`.
/// Der Ablauf selbst liegt gepackt im Abbild ([`autopilot_datei`]); hier nur
/// „Autopilot läuft“ (keine echten Berührungen). Doom/Quake-Abbilder
/// enthalten ihn nicht – den Ablauf spielt ESP32-OS.
#[cfg(esp32os_autopilot_datei)]
const AUTOPILOT: Option<&str> = Some("");

/// Autopilot aus `ESP32OS_AUTOPILOT_DATEI`, beim Bauen gepackt (build.rs).
#[cfg(all(esp32os_autopilot_datei, not(any(feature = "doom", feature = "quake"))))]
fn autopilot_datei() -> String {
    let gepackt = include_bytes!(concat!(env!("OUT_DIR"), "/autopilot.deflate"));
    let laenge: usize = env!("ESP32OS_AUTOPILOT_LAENGE").parse().unwrap_or(0);
    match kolibri::dekoder::inflate(gepackt, laenge) {
        Ok(v) if v.len() == laenge => String::from_utf8_lossy(&v).into_owned(),
        r => {
            log::error!("Autopilot: Entpacken fehlgeschlagen ({:?} statt {laenge} Byte)", r.map(|v| v.len()));
            String::new()
        }
    }
}
/// Autopilot von der SD-Karte (`ESP32OS_AUTOPILOT_SD=<Pfad am Board>`,
/// Extremtest 6.12.): Auf dem Guition passt der 2-h-Ablauf auch gepackt
/// nicht mehr ins Abbild – `extrem_lauf.ps1` schickt ihn per WLAN in den
/// Testordner, gelesen wird er beim Start des Desktops.
#[cfg(all(esp32os_autopilot_sd, not(esp32os_autopilot_datei)))]
const AUTOPILOT: Option<&str> = Some("");
#[cfg(all(esp32os_autopilot_sd, not(esp32os_autopilot_datei), not(any(feature = "doom", feature = "quake"))))]
fn autopilot_datei() -> String {
    let pfad = env!("ESP32OS_AUTOPILOT_SD_PFAD");
    match std::fs::read_to_string(pfad) {
        Ok(t) => {
            log::warn!("Autopilot: {pfad} ({} Byte)", t.len());
            t
        }
        Err(e) => {
            log::error!("Autopilot: {pfad}: {e} – kein Ablauf");
            String::new()
        }
    }
}
/// Autopilot aus dem Flash (`ESP32OS_AUTOPILOT_FLASH`): die letzten 64 KB von
/// esp32os_b, geschrieben von `werkzeuge/ablauf_schreiben.py`. So braucht ein
/// anderer Ablauf keinen neuen Build.
#[cfg(all(esp32os_autopilot_flash, not(any(esp32os_autopilot_datei, esp32os_autopilot_sd))))]
const AUTOPILOT: Option<&str> = Some("");
#[cfg(all(esp32os_autopilot_flash, not(any(esp32os_autopilot_datei, esp32os_autopilot_sd, feature = "doom", feature = "quake"))))]
fn autopilot_datei() -> String {
    use esp_idf_svc::sys;
    let lesen = |ab: u32, n: usize| -> Option<Vec<u8>> {
        let mut v = vec![0u8; n];
        // SAFETY: Partition aus der Tabelle, Puffer mit n Byte.
        let r = unsafe {
            let p = sys::esp_partition_find_first(sys::esp_partition_type_t_ESP_PARTITION_TYPE_APP, sys::esp_partition_subtype_t_ESP_PARTITION_SUBTYPE_ANY, c"esp32os_b".as_ptr()).as_ref()?;
            sys::esp_partition_read(p, (p.size - 0x10000 + ab) as usize, v.as_mut_ptr().cast(), n)
        };
        (r == 0).then_some(v)
    };
    let ablauf = || {
        let kopf = lesen(0, 12)?;
        let zahl = |i: usize| u32::from_le_bytes([kopf[i], kopf[i + 1], kopf[i + 2], kopf[i + 3]]) as usize;
        let (roh, gepackt) = (zahl(4), zahl(8));
        if &kopf[..4] != b"ABLF" || gepackt > 0x10000 - 12 {
            return None;
        }
        kolibri::dekoder::inflate(&lesen(12, gepackt)?, roh).ok().filter(|v| v.len() == roh)
    };
    match ablauf() {
        Some(v) => {
            log::warn!("Autopilot: {} Byte aus dem Flash", v.len());
            String::from_utf8_lossy(&v).into_owned()
        }
        None => {
            log::error!("Autopilot: kein Ablauf im Flash");
            String::new()
        }
    }
}
#[cfg(not(any(esp32os_autopilot_datei, esp32os_autopilot_sd, esp32os_autopilot_flash)))]
const AUTOPILOT: Option<&str> = option_env!("ESP32OS_AUTOPILOT");

/// NVS-Schlüssel (Y10): Bildschirm um 180° gedreht (1) – der Desktop
/// speichert die Einstellung in seiner ini-Datei, die Firmware führt sie
/// hier nach, damit sie auch in den Spielen gilt (Doom/Quake haben eigene
/// Abbilder ohne die Einstellungen des Desktops).
const DREHEN: &str = "gedreht";

/// NVS-Schlüssel: Sprache der Spiele (1 = Deutsch), geschrieben vom Desktop
/// beim Wechsel in ein Spiel (Z146).
const SPRACHE: &str = "sprache";

/// NVS-Schlüssel: Helligkeit und Lautstärke des Geräts für die Spiele,
/// geschrieben wie [`SPRACHE`].
const LICHT_TON: &str = "licht_ton";

/// NVS-Schlüssel: Autopilot-Zeit beim Wechsel in ein Spiel (Extremtest).
const AP_WEITER: &str = "ap_weiter";

/// Wert für [`AP_WEITER`]: Autopilot-Zeit (4 Byte) und die ersten 8 Byte
/// der ELF-Prüfsumme dieses Abbilds – ein Merker aus einem abgebrochenen
/// Lauf mit einem anderen Abbild gilt so nicht (Review 6.12.).
fn ap_weiter_wert() -> Vec<u8> {
    let mut v = desktop::konfig::AUTOPILOT_MS.load(Ordering::Relaxed).to_le_bytes().to_vec();
    v.extend_from_slice(&abbild_kennung());
    v
}

/// Autopilot-Zeit aus [`AP_WEITER`], nur wenn vom selben Abbild geschrieben.
fn ap_weiter_lesen(b: &[u8]) -> Option<u32> {
    let (ms, kennung) = b.split_at_checked(4)?;
    (kennung == abbild_kennung()).then(|| u32::from_le_bytes(ms.try_into().unwrap_or_default()))
}

fn abbild_kennung() -> [u8; 8] {
    // SAFETY: Beschreibung des laufenden Abbilds (statisch, nie null).
    let d = unsafe { &*esp_idf_svc::sys::esp_app_get_description() };
    let mut k = [0u8; 8];
    k.copy_from_slice(&d.app_elf_sha256[..8]);
    k
}
/// Z98: Glättet die Ausgabe schräge Kanten? Nur beim Verdoppeln (Waveshare),
/// und nicht die Pixelschrift des Stils „KolibriOS“.
fn glaettet() -> bool {
    cfg!(not(feature = "guition")) && !kern::thema::oldschool()
}
/// Bis zu dieser Fläche (ein Fünftel des Bilds) sofort, sonst erst, wenn sich
/// so lange nichts mehr bewegt hat.
const SOFORT_GLATT: usize = 640 * 360 / 5;
const GLAETTEN_NACH_US: i64 = 120_000;

/// Messlauf (Autopilot, Rundgang, eingespielte Tipper): Spielstände und
/// Einstellungen werden nicht gespeichert – Messungen verändern nichts beim
/// Nutzer. Doom und Quake sperren dazu jedes Schreiben (`nur_lesen`).
const MESSLAUF: bool = option_env!("KONSOLE_AUTOPILOT").is_some()
    || option_env!("KONSOLE_RUNDGANG").is_some()
    || option_env!("ESP32OS_SPIEL_TIPPEN").is_some()
    || SPIELMESS.is_some();

/// Entwicklung: `ESP32OS_SPIELMESS=40` (oder `pudding:40,doom:60`) beim Bauen
/// aller drei Programme – aus dem Desktop startet reihum jedes Spiel, spielt
/// sich so viele Sekunden selbst und kehrt zurück; dabei alle 5 s eine Zeile
/// „SPIEL …“ ins Log ([`konsole::messlauf`]). Stufe festhalten:
/// `ESP32OS_SPIELSTUFE=1`; Anzeigen wie früher in der Szene:
/// `ESP32OS_NATIV=0`.
const SPIELMESS: Option<&str> = option_env!("ESP32OS_SPIELMESS");
/// NVS-Schlüssel: Spiele, die der Messlauf schon begonnen hat.
const SPIELMESS_SCHRITT: &str = "spielmess";

fn main() {
    esp_idf_svc::sys::link_patches();
    // Bevor etwas anderes den Wandler nimmt: sein Rauschen als Saat
    unsafe extern "C" {
        fn bootloader_random_enable();
        fn bootloader_random_disable();
    }
    let mut rauschen = [0u32; 8];
    // SAFETY: Der Wandler ist noch frei, und das Ziel fasst 32 Byte.
    unsafe {
        bootloader_random_enable();
        esp_idf_svc::sys::esp_fill_random(rauschen.as_mut_ptr().cast(), 32);
        bootloader_random_disable();
    }
    kern::zufall::saeen(rauschen);
    hw::log_einrichten();
    // Neustarts als System-Reset (SD-Host, Extremtest 6.12.) – als erster
    // Shutdown-Handler eingetragen, läuft er als letzter
    hw::neustart_als_system_reset();
    // Flash-Sperre vor allem anderen (Befund 22.11., flash_sperre.c)
    pudding_fw::flash_sperre::einrichten();
    // Entwicklungs-Build: Belastungstest Flash schreiben + abgebildet lesen
    if let Some(v) = option_env!("ESP32OS_FLASHTEST") {
        pudding_fw::flash_sperre::test(v);
    }
    // Eigene Panikmeldung: Der Standard-Handler liest RUST_BACKTRACE aus der
    // Umgebung – das scheitert hier und verschluckt die eigentliche Meldung.
    std::panic::set_hook(Box::new(|info| {
        log::error!("PANIK: {info}");
    }));
    // ESP32-OS-Kern: Prozesse, Heaps, Aufräumer (Panik in Programmen beendet nur sie).
    // Selbsttests (Entwicklung) laufen vor allem anderen.
    let selbsttest = option_env!("KERN_SELBSTTEST").is_some();
    let dateitest = option_env!("KERN_DATEITEST").is_some();
    kern::sys::debug_ausgabe_setzen(|z| log::info!("[debug] {z}"));
    if selbsttest {
        kern::init(&pudding_fw::kern_board::BOARD, pudding_fw::kern_board::selbsttest::PROGRAMME);
        pudding_fw::kern_board::selbsttest::laufen();
    }
    if dateitest {
        pudding_fw::speicher::einhaengen();
        kern::init(&pudding_fw::kern_board::BOARD, pudding_fw::kern_board::dateitest::PROGRAMME);
        pudding_fw::kern_board::dateitest::laufen();
    }
    pudding_core::render::set_profile_clock(hw::cycles);
    log::info!("ESP32-OS startet …");
    pudding_fw::log_chip();

    log_heap("Start");
    static LOOP_STAGE: AtomicU32 = AtomicU32::new(0);
    static LOOP_FRAMES: AtomicU32 = AtomicU32::new(0);
    hw::spawn_pinned_psram(c"wachhund", 0, 10, 4096, || {
        let mut last = u32::MAX;
        // So lange (s) steht die Schleife schon. Ein Programm darf bis 30 s am
        // Stück rechnen; nach 90 s hilft nur noch ein Neustart, sonst bliebe
        // dem Nutzer nur, den Stecker zu ziehen.
        let mut steht = 0u32;
        #[cfg(esp32os_extrem)]
        let mut takt = 0u32;
        loop {
            std::thread::sleep(std::time::Duration::from_millis(1000));
            let f = LOOP_FRAMES.load(Ordering::Relaxed);
            if f == last {
                let (i, p) = hw::free_kb();
                log::error!(
                    "HÄNGT bei Bild {f}: Schleife Stufe {}, {}; frei {i} KB intern, {p} KB PSRAM",
                    LOOP_STAGE.load(Ordering::Relaxed),
                    pudding_fw::pipeline::debug_state()
                );
                steht += 1;
                if f > 0 && steht >= 90 {
                    pudding_fw::absturz::neustart_haengt();
                }
            } else {
                steht = 0;
            }
            last = f;
            // Extremtest: Speicherverlauf alle 30 s (Auswertung: RAM-Kurve)
            #[cfg(esp32os_extrem)]
            {
                use esp_idf_svc::sys;
                let s = hw::now_us() / 1_000_000;
                takt += 1;
                if takt % 30 == 0 {
                    // SAFETY: reine Abfragen.
                    let (i, mi, gi, p, mp) = unsafe {
                        (
                            sys::heap_caps_get_free_size(sys::MALLOC_CAP_INTERNAL) / 1024,
                            sys::heap_caps_get_minimum_free_size(sys::MALLOC_CAP_INTERNAL) / 1024,
                            sys::heap_caps_get_largest_free_block(sys::MALLOC_CAP_INTERNAL) / 1024,
                            sys::heap_caps_get_free_size(sys::MALLOC_CAP_SPIRAM) / 1024,
                            sys::heap_caps_get_minimum_free_size(sys::MALLOC_CAP_SPIRAM) / 1024,
                        )
                    };
                    log::warn!("SPEICHER {s} s Bild {f}: intern {i} KB (min {mi}, Block {gi}), PSRAM {p} KB (min {mp})");
                }
            }
        }
    });


    if let Err(e) = pudding_fw::init_buttons() {
        log::error!("Knöpfe: {e}");
    }

    // --- Startziel und Spielstand -------------------------------------------
    let nvs = store::Nvs::open().inspect_err(|e| log::error!("NVS: {e}")).ok().map(std::sync::Arc::new);
    if let Some(n) = nvs.as_deref() {
        pudding_fw::werkszustand::beim_start(n);
    }
    let ziel = nvs.as_deref().map(|n| start::startziel(n)).unwrap_or(SpielId::Konsole);
    // Extremtest: der Ablauf spielt nur Doom und Quake (Wiederaufsetzpunkt).
    // Traf ein Tippen ein anderes Spiel, käme das Board ohne Autopilot nie
    // zurück – Fehler melden (die Auswertung zählt ihn) und in den Desktop.
    #[cfg(esp32os_extrem)]
    let ziel = match ziel {
        SpielId::Wuerfelwelt | SpielId::Pudding => {
            log::error!("Extremtest: unerwartetes Startziel {ziel:?} – zurück in den Desktop");
            if let Some(n) = nvs.as_deref() {
                n.loeschen(start::START_SCHLUESSEL);
            }
            SpielId::Konsole
        }
        z => z,
    };
    // Entwicklung: `KONSOLE_START=doom` (bzw. pudding, wuerfelwelt) beim Bauen
    // startet ohne Startziel direkt dieses Spiel (Test ohne Antippen).
    let ziel = match (ziel, option_env!("KONSOLE_START")) {
        (SpielId::Konsole, Some("pudding")) => SpielId::Pudding,
        (SpielId::Konsole, Some("doom")) => SpielId::Doom,
        (SpielId::Konsole, Some("wuerfelwelt")) => SpielId::Wuerfelwelt,
        (SpielId::Konsole, Some("quake")) => SpielId::Quake,
        (z, _) => z,
    };
    // Liegt das Spiel in einem anderen Programm (Doom, Quake bzw. zurück zur
    // Konsole)? Dann Startziel wieder hinterlegen, Startpartition umstellen,
    // neu starten.
    log::info!("Programm „{}“, Startziel {ziel:?}", slots::laufend());
    // Entwicklungs-Build für den Rollback-Nachweis (B0): startet nie bis zum
    // Gültig-Melden → der Bootloader springt auf das vorige Programm zurück.
    if option_env!("ESP32OS_DEFEKT").is_some() {
        panic!("ESP32OS_DEFEKT: absichtlich defektes Programm");
    }
    if !slots::hier(ziel) {
        pudding_fw::daten::vor_dem_wechsel();
        if let Some(n) = nvs.as_deref() {
            n.schreiben(start::START_SCHLUESSEL, &[ziel.als_u8()]);
        }
        if slots::umschalten(ziel) {
            log::info!("{ziel:?} liegt in „{:?}“ – Neustart dorthin", slots::partition_fuer(ziel));
            // die Zeile erst hinausgehen lassen: am Waveshare (UART) schnitt
            // der Neustart sie sonst ab – die Auswertung des Extremtests
            // erkennt den geplanten Neustart an ihr (13.12.)
            std::thread::sleep(std::time::Duration::from_millis(50));
            // SAFETY: Neustart; das Startziel steht im NVS.
            unsafe { esp_idf_svc::sys::esp_restart() };
        }
        if let Some(n) = nvs.as_deref() {
            n.loeschen(start::START_SCHLUESSEL);
        }
    }
    let ziel = if slots::hier(ziel) { ziel } else { SpielId::Konsole };
    // Läuft ein Spielprogramm (Doom, Quake), gleich wieder die Konsole als
    // Startprogramm eintragen: Nach Absturz, Reset oder Ausschalten startet
    // das Board direkt im Menü.
    if !slots::hier(SpielId::Konsole) {
        // vorher gültig melden (Rollback betrifft den eigenen otadata-Eintrag)
        slots::als_gueltig_markieren();
        slots::umschalten(SpielId::Konsole);
    }
    // --- ESP32-OS: Standardstart ist der Desktop ----------------------------
    // Ausnahme: ein Spiel als Startziel (Desktop-Symbol bzw. Ordner „Spiele“).
    // Den alten Launcher gibt es nicht mehr (S0, Auftrag 13.8); ein Merker aus
    // älteren Versionen wird nur gelöscht.
    if let Some(n) = nvs.as_deref()
        && n.lesen(desktop::shell::MODUS_SCHLUESSEL).is_some()
    {
        n.loeschen(desktop::shell::MODUS_SCHLUESSEL);
        log::info!("Alter Merker „Launcher“ gelöscht");
    }
    // Doom-/Quake-Programme starten nie den Desktop (Startziel Konsole →
    // Umschalten ins ESP32-OS-Programm): zur Übersetzungszeit aus, damit
    // Desktop, Kern und WLAN nicht in deren 2,5-MB-Plätze gelinkt werden.
    let desktop_start = !cfg!(any(feature = "doom", feature = "quake"))
        && ziel == SpielId::Konsole
        && !selbsttest
        && !dateitest;
    // Q2.2: Panel beim Einschalten in der Farbe des Startbilds (Waveshare),
    // beim Guition schwarz wie die Ränder um das skalierte Bild
    const _: () = assert!(cfg!(any(feature = "guition", feature = "waveshare-lcd-x")) || pudding_fw::board::BOOT_COLOR == desktop::shell::START_GRUND);
    // Das Panel wartet beim Start fast nur (am Waveshare 0,3 s): nebenher,
    // solange Laufwerke und Einstellungen laden. Auf Kern 0 wie dieser Faden:
    // Dort bleiben auch die Interrupts der Anzeige. (Der Hersteller-Code des
    // LCD-X startet sein Panel selbst und bleibt nach dem I²C-Bus.)
    let panel = (desktop_start && !cfg!(feature = "waveshare-lcd-x")).then(|| {
        /// Die Anzeige wechselt einmal den Faden.
        struct Fertig(Result<Display, esp_idf_svc::sys::EspError>);
        // SAFETY: Die Zeiger der Anzeige gehören ihr allein; der Faden gibt
        // sie ab und endet.
        unsafe impl Send for Fertig {}
        let (tx, rx) = std::sync::mpsc::channel();
        let _ = hw::spawn_pinned(c"panel", 0, 5, 12 * 1024, move || {
            let t0 = hw::now_us();
            let _ = tx.send(Fertig(Display::new(hex(pudding_fw::board::BOOT_COLOR))));
            log::info!("Panel: bereit nach {} ms", (hw::now_us() - t0) / 1000);
        });
        move || rx.recv().expect("Panel").0
    });
    // Der andere Kern ist bis zum Desktop frei: Schriften und Logo des
    // Startbilds. Der Massstab steht dafür schon hier fest (mit dem
    // vorläufigen 1 bereitete niemand die Schriften dieses Displays vor).
    // Stapel im PSRAM: Der interne RAM soll am Stück bleiben.
    const STAPEL_STARTBILD: usize = 32 * 1024;
    let startbild = desktop_start.then(|| {
        kern::mass::display_setzen(kern::mass::gebaut().unwrap_or(kern::mass::Mass::EINS));
        hw::spawn_pinned_psram(c"startbild", 1, 2, STAPEL_STARTBILD, desktop::shell::startbild_vorbereiten)
    });
    if desktop_start {
        // B0-Umzug: PAK aus dem alten Flash-Bereich retten, bevor „daten“
        // (neue Lage) eingebunden und ggf. formatiert wird
        // Wert „CRC32:Länge“ der PAK auf dem PC
        if let Some((c, l)) = option_env!("ESP32OS_PAK_RETTEN").and_then(|w| w.split_once(':')).and_then(|(c, l)| Some((u32::from_str_radix(c, 16).ok()?, l.parse::<usize>().ok()?))) {
            pudding_fw::umzug::pak_retten(c, l);
        }
        // Dateisystem (K6): interne FAT-Partition = /sys und /rd/1, microSD = /sd0/1.
        pudding_fw::speicher::einhaengen();
        // Entwicklungs-Build (Extremtest 6.12., SD weg nach Neustarts):
        // `ESP32OS_SD_NEUSTART=n` – n-mal 10 s nach dem Start neu starten
        // (wie beim Wechsel in ein Spiel) und jedes Mal das SD-Ergebnis zeigen
        if let Some(n) = option_env!("ESP32OS_SD_NEUSTART").and_then(|v| v.parse::<u32>().ok()) {
            const ZAEHLER: &str = "sd_nt";
            let k = nvs.as_deref().and_then(|v| v.lesen(ZAEHLER)).and_then(|b| <[u8; 4]>::try_from(&b[..]).ok()).map_or(0, u32::from_le_bytes);
            log::warn!("SD-NEUSTART {k}/{n}: SD {}", pudding_fw::speicher::sd_einbinden());
            if k < n {
                if let Some(v) = nvs.as_deref() {
                    v.schreiben(ZAEHLER, &(k + 1).to_le_bytes());
                }
                let _ = hw::spawn_pinned(c"sd_nt", 0, 5, 4096, || {
                    std::thread::sleep(std::time::Duration::from_secs(10));
                    // SAFETY: Testneustart.
                    unsafe { esp_idf_svc::sys::esp_restart() };
                });
            } else if let Some(v) = nvs.as_deref() {
                v.loeschen(ZAEHLER);
            }
        }
        // Anzeige-/Eingabeschleife über den Programmen (Priorität 3)
        // SAFETY: setzt die Priorität des laufenden Tasks.
        unsafe { esp_idf_svc::sys::vTaskPrioritySet(core::ptr::null_mut(), 5) };
        kern::hilfsfaden_setzen(|name, stapel, f| pudding_fw::update::psram_faden(name, stapel, f));
        kern::init(&pudding_fw::kern_board::BOARD, desktop::PROGRAMME);
        kern::fenster::bildschirm(desktop::BREITE as i32, LCD_W as i32 * desktop::BREITE as i32 / LCD_H as i32);
        // Entwicklungs-Build: Einstellungen setzen („schlüssel=wert;…“)
        if let Some(ini) = option_env!("ESP32OS_INI") {
            for (k, v) in ini.split(';').filter_map(|e| e.split_once('=')) {
                let ok = kolibri::libini::schreiben(desktop::konfig::DATEI, "system", k.trim(), v.trim());
                log::warn!("ESP32OS_INI: {k}={v} ({})", if ok { "gesetzt" } else { "Fehler" });
            }
        }
        // Test-Build V3: SD-Testreste löschen (einmalig, Auftrag 13.6)
        if option_env!("ESP32OS_SD_AUFRAEUMEN").is_some() {
            pudding_fw::speicher::sd_testreste_loeschen();
        }
        // Entwicklungs-Build (Q1 Fund 5): Test-Notizen früherer Board-Läufe
        if option_env!("ESP32OS_TESTNOTIZEN_LOESCHEN").is_some() {
            pudding_fw::speicher::testnotizen_loeschen();
        }
        // Entwicklungs-Build: Inhalt von /daten und der Papierkörbe ins Log
        if option_env!("ESP32OS_DATEN_LISTE").is_some() {
            pudding_fw::speicher::daten_liste();
        }
        // Test-Build (A5): Testtöne für den Musikplayer auf die SD-Karte
        #[cfg(esp32os_musik_test)]
        pudding_fw::speicher::musik_testdaten();
        #[cfg(esp32os_cover_test)]
        pudding_fw::speicher::cover_testdaten();
        // Test-Build (Z1): Test-PDFs für den PDF-Betrachter auf die SD-Karte
        #[cfg(esp32os_pdf_test)]
        pudding_fw::speicher::pdf_testdaten();
        // Extremtest-Build: Testordner auf der SD-Karte, Reste früherer Läufe
        #[cfg(esp32os_extrem)]
        pudding_fw::speicher::extrem_testdaten();
        // Entwicklungs-Build M8: System-Heap 20 s nach dem Start bis auf
        // einen Rest füllen (Dauertest mit fast leerem System-Heap)
        if let Some(rest) = option_env!("ESP32OS_SYSTEM_RESTKB").and_then(|v| v.parse::<usize>().ok()) {
            let _ = pudding_fw::hw::spawn_pinned_psram(c"m8_fuellen", 1, 5, 8 * 1024, move || {
                std::thread::sleep(std::time::Duration::from_secs(20));
                pudding_fw::speicherwacht::system_fuellen(rest);
            });
        }
        // Entwicklungs-Build S3: PPA-Durchsatz je Blockhöhe messen (bei
        // laufendem Desktop, 25 s nach dem Start)
        if option_env!("ESP32OS_PPA_MESS").is_some() {
            let _ = pudding_fw::hw::spawn_pinned_psram(c"ppa_mess", 1, 5, 16 * 1024, || {
                std::thread::sleep(std::time::Duration::from_secs(25));
                pudding_fw::ppa_mess::lauf();
            });
        }
        // Test-Build: Testreste des ersten Browser-Versuchs (B1) löschen
        if option_env!("ESP32OS_NETSURF_RESTE").is_some() {
            pudding_fw::speicher::netsurf_testreste_loeschen();
        }
        // Test-Build Z77 (nur mit Sicherung der Partition `daten`): pausenlos
        // eine eigene Datei speichern, während der PC das Board zu
        // zufälligen Zeiten zurücksetzt (werkzeuge/board/reset_lauf.py)
        if option_env!("ESP32OS_SCHREIBLAST").is_some() {
            const DATEI: &str = "/sys/schreiblast.ini";
            let stand = kolibri::libini::lesen(DATEI, "test", "n").and_then(|n| n.trim().parse::<u32>().ok());
            log::warn!("Schreiblast: Stand {stand:?}, Einrichtung {}", desktop::konfig::einrichtung_fertig());
            let _ = std::thread::Builder::new().stack_size(32 * 1024).spawn(move || {
                for n in stand.unwrap_or(0) + 1.. {
                    // kurz Luft, sonst kommt der Start nicht an die Sperren
                    std::thread::sleep(std::time::Duration::from_millis(20));
                    let ok = kolibri::libini::schreiben(DATEI, "test", "n", &n.to_string());
                    if n % 10 == 0 || !ok {
                        log::info!("Schreiblast: {n} {ok}");
                    }
                }
            });
        }
        // Test-Build V2: Stromausfall beim Speichern der Einstellungen
        if option_env!("ESP32OS_STROMAUSFALL").is_some() {
            pudding_fw::stromtest::lauf(desktop::konfig::DATEI);
        }
        // Entwicklungs-Build: wie ein frisches Gerät (P4-Nachweis)
        if option_env!("ESP32OS_ERSTEINRICHTUNG").is_some() {
            let r = kern::datei::loeschen(desktop::konfig::DATEI);
            log::warn!("ESP32OS_ERSTEINRICHTUNG: Einstellungen gelöscht (Code {r})");
        }
        // Z77: Uhrzeit alle 10 min ins NVS statt in die Einstellungsdatei
        desktop::konfig::uhr_ablage_setzen((
            |t| {
                use konsole::start::Speicher;
                pudding_fw::store::Nvs::open().is_ok_and(|n| {
                    n.schreiben("uhr", &t.to_le_bytes());
                    n.lesen("uhr").is_some_and(|v| v == t.to_le_bytes())
                })
            },
            || {
                use konsole::start::Speicher;
                let v = pudding_fw::store::Nvs::open().ok()?.lesen("uhr")?;
                Some(i64::from_le_bytes(v.get(..8)?.try_into().ok()?))
            },
        ));
        // Sprache und Tastaturlayout (Auftrag 12.1) vor dem ersten Text laden
        desktop::konfig::laden_zum_start();
        desktop::konfig::browser_beim_start_uebernehmen();
        kern::prozess::programme_setzen(desktop::programme_fuer_browser(
            desktop::konfig::BROWSER_AKTIV.load(core::sync::atomic::Ordering::Relaxed),
        ));
        desktop::ftp::start("/daten", "/sdcard", || pudding_fw::speicher::sd_mb() != 0);
        // Extremtest: zu Beginn eines Laufs (nicht beim Wiederaufsetzen nach
        // einem Spiel) ist Doom installiert wie im Ablauf am PC – ein
        // abgebrochener Lauf liess es sonst ausgeblendet zurück (6.12.:
        // jedes App-Store-Szenario wurde zu „installieren, entfernen“ und
        // der Tipp auf Doom traf die Würfelwelt). Andere ausgeblendete
        // Programme bleiben, wie sie sind.
        #[cfg(esp32os_extrem)]
        if nvs.as_deref().is_some_and(|n| n.lesen(AP_WEITER).is_none()) && !desktop::appstore::sichtbar("@spiel_doom") {
            let ok = desktop::konfig::ausgeblendet_speichern(&desktop::appstore::setzen("@spiel_doom", true));
            log::warn!("Extremtest: Doom zu Beginn wieder eingeblendet (gespeichert: {ok})");
        }
        // Entwicklung: `ESP32OS_HELLIGKEIT_SETZEN=8` setzt die gespeicherte
        // Helligkeit einmal (Wiederherstellen nach einem Testlauf, der sie
        // verstellt hat; Release-Bauten lehnen ESP32OS_* ab)
        if let Some(h) = option_env!("ESP32OS_HELLIGKEIT_SETZEN").and_then(|s| s.parse::<u8>().ok()) {
            let ok = desktop::konfig::helligkeit_setzen(h);
            log::warn!("ESP32OS_HELLIGKEIT_SETZEN: Helligkeit {h} gespeichert: {ok}");
        }
        {
            use core::sync::atomic::Ordering::Relaxed;
            log::info!(
                "Einstellungen: Sprache {}, Helligkeit {}, Bildschirm aus {} s, Ruhe nach {} s, Lautstärke {}, Touchpad {}, Layout {:?}, Hintergrund {:?}, Uhr {}",
                kern::sprache::kuerzel(kern::sprache::aktuell()),
                desktop::konfig::HELLIGKEIT.load(Relaxed),
                desktop::konfig::BILDSCHIRM_AUS.load(Relaxed),
                desktop::konfig::RUHE_NACH.load(Relaxed),
                desktop::konfig::LAUTSTAERKE.load(Relaxed),
                kern::sys::eingabe::touchpad(),
                desktop::tastatur::layout(),
                desktop::konfig::hintergrund(),
                kern::zeit::unix()
            );
        }
        // Autopilot-Builds tippen direkt (Touchpad-Modus nur für diesen Lauf
        // aus, die gespeicherte Einstellung bleibt unverändert)
        if AUTOPILOT.is_some() {
            desktop::konfig::TOUCHPAD_GESPERRT.store(true, core::sync::atomic::Ordering::Relaxed);
            kern::sys::eingabe::touchpad_setzen(false);
            log::warn!("Autopilot: Touchpad-Modus für diesen Lauf aus");
        }
        if option_env!("ESP32OS_KNOPFSUCHE").is_some() {
            pudding_fw::knopfsuche::starten();
        }
        // WLAN über den C6 (Block D) im Hintergrund; die Bildpuffer lassen
        // ihm internen RAM übrig (siehe hw::INTERN_RESERVE)
        hw::INTERN_RESERVE.store(pudding_fw::wlan::INTERN_RESERVE, core::sync::atomic::Ordering::Relaxed);
        // M2: Desktop – Bildstreifen der Anzeige in den PSRAM
        hw::PIXEL_INTERN.store(false, core::sync::atomic::Ordering::Relaxed);
        pudding_fw::wlan::im_hintergrund_starten();
        pudding_fw::screenshot_http::start();
        #[cfg(feature = "experimental-hati-layout-12m")]
        pudding_fw::ota_push::start();
        #[cfg(feature = "experimental-hati-eapps")]
        match desktop::konfig::hati_eapp_storage_registrieren() {
            Ok(()) => log::info!("Experimental HATi eapp storage registered"),
            Err(error) => log::error!("Experimental HATi eapp storage registration failed: {error}"),
        }
        #[cfg(feature = "experimental-hati-eapp-https")]
        if pudding_fw::hati_admin::register_eapp_transport() {
            log::warn!("Experimental HATi eapp HTTPS transport registered; device behavior is unverified");
        } else {
            log::error!("Experimental HATi eapp HTTPS transport registration failed");
        }
        #[cfg(feature = "experimental-hati-eapp-websocket")]
        if pudding_fw::hati_websocket::register_eapp_async() {
            log::warn!("Experimental HATi eapp WebSocket transport registered; device behavior is unverified");
        } else {
            log::error!("Experimental HATi eapp WebSocket transport registration failed");
        }
        #[cfg(feature = "experimental-hati-eapp-stream-http")]
        if kern::native_stream_http::enable_experimental() {
            log::warn!("Experimental native-app streaming HTTP enabled; device behavior is unverified");
        } else {
            log::error!("Experimental native-app streaming HTTP activation failed");
        }
        // M1: Speicherwacht (Log alle 30 s, Stand für die Absturzmeldung)
        pudding_fw::speicherwacht::starten();
        // JPEG über die Hardware-Einheit (P2); progressiv → Software
        kolibri::dekoder::jpeg_hw_setzen(pudding_fw::jpeg::dekodieren);
        if !kern::native_jpeg::register(pudding_fw::jpeg::native_dekodieren) {
            log::error!("Native JPEG decoder registration failed");
        }
        kolibri::dekoder::jpeg_hw_raster_setzen(pudding_fw::jpeg::gerastert);
        pudding_fw::glas::einsetzen();
        #[cfg(esp32os_testbilder)]
        pudding_fw::testbilder::ablegen_und_messen();
        desktop::shell::anwendungen_setzen(&desktop::anwendungen());
        // Taskmanager (A6): freier Systemspeicher intern / PSRAM
        desktop::taskmanager::speicher_quelle_setzen(|| {
            use esp_idf_svc::sys;
            // SAFETY: reine Abfragen der Heap-Verwaltung.
            unsafe {
                [
                    (sys::heap_caps_get_free_size(sys::MALLOC_CAP_INTERNAL), sys::heap_caps_get_total_size(sys::MALLOC_CAP_INTERNAL)),
                    (sys::heap_caps_get_free_size(sys::MALLOC_CAP_SPIRAM), sys::heap_caps_get_total_size(sys::MALLOC_CAP_SPIRAM)),
                ]
            }
        });
        // (Doom und Quake sind eigene Programme: neue melden sich beim Start)
        let kann = nvs.as_ref().and_then(|n| n.lesen(KLINGELT_IN)).and_then(|b| b.first().copied()).unwrap_or(0);
        desktop::uhr::SPIEL_KLINGELT.store(kann | 1 << SpielId::Pudding.als_u8() | 1 << SpielId::Wuerfelwelt.als_u8(), Ordering::Relaxed);
        let _ = desktop::sicherung::PUDDING.set(|| store::Nvs::open().ok()?.lesen(SpielId::Pudding.nvs_schluessel()));
        let _ = kern::netz::SICHER.set(pudding_fw::tls::auf);
        desktop::shell::haken_setzen(desktop::shell::Haken {
            neustart: || {
                log::info!("Neustart (Startmenü)");
                // SAFETY: Neustart auf Wunsch des Nutzers.
                unsafe { esp_idf_svc::sys::esp_restart() };
            },
            werkszustand: || {
                let ok = pudding_fw::werkszustand::vormerken();
                log::warn!("Werkszustand: vorgemerkt {ok}");
                if ok {
                    // SAFETY: Neustart auf Wunsch des Nutzers.
                    unsafe { esp_idf_svc::sys::esp_restart() };
                }
            },
            spiel: |id| {
                if let Ok(n) = store::Nvs::open() {
                    pudding_uebernehmen(&n);
                    match desktop::uhr::naechstes_klingeln() {
                        Some(t) => n.schreiben(KLINGELT_UM, &t.to_le_bytes()),
                        None => n.loeschen(KLINGELT_UM),
                    }
                    n.schreiben(start::START_SCHLUESSEL, &[id]);
                    // Z146: die Spiele sprechen die Sprache des Desktops
                    n.schreiben(SPRACHE, &[u8::from(kern::sprache::aktuell() == kern::sprache::Sprache::Deutsch)]);
                    {
                        use desktop::konfig::{HELLIGKEIT, LAUTSTAERKE};
                        n.schreiben(LICHT_TON, &[HELLIGKEIT.load(Ordering::Relaxed), LAUTSTAERKE.load(Ordering::Relaxed)]);
                    }
                    // Extremtest: Autopilot-Zeit merken, nach der Rückkehr
                    // aus dem Spiel geht es am Wiederaufsetzpunkt weiter
                    if AUTOPILOT.is_some() {
                        n.schreiben(AP_WEITER, &ap_weiter_wert());
                    }
                }
                log::info!("Spiel {:?} (Neustart ins Spiel)", SpielId::aus_u8(id));
                // SAFETY: Neustart, das Startziel steht im NVS.
                unsafe { esp_idf_svc::sys::esp_restart() };
            },
        });
    }
    // Der Desktop hat sie beim Wechsel ins Spiel gemerkt (Einstellungen liest
    // dieser Start nicht)
    pudding_core::sprache::deutsch_setzen(nvs.as_ref().and_then(|n| n.lesen(SPRACHE)).is_some_and(|v| v == [1]));
    if !desktop_start
        && let Some([hell, laut]) = nvs.as_ref().and_then(|n| n.lesen(LICHT_TON)).as_deref()
    {
        konsole::HELLIGKEIT.store((*hell).clamp(1, 10), Ordering::Relaxed);
        audio::LAUT.store((*laut).min(10), Ordering::Relaxed);
        log::info!("Spiel: Helligkeit {hell} und Lautstärke {laut} wie im System");
    }
    // Klingelt es während des Spiels, sichert es und kehrt zurück
    let klingelt_um = nvs.as_ref().filter(|_| !desktop_start).and_then(|n| {
        let kann = n.lesen(KLINGELT_IN).and_then(|b| b.first().copied()).unwrap_or(0);
        if kann >> ziel.als_u8() & 1 == 0 {
            n.schreiben(KLINGELT_IN, &[kann | 1 << ziel.als_u8()]);
        }
        n.lesen(KLINGELT_UM)?.try_into().ok().map(i64::from_le_bytes)
    });
    let spielstand = if ziel == SpielId::Wuerfelwelt {
        // Z21: die Datei oder ihre Sicherung, je nachdem, welche lesbar ist
        pudding_fw::daten::einbinden()
            .then(|| kern::sicher::lesen(std::path::Path::new(WELT_DATEI), wuerfelwelt::stand_gueltig))
            .flatten()
    } else {
        nvs.as_ref().and_then(|n| n.lesen(ziel.nvs_schluessel()))
    };
    log::info!("Startziel {ziel:?}, Spielstand {}", if spielstand.is_some() { "geladen" } else { "neu" });

    // Spielstände schreibt ein eigener Thread: Flash-Schreiben dauert bis zu
    // einige 10 ms, die Bildschleife soll dabei weiterlaufen. Früh starten:
    // Sein Stapel (intern) muss vor den Spielen und der Pipeline Platz haben.
    // Der Desktop hat keinen Spielstand, dort liegt er im PSRAM.
    let (sichern_tx, sichern_rx) = std::sync::mpsc::channel::<(SpielId, Vec<u8>)>();
    let mut sichern_tx = Some(sichern_tx);
    let mut schreiber = Some({
        let nvs = nvs.clone();
        let arbeit = move || {
            for (id, bytes) in sichern_rx {
                let t0 = hw::now_us();
                spielstand_sichern(id, nvs.as_deref(), &bytes);
                log::info!("Spielstand {id:?} gesichert ({} Bytes, {} ms)", bytes.len(), (hw::now_us() - t0) / 1000);
            }
        };
        if desktop_start { hw::spawn_pinned_psram(c"sichern", 0, 1, 8192, arbeit) } else { hw::spawn_pinned(c"sichern", 0, 1, 8192, arbeit) }
    });

    // --- I²C: Audio-Codec und Touch -----------------------------------------
    let bus = i2c::Bus::new(I2C_PORT, I2C_SDA, I2C_SCL).expect("I2C-Bus");
    if !codec::init(&bus) {
        log::warn!("ES8311 antwortet nicht – kein Ton");
    }
    let touch = match touch::Touch::new(&bus) {
        Ok(t) => {
            log::info!("Touch GT911 unter 0x{:02X}, {}", t.addr, if t.interrupt { "Interrupt" } else { "Abfrage" });
            Some(touch::TouchReader::start(t, None))
        }
        Err(e) => {
            log::error!("Touch GT911 nicht gefunden: {e}");
            None
        }
    };
    // Z163: Fühler für das Wetter, wenn einer am Bus hängt
    #[cfg(not(all(feature = "waveshare-lcd-x", not(any(feature = "doom", feature = "quake")))))]
    if desktop_start {
        pudding_fw::sht3x::starten(&bus);
    }

    #[cfg(all(feature = "waveshare-lcd-x", not(any(feature = "doom", feature = "quake"))))]
    if desktop_start
        && let Err(e) = pudding_fw::sht3x::start(&bus, |measurement| {
            desktop::fuehler::setzen(measurement.map(|m| desktop::fuehler::Messung {
                zehntelgrad: if m.temperature_centi_c >= 0 {
                    (m.temperature_centi_c + 5) / 10
                } else {
                    (m.temperature_centi_c - 5) / 10
                },
                prozent: (u32::from(m.humidity_centi_percent) + 50) / 100,
            }))
        })
    {
        log::error!("SHT3x setup: {e}");
    }

    // --- Akku (nur, wenn der Spannungsteiler eingetragen ist) ---------------
    let mut battery = BATTERY.and_then(|b| battery::Battery::new(&b).inspect_err(|e| log::error!("Akku: {e}")).ok());

    // --- Ton auf Kern 1 (Synth vorher bauen: ~15 KB, nicht auf dem kleinen
    //     Stapel des Audio-Threads); Doom bringt seinen eigenen Mischer mit.
    let daten = daten_laden(ziel);
    let klang: Box<dyn pudding_core::audio::Klangquelle> = match &daten {
        #[cfg(feature = "doom")]
        Daten::Doom(_) => Box::new(doom::DoomKlang::new()),
        #[cfg(feature = "quake")]
        Daten::Quake(_) => Box::new(quake::QuakeKlang),
        _ => Box::new(audio::MitProgrammen(Synth::new())),
    };
    if let Err(e) = audio::start(klang) {
        log::error!("I2S: {e} – kein Ton");
    }

    // --- Display und Ausgabe --------------------------------------------------
    let t0 = hw::now_us();
    let mut disp = panel.map_or_else(|| Display::new(hex(pudding_fw::board::BOOT_COLOR)), |fertig| fertig()).expect("Display");
    log::info!("Panel: hielt den Start {} ms auf", (hw::now_us() - t0) / 1000);
    if pudding_fw::display::COPY_BENCHMARK {
        disp.benchmark_copy();
    }
    // The full-resolution tiled renderer is the default. Native LCD-X
    // experiments select their original compositor/strip/direct paths.
    let native_desktop = desktop_start && (desktop::NATIV_LCD_X_TEST || desktop::DIREKT_LCD_X_TEST);
    let mut kacheln = (desktop_start && !native_desktop).then(pudding_fw::kacheln::Kacheln::neu).flatten();
    assert!(!desktop_start || native_desktop || kacheln.is_some(), "Kein interner RAM für die Bildausgabe");
    assert!(kacheln.is_none() || pudding_fw::display::FB_COUNT >= 2, "Kachelausgabe benötigt mindestens zwei Bildspeicher");
    let mut pipeline = (!desktop_start || (native_desktop && !desktop::DIREKT_LCD_X_TEST
        && option_env!("ESP32OS_BUFFERLOS_LCD_X").is_none())).then(|| Pipeline::new().expect("PPA"));
    if desktop_start {
        hw::helfer_starten();
    }
    let bufferlos = desktop_start && desktop::NATIV_LCD_X_TEST && option_env!("ESP32OS_BUFFERLOS_LCD_X").is_some();
    let doppelpuffer = desktop_start && desktop::DIREKT_LCD_X_TEST
        && option_env!("ESP32OS_ATOMIC_FRAMEBUFFERS").is_some()
        && option_env!("ESP32OS_HATI_SINGLE_FRAME").is_none();
    let direkt_zeichnen = bufferlos || doppelpuffer;
    let mut nativer_schirm = if desktop_start && desktop::NATIV_LCD_X_TEST {
        log::warn!("Experimenteller LCD-X-Desktop: {}x{}", desktop::BREITE, desktop::HOEHE);
        kern::fenster::bildschirm(desktop::BREITE as i32, desktop::HOEHE as i32);
        if desktop::DIREKT_LCD_X_TEST || bufferlos {
            None
        } else {
            let mut schirm = kern::sys::Schirm::default();
            if let Err(e) = schirm.aktualisieren().and_then(|_| schirm.aktualisieren()) {
                log::error!("Native Compositor-Puffer: {e:?}; versuche später erneut");
            }
            log_heap("Native Compositor-Puffer");
            Some(schirm)
        }
    } else {
        None
    };
    let mut direkt_streifen = if desktop_start && desktop::DIREKT_LCD_X_TEST && !direkt_zeichnen {
        log::warn!("Experimentelle LCD-X-Streifenausgabe aktiviert");
        Some(kern::grafik::Puffer::versuche(desktop::BREITE, 8, 0, usize::MAX).expect("LCD-X-Streifenpuffer"))
    } else {
        None
    };
    let direkt_display = if direkt_zeichnen {
        let direkt = disp.enable_direct().expect("LCD-X direct display");
        if kern::sys::direkt_fotoquelle_setzen(std::sync::Arc::new(direkt.clone())).is_err() {
            panic!("LCD-X direct screenshot source already registered");
        }
        kern::kern_abschnitt(|| kern::fenster::mit_welt(|w| {
            w.direkt_redraw_einschalten(kern::zeit::nanos());
            if bufferlos {
                w.app_zeichenpuffer_einschalten()
                    .expect("LCD-X shared application pixel buffer");
            }
        }));
        log::warn!("LCD-X atomic two-framebuffer renderer enabled (DMA2D seed)");
        if bufferlos {
            log::info!("LCD-X: legacy shared application pixel buffer enabled");
        } else {
            log::info!("LCD-X: drawing directly into the backbuffer; no kernel application pixel buffer");
        }
        Some(direkt)
    } else {
        None
    };
    if desktop_start && desktop::DIREKT_LCD_X_TEST
        && !kern::native_frame_copy::register(pudding_fw::display::measure_app_copy)
    {
        panic!("LCD-X framebuffer benchmark already registered");
    }
    let einzelbild = if desktop_start && desktop::DIREKT_LCD_X_TEST
        && !direkt_zeichnen && option_env!("ESP32OS_HATI_SINGLE_FRAME").is_some()
    {
        // SAFETY: Display outlives the guard. App rendering and compositor
        // access to this framebuffer are serialized by the world mutex.
        let wache = unsafe {
            kern::fenster::einzelbild_installieren(
                disp.gezeigt().cast_mut(), LCD_W * LCD_H, false,
            )
        }.expect("experimental HATi framebuffer");
        log::warn!("Experimental HATi single-framebuffer drawing enabled; tearing is possible");
        Some(wache)
    } else {
        None
    };
    let mut einzelbild_bestaetigt = false;
    let streifen_dma2d = direkt_streifen.is_some() && einzelbild.is_none();
    if streifen_dma2d {
        disp.enable_seeded_strips().expect("LCD-X strip framebuffer copier");
        log::info!("LCD-X: dirty strips with confirmed VSync and DMA2D backbuffer seeding");
    }
    let mut streifen_grundiert = false;
    // M4: Programm-Pool erst jetzt (Bildspeicher von Anzeige und Pipeline
    // liegen schon) – nur im Desktop (Spiele haben ihre eigenen Abbilder)
    if ziel == SpielId::Konsole {
        // Schriften und Logo liegen jetzt schon vor dem Pool; gerechnet wird
        // er wie ohne sie (der Browser füllt ihn fast aus)
        let vorab = startbild.map_or(0, |f| {
            let _ = f.join();
            STAPEL_STARTBILD + desktop::shell::startbild_belegt()
        });
        pudding_fw::kern_board::pool_anlegen(vorab);
    }

    // --- Spiel ----------------------------------------------------------------
    // Spiele: Menüs, HUD und Schrift in den Punkten des Displays zeichnen,
    // nur die Szene wird vergrössert
    if !desktop_start && option_env!("ESP32OS_NATIV") != Some("0") {
        pudding_core::nativ::einschalten(LCD_H, LCD_W);
    }
    if !desktop_start {
        let gleich = pudding_core::render::vektor_einsetzen();
        log::info!("Spiele: Dreiecke mit Vektorbefehlen {}", if gleich { "geprüft" } else { "RECHNEN ANDERS, bleiben aus" });
    }
    let selbst = option_env!("KONSOLE_AUTOPILOT").is_some() || SPIELMESS.is_some();
    let (aktuell, spiel): (SpielId, Box<dyn Spiel>) = match (ziel, daten) {
        (SpielId::Pudding, _) => {
            // Viele kleine Teile (Kapitel, Teilchen): Unter 1 KB lagen sie
            // alle im internen RAM, bis am Guition nichts mehr übrig war und
            // das Spiel beim Start abstürzte (gilt nur in diesem Start).
            // SAFETY: reine Einstellung des Heaps.
            unsafe { esp_idf_svc::sys::heap_caps_malloc_extmem_enable(64) };
            let mut app = konsole::pudding::neu(spielstand.as_deref());
            // Ohne Knöpfe: Touch-Steuerung im Spiel immer zeigen.
            app.touch_always = !BUTTONS_ENABLED;
            // Entwicklung: `KONSOLE_AUTOPILOT=1` – Kapitel 1 spielt sich selbst
            // (Messung unter Last ohne Antippen).
            if selbst {
                app.start_chapter(0, pudding_core::campaign::Difficulty::Easy);
                app.set_autopilot(true);
                if let Some(w) = option_env!("KONSOLE_WEICH") {
                    app.save.settings.smooth = w == "1";
                }
            }
            (ziel, Box::new(app))
        }
        (SpielId::Wuerfelwelt, _) => {
            // Viele kleine Netze: ab 64 Byte in den PSRAM, damit der interne
            // RAM den Bildstreifen bleibt (gilt nur in diesem Start).
            // SAFETY: reine Einstellung des Heaps.
            unsafe { esp_idf_svc::sys::heap_caps_malloc_extmem_enable(64) };
            let t0 = hw::now_us();
            let mut w = wuerfelwelt::Wuerfelwelt::neu(spielstand.as_deref());
            w.autopilot = selbst;
            log::info!("Würfelwelt erzeugt in {} ms", (hw::now_us() - t0) / 1000);
            (ziel, Box::new(w))
        }
        #[cfg(feature = "quake")]
        (SpielId::Quake, Daten::Quake(pak)) => {
            quake_board::ordner_anlegen();
            let t0 = hw::now_us();
            // „Quit“ im Quake-Menü: zurück in die Konsole (Neustart).
            quake::beim_beenden(|| unsafe { esp_idf_svc::sys::esp_restart() });
            quake::nur_lesen(MESSLAUF);
            #[allow(unused_mut)]
            let mut q = quake::Quake::starten_mit(pak, quake_board::PAK_DATEI, quake_board::ORDNER, quake_starter);
            log::info!("Quake gestartet in {} ms", (hw::now_us() - t0) / 1000);
            log_heap("Quake geladen");
            if SPIELMESS.is_some() {
                quake::beim_bericht(|z| log::info!("{z}"));
                q.autopilot(true);
            }
            (ziel, Box::new(q))
        }
        #[cfg(feature = "doom")]
        (SpielId::Doom, Daten::Doom(wad)) => {
            doom_board::ordner_anlegen();
            let t0 = hw::now_us();
            doom::nur_lesen(MESSLAUF);
            let mut d = doom::Doom::starten(wad, doom_board::ORDNER);
            log::info!("Doom gestartet in {} ms", (hw::now_us() - t0) / 1000);
            log_heap("Doom geladen");
            if SPIELMESS.is_some() {
                d.autopilot();
            }
            (ziel, Box::new(d))
        }
        _ if desktop_start => {
            // Q2.2: wo kein Fenster liegt, zeigt der Kern seinen Hintergrund –
            // am Board die Startfarbe statt Hellblau (0x3A6EA5)
            kern::fenster::mit_welt(|w| w.hintergrund = desktop::shell::START_GRUND);
            // Entwicklung (Z51): `ESP32OS_SPERRE_TEST=1` – Sperrbildschirm mit
            // Always-on nur in diesem Build (nicht gespeichert; die
            // Einstellungen des Nutzers bleiben unverändert)
            // Z47: LoRa-Bus der Stiftleiste anmelden (Pins erst, wenn die
            // Meshtastic-App ihn öffnet)
            if let Some(p) = pudding_fw::board::LORA {
                desktop::sx1262::bus_setzen(Box::new(pudding_fw::lora::Stiftleiste::neu(p)));
            }
            // Entwicklung (Z61): fester Schlüssel für „Dateien über WLAN“
            if option_env!("ESP32OS_DATEISERVER_TEST").is_some() {
                desktop::dateiserver::FESTER_SCHLUESSEL.store(true, Ordering::Relaxed);
                log::info!("Dateiserver: Testbuild, fester Schlüssel");
            }
            // Z63: Schach-Szene ändert keine Einstellungen
            if option_env!("ESP32OS_SCHACH_TEST").is_some() {
                desktop::schach::OHNE_SPEICHERN.store(true, Ordering::Relaxed);
                log::info!("Schach: Testbuild, ohne Speichern");
            }
            // Z72: leiser Testbuild für Ton-Szenen (nicht gespeichert)
            if let Some(v) = option_env!("ESP32OS_LAUTSTAERKE").and_then(|s| s.parse::<u8>().ok()) {
                desktop::konfig::LAUTSTAERKE.store(v.min(10), Ordering::Relaxed);
                log::info!("Ton: Testbuild, Lautstärke {v}");
            }
            // Z67: Sperre nach Zeit im Testbuild (nicht gespeichert)
            if let Some(s) = option_env!("ESP32OS_SPERREN_NACH_S").and_then(|s| s.parse::<u32>().ok()) {
                desktop::sperre::SPERREN_NACH.store(s, Ordering::Relaxed);
                log::info!("Sperre: Testbuild, sperren nach {s} s");
            }
            if let Some(m) = option_env!("ESP32OS_SPERRE_TEST") {
                // „fotos“: Bilderrahmen (Z79)
                let fotos = if m == "fotos" { desktop::sperre::FOTOS } else { 0 };
                desktop::sperre::MODUS.store(desktop::sperre::SPERRE_AN | desktop::sperre::ALWAYS_ON | fotos, Ordering::Relaxed);
                log::info!("Sperre: Testbuild, Sperrbildschirm mit Always-on");
            }
            if let Err(e) = kern::skin::anwenden(kern::skin::STANDARD, 2) {
                log::error!("Skin: {e}");
            }
            // Absturz vor dem Neustart? Dann melden und kein Testprogramm starten.
            let absturz = pudding_fw::absturz::holen();
            if let Err(e) = kern::starte_name("@start") {
                log::error!("@start: {e:?}");
            }
            let prog = option_env!("ESP32OS_START").unwrap_or("@start");
            // Doom/Quake konnten ihre Spieldaten nicht laden → Hinweis (S5)
            if let Some(n) = nvs.as_deref()
                && let Some(id) = n.lesen(desktop::shell::SPIEL_FEHLER_SCHLUESSEL)
            {
                n.loeschen(desktop::shell::SPIEL_FEHLER_SCHLUESSEL);
                if let Some(id) = id.first().copied().and_then(SpielId::aus_u8) {
                    log::warn!("{id:?}: Spieldaten unbrauchbar – Hinweis im Desktop");
                    let (titel, text) = desktop::shell::spieldaten_hinweis(id, true);
                    desktop::shell::melden(titel, &text);
                }
            }
            // Z21: Einstellungsspeicher neu angelegt → Hinweis statt still
            if store::neu_angelegt() {
                desktop::shell::melden(
                    kern::sprache::t("Settings reset", "Einstellungen zurückgesetzt"),
                    kern::sprache::t(
                        "The settings memory was full or in an old format and had to be reset. Wi-Fi networks, settings and game progress have to be set up again.",
                        "Der Einstellungsspeicher war voll oder in einem alten Format und musste neu angelegt werden. WLAN-Netze, Einstellungen und Spielstände müssen neu eingerichtet werden.",
                    ),
                );
            }
            match pudding_fw::daten::VERLOREN.load(Ordering::Relaxed) {
                1 => desktop::shell::melden(
                    kern::sprache::t("Internal storage was damaged", "Interner Speicher war beschädigt"),
                    kern::sprache::t(
                        "It had to be set up again. Notes, appointments and settings are gone. If you have a backup, restore it under Settings > Storage.",
                        "Er musste neu angelegt werden. Notizen, Termine und Einstellungen sind weg. Hast du eine Sicherung, hole sie unter Einstellungen > Speicher zurück.",
                    ),
                ),
                2 => desktop::shell::melden(
                    kern::sprache::t("Internal storage does not respond", "Interner Speicher antwortet nicht"),
                    kern::sprache::t(
                        "Nothing can be saved right now. Unplug the device for a moment and start it again.",
                        "Im Moment lässt sich nichts speichern. Trenne das Gerät kurz vom Strom und starte es neu.",
                    ),
                ),
                _ => {}
            }
            // Ein Spiel konnte seinen Stand nicht sichern
            if let Some(n) = nvs.as_deref()
                && n.lesen(STAND_WEG).is_some()
            {
                n.loeschen(STAND_WEG);
                desktop::shell::melden(
                    kern::sprache::t("Game not saved", "Spiel nicht gespeichert"),
                    kern::sprache::t(
                        "The storage is full. Delete some files, then the next game is saved again.",
                        "Der Speicher ist voll. Lösche ein paar Dateien, dann wird das nächste Spiel wieder gespeichert.",
                    ),
                );
            }
            if let Some((name, grund)) = &absturz {
                log::warn!("Letzter Neustart nach Absturz von „{name}“: {grund}");
                desktop::shell::absturz_melden(name, grund);
            } else if prog != "@start" {
                // „programm parameter“ (z. B. „bildbetrachter /rd/1/bilder/foto.jpg“),
                // mehrere mit „;“ getrennt (z. B. „endlostest;taskmanager“)
                for prog in prog.split(';').map(str::trim).filter(|p| !p.is_empty()) {
                    let (name, param) = prog.split_once(' ').unwrap_or((prog, ""));
                    let r = kern::datei::starten(&format!("/sys/{name}"), param);
                    if r < 0 {
                        log::error!("Programm {prog}: Fehler {}", -r);
                    }
                    std::thread::sleep(std::time::Duration::from_millis(300));
                }
            }
            // S4 (Entwicklung, einmal am Board des Nutzers): Ersteinrichtung als
            // erledigt merken (Merker setup=1), ohne sie zu bedienen
            if option_env!("ESP32OS_SETUP_ERLEDIGT").is_some() {
                log::warn!("Ersteinrichtung als erledigt gemerkt: {}", desktop::konfig::einrichtung_abschliessen());
            }
            log::info!("ESP32-OS-Desktop startet ({prog})");
            // Uhr ohne die Fotopausen (Autopilot-Schritte bleiben im Takt)
            let uhr = || hw::now_us() as u64 - pudding_fw::foto::pause_us();
            let mut d = match nativer_schirm.take() {
                Some(schirm) => desktop::Desktop::mit_schirm(uhr, schirm),
                None => desktop::Desktop::neu(uhr),
            };
            if let Some(a) = AUTOPILOT {
                #[cfg(all(any(esp32os_autopilot_datei, esp32os_autopilot_sd, esp32os_autopilot_flash), not(any(feature = "doom", feature = "quake"))))]
                let a = &autopilot_datei();
                d.autopilot(a);
                // Extremtest: zurück aus Doom/Quake – am Wiederaufsetzpunkt
                // nach der Abfahrt weiter (sonst begänne der Ablauf von vorn)
                if let Some(n) = nvs.as_deref()
                    && let Some(b) = n.lesen(AP_WEITER)
                {
                    n.loeschen(AP_WEITER);
                    match ap_weiter_lesen(&b) {
                        Some(ms) => d.autopilot_ab(u64::from(ms)),
                        None => log::warn!("Autopilot: Wiederaufsetzpunkt von einem anderen Abbild – Ablauf von vorn"),
                    }
                }
            }
            (SpielId::Konsole, Box::new(d) as Box<dyn Spiel>)
        }
        _ => {
            // Den alten Launcher gibt es nicht mehr (S0). Hierher kommen nur
            // Selbsttest-Builds (bleiben stehen) und Doom/Quake, deren
            // Spieldaten sich nicht laden liessen (beschädigt, abgeschnitten):
            // zurück in den Desktop, der den Hinweis zeigt (S-Review).
            if selbsttest || dateitest {
                log::info!("Selbsttest fertig – das Board bleibt stehen");
                loop {
                    std::thread::sleep(std::time::Duration::from_secs(3600));
                }
            }
            log::error!("{ziel:?}: Spieldaten nicht ladbar – zurück in den Desktop");
            if ziel != SpielId::Konsole
                && let Some(n) = nvs.as_deref()
            {
                n.schreiben(desktop::shell::SPIEL_FEHLER_SCHLUESSEL, &[ziel.als_u8()]);
            }
            // Z21: ohne ESP32-OS-Platz käme nach dem Neustart wieder dieses
            // Spiel – mit demselben Fehler, in einer Neustart-Schleife
            if !slots::umschalten(SpielId::Konsole) && !slots::hier(SpielId::Konsole) {
                log::error!("Kein ESP32-OS-Platz zum Zurückkehren – das Board bleibt stehen");
                loop {
                    std::thread::sleep(std::time::Duration::from_secs(3600));
                }
            }
            // SAFETY: Neustart in den Desktop; der Merker steht im NVS.
            unsafe { esp_idf_svc::sys::esp_restart() };
            #[allow(unreachable_code)]
            loop {
                std::thread::sleep(std::time::Duration::from_secs(1));
            }
        }
    };
    let mut rahmen = Rahmen::new(spiel);
    if aktuell != SpielId::Konsole {
        if MESSLAUF {
            rahmen.messlauf();
        }
        if pudding_core::nativ::panel().is_some() {
            rahmen.display((LCD_H, LCD_W), PANEL_HZ);
        }
        if let Some(n) = option_env!("ESP32OS_SPIELSTUFE").and_then(|s| s.parse().ok()) {
            rahmen.stufe_festhalten(n);
        }
    }
    // Y10: gespeicherte Drehung (vom Desktop zuletzt eingestellt)
    let mut panel_tipp: Option<((u16, u16), i64)> = None;
    let mut dreh_gespeichert = nvs.as_deref().and_then(|n| n.lesen(DREHEN)).is_some_and(|b| b.first() == Some(&1));
    // Entwicklung: `KONSOLE_RUNDGANG=1` beim Bauen – jedes Spiel nach 6 s auf
    // dem normalen Weg verlassen (Konsole → Pudding → Doom → Würfelwelt →
    // Konsole), um den Spielwechsel ohne Antippen zu prüfen.
    let rundgang = option_env!("KONSOLE_RUNDGANG").and_then(|_| {
        let n = nvs.as_ref()?;
        let schritt = n.lesen("rundgang").and_then(|b| b.first().copied()).unwrap_or(0);
        if schritt >= 5 {
            n.loeschen("rundgang");
            log::info!("Rundgang beendet");
            return None;
        }
        n.schreiben("rundgang", &[schritt + 1]);
        Some(match aktuell {
            SpielId::Konsole => SpielId::Pudding,
            SpielId::Pudding => SpielId::Doom,
            SpielId::Doom => SpielId::Wuerfelwelt,
            SpielId::Wuerfelwelt => SpielId::Quake,
            SpielId::Quake => SpielId::Konsole,
        })
    });
    let rundgang_start = hw::now_us();
    // Messlauf der Spiele: wie viele schon begonnen haben (über die Neustarts)
    let mut spielmess = SPIELMESS.and_then(|s| {
        let plan = konsole::messlauf::Plan::aus(s);
        if plan.is_none() {
            log::error!("ESP32OS_SPIELMESS: „{s}“ nicht verstanden");
        }
        plan
    });
    let gezaehlt = nvs.as_deref().filter(|_| SPIELMESS.is_some()).and_then(|n| n.lesen(SPIELMESS_SCHRITT)).and_then(|b| b.first().copied()).unwrap_or(0);
    disp.set_brightness(rahmen.helligkeit());
    let mut pacer = FramePacer::new(PANEL_HZ);
    let mut dt = pacer.period();
    let mut fps = 0.0f32;
    let mut frames = 0u32;
    let mut last_log = hw::now_us();
    // Akku: alle 2 s messen, jede Minute ins Log (Z48: Nachweis am Board)
    let (mut akku_ab, mut akku_log_ab) = (0i64, 0i64);
    let (mut sum_sim, mut sum_prep, mut sum_wait, mut sum_fin, mut sum_n) = (0i64, 0i64, 0i64, 0i64, 0u32);
    let (mut sum_tris, mut sum_join) = (0i64, 0i64);
    let mut perf = Perf::default();
    // Entwicklung: `KONSOLE_BILDER=10,25` – Bildschirmfotos (Sekunden nach
    // dem Start) über die serielle Schnittstelle, siehe `foto.rs`.
    let foto_zeiten: Vec<i64> = option_env!("KONSOLE_BILDER")
        .map(|s| s.split(',').filter_map(|t| kern::zahl::lesen(t.trim())).map(|t| (t * 1e6) as i64).collect())
        .unwrap_or_default();
    // Fotozeiten mit Autopilot auf dessen Uhr (ohne Fotopausen,
    // `foto::pause_us`) – sonst käme jedes weitere Foto ~7 s früher im
    // Ablauf; ohne Autopilot (z. B. Seitenliste des Browsers) echte Zeit
    let foto_uhr = || if AUTOPILOT.is_some() { hw::now_us() - pudding_fw::foto::pause_us() as i64 } else { hw::now_us() };
    let (mut foto_nr, foto_start) = (0usize, hw::now_us());
    // Vorher/Nachher-Messungen: Bilanz alle 30 s (siehe `Bildbilanz`).
    let mut bilanz = pudding_core::present::Bildbilanz::default();
    // H2: Bilder, Aussetzer und Reaktion je Ablauf (`!mess name`, sonst 30 s)
    let mut fluss = pudding_core::flussmesser::Flussmesser::default();
    let mut fluss_name = String::from("start");
    let mut langsam: Vec<pudding_fw::kacheln::Langsam> = Vec::with_capacity(6);
    // … und die Antworten auf einen Finger, die zu spät kamen: wann (ms), nach
    // wie vielen Bildwechseln, Zeichenzeit (µs) und Punkte
    let mut spaete: Vec<([u32; 4], kern::grafik::Clip)> = Vec::with_capacity(6);
    let (mut fluss_seit, mut finger_alt, mut ap_alt) = (hw::now_us(), Input::default().touch, 0u32);
    let mut stempel = pudding_core::flussmesser::Stempel::default();
    let mut arbeit_vorher = 0u32;
    let mut bilanz_start = hw::now_us();
    // Messlauf der Spiele (`SPIELMESS`): eigene Zähler je Zeile
    let mut spielfluss = pudding_core::flussmesser::Flussmesser::default();
    let (mut spielteile, mut spielfluss_seit, mut teiler_vorher) = ([0i64; 5], hw::now_us(), rahmen.bildrate_teiler());
    // Ruckler-Messung je 2-s-Fenster: verpasste Bildwechsel, längstes Bild
    // und seine Anteile (Simulation, Vorbereiten, Mithelfen, Sichern).
    let (mut verpasst, mut laengstes) = (0u32, (0i64, 0i64, 0i64, 0i64, 0i64));
    // Bildschirmschoner und Ruhezustand (siehe Schleife; Zeiten vom Spiel,
    // im Desktop aus den Einstellungen).
    let mut letzte_eingabe = hw::now_us();
    let (mut schoner_dunkel, mut schoner_weckt) = (false, false);
    let mut ruhe = false;
    let mut ruhe_runden = 0u32;
    // Klemmender Touch: (Punkt, seit, gemeldet/ignoriert)
    let mut klemmt: Option<((u16, u16), i64, bool)> = None;
    // Ein Bild ist beauftragt, aber noch nicht angezeigt.
    let mut pending = false;
    // Das Bild, das die Kerne gerade zeichnen, und das nächste, das das
    // Spiel währenddessen vorbereitet.
    let mut drawing = FrameData::new();
    let mut naechstes = FrameData::new();
    let mut stats = FrameStats::default();
    // Was sich in den letzten Bildern geändert hat (O1): Die Anzeige hat FB_COUNT
    // Bildspeicher reihum – ein Speicher hält das Bild von vor FB_COUNT
    // Bildern. Ausgegeben werden nur Streifen, die sich seither geändert
    // haben (Vereinigung über die letzten FB_COUNT Bilder); None = alles.
    // Jeder Bildspeicher bekommt zuerst einmal das ganze Bild.
    let mut ganze_bilder = pudding_fw::display::FB_COUNT;
    // Z98: Auf dem Waveshare (×2) glättet die Ausgabe schräge Kanten – kleine
    // Änderungen sofort; was sich gross bewegt, kommt erst hart (schnell) und
    // wird nachgeglättet, wenn das Bild zur Ruhe kommt. `hart` = wo das noch
    // aussteht.
    let mut hart = Geaendert::nichts();
    let mut bewegt_um = 0i64;
    let mut verlauf: [Option<Geaendert>; pudding_fw::display::FB_COUNT] = [None; pudding_fw::display::FB_COUNT];
    let mut desktop_log = hw::now_us();
    let mut direkt_fenster_gesehen = false;
    let mut direkt_flip = None;
    let mut direkt_trace = DirectTrace::new();
    let mut kachel_log = pudding_fw::kacheln::Protokoll::default();
    log_heap("Spiel geladen");
    if slots::hier(SpielId::Konsole) {
        // ESP32-OS ist bis zur Anzeigeschleife gekommen: gültig, Platz merken
        slots::als_gueltig_markieren();
        slots::os_platz_merken();
        if option_env!("ESP32OS_OTA_TEST").is_some() {
            slots::ota_test();
        }
    }
    log::info!("Los geht's!");
    // Beginn der Spielschleife (Bezug für `ESP32OS_SPIEL_TIPPEN`: das Laden
    // der Spieldaten dauert je nach Board und Erststart verschieden lange)
    let schleife_t0 = hw::now_us();

    // Fehlersuche: meldet jede Sekunde, wo die Schleife steht, falls sie
    // nicht mehr weiterkommt (höhere Priorität als die Spielschleife).
    let (mut folge, mut zuletzt_neu) = (Bildfolge::default(), hw::now_us());
    let mut lange_bilder = 0u8;
    let mut finger_liegt = false;
    loop {
        // vor dem Lesen der Berührung warten, nicht danach
        let ziel_fb = kacheln.is_some().then(|| disp.frei(folge.gleich(finger_liegt)));
        if kacheln.is_some() {
            kern::fenster::bild_in_arbeit(true);
        }
        kern::bildtakt::beginnt(disp.voraus((pacer.period() * 1e6) as u32));
        let start = hw::now_us();
        let beginn = pudding_fw::display::refreshes();
        LOOP_FRAMES.fetch_add(1, Ordering::Relaxed);
        LOOP_STAGE.store(1, Ordering::Relaxed);

        // 1) Eingaben (Touch in das Raster des Spiels umrechnen).
        // Y10: Desktop – seine Einstellung, bei Änderung ins NVS; Spiele –
        // gespeicherte Drehung, eine eigene Drehung des Spiels (Pudding)
        // dreht zusätzlich
        let flip = if aktuell == SpielId::Konsole {
            let g = rahmen.gedreht();
            if g != dreh_gespeichert {
                if let Some(n) = nvs.as_deref() {
                    n.schreiben(DREHEN, &[u8::from(g)]);
                }
                log::info!("Bildschirm gedreht: {}", if g { "180°" } else { "nein" });
                dreh_gespeichert = g;
            }
            g
        } else {
            rahmen.gedreht() != dreh_gespeichert
        };
        let raster = rahmen.touch_raster();
        let mut input = Input::buttons(pudding_fw::read_buttons());
        if let Some(t) = &touch {
            let roh = t.take();
            // Ein Punkt, der 60 s unverändert liegt, wird nur gemeldet (Log).
            // Die frühere Ursache (verlorene „losgelassen“-Meldung im Treiber)
            // ist in touch.rs behoben (V1); ausgeblendet wird nichts mehr.
            let erster = roh.first().copied().flatten();
            match (erster, klemmt) {
                (Some(p), Some((q, _, _))) if p.0.abs_diff(q.0) <= 3 && p.1.abs_diff(q.1) <= 3 => {}
                (Some(p), _) => klemmt = Some((p, start, false)),
                (None, _) => {
                    if klemmt.is_some_and(|k| k.2) {
                        log::info!("Touch: lange liegender Punkt losgelassen");
                    }
                    klemmt = None;
                }
            }
            if let Some((p, seit, gemeldet)) = klemmt.as_mut()
                && start - *seit > 60_000_000
            {
                if !*gemeldet {
                    log::warn!("Touch: Punkt bei Panel ({}, {}) liegt seit 60 s unverändert", p.0, p.1);
                    *gemeldet = true;
                }
            }
            // Autopilot-Builds: nur die eingespielten Berührungen zählen
            if AUTOPILOT.is_none() {
                // Platz für Platz (Z21, Z129): Rückt der zweite Finger auf,
                // wenn der erste loslässt, sieht es aus wie ein Sprung
                for (slot, p) in input.touch.iter_mut().zip(roh) {
                    *slot = p.map(|p| panel_to_raster(p, LCD_W as u16, LCD_H as u16, flip, raster));
                }
            }
        }
        // Y10, Autopilot `!panel x y`: 0,3 s Berührung in Panel-Koordinaten,
        // umgerechnet wie die des Touch-Chips (mit der aktuellen Drehung)
        if AUTOPILOT.is_some() {
            let w = desktop::konfig::PANEL_TIPP.swap(0, Ordering::Relaxed);
            if w & 1 << 31 != 0 {
                let p = ((w >> 16 & 0x7FFF) as u16, (w & 0xFFFF) as u16);
                log::info!("Autopilot: Panel-Tipp ({}, {}) → Raster {:?} (gedreht {flip})", p.0, p.1, panel_to_raster(p, LCD_W as u16, LCD_H as u16, flip, raster));
                panel_tipp = Some((p, start));
            }
            if let Some((p, seit)) = panel_tipp {
                if start - seit < 300_000 {
                    input.touch[0] = Some(panel_to_raster(p, LCD_W as u16, LCD_H as u16, flip, raster));
                } else {
                    panel_tipp = None;
                }
            }
        }
        // Entwicklung (S1–S4): `ESP32OS_SPIEL_TIPPEN="35:30:30,40:160:123"` –
        // in einem Spiel s Sekunden nach dem Beginn der Spielschleife bei (x, y) im Raster des
        // Spiels 0,3 s antippen (wie ein Finger; (30, 30) = Home-Taste des
        // Rahmens) – Nachweis „zurück in den Desktop“
        if aktuell != SpielId::Konsole
            && let Some(liste) = option_env!("ESP32OS_SPIEL_TIPPEN")
        {
            for e in liste.split(',') {
                let v: Vec<i64> = e.split(':').filter_map(|z| z.trim().parse().ok()).collect();
                if let [s, x, y] = v[..]
                    && (s * 1_000_000..s * 1_000_000 + 300_000).contains(&(start - schleife_t0))
                {
                    input.touch[0] = Some((x as u16, y as u16));
                }
            }
        }
        // Bildschirmschoner (P5): nach der eingestellten Zeit ohne Eingabe
        // Hintergrundlicht aus, danach Ruhezustand (Panel schläft, Schleife
        // gedrosselt); die Berührung zum Aufwecken erreicht das Spiel nicht.
        // Autopilot (Spiel-eigene Eingabe) zählt wie eine Berührung
        let fremd = rahmen.fremde_eingabe();
        // H2: neue Lage der Finger – echte Berührung ab dem Bildwechsel, in
        // dem sie vom Touch-Chip kam, Autopilot ab jetzt
        let mut beruehrung_ab = None;
        if input.touch != finger_alt {
            finger_alt = input.touch;
            beruehrung_ab = Some(if AUTOPILOT.is_none() { touch::ANGEKOMMEN.load(Ordering::Acquire) } else { pudding_fw::display::refreshes() });
        }
        let ap = desktop::konfig::AP_BEWEGT.load(Ordering::Relaxed);
        if ap != ap_alt {
            ap_alt = ap;
            beruehrung_ab = Some(pudding_fw::display::refreshes());
        }
        if desktop::konfig::SPEICHER_WUNSCH.swap(false, Ordering::Relaxed) {
            log::info!("{}", pudding_fw::speicherwacht::zeile((start / 1_000_000) as u64));
        }
        let wunsch = desktop::konfig::MESS_WUNSCH.lock().unwrap_or_else(|e| e.into_inner()).take();
        let gemessen = wunsch.is_some();
        if wunsch.is_some() || (fluss_name.is_empty() && start - fluss_seit >= 30_000_000) {
            let gebremst = kern::bewegung::GEBREMST.swap(0, Ordering::Relaxed);
            if fluss.bilder > 0 {
                log::info!(
                    "MESSUNG {fluss_name}: {:.1} s, {} Bilder, {} ausgelassen, längster Abstand {} Bildwechsel, Arbeit Mittel {:.1} ms, max {:.1} ms; {} Berührungen, zu sehen nach {:.1} (max {}) Bildwechseln, {} zu spät, {gebremst} gebremst",
                    (start - fluss_seit) as f32 * 1e-6,
                    fluss.bilder,
                    fluss.ausgelassen,
                    fluss.abstand_max,
                    fluss.arbeit_mittel_ms(),
                    fluss.arbeit_max_us as f32 / 1000.0,
                    fluss.reaktionen,
                    fluss.reaktion_mittel(),
                    fluss.reaktion_max,
                    fluss.zu_spaet
                );
                for l in &langsam {
                    log::info!("LANGSAM {fluss_name} {l}");
                }
                for ([ms, wechsel, us, punkte], k) in &spaete {
                    log::info!("SPAET {fluss_name} bei {ms} ms: nach {wechsel} Bildwechseln, Bild {us} µs, {punkte} Punkte in ({}, {}) bis ({}, {})", k.x0, k.y0, k.x1, k.y1);
                }
            }
            langsam.clear();
            spaete.clear();
            fluss.neu();
            fluss_seit = start;
            fluss_name = wunsch.unwrap_or_default();
        }
        // (die Zeilen auszugeben dauert bis zu 190 ms: Das ist nicht das Bild)
        let start = if gemessen { hw::now_us() } else { start };
        let beruehrt = input.touching() || input.held != 0 || fremd;
        finger_liegt = beruehrt;
        // Programm will den Bildschirm an (Wecker klingelt): aufwecken wie
        // eine Berührung, aber ohne die Eingabe zu sperren (Stopp antippen)
        // (und wenn in einem Spiel ein Wecker fällig ist: Weiter unten geht es
        // dafür zurück zum Schreibtisch)
        let klingelt = klingelt_um.is_some_and(|t| kern::zeit::unix() >= t);
        if !beruehrt && (klingelt || rahmen.wach_halten()) {
            if schoner_dunkel {
                if ruhe {
                    let (a, b) = disp.schlafen(false);
                    log::info!("Ruhezustand: vom Programm geweckt (Panel {a}/{b})");
                    ruhe = false;
                } else {
                    log::info!("Bildschirmschoner: vom Programm geweckt");
                }
                schoner_dunkel = false;
                rahmen.schoner(false);
                pudding_fw::wlan::SPAREN.store(false, Ordering::Relaxed);
            }
            letzte_eingabe = start;
        }
        if beruehrt {
            if schoner_dunkel {
                schoner_weckt = true;
                if ruhe {
                    let (a, b) = disp.schlafen(false);
                    // C3: WLAN-Zustand beim Aufwachen (Nachweis „WLAN wieder da“)
                    let z = kern::wlan::zustand();
                    log::info!(
                        "Ruhezustand: aufgeweckt (Panel {a}/{b}) nach {} s, WLAN {}",
                        (start - letzte_eingabe) / 1_000_000,
                        if z.verbunden { "verbunden" } else if z.verbindet { "verbindet" } else { "getrennt" }
                    );
                    ruhe = false;
                } else {
                    log::info!("Bildschirmschoner: aufgeweckt");
                }
                rahmen.schoner(false);
            }
            schoner_dunkel = false;
            pudding_fw::wlan::SPAREN.store(false, Ordering::Relaxed);
            letzte_eingabe = start;
        } else {
            schoner_weckt = false;
        }
        if schoner_weckt {
            input = Input::default();
        }
        rahmen.eingabe_sperren(schoner_weckt);
        // Entwicklung: `ESP32OS_SCHONER_S=25` – Schoner nach 25 s (nur dieser
        // Build, die Einstellung bleibt unverändert; Test von W5)
        let aus_us = option_env!("ESP32OS_SCHONER_S")
            .and_then(|s| s.parse::<i64>().ok())
            .or_else(|| rahmen.bildschirm_aus_s().map(i64::from))
            .map(|s| s * 1_000_000);
        if !schoner_dunkel && aus_us.is_some_and(|a| start - letzte_eingabe > a) {
            schoner_dunkel = true;
            pudding_fw::wlan::SPAREN.store(true, Ordering::Relaxed);
            rahmen.schoner(true);
            log::info!("Bildschirmschoner: Hintergrundlicht aus");
        }
        // Z67: Zeit ohne Eingabe melden (Sperre nach Zeit)
        rahmen.leerlauf(((start - letzte_eingabe).max(0) / 1_000_000) as u32);
        // (ein Messlauf der Spiele misst auch bei dunklem Schirm weiter)
        let ruhe_us = aus_us.zip(rahmen.ruhe_nach_s().filter(|_| desktop_start || !MESSLAUF)).map(|(a, r)| a + i64::from(r) * 1_000_000);
        let jetzt_ruhe = rahmen.ruhe_jetzt();
        if !ruhe && (jetzt_ruhe || (schoner_dunkel && ruhe_us.is_some_and(|r| start - letzte_eingabe > r))) {
            if pending {
                let p = pipeline.as_mut().unwrap();
                stats = p.join();
                p.finish();
                p.anzeigen(&drawing);
                let _ = disp.present_nach(rahmen.bildrate_teiler());
                pending = false;
            }
            disp.set_brightness(0);
            pudding_fw::wlan::SPAREN.store(true, Ordering::Relaxed);
            let (a, b) = disp.schlafen(true);
            log::info!("Ruhezustand: Panel schläft ({a}/{b}){}", if jetzt_ruhe { ", aus dem Menü" } else { "" });
            if !schoner_dunkel {
                rahmen.schoner(true);
            }
            schoner_dunkel = true;
            ruhe = true;
        }
        desktop::sperre::SCHLAEFT.store(ruhe, Ordering::Relaxed);
        // Ruhezustand: nichts zeichnen, nur alle 50 ms nach Berührung sehen
        // (Programme laufen weiter, z. B. Uhr und Wecker)
        if ruhe {
            if kacheln.is_some() {
                kern::fenster::bild_in_arbeit(false);
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
            // Abgestürzte Systemdienste neu starten, alle 10 min die Uhrzeit
            // sichern: Nach einem Stromausfall ginge sie sonst um die ganze
            // Ruhezeit nach, und mit ihr der Wecker
            ruhe_runden = ruhe_runden.wrapping_add(1);
            if desktop_start && ruhe_runden.is_multiple_of(10) {
                desktop::shell::waechter();
                // jede Minute den Akku, sonst käme die Warnung erst beim
                // Aufwecken (die Glättung gilt nur für dichte Messungen)
                if ruhe_runden.is_multiple_of(1200)
                    && let Some(b) = battery.as_mut()
                {
                    rahmen.akku(b.read_frisch().and_then(pudding_core::battery::percent));
                }
                if ruhe_runden.is_multiple_of(12_000) {
                    desktop::konfig::uhr_sichern();
                }
            }
            dt = pacer.period();
            continue;
        }

        // 2) Simulation (fester Takt im Kern), Ton, Spielstand, Helligkeit.
        let t_sim = hw::now_us();
        LOOP_STAGE.store(2, Ordering::Relaxed);
        // Schirm aus: Ein Spiel steht (und schweigt), bis jemand es weckt; der
        // Desktop läuft weiter
        let steht = schoner_dunkel && !desktop_start && !MESSLAUF;
        audio::STUMM.store(steht, Ordering::Relaxed);
        // Auf die Berührungen bis hierher kommt nichts mehr (bevor die nächste
        // dazukommt: Unter einem Finger, der sich bewegt, steht sonst immer
        // etwas an)
        if desktop_start && fluss.offen() && kern::fenster::mit_welt(|w| w.ohne_antwort()) {
            fluss.ohne_wirkung();
        }
        let wechsel = if steht { Wechsel::Bleiben } else { rahmen.update(&input, dt) };
        // (auf den ersten Punkten eines Wischens steht noch nicht fest, ob es
        // ein Tipp wird: da ist nichts zu sehen, wie bei jedem Handy)
        if let Some(ab) = beruehrung_ab.filter(|_| !desktop::gesten::UNENTSCHIEDEN.load(Ordering::Relaxed)) {
            fluss.beruehrung(ab, fremd || input.touch.iter().any(Option::is_some));
        }
        let wechsel = match rundgang {
            Some(z) if start - rundgang_start > 6_000_000 => Wechsel::Starte(z),
            _ => wechsel,
        };
        let wechsel = match spielmess.as_ref().map(|p| p.weiter(aktuell, gezaehlt, ((start - schleife_t0) / 1_000_000) as u32)) {
            Some(Weiter::Starte(nach)) => {
                if aktuell == SpielId::Konsole
                    && let Some(n) = nvs.as_deref()
                {
                    n.schreiben(SPIELMESS_SCHRITT, &[gezaehlt + 1]);
                }
                Wechsel::Starte(nach)
            }
            Some(Weiter::Fertig) => {
                if let Some(n) = nvs.as_deref() {
                    n.loeschen(SPIELMESS_SCHRITT);
                }
                log::info!("SPIELMESS fertig");
                spielmess = None;
                wechsel
            }
            _ => wechsel,
        };
        let wechsel = if klingelt {
            log::info!("Es klingelt: zurück zum Schreibtisch");
            Wechsel::Starte(SpielId::Konsole)
        } else {
            wechsel
        };
        LOOP_STAGE.store(3, Ordering::Relaxed);
        let sim_us = hw::now_us() - t_sim;
        rahmen.ton(&mut |c| {
            audio::QUEUE.push(c);
        });
        let t_sichern = hw::now_us();
        if let Some(bytes) = rahmen.speichern()
            && !MESSLAUF
            && let Some(tx) = &sichern_tx
        {
            let _ = tx.send((aktuell, bytes));
        }
        let sichern_us = hw::now_us() - t_sichern;
        if let Wechsel::Starte(nach) = wechsel {
            log::info!("Wechsel {aktuell:?} -> {nach:?} (Neustart)");
            // Extremtest: Autopilot-Zeit merken, nach der Rückkehr geht es dort weiter
            if AUTOPILOT.is_some()
                && aktuell == SpielId::Konsole
                && let Some(n) = nvs.as_deref()
            {
                n.schreiben(AP_WEITER, &ap_weiter_wert());
            }
            // Z21: Messläufe speichern nichts – auch nicht über beenden()
            // (Doom schrieb sonst die default.cfg des Nutzers neu)
            if !MESSLAUF {
                rahmen.beenden();
            }
            if let Some(bytes) = rahmen.speichern()
                && !MESSLAUF
                && let Some(tx) = &sichern_tx
            {
                let _ = tx.send((aktuell, bytes));
            }
            // Warten, bis alles geschrieben ist.
            drop(sichern_tx.take());
            if let Some(t) = schreiber.take() {
                let _ = t.join();
            }
            if let Some(n) = nvs.as_deref() {
                if MESSLAUF {
                    // (nur das Ziel des Neustarts, sonst nichts)
                    n.schreiben(start::START_SCHLUESSEL, &[nach.als_u8()]);
                } else {
                    start::wechsel_vorbereiten(n, aktuell, nach);
                }
            }
            if !slots::hier(nach) {
                slots::umschalten(nach);
            }
            if pending {
                pipeline.as_mut().unwrap().join();
                pipeline.as_mut().unwrap().finish();
            }
            // SAFETY: Neustart; alles Nötige ist gespeichert.
            unsafe { esp_idf_svc::sys::esp_restart() };
        }
        // Z51: Always-on hält das Licht während des Schoners gedimmt an
        disp.set_brightness(if schoner_dunkel { rahmen.schoner_helligkeit() } else { rahmen.helligkeit() });
        if let Some(b) = battery.as_mut()
            && start >= akku_ab
        {
            akku_ab = start + 2_000_000;
            let mv = b.read_mv();
            if start >= akku_log_ab {
                akku_log_ab = start + 60_000_000;
                log::info!("Akku: {mv:?} mV, {:?} %", mv.and_then(pudding_core::battery::percent));
            }
            rahmen.akku(mv.and_then(pudding_core::battery::percent));
        }

        // H5: Desktop – gleich in den freien Bildspeicher, dann zeigen
        if let (Some(k), Some((ziel, fb))) = (kacheln.as_mut(), ziel_fb) {
            LOOP_STAGE.store(4, Ordering::Relaxed);
            let neu = k.bild(ziel, fb, (disp.gezeigt_nr(), disp.gezeigt()), flip);
            LOOP_STAGE.store(5, Ordering::Relaxed);
            kern::fenster::bild_in_arbeit(false);
            desktop::kachel_bild(neu, k.flaeche(), k.zeiten.gesamt);
            rahmen.bild(&mut naechstes, &perf);
            let zeigen = neu && !rahmen.unveraendert();
            if zeigen {
                let stempel = fluss.zusammengesetzt(kern::fenster::ANDERES.swap(false, Ordering::Relaxed));
                let arbeit = (hw::now_us() - start) as u32;
                let periode = (pacer.period() * 1e6) as u32;
                LOOP_STAGE.store(6, Ordering::Relaxed);
                if Bildfolge::abwarten(&stempel, beginn, pudding_fw::display::refreshes(), arbeit, periode) {
                    disp.bildwechsel_abwarten();
                }
                let ab = disp.zeigen();
                let (vorher, spaet) = (fluss.ausgelassen, fluss.zu_spaet);
                fluss.gezeigt(stempel, ab, 1, arbeit);
                if fluss.zu_spaet > spaet && spaete.len() < spaete.capacity() {
                    spaete.push(([((start - fluss_seit) / 1000) as u32, ab.wrapping_sub(stempel.beruehrt.unwrap_or(ab)), arbeit, k.flaeche()], k.kasten()));
                }
                if fluss.ausgelassen > vorher && langsam.len() < langsam.capacity() {
                    langsam.push(pudding_fw::kacheln::Langsam { nach: (start - fluss_seit) as u32, arbeit, flaeche: k.flaeche(), zeiten: k.zeiten });
                }
                dt = pacer.frame(ab, hw::now_us());
                zuletzt_neu = hw::now_us();
                folge.gezeigt(arbeit, periode);
                if arbeit > periode {
                    kern::fenster::vortritt();
                    // Vorsorge fürs Netz (niedrigere Priorität): nach vier zu
                    // langen Bildern in Folge kommt es sicher einmal dran
                    lange_bilder += 1;
                    if lange_bilder == 4 {
                        lange_bilder = 0;
                        std::thread::sleep(std::time::Duration::from_millis(1));
                    }
                } else {
                    lange_bilder = 0;
                }
                kachel_log.dazu(arbeit, sim_us as u32, &k.zeiten);
            } else if !k.ruckelt() {
                fluss.nichts_zu_tun();
            }
            if foto_nr < foto_zeiten.len() && foto_uhr() - foto_start >= foto_zeiten[foto_nr] {
                pudding_fw::foto::senden(disp.gezeigt(), foto_nr as u32, flip);
                foto_nr += 1;
            }
            // Extremtest: Foto auf Wunsch des Autopiloten (`!foto n`)
            if let Some(n) = desktop::konfig::FOTO_WUNSCH.swap(0, Ordering::Relaxed).checked_sub(1) {
                pudding_fw::foto::senden(disp.gezeigt(), n, flip);
            }
            if start - desktop_log >= 2_000_000 {
                let m = desktop::messung_holen();
                kachel_log.schreiben((start - desktop_log) as f32 * 1e-6, m.bilder, m.flaeche);
                desktop_log = start;
            }
            // Zeit übrig: die beiden anderen Bildspeicher nachziehen
            if !neu
                && let Some([(quelle, gezeigt), frei @ ..]) = disp.ruhig()
                && frei.into_iter().any(|f| k.nachziehen(f, (quelle, gezeigt)))
            {
                dt = pacer.period();
                continue;
            }
            if !zeigen && desktop::gesten::HAENGT_AM_FINGER.load(Ordering::Relaxed) {
                // das nächste Bild soll mit dem Bildwechsel beginnen
                disp.bildwechsel_abwarten();
                dt = pacer.period();
            } else if !zeigen {
                // während etwas in Bewegung ist, öfter nachsehen
                let ms = if hw::now_us() - zuletzt_neu < 100_000 { 1 } else { 4 };
                std::thread::sleep(std::time::Duration::from_millis(ms));
                dt = pacer.period();
            }
            continue;
        }

        if let Some(direkt) = direkt_display.as_ref() {
            direkt_trace.report();
            if foto_nr < foto_zeiten.len() && foto_uhr() - foto_start >= foto_zeiten[foto_nr] {
                match direkt.snapshot() {
                    Ok(bild) => pudding_fw::foto::senden(bild.pixels().as_ptr(), foto_nr as u32, bild.flip()),
                    Err(e) => log::error!("LCD-X direct screenshot failed: {e:?}"),
                }
                foto_nr += 1;
            }
            if let Some(n) = desktop::konfig::FOTO_WUNSCH.swap(0, Ordering::Relaxed).checked_sub(1) {
                match direkt.snapshot() {
                    Ok(bild) => pudding_fw::foto::senden(bild.pixels().as_ptr(), n, bild.flip()),
                    Err(e) => log::error!("LCD-X direct screenshot failed: {e:?}"),
                }
            }
            if direkt_flip != Some(flip) {
                kern::kern_abschnitt(|| kern::fenster::mit_welt(|w| w.alles()));
                direkt_flip = Some(flip);
            }
            let arbeit = kern::kern_abschnitt(|| kern::fenster::mit_welt(|w| w.direkt_arbeit_offen(direkt_fenster_gesehen)));
            if !arbeit {
                std::thread::sleep(std::time::Duration::from_millis(4));
                dt = pacer.period();
                continue;
            }
            let acquire_start = DirectTrace::clock();
            let mut frame = match direkt.acquire() {
                Ok(frame) => frame,
                Err(pudding_fw::display::DirectDisplayError::Ownership(pudding_core::present::FrameOwnershipError::Busy)) => {
                    std::thread::sleep(std::time::Duration::from_millis(2));
                    continue;
                }
                Err(e) => {
                    log::error!("LCD-X direct acquire failed: {e:?}");
                    std::thread::sleep(std::time::Duration::from_secs(1));
                    continue;
                }
            };
            let redraw_start = DirectTrace::clock();
            let fertig = kern::fenster::mit_direkt_ziel(frame.pixels(), flip, |sitzung| {
                // Give waiting app tasks a chance to start drawing.
                std::thread::sleep(std::time::Duration::from_millis(4));
                loop {
                    match sitzung.abschliessen(kern::zeit::nanos(), direkt_fenster_gesehen)? {
                        kern::fenster::DirektAbschluss::Warten(warnungen) => {
                            for tid in warnungen { log::warn!("LCD-X: window thread {tid} exceeded its redraw timeout"); }
                            std::thread::sleep(std::time::Duration::from_millis(1));
                        }
                        kern::fenster::DirektAbschluss::Fertig { geaendert, fenster, warnungen } => {
                            for tid in warnungen { log::warn!("LCD-X: window thread {tid} exceeded its redraw timeout"); }
                            return Ok::<_, kern::fenster::DirektZeichenfehler>((geaendert, fenster));
                        }
                    }
                }
            });
            let (geaendert, fenster) = match fertig {
                Ok(Ok(ergebnis)) => ergebnis,
                Ok(Err(e)) => {
                    log::error!("LCD-X direct frame failed: {e:?}");
                    kern::kern_abschnitt(|| kern::fenster::mit_welt(|w| w.alles()));
                    continue;
                }
                Err(e) => {
                    log::error!("LCD-X direct target failed: {e:?}");
                    kern::kern_abschnitt(|| kern::fenster::mit_welt(|w| w.alles()));
                    continue;
                }
            };
            let redraw_end = DirectTrace::clock();
            direkt_fenster_gesehen |= fenster;
            if !geaendert {
                direkt_trace.record(redraw_start - acquire_start, redraw_end - redraw_start, 0, false);
                dt = pacer.period();
                continue;
            }
            if let Err(e) = frame.zeiger_zeichnen(flip) {
                log::error!("LCD-X direct cursor failed: {e:?}");
                kern::kern_abschnitt(|| kern::fenster::mit_welt(|w| w.alles()));
                continue;
            }
            let ende = std::time::Instant::now() + std::time::Duration::from_millis(250);
            let present_start = DirectTrace::clock();
            let angezeigt = loop {
                match frame.present(&mut disp, flip) {
                    Ok(()) => break true,
                    Err(pudding_fw::display::DirectDisplayError::Ownership(pudding_core::present::FrameOwnershipError::Busy))
                        if std::time::Instant::now() < ende =>
                    {
                        std::thread::sleep(std::time::Duration::from_millis(2));
                    }
                    Err(e) => {
                        log::error!("LCD-X direct present failed: {e:?}");
                        break false;
                    }
                }
            };
            direkt_trace.record(
                redraw_start - acquire_start, redraw_end - redraw_start,
                DirectTrace::clock() - present_start, angezeigt,
            );
            if !angezeigt {
                kern::kern_abschnitt(|| kern::fenster::mit_welt(|w| w.alles()));
                continue;
            }
            dt = pacer.frame(pudding_fw::display::refreshes(), hw::now_us());
            continue;
        }

        if let Some(streifen) = direkt_streifen.as_mut() {
            if !direkt_fenster_gesehen {
                direkt_fenster_gesehen = kern::fenster::mit_welt(|w| !w.fenster_liste().is_empty());
                if !direkt_fenster_gesehen {
                    std::thread::sleep(std::time::Duration::from_millis(4));
                    continue;
                }
            }
            if direkt_flip != Some(flip) {
                kern::kern_abschnitt(|| kern::fenster::mit_welt(|w| w.alles()));
                direkt_flip = Some(flip);
            }
            let layout = pudding_core::present::Layout::new(desktop::BREITE, desktop::HOEHE, LCD_W, LCD_H, flip);
            if einzelbild.is_some() {
                if !einzelbild_bestaetigt && kern::sys::einzelbild_aufrufe() != 0 {
                    einzelbild_bestaetigt = true;
                    log::info!("HATi single-framebuffer direct drawing observed");
                }
                let result = kern::sys::einzelbild_ausgeben(streifen, flip, |y, p, fb| {
                    // SAFETY: the target has native panel dimensions and is
                    // exclusively borrowed under the world mutex.
                    unsafe {
                        pudding_core::present::drehen_skaliert(
                            &p.px, p.h, (0, p.w), fb.as_mut_ptr(), y, &layout, !kern::thema::oldschool(),
                        )
                    };
                    Ok::<(), i32>(())
                }, |fb| {
                    // SAFETY: the world lock excludes CPU framebuffer writes.
                    let code = unsafe {
                        esp_idf_svc::sys::esp_cache_msync(
                            fb.as_mut_ptr().cast(), pudding_fw::display::FB_BYTES,
                            hw::CACHE_MSYNC_DIR_C2M as _,
                        )
                    };
                    if code == 0 { Ok(()) } else { Err(code) }
                });
                match result {
                    Ok(true) => dt = pacer.frame(pudding_fw::display::refreshes().wrapping_add(1), hw::now_us()),
                    Ok(false) => {
                        std::thread::sleep(std::time::Duration::from_millis(4));
                        dt = pacer.period();
                    }
                    Err(code) => {
                        log::error!("LCD-X single-framebuffer cache flush failed ({code})");
                        std::thread::sleep(std::time::Duration::from_millis(10));
                        continue;
                    }
                }
                if foto_nr < foto_zeiten.len() && foto_uhr() - foto_start >= foto_zeiten[foto_nr] {
                    einzelbild_foto(disp.gezeigt(), foto_nr as u32, flip);
                    foto_nr += 1;
                }
                if let Some(n) = desktop::konfig::FOTO_WUNSCH.swap(0, Ordering::Relaxed).checked_sub(1) {
                    einzelbild_foto(disp.gezeigt(), n, flip);
                }
                continue;
            }
            let fb = disp.acquire();
            let mut fern_schmutz = [false; LCD_W.div_ceil(kern::sys::FERN_STREIFEN_H)];
            let gezeichnet = kern::sys::streifen_ausgeben(streifen, streifen_grundiert, |y, p| {
                // SAFETY: acquire liefert einen freien Panelpuffer; Layout und
                // Streifen stimmen mit den nativen Panelmassen überein.
                unsafe {
                    pudding_core::present::drehen_skaliert(&p.px, p.h, (0, p.w), fb, y, &layout, !kern::thema::oldschool())
                };
                for dirty in &mut fern_schmutz[y / kern::sys::FERN_STREIFEN_H..(y + p.h).div_ceil(kern::sys::FERN_STREIFEN_H)] {
                    *dirty = true;
                }
                Ok::<(), core::convert::Infallible>(())
            })
            .unwrap_or_else(|nie| match nie {});
            if gezeichnet {
                // SAFETY: fb ist der vollständige, noch nicht angezeigte Panelpuffer.
                let fehler = unsafe {
                    esp_idf_svc::sys::esp_cache_msync(
                        fb.cast(),
                        pudding_fw::display::FB_BYTES,
                        hw::CACHE_MSYNC_DIR_C2M as _,
                    )
                };
                if fehler != 0 {
                    log::error!("LCD-X-Streifenausgabe: Cache-Abgleich fehlgeschlagen ({fehler})");
                    streifen_grundiert = false;
                    kern::kern_abschnitt(|| kern::fenster::mit_welt(|w| w.alles()));
                    std::thread::sleep(std::time::Duration::from_millis(10));
                    continue;
                }
                let shown_at = if streifen_dma2d {
                    match disp.present_seeded_strips_nach(rahmen.bildrate_teiler(), flip, &fern_schmutz) {
                        Ok(counter) => {
                            streifen_grundiert = true;
                            counter
                        }
                        Err(error) => {
                            log::error!("LCD-X strip handoff/seed failed: {error}; restarting before framebuffer reuse");
                            unsafe { esp_idf_svc::sys::esp_restart() };
                        }
                    }
                } else {
                    disp.present_nach(rahmen.bildrate_teiler())
                };
                dt = pacer.frame(shown_at, hw::now_us());
            } else {
                std::thread::sleep(std::time::Duration::from_millis(4));
                dt = pacer.period();
            }
            if foto_nr < foto_zeiten.len() && foto_uhr() - foto_start >= foto_zeiten[foto_nr] {
                pudding_fw::foto::senden(disp.gezeigt(), foto_nr as u32, flip);
                foto_nr += 1;
            }
            if let Some(n) = desktop::konfig::FOTO_WUNSCH.swap(0, Ordering::Relaxed).checked_sub(1) {
                pudding_fw::foto::senden(disp.gezeigt(), n, flip);
            }
            continue;
        }

        // 3) Nächstes Bild vorbereiten (Zeichenliste, Sortieren, Dreiecke,
        //    HUD) – Kern 1 zeichnet währenddessen schon das vorige.
        let smooth = rahmen.glatt();
        let (w, h) = rahmen.render_size();
        let t_prep = hw::now_us();
        LOOP_STAGE.store(4, Ordering::Relaxed);
        rahmen.bild(&mut naechstes, &perf);
        LOOP_STAGE.store(5, Ordering::Relaxed);
        let prep_us = hw::now_us() - t_prep;
        if desktop_start && start - desktop_log >= 2_000_000 {
            let m = desktop::messung_holen();
            let s = (start - desktop_log) as f32 * 1e-6;
            log::info!(
                "Desktop: {:.1} Bilder/s neu, {:.1} übersprungen/s, Fläche {:.0} px/Bild, Compositor {:.1} ms je neuem Bild",
                m.bilder as f32 / s,
                m.leer as f32 / s,
                m.flaeche as f32 / m.bilder.max(1) as f32,
                m.zeit_us as f32 / 1000.0 / m.bilder.max(1) as f32
            );
            desktop_log = start;
        }
        // Desktop ohne Änderung: nichts zeichnen, das letzte Bild bleibt stehen.
        if rahmen.unveraendert() {
            fluss.nichts_zu_tun();
            if foto_nr < foto_zeiten.len() && foto_uhr() - foto_start >= foto_zeiten[foto_nr] && !pending {
                pudding_fw::foto::senden(disp.gezeigt(), foto_nr as u32, flip);
                foto_nr += 1;
            }
            // Extremtest: Foto auf Wunsch des Autopiloten (`!foto n`)
            if !pending && let Some(n) = desktop::konfig::FOTO_WUNSCH.swap(0, Ordering::Relaxed).checked_sub(1) {
                pudding_fw::foto::senden(disp.gezeigt(), n, flip);
            }
            if pending {
                stats = pipeline.as_mut().unwrap().join();
                pipeline.as_mut().unwrap().finish();
                let ab = disp.present_nach(rahmen.bildrate_teiler());
                fluss.gezeigt(stempel, ab, rahmen.bildrate_teiler(), arbeit_vorher);
                pending = false;
            } else if hart.flaeche(640) > 0 && glaettet() && hw::now_us() - bewegt_um > GLAETTEN_NACH_US {
                // dasselbe Bild noch einmal, wo es hart ausgegeben wurde
                let fb = disp.acquire();
                verlauf.rotate_right(1);
                verlauf[0] = Some(core::mem::replace(&mut hart, Geaendert::nichts()));
                let geaendert = verlauf.iter().try_fold(Geaendert::nichts(), |g, v| v.as_ref().map(|v| g.vereint(v)));
                let cpu = !smooth && !hw::PIXEL_INTERN.load(Ordering::Relaxed);
                // SAFETY: `drawing` ist noch das angezeigte Bild; es bleibt wie
                // `fb` bis zum `join` oben unverändert.
                unsafe { pipeline.as_mut().unwrap().start(&drawing, Frame { w, h, smooth, flip, fb, geaendert, cpu, glatt: true }) };
                stempel = pudding_core::flussmesser::Stempel { beruehrt: None, nach_pause: true };
                pending = true;
                continue;
            }
            std::thread::sleep(std::time::Duration::from_millis(4));
            dt = pacer.period();
            continue;
        }
        let stempel_neu = fluss.zusammengesetzt(true);
        let prims = naechstes.prims();

        // 4) Beim vorigen Bild mithelfen, bis alle Streifen vergeben sind; dann
        //    ab dem nächsten Bildanfang anzeigen. Spielzeit für das nächste
        //    Bild aus den Bildwechseln.
        let (mut finish_us, mut join_us) = (0u32, 0i64);
        // (Warten auf den Bildwechsel zählt nicht zur Arbeit)
        let (mut nativ_us, mut takt_us) = (0u32, 0u32);
        let mut v_bild = 0u32;
        if pending {
            let t_join = hw::now_us();
            LOOP_STAGE.store(6, Ordering::Relaxed);
            stats = pipeline.as_mut().unwrap().join();
            join_us = hw::now_us() - t_join;
            LOOP_STAGE.store(7, Ordering::Relaxed);
            finish_us = pipeline.as_mut().unwrap().finish();
            LOOP_STAGE.store(8, Ordering::Relaxed);
            nativ_us = pipeline.as_mut().unwrap().anzeigen(&drawing);
            takt_us = disp.abwarten(rahmen.bildrate_teiler());
            let shown_at = if pipeline.as_ref().unwrap().sauber() { disp.present_sauber() } else { disp.present() };
            fluss.gezeigt(stempel, shown_at, rahmen.bildrate_teiler(), arbeit_vorher);
            spielfluss.gezeigt(stempel, shown_at, rahmen.bildrate_teiler(), arbeit_vorher);
            dt = pacer.frame(shown_at, hw::now_us());
            v_bild = ((dt / pacer.period()).round() as u32).saturating_sub(rahmen.bildrate_teiler());
            verpasst += v_bild;
            if foto_nr < foto_zeiten.len() && foto_uhr() - foto_start >= foto_zeiten[foto_nr] {
                pudding_fw::foto::senden(disp.gezeigt(), foto_nr as u32, flip);
                foto_nr += 1;
            }
            if let Some(n) = desktop::konfig::FOTO_WUNSCH.swap(0, Ordering::Relaxed).checked_sub(1) {
                pudding_fw::foto::senden(disp.gezeigt(), n, flip);
            }
        }

        // 5) Das vorbereitete Bild übernehmen und zeichnen lassen: Kern 1
        //    beginnt sofort, Kern 0 simuliert erst das nächste Bild.
        core::mem::swap(&mut drawing, &mut naechstes);
        stempel = stempel_neu;
        let wait_start = hw::now_us();
        LOOP_STAGE.store(9, Ordering::Relaxed);
        let fb = disp.acquire();
        LOOP_STAGE.store(10, Ordering::Relaxed);
        let wait_us = hw::now_us() - wait_start + i64::from(takt_us);
        verlauf.rotate_right(1);
        verlauf[0] = if ganze_bilder > 0 { None } else { rahmen.geaendert() };
        ganze_bilder = ganze_bilder.saturating_sub(1);
        let geaendert = verlauf.iter().try_fold(Geaendert::nichts(), |g, v| v.as_ref().map(|v| g.vereint(v)));
        // SAFETY: `drawing` und `fb` bleiben bis zum `join` oben unverändert.
        // S3: im Desktop-Modus (Bildstreifen im PSRAM, M2) gibt die CPU aus,
        // nicht der PPA – Spiele bleiben beim PPA
        let cpu = !smooth && !hw::PIXEL_INTERN.load(Ordering::Relaxed);
        let glatt = glaettet() && geaendert.as_ref().is_some_and(|g| g.flaeche(w) <= SOFORT_GLATT);
        if !glatt {
            hart = hart.vereint(geaendert.as_ref().unwrap_or(&Geaendert::alles()));
            bewegt_um = hw::now_us();
        }
        unsafe { pipeline.as_mut().unwrap().start(&drawing, Frame { w, h, smooth, flip, fb, geaendert, cpu, glatt }) };
        pending = true;

        let now = hw::now_us();
        let inst = 1.0 / dt;
        fps = if fps == 0.0 { inst } else { fps + (inst - fps) * 0.1 };
        perf = Perf {
            fps,
            render_ms: stats.render_ms(),
            scale_ms: stats.scale_ms(),
            // Arbeitszeit ohne Warten auf den freien Bildspeicher (VSync).
            frame_ms: (now - start - wait_us) as f32 / 1000.0,
        };

        // 6) Alle 2 s eine Zeile in den seriellen Monitor.
        frames = frames.wrapping_add(1);
        sum_fin += finish_us as i64;
        sum_tris += prims as i64;
        sum_join += join_us;
        sum_sim += sim_us;
        sum_prep += prep_us;
        sum_wait += wait_us;
        sum_n += 1;
        let dauer = now - start - wait_us;
        bilanz.bild(dauer as u32, v_bild);
        arbeit_vorher = dauer as u32;
        // Auflösung und Takt nach der gemessenen Bildzeit (die ersten zwei
        // Sekunden zählen nicht: Cache und Netze füllen sich erst)
        let szene_us = stats.cores.iter().map(|c| c.total_us).max().unwrap_or(0) + finish_us;
        let gewechselt = if start - schleife_t0 > 2_000_000 {
            rahmen.gemessen(dauer as f32 * 1e-3, (szene_us as f32 * 1e-3).min(dauer as f32 * 1e-3), pacer.period() * 1e3)
        } else {
            None
        };
        if let Some((n, s)) = gewechselt {
            log::info!("Stufe {n}: Szene {}x{}, jeder {}. Bildwechsel, Sicht {} %", s.szene.0, s.szene.1, s.teiler, s.sicht);
        }
        // Messlauf: alle paar Sekunden eine Zeile; bei jedem Wechsel der
        // Stufe beginnt eine neue, damit keine zwei Stufen darin stehen
        if SPIELMESS.is_some() {
            for (s, v) in spielteile.iter_mut().zip([sim_us, prep_us, szene_us.into(), nativ_us.into(), finish_us.into()]) {
                *s += v;
            }
            let zeit = now - spielfluss_seit;
            if spielfluss.bilder > 0 && (gewechselt.is_some() || zeit >= i64::from(konsole::messlauf::ZEILE_S) * 1_000_000) {
                let n = spielfluss.bilder as f32 * 1000.0;
                let zeile = konsole::messlauf::Zeile {
                    spiel: aktuell,
                    sekunden: zeit as f32 * 1e-6,
                    szene: (w, h),
                    teiler: teiler_vorher,
                    hz: 1.0 / pacer.period(),
                    bilder: spielfluss.bilder,
                    ausgelassen: spielfluss.ausgelassen,
                    abstand_max: spielfluss.abstand_max,
                    arbeit: (spielfluss.arbeit_mittel_ms(), spielfluss.arbeit_max_us as f32 / 1000.0),
                    teile: spielteile.map(|s| s as f32 / n),
                };
                log::info!("{zeile}");
                spielfluss.neu();
                spielteile = [0; 5];
                spielfluss_seit = now;
            }
            teiler_vorher = rahmen.bildrate_teiler();
        }
        if now - bilanz_start >= 30_000_000 {
            let s = (now - bilanz_start) as f32 * 1e-6;
            log::info!(
                "Bilanz {:.0} s: {:.1} FPS, Arbeit je Bild Mittel {:.1} ms, p99 {:.1} ms, max {:.1} ms; verpasste Bildwechsel {} ({:.1} je 100)",
                s,
                bilanz.bilder() as f32 / s,
                bilanz.mittel_ms(),
                bilanz.perzentil_ms(0.99),
                bilanz.max_ms(),
                bilanz.verpasst(),
                bilanz.verpasst() as f32 * 100.0 / (s / pacer.period()).max(1.0)
            );
            bilanz = pudding_core::present::Bildbilanz::default();
            bilanz_start = now;
        }
        if dauer > laengstes.0 {
            laengstes = (dauer, sim_us, prep_us, join_us, sichern_us);
        }
        if now - last_log >= 2_000_000 {
            last_log = now;
            let n = sum_n.max(1) as f32 * 1000.0;
            log::info!(
                "Mittel: Simulation {:.1} ms, Bild vorbereiten {:.1} ms ({} Dreiecke), Mithelfen {:.1} ms, Rest-PPA {:.1} ms, Warten auf Bildspeicher {:.1} ms",
                sum_sim as f32 / n,
                sum_prep as f32 / n,
                sum_tris / sum_n.max(1) as i64,
                sum_join as f32 / n,
                sum_fin as f32 / n,
                sum_wait as f32 / n
            );
            (sum_sim, sum_prep, sum_wait, sum_fin, sum_tris, sum_join, sum_n) = (0, 0, 0, 0, 0, 0, 0);
            log::info!(
                "Ruckler: {} verpasste Bildwechsel; längstes Bild {:.1} ms (Simulation {:.1}, Vorbereiten {:.1}, Mithelfen {:.1}, Sichern {:.1})",
                verpasst,
                laengstes.0 as f32 / 1000.0,
                laengstes.1 as f32 / 1000.0,
                laengstes.2 as f32 / 1000.0,
                laengstes.3 as f32 / 1000.0,
                laengstes.4 as f32 / 1000.0
            );
            (verpasst, laengstes) = (0, (0, 0, 0, 0, 0));
            let (int_kb, psram_kb) = hw::free_kb();
            // Programme brauchen ihren Heap am Stück: grösster freier Block
            // SAFETY: reine Abfrage des Heaps.
            let psram_block_kb = unsafe { esp_idf_svc::sys::heap_caps_get_largest_free_block(esp_idf_svc::sys::MALLOC_CAP_SPIRAM) } / 1024;
            let bp = &pudding_core::render::BUILD_PROFILE;
            let take = |i: usize| bp[i].swap(0, core::sync::atomic::Ordering::Relaxed) as f32;
            let (tv, tt, nt) = (take(0), take(1), take(2).max(1.0));
            let (tc, nc, no) = (take(6), take(7).max(1.0), take(8));
            log::info!(
                "Geclippt {:.0} je Bild ({:.1} ms); {:.0} Objekte, {:.0} Dreiecke geprüft; Ton {:.1} ms je Bild",
                nc / n * 1000.0,
                tc / 360_000.0 / n * 1000.0,
                no / n * 1000.0,
                nt / n * 1000.0,
                pudding_fw::audio::RENDER_US.swap(0, Ordering::Relaxed) as f32 / n
            );
            log::info!(
                "Frei: {int_kb} KB intern, {psram_kb} KB PSRAM (grösster Block {psram_block_kb} KB); Aufbereiten je Bild: Vertices {:.1} ms, Dreiecke {:.1} ms ({:.0} Takte je Dreieck)",
                tv / 360_000.0 / n * 1000.0,
                tt / 360_000.0 / n * 1000.0,
                tt / nt
            );
            let rp = &pudding_core::render::RENDER_PROFILE;
            let rt = |i: usize| rp[i].swap(0, core::sync::atomic::Ordering::Relaxed) as f32;
            let (rc, rr, ro, rows, px) = (rt(0), rt(1), rt(2), rt(3), rt(4));
            let per = |x: f32| x / 360_000.0 / n * 1000.0 / 2.0;
            log::info!(
                "Rendern je Kern: Löschen {:.1} ms, Dreiecke {:.1} ms, HUD {:.1} ms; je Bild {:.0} Zeilenstücke, {:.0}k Pixel ({:.1} Takte/Pixel)",
                per(rc),
                per(rr),
                per(ro),
                rows / n * 1000.0,
                px / n,
                rr / px.max(1.0)
            );
            let sub = |i: usize| {
                pudding_fw::pipeline::SUBMIT_US[i].swap(0, core::sync::atomic::Ordering::Relaxed) as f32 / n
            };
            log::info!(
                "PPA-Aufrufe je Bild: Kern 0 {:.2} ms, Kern 1 {:.2} ms; angeschubst seit Start: {}",
                sub(0),
                sub(1),
                pudding_fw::pipeline::KICKS.load(Ordering::Relaxed)
            );
            let [c0, c1] = stats.cores;
            log::info!(
                "{:.1} FPS ({}x{} {}), Frame {:.1} ms, Streifen {}/{}, Rendern {:.1}/{:.1} ms, Skalieren {:.1}/{:.1} ms, \
                 PPA {:.1}/{:.1} ms, Ausgabe {:.1} ms, Panel {:.2} Hz",
                fps,
                w,
                h,
                if smooth { "weich" } else { "scharf" },
                perf.frame_ms,
                c0.strips,
                c1.strips,
                c0.render_us as f32 / 1000.0,
                c1.render_us as f32 / 1000.0,
                c0.scale_us as f32 / 1000.0,
                c1.scale_us as f32 / 1000.0,
                c0.output_us as f32 / 1000.0,
                c1.output_us as f32 / 1000.0,
                stats.wall_us as f32 / 1000.0,
                1.0 / pacer.period()
            );
            if frames < 400 {
                let [p0, p1] = pipeline.as_ref().unwrap().placement;
                log::info!(
                    "Bildpuffer: Kern 0 {} KB intern/{} KB PSRAM, Kern 1 {} KB intern/{} KB PSRAM",
                    p0.internal_kb,
                    p0.psram_kb,
                    p1.internal_kb,
                    p1.psram_kb
                );
            }
        }
    }
}

/// Spieldaten aus dem Flash, die schon der Ton braucht (Doom: WAD, Quake: PAK).
enum Daten {
    Keine,
    #[cfg(feature = "doom")]
    Doom(&'static [u8]),
    #[cfg(feature = "quake")]
    Quake(quake::Pak),
}

fn einzelbild_foto(fb: *const u16, nummer: u32, flip: bool) {
    kern::kern_abschnitt(|| kern::fenster::mit_welt(|_| {
        // SAFETY: the world lock excludes all CPU writes to this framebuffer.
        let code = unsafe {
            esp_idf_svc::sys::esp_cache_msync(
                fb.cast_mut().cast(), pudding_fw::display::FB_BYTES,
                hw::CACHE_MSYNC_DIR_C2M as _,
            )
        };
        if code != 0 {
            log::error!("LCD-X single-framebuffer screenshot flush failed ({code})");
            return;
        }
        pudding_fw::foto::senden(fb, nummer, flip);
    }));
}

fn daten_laden(ziel: SpielId) -> Daten {
    match ziel {
        #[cfg(feature = "doom")]
        SpielId::Doom => doom_board::wad_laden().map(Daten::Doom).unwrap_or(Daten::Keine),
        #[cfg(feature = "quake")]
        SpielId::Quake => quake_board::pak().map(Daten::Quake).unwrap_or(Daten::Keine),
        _ => Daten::Keine,
    }
}

/// Quake läuft in einem eigenen Thread mit grossem Stapel im PSRAM (Kern 0).
#[cfg(feature = "quake")]
fn quake_starter(f: Box<dyn FnOnce() + Send + 'static>) {
    hw::spawn_pinned_psram(c"quake", 0, 1, quake::STAPEL, f);
}

/// Spielstand der Würfelwelt (grösser als ein NVS-Eintrag): Datei auf „daten“.
const WELT_DATEI: &str = "/daten/welt.bin";

/// NVS: Sekunde seit 1970, in der es das nächste Mal klingelt.
const KLINGELT_UM: &str = "klingelt_um";

/// NVS: Bit je Spiel, das zum Klingeln zurückkehrt.
const KLINGELT_IN: &str = "klingelt_in";

/// Aus einer Sicherung zurückgeholt, liegt der Spielstand von Pudding-Panik als
/// Datei da ([`desktop::sicherung::PUDDING`]): ins NVS, wo das Spiel ihn sucht.
fn pudding_uebernehmen(nvs: &store::Nvs) {
    let datei = format!("/daten/{}", desktop::sicherung::PUDDING_DATEI);
    let Ok(d) = std::fs::read(&datei) else { return };
    let k = SpielId::Pudding.nvs_schluessel();
    nvs.schreiben(k, &d);
    if nvs.lesen(k).as_ref() == Some(&d) {
        let _ = std::fs::remove_file(&datei);
    }
}

/// NVS-Merker: Ein Spielstand liess sich nicht sichern (Hinweis beim
/// nächsten Start des Schreibtischs).
const STAND_WEG: &str = "stand_weg";

/// Spielstand sichern: Würfelwelt als Datei, sonst im NVS (Schlüssel je Spiel).
fn spielstand_sichern(id: SpielId, nvs: Option<&store::Nvs>, bytes: &[u8]) {
    if id == SpielId::Wuerfelwelt {
        // Z21: neue Datei schreiben, dann umbenennen – vorher kürzte das
        // Schreiben die einzige Kopie, ein Reset dabei kostete die Welt
        if pudding_fw::daten::einbinden()
            && let Err(e) = kern::sicher::schreiben(std::path::Path::new(WELT_DATEI), bytes)
        {
            log::error!("Würfelwelt speichern: {e}");
            if let Some(n) = nvs {
                n.schreiben(STAND_WEG, &[1]);
            }
        }
    } else if let Some(n) = nvs {
        n.schreiben(id.nvs_schluessel(), bytes);
    }
}

/// Freier interner RAM (Fehlersuche: Thread-Stacks und Treiber brauchen ihn).
fn log_heap(when: &str) {
    use esp_idf_svc::sys;
    // SAFETY: reine Abfragen.
    unsafe {
        log::info!(
            "{when}: intern frei {} KB (grösster Block {} KB), DMA-fähig {} KB",
            sys::heap_caps_get_free_size(sys::MALLOC_CAP_INTERNAL) / 1024,
            sys::heap_caps_get_largest_free_block(sys::MALLOC_CAP_INTERNAL) / 1024,
            sys::heap_caps_get_free_size(sys::MALLOC_CAP_DMA) / 1024,
        );
    }
}
