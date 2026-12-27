//! Angefangene Partien der kleinen Spiele: Beim Schliessen, und sobald niemand
//! mehr zusieht, liegt die Partie in einer kleinen Datei je Spiel; beim Öffnen
//! geht sie dort weiter. Dazu die Spielzeit, die so lange steht, und die
//! Nachfrage vor „Neues Spiel“.

use crate::sicherung::Crc;
use crate::sperre::{GESPERRT, SCHLAEFT, SCHONER};
use core::sync::atomic::Ordering::Relaxed;
use kern::sprache::t;
use kern::{datei, sys};

/// Spielt gerade niemand (minimiert, gesperrt, Schirm aus, oder ein anderes
/// Fenster ist vorn – auch wenn es wie der Rechner einen Rand frei lässt)?
fn ruht() -> bool {
    !sys::vorn() || [&GESPERRT, &SCHONER, &SCHLAEFT].iter().any(|a| a.load(Relaxed))
}

/// Spielzeit: läuft nur, solange jemand zusieht ([`Stand::takt`]).
#[derive(Clone, Copy, Default)]
pub struct Uhr {
    /// Hundertstel bis `davor`
    zeit: u32,
    davor: u32,
    laeuft: bool,
}

impl Uhr {
    pub fn aus(zeit: [u8; 4]) -> Uhr {
        Uhr { zeit: u32::from_le_bytes(zeit), ..Uhr::default() }
    }
    pub fn bytes(&self) -> [u8; 4] {
        self.zeit.to_le_bytes()
    }
    pub fn los(&mut self) {
        (self.davor, self.laeuft) = (sys::zeitzaehler(), true);
    }
    pub fn halt(&mut self) {
        self.weiter(true);
        self.laeuft = false;
    }
    pub fn laeuft(&self) -> bool {
        self.laeuft
    }
    pub fn sekunden(&self) -> u32 {
        self.zeit / 100
    }
    fn weiter(&mut self, zaehlt: bool) {
        let jetzt = sys::zeitzaehler();
        if self.laeuft && zaehlt {
            self.zeit += jetzt.wrapping_sub(self.davor);
        }
        self.davor = jetzt;
    }
}

/// Die Datei eines Spiels und was seine Knöpfe gerade fragen.
pub struct Stand {
    name: &'static str,
    /// so steht die Partie in der Datei (leer: keine)
    inhalt: Vec<u8>,
    ruht: bool,
    /// Knopf, der „Wirklich neu?“ fragt, und bis wann
    frage: Option<(u32, u32)>,
}

impl Stand {
    /// Dazu die Partie vom letzten Mal; leer, wenn es keine gibt oder die Datei
    /// beschädigt ist.
    pub fn laden(name: &'static str) -> (Stand, Vec<u8>) {
        Stand::laden_bis(name, 8192)
    }

    /// … höchstens `max` Byte.
    pub fn laden_bis(name: &'static str, max: usize) -> (Stand, Vec<u8>) {
        let mut s = Stand { name, inhalt: Vec::new(), ruht: true, frage: None };
        if !s.ruehrt_an() {
            return (s, Vec::new());
        }
        let pfad = s.pfad();
        let mut d = vec![0; max];
        let (mut c, mut n) = datei::lesen(&pfad, 0, &mut d);
        if c == datei::NICHT_GEFUNDEN && datei::umbenennen(&format!("{pfad}~"), crate::dateimanager::name_von(&pfad)) == datei::OK {
            // Strom weg mitten im Ersetzen: zu Ende bringen
            (c, n) = datei::lesen(&pfad, 0, &mut d);
        }
        d.truncate(if c == datei::OK || c == datei::EOF { n as usize } else { 0 });
        s.inhalt = d.clone();
        let summe = d.split_off(d.len().saturating_sub(4));
        if summe != pruefsumme(&d) {
            d.clear();
        }
        (s, d)
    }

    /// Der Autopilot spielt nicht mit den Partien des Nutzers.
    fn ruehrt_an(&self) -> bool {
        !crate::konfig::AUTOPILOT_AKTIV.load(Relaxed)
    }

    fn pfad(&self) -> String {
        format!("/sys/settings/{}.{ENDUNG}", self.name)
    }

    /// In jedem Durchlauf rufen: Die Uhr geht weiter. true = ab jetzt sieht
    /// niemand mehr zu (anhalten und sichern).
    pub fn takt(&mut self, uhr: &mut Uhr) -> bool {
        let ruht = ruht();
        uhr.weiter(!ruht);
        !core::mem::replace(&mut self.ruht, ruht) && ruht
    }

    /// Partie ablegen, wenn sie sich geändert hat; leer = keine mehr.
    pub fn sichern(&mut self, mut partie: Vec<u8>) {
        if !partie.is_empty() {
            partie.extend(pruefsumme(&partie));
        }
        if partie == self.inhalt || !self.ruehrt_an() {
            return;
        }
        let pfad = self.pfad();
        let c = if partie.is_empty() { datei::loeschen(&pfad) } else { crate::dateimanager::ersetzen(&pfad, &partie) };
        if c == datei::OK {
            self.inhalt = partie;
        } else {
            sys::debug_text(&format!("{pfad}: nicht gesichert ({c})"));
        }
    }

    /// Knopf `id` beginnt neu: Darf er? Läuft eine Partie, fragt er erst drei
    /// Sekunden lang (neu zeichnen, [`Stand::text`]); der zweite Tipp gilt.
    pub fn darf(&mut self, id: u32, laeuft: bool) -> bool {
        if self.frage.is_some_and(|f| f.0 == id && crate::doppeltipp(f.1.wrapping_sub(300))) {
            return false;
        }
        let gefragt = self.fragt(id);
        self.frage = (laeuft && !gefragt).then(|| (id, sys::zeitzaehler().wrapping_add(300)));
        self.frage.is_none()
    }

    pub fn fragt(&self, id: u32) -> bool {
        self.frage.is_some_and(|f| f.0 == id)
    }

    /// Hat eben ein Knopf aufgehört zu fragen? Dann neu zeichnen.
    pub fn frage_vorbei(&mut self) -> bool {
        self.frage.take_if(|f| sys::zeitzaehler().wrapping_sub(f.1) < u32::MAX / 2).is_some()
    }

    /// Beschriftung von Knopf `id`.
    pub fn text<'a>(&self, id: u32, sonst: &'a str) -> &'a str {
        if self.fragt(id) { t("Start over?", "Wirklich neu?") } else { sonst }
    }
}

/// Endung der Dateien (für die Sicherung auf der SD-Karte).
pub const ENDUNG: &str = "partie";

fn pruefsumme(d: &[u8]) -> [u8; 4] {
    let mut c = Crc::neu();
    c.dazu(d);
    c.wert().to_le_bytes()
}

#[cfg(test)]
mod tests {
    #[test]
    fn doppeltipp_ist_keine_antwort() {
        let mut s = super::Stand { name: "probe", inhalt: Vec::new(), ruht: false, frage: None };
        assert!(s.darf(1, false), "nichts zu verlieren");
        assert!(!s.darf(1, true) && !s.darf(1, true), "fragt, und der Doppeltipp gilt nicht");
        assert!(s.fragt(1), "die Frage steht noch da");
        assert!(!s.darf(2, true), "ein anderer Knopf fragt selbst");
        std::thread::sleep(std::time::Duration::from_millis(400));
        assert!(s.darf(2, true), "mit Bedacht getippt");
    }
}
