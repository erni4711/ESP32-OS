//! Hardware layer for the supported boards (see [`board`]), shared by the game
//! (`src/main.rs`) and the test program (`src/bin/hwtest.rs`). Drivers come
//! from ESP-IDF (through `esp-idf-svc`).

pub mod absturz;
pub mod audio;
pub mod battery;
pub mod board;
pub mod codec;
pub mod daten;
pub mod display;
pub mod native_scanout;
pub mod durchsatz;
pub mod seitenliste;
pub mod flash_sperre;
pub mod doom_board;
pub mod foto;
pub mod glas;
pub mod hw;
#[cfg(feature = "hati")]
pub mod hati_admin;
#[cfg(feature = "hati")]
mod hati_ca;
#[cfg(feature = "hati")]
pub mod hati_websocket;
pub mod i2c;
pub mod jpeg;
pub mod kacheln;
pub mod knopfsuche;
pub mod kern_board;
#[cfg(feature = "experimental-hati-layout-12m")]
pub mod ota_push;
pub mod lora;
pub mod serial;
pub mod screenshot_http;
mod hardware_jpeg;
pub mod pipeline;
pub mod ppa_mess;
pub mod sht3x;
pub mod slots;
pub mod speicher;
pub mod speicherwacht;
#[cfg(feature = "quake")]
pub mod quake_board;
pub mod store;
pub mod stromtest;
#[cfg(esp32os_testbilder)]
pub mod testbilder;
pub mod tls;
pub mod touch;
pub mod umzug;
pub mod update;
pub mod werkszustand;
pub mod wlan;

#[cfg(any(
    all(feature = "guition", feature = "waveshare-lcd-x"),
    all(feature = "waveshare-43", any(feature = "guition", feature = "waveshare-lcd-x")),
))]
compile_error!("Select only one board feature");
#[cfg(all(feature = "waveshare-lcd-x", not(esp_idf_bsp_lcd_type_800_1280_10_1_inch)))]
compile_error!("--features waveshare-lcd-x needs sdkconfig.defaults.lcd-x and the LCD-X components");

// The `guition` feature and the ESP-IDF settings must match (console and flash
// size), or the board would stay silent or not boot.
#[cfg(all(feature = "guition", not(esp_idf_esp_console_usb_serial_jtag)))]
compile_error!("--features guition needs sdkconfig.defaults.guition (ESP_IDF_SDKCONFIG_DEFAULTS, see build_flash.sh)");
#[cfg(all(not(feature = "guition"), esp_idf_esp_console_usb_serial_jtag))]
compile_error!("sdkconfig.defaults.guition is only for --features guition");

use board::*;
use esp_idf_svc::sys::EspError;
use pudding_core::input::btn;

/// Spielknöpfe (falls [`board::BUTTONS_ENABLED`]) und – falls bestätigt –
/// BOOT als Eingänge mit Pull-up.
pub fn init_buttons() -> Result<(), EspError> {
    if BUTTONS_ENABLED {
        hw::input_pullup(&[BTN_UP, BTN_DOWN, BTN_LEFT, BTN_RIGHT, BTN_JUMP])?;
    }
    if let Some(pin) = BTN_MENU {
        hw::input_pullup(&[pin])?;
    }
    Ok(())
}

/// Gedrückte Knöpfe als Bitmaske aus `pudding_core::input::btn` (0, solange
/// die Knöpfe ausgeschaltet sind).
pub fn read_buttons() -> u8 {
    let pins = [
        (BTN_UP, btn::UP),
        (BTN_DOWN, btn::DOWN),
        (BTN_LEFT, btn::LEFT),
        (BTN_RIGHT, btn::RIGHT),
        (BTN_JUMP, btn::JUMP),
    ];
    let mut b = if BUTTONS_ENABLED {
        pins.into_iter().fold(0, |b, (pin, bit)| if hw::is_low(pin) { b | bit } else { b })
    } else {
        0
    };
    if let Some(pin) = BTN_MENU
        && hw::is_low(pin)
    {
        b |= btn::MENU;
    }
    b
}

/// K284: Die Version im Abbild selbst, gleich nach der Beschreibung von ESP-IDF
/// (dort steht das Board). Daran sieht der App-Store, ob ein Spiel noch von
/// einer älteren Version ist (`esp32os_bild_vorhanden` in update.c).
#[used]
#[unsafe(link_section = ".rodata_custom_desc")]
static FASSUNG: [u8; 16] = {
    let (v, mut f, mut i) = (desktop::shell::VERSION.as_bytes(), *b"OS \0\0\0\0\0\0\0\0\0\0\0\0\0", 0);
    while i < v.len() && i < 12 {
        f[3 + i] = v[i];
        i += 1;
    }
    f
};

/// Welches Abbild läuft: Board, Fassung, Anfang der Prüfsumme (dazu findet
/// sich die ELF-Datei, mit der sich Codeadressen lesen lassen).
pub fn abbild() -> String {
    // SAFETY: wie in `log_chip`
    let (d, fassung) = unsafe { (&*esp_idf_svc::sys::esp_app_get_description(), core::ptr::read_volatile(&FASSUNG)) };
    let k = d.app_elf_sha256;
    // SAFETY: Text mit Null am Ende.
    let board = unsafe { core::ffi::CStr::from_ptr(d.version.as_ptr()) }.to_string_lossy();
    format!("{board}, {}, {:02x}{:02x}{:02x}{:02x}", String::from_utf8_lossy(&fassung).trim_end_matches('\0'), k[0], k[1], k[2], k[3])
}

/// Startmeldung: Abbild, Chip, Takt, Speicher.
pub fn log_chip() {
    // (die Meldungen von ESP-IDF dazu sind beim Start aus)
    // SAFETY: Beschreibung des laufenden Abbilds (statisch, nie null), Texte
    // mit Null am Ende.
    let (d, text) = unsafe { (&*esp_idf_svc::sys::esp_app_get_description(), |t: &[core::ffi::c_char]| core::ffi::CStr::from_ptr(t.as_ptr()).to_string_lossy().into_owned()) };
    let [a, b, c, e] = [d.app_elf_sha256[0], d.app_elf_sha256[1], d.app_elf_sha256[2], d.app_elf_sha256[3]];
    // SAFETY: ein gültiges Feld. (Gelesen, damit der Linker es behält)
    let fassung = unsafe { core::ptr::read_volatile(&FASSUNG) };
    log::info!("ESP32-{}, Abbild {}, übersetzt {} {}, SHA256 {a:02x}{b:02x}{c:02x}{e:02x}, ESP-IDF {}", String::from_utf8_lossy(&fassung).trim_end_matches('\0'), text(&d.version), text(&d.date), text(&d.time), text(&d.idf_ver));
    let (rev, cores, mhz, psram_mb) = hw::chip();
    let (int_kb, psram_kb) = hw::free_kb();
    log::info!(
        "ESP32-P4 Revision v{}.{}, {} Kerne, {} MHz, PSRAM {} MB; frei: {} KB intern, {} KB PSRAM",
        rev / 100,
        rev % 100,
        cores,
        mhz,
        psram_mb,
        int_kb,
        psram_kb
    );
}
