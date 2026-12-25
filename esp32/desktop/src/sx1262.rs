//! Z47 (b): Treiber für den LoRa-Funkchip Semtech SX1262 (Datenblatt
//! Rev. 2.1, Kapitel 13 „Commands Interface“, Kapitel 15 „Known
//! Limitations“).
//!
//! Der Treiber spricht über [`Bus`] mit dem Chip: 4-Draht-SPI (Modus 0),
//! BUSY, DIO1 (Unterbrechung) und NRESET. Am Board meldet die Firmware den
//! Bus der Stiftleiste an ([`bus_setzen`]); am PC hängt dahinter
//! [`nachbildung::Chip`], eine Nachbildung, die jeden Befehl prüft und die
//! Funkstrecke („Äther“) für Tests bereitstellt.
//!
//! Ohne Modul liefert MISO nur 0x00 oder 0xFF; dann stimmt der Zustand nach
//! `SetStandby` nicht und [`Sx1262::starten`] meldet [`Fehler::KeinModul`].

use std::sync::Mutex;

/// Leitungen zum Chip.
pub trait Bus: Send {
    /// Pins und SPI einrichten (erst, wenn ein Programm den Funk braucht).
    fn oeffnen(&mut self) -> bool;
    /// Pins wieder freigeben (Eingänge).
    fn schliessen(&mut self);
    /// NSS tief, `daten` senden und dabei mit den empfangenen Bytes
    /// überschreiben, NSS hoch.
    fn uebertragen(&mut self, daten: &mut [u8]);
    /// BUSY-Leitung hoch (Chip beschäftigt).
    fn busy(&mut self) -> bool;
    /// DIO1 hoch (Unterbrechung anstehend).
    fn dio1(&mut self) -> bool;
    /// NRESET: `true` = Chip im Reset halten.
    fn reset(&mut self, aktiv: bool);
    fn warten_ms(&mut self, ms: u32);
}

static BUS: Mutex<Option<Box<dyn Bus>>> = Mutex::new(None);

/// Bus anmelden (Firmware beim Start, Tests). Der Kasten gehört dem
/// System-Heap und wird nie freigegeben.
pub fn bus_setzen(b: Box<dyn Bus>) {
    kern::kern_abschnitt(|| {
        let alt = BUS.lock().unwrap_or_else(|e| e.into_inner()).replace(b);
        // ein alter Bus (Test) bleibt liegen: nicht im Programm freigeben
        std::mem::forget(alt);
    });
}

/// Die Sperre von [`BUS`] legt ihr Betriebssystem-Objekt beim ersten
/// Sperren an – das muss im System-Heap geschehen, nicht im Heap eines
/// Programms (Boards ohne Stiftleiste rufen [`bus_setzen`] nie auf; Review
/// Z47).
fn sperre_vorbereiten() {
    static BEREIT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if !BEREIT.load(std::sync::atomic::Ordering::Acquire) {
        kern::kern_abschnitt(|| drop(BUS.lock()));
        BEREIT.store(true, std::sync::atomic::Ordering::Release);
    }
}

/// Gibt es überhaupt einen Bus (Board mit vorgesehener Stiftleiste)?
pub fn hat_bus() -> bool {
    sperre_vorbereiten();
    BUS.lock().map(|b| b.is_some()).unwrap_or(false)
}

/// Mit dem Bus arbeiten – geschützt, damit ein Zwangsbeenden nicht mitten
/// in einer Übertragung (Sperre gehalten, NSS tief) zuschlägt.
fn mit_bus<R>(f: impl FnOnce(&mut dyn Bus) -> R) -> Option<R> {
    sperre_vorbereiten();
    kern::geschuetzt(|| {
        let mut g = BUS.lock().unwrap_or_else(|e| e.into_inner());
        g.as_mut().map(|b| f(b.as_mut()))
    })
}

// Befehle (Datenblatt Tabelle 13-1 ff.)
pub const SET_SLEEP: u8 = 0x84;
pub const SET_STANDBY: u8 = 0x80;
pub const SET_TX: u8 = 0x83;
pub const SET_RX: u8 = 0x82;
pub const SET_REGULATOR_MODE: u8 = 0x96;
pub const CALIBRATE: u8 = 0x89;
pub const CALIBRATE_IMAGE: u8 = 0x98;
pub const SET_PA_CONFIG: u8 = 0x95;
pub const WRITE_REGISTER: u8 = 0x0D;
pub const READ_REGISTER: u8 = 0x1D;
pub const WRITE_BUFFER: u8 = 0x0E;
pub const READ_BUFFER: u8 = 0x1E;
pub const SET_DIO_IRQ_PARAMS: u8 = 0x08;
pub const GET_IRQ_STATUS: u8 = 0x12;
pub const CLEAR_IRQ_STATUS: u8 = 0x02;
pub const SET_DIO2_RF_SWITCH: u8 = 0x9D;
pub const SET_DIO3_TCXO: u8 = 0x97;
pub const SET_RF_FREQUENCY: u8 = 0x86;
pub const SET_PACKET_TYPE: u8 = 0x8A;
pub const SET_TX_PARAMS: u8 = 0x8E;
pub const SET_MODULATION_PARAMS: u8 = 0x8B;
pub const SET_PACKET_PARAMS: u8 = 0x8C;
pub const SET_BUFFER_BASE: u8 = 0x8F;
pub const GET_STATUS: u8 = 0xC0;
pub const GET_RX_BUFFER_STATUS: u8 = 0x13;
pub const GET_PACKET_STATUS: u8 = 0x14;
pub const GET_DEVICE_ERRORS: u8 = 0x17;
pub const CLEAR_DEVICE_ERRORS: u8 = 0x07;

// Register
pub const REG_SYNC_MSB: u16 = 0x0740;
pub const REG_IQ: u16 = 0x0736;
pub const REG_TX_CLAMP: u16 = 0x08D8;
pub const REG_OCP: u16 = 0x08E7;
pub const REG_RX_GAIN: u16 = 0x08AC;
pub const REG_TX_MOD: u16 = 0x0889;

// Unterbrechungen
pub const IRQ_TX_DONE: u16 = 1 << 0;
pub const IRQ_RX_DONE: u16 = 1 << 1;
pub const IRQ_PREAMBLE: u16 = 1 << 2;
pub const IRQ_HEADER_VALID: u16 = 1 << 4;
pub const IRQ_HEADER_ERR: u16 = 1 << 5;
pub const IRQ_CRC_ERR: u16 = 1 << 6;
pub const IRQ_TIMEOUT: u16 = 1 << 9;
const IRQ_ALLE: u16 = IRQ_TX_DONE | IRQ_RX_DONE | IRQ_PREAMBLE | IRQ_HEADER_VALID | IRQ_HEADER_ERR | IRQ_CRC_ERR | IRQ_TIMEOUT;

/// Chip-Modus im Statusbyte (Bits 6:4).
pub const MODUS_STBY_RC: u8 = 2;

/// Funkeinstellungen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Einstellung {
    pub frequenz_hz: u32,
    pub sf: u8,
    /// Bandbreite in Hz (7 800 … 500 000).
    pub bandbreite_hz: u32,
    /// Coderate 4/5 … 4/8 als 5 … 8.
    pub coderate: u8,
    pub praeambel: u16,
    pub sync: u8,
    pub leistung_dbm: i8,
    /// TCXO über DIO3 (mV, 0 = Quarz ohne TCXO).
    pub tcxo_mv: u16,
    pub dio2_rf_schalter: bool,
}

/// Bandbreite → Code für SetModulationParams.
pub fn bw_code(hz: u32) -> Option<u8> {
    Some(match hz {
        7_800 => 0x00,
        10_400 => 0x08,
        15_600 => 0x01,
        20_800 => 0x09,
        31_250 => 0x02,
        41_700 => 0x0A,
        62_500 => 0x03,
        125_000 => 0x04,
        250_000 => 0x05,
        500_000 => 0x06,
        _ => return None,
    })
}

/// Frequenzregister: f · 2^25 / 32 MHz.
pub fn frequenz_wort(hz: u32) -> u32 {
    ((u64::from(hz) << 25) / 32_000_000) as u32
}

/// Sync-Wort 0xXY → Register 0x0740/0x0741 = 0xX4, 0xY4 (wie Semtech
/// und RadioLib: 0x12 → 0x1424, 0x34 → 0x3444).
pub fn sync_register(s: u8) -> [u8; 2] {
    [(s & 0xF0) | 0x04, (s << 4) | 0x04]
}

/// Symboldauer in Mikrosekunden.
pub fn symbol_us(e: &Einstellung) -> u32 {
    ((1u64 << e.sf) * 1_000_000 / u64::from(e.bandbreite_hz)) as u32
}

/// „Low Data Rate Optimize“: Pflicht ab 16,38 ms Symboldauer.
pub fn ldro(e: &Einstellung) -> bool {
    symbol_us(e) >= 16_380
}

/// Sendezeit eines Pakets in Mikrosekunden (Semtech AN1200.13; expliziter
/// Kopf, CRC an).
pub fn sendezeit_us(e: &Einstellung, laenge: usize) -> u32 {
    let ts = u64::from(symbol_us(e));
    let sf = i64::from(e.sf);
    let de = i64::from(ldro(e));
    let zaehler = 8 * laenge as i64 - 4 * sf + 28 + 16;
    let nenner = 4 * (sf - 2 * de);
    let bloecke = if zaehler > 0 { (zaehler + nenner - 1) / nenner } else { 0 };
    let nutz = 8 + bloecke * i64::from(e.coderate);
    let praeambel_x4 = 4 * u64::from(e.praeambel) + 17; // (n + 4,25) · 4
    (praeambel_x4 * ts / 4 + nutz as u64 * ts) as u32
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Fehler {
    /// Kein Bus angemeldet (Board ohne Stiftleiste für LoRa).
    KeinBus,
    /// Chip antwortet nicht (kein Modul angesteckt).
    KeinModul,
    /// BUSY bleibt hoch.
    Haengt,
}

#[derive(Debug, PartialEq, Clone)]
pub enum Ereignis {
    Empfangen { daten: Vec<u8>, rssi: i16, snr: f32 },
    Gesendet,
    /// Paket mit falscher Prüfsumme oder kaputtem Kopf.
    Kaputt,
}

pub struct Sx1262 {
    pub e: Einstellung,
    /// Ein Paket kommt gerade herein (Präambel erkannt): nicht senden.
    empfang_seit: Option<std::time::Instant>,
    sendet: bool,
}

fn warten_frei(b: &mut dyn Bus) -> Result<(), Fehler> {
    for i in 0..200 {
        if !b.busy() {
            return Ok(());
        }
        if i > 20 {
            b.warten_ms(1);
        }
    }
    Err(Fehler::Haengt)
}

fn befehl(b: &mut dyn Bus, daten: &mut [u8]) -> Result<(), Fehler> {
    warten_frei(b)?;
    b.uebertragen(daten);
    Ok(())
}

fn register_schreiben(b: &mut dyn Bus, adr: u16, werte: &[u8]) -> Result<(), Fehler> {
    let mut d = vec![WRITE_REGISTER, (adr >> 8) as u8, adr as u8];
    d.extend_from_slice(werte);
    befehl(b, &mut d)
}

fn register_lesen(b: &mut dyn Bus, adr: u16) -> Result<u8, Fehler> {
    let mut d = [READ_REGISTER, (adr >> 8) as u8, adr as u8, 0, 0];
    befehl(b, &mut d)?;
    Ok(d[4])
}

fn status(b: &mut dyn Bus) -> Result<u8, Fehler> {
    let mut d = [GET_STATUS, 0];
    befehl(b, &mut d)?;
    Ok(d[1])
}

fn irq_lesen(b: &mut dyn Bus) -> Result<u16, Fehler> {
    let mut d = [GET_IRQ_STATUS, 0, 0, 0];
    befehl(b, &mut d)?;
    Ok(u16::from_be_bytes([d[2], d[3]]))
}

fn irq_loeschen(b: &mut dyn Bus, maske: u16) -> Result<(), Fehler> {
    befehl(b, &mut [CLEAR_IRQ_STATUS, (maske >> 8) as u8, maske as u8])
}

fn paket_parameter(b: &mut dyn Bus, e: &Einstellung, laenge: u8) -> Result<(), Fehler> {
    // Präambel, expliziter Kopf, Länge, CRC an, IQ normal
    befehl(b, &mut [SET_PACKET_PARAMS, (e.praeambel >> 8) as u8, e.praeambel as u8, 0x00, laenge, 0x01, 0x00])
}

fn empfang_starten(b: &mut dyn Bus, e: &Einstellung) -> Result<(), Fehler> {
    paket_parameter(b, e, 0xFF)?;
    irq_loeschen(b, 0xFFFF)?;
    // dauernd empfangen
    befehl(b, &mut [SET_RX, 0xFF, 0xFF, 0xFF])
}

impl Sx1262 {
    /// Bus öffnen, Chip zurücksetzen, prüfen und für `e` einrichten; danach
    /// empfängt er dauernd.
    pub fn starten(e: Einstellung) -> Result<Sx1262, Fehler> {
        let bw = bw_code(e.bandbreite_hz).ok_or(Fehler::KeinModul)?;
        mit_bus(|b| -> Result<(), Fehler> {
            if !b.oeffnen() {
                return Err(Fehler::KeinBus);
            }
            b.reset(true);
            b.warten_ms(2);
            b.reset(false);
            b.warten_ms(10);
            warten_frei(b).map_err(|_| Fehler::KeinModul)?;
            befehl(b, &mut [SET_STANDBY, 0x00])?;
            // ohne Chip: MISO liefert 0x00/0xFF, Modus stimmt nicht
            let s = status(b)?;
            if (s >> 4) & 7 != MODUS_STBY_RC {
                return Err(Fehler::KeinModul);
            }
            if e.tcxo_mv > 0 {
                // 1,6 … 3,3 V: Code 0 … 7; Anlaufzeit 5 ms (Einheit 15,625 µs)
                let code = match e.tcxo_mv {
                    ..=1650 => 0,
                    ..=1750 => 1,
                    ..=1900 => 2,
                    ..=2300 => 3,
                    ..=2500 => 4,
                    ..=2800 => 5,
                    ..=3100 => 6,
                    _ => 7,
                };
                befehl(b, &mut [SET_DIO3_TCXO, code, 0x00, 0x01, 0x40])?;
                befehl(b, &mut [CALIBRATE, 0x7F])?;
                b.warten_ms(5);
                warten_frei(b)?;
                // XOSC-Startfehler vor dem TCXO-Anlauf löschen
                befehl(b, &mut [CLEAR_DEVICE_ERRORS, 0, 0])?;
            }
            befehl(b, &mut [SET_REGULATOR_MODE, 0x01])?; // DC-DC
            if e.dio2_rf_schalter {
                befehl(b, &mut [SET_DIO2_RF_SWITCH, 0x01])?;
            }
            befehl(b, &mut [SET_PACKET_TYPE, 0x01])?; // LoRa
            let f = frequenz_wort(e.frequenz_hz).to_be_bytes();
            befehl(b, &mut [SET_RF_FREQUENCY, f[0], f[1], f[2], f[3]])?;
            // Bildfrequenz kalibrieren (Tabelle 9-2)
            let (k1, k2) = match e.frequenz_hz / 1_000_000 {
                430..=440 => (0x6B, 0x6F),
                470..=510 => (0x75, 0x81),
                779..=787 => (0xC1, 0xC5),
                863..=870 => (0xD7, 0xDB),
                _ => (0xE1, 0xE9),
            };
            befehl(b, &mut [CALIBRATE_IMAGE, k1, k2])?;
            // SX1262, bis +22 dBm (Tabelle 13-21)
            befehl(b, &mut [SET_PA_CONFIG, 0x04, 0x07, 0x00, 0x01])?;
            let p = e.leistung_dbm.clamp(-9, 22) as u8;
            befehl(b, &mut [SET_TX_PARAMS, p, 0x04])?; // Rampe 200 µs
            register_schreiben(b, REG_OCP, &[0x38])?; // 140 mA
            // Kapitel 15.2: bessere Fehlanpassung der Antenne aushalten
            let klemme = register_lesen(b, REG_TX_CLAMP)?;
            register_schreiben(b, REG_TX_CLAMP, &[klemme | 0x1E])?;
            befehl(b, &mut [SET_MODULATION_PARAMS, e.sf, bw, e.coderate - 4, u8::from(ldro(&e))])?;
            paket_parameter(b, &e, 0xFF)?;
            // Kapitel 15.4: IQ normal → Bit 2 setzen
            let iq = register_lesen(b, REG_IQ)?;
            register_schreiben(b, REG_IQ, &[iq | 0x04])?;
            register_schreiben(b, REG_SYNC_MSB, &sync_register(e.sync))?;
            befehl(b, &mut [SET_BUFFER_BASE, 0x00, 0x00])?;
            let m = IRQ_ALLE.to_be_bytes();
            befehl(b, &mut [SET_DIO_IRQ_PARAMS, m[0], m[1], m[0], m[1], 0, 0, 0, 0])?;
            register_schreiben(b, REG_RX_GAIN, &[0x96])?; // höhere Empfindlichkeit
            empfang_starten(b, &e)
        })
        .ok_or(Fehler::KeinBus)?
        .inspect_err(|_| {
            mit_bus(|b| b.schliessen());
        })?;
        Ok(Sx1262 { e, empfang_seit: None, sendet: false })
    }

    /// Kommt gerade ein Paket herein (oder wird gesendet)? Dann nicht senden.
    pub fn belegt(&self) -> bool {
        self.sendet || self.empfang_seit.is_some_and(|t| t.elapsed().as_millis() < 3000)
    }

    /// Paket senden (höchstens 255 Bytes). [`Ereignis::Gesendet`] kommt
    /// über [`Self::abfragen`].
    pub fn senden(&mut self, daten: &[u8]) -> Result<(), Fehler> {
        let e = self.e;
        let n = daten.len().min(255);
        mit_bus(|b| -> Result<(), Fehler> {
            befehl(b, &mut [SET_STANDBY, 0x00])?;
            // Kapitel 15.1: Bit 2 von 0x0889 bei 500 kHz löschen, bei allen
            // anderen Bandbreiten setzen
            let m = register_lesen(b, REG_TX_MOD)?;
            let m = if e.bandbreite_hz == 500_000 { m & !0x04 } else { m | 0x04 };
            register_schreiben(b, REG_TX_MOD, &[m])?;
            paket_parameter(b, &e, n as u8)?;
            let mut d = Vec::with_capacity(n + 2);
            d.extend_from_slice(&[WRITE_BUFFER, 0x00]);
            d.extend_from_slice(&daten[..n]);
            befehl(b, &mut d)?;
            irq_loeschen(b, 0xFFFF)?;
            befehl(b, &mut [SET_TX, 0, 0, 0])
        })
        .ok_or(Fehler::KeinBus)??;
        self.sendet = true;
        Ok(())
    }

    /// Unterbrechungen abholen: empfangenes Paket, Senden fertig.
    pub fn abfragen(&mut self) -> Result<Option<Ereignis>, Fehler> {
        let e = self.e;
        let (ereignis, empfang) = mit_bus(|b| -> Result<(Option<Ereignis>, Option<bool>), Fehler> {
            if !b.dio1() {
                return Ok((None, None));
            }
            let irq = irq_lesen(b)?;
            if irq & IRQ_TX_DONE != 0 {
                empfang_starten(b, &e)?;
                return Ok((Some(Ereignis::Gesendet), Some(false)));
            }
            if irq & (IRQ_HEADER_ERR | IRQ_CRC_ERR) != 0 {
                irq_loeschen(b, 0xFFFF)?;
                return Ok((Some(Ereignis::Kaputt), Some(false)));
            }
            if irq & IRQ_RX_DONE != 0 {
                let mut st = [GET_RX_BUFFER_STATUS, 0, 0, 0];
                befehl(b, &mut st)?;
                let (laenge, start) = (st[2] as usize, st[3]);
                let mut d = vec![0u8; laenge + 3];
                d[0] = READ_BUFFER;
                d[1] = start;
                befehl(b, &mut d)?;
                let mut ps = [GET_PACKET_STATUS, 0, 0, 0, 0];
                befehl(b, &mut ps)?;
                irq_loeschen(b, 0xFFFF)?;
                let rssi = -(i16::from(ps[2]) / 2);
                let snr = f32::from(ps[3] as i8) / 4.0;
                return Ok((Some(Ereignis::Empfangen { daten: d[3..].to_vec(), rssi, snr }), Some(false)));
            }
            if irq & (IRQ_PREAMBLE | IRQ_HEADER_VALID) != 0 {
                irq_loeschen(b, IRQ_PREAMBLE | IRQ_HEADER_VALID)?;
                return Ok((None, Some(true)));
            }
            irq_loeschen(b, irq)?;
            Ok((None, None))
        })
        .ok_or(Fehler::KeinBus)??;
        match empfang {
            Some(true) => self.empfang_seit = Some(std::time::Instant::now()),
            Some(false) => self.empfang_seit = None,
            None => {}
        }
        if ereignis == Some(Ereignis::Gesendet) {
            self.sendet = false;
        }
        Ok(ereignis)
    }

    /// Chip schlafen legen und Pins freigeben.
    pub fn aus(self) {
        mit_bus(|b| {
            let _ = befehl(b, &mut [SET_STANDBY, 0x00]);
            let _ = befehl(b, &mut [SET_SLEEP, 0x00]);
            b.schliessen();
        });
    }
}

/// Nachbildung des SX1262 für Tests am PC (nicht in der Firmware).
#[cfg(not(target_os = "espidf"))]
pub mod nachbildung {
    use super::*;
    use std::collections::{HashMap, VecDeque};
    use std::sync::{Arc, Mutex};

    /// Ein gesendetes Paket mit den Einstellungen beim Senden.
    #[derive(Clone, Debug)]
    pub struct Gesendet {
        pub daten: Vec<u8>,
        pub frequenz_wort: u32,
        pub modulation: [u8; 4],
        pub paket: [u8; 6],
        pub sync: [u8; 2],
        pub leistung: u8,
    }

    /// Die Funkstrecke: was der Chip sendet, und was er empfangen soll.
    #[derive(Default)]
    pub struct Aether {
        pub gesendet: Vec<Gesendet>,
        /// (Daten, RSSI in dBm, SNR in dB)
        pub eingang: VecDeque<(Vec<u8>, i16, f32)>,
        /// Befehle, die die Nachbildung nicht kennt oder im falschen
        /// Zustand bekam – muss im Test leer bleiben.
        pub fehler: Vec<String>,
        pub befehle: Vec<u8>,
        /// Kein Modul angesteckt: MISO liefert nur 0x00.
        pub ohne_modul: bool,
        pub offen: bool,
        pub schlaeft: bool,
    }

    pub struct Chip {
        pub aether: Arc<Mutex<Aether>>,
        register: HashMap<u16, u8>,
        puffer: [u8; 256],
        /// 0 Schlaf, 2 STBY_RC, 5 RX, 6 TX
        modus: u8,
        irq: u16,
        dio1_maske: u16,
        paket_typ: u8,
        frequenz: u32,
        modulation: [u8; 4],
        paket: [u8; 6],
        leistung: u8,
        rx_laenge: u8,
        rx_paket: (i16, f32),
    }

    impl Chip {
        pub fn neu(aether: Arc<Mutex<Aether>>) -> Chip {
            let mut register = HashMap::new();
            register.insert(REG_SYNC_MSB, 0x14);
            register.insert(REG_SYNC_MSB + 1, 0x24);
            register.insert(REG_IQ, 0x0D);
            register.insert(REG_TX_CLAMP, 0xC0);
            register.insert(REG_TX_MOD, 0x04);
            Chip {
                aether,
                register,
                puffer: [0; 256],
                modus: 2,
                irq: 0,
                dio1_maske: 0,
                paket_typ: 0,
                frequenz: 0,
                modulation: [0; 4],
                paket: [0; 6],
                leistung: 0,
                rx_laenge: 0,
                rx_paket: (0, 0.0),
            }
        }

        fn status(&self) -> u8 {
            (self.modus << 4) | (2 << 1)
        }

        fn fehler(&self, s: String) {
            self.aether.lock().unwrap().fehler.push(s);
        }
    }

    impl Bus for Chip {
        fn oeffnen(&mut self) -> bool {
            self.aether.lock().unwrap().offen = true;
            true
        }
        // (Belegungen nur im Kern-Abschnitt, siehe `uebertragen`)
        fn schliessen(&mut self) {
            self.aether.lock().unwrap().offen = false;
        }
        fn uebertragen(&mut self, d: &mut [u8]) {
            // Der Äther gehört dem Test (System-Heap): alles hier im
            // Kern-Abschnitt belegen und freigeben, nie im Programm-Heap
            kern::kern_abschnitt(|| self.befehl(d));
        }
        fn busy(&mut self) -> bool {
            false
        }
        fn dio1(&mut self) -> bool {
            kern::kern_abschnitt(|| self.unterbrechung())
        }
        fn reset(&mut self, aktiv: bool) {
            if aktiv {
                kern::kern_abschnitt(|| *self = Chip::neu(self.aether.clone()));
            }
        }
        fn warten_ms(&mut self, _ms: u32) {}
    }

    impl Chip {
        fn befehl(&mut self, d: &mut [u8]) {
            if !self.aether.lock().unwrap().offen {
                self.fehler("Übertragung bei geschlossenem Bus".into());
            }
            if self.aether.lock().unwrap().ohne_modul {
                d.fill(0);
                return;
            }
            let op = d[0];
            self.aether.lock().unwrap().befehle.push(op);
            if self.modus == 0 && op != SET_STANDBY && op != GET_STATUS {
                self.fehler(format!("Befehl {op:#04x} im Schlaf"));
            }
            let st = self.status();
            let p = |i: usize| d.get(i).copied().unwrap_or(0);
            let laenge_ok = |n: usize| d.len() >= n;
            match op {
                SET_SLEEP => self.modus = 0,
                SET_STANDBY => self.modus = 2,
                GET_STATUS => d[1] = st,
                SET_REGULATOR_MODE | SET_DIO2_RF_SWITCH | CALIBRATE | SET_BUFFER_BASE if laenge_ok(2) => {}
                CLEAR_DEVICE_ERRORS | CALIBRATE_IMAGE if laenge_ok(3) => {}
                SET_DIO3_TCXO if laenge_ok(5) => {}
                SET_PACKET_TYPE if laenge_ok(2) => self.paket_typ = p(1),
                SET_RF_FREQUENCY if laenge_ok(5) => self.frequenz = u32::from_be_bytes([p(1), p(2), p(3), p(4)]),
                SET_PA_CONFIG if laenge_ok(5) => {
                    if [p(1), p(2), p(3), p(4)] != [0x04, 0x07, 0x00, 0x01] {
                        self.fehler("PA-Einstellung nicht für SX1262 +22 dBm".into());
                    }
                }
                SET_TX_PARAMS if laenge_ok(3) => self.leistung = p(1),
                SET_MODULATION_PARAMS if laenge_ok(5) => {
                    if self.paket_typ != 1 {
                        self.fehler("Modulation vor SetPacketType(LoRa)".into());
                    }
                    self.modulation = [p(1), p(2), p(3), p(4)];
                }
                SET_PACKET_PARAMS if laenge_ok(7) => self.paket = [p(1), p(2), p(3), p(4), p(5), p(6)],
                SET_DIO_IRQ_PARAMS if laenge_ok(9) => self.dio1_maske = u16::from_be_bytes([p(3), p(4)]),
                WRITE_REGISTER if laenge_ok(4) => {
                    let a = u16::from_be_bytes([p(1), p(2)]);
                    for (i, &w) in d[3..].iter().enumerate() {
                        self.register.insert(a + i as u16, w);
                    }
                }
                READ_REGISTER if laenge_ok(5) => {
                    let a = u16::from_be_bytes([p(1), p(2)]);
                    for i in 4..d.len() {
                        d[i] = self.register.get(&(a + (i - 4) as u16)).copied().unwrap_or(0);
                    }
                }
                WRITE_BUFFER if laenge_ok(3) => {
                    let o = p(1) as usize;
                    for (i, &w) in d[2..].iter().enumerate() {
                        self.puffer[(o + i) & 0xFF] = w;
                    }
                }
                READ_BUFFER if laenge_ok(4) => {
                    let o = p(1) as usize;
                    for i in 3..d.len() {
                        d[i] = self.puffer[(o + i - 3) & 0xFF];
                    }
                }
                GET_IRQ_STATUS if laenge_ok(4) => {
                    d[1] = st;
                    d[2..4].copy_from_slice(&self.irq.to_be_bytes());
                }
                CLEAR_IRQ_STATUS if laenge_ok(3) => self.irq &= !u16::from_be_bytes([p(1), p(2)]),
                GET_RX_BUFFER_STATUS if laenge_ok(4) => {
                    d[1] = st;
                    d[2] = self.rx_laenge;
                    d[3] = 0;
                }
                GET_PACKET_STATUS if laenge_ok(5) => {
                    d[1] = st;
                    d[2] = (-self.rx_paket.0 * 2) as u8;
                    d[3] = (self.rx_paket.1 * 4.0) as i8 as u8;
                    d[4] = d[2];
                }
                SET_RX if laenge_ok(4) => {
                    if self.paket_typ != 1 || self.frequenz == 0 {
                        self.fehler("SetRx ohne Einrichtung".into());
                    }
                    self.modus = 5;
                }
                SET_TX if laenge_ok(4) => {
                    if self.modus != 2 {
                        self.fehler("SetTx nicht aus dem Standby".into());
                    }
                    // Datenblatt 15.1: Bit 2 von 0x0889 = 0 nur bei 500 kHz
                    let bit = self.register.get(&REG_TX_MOD).copied().unwrap_or(0) & 0x04 != 0;
                    if bit == (Some(self.modulation[1]) == bw_code(500_000)) {
                        self.fehler("0x0889 Bit 2 passt nicht zur Bandbreite".into());
                    }
                    let n = self.paket[3] as usize;
                    let g = Gesendet {
                        daten: self.puffer[..n].to_vec(),
                        frequenz_wort: self.frequenz,
                        modulation: self.modulation,
                        paket: self.paket,
                        sync: [
                            self.register.get(&REG_SYNC_MSB).copied().unwrap_or(0),
                            self.register.get(&(REG_SYNC_MSB + 1)).copied().unwrap_or(0),
                        ],
                        leistung: self.leistung,
                    };
                    self.aether.lock().unwrap().gesendet.push(g);
                    // fertig gesendet: zurück in den Standby, TxDone
                    self.modus = 2;
                    self.irq |= IRQ_TX_DONE;
                }
                _ => self.fehler(format!("unbekannter oder zu kurzer Befehl {op:#04x} ({} Bytes)", d.len())),
            }
        }
        fn unterbrechung(&mut self) -> bool {
            if self.modus == 5 && self.irq & IRQ_RX_DONE == 0 {
                let naechstes = self.aether.lock().unwrap().eingang.pop_front();
                if let Some((daten, rssi, snr)) = naechstes {
                    let n = daten.len().min(255);
                    self.puffer[..n].copy_from_slice(&daten[..n]);
                    self.rx_laenge = n as u8;
                    self.rx_paket = (rssi, snr);
                    self.irq |= IRQ_PREAMBLE | IRQ_HEADER_VALID | IRQ_RX_DONE;
                }
            }
            self.irq & self.dio1_maske != 0
        }
    }

    /// Nachbildung anmelden; gibt den Äther zurück.
    pub fn anmelden() -> Arc<Mutex<Aether>> {
        let a = Arc::new(Mutex::new(Aether::default()));
        super::bus_setzen(Box::new(Chip::neu(a.clone())));
        a
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub const LONGFAST: Einstellung = Einstellung {
        frequenz_hz: 869_525_000,
        sf: 11,
        bandbreite_hz: 250_000,
        coderate: 5,
        praeambel: 16,
        sync: 0x2B,
        leistung_dbm: 22,
        tcxo_mv: 1800,
        dio2_rf_schalter: true,
    };

    #[test]
    fn rechnungen() {
        // 869,525 MHz · 2^25 / 32 MHz
        assert_eq!(frequenz_wort(869_525_000), 911_763_046);
        assert_eq!(frequenz_wort(868_000_000), 0x3640_0000);
        assert_eq!(sync_register(0x2B), [0x24, 0xB4]);
        assert_eq!(sync_register(0x12), [0x14, 0x24]);
        assert_eq!(sync_register(0x34), [0x34, 0x44]);
        assert_eq!(symbol_us(&LONGFAST), 8192);
        assert!(!ldro(&LONGFAST));
        // 50 Bytes: Präambel (16 + 4,25) · 8,192 ms + 58 Symbole
        assert_eq!(sendezeit_us(&LONGFAST, 50), 165_888 + 58 * 8192);
        assert_eq!(sendezeit_us(&LONGFAST, 0), 165_888 + 8 * 8192);
        let sf12 = Einstellung { sf: 12, bandbreite_hz: 125_000, ..LONGFAST };
        assert!(ldro(&sf12));
    }
}
