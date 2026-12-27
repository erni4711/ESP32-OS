//! Weiche Blende: Wie stark ein Bild deckt, das gerade erscheint oder
//! verschwindet.
//!
//! Kleine Flächen decken überall gleich und werden von Bild zu Bild
//! deutlicher. Auf grossen (ein fast bildschirmfüllendes Fenster auf dem
//! Waveshare) müsste dafür jeder Punkt in jedem Bild zweimal aus dem PSRAM
//! kommen – mehr, als zwischen zwei Bildwechseln Zeit ist. Dort läuft eine
//! breite, weiche Kante über die Fläche: Davor steht das Alte, dahinter das
//! Neue, und nur in der Kante mischt sich beides.

use crate::grafik::Clip;
use crate::mass::Mass;

/// Ab so vielen Gerätepunkten läuft die Kante, statt dass alles auf einmal
/// blendet.
const GROSS: i64 = 460_000;
/// Um so viel ist die erste Stufe weiter, damit gleich etwas zu sehen ist
/// (ein Bildwechsel).
pub(crate) const VORSPRUNG_NS: u64 = 16_000_000;
/// So weit geht ein Übergang von einem Bild zum nächsten höchstens.
const SCHRITT_NS: u64 = 18_000_000;

/// Uhr eines Übergangs. Kommt ein Bild zu spät, geht sie langsamer: Sonst
/// spränge die Bewegung, und weil das nächste Bild dann ein grösseres Stück
/// nachholen müsste, käme es erst recht zu spät.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Uhr {
    beginn: u64,
    seit: u64,
    zuletzt: u64,
}

impl Uhr {
    /// Sie steht zu Beginn schon bei `vorsprung`.
    pub(crate) fn neu(jetzt: u64, vorsprung: u64) -> Uhr {
        Uhr { beginn: jetzt, seit: jetzt.saturating_sub(vorsprung), zuletzt: jetzt }
    }

    /// Vor jedem Bild: wie weit der Übergang ist.
    pub(crate) fn weiter(&mut self, jetzt: u64) -> u64 {
        let weg = jetzt.saturating_sub(self.zuletzt);
        // (geht es wirklich nur langsam voran, dauert er höchstens dreimal so lang)
        self.seit += weg - weg.min(SCHRITT_NS.max(weg / 3));
        self.zuletzt = jetzt;
        jetzt.saturating_sub(self.seit)
    }

    /// Wirklich vergangene Zeit in ms (Messung).
    pub(crate) fn dauer(&self) -> u32 {
        (self.zuletzt.saturating_sub(self.beginn) / 1_000_000).min(0xFFFF) as u32
    }
}

/// Achtelstufen, von Zeile zu Zeile gegeneinander versetzt: so sind es für
/// das Auge vier Mal so viele.
const MUSTER: [i32; 4] = [0, 2, 1, 3];

/// Wohin die Kante läuft.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Richtung {
    Runter,
    Hoch,
    Rechts,
    Links,
}

impl Richtung {
    /// Dorthin, wohin sich das alte Bild um `weg` entfernt.
    pub(crate) fn von_weg((x, y): (i32, i32)) -> Richtung {
        match (x, y) {
            (0, y) if y < 0 => Richtung::Hoch,
            (0, _) => Richtung::Runter,
            (x, _) if x < 0 => Richtung::Links,
            _ => Richtung::Rechts,
        }
    }
}

/// Die Kante in Gerätepunkten des Schirms.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Kante {
    richtung: Richtung,
    /// Erster Punkt der Fläche in dieser Richtung und ihre Länge.
    ab: i32,
    laenge: i32,
    /// Breite der Kante, und wie weit ihr vorderes Ende gekommen ist.
    breite: i32,
    vorn: i32,
    /// Das Bild ist das alte: Es deckt vor der Kante.
    alt: bool,
}

/// Deckung eines Bilds in 32steln.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Deckung {
    Gleich(i32),
    Laeuft(Laeuft),
}

/// (von aussen nicht zu bauen: [`Deckung::kante`])
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Laeuft(Kante);

impl Kante {
    /// Weg vom Anfang der Fläche bis zum Punkt (`x`, `y`).
    fn weg(&self, x: i32, y: i32) -> i32 {
        let d = match self.richtung {
            Richtung::Runter => y - self.ab,
            Richtung::Hoch => self.ab - y,
            Richtung::Rechts => x - self.ab,
            Richtung::Links => self.ab - x,
        };
        // (eine Gruppe am Rand beginnt vielleicht davor)
        d.clamp(0, self.laenge - 1)
    }

    /// So viele Punkte nebeneinander decken gleich (quer).
    fn gruppe(&self) -> i32 {
        if self.quer() { 8 } else { 1 }
    }

    fn quer(&self) -> bool {
        matches!(self.richtung, Richtung::Rechts | Richtung::Links)
    }

    /// Deckung auf dem Weg `d` in einer Zeile mit diesem Muster, in Vierteln.
    fn auf(&self, d: i32, muster: i32) -> i32 {
        let neu = (((self.vorn - d) * 32 / self.breite + muster) >> 2).clamp(0, 8) * 4;
        if self.alt { 32 - neu } else { neu }
    }

    /// Der Teil von `r` (logisch), dessen Punkte zwischen den Wegen `von` und
    /// `bis` liegen.
    fn streifen(&self, r: Clip, m: Mass, von: i32, bis: i32) -> Clip {
        let g = m.clip(r);
        let s = match self.richtung {
            Richtung::Runter => Clip { y0: g.y0.max(self.ab + von), y1: g.y1.min(self.ab + bis), ..g },
            Richtung::Hoch => Clip { y0: g.y0.max(self.ab - bis + 1), y1: g.y1.min(self.ab - von + 1), ..g },
            Richtung::Rechts => Clip { x0: g.x0.max(self.ab + von), x1: g.x1.min(self.ab + bis), ..g },
            Richtung::Links => Clip { x0: g.x0.max(self.ab - bis + 1), x1: g.x1.min(self.ab - von + 1), ..g },
        };
        if s.leer() { Clip { x0: 0, y0: 0, x1: 0, y1: 0 } } else { m.clip_logisch(s) }
    }
}

impl Deckung {
    /// Läuft auf der Fläche `r` (logisch) eine Kante?
    pub(crate) fn gross(r: Clip) -> bool {
        crate::mass::display().clip(r).flaeche() >= GROSS
    }

    /// Wie lange der Übergang auf der Fläche `r` läuft, der auf einer kleinen
    /// `klein` braucht. Drei Bildspeicher gehen reihum: Jedes Bild zeichnet
    /// die Kante und den Weg der letzten drei Schritte. In gut 100 ms wäre
    /// das auf einer grossen Fläche fast alles, in der doppelten Zeit ist es
    /// gut die Hälfte, und das Auge sieht doppelt so viele Schritte.
    pub(crate) fn dauer(r: Clip, klein: u64) -> u64 {
        if Deckung::gross(r) { (klein * 2).min(240_000_000).max(klein) } else { klein }
    }

    /// Eine Kante über `r` nach `t` von `dauer`; `alt` = für das Bild, das
    /// verschwindet.
    pub(crate) fn kante(r: Clip, richtung: Richtung, t: u64, dauer: u64, alt: bool) -> Deckung {
        let g = crate::mass::display().clip(r);
        let (ab, laenge) = match richtung {
            Richtung::Runter => (g.y0, g.y1 - g.y0),
            Richtung::Hoch => (g.y1 - 1, g.y1 - g.y0),
            Richtung::Rechts => (g.x0, g.x1 - g.x0),
            Richtung::Links => (g.x1 - 1, g.x1 - g.x0),
        };
        let breite = (laenge / 4).max(1);
        let vorn = ((laenge + breite) as i64 * t.min(dauer) as i64 / dauer.max(1) as i64) as i32;
        Deckung::Laeuft(Laeuft(Kante { richtung, ab, laenge, breite, vorn, alt }))
    }

    /// Kleinste und grösste Deckung im Rechteck `r` (logisch, auf dem Schirm).
    fn grenzen(&self, r: Clip) -> (i32, i32) {
        match self {
            Deckung::Gleich(a) => (*a, *a),
            Deckung::Laeuft(Laeuft(k)) => {
                let g = crate::mass::display().clip(r);
                let (a, b) = (k.weg(g.x0 & -k.gruppe(), g.y0), k.weg(g.x1 - 1, g.y1 - 1));
                let (nah, fern) = (a.min(b), a.max(b));
                let (u, v) = (k.auf(fern, 0), k.auf(nah, 3));
                let (o, p) = (k.auf(fern, 3), k.auf(nah, 0));
                (u.min(v).min(o).min(p), u.max(v).max(o).max(p))
            }
        }
    }

    /// Deckt es `r` überall ganz?
    pub(crate) fn voll(&self, r: Clip) -> bool {
        self.grenzen(r).0 >= 32
    }

    /// Ist von ihm in `r` nichts zu sehen?
    pub(crate) fn nichts(&self, r: Clip) -> bool {
        self.grenzen(r).1 <= 0
    }

    /// Deckung am Gerätepunkt (`x`, `y`) des Schirms.
    #[inline]
    pub(crate) fn bei(&self, x: i32, y: i32) -> u32 {
        match self {
            Deckung::Gleich(a) => *a as u32,
            Deckung::Laeuft(Laeuft(k)) => k.auf(k.weg(x, y), MUSTER[(y & 3) as usize]) as u32,
        }
    }

    /// Die Zeile `y` von `x0` bis `x1` (Gerätepunkte des Schirms) in Stücken
    /// gleicher Deckung; `f` bekommt sie ab `x0` gezählt.
    #[inline]
    pub(crate) fn zeile(&self, y: i32, x0: i32, x1: i32, mut f: impl FnMut(core::ops::Range<usize>, u32)) {
        if x0 >= x1 {
            return;
        }
        match self {
            Deckung::Laeuft(Laeuft(k)) if k.quer() => {
                let mut von = x0;
                // (in Achtergruppen: so bleibt es bei Vektorbefehlen; immer
                // dieselben, wo die Zeile auch anfängt)
                let mut a = self.bei(x0 & !7, y);
                let mut x = (x0 & !7) + 8;
                while x < x1 {
                    let b = self.bei(x, y);
                    if b != a {
                        f((von - x0) as usize..(x - x0) as usize, a);
                        (von, a) = (x, b);
                    }
                    x += 8;
                }
                f((von - x0) as usize..(x1 - x0) as usize, a);
            }
            _ => f(0..(x1 - x0) as usize, self.bei(x0, y)),
        }
    }

    /// Das Rechteck `r` (Gerätepunkte des Schirms) in Feldern gleicher
    /// Deckung, gezählt ab seiner Ecke: `f` bekommt je Feld Spalten, erste
    /// Zeile, Abstand der Zeilen, ihre Anzahl und die Deckung.
    pub(crate) fn felder(&self, r: Clip, mut f: impl FnMut(core::ops::Range<usize>, (usize, usize, usize), u32)) {
        if r.leer() {
            return;
        }
        let (b, h) = ((r.x1 - r.x0) as usize, (r.y1 - r.y0) as usize);
        match self {
            Deckung::Gleich(a) => f(0..b, (0, 1, h), *a as u32),
            // Jede vierte Zeile hat dasselbe Muster
            Deckung::Laeuft(Laeuft(k)) => {
                for m in 0..h.min(4) {
                    let n = (h - m).div_ceil(4);
                    if k.quer() {
                        self.zeile(r.y0 + m as i32, r.x0, r.x1, |s, a| f(s, (m, 4, n), a));
                        continue;
                    }
                    let a = |i: usize| self.bei(r.x0, r.y0 + (m + 4 * i) as i32);
                    let mut von = 0;
                    while von < n {
                        let bis = (von + 1..n).find(|&i| a(i) != a(von)).unwrap_or(n);
                        f(0..b, (m + 4 * von, 4, bis - von), a(von));
                        von = bis;
                    }
                }
            }
        }
    }

    /// Was von `r` (logisch) neu zu zeichnen ist, wenn die Deckung vorher
    /// `davor` war.
    pub(crate) fn geaendert(&self, davor: Deckung, r: Clip) -> Clip {
        match (self, davor) {
            (Deckung::Laeuft(Laeuft(k)), Deckung::Laeuft(Laeuft(v))) if (k.richtung, k.ab, k.laenge) == (v.richtung, v.ab, v.laenge) => {
                k.streifen(r, crate::mass::display(), v.vorn.min(k.vorn) - k.breite - k.gruppe(), v.vorn.max(k.vorn) + k.gruppe())
            }
            // die erste Stufe: vor der Kante bleibt es, wie es war
            (Deckung::Laeuft(Laeuft(k)), _) => k.streifen(r, crate::mass::display(), i32::MIN / 4, k.vorn + k.gruppe()),
            _ => r,
        }
    }

    /// Was von `r` (logisch) noch neu zu zeichnen ist, wenn es jetzt endet.
    pub(crate) fn rest(&self, r: Clip) -> Clip {
        match self {
            Deckung::Gleich(_) => r,
            Deckung::Laeuft(Laeuft(k)) => k.streifen(r, crate::mass::display(), k.vorn - k.breite - k.gruppe(), i32::MAX / 4),
        }
    }

    /// Als Zahl, solange alles gleich deckt; mit einer Kante bleibt das Bild
    /// an seinem Platz.
    pub(crate) fn gleich(&self) -> i32 {
        match self {
            Deckung::Gleich(a) => *a,
            Deckung::Laeuft(_) => 32,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: Clip = Clip { x0: 10, y0: 20, x1: 330, y1: 220 };

    /// Felder und Zeilen nennen für jeden Punkt dieselbe Deckung.
    #[test]
    fn felder() {
        let r = Clip { x0: 37, y0: 41, x1: 101, y1: 154 };
        for (richtung, alt) in alle() {
            for t in [0, 13, 40, 77, 100] {
                for d in [Deckung::kante(R, richtung, t, 100, alt), Deckung::Gleich(12)] {
                    let mut bild = [[99; 64]; 113];
                    d.felder(r, |s, (y, schritt, n), a| {
                        for i in 0..n {
                            bild[y + i * schritt][s.clone()].iter_mut().for_each(|p| *p = if *p == 99 { a } else { 98 });
                        }
                    });
                    for (y, zeile) in bild.iter().enumerate() {
                        d.zeile(r.y0 + y as i32, r.x0, r.x1, |s, a| assert!(zeile[s].iter().all(|&p| p == a), "{d:?} Zeile {y}"));
                    }
                }
            }
        }
    }

    /// Wo eine Zeile auch anfängt (jede Kachel an einer anderen Stelle):
    /// derselbe Punkt deckt gleich, und was neu zu zeichnen ist, reicht.
    #[test]
    fn unabhaengig_vom_anfang() {
        for (richtung, alt) in alle() {
            for t in 0..100 {
                let (d, danach) = (Deckung::kante(R, richtung, t, 100, alt), Deckung::kante(R, richtung, t + 1, 100, alt));
                let zeile = |d: Deckung, y: i32, x0: i32| {
                    let mut v = vec![0; (R.x1 - x0) as usize];
                    d.zeile(y, x0, R.x1, |s, a| v[s].fill(a));
                    v
                };
                let neu = danach.geaendert(d, R);
                for y in [R.y0, 77, 78, 131, R.y1 - 1] {
                    let ganz = zeile(d, y, R.x0);
                    for ab in [1, 2, 3, 4, 9, 12, 150] {
                        assert_eq!(ganz[ab as usize..], zeile(d, y, R.x0 + ab), "{richtung:?} {t} Zeile {y} ab {ab}");
                    }
                    for (i, (a, b)) in ganz.iter().zip(zeile(danach, y, R.x0)).enumerate() {
                        let x = R.x0 + i as i32;
                        assert!(*a == b || (neu.x0..neu.x1).contains(&x) && (neu.y0..neu.y1).contains(&y), "{richtung:?} {t}: ({x}, {y}) fehlt in {neu:?}");
                        let feld = Clip { x0: x & !3, y0: y & !3, x1: (x & !3) + 4, y1: (y & !3) + 4 };
                        assert!(!(d.nichts(feld) && *a != 0 || d.voll(feld) && *a != 32), "{richtung:?} {t}: ({x}, {y})");
                    }
                }
            }
        }
    }

    /// Pünktliche Bilder: Der Übergang läuft in echter Zeit. Ein verspätetes
    /// bringt ihn nur um einen Schritt weiter, und er wird trotzdem fertig.
    #[test]
    fn uhr() {
        const MS: u64 = 1_000_000;
        let mut u = Uhr::neu(1000 * MS, 10 * MS);
        assert_eq!(u.weiter(1000 * MS), 10 * MS);
        assert_eq!((1..=6).map(|i| u.weiter((1000 + 16 * i) * MS) / MS).collect::<Vec<_>>(), [26, 42, 58, 74, 90, 106]);
        assert_eq!(u.weiter(1136 * MS), 124 * MS, "40 ms später");
        assert_eq!(u.weiter(1236 * MS) / MS, 157, "100 ms später");
        assert_eq!(u.weiter(1246 * MS) / MS, 167);
        assert_eq!(u.dauer(), 246);
    }

    fn alle() -> impl Iterator<Item = (Richtung, bool)> {
        [Richtung::Runter, Richtung::Hoch, Richtung::Rechts, Richtung::Links].into_iter().flat_map(|r| [(r, false), (r, true)])
    }

    /// Am Anfang ist alles alt, am Ende alles neu, und dazwischen wird jeder
    /// Punkt nur neuer.
    #[test]
    fn laeuft_ueber_die_ganze_flaeche() {
        for (richtung, alt) in alle() {
            let k = |t| Deckung::kante(R, richtung, t, 100, alt);
            let neu = |d: Deckung, x, y| if alt { 32 - d.bei(x, y) as i32 } else { d.bei(x, y) as i32 };
            for (x, y) in [(10, 20), (329, 219), (100, 90), (11, 200), (300, 33)] {
                assert!(neu(k(0), x, y) == 0 && neu(k(100), x, y) == 32, "{richtung:?} {alt} ({x}, {y})");
                for t in 1..=100 {
                    assert!(neu(k(t), x, y) >= neu(k(t - 1), x, y), "{richtung:?} {alt} {t}");
                }
            }
            assert!(k(0).nichts(R) != alt && k(100).voll(R) != alt);
            assert!(k(0).voll(R) == alt && k(100).nichts(R) == alt);
        }
    }

    /// Was sich zwischen zwei Bildern ändert, liegt in dem Streifen, der neu
    /// gezeichnet wird; die Grenzen stimmen mit den Punkten überein, und die
    /// Stücke einer Zeile auch.
    #[test]
    fn streifen_und_stuecke() {
        for (richtung, alt) in alle() {
            let mut davor = Deckung::kante(R, richtung, 0, 100, alt);
            for t in [15, 30, 45, 61, 76, 93] {
                let d = Deckung::kante(R, richtung, t, 100, alt);
                let (neu, rest) = (d.geaendert(davor, R), d.rest(R));
                let ziel = Deckung::Gleich(if alt { 0 } else { 32 });
                for y in R.y0..R.y1 {
                    for x in R.x0..R.x1 {
                        let in_ = |r: Clip| x >= r.x0 && x < r.x1 && y >= r.y0 && y < r.y1;
                        assert!(d.bei(x, y) == davor.bei(x, y) || in_(neu), "{richtung:?} {t} ({x}, {y}) {neu:?}");
                        assert!(d.bei(x, y) == ziel.bei(x, y) || in_(rest), "{richtung:?} {t} ({x}, {y}) {rest:?}");
                    }
                    let mut stelle = 0;
                    d.zeile(y, 16, 320, |r, a| {
                        assert_eq!(r.start, stelle);
                        stelle = r.end;
                        assert_eq!(a, d.bei(16 + r.start as i32, y));
                    });
                    assert_eq!(stelle, 304);
                }
                let k = Clip { x0: 64, y0: 64, x1: 96, y1: 128 };
                let punkte = || (k.y0..k.y1).flat_map(|y| (k.x0..k.x1).map(move |x| d.bei(x, y)));
                assert!(!d.voll(k) || punkte().all(|a| a == 32));
                assert!(!d.nichts(k) || punkte().all(|a| a == 0));
                davor = d;
            }
        }
    }
}
