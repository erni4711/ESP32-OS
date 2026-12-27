//! Verschlüsselte Leitungen für Programme (`tls.c`).

use core::ffi::{c_char, c_int, c_void};
use kern::netz::{Sicher, fehler};

unsafe extern "C" {
    fn esp32os_tls_auf(host: *const c_char, port: c_int) -> *mut c_void;
    fn esp32os_tls_lesen(t: *mut c_void, b: *mut u8, n: usize) -> c_int;
    fn esp32os_tls_schreiben(t: *mut c_void, b: *const u8, n: usize) -> bool;
    fn esp32os_tls_zu(t: *mut c_void);
}

struct Leitung(*mut c_void);

// SAFETY: Wer die Leitung hat, benutzt sie allein; esp-tls bindet sie an
// keinen Faden.
unsafe impl Send for Leitung {}

impl Drop for Leitung {
    fn drop(&mut self) {
        // SAFETY: gültig seit `auf`, danach benutzt sie niemand mehr.
        unsafe { esp32os_tls_zu(self.0) };
    }
}

impl Sicher for Leitung {
    fn lesen(&mut self, b: &mut [u8]) -> Result<usize, u32> {
        // SAFETY: gültige Leitung und Puffer.
        match unsafe { esp32os_tls_lesen(self.0, b.as_mut_ptr(), b.len()) } {
            -1 => Err(fehler::EWOULDBLOCK),
            n => usize::try_from(n).map_err(|_| fehler::ECONNRESET),
        }
    }

    fn schreiben(&mut self, b: &[u8]) -> Result<(), u32> {
        // SAFETY: gültige Leitung und Puffer.
        if unsafe { esp32os_tls_schreiben(self.0, b.as_ptr(), b.len()) } { Ok(()) } else { Err(fehler::ECONNRESET) }
    }
}

/// Für [`kern::netz::SICHER`].
pub fn auf(host: &str, port: u16) -> Result<Box<dyn Sicher>, u32> {
    let host = std::ffi::CString::new(host).map_err(|_| fehler::EINVAL)?;
    // SAFETY: gültige Zeichenkette.
    let t = unsafe { esp32os_tls_auf(host.as_ptr(), port.into()) };
    if t.is_null() { Err(fehler::ECONNREFUSED) } else { Ok(Box::new(Leitung(t))) }
}
