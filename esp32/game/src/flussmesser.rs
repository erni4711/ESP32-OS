//! Messung eines Ablaufs (H2): Wie viele Bilder kamen, wie viele Bildwechsel
//! des Displays blieben ohne neues Bild, obwohl gezeichnet wurde, und nach wie
//! vielen Bildwechseln ist eine Berührung zu sehen? Gezählt wird in echten
//! Bildwechseln des Panels, nie in Durchschnitten.

/// Was beim Zusammensetzen eines Bildes feststand; geht mit dem Bild mit.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Stempel {
    /// Bildwechsel-Zähler bei der ältesten Berührung, die dieses Bild zeigt.
    pub beruehrt: Option<u32>,
    /// Davor gab es nichts zu zeichnen: Die Lücke zählt nicht als Aussetzer.
    pub nach_pause: bool,
}

/// So viele Bildwechsel darf es vom Eingang der Berührung bis zum Bild dauern.
pub const REAKTION: u32 = 2;
/// Kam so lange kein Bild, hat die Berührung nichts Sichtbares bewirkt.
const OHNE_WIRKUNG: u32 = 60;

#[derive(Clone, Default, Debug)]
pub struct Flussmesser {
    pub bilder: u32,
    /// Bildwechsel ohne neues Bild, während gezeichnet wurde.
    pub ausgelassen: u32,
    /// Grösster Abstand zweier Bilder in Bildwechseln (ohne Pausen).
    pub abstand_max: u32,
    pub arbeit_max_us: u32,
    arbeit_summe_us: u64,
    pub reaktionen: u32,
    pub reaktion_max: u32,
    reaktion_summe: u32,
    /// Berührungen, die später als [`REAKTION`] Bildwechsel zu sehen waren.
    pub zu_spaet: u32,
    letztes: Option<u32>,
    offen: Option<u32>,
    /// `offen` zählt nur ab einem Loslassen
    losgelassen: bool,
    pause: bool,
}

impl Flussmesser {
    /// Eine Berührung kam an (aufgesetzt, bewegt oder losgelassen). `liegt`:
    /// Danach liegt ein Finger auf. Loslassen ändert oft nichts (das Fenster
    /// bleibt, wo es ist): Setzt der Finger wieder auf, zählt es ab da.
    pub fn beruehrung(&mut self, bildwechsel: u32, liegt: bool) {
        match self.offen {
            Some(o) if bildwechsel.wrapping_sub(o) <= OHNE_WIRKUNG && !(liegt && self.losgelassen) => {}
            _ => (self.offen, self.losgelassen) = (Some(bildwechsel), !liegt),
        }
    }

    /// Steht die Antwort auf eine Berührung noch aus?
    pub fn offen(&self) -> bool {
        self.offen.is_some()
    }

    /// Auf die letzte Berührung kommt keine Antwort: Es gab nichts zu zeigen.
    pub fn ohne_wirkung(&mut self) {
        self.offen = None;
    }

    /// Durchgang der Schleife ohne Änderung am Bild.
    pub fn nichts_zu_tun(&mut self) {
        self.pause = true;
    }

    /// Ein neues Bild wurde zusammengesetzt; `antwort`: Darin ist etwas, das
    /// die Antwort auf die Berührung sein kann.
    pub fn zusammengesetzt(&mut self, antwort: bool) -> Stempel {
        Stempel { beruehrt: if antwort { self.offen.take() } else { None }, nach_pause: core::mem::take(&mut self.pause) }
    }

    /// Das Bild mit `s` ist ab Bildwechsel `ab` zu sehen; `teiler`: gewollter
    /// Abstand der Bilder (2 = halbe Bildrate).
    pub fn gezeigt(&mut self, s: Stempel, ab: u32, teiler: u32, arbeit_us: u32) {
        self.bilder += 1;
        self.arbeit_max_us = self.arbeit_max_us.max(arbeit_us);
        self.arbeit_summe_us += u64::from(arbeit_us);
        if let (Some(l), false) = (self.letztes, s.nach_pause) {
            let abstand = ab.wrapping_sub(l);
            self.abstand_max = self.abstand_max.max(abstand);
            self.ausgelassen += abstand.saturating_sub(teiler.max(1));
        }
        self.letztes = Some(ab);
        if let Some(d) = s.beruehrt.map(|b| ab.wrapping_sub(b)).filter(|&d| d <= OHNE_WIRKUNG) {
            self.reaktionen += 1;
            self.reaktion_summe += d;
            self.reaktion_max = self.reaktion_max.max(d);
            self.zu_spaet += u32::from(d > REAKTION);
        }
    }

    pub fn arbeit_mittel_ms(&self) -> f32 {
        self.arbeit_summe_us as f32 / self.bilder.max(1) as f32 / 1000.0
    }

    pub fn reaktion_mittel(&self) -> f32 {
        self.reaktion_summe as f32 / self.reaktionen.max(1) as f32
    }

    /// Neuer Ablauf: Zähler auf null; das zuletzt gezeigte Bild bleibt. Eine
    /// Berührung ohne Wirkung (losgelassen, nichts änderte sich) gehört dem
    /// alten Ablauf.
    pub fn neu(&mut self) {
        *self = Flussmesser { letztes: self.letztes, pause: self.pause, ..Default::default() };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fluessig_ist_null() {
        let mut m = Flussmesser::default();
        for r in 10..70 {
            m.beruehrung(r, true);
            let s = m.zusammengesetzt(true);
            m.gezeigt(s, r + 2, 1, 9000);
        }
        assert_eq!((m.bilder, m.ausgelassen, m.abstand_max, m.reaktion_max, m.zu_spaet), (60, 0, 1, 2, 0));
        assert!((m.arbeit_mittel_ms() - 9.0).abs() < 0.01);
    }

    #[test]
    fn luecke_zaehlt_nur_wenn_gezeichnet_wurde() {
        let mut m = Flussmesser::default();
        let s = m.zusammengesetzt(true);
        m.gezeigt(s, 5, 1, 1000);
        // drei Bildwechsel Abstand, ohne Pause: zwei ausgelassen
        let s = m.zusammengesetzt(true);
        m.gezeigt(s, 8, 1, 40_000);
        assert_eq!((m.ausgelassen, m.abstand_max), (2, 3));
        // lange nichts zu tun: kein Aussetzer
        m.nichts_zu_tun();
        let s = m.zusammengesetzt(true);
        m.gezeigt(s, 500, 1, 1000);
        assert_eq!((m.ausgelassen, m.abstand_max), (2, 3));
        // gewollt halbe Bildrate
        let s = m.zusammengesetzt(true);
        m.gezeigt(s, 502, 2, 1000);
        assert_eq!((m.ausgelassen, m.abstand_max), (2, 3));
    }

    #[test]
    fn langsames_programm_faellt_als_spaete_reaktion_auf() {
        let mut m = Flussmesser::default();
        // Die Schleife hat nichts zu tun, weil das Programm noch zeichnet
        m.beruehrung(100, true);
        for r in 100..105 {
            m.beruehrung(r, true);
            m.nichts_zu_tun();
        }
        let s = m.zusammengesetzt(true);
        m.gezeigt(s, 107, 1, 1000);
        assert_eq!((m.ausgelassen, m.reaktion_max, m.zu_spaet), (0, 7, 1));
        // Berührung ohne Wirkung, viel später ändert sich die Uhr
        m.beruehrung(200, true);
        let s = m.zusammengesetzt(true);
        m.gezeigt(s, 900, 1, 1000);
        assert_eq!((m.reaktionen, m.reaktion_max), (1, 7));
    }

    #[test]
    fn ohne_wirkung_zaehlt_die_naechste_beruehrung_fuer_sich() {
        let mut m = Flussmesser::default();
        m.beruehrung(100, true);
        assert!(m.offen());
        m.ohne_wirkung();
        m.beruehrung(130, true);
        let s = m.zusammengesetzt(true);
        m.gezeigt(s, 132, 1, 1000);
        assert_eq!((m.reaktionen, m.reaktion_max, m.zu_spaet), (1, 2, 0));
    }

    #[test]
    fn ende_des_nachleuchtens_ist_keine_antwort() {
        let mut m = Flussmesser::default();
        m.beruehrung(10, true);
        let s = m.zusammengesetzt(false);
        m.gezeigt(s, 18, 1, 1000);
        assert_eq!((m.reaktionen, m.zu_spaet), (0, 0));
        // die Antwort des Programms danach zählt ab der Berührung
        let s = m.zusammengesetzt(true);
        m.gezeigt(s, 22, 1, 1000);
        assert_eq!((m.reaktion_max, m.zu_spaet), (12, 1));
    }

    #[test]
    fn loslassen_ohne_wirkung_zaehlt_nicht_fuer_den_naechsten_finger() {
        let mut m = Flussmesser::default();
        m.beruehrung(100, false);
        m.beruehrung(101, true);
        m.beruehrung(102, true);
        let s = m.zusammengesetzt(true);
        m.gezeigt(s, 103, 1, 1000);
        assert_eq!((m.reaktion_max, m.zu_spaet), (2, 0));
        // Hat das Loslassen eine Folge, zählt es (Tipp, Schwung)
        m.beruehrung(200, true);
        m.beruehrung(203, false);
        let s = m.zusammengesetzt(true);
        m.gezeigt(s, 205, 1, 1000);
        assert_eq!((m.reaktion_max, m.zu_spaet), (5, 1));
        m.beruehrung(300, false);
        let s = m.zusammengesetzt(true);
        m.gezeigt(s, 304, 1, 1000);
        assert_eq!((m.reaktionen, m.zu_spaet), (3, 2));
    }

    #[test]
    fn neuer_ablauf_und_ueberlauf() {
        let mut m = Flussmesser::default();
        let s = m.zusammengesetzt(true);
        m.gezeigt(s, u32::MAX, 1, 1000);
        m.neu();
        assert_eq!(m.bilder, 0);
        let s = m.zusammengesetzt(true);
        m.gezeigt(s, 1, 1, 1000);
        assert_eq!((m.bilder, m.ausgelassen, m.abstand_max), (1, 1, 2));
    }
}
