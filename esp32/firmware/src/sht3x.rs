//! SHT3x at its default I²C address. The LCD-X reports readings to its weather
//! view; the other boards publish them to the shared desktop sensor state.

use crate::board::I2C_HZ;
use crate::hw;
use crate::i2c::{Bus, Device};
use esp_idf_svc::sys::{self, EspError, esp};
use pudding_core::sht3x::{Measurement, decode};

const ADDRESS: u8 = 0x44;

struct Sensor {
    bus: sys::i2c_master_bus_handle_t,
    device: Device,
}

// SAFETY: The bus lives for the program's lifetime; ESP-IDF serializes master
// probe, transmit and receive operations, and only this thread owns the device.
unsafe impl Send for Sensor {}

impl Sensor {
    fn measure(&self) -> Result<Option<Measurement>, String> {
        // SAFETY: The bus remains valid and is shared through ESP-IDF's bus lock.
        match esp!(unsafe { sys::i2c_master_probe(self.bus, ADDRESS as u16, 30) }) {
            Ok(()) => {}
            Err(e) if e.code() == sys::ESP_ERR_NOT_FOUND as i32 => return Ok(None),
            Err(e) => return Err(format!("probe: {e}")),
        }
        self.device.try_write(&[0x24, 0x00]).map_err(|e| format!("start: {e}"))?;
        hw::delay_ms(20);
        let mut data = [0u8; 6];
        self.device.read(&mut data).map_err(|e| format!("read: {e}"))?;
        decode(data).map(Some).ok_or_else(|| "CRC mismatch".to_string())
    }
}

/// Start the LCD-X weather sensor, retrying probes so a disconnected sensor
/// can be noticed later and clearing stale readings on disconnect.
pub fn start(bus: &Bus, update: impl Fn(Option<Measurement>) + Send + 'static) -> Result<(), EspError> {
    let sensor = Sensor { bus: bus.handle(), device: bus.device(ADDRESS, I2C_HZ)? };
    hw::spawn_pinned(c"sht3x", 0, 5, 4096, move || {
        let mut state = String::new();
        loop {
            match sensor.measure() {
                Ok(Some(reading)) => {
                    if state != "connected" {
                        log::info!("SHT3x found at 0x{ADDRESS:02x}");
                        state = "connected".into();
                    }
                    update(Some(reading));
                }
                result => {
                    update(None);
                    match result {
                        Ok(None) if state != "not connected" => {
                            log::info!("SHT3x not connected");
                            state = "not connected".into();
                        }
                        Err(e) if e != state => {
                            log::warn!("SHT3x: {e}");
                            state = e;
                        }
                        _ => {}
                    }
                }
            }
            hw::delay_ms(5000);
        }
    });
    Ok(())
}

const MEASURING: [u8; 2] = [0x24, 0x00];
const PERIOD_MS: u64 = 5000;
const FAILURE_LIMIT: u32 = 3;

struct DesktopSensor(Device);

// SAFETY: ESP-IDF serializes bus transfers; this device is owned by the task.
unsafe impl Send for DesktopSensor {}

impl DesktopSensor {
    fn try_write(&self, data: &[u8]) -> Result<(), EspError> {
        self.0.try_write(data)
    }

    fn read(&self, data: &mut [u8]) -> Result<(), EspError> {
        self.0.read(data)
    }
}

/// Start the shared desktop sensor on the boards whose weather view uses it.
/// LCD-X starts its own callback-based sensor through `start`.
pub fn starten(bus: &Bus) {
    if cfg!(feature = "waveshare-lcd-x") || !bus.probe(ADDRESS) {
        return;
    }
    let sensor = match bus.device(ADDRESS, I2C_HZ) {
        Ok(device) => DesktopSensor(device),
        Err(e) => return log::warn!("SHT3x: {e}"),
    };
    log::info!("SHT3x found at 0x{ADDRESS:02x}");
    hw::spawn_pinned_psram(c"sht3x", 0, 5, 4096, move || {
        let mut failures = 0;
        loop {
            let mut data = [0u8; 6];
            let read_ok = sensor.try_write(&MEASURING).is_ok() && {
                hw::delay_ms(20);
                sensor.read(&mut data).is_ok()
            };
            match desktop::fuehler::entschluesseln(data).filter(|_| read_ok) {
                Some(measurement) => {
                    failures = 0;
                    desktop::fuehler::setzen(Some(measurement));
                }
                None => {
                    failures += 1;
                    if failures == FAILURE_LIMIT {
                        log::warn!("SHT3x no longer responding");
                        desktop::fuehler::setzen(None);
                    }
                }
            }
            hw::delay_ms(PERIOD_MS);
        }
    });
}
