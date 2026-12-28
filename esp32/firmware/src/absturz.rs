//! ESP32-OS: Absturzmerker nach dem Neustart lesen (D12, siehe
//! `komponenten/esp32os/absturz.c`).

use core::ffi::c_char;

unsafe extern "C" {
    fn esp32os_absturz_holen(name: *mut c_char, nl: i32, grund: *mut c_char, gl: i32) -> i32;
    fn esp32os_absturz_speicher(aus: *mut u32) -> i32;
    fn esp32os_absturz_spur(aus: *mut u32, n: i32) -> i32;
    fn esp32os_absturz_merken(name: *const c_char, grund: *const c_char);
}

/// Name des „Programms“ für [`neustart_haengt`].
pub const ANZEIGE: &str = "@anzeige";

/// Die Anzeige steht: Grund merken und das ganze Gerät neu starten. Kein
/// `esp_restart`: Das ruft erst alle Dienste zum Aufräumen auf, und einer von
/// ihnen kann der sein, der hängt.
pub fn neustart_haengt() -> ! {
    // SAFETY: Zeichenketten leben statisch; danach nur noch der Reset.
    unsafe {
        esp32os_absturz_merken(c"@anzeige".as_ptr(), c"no picture for 90 s".as_ptr());
        esp_idf_svc::sys::esp_rom_software_reset_system();
    }
    loop {
        core::hint::spin_loop();
    }
}

/// (Programm/Task, Grund) des Absturzes vor dem letzten Neustart; der Merker
/// wird dabei gelöscht.
pub fn holen() -> Option<(String, String)> {
    let mut spur = [0u32; 28];
    // SAFETY: Puffer mit angegebener Länge.
    let zahl = unsafe { esp32os_absturz_spur(spur.as_mut_ptr(), spur.len() as i32) } as usize;
    // M1: Speicherstand zur Zeit des Absturzes (letzte Sekunde) an den Grund
    let mut st = [0u32; 5];
    // SAFETY: Puffer mit 5 Werten.
    let speicher = (unsafe { esp32os_absturz_speicher(st.as_mut_ptr()) } == 1).then(|| {
        format!(
            " – Speicher: intern {} KB frei (Block {} KB), PSRAM {} KB frei (Block {} KB), nach {} s",
            st[0], st[1], st[2], st[3], st[4]
        )
    });
    let mut n = [0u8; 24];
    let mut g = [0u8; 64];
    // SAFETY: Puffer mit angegebener Länge.
    let da = unsafe { esp32os_absturz_holen(n.as_mut_ptr().cast(), 24, g.as_mut_ptr().cast(), 64) } == 1;
    let s = |b: &[u8]| String::from_utf8_lossy(&b[..b.iter().position(|&c| c == 0).unwrap_or(b.len())]).into_owned();
    let (name, grund) = da.then(|| (s(&n), format!("{}{}", s(&g), speicher.unwrap_or_default())))?;
    let spur: String = spur[..zahl.min(spur.len())].iter().map(|a| format!(" {a:08x}")).collect();
    log::warn!("Spur:{spur}");
    desktop::shell::absturz_aufschreiben(&format!("{name}: {grund}\n{spur}"));
    Some((name, grund))
}
