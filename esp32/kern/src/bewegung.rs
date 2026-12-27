//! H6: Wie ein Inhalt dem Finger folgt, ausrollt und am Rand nachgibt – eine
//! Achse davon. Rollflächen haben eine ([`crate::rollflaeche`]), Schauflächen
//! zwei ([`crate::schau`]). Alles in Gerätepunkten und Millisekunden.

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Bewegung {
    /// Ein Finger liegt auf und hat noch nichts geschoben.
    Bereit,
    /// Ein Finger schiebt: Versatz beim Greifen, dazu sein Weg.
    Finger { griff: f32, weg: f32 },
    /// Rollt aus bis `ziel`.
    Schwung { ziel: f32, v: f32 },
    /// Zieht sich weich auf `ziel` zurück (Tempo in Gerätepunkten je ms).
    Feder { ziel: f32, v: f32 },
    /// Holt auf, sobald der Inhalt da ist (ohne Schwung losgelassen).
    Nach { ziel: f32 },
    Ruhe,
}

/// Abklingzeit des Schwungs (ms): danach ist das Tempo auf gut ein Drittel.
const TAU: f32 = 325.0;
/// Darunter steht der Inhalt (logische Punkte je ms).
const V_ENDE: f32 = 0.018;
/// Eigenfrequenz der Feder am Rand (je ms), gerade noch ohne Überschwingen.
pub(crate) const FEDER: f32 = 0.0125;
/// So viel gibt der Inhalt am Rand dem Finger nach (Apple: 0,55).
pub(crate) const GUMMI: f32 = 0.55;

/// Messung: So viele Bilder lang wartete ein Inhalt in Bewegung auf sein
/// Programm. Ausgelassen ist dabei keines, zu sehen ist es trotzdem.
pub static GEBREMST: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

#[derive(Clone, Debug)]
pub(crate) struct Achse {
    /// Versatz: genau, und wie er auf dem Schirm steht
    pub ist: f32,
    pub d: i32,
    pub richtung: i32,
    pub bewegung: Bewegung,
    /// Federt und rollt aus (nicht im Stil „KolibriOS“ und in Tests)
    pub weich: bool,
    /// Hier bewegt sich nie etwas (alles ist zu sehen).
    pub fest: bool,
    /// grösster Versatz und Raster der Ruhelage
    pub max: i32,
    raster: i32,
    /// Länge der Sicht
    sicht: i32,
    /// Gerätepunkte je logischem Punkt
    faktor: f32,
    pub feder: f32,
}

impl Achse {
    pub fn neu(d: i32, max: i32, raster: i32, sicht: i32, faktor: f32) -> Achse {
        Achse { ist: d as f32, d, richtung: 0, bewegung: Bewegung::Bereit, weich: false, fest: false, max, raster, sicht, faktor, feder: FEDER }
    }

    /// Hierhin, ohne Bewegung.
    pub fn setzen(&mut self, d: i32) {
        (self.ist, self.d) = (d as f32, d);
    }

    pub fn ruht(&self) -> bool {
        self.bewegung == Bewegung::Ruhe
    }

    pub fn gegriffen(&self) -> bool {
        matches!(self.bewegung, Bewegung::Finger { .. })
    }

    /// Bewegt sich etwas von selbst, das ein Finger anhalten kann? (Was nur
    /// noch einrastet, sieht niemand: Dort gilt ein Tipp. Wer gerade mit
    /// Schwung über den Rand fährt, ist auch nah am Ziel, federt aber noch
    /// um v / (e · Feder) hinaus.)
    pub fn laeuft(&self) -> bool {
        match self.bewegung {
            Bewegung::Schwung { .. } | Bewegung::Nach { .. } => true,
            Bewegung::Feder { ziel, v } => (self.ist - ziel).abs().max(v.abs() / (self.feder * core::f32::consts::E)) > 3.0,
            _ => false,
        }
    }

    /// Versatz auf `neu`, soweit der Inhalt da ist (`grenzen`): Vor einer
    /// Lücke wird er langsamer, statt anzustossen. Liefert, in welche Richtung
    /// er weiter wollte (−1, 1; 0 = er ist da).
    fn schieben(&mut self, neu: f32, (oben, unten): (f32, f32)) -> i32 {
        let sanft = |weg: f32, frei: f32| if frei == f32::MAX || self.weich && weg <= frei * 0.5 { weg } else if self.weich { weg.min((frei * 0.5).max(1.0)).min(frei.max(0.0)) } else { weg.min(frei.max(0.0)) };
        let soll = neu - self.ist;
        let weg = if soll > 0.0 {
            sanft(soll, if unten == f32::MAX { unten } else { unten - self.ist })
        } else {
            -sanft(-soll, if oben == f32::MIN { f32::MAX } else { self.ist - oben })
        };
        if weg != 0.0 {
            self.richtung = if weg > 0.0 { 1 } else { -1 };
        }
        self.ist += weg;
        self.d = self.ist.round() as i32;
        if weg == soll { 0 } else { soll.signum() as i32 }
    }

    /// Weg `x` des Fingers über den Rand hinaus: Der Inhalt gibt immer
    /// weniger nach.
    fn gummi(&self, x: f32) -> f32 {
        let h = self.sicht as f32;
        (1.0 - 1.0 / (x * GUMMI / h + 1.0)) * h
    }
    fn gummi_zurueck(&self, y: f32) -> f32 {
        let h = self.sicht as f32;
        (1.0 / (1.0 - (y / h).min(0.95)) - 1.0) * h / GUMMI
    }

    /// Versatz, den der Finger will.
    fn vom_finger(&self, roh: f32) -> f32 {
        let max = self.max as f32;
        if self.fest {
            0.0
        } else if !self.weich {
            roh.clamp(0.0, max)
        } else if roh < 0.0 {
            -self.gummi(-roh)
        } else if roh > max {
            max + self.gummi(roh - max)
        } else {
            roh
        }
    }

    /// Ein Finger greift den Inhalt, wo er gerade ist; er ist schon um `weg`
    /// gewischt, ohne dass sich etwas bewegt hat.
    pub fn greifen(&mut self, weg: f32) {
        let max = self.max as f32;
        let griff = if self.ist < 0.0 {
            -self.gummi_zurueck(-self.ist)
        } else if self.ist > max {
            max + self.gummi_zurueck(self.ist - max)
        } else {
            self.ist
        };
        self.bewegung = Bewegung::Finger { griff: griff - weg, weg };
        self.feder = FEDER;
    }

    /// Liegt ein Finger auf?
    pub fn liegt(&self) -> bool {
        matches!(self.bewegung, Bewegung::Bereit | Bewegung::Finger { .. })
    }

    /// Versatz, zu dem ihn der Finger ohne Ränder zöge.
    pub fn gezogen(&self) -> Option<f32> {
        if let Bewegung::Finger { griff, weg } = self.bewegung { Some(griff + weg) } else { None }
    }

    /// Der Finger ist seit dem Aufsetzen `weg` gewischt.
    pub fn ziehen(&mut self, weg: f32) {
        if let Bewegung::Finger { weg: w, .. } = &mut self.bewegung {
            *w = weg;
        }
    }

    /// Wie weit der Finger über das Ende hinaus zieht (vor dem Anfang
    /// negativ).
    pub fn ueber(&self) -> f32 {
        self.gezogen().map_or(0.0, |roh| roh - roh.clamp(0.0, self.max as f32))
    }

    /// Steht er (fast) dort, wo sein Inhalt hingehört, nicht über den Rand
    /// gezogen?
    pub fn drin(&self) -> bool {
        (self.ist - self.ist.clamp(0.0, self.max as f32)).abs() <= 3.0
    }

    /// Nächste Ruhelage bei `x`.
    pub fn ruhelage(&self, x: f32) -> f32 {
        let r = self.raster as f32;
        ((x / r).round() * r).clamp(0.0, self.max as f32)
    }

    /// Anhalten, wo er ist.
    pub fn anhalten(&mut self) {
        self.ist = self.ruhelage(self.ist);
        self.d = self.ist as i32;
        self.bewegung = Bewegung::Ruhe;
    }

    /// Der Finger lässt los, mit dem Tempo `v`.
    pub fn los(&mut self, v: f32) {
        let Bewegung::Finger { griff, weg } = self.bewegung else { return };
        let soll = self.vom_finger(griff + weg);
        let max = self.max as f32;
        if !self.weich || self.fest {
            self.bewegung = Bewegung::Nach { ziel: self.ruhelage(soll) };
            return;
        }
        let v_ende = V_ENDE * self.faktor;
        // was der Finger voraus ist, holt der Schwung noch auf
        let v = if v == 0.0 { 0.0 } else { v + (soll - self.ist) / TAU };
        self.bewegung = if !(0.0..=max).contains(&self.ist) || v.abs() <= v_ende {
            Bewegung::Feder { ziel: self.ruhelage(soll), v }
        } else {
            // so weit, dass er genau in einer Ruhelage stehen bleibt
            let r = self.raster as f32;
            let ziel = ((self.ist + (v - v.signum() * v_ende) * TAU) / r).round() * r;
            Bewegung::Schwung { ziel, v }
        };
    }

    /// Eine Zeit `dt` weiter; `grenzen`: So weit lässt sich der Versatz jetzt
    /// schieben. Liefert, in welche Richtung er weiter wollte (−1, 0, 1).
    pub fn weiter(&mut self, dt: f32, grenzen: (f32, f32)) -> i32 {
        let v_ende = V_ENDE * self.faktor;
        let max = self.max as f32;
        match self.bewegung {
            Bewegung::Bereit | Bewegung::Ruhe => 0,
            Bewegung::Finger { griff, weg } => self.schieben(self.vom_finger(griff + weg), grenzen),
            Bewegung::Nach { ziel } => {
                let gebremst = self.schieben(ziel, grenzen);
                if self.ist == ziel {
                    self.bewegung = Bewegung::Ruhe;
                }
                gebremst
            }
            Bewegung::Schwung { ziel, .. } if dt > 0.0 => {
                // Beim Abklingen hängt das Tempo nur vom Weg ab, der noch
                // fehlt: Wer unterwegs warten muss, verliert keinen Schwung.
                let rest = ziel - self.ist;
                let v = rest / TAU + rest.signum() * v_ende;
                let weg = v * TAU * (1.0 - (-dt / TAU).exp());
                let gebremst = self.schieben(if weg.abs() >= rest.abs() { ziel } else { self.ist + weg }, grenzen);
                self.bewegung = if !(0.0..=max).contains(&self.ist) {
                    // über den Rand: Die Feder fängt ihn auf
                    Bewegung::Feder { ziel: self.ist.clamp(0.0, max), v }
                } else if self.ist == ziel {
                    Bewegung::Ruhe
                } else {
                    Bewegung::Schwung { ziel, v }
                };
                gebremst
            }
            Bewegung::Feder { ziel, v } if dt > 0.0 => {
                let x = self.ist - ziel;
                let ab = (-self.feder * dt).exp();
                let c = v + self.feder * x;
                let (x1, v1) = ((x + c * dt) * ab, (v - self.feder * c * dt) * ab);
                let still = x1.abs() < 0.5 && v1.abs() < 0.05;
                let gebremst = self.schieben(if still { ziel } else { ziel + x1 }, grenzen);
                self.bewegung = if still && self.ist == ziel { Bewegung::Ruhe } else { Bewegung::Feder { ziel, v: v1 } };
                gebremst
            }
            _ => 0,
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    /// Ein Finger hält den Inhalt an, solange er sich sichtbar bewegt: beim
    /// Ausrollen, während er über den Rand fährt (auch gleich dahinter) und
    /// auf dem Weg zurück. Erst die letzten drei Punkte gelten als Ruhe.
    #[test]
    fn am_rand_laesst_er_sich_immer_anhalten() {
        for dt in [1.0, 4.0, 16.0] {
            let mut a = Achse::neu(900, 1000, 1, 200, 1.0);
            a.weich = true;
            a.greifen(0.0);
            a.los(1.5);
            let mut bilder = Vec::new();
            while !a.ruht() {
                bilder.push((a.ist, a.laeuft()));
                a.weiter(dt, (f32::MIN, f32::MAX));
            }
            let weit = bilder.iter().fold(0.0f32, |m, b| m.max(b.0));
            assert!(weit > 1010.0, "federt nicht: {weit}");
            // (von hier an bleibt er bei drei Punkten)
            let nah = bilder.iter().rposition(|b| (b.0 - 1000.0).abs() > 3.0).unwrap();
            assert!(bilder[..=nah].iter().all(|b| b.1), "{dt} ms: {:?}", &bilder[..=nah]);
            assert!(!bilder[nah + 1..].iter().any(|b| b.1), "{dt} ms: {:?}", &bilder[nah + 1..]);
        }
    }
}
