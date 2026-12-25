//! Z47 (d): Bus zum SX1262 an der Stiftleiste (Waveshare). SPI Modus 0 per
//! GPIO (höchstens 255 Bytes pro Paket, einige hundert kHz genügen), dazu
//! BUSY, DIO1, NRESET und der RF-Schalter. Die Pins werden erst in
//! [`Bus::oeffnen`] eingerichtet und in [`Bus::schliessen`] zurückgesetzt –
//! ohne Meshtastic-App bleibt die Stiftleiste unberührt.

use crate::board::LoraPins;
use crate::hw;
use desktop::sx1262::Bus;
use esp_idf_svc::sys;

pub struct Stiftleiste {
    p: LoraPins,
    offen: bool,
}

impl Stiftleiste {
    pub fn neu(p: LoraPins) -> Self {
        Stiftleiste { p, offen: false }
    }

    fn eingang_pulldown(pins: &[i32]) -> bool {
        let mut cfg: sys::gpio_config_t = hw::zeroed();
        cfg.pin_bit_mask = pins.iter().fold(0u64, |m, &p| m | (1u64 << p));
        cfg.mode = sys::gpio_mode_t_GPIO_MODE_INPUT;
        // ohne Modul feste Pegel: MISO 0 → Status falsch → „kein Modul“
        cfg.pull_down_en = sys::gpio_pulldown_t_GPIO_PULLDOWN_ENABLE;
        // SAFETY: gültige Konfiguration, Pins der Stiftleiste.
        unsafe { sys::gpio_config(&cfg) == sys::ESP_OK }
    }

    fn lies(pin: i32) -> bool {
        // SAFETY: reines Lesen eines Eingangs.
        unsafe { sys::gpio_get_level(pin) != 0 }
    }
}

impl Bus for Stiftleiste {
    fn oeffnen(&mut self) -> bool {
        if self.offen {
            return true;
        }
        let p = self.p;
        let ok = Self::eingang_pulldown(&[p.miso, p.busy, p.dio1])
            && hw::output(p.nss, true).is_ok()
            && hw::output(p.sck, false).is_ok()
            && hw::output(p.mosi, false).is_ok()
            && hw::output(p.nreset, true).is_ok()
            && hw::output(p.rf, true).is_ok();
        log::info!("LoRa: Stiftleiste {}", if ok { "eingerichtet" } else { "Fehler" });
        self.offen = ok;
        ok
    }

    fn schliessen(&mut self) {
        let p = self.p;
        for pin in [p.nss, p.miso, p.sck, p.mosi, p.busy, p.dio1, p.nreset, p.rf] {
            // SAFETY: setzt den Pin auf den Grundzustand (Eingang).
            unsafe { sys::gpio_reset_pin(pin) };
        }
        self.offen = false;
        log::info!("LoRa: Stiftleiste freigegeben");
    }

    fn uebertragen(&mut self, daten: &mut [u8]) {
        let p = self.p;
        hw::set(p.nss, false);
        for b in daten.iter_mut() {
            let mut ein = 0u8;
            for i in (0..8).rev() {
                hw::set(p.mosi, *b >> i & 1 != 0);
                hw::set(p.sck, true);
                ein = ein << 1 | u8::from(Self::lies(p.miso));
                hw::set(p.sck, false);
            }
            *b = ein;
        }
        hw::set(p.nss, true);
        // BUSY steigt erst bis 600 ns nach NSS hoch: mindestens 1 µs warten,
        // sonst sieht der nächste Befehl BUSY noch tief (Review Z47)
        let t = hw::now_us();
        while hw::now_us() - t < 2 {}
    }

    fn busy(&mut self) -> bool {
        Self::lies(self.p.busy)
    }

    fn dio1(&mut self) -> bool {
        Self::lies(self.p.dio1)
    }

    fn reset(&mut self, aktiv: bool) {
        hw::set(self.p.nreset, !aktiv);
    }

    fn warten_ms(&mut self, ms: u32) {
        hw::delay_ms(u64::from(ms));
    }
}
