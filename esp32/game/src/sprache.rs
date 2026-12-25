//! Sprache des Spiels: Englisch ist Standard, Deutsch umschaltbar – das Gerät
//! gibt die Wahl aus seinen Einstellungen weiter. Texte stehen beim Aufrufer
//! als Paar, wie im Kern (`kern::sprache`).

use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

static DEUTSCH: AtomicBool = AtomicBool::new(false);

pub fn deutsch_setzen(an: bool) {
    DEUTSCH.store(an, Relaxed);
}

pub fn deutsch() -> bool {
    DEUTSCH.load(Relaxed)
}

/// Text in der gewählten Sprache.
pub fn t(englisch: &'static str, deutsch_: &'static str) -> &'static str {
    if deutsch() { deutsch_ } else { englisch }
}
