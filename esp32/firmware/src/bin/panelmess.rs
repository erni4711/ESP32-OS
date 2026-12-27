//! Misst das Display und den Weg dorthin (`bauen_flashen.ps1 -Bin panelmess`):
//! echte Bildrate, Gleichmass der Bildwechsel, Fehlerzähler des Panels und
//! wie lange Speicher, PPA, DMA und beide Kerne für ein volles Bild in der
//! nativen Auflösung brauchen – alles bei laufender Anzeige. Ergebnis im
//! seriellen Monitor. Schreibt keine Daten.

use pudding_fw::board::{DPI_CLOCK_MHZ, HSYNC_BACK, HSYNC_FRONT, HSYNC_PULSE, LCD_H, LCD_W, VSYNC_BACK, VSYNC_FRONT, VSYNC_PULSE};
use pudding_fw::display::{Display, refreshes};
use pudding_fw::hw::now_us;

unsafe extern "C" {
    fn esp32os_panelmess(w: i32, h: i32);
}

fn bildrate(name: &str) {
    let (mut min, mut max) = (i64::MAX, 0);
    let warte = |n: u32| {
        let t = now_us();
        while refreshes() == n && now_us() - t < 200_000 {
            core::hint::spin_loop();
        }
        (refreshes(), now_us())
    };
    let (mut n, start) = warte(refreshes());
    let mut t = start;
    for _ in 0..300 {
        let (m, u) = warte(n);
        min = min.min((u - t) / i64::from(m.wrapping_sub(n)).max(1));
        max = max.max((u - t) / i64::from(m.wrapping_sub(n)).max(1));
        if max > 190_000 {
            break;
        }
        (n, t) = (m, u);
    }
    if max > 190_000 {
        log::warn!("PANELMESS: {name}: Anzeige steht");
        return;
    }
    log::warn!("PANELMESS: {name}: {:.3} Bilder/s über 300 Bildwechsel, Abstand {min}–{max} µs", 300e6 / (t - start) as f64);
}

fn register(d: &Display) {
    log::warn!("PANELMESS: Zustand 0A {:x?}, Signal 0E {:x?}, Fehler 05 {:x?}, Format 0C {:x?}", d.lesen::<1>(0x0a), d.lesen::<1>(0x0e), d.lesen::<1>(0x05), d.lesen::<1>(0x0c));
    let zeilen: Vec<_> = (0..6).map(|_| d.lesen::<2>(0x45).map(|b| u16::from_be_bytes(b))).collect();
    log::warn!("PANELMESS: Zeile 45 {zeilen:?}");
}

fn main() {
    esp_idf_svc::sys::link_patches();
    pudding_fw::hw::log_stufe();
    esp_idf_svc::log::EspLogger::initialize_default();
    let takte = (LCD_W as u32 + HSYNC_PULSE + HSYNC_BACK + HSYNC_FRONT) * (LCD_H as u32 + VSYNC_PULSE + VSYNC_BACK + VSYNC_FRONT);
    log::warn!("PANELMESS: {LCD_W}×{LCD_H}, {takte} Takte je Bild, {DPI_CLOCK_MHZ} MHz gewünscht → {:.2} Bilder/s", f64::from(DPI_CLOCK_MHZ) * 1e6 / f64::from(takte));
    let mut d = Display::new(0x18e3).expect("Display");
    log::warn!("PANELMESS: Display eingerichtet");
    let fb = d.acquire();
    // SAFETY: ganzer Bildspeicher aus `acquire`; Verlauf, damit ein Mensch
    // Streifen oder Versatz sähe.
    let fb = unsafe { core::slice::from_raw_parts_mut(fb, LCD_W * LCD_H) };
    for (i, p) in fb.iter_mut().enumerate() {
        let (x, y) = (i % LCD_W, i / LCD_W);
        *p = if x % 80 == 0 || y % 80 == 0 { 0xffff } else { ((x * 31 / LCD_W) << 11 | (y * 63 / LCD_H) << 5 | 8) as u16 };
    }
    d.present();
    d.set_brightness(6);
    std::thread::sleep(std::time::Duration::from_millis(500));
    for _ in 0..3 {
        bildrate("ohne Last");
        register(&d);
        // SAFETY: reine Messung mit eigenen Puffern.
        unsafe { esp32os_panelmess(LCD_W as i32, LCD_H as i32) };
        bildrate("nach der Last");
        register(&d);
        std::thread::sleep(std::time::Duration::from_secs(8));
    }
    log::warn!("PANELMESS: fertig");
    loop {
        std::thread::sleep(std::time::Duration::from_secs(60));
    }
}
