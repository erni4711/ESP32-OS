//! Autopilot für Messläufe ([`crate::Doom::autopilot`]): Doom spielt sich
//! selbst, nur mit simulierten Berührungen wie eine Spielerin mit zwei Daumen
//! – aus der Vorführung ins Menü, neues Spiel (leichteste Stufe), dann laufen,
//! drehen, schiessen, Türen öffnen. „Benutzen“ beginnt nach dem Tod das Level
//! neu und führt über die Zwischenbilder; der Lauf bleibt also nie hängen.
//! Gespeichert wird nichts (dazu gehört [`crate::nur_lesen`]).

use crate::steuerung::Modus;
use pudding_core::input::Input;

/// Eingabe nach `t` Sekunden im Level.
pub fn eingabe(t: f32) -> Input {
    let ms = (t * 1000.0) as u32;
    // Linker Daumen: Knüppel, je Phase 1,8 s in eine Richtung, meist vorwärts.
    let phase = (ms / 1800) % 6;
    let knueppel = match ms % 5400 {
        0..60 => None,
        60..120 => Some((150, 250)),
        _ => {
            let (dx, dy): (i32, i32) = [(0, -50), (20, -45), (0, -50), (-20, -45), (45, -10), (0, 50)][phase as usize];
            Some(((150 + dx) as u16, (250 + dy) as u16))
        }
    };
    // Rechter Daumen, je Sekunde: umsehen, benutzen, feuern (dabei drehen).
    let (z, runde) = (ms % 1000, ms / 1000);
    let nach_rechts = runde % 7 < 4;
    let rechter = match z {
        0..380 => {
            let x = z / 4;
            Some((if nach_rechts { 440 + x } else { 540 - x } as u16, 180))
        }
        430..520 => Some((600, 241)),
        560..940 => Some((590 + ((z - 560) / 20) as u16, 318)),
        _ => None,
    };
    Input { held: 0, touch: [knueppel, rechter] }
}

#[derive(Debug, Default)]
pub struct Autopilot {
    /// Sekunden im jetzigen Modus.
    zeit: f32,
    modus: Option<Modus>,
    /// Sekunden im Spiel insgesamt (die Eingabe läuft nach dem Menü weiter).
    gespielt: f32,
}

impl Autopilot {
    /// Ein Bild: ersetzt die Berührungen.
    pub fn schritt(&mut self, modus: Modus, dt: f32) -> Input {
        if self.modus != Some(modus) {
            (self.modus, self.zeit) = (Some(modus), 0.0);
        }
        self.zeit += dt;
        if modus == Modus::Spiel {
            self.gespielt += dt;
            return eingabe(self.gespielt);
        }
        // Sonst zweimal je Sekunde kurz tippen: erster Eintrag im Menü (neues
        // Spiel, Episode, leichteste Stufe), „Nein“, Bildmitte.
        let p = match modus {
            Modus::Menue => (320, 128),
            Modus::Frage => (390, 300),
            _ => (320, 180),
        };
        if (0.4..0.5).contains(&(self.zeit % 0.6)) { Input::touch_at(p.0, p.1) } else { Input::default() }
    }
}
