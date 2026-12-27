//! Zeitzonen zur Auswahl: Stadt, Versatz zu UTC und die Regel der Sommerzeit.
//! Bisher ging die Uhr überall wie in der Schweiz.

use crate::konfig;
use core::sync::atomic::{AtomicU8, Ordering::Relaxed};
use kern::zeit::Sommerzeit::{self, Australien, Eu, Keine, Neuseeland, Usa};

pub struct Zone {
    /// Wert in der Einstellungsdatei
    kuerzel: &'static str,
    en: &'static str,
    de: &'static str,
    minuten: i16,
    sommer: Sommerzeit,
}

const fn z(kuerzel: &'static str, en: &'static str, de: &'static str, minuten: i16, sommer: Sommerzeit) -> Zone {
    Zone { kuerzel, en, de, minuten, sommer }
}

/// Von Westen nach Osten.
pub static ZONEN: [Zone; 31] = [
    z("honolulu", "Honolulu (UTC−10)", "Honolulu (UTC−10)", -600, Keine),
    z("anchorage", "Anchorage (UTC−9)", "Anchorage (UTC−9)", -540, Usa),
    z("losangeles", "Los Angeles (UTC−8)", "Los Angeles (UTC−8)", -480, Usa),
    z("denver", "Denver (UTC−7)", "Denver (UTC−7)", -420, Usa),
    z("phoenix", "Phoenix (UTC−7)", "Phoenix (UTC−7)", -420, Keine),
    z("chicago", "Chicago (UTC−6)", "Chicago (UTC−6)", -360, Usa),
    z("mexico", "Mexico City (UTC−6)", "Mexiko-Stadt (UTC−6)", -360, Keine),
    z("newyork", "New York (UTC−5)", "New York (UTC−5)", -300, Usa),
    z("halifax", "Halifax (UTC−4)", "Halifax (UTC−4)", -240, Usa),
    z("saopaulo", "São Paulo (UTC−3)", "São Paulo (UTC−3)", -180, Keine),
    z("azores", "Azores (UTC−1)", "Azoren (UTC−1)", -60, Eu),
    z("utc", "UTC", "UTC", 0, Keine),
    z("london", "London, Lisbon (UTC+0)", "London, Lissabon (UTC+0)", 0, Eu),
    z("zurich", "Zurich, Berlin, Paris (UTC+1)", "Zürich, Berlin, Paris (UTC+1)", 60, Eu),
    z("lagos", "Lagos, Algiers (UTC+1)", "Lagos, Algier (UTC+1)", 60, Keine),
    z("athens", "Athens, Helsinki (UTC+2)", "Athen, Helsinki (UTC+2)", 120, Eu),
    z("johannesburg", "Johannesburg (UTC+2)", "Johannesburg (UTC+2)", 120, Keine),
    z("istanbul", "Istanbul, Moscow (UTC+3)", "Istanbul, Moskau (UTC+3)", 180, Keine),
    z("tehran", "Tehran (UTC+3:30)", "Teheran (UTC+3:30)", 210, Keine),
    z("dubai", "Dubai (UTC+4)", "Dubai (UTC+4)", 240, Keine),
    z("karachi", "Karachi (UTC+5)", "Karatschi (UTC+5)", 300, Keine),
    z("delhi", "Delhi, Mumbai (UTC+5:30)", "Delhi, Mumbai (UTC+5:30)", 330, Keine),
    z("dhaka", "Dhaka (UTC+6)", "Dhaka (UTC+6)", 360, Keine),
    z("bangkok", "Bangkok, Jakarta (UTC+7)", "Bangkok, Jakarta (UTC+7)", 420, Keine),
    z("singapore", "Singapore, Beijing (UTC+8)", "Singapur, Peking (UTC+8)", 480, Keine),
    z("tokyo", "Tokyo, Seoul (UTC+9)", "Tokio, Seoul (UTC+9)", 540, Keine),
    z("darwin", "Darwin (UTC+9:30)", "Darwin (UTC+9:30)", 570, Keine),
    z("adelaide", "Adelaide (UTC+9:30)", "Adelaide (UTC+9:30)", 570, Australien),
    z("brisbane", "Brisbane (UTC+10)", "Brisbane (UTC+10)", 600, Keine),
    z("sydney", "Sydney, Melbourne (UTC+10)", "Sydney, Melbourne (UTC+10)", 600, Australien),
    z("auckland", "Auckland (UTC+12)", "Auckland (UTC+12)", 720, Neuseeland),
];

/// Zürich, wie es immer war.
const VORGABE: usize = 13;
static GEWAEHLT: AtomicU8 = AtomicU8::new(VORGABE as u8);

impl Zone {
    pub fn name(&self) -> &'static str {
        kern::sprache::t(self.en, self.de)
    }
}

/// Index der gewählten Zone.
pub fn gewaehlt() -> usize {
    usize::from(GEWAEHLT.load(Relaxed)).min(ZONEN.len() - 1)
}

fn anwenden(i: usize) {
    let Some(z) = ZONEN.get(i) else { return };
    GEWAEHLT.store(i as u8, Relaxed);
    kern::zeit::zone_regel_setzen(i32::from(z.minuten) * 60, z.sommer);
}

/// Die gespeicherte Zone übernehmen (ohne Eintrag bleibt, was gilt).
pub(crate) fn laden(kuerzel: Option<String>) {
    if let Some(i) = kuerzel.and_then(|k| ZONEN.iter().position(|z| z.kuerzel == k)) {
        anwenden(i);
    }
}

/// Zone wählen und speichern.
pub fn setzen(i: usize) -> bool {
    anwenden(i);
    // (der Wecker holt nicht nach, was die neue Zeit übersprungen hat)
    crate::uhr::wecker_ab_jetzt();
    konfig::zone_speichern(ZONEN[gewaehlt()].kuerzel)
}
