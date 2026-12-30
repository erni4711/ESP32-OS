//! Auflösung und Takt eines Spiels aus der gemessenen Bildzeit wählen.
//!
//! Schwankt ein Spiel zwischen jedem und jedem zweiten Bildwechsel, ruckelt
//! es; läuft es fest auf einer Stufe, die es sicher hält, nicht. Darum gibt
//! jedes Spiel eine Leiter von Stufen vor (beste zuerst), und die Wahl geht
//! sie hinunter, sobald die Zeit knapp wird, und nur mit Reserve wieder
//! hinauf. Damit nichts flattert:
//!
//! * hinunter erst, wenn Bilder wirklich ausfallen: Einzelne lange fängt der
//!   dritte Bildspeicher ab, und auch ein einmaliger Hänger (ein Level lädt)
//!   sagt nichts über die Stufe,
//! * hinauf erst, wenn die nächste Stufe nach Rechnung deutlich passt, und
//!   zwar einige Sekunden lang,
//! * war der Aufstieg falsch, wartet der nächste Versuch doppelt so lange,
//! * nach jedem Wechsel zählen zwei Bilder nicht: Das erste war schon mit der
//!   alten Stufe unterwegs, das zweite füllt noch den Cache.

/// Eine Stufe: wie gross die Szene gerendert wird, wie viele Bildwechsel
/// jedes Bild zu sehen ist, und wie weit das Spiel sehen lässt (Prozent, nur
/// für Spiele mit Sichtweite).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stufe {
    pub szene: (usize, usize),
    pub teiler: u32,
    pub sicht: u32,
}

impl Stufe {
    pub const fn neu(w: usize, h: usize, teiler: u32) -> Self {
        Self { szene: (w, h), teiler, sicht: 100 }
    }

    pub const fn sicht(self, sicht: u32) -> Self {
        Self { sicht, ..self }
    }

    fn flaeche(&self) -> f32 {
        (self.szene.0 * self.szene.1) as f32
    }
}

/// Über so viele Bilder muss die Arbeit im Mittel in die Zeit passen.
const FENSTER: u32 = 32;
/// Um so viel zu lang ist gleich zu lang. Darunter fällt höchstens jedes
/// zwanzigste Bild aus: Das zeigt sich an den Ausfällen, und oft ist die volle
/// Stelle vorher vorbei (K366: Vorspann mit 17,3 von 18,2 ms, kein Ausfall,
/// trotzdem ging es auf die halbe Rate).
const ZU_LANG: f32 = 1.05;
/// So viele Ausfälle sind zu viel. Jedes Bild ohne Ausfall lässt einen
/// Teil davon vergessen: Einer je hundert Bilder ist erlaubt.
const ZU_VIEL: f32 = 3.5;
const VERGESSEN: f32 = 0.01;
/// … wenn es darunter nur seltener Bilder gibt: Das kostet jedes zweite Bild,
/// und zwar sekundenlang, ein Ausfall nur eines. (Pudding PANIK am Waveshare:
/// Eine Explosion mit 4 Ausfällen brachte 5 s mit 27 statt 55 Bildern, K366.)
/// Fällt dauernd jedes zehnte Bild aus, geht es nach gut 4 s hinunter, und
/// nach [`FENSTER`] Bildern, wenn die Arbeit [`ZU_LANG_TAKT`]-mal zu lang ist.
const ZU_VIEL_TAKT: f32 = 12.0;
const VERGESSEN_TAKT: f32 = 0.05;
const ZU_LANG_TAKT: f32 = 1.2;
/// Ein einzelnes Bild zählt höchstens als so viele Ausfälle.
const HOECHSTENS: u32 = 2;
/// Aufstieg nur, wenn dort höchstens dieser Anteil gebraucht wird.
const RESERVE: f32 = 0.86;
/// Dieselbe Szene, nur öfter: Die Zeit ist gemessen, nicht geschätzt.
const RESERVE_GEMESSEN: f32 = 0.95;
/// So lange (s) muss es dafür reichen, und höchstens so lange nach
/// misslungenen Versuchen.
const WARTEN: f32 = 4.0;
const WARTEN_MAX: f32 = 64.0;
/// Bilder nach einem Wechsel, die nicht zählen.
const AUSSETZEN: u32 = 2;

#[derive(Clone, Debug)]
pub struct Taktwahl {
    stufen: alloc::vec::Vec<Stufe>,
    jetzt: usize,
    bilder: u32,
    /// Arbeit an diesen Bildern (ms)
    summe: f32,
    /// So weit (ms) hinkt die Szene dem Bildschirm hinterher.
    rueckstand: f32,
    ausfaelle: f32,
    /// Sekunden mit genug Luft für die nächstbessere Stufe.
    luft: f32,
    warten: f32,
    /// Sekunden seit dem letzten Aufstieg.
    oben_seit: f32,
    /// So viele Bilder zählen noch nicht.
    aussetzen: u32,
    fest: bool,
}

impl Taktwahl {
    /// Beginnt auf der besten Stufe. `stufen` ist nicht leer, beste zuerst.
    pub fn neu(stufen: alloc::vec::Vec<Stufe>) -> Self {
        assert!(!stufen.is_empty(), "keine Stufe");
        Self { stufen, jetzt: 0, bilder: 0, summe: 0.0, rueckstand: 0.0, ausfaelle: 0.0, luft: 0.0, warten: WARTEN, oben_seit: f32::MAX, aussetzen: 0, fest: false }
    }

    /// Messung am Board: Stufe `n` (0 = beste) festhalten.
    pub fn festhalten(&mut self, n: usize) {
        self.jetzt = n.min(self.stufen.len() - 1);
        self.fest = true;
    }

    pub fn stufe(&self) -> Stufe {
        self.stufen[self.jetzt]
    }

    pub fn nummer(&self) -> usize {
        self.jetzt
    }

    /// Nach jedem Bild: `arbeit` = Zeit für das Bild ohne Warten auf den
    /// Bildwechsel, `szene` = davon das Zeichnen der Szene (hängt an der
    /// Auflösung), `periode` = ein Bildwechsel; alles in Millisekunden.
    /// true: Stufe gewechselt.
    pub fn bild(&mut self, arbeit: f32, szene: f32, periode: f32) -> bool {
        if self.fest {
            return false;
        }
        let s = self.stufe();
        let frist = periode * s.teiler as f32;
        let sekunden = frist * 0.001;
        self.oben_seit += sekunden;
        if self.aussetzen > 0 {
            self.aussetzen -= 1;
            return false;
        }
        self.bilder += 1;
        self.summe += arbeit.min(2.0 * frist);
        self.rueckstand = (self.rueckstand + arbeit - frist).max(0.0);
        let nur_takt = self.stufen.get(self.jetzt + 1).is_some_and(|n| (n.szene, n.sicht) == (s.szene, s.sicht));
        let (zu_viel, vergessen, zu_lang) =
            if nur_takt { (ZU_VIEL_TAKT, VERGESSEN_TAKT, ZU_LANG_TAKT) } else { (ZU_VIEL, VERGESSEN, ZU_LANG) };
        self.ausfaelle = (self.ausfaelle - vergessen).max(0.0);
        let mut weg = 0;
        // Einen Bildwechsel Vorsprung hält der dritte Bildspeicher: Das vorige
        // Bild steht schon bereit, wenn dieses beginnt.
        while self.rueckstand > periode {
            // (der Bildschirm wartet nicht: Ein Ausfall holt den Rückstand auf)
            self.rueckstand = (self.rueckstand - frist).max(0.0);
            weg += 1;
        }
        self.ausfaelle += weg.min(HOECHSTENS) as f32;
        let dauernd = self.bilder >= FENSTER && self.summe > frist * zu_lang * self.bilder as f32;
        // Nach unten: sofort, wenn genug Bilder ausfielen.
        if (dauernd || self.ausfaelle > zu_viel) && self.jetzt + 1 < self.stufen.len() {
            // Eben erst aufgestiegen: Das war zu früh.
            self.warten = if self.oben_seit < 3.0 * WARTEN { (self.warten * 2.0).min(WARTEN_MAX) } else { WARTEN };
            return self.wechseln(self.jetzt + 1);
        }
        if self.bilder >= FENSTER {
            (self.bilder, self.summe) = (0, 0.0);
        }
        let Some(besser) = self.jetzt.checked_sub(1).map(|i| self.stufen[i]) else { return false };
        // Was dort zu erwarten ist: Zeichnen wächst zur Hälfte mit der Fläche
        // (die Dreiecke bleiben gleich viele; Pudding PANIK am Guition: 1,2-mal
        // so lang bei 1,5-mal so vielen Punkten); mehr Sicht heisst mehr Welt (Fläche des Kreises) für alles Übrige.
        let sicht = besser.sicht as f32 / s.sicht as f32;
        let erwartet = szene * (0.5 + 0.5 * besser.flaeche() / s.flaeche()) + (arbeit - szene).max(0.0) * sicht * sicht;
        let gemessen = (besser.szene, besser.sicht) == (s.szene, s.sicht);
        if erwartet < periode * besser.teiler as f32 * if gemessen { RESERVE_GEMESSEN } else { RESERVE } {
            self.luft += sekunden;
        } else {
            self.luft = (self.luft - 4.0 * sekunden).max(0.0);
        }
        if self.luft < self.warten {
            return false;
        }
        self.oben_seit = 0.0;
        self.wechseln(self.jetzt - 1)
    }

    fn wechseln(&mut self, n: usize) -> bool {
        self.jetzt = n;
        (self.bilder, self.summe, self.rueckstand, self.ausfaelle) = (0, 0.0, 0.0, 0.0);
        (self.luft, self.aussetzen) = (0.0, AUSSETZEN);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    const P66: f32 = 15.14;

    fn leiter() -> Taktwahl {
        Taktwahl::neu(vec![Stufe::neu(640, 360, 1), Stufe::neu(512, 288, 1), Stufe::neu(640, 360, 2)])
    }

    /// Bildzeit einer Szene: `rechnen` fest, `zeichnen` bei 640×360.
    fn lauf(t: &mut Taktwahl, rechnen: f32, zeichnen: f32, bilder: usize, unruhe: f32) -> u32 {
        let mut wechsel = 0;
        for i in 0..bilder {
            let z = zeichnen * t.stufe().flaeche() / (640.0 * 360.0);
            let u = if i % 7 == 0 { unruhe } else { 0.0 };
            wechsel += u32::from(t.bild(rechnen + z + u, z, P66));
        }
        wechsel
    }

    #[test]
    fn leichtes_bleibt_oben() {
        let mut t = leiter();
        assert_eq!(lauf(&mut t, 4.0, 7.0, 10_000, 2.0), 0);
        assert_eq!(t.nummer(), 0);
    }

    #[test]
    fn ein_einzelnes_langes_bild_aendert_nichts() {
        let mut t = leiter();
        for i in 0..10_000 {
            t.bild(if i % 100 == 0 { 24.0 } else { 11.0 }, 7.0, P66);
        }
        assert_eq!(t.nummer(), 0);
    }

    /// Guition, 26.12.: Pudding PANIK hielt 640×384 in vollem Takt; ein Bild
    /// von 61 ms (neues Level) und einige von 16,7 bei 16,5 warfen es auf die
    /// kleine Szene und dann in den halben Takt, ohne dass etwas ausfiel.
    #[test]
    fn was_der_dritte_bildspeicher_auffaengt_zaehlt_nicht() {
        const P60: f32 = 16.54;
        let mut t = Taktwahl::neu(vec![Stufe::neu(640, 384, 1), Stufe::neu(512, 320, 1), Stufe::neu(640, 384, 2)]);
        for i in 0..60 * 60 {
            let ms = if i % 600 == 300 { 61.5 } else if i % 8 == 0 { 17.4 } else { 14.0 };
            assert!(!t.bild(ms, 9.6, P60), "Bild {i}");
        }
        // Fällt dauernd etwas aus, geht es hinunter, auch wenn das Mittel passt
        let n = (0..600).find(|i| t.bild(if i % 20 == 0 { 45.0 } else { 13.0 }, 9.6, P60)).unwrap();
        assert!((20..100).contains(&n), "nach {n} Bildern");
        // Von der kleinen Szene mit gemessenen Werten wieder hinauf
        assert_eq!(t.nummer(), 1);
        assert!((0..60 * 20).any(|_| t.bild(11.5, 7.7, P60)));
        assert_eq!(t.nummer(), 0);
    }

    #[test]
    fn schweres_geht_schnell_hinunter_und_bleibt() {
        let mut t = leiter();
        // 6 + 10,5 ms passt nicht in 15,14; 6 + 6,7 in 512×288 schon.
        assert_eq!(lauf(&mut t, 6.0, 10.5, 40, 0.0), 1);
        assert_eq!(t.stufe(), Stufe::neu(512, 288, 1));
        assert_eq!(lauf(&mut t, 6.0, 10.5, 20_000, 1.0), 0, "kein Hin und Her");
        // Noch schwerer: fester halber Takt.
        lauf(&mut t, 14.0, 9.5, 40, 0.0);
        assert_eq!(t.stufe().teiler, 2);
        // Wieder leicht: nach ein paar Sekunden ganz hinauf.
        lauf(&mut t, 3.0, 7.0, 1500, 0.0);
        assert_eq!(t.nummer(), 0);
    }

    /// Eine kurze volle Stelle knapp über der Zeit kostet ein, zwei Bilder,
    /// der halbe Takt dagegen jedes zweite, und das sekundenlang.
    #[test]
    fn knapp_zu_lang_zaehlt_erst_wenn_es_dauert() {
        let mut t = leiter();
        for _ in 0..20 {
            assert_eq!(lauf(&mut t, 6.0, 9.4, 60, 0.0) + lauf(&mut t, 6.0, 8.0, 200, 0.0), 0);
        }
        let n = (0..1000).find(|_| t.bild(15.6, 9.6, P66)).unwrap();
        assert!((60..400).contains(&n), "nach {n} Bildern");
    }

    /// Waveshare, 30.12.: zwei echte Ausfälle in einer Sekunde, danach wieder
    /// Luft. Mit nur einem halben Bildwechsel Vorsprung gerechnet waren es
    /// vier, und das Spiel lief fünf Sekunden im halben Takt.
    #[test]
    fn zwei_ausfaelle_sind_noch_kein_grund() {
        const P55: f32 = 18.17;
        let mut t = Taktwahl::neu(vec![Stufe::neu(640, 360, 1), Stufe::neu(640, 360, 2)]);
        for i in 0..5000 {
            let ms = if (1000..1016).contains(&i) { if i % 2 == 0 { 23.3 } else { 19.0 } } else { 15.6 };
            assert!(!t.bild(ms, 11.0, P55), "Bild {i}");
        }
    }

    /// Nach dem Wechsel kommt noch ein Bild der alten Stufe an, das nächste
    /// läuft kalt: Beide dürfen die neue Stufe nicht belasten.
    /// K366: Ein paar Ausfälle hintereinander (eine Explosion) sind besser als
    /// Sekunden mit halb so vielen Bildern. Gibt es darunter eine kleinere
    /// Szene mit demselben Takt, geht es wie bisher gleich dorthin.
    #[test]
    fn eine_volle_stelle_halbiert_den_takt_nicht() {
        const P55: f32 = 1000.0 / 55.0;
        let voll = |szene: (usize, usize)| {
            let mut t = Taktwahl::neu(alloc::vec![Stufe::neu(640, 360, 1), Stufe::neu(szene.0, szene.1, if szene.0 == 640 { 2 } else { 1 })]);
            (0..50).for_each(|_| assert!(!t.bild(15.8, 11.0, P55)));
            (0..18).any(|_| t.bild(23.3, 13.0, P55))
        };
        assert!(!voll((640, 360)), "wegen einer vollen Stelle halb so viele Bilder");
        assert!(voll((512, 288)));
        // Dauert es an, geht es trotzdem hinunter
        let mut t = Taktwahl::neu(alloc::vec![Stufe::neu(640, 360, 1), Stufe::neu(640, 360, 2)]);
        let n = (1..400).find(|_| t.bild(23.0, 11.0, P55)).unwrap();
        assert!(n < 70, "nach {n} Bildern");
        // … bei jedem zehnten Bild erst nach einigen Sekunden
        let mut t = Taktwahl::neu(alloc::vec![Stufe::neu(640, 360, 1), Stufe::neu(640, 360, 2)]);
        let n = (1..1000).find(|_| t.bild(20.0, 11.0, P55)).unwrap();
        assert!((200..300).contains(&n), "nach {n} Bildern");
    }

    #[test]
    fn die_ersten_bilder_nach_einem_wechsel_zaehlen_nicht() {
        let mut t = leiter();
        // (5 ms zu lang: Vier Ausfälle sind nach dreizehn Bildern erreicht)
        let bis = |t: &mut Taktwahl, ms: f32| (1..100).find(|_| t.bild(ms, 9.5, P66)).unwrap();
        assert_eq!(bis(&mut t, 20.0), 13);
        assert_eq!(t.nummer(), 1);
        // zwei lange Nachzügler zählen nicht
        for _ in 0..2 {
            assert!(!t.bild(90.0, 9.5, P66));
        }
        assert_eq!(bis(&mut t, 20.0), 13, "ab dem dritten Bild zählt es wieder");
        assert_eq!(t.nummer(), 2);
    }

    /// Eine Last, bei der die Rechnung aufgeht, die Wirklichkeit aber nicht:
    /// Versuche werden seltener, statt zu flattern.
    #[test]
    fn misslungene_versuche_werden_seltener() {
        let mut t = Taktwahl::neu(vec![Stufe::neu(640, 360, 1), Stufe::neu(512, 288, 1)]);
        let mut wechsel = vec![];
        for i in 0..66 * 300 {
            let ms = if t.nummer() == 0 { 16.0 } else { 9.0 };
            if t.bild(ms, 1.0, P66) && t.nummer() == 0 {
                wechsel.push(i);
            }
        }
        assert!(wechsel.len() <= 8, "{} Versuche in 5 min", wechsel.len());
        let (a, b) = (wechsel[1] - wechsel[0], wechsel[wechsel.len() - 1] - wechsel[wechsel.len() - 2]);
        assert!(b > 4 * a, "Abstand wächst ({a} → {b})");
    }

    #[test]
    fn weniger_sicht_vor_weniger_takt() {
        let mut t = Taktwahl::neu(vec![Stufe::neu(640, 360, 2), Stufe::neu(640, 360, 2).sicht(80)]);
        for _ in 0..40 {
            t.bild(32.0, 8.0, P66);
        }
        assert_eq!(t.stufe().sicht, 80);
        // 20 ms bei 80 % Sicht sind über 31 bei 100 %: bleibt.
        for _ in 0..5000 {
            assert!(!t.bild(24.0, 6.0, P66));
        }
        t.festhalten(0);
        assert!(!t.bild(99.0, 6.0, P66));
        assert_eq!(t.nummer(), 0);
    }
}
