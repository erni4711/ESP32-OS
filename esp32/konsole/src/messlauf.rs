//! Messlauf der Spiele (nur in Messbauten, `ESP32OS_SPIELMESS` beim Bauen):
//! Aus dem Desktop startet reihum jedes Spiel des Plans, spielt sich eine
//! Weile selbst und kehrt auf dem normalen Weg in den Desktop zurück. Alle
//! paar Sekunden kommt eine Zeile ins Log ([`Zeile`]).
//!
//! Gespeichert wird dabei nichts (siehe [`crate::Rahmen::messlauf`]): Am
//! 22.11. hat ein Test die Spielstände des Nutzers überschrieben.

use crate::SpielId;
use alloc::vec::Vec;
use core::fmt;

/// So lange (s) bleibt der Desktop vor jedem Spiel stehen.
pub const DESKTOP_S: u32 = 10;
/// Abstand der Zeilen im Spiel (s).
pub const ZEILE_S: u32 = 5;

/// Welche Spiele wie lange.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan(Vec<(SpielId, u32)>);

impl Plan {
    /// „40“: alle Spiele je 40 s; „pudding:40,doom:60“: diese, in dieser
    /// Reihenfolge. None: nicht zu verstehen.
    pub fn aus(text: &str) -> Option<Plan> {
        let zeit = |s: &str| s.trim().parse::<u32>().ok().filter(|s| (5..=3600).contains(s));
        if let Some(s) = zeit(text) {
            return Some(Plan(SpielId::SPIELE.iter().map(|&id| (id, s)).collect()));
        }
        text.split(',')
            .map(|t| {
                let (name, s) = t.split_once(':')?;
                let id = SpielId::SPIELE.into_iter().find(|id| id.name() == name.trim())?;
                Some((id, zeit(s)?))
            })
            .collect::<Option<Vec<_>>>()
            .map(Plan)
    }

    /// Spiel und Dauer des Schritts `n` (ab 0); None: fertig.
    pub fn schritt(&self, n: u8) -> Option<(SpielId, u32)> {
        self.0.get(n as usize).copied()
    }

    /// Was nach `s` Sekunden zu tun ist. `gezaehlt` = schon begonnene Spiele
    /// (steht über den Neustart hinweg im NVS), `hier` = was gerade läuft.
    pub fn weiter(&self, hier: SpielId, gezaehlt: u8, s: u32) -> Weiter {
        if hier == SpielId::Konsole {
            return match self.schritt(gezaehlt) {
                None => Weiter::Fertig,
                Some((id, _)) if s >= DESKTOP_S => Weiter::Starte(id),
                Some(_) => Weiter::Warten,
            };
        }
        // Von Hand gestartet (kein Schritt des Plans): nur messen.
        match gezaehlt.checked_sub(1).and_then(|n| self.schritt(n)) {
            Some((id, dauer)) if id == hier && s >= dauer => Weiter::Starte(SpielId::Konsole),
            _ => Weiter::Warten,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weiter {
    Warten,
    /// Dorthin wechseln (aus dem Desktop: Schritt mitzählen).
    Starte(SpielId),
    /// Alle Spiele waren dran.
    Fertig,
}

/// Eine Zeile im Log, gelesen von `werkzeuge/board/spiel_auswertung.py`.
#[derive(Clone, Copy, Debug)]
pub struct Zeile {
    pub spiel: SpielId,
    pub sekunden: f32,
    pub szene: (usize, usize),
    pub teiler: u32,
    pub hz: f32,
    pub bilder: u32,
    pub ausgelassen: u32,
    pub abstand_max: u32,
    /// Arbeit je Bild (ohne Warten auf den Bildwechsel), ms.
    pub arbeit: (f32, f32),
    /// Mittel je Bild in ms: Spiel rechnen, Bild vorbereiten, Szene zeichnen
    /// (längerer Kern), Anzeigen in Displaypunkten, Warten auf den PPA.
    pub teile: [f32; 5],
}

impl fmt::Display for Zeile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [rechnen, vorbereiten, szene, anzeigen, ppa] = self.teile;
        write!(
            f,
            "SPIEL {} {:.1} s: Szene {}x{}, jeder {}. von {:.2} Hz, {} Bilder, {} ausgelassen, Abstand max {}, Arbeit Mittel {:.1} ms, max {:.1} ms; Rechnen {rechnen:.1}, Vorbereiten {vorbereiten:.1}, Szene {szene:.1}, Anzeigen {anzeigen:.1}, PPA {ppa:.1}",
            self.spiel.name(),
            self.sekunden,
            self.szene.0,
            self.szene.1,
            self.teiler,
            self.hz,
            self.bilder,
            self.ausgelassen,
            self.abstand_max,
            self.arbeit.0,
            self.arbeit.1,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::string::ToString;

    #[test]
    fn plan_lesen() {
        let p = Plan::aus("40").unwrap();
        assert_eq!(p.schritt(0), Some((SpielId::Pudding, 40)));
        assert_eq!(p.schritt(3), Some((SpielId::Wuerfelwelt, 40)));
        assert_eq!(p.schritt(4), None);
        let p = Plan::aus("doom:60, pudding:20").unwrap();
        assert_eq!((p.schritt(0), p.schritt(1)), (Some((SpielId::Doom, 60)), Some((SpielId::Pudding, 20))));
        for falsch in ["", "1", "doom", "doom:", "schach:30", "doom:30,,quake:30", "konsole:30"] {
            assert_eq!(Plan::aus(falsch), None, "{falsch:?}");
        }
    }

    /// Ein ganzer Lauf über die Neustarts: jedes Spiel einmal, dann Ruhe.
    #[test]
    fn jedes_spiel_kommt_einmal_dran() {
        let p = Plan::aus("doom:30,quake:20").unwrap();
        let (mut hier, mut gezaehlt, mut folge) = (SpielId::Konsole, 0u8, Vec::new());
        for _ in 0..10 {
            // (Neustart: die Zeit beginnt von vorn)
            let naechstes = (0..100).find_map(|s| match p.weiter(hier, gezaehlt, s) {
                Weiter::Warten => None,
                w => Some((s, w)),
            });
            let (s, w) = naechstes.expect("es geht weiter");
            folge.push((hier, s));
            match w {
                Weiter::Starte(nach) => {
                    gezaehlt += u8::from(hier == SpielId::Konsole);
                    hier = nach;
                }
                _ => break,
            }
        }
        let k = SpielId::Konsole;
        assert_eq!(folge, [(k, 10), (SpielId::Doom, 30), (k, 10), (SpielId::Quake, 20), (k, 0)]);
        // Von Hand gestartet: läuft, bis jemand geht.
        assert_eq!(p.weiter(SpielId::Pudding, 1, 1000), Weiter::Warten);
    }

    #[test]
    fn zeile_ist_lesbar() {
        let z = Zeile {
            spiel: SpielId::Pudding,
            sekunden: 5.0,
            szene: (640, 360),
            teiler: 1,
            hz: 66.06,
            bilder: 330,
            ausgelassen: 0,
            abstand_max: 1,
            arbeit: (11.24, 14.8),
            teile: [1.2, 5.0, 8.0, 1.5, 0.4],
        };
        assert_eq!(
            z.to_string(),
            "SPIEL pudding 5.0 s: Szene 640x360, jeder 1. von 66.06 Hz, 330 Bilder, 0 ausgelassen, Abstand max 1, Arbeit Mittel 11.2 ms, max 14.8 ms; Rechnen 1.2, Vorbereiten 5.0, Szene 8.0, Anzeigen 1.5, PPA 0.4"
        );
    }
}
