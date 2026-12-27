//! Wann die Anzeige ein Bild beginnt und ob sie es gleich zeigt (H5).
//!
//! Dauert ein Bild samt Eingabe deutlich kürzer als ein Bildwechsel, beginnt
//! es mit dem Wechsel und ist beim nächsten zu sehen: die kürzeste Reaktion.
//! Sonst läuft die Arbeit voraus, und der dritte Bildspeicher gleicht längere
//! Bilder aus. Diesen Vorrat (ein Bildwechsel) gibt es aber nur, wenn das
//! erste Bild einer Bewegung ihn anlegt: Es beginnt mit dem Bildwechsel und
//! wird, falls es knapp fertig wurde, erst beim übernächsten gezeigt. Alle
//! weiteren folgen dann ohne Lücke, jedes zwei Bildwechsel nach der Berührung.
//! Ohne das fehlte in jedem dritten Zug an einem grossen Fenster ein Bild.
//!
//! Was sich ohne Finger bewegt (Übergänge, Übersicht, auslaufende Listen),
//! muss auf niemanden warten: Da läuft die Arbeit immer voraus. Den Vorrat
//! legen die kurzen Bilder an, und einzelne mit bis zu zwei Bildwechseln
//! Arbeit fallen nicht mehr auf. Damit er vom zweiten Bild an da ist (beim
//! Schliessen eines grossen Fensters ist oft gerade das lang), wartet das
//! erste nach einer Pause hier immer.

use crate::flussmesser::{REAKTION, Stempel};

/// So viele Bilder gilt noch, dass eines lang dauerte.
const NACHWIRKEN: u32 = 30;

#[derive(Clone, Copy, Default, Debug)]
pub struct Bildfolge {
    voraus: u32,
}

impl Bildfolge {
    /// Beginnt das nächste Bild erst, wenn das vorige zu sehen ist?
    /// `finger`: Es liegt einer auf.
    pub fn gleich(&self, finger: bool) -> bool {
        finger && self.voraus == 0
    }

    /// Dauert so ein Bild fast einen Bildwechsel (`periode`) oder länger?
    fn lang(arbeit_us: u32, periode_us: u32) -> bool {
        arbeit_us * 4 > periode_us * 3
    }

    /// Das Bild ist fertig, begonnen bei Bildwechsel `beginn`, jetzt ist
    /// `jetzt`: noch einen abwarten, bevor es gezeigt wird?
    pub fn abwarten(s: &Stempel, beginn: u32, jetzt: u32, arbeit_us: u32, periode_us: u32) -> bool {
        // (zu sehen wäre es zwei Bildwechsel nach diesem)
        let spaet = s.beruehrt.is_some_and(|b| jetzt.wrapping_sub(b) + 2 > REAKTION);
        s.nach_pause && (s.beruehrt.is_none() || beginn == jetzt && Self::lang(arbeit_us, periode_us) && !spaet)
    }

    /// Ein Bild mit so viel Arbeit wird gezeigt.
    pub fn gezeigt(&mut self, arbeit_us: u32, periode_us: u32) {
        self.voraus = if Self::lang(arbeit_us, periode_us) { NACHWIRKEN } else { self.voraus.saturating_sub(1) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flussmesser::Flussmesser;

    /// Bildwechsel am Waveshare (µs)
    const T: u32 = 15_140;

    /// Die Schleife der Firmware ohne Hardware: ein Finger zieht `n` Bilder
    /// lang, jedes kostet `kosten(i)`. `neu`: mit [`Bildfolge::abwarten`] und
    /// Beginn beim Bildwechsel.
    fn ziehen(phase: u32, n: u32, neu: bool, kosten: impl FnMut(u32) -> u32) -> Flussmesser {
        bewegen(phase, n, neu, true, kosten)
    }

    /// … oder ohne Finger (und ohne dass eine Berührung wartet).
    fn bewegen(phase: u32, n: u32, neu: bool, finger: bool, mut kosten: impl FnMut(u32) -> u32) -> Flussmesser {
        let nr = |t: u32| t / T;
        let naechster = |t: u32| (nr(t) + 1) * T;
        let (mut t, mut f, mut m) = (100 * T + phase, Bildfolge::default(), Flussmesser::default());
        let (mut letzter, mut vorletzter) = (nr(t) - 5, nr(t) - 6);
        m.nichts_zu_tun();
        if neu {
            t = naechster(t);
        }
        for i in 0..n {
            while nr(t) == if f.gleich(finger) { letzter } else { vorletzter } {
                t = naechster(t);
            }
            let beginn = nr(t);
            if finger {
                m.beruehrung(beginn, true);
            }
            let arbeit = kosten(i);
            t += arbeit;
            let s = m.zusammengesetzt(true);
            if neu && Bildfolge::abwarten(&s, beginn, nr(t), arbeit, T) {
                t = naechster(t);
            }
            while nr(t) == letzter {
                t = naechster(t);
            }
            (vorletzter, letzter) = (letzter, nr(t));
            m.gezeigt(s, letzter + 1, 1, arbeit);
            f.gezeigt(arbeit, T);
            // (Rest der Schleife)
            t += 300;
        }
        m
    }

    /// Gleichverteilt in `0..n`, jedes Mal dieselbe Folge.
    fn wuerfel(mut z: u32) -> impl FnMut(u32) -> u32 {
        move |n| {
            z = z.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (z >> 8) % n
        }
    }

    /// (Züge mit Aussetzer, Berührungen zu spät) in 200 Zügen
    fn zuege(neu: bool, mittel: u32) -> (u32, u32) {
        let w = &mut wuerfel(7);
        let mut summe = (0, 0);
        for _ in 0..200 {
            let phase = w(T);
            // wie am Board gemessen: die ersten Bilder länger (kalter Cache),
            // sonst ±1,2 ms, eines von 30 mit bis zu 3 ms mehr
            let m = ziehen(phase, 93, neu, |i| mittel - 1200 + w(2400) + if i < 3 { 1200 } else { 0 } + if w(30) == 0 { w(3000) } else { 0 });
            summe.0 += u32::from(m.ausgelassen > 0);
            summe.1 += m.zu_spaet;
        }
        summe
    }

    #[test]
    fn grosses_fenster_ziehen_ohne_aussetzer() {
        assert!(zuege(false, 14_200).0 > 15, "ohne den Vorrat fehlt oft ein Bild: {:?}", zuege(false, 14_200));
        assert_eq!(zuege(true, 14_200), (0, 0));
    }

    /// Übersicht öffnen, wie am Waveshare gemessen: im Mittel 9 ms je Bild,
    /// aber zwei hintereinander mit 22 ms.
    #[test]
    fn ohne_finger_gleichen_kurze_bilder_lange_aus() {
        let kosten = |i| if matches!(i, 6 | 7 | 20) { 22_300 } else { 8_500 };
        for phase in (0..T).step_by(500) {
            assert!(bewegen(phase, 40, true, true, kosten).ausgelassen > 0);
            assert_eq!(bewegen(phase, 40, true, false, kosten).ausgelassen, 0, "{phase}");
        }
    }

    /// Ein grosses Fenster schliesst (k41, Waveshare): Auf ein kurzes Bild
    /// folgen lange, das erste davon mit mehr als einem Bildwechsel.
    #[test]
    fn schliessen_ohne_aussetzer() {
        for (erstes, zweites, spaeteres) in [(6_000, 21_100, 15_500), (11_000, 21_100, 13_200), (14_000, 13_200, 21_700), (17_500, 13_200, 20_000)] {
            let kosten = |i| match i {
                0 => erstes,
                1 => zweites,
                6 => spaeteres,
                _ => 13_200,
            };
            for phase in (0..T).step_by(500) {
                assert_eq!(bewegen(phase, 13, true, false, kosten).ausgelassen, 0, "{erstes}, {zweites}, {spaeteres}, {phase}");
            }
        }
    }

    #[test]
    fn kurze_bilder_sind_beim_naechsten_wechsel_da() {
        let m = ziehen(9000, 60, true, |_| 7000);
        assert_eq!((m.ausgelassen, m.reaktion_max, m.zu_spaet), (0, 1, 0));
    }

    #[test]
    fn spaete_antwort_wartet_nicht_noch_laenger() {
        let s = |beruehrt, nach_pause| Stempel { beruehrt, nach_pause };
        assert!(Bildfolge::abwarten(&s(Some(50), true), 50, 50, 14_000, T));
        assert!(Bildfolge::abwarten(&s(None, true), 50, 50, 14_000, T));
        // die Berührung war früher, das Bild ist kurz oder schon zu spät,
        // davor war keine Pause
        assert!(!Bildfolge::abwarten(&s(Some(49), true), 50, 50, 14_000, T));
        assert!(!Bildfolge::abwarten(&s(Some(50), true), 50, 50, 8_000, T));
        assert!(!Bildfolge::abwarten(&s(Some(50), true), 50, 51, 15_900, T));
        assert!(!Bildfolge::abwarten(&s(Some(50), false), 50, 50, 14_000, T));
    }
}
