//! Texte der C-Programme (Passwörter, Prüfsummen): glatte Schrift wie überall
//! und die Sprache des Systems. Im Stil „KolibriOS“ zeichnet weiter Funktion
//! 4, Punkt für Punkt wie im Original. Eingabefelder und Prüfsummen bleiben in
//! der festen Schrift, ihre Stellen stehen so untereinander.

use core::ffi::{CStr, c_char};
use kern::sys;

/// `en` oder `de` (UTF-8), je nach Sprache des Systems.
#[unsafe(no_mangle)]
pub extern "C" fn esp32os_t(en: *const c_char, de: *const c_char) -> *const c_char {
    match kern::sprache::aktuell() {
        kern::sprache::Sprache::Englisch => en,
        kern::sprache::Sprache::Deutsch => de,
    }
}

/// 1 im Stil „KolibriOS“.
#[unsafe(no_mangle)]
pub extern "C" fn esp32os_alt() -> i32 {
    i32::from(kern::thema::oldschool())
}

/// Eine Zeile Text (UTF-8), `y` = oberer Rand der Zelle von 16 Punkten.
/// `breite` > 0: mittig darin (Knöpfe), sonst linksbündig ab `x`.
///
/// # Safety
/// `text` ist ein nullterminierter String.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn esp32os_text(x: i32, y: i32, breite: i32, farbe: u32, text: *const c_char) {
    if text.is_null() {
        return;
    }
    // SAFETY: siehe oben.
    let roh = unsafe { CStr::from_ptr(text) }.to_bytes();
    zeile(x, y, breite, farbe & 0xFF_FFFF, &String::from_utf8_lossy(roh));
}

fn zeile(x: i32, y: i32, breite: i32, farbe: u32, text: &str) {
    if kern::thema::oldschool() {
        let x = if breite > 0 { x + (breite - 8 * text.chars().count() as i32) / 2 } else { x };
        sys::text((x as u32) << 16 | (y as u32 & 0xFFFF), 0xB000_0000 | farbe, text.as_bytes(), 0, 0);
        return;
    }
    // (`malen` rechnet nicht um: im dunklen Design bliebe die Schrift schwarz)
    let welt = sys::farbwelt();
    sys::malen(|z| {
        let grund = z.lesen(if breite > 0 { x + breite / 2 } else { x }, y + 8);
        let farbe = kern::thema::textfarbe(farbe, grund, welt);
        if breite > 0 {
            crate::ui::z_mitte(z, x + 4, y + 8, breite - 8, crate::ui::Schrift::TextFett, text, farbe);
        } else {
            crate::ui::z_text(z, x, y + 8, 640, crate::ui::Schrift::Text, text, farbe);
        }
    });
}
