//! Pinbelegung des Waveshare ESP32-P4-WIFI6-Touch-LCD-5 – nur Werte aus der
//! Dokumentation des Herstellers:
//!
//! * Waveshare-Wiki, Tabelle der 40-Pin-Leiste
//!   (<https://docs.waveshare.com/ESP32-P4-WIFI6-Touch-LCD-5>)
//! * Waveshare-Repository `ESP32-P4-WIFI6-Touch-LCD-5`, `docs/IO.md`
//! * Board-Support-Paket `waveshare/esp32_p4_wifi6_touch_lcd_5` 1.0.4
//!   (`include/bsp/*.h`) und Panel-Treiber `waveshare/esp_lcd_hx8394` 2.1
//! * ADC-Kanäle: ESP-IDF `soc/esp32p4/include/soc/adc_channel.h`
//!
//! | Funktion                 | GPIO / Wert                                   |
//! |--------------------------|-----------------------------------------------|
//! | I²C SDA / SCL            | 7 / 8 (Touch GT911, Codec ES8311, ES7210)      |
//! | I²S MCLK / BCLK / LRCK   | 13 / 12 / 10                                  |
//! | I²S DOUT (zum Codec)     | 9                                             |
//! | Verstärker (PA)          | 53 (high = an)                                |
//! | LCD Reset                | 27 (im BSP: `reset_active_high = 1`)          |
//! | LCD Hintergrundlicht     | 26 (PWM 5 kHz, 10 Bit)                        |
//! | MIPI-DSI                 | 2 Lanes à 700 Mbit/s, PHY-Spannung LDO 3 2,5 V |
//! | Touch Reset / Interrupt  | im BSP nicht benutzt (Schaltplan laut `IO.md`: 23 / 2, Interrupt nur über einen optionalen Widerstand) |
//!
//! ## 40-Pin-Leiste (Auszug aus der Waveshare-Tabelle)
//!
//! Die Leiste ist **nicht** wie beim Raspberry Pi belegt (Pin 1 = 5 V,
//! Pin 2 = 3V3). Wo Pin 1 sitzt, sagt die Tabelle nicht – laut Waveshare vor
//! dem Verdrahten am Platinenaufdruck prüfen.
//!
//! | Leisten-Pin | Signal | hier benutzt für |
//! |-------------|--------|------------------|
//! | 13          | GND    | Akkuanzeige (GND) |
//! | 15          | GPIO21 | frei (früher Vorschlag für einen eigenen Akku-Teiler) |
//! | 30          | GPIO35 | BOOT? (nur Anzeige in `hwtest`) |
//! | 32          | GPIO49 | Knopf Vorne      |
//! | 33          | GND    | Knöpfe (GND)     |
//! | 34          | GPIO50 | Knopf Hinten     |
//! | 36          | GPIO51 | Knopf Links      |
//! | 38          | GPIO52 | Knopf Rechts     |
//! | 39          | GPIO48 | Knopf Springen   |
//! | 40          | GND    | Knöpfe (GND)     |
//!
//! **Knöpfe:** optional, standardmässig aus ([`BUTTONS_ENABLED`]). Die Konsole
//! ist komplett per Touch bedienbar. Die fünf Knöpfe liegen auf
//! **GPIO 48, 49, 50, 51, 52** (je zwischen Pin und GND, interner Pull-up).
//! Gemieden: 34–38 (Boot-Strapping des ESP32-P4), 24/25 (USB), 2 (evtl.
//! Touch-Interrupt), 7/8 (I²C), 21 (Akkuanzeige).
//!
//! **BOOT-Knopf:** Die Waveshare-Unterlagen nennen seinen GPIO nicht. Er ist
//! daher **nicht** belegt (Pause per Touch oben links). `hwtest` zeigt den
//! Pegel von GPIO 35 (Boot-Strapping-Pin des ESP32-P4): Wechselt er beim
//! Drücken von BOOT, kann [`BTN_MENU`] auf `Some(35)` gesetzt werden.
//!
//! **Akku (Z48, 20.12.):** Laut Schaltplan (`hardware/schematic/…pdf` im
//! Waveshare-Repo) misst die Platine die Akkuspannung selbst: Netz `BAT`
//! (Akku direkt, MX1.25-Buchse J2; Ladechip ETA6098) → R12 200 kΩ →
//! `BAT_ADC` = **GPIO 20** → R15 100 kΩ → GND, 100 nF parallel; immer
//! angeschlossen (~14 µA). Faktor 3,0 (4,2 V → 1,4 V am Pin). Beim Laden
//! liegt die Ladespannung an – die Anzeige steigt dann etwas.

use crate::hw::zeroed;
use esp_idf_svc::sys::{self, EspError, esp};

/// Release repository for updates over Wi-Fi.
pub const UPDATE_REPO: Option<&str> = Some("TheUnkn0wnC0DE/ESP32-OS");
/// Prefix of this board's release files: none (`esp32os.bin`, `doomapp.bin`,
/// `SHA256SUMS`); never takes the `guition-` files.
pub const DATEI_PRAEFIX: &str = "";
/// Screen colour at startup, until the first frame arrives.
pub const BOOT_COLOR: u32 = 0x0E1A2B; // = desktop::shell::START_GRUND (Q2.2, geprüft in main.rs)

/// Touch-Interrupt: laut `IO.md` an GPIO 2, aber nur über einen optionalen
/// Widerstand – ob er bestückt ist, ist nicht dokumentiert. Daher aus; der
/// Treiber fragt dann im Takt [`TOUCH_POLL_MS`] ab. `hwtest` zählt, ob GPIO 2
/// beim Berühren wechselt; nur dann hier `Some(2)` eintragen.
pub const TOUCH_INT: Option<i32> = None;
/// Wird von `hwtest` beobachtet (siehe [`TOUCH_INT`]).
pub const TOUCH_INT_CANDIDATE: i32 = 2;

/// Amplifier enable (high = on).
pub const PA_EN: i32 = 53;

/// Display: HX8394, 720×1280 hochkant, MIPI-DSI.
pub const LCD_W: usize = 720;
pub const LCD_H: usize = 1280;
pub const LCD_RST: i32 = 27;
pub const LCD_BACKLIGHT: i32 = 26;
pub const DSI_LANE_MBPS: u32 = 700;
/// Zeitverhalten aus Waveshares Eintrag für dieses Panel im Linux-Kernel
/// (`waveshare,5.0-dsi-touch-a` in panel-himax-hx8394.c, dieselbe
/// Startfolge): 70 MHz bei (720+40+20+20) × (1280+30+10+4) = 800 × 1324
/// Takten → 11,43 µs je Zeile, 66,1 Bilder pro Sekunde. (Waveshares Vorgabe
/// für den ESP32-P4, „30HZ_DPI_CONFIG“, liess nur 55 zu.) Der ESP32-P4 kann
/// 480 MHz / 7 = 68,57 MHz (komponenten/esp32os/dsi_takt.c); mit 784 statt
/// 800 Takten je Zeile bleiben Zeilenzeit und Bildrate dieselben.
pub const DPI_CLOCK_MHZ: f32 = 480.0 / 7.0;
pub const DPI_PLL_TEILER: Option<u32> = Some(7);
/// Für Spiele, die jeden Bildwechsel treffen sollen: 480 MHz / 8 = 60 MHz bei
/// 824 Takten je Zeile → 55,0 Hz, wie mit Waveshares Vorgabe bis 1.3. Allein
/// das Vergrössern der Szene auf 720×1280 Punkte braucht 13 bis 14 ms, ein
/// ganzes Bild 15 bis 17,6; bei 66 Hz (15,1 ms) blieben nur 33 Bilder/s, bei
/// 57,8 Hz fiel das Spiel im Vorspann und in vollen Szenen darauf zurück
/// (K366). Doom fehlten mit 66 Hz 15 von 3626 Bildern, so keines.
pub const DPI_SPIEL: Option<(u32, u32)> = Some((8, 64));
pub const HSYNC_PULSE: u32 = 20;
pub const HSYNC_BACK: u32 = 20;
pub const HSYNC_FRONT: u32 = 24;
pub const VSYNC_PULSE: u32 = 10;
pub const VSYNC_BACK: u32 = 4;
pub const VSYNC_FRONT: u32 = 30;

/// Startfolge des Panels: dieselben Befehle wie die Vorgabe des Treibers,
/// aber mit kürzeren Pausen. Er wartet nach „Sleep Out“ (0x11) 200 und nach
/// „Display On“ (0x29) 80 ms; im Beispiel seiner Anleitung stehen 120 und
/// 20, der Linux-Treiber des HX8394 wartet 120 und danach gar nicht.
struct Startfolge([sys::hx8394_lcd_init_cmd_t; 21]);
// SAFETY: Die Zeiger zeigen auf Konstanten, geschrieben wird nie.
unsafe impl Sync for Startfolge {}

const fn befehl(cmd: i32, daten: &'static [u8], pause_ms: u32) -> sys::hx8394_lcd_init_cmd_t {
    sys::hx8394_lcd_init_cmd_t { cmd, data: daten.as_ptr().cast(), data_bytes: daten.len(), delay_ms: pause_ms }
}

#[rustfmt::skip]
static STARTFOLGE: Startfolge = Startfolge([
    befehl(0xB9, &[0xFF, 0x83, 0x94], 0),
    befehl(0xB1, &[0x48, 0x0A, 0x6A, 0x09, 0x33, 0x54, 0x71, 0x71, 0x2E, 0x45], 0),
    befehl(0xBA, &[0x61, 0x03, 0x68, 0x6B, 0xB2, 0xC0], 0),
    befehl(0xB2, &[0x00, 0x80, 0x64, 0x0C, 0x06, 0x2F], 0),
    befehl(0xB4, &[0x1C, 0x78, 0x1C, 0x78, 0x1C, 0x78, 0x01, 0x0C, 0x86, 0x75, 0x00, 0x3F, 0x1C, 0x78, 0x1C, 0x78, 0x1C, 0x78, 0x01, 0x0C, 0x86], 0),
    befehl(0xD3, &[0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x08, 0x08, 0x32, 0x10, 0x05, 0x00, 0x05, 0x32, 0x13, 0xC1, 0x00, 0x01, 0x32, 0x10, 0x08, 0x00, 0x00, 0x37, 0x03, 0x07, 0x07, 0x37, 0x05, 0x05, 0x37, 0x0C, 0x40], 0),
    befehl(0xD5, &[0x18, 0x18, 0x18, 0x18, 0x22, 0x23, 0x20, 0x21, 0x04, 0x05, 0x06, 0x07, 0x00, 0x01, 0x02, 0x03, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x19, 0x19, 0x19, 0x19], 0),
    befehl(0xD6, &[0x18, 0x18, 0x19, 0x19, 0x21, 0x20, 0x23, 0x22, 0x03, 0x02, 0x01, 0x00, 0x07, 0x06, 0x05, 0x04, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x19, 0x19, 0x18, 0x18], 0),
    befehl(0xE0, &[0x07, 0x08, 0x09, 0x0D, 0x10, 0x14, 0x16, 0x13, 0x24, 0x36, 0x48, 0x4A, 0x58, 0x6F, 0x76, 0x80, 0x97, 0xA5, 0xA8, 0xB5, 0xC6, 0x62, 0x63, 0x68, 0x6F, 0x72, 0x78, 0x7F, 0x7F, 0x00, 0x02, 0x08, 0x0D, 0x0C, 0x0E, 0x0F, 0x10, 0x24, 0x36, 0x48, 0x4A, 0x58, 0x6F, 0x78, 0x82, 0x99, 0xA4, 0xA0, 0xB1, 0xC0, 0x5E, 0x5E, 0x64, 0x6B, 0x6C, 0x73, 0x7F, 0x7F], 0),
    befehl(0xCC, &[0x0B], 0),
    befehl(0xC0, &[0x1F, 0x73], 0),
    befehl(0xB6, &[0x6B, 0x6B], 0),
    befehl(0xD4, &[0x02], 0),
    befehl(0xBD, &[0x01], 0),
    befehl(0xB1, &[0x00], 0),
    befehl(0xBD, &[0x00], 0),
    befehl(0xBF, &[0x40, 0x81, 0x50, 0x00, 0x1A, 0xFC, 0x01], 0),
    befehl(0x3A, &[0x50], 0),
    befehl(0x11, &[], 120),
    befehl(0xB2, &[0x00, 0x80, 0x64, 0x0C, 0x06, 0x2F, 0x00, 0x00, 0x00, 0x00, 0xC0, 0x18], 0),
    befehl(0x29, &[], 20),
]);

/// Waveshare's HX8394 driver (sends the init sequence).
///
/// # Safety
/// `bus` and `io` belong to the DSI bus; `dpi` lives until the call returns.
pub unsafe fn create_panel(
    bus: sys::esp_lcd_dsi_bus_handle_t,
    io: sys::esp_lcd_panel_io_handle_t,
    dpi: &sys::esp_lcd_dpi_panel_config_t,
) -> Result<sys::esp_lcd_panel_handle_t, EspError> {
    let mut vendor: sys::hx8394_vendor_config_t = zeroed();
    vendor.mipi_config.dsi_bus = bus;
    vendor.mipi_config.dpi_config = dpi;
    vendor.mipi_config.lane_num = super::DSI_LANES;
    // (der Treiber merkt sich den Zeiger bis zum Start des Panels)
    vendor.init_cmds = STARTFOLGE.0.as_ptr();
    vendor.init_cmds_size = STARTFOLGE.0.len() as u16;
    let mut dev: sys::esp_lcd_panel_dev_config_t = zeroed();
    dev.reset_gpio_num = LCD_RST;
    dev.bits_per_pixel = 16;
    dev.flags.set_reset_active_high(1);
    dev.vendor_config = (&mut vendor as *mut sys::hx8394_vendor_config_t).cast();
    let mut panel = core::ptr::null_mut();
    // SAFETY: see above; the configurations live during the call.
    esp!(unsafe { sys::esp_lcd_new_panel_hx8394(io, &dev, &mut panel) })?;
    Ok(panel)
}

/// Akkuanzeige (Z48): Akku an GPIO 20 über den Teiler 200 kΩ / 100 kΩ der
/// Platine (siehe oben).
/// Z47: LoRa an der Stiftleiste J3 (docs/development/LORA.md): NSS 28
/// (Pin 16), MISO 29 (20), SCK 30 (22), MOSI 31 (24), BUSY 3 (12), DIO1 4
/// (14), NRESET 5 (11), RF-Schalter 22 (17).
pub const LORA: Option<super::LoraPins> = Some(super::LoraPins { nss: 28, miso: 29, sck: 30, mosi: 31, busy: 3, dio1: 4, nreset: 5, rf: 22 });

pub const BATTERY: Option<super::BatterySense> = Some(super::BatterySense { gpio: 20, divider: 3.0 });
