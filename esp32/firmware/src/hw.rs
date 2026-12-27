//! Kleine Helfer rund um die ESP-IDF-C-Schnittstellen: GPIO, Zeit, Threads
//! auf einem bestimmten Kern, ausgerichtete Puffer.

use core::ffi::CStr;
use esp_idf_svc::sys::{self, EspError, esp};

/// Leere C-Konfigurationsstruktur (alle Felder 0 = Treiber-Standard).
///
/// Nur für reine Datenstrukturen aus den ESP-IDF-Bindungen gedacht, für die
/// „alles 0“ ein gültiger Wert ist (Zahlen, Zeiger, Bitfelder).
pub fn zeroed<T>() -> T {
    // SAFETY: siehe oben – C-Konfigurationsstrukturen ohne Rust-Invarianten.
    unsafe { core::mem::zeroed() }
}

/// Mikrosekunden seit dem Start.
pub fn now_us() -> i64 {
    // SAFETY: reine Abfrage des Systemzeitgebers.
    unsafe { sys::esp_timer_get_time() }
}

pub fn delay_ms(ms: u64) {
    std::thread::sleep(std::time::Duration::from_millis(ms));
}

/// Eingänge mit internem Pull-up.
pub fn input_pullup(pins: &[i32]) -> Result<(), EspError> {
    let mut cfg: sys::gpio_config_t = zeroed();
    cfg.pin_bit_mask = pins.iter().fold(0u64, |m, &p| m | (1u64 << p));
    cfg.mode = sys::gpio_mode_t_GPIO_MODE_INPUT;
    cfg.pull_up_en = sys::gpio_pullup_t_GPIO_PULLUP_ENABLE;
    // SAFETY: gültige Konfiguration, Pins existieren auf dem ESP32-P4.
    esp!(unsafe { sys::gpio_config(&cfg) })
}

/// Ausgang mit Startpegel.
pub fn output(pin: i32, high: bool) -> Result<(), EspError> {
    let mut cfg: sys::gpio_config_t = zeroed();
    cfg.pin_bit_mask = 1u64 << pin;
    cfg.mode = sys::gpio_mode_t_GPIO_MODE_OUTPUT;
    // SAFETY: wie oben.
    esp!(unsafe { sys::gpio_config(&cfg) })?;
    set(pin, high);
    Ok(())
}

pub fn set(pin: i32, high: bool) {
    // SAFETY: Pin wurde vorher als Ausgang eingerichtet.
    unsafe { sys::gpio_set_level(pin, high as u32) };
}

/// Pin liegt auf GND (Knopf gedrückt).
pub fn is_low(pin: i32) -> bool {
    // SAFETY: reines Lesen eines Eingangs.
    unsafe { sys::gpio_get_level(pin) == 0 }
}

/// Wie [`spawn_pinned`], aber mit dem Stapel im PSRAM (für grosse Stapel,
/// z. B. Quake: einige Funktionen legen über 100 KB lokal an).
pub fn spawn_pinned_psram(
    name: &'static CStr,
    core: i32,
    prio: usize,
    stack: usize,
    f: impl FnOnce() + Send + 'static,
) -> std::thread::JoinHandle<()> {
    // SAFETY: wie in spawn_pinned; Stapel aus dem PSRAM (8-Bit-zugreifbar).
    unsafe {
        let mut cfg = sys::esp_pthread_get_default_config();
        cfg.stack_size = stack as _;
        cfg.prio = prio as _;
        cfg.pin_to_core = core as _;
        cfg.thread_name = name.as_ptr();
        cfg.inherit_cfg = false;
        cfg.stack_alloc_caps = sys::MALLOC_CAP_SPIRAM | sys::MALLOC_CAP_8BIT;
        sys::esp_pthread_set_cfg(&cfg);
    }
    let handle = std::thread::Builder::new().stack_size(stack).spawn(f).expect("Thread starten");
    // SAFETY: zurück auf die Standardwerte für spätere Threads.
    unsafe {
        let cfg = sys::esp_pthread_get_default_config();
        sys::esp_pthread_set_cfg(&cfg);
    }
    handle
}

/// Je Kern ein Faden, der Programmen auf dem anderen beim Zeichnen hilft
/// ([`kern::zuzweit`]). Er hat denselben Vorrang wie sie: Bild, Ton und
/// Eingabe gehen vor. (Einer genügt nicht: Wer mit Kommazahlen oder Vektoren
/// rechnet, bleibt auf dem Kern, auf dem er damit anfing.)
pub fn helfer_starten() {
    const VORRANG: usize = 3;
    for (kern, name) in [c"hilfe0", c"hilfe1"].into_iter().enumerate() {
        spawn_pinned_psram(name, kern as i32, VORRANG, 12 * 1024, move || kern::zuzweit::helfen(kern));
    }
    kern::zuzweit::WER_HILFT.get_or_init(|| || {
        // SAFETY: nur Lesen; ein Wechsel des Kerns dazwischen kostet Zeit,
        // sonst nichts.
        unsafe {
            let ich = sys::xTaskGetCurrentTaskHandle();
            (sys::uxTaskPriorityGet(core::ptr::null_mut()) as usize <= VORRANG).then(|| usize::from(sys::xTaskGetCurrentTaskHandleForCore(0) == ich))
        }
    });
}

/// Startet einen Thread fest auf Kern `core` mit FreeRTOS-Priorität `prio`.
pub fn spawn_pinned(
    name: &'static CStr,
    core: i32,
    prio: usize,
    stack: usize,
    f: impl FnOnce() + Send + 'static,
) -> std::thread::JoinHandle<()> {
    // SAFETY: Die pthread-Konfiguration gilt nur für den nächsten Thread, den
    // dieser Thread startet; `name` lebt für immer.
    unsafe {
        let mut cfg = sys::esp_pthread_get_default_config();
        cfg.stack_size = stack as _;
        cfg.prio = prio as _;
        cfg.pin_to_core = core as _;
        cfg.thread_name = name.as_ptr();
        cfg.inherit_cfg = false;
        sys::esp_pthread_set_cfg(&cfg);
    }
    let handle = std::thread::Builder::new().stack_size(stack).spawn(f).expect("Thread starten");
    // SAFETY: zurück auf die Standardwerte für spätere Threads.
    unsafe {
        let cfg = sys::esp_pthread_get_default_config();
        sys::esp_pthread_set_cfg(&cfg);
    }
    handle
}

/// Meldungen von ESP-IDF wieder ab „Info“. Bis `main` gelten nur Warnungen
/// (sdkconfig.defaults): Jede Zeile hielt den Start 4 bis 7 ms auf.
pub fn log_stufe() {
    // SAFETY: gültiger Name, jederzeit erlaubt.
    unsafe { sys::esp_log_level_set(c"*".as_ptr(), sys::esp_log_level_t_ESP_LOG_INFO) };
}

/// Set up logging: our own logger writes each line into a ring buffer through
/// the console driver ([`crate::serial`]); an interrupt sends it.
/// Der Weg über stdout schrieb blockierend mit 115200 Baud – ~9 ms je
/// Zeile; die Statistik alle 2 s hielt die Spielschleife so ~70 ms an, ein
/// sichtbarer Hänger. Ohne Treiber bleibt es beim Logger von ESP-IDF.
pub fn log_einrichten() {
    log_stufe();
    match crate::serial::init() {
        Ok(()) => {
            static LOGGER: SerialLog = SerialLog;
            if log::set_logger(&LOGGER).is_ok() {
                log::set_max_level(log::LevelFilter::Info);
            }
            stdout_umleiten();
        }
        Err(e) => {
            esp_idf_svc::log::EspLogger::initialize_default();
            log::error!("console driver: {e} - logging blocks");
        }
    }
}

/// C-Ausgabe (printf von Doom, Quake und ESP-IDF) ebenfalls über den
/// Ringpuffer: Über VFS gab stdout jedes Zeichen einzeln an den Treiber –
/// mit je ~16 Byte Verwaltung im Ringpuffer, der so nach ~250 Zeichen voll
/// war und dann im Takt von 115200 Baud blockierte. Jetzt ein eigener,
/// zeilengepufferter Strom: eine ganze Zeile je Aufruf.
fn stdout_umleiten() {
    unsafe extern "C" fn schreiben(_k: *mut core::ffi::c_void, buf: *const core::ffi::c_char, n: core::ffi::c_int) -> core::ffi::c_int {
        if n > 0 {
            // SAFETY: `buf` gilt für `n` Bytes (newlib).
            ausgeben(unsafe { core::slice::from_raw_parts(buf.cast::<u8>(), n as usize) });
        }
        n
    }
    // SAFETY: einmal beim Start, bevor weitere Tasks entstehen (sie erben
    // stdout von der globalen Reentrant-Struktur).
    unsafe {
        let f = sys::funopen(core::ptr::null(), None, Some(schreiben), None, None);
        if f.is_null() {
            log::error!("stdout: funopen fehlgeschlagen – C-Ausgabe blockiert weiter");
            return;
        }
        sys::setvbuf(f, core::ptr::null_mut(), sys::_IOLBF as _, 256);
        let r = sys::__getreent();
        (*r)._stdout = f;
        (*r)._stderr = f;
        (*sys::_global_impure_ptr)._stdout = f;
        (*sys::_global_impure_ptr)._stderr = f;
    }
}

/// Logausgabe kurz aussetzen (Bildschirmfoto über dieselbe Leitung).
/// Was in dieser Zeit ausgegeben wird, kommt in [`NACHHOLEN`] und nach dem
/// Foto hinaus ([`log_laut`]) – vorher ging es verloren (1.0.7: App-Store
/// „installiert und geprüft“ fehlte im Log).
pub static LOG_STUMM: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
/// Während eines Fotos gepufferte Ausgabe (höchstens [`NACHHOLEN_MAX`]).
static NACHHOLEN: std::sync::Mutex<Vec<u8>> = std::sync::Mutex::new(Vec::new());
const NACHHOLEN_MAX: usize = 16 * 1024;
/// Ausgaben, die nicht mehr in den Puffer passten.
static VERWORFEN: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// Vor dem Foto: Logausgabe in den Puffer. Sperrobjekt und Platz entstehen
/// hier, im Faden des Systems – schriebe zuerst ein Programm, lägen sie in
/// dessen Heap und wären mit seinem Ende weg.
pub fn log_leise() {
    if let Ok(mut v) = NACHHOLEN.lock() {
        v.reserve_exact(NACHHOLEN_MAX);
    }
    LOG_STUMM.store(true, core::sync::atomic::Ordering::Release);
}

/// Bytes auf die Konsole – während eines Fotos in den Puffer.
fn ausgeben(b: &[u8]) {
    use core::sync::atomic::Ordering;
    if LOG_STUMM.load(Ordering::Acquire) {
        if let Ok(mut v) = NACHHOLEN.lock() {
            // erneut prüfen: log_laut setzt den Schalter unter der Sperre zurück
            if LOG_STUMM.load(Ordering::Acquire) {
                if v.len() + b.len() <= v.capacity().min(NACHHOLEN_MAX) {
                    v.extend_from_slice(b);
                } else {
                    VERWORFEN.fetch_add(1, Ordering::Relaxed);
                }
                return;
            }
        }
    }
    // Puffer gültig während des Aufrufs; der Treiber kopiert ihn
    // (UART oder USB je nach Board, crate::serial)
    crate::serial::write(b.as_ptr(), b.len());
}

/// Nach dem Foto: Logausgabe wieder an, gepufferte Zeilen zuerst hinaus.
pub fn log_laut() {
    use core::sync::atomic::Ordering;
    let v = match NACHHOLEN.lock() {
        Ok(mut v) => {
            LOG_STUMM.store(false, Ordering::Release);
            std::mem::take(&mut *v)
        }
        Err(_) => {
            LOG_STUMM.store(false, Ordering::Release);
            Vec::new()
        }
    };
    if !v.is_empty() {
        crate::serial::write(v.as_ptr(), v.len());
    }
    let n = VERWORFEN.swap(0, Ordering::Relaxed);
    if n > 0 {
        log::warn!("{n} Ausgaben während des Bildschirmfotos verworfen (Puffer voll)");
    }
}

/// Zeilen wie der ESP-IDF-Logger: `I (Millisekunden) Ziel: Text`.
struct SerialLog;

impl log::Log for SerialLog {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= log::max_level()
    }

    fn log(&self, r: &log::Record) {
        if !self.enabled(r.metadata()) {
            return;
        }
        use std::fmt::Write;
        let k = match r.level() {
            log::Level::Error => 'E',
            log::Level::Warn => 'W',
            log::Level::Info => 'I',
            log::Level::Debug => 'D',
            log::Level::Trace => 'V',
        };
        let mut z = String::with_capacity(160);
        // SAFETY: reine Abfrage der Laufzeit.
        let ms = unsafe { sys::esp_log_timestamp() };
        let _ = writeln!(z, "{k} ({ms}) {}: {}", r.target(), r.args());
        ausgeben(z.as_bytes());
        // Fehler (auch Panik) sofort hinaus – danach kann ein Neustart folgen.
        if r.level() == log::Level::Error {
            crate::serial::flush();
        }
    }

    fn flush(&self) {}
}

/// Interner RAM, den die Bildpuffer frei lassen (Bytes). Das OS-Programm
/// setzt hier eine Reserve für das WLAN (esp_hosted, lwIP, Ereignis-
/// Aufgaben): Ohne sie nahm die Pipeline je nach Startreihenfolge fast den
/// ganzen internen RAM, und der WLAN-Start blieb hängen (W1).
pub static INTERN_RESERVE: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

/// M2: Bildstreifen dürfen in den internen RAM (false im Desktop-Modus).
pub static PIXEL_INTERN: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(true);

/// Pixelpuffer (u16) für immer, 128-Byte-ausgerichtet (Cache-Zeile, DMA).
/// `internal`: im schnellen internen RAM (nur, wenn danach noch
/// [`INTERN_RESERVE`] frei bleibt), sonst im PSRAM.
pub fn alloc_pixels(n: usize, internal: bool) -> Option<&'static mut [u16]> {
    // M2: im Desktop-Modus keine Bildstreifen im internen RAM (Messung M1:
    // 126 KB, intern nur noch 86 KB frei) – der Desktop zeichnet wenig neu;
    // Spiele starten neu in ihren eigenen Modus und behalten die schnellen
    // internen Streifen
    if internal && !PIXEL_INTERN.load(core::sync::atomic::Ordering::Relaxed) {
        return None;
    }
    if internal {
        let reserve = INTERN_RESERVE.load(core::sync::atomic::Ordering::Relaxed);
        // SAFETY: reine Abfrage.
        let frei = unsafe { sys::heap_caps_get_free_size(sys::MALLOC_CAP_INTERNAL) };
        if reserve > 0 && frei < n * 2 + reserve {
            return None;
        }
    }
    let caps = if internal {
        sys::MALLOC_CAP_INTERNAL | sys::MALLOC_CAP_8BIT | sys::MALLOC_CAP_DMA
    } else {
        sys::MALLOC_CAP_SPIRAM | sys::MALLOC_CAP_8BIT
    };
    // SAFETY: Ergebnis wird auf null geprüft; der Speicher ist genullt und
    // wird nie freigegeben (lebt so lange wie das Programm).
    unsafe {
        let p = sys::heap_caps_aligned_calloc(128, n, 2, caps) as *mut u16;
        (!p.is_null()).then(|| core::slice::from_raw_parts_mut(p, n))
    }
}

/// Chip-Revision (z. B. 300 = v3.0), Kerne, CPU-Takt in MHz, PSRAM in MB.
pub fn chip() -> (u16, u8, u32, usize) {
    let mut info: sys::esp_chip_info_t = zeroed();
    // SAFETY: reine Abfragen.
    unsafe {
        sys::esp_chip_info(&mut info);
        (info.revision, info.cores, sys::esp_rom_get_cpu_ticks_per_us(), sys::esp_psram_get_size() / (1024 * 1024))
    }
}

/// Freier Speicher (intern, PSRAM) in KB – für die Startmeldung.
pub fn free_kb() -> (usize, usize) {
    // SAFETY: reine Abfrage.
    unsafe {
        (
            sys::heap_caps_get_free_size(sys::MALLOC_CAP_INTERNAL) / 1024,
            sys::heap_caps_get_free_size(sys::MALLOC_CAP_SPIRAM) / 1024,
        )
    }
}

/// Zyklenzähler der CPU (RISC-V `cycle`, wie `esp_cpu_get_cycle_count`).
pub fn cycles() -> u32 {
    let c: u32;
    // SAFETY: liest nur den Zählerstand.
    unsafe { core::arch::asm!("csrr {0}, cycle", out(reg) c) };
    c
}

/// Flags für `esp_cache_msync` (in `esp_mm/include/esp_cache.h` von ESP-IDF
/// v5.5.5 als `BIT(n)`-Makros definiert, die bindgen nicht auflöst).
pub const CACHE_MSYNC_UNALIGNED: i32 = 1 << 1;
/// Richtung Cache → Speicher (Zurückschreiben).
pub const CACHE_MSYNC_DIR_C2M: i32 = 1 << 2;
/// Richtung Speicher → Cache (veraltete Zeilen verwerfen).
pub const CACHE_MSYNC_DIR_M2C: i32 = 1 << 3;

/// Neustarts als System-Reset (Guition-Extremtest 6.12.): `esp_restart`
/// setzt auf dem ESP32-P4 nur die CPUs und einzelne Module zurück, nicht den
/// SD-Host. Nach rund 30 solchen Neustarts (Wechsel in/aus Doom und Quake)
/// antwortete die SD-Karte nicht mehr, bis zu einem Chip- oder System-Reset
/// (Neustart-Dauertest: 1 Ausfall in 30, mit System-Reset geheilt). Dieser
/// Shutdown-Handler wird als erster eingetragen und läuft daher als letzter
/// (ESP-IDF ruft sie in umgekehrter Reihenfolge): WLAN und die anderen
/// Handler sind dann schon beendet, statt des CPU-Resets folgt ein
/// System-Reset (Grund bleibt `ESP_RST_SW`).
pub fn neustart_als_system_reset() {
    unsafe extern "C" fn system_reset() {
        // SAFETY: ROM-Funktion, kehrt nicht zurück.
        unsafe { sys::esp_rom_software_reset_system() };
    }
    // SAFETY: Funktionszeiger lebt für immer.
    let r = unsafe { sys::esp_register_shutdown_handler(Some(system_reset)) };
    if r != 0 {
        log::error!("Shutdown-Handler (System-Reset): Fehler {r}");
    }
}
