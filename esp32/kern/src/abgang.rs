//! Z81: Übergänge im Compositor. Was eben noch zu sehen war, liegt als Bild
//! über dem Neuen und verschwindet weich:
//!
//! - Ein Fenster schliesst oder geht in die Taskleiste: sein letztes Bild
//!   sinkt etwas und wird durchsichtig.
//! - Ein Programm zeichnet nach einem Tipp neu (andere Seite, Schalter,
//!   Reiter): das alte Bild bleibt stehen, bis das neue fertig ist, und
//!   blendet dann über. So braucht kein Programm eigene Animationen, und
//!   halb gezeichnete Seiten sind nie zu sehen.
//! - Stil, Design oder Hintergrund wechseln: ein Bild des ganzen Schirms
//!   deckt das Umzeichnen aller Fenster zu und blendet dann über.
//!
//! Nur mit eingeschalteten Animationen ([`BEWEGUNG`]) und genug Speicher;
//! nie im Stil „KolibriOS“. Die Programme merken davon nichts – Tipps gelten
//! immer dem, was darunter schon steht.

use crate::fenster::{BEWEGUNG, Fenster, Umriss, Welt};
use crate::grafik::{Clip, Puffer, Zeichner, eckendeckung, mischen565};
use core::sync::atomic::Ordering::Relaxed;

/// Worauf das Ausblenden wartet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Warten {
    /// gleich
    Nichts,
    /// bis das Fenster in diesem Slot fertig gezeichnet ist
    Fenster(usize),
    /// bis kein Fenster mehr neu zu zeichnen ist (Stil, Design, Bild)
    Alle,
}

/// Altes Bild, das gerade verschwindet.
pub struct Abgang {
    buf: Puffer,
    x: i32,
    y: i32,
    umriss: Umriss,
    /// über dem Fenster in diesem Slot; None = über allen Programmfenstern
    ueber: Option<usize>,
    /// auch über Taskleiste und Tastatur
    ganz_oben: bool,
    warten: Warten,
    angelegt: u64,
    seit: Option<u64>,
    dauer: u64,
    /// Weg, den es dabei zurücklegt
    weg: (i32, i32),
    /// Deckung in 32steln
    anteil: i32,
    /// gezeigte Stufen
    stufen: u32,
    /// Nur dieser Teil des Bilds unterscheidet sich vom neuen (im Puffer).
    nur: Option<Clip>,
}

/// Kleinstes Rechteck, in dem sich die Bilder unterscheiden; None = gleich.
fn unterschied(a: &Puffer, b: &Puffer) -> Option<Clip> {
    if (a.w, a.h) != (b.w, b.h) || a.w == 0 {
        return Some(Clip { x0: 0, y0: 0, x1: a.w as i32, y1: a.h as i32 });
    }
    let zeilen = || a.px.chunks_exact(a.w).zip(b.px.chunks_exact(a.w));
    let y0 = zeilen().position(|(p, q)| p != q)?;
    let y1 = a.h - zeilen().rev().position(|(p, q)| p != q)?;
    let (mut x0, mut x1) = (a.w, 0);
    for (p, q) in zeilen().skip(y0).take(y1 - y0) {
        // nur ausserhalb des bisherigen Bereichs suchen
        if let Some(i) = p[..x0].iter().zip(&q[..x0]).position(|(p, q)| p != q) {
            x0 = i;
        }
        if let Some(i) = p[x1..].iter().zip(&q[x1..]).rposition(|(p, q)| p != q) {
            x1 += i + 1;
        }
    }
    Some(Clip { x0: x0 as i32, y0: y0 as i32, x1: x1 as i32, y1: y1 as i32 })
}

/// Letzter beendeter Übergang: Stufen << 16 | ms (ruckelt es am Gerät?).
pub static MESSUNG: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

const SCHLIESSEN_NS: u64 = 100_000_000;
const WECHSEL_NS: u64 = 80_000_000;
const VORHANG_NS: u64 = 180_000_000;
/// So lange wartet ein Übergang höchstens auf das neue Bild.
const GEDULD_NS: u64 = 700_000_000;
/// So viel System-Heap bleibt neben einem Bild frei; sonst ohne Übergang.
const PLATZ: usize = 900 * 1024;
/// Mehr alte Bilder auf einmal gibt es nicht.
const HOECHSTENS: usize = 3;

/// Ein Tipp gilt so lange als Anlass für einen Übergang.
pub(crate) const ANLASS_NS: u64 = 500_000_000;

/// Ab dieser Fläche genügen Viertelstufen (Z123): Mehr als drei Bilder zeigt
/// das Gerät in der Zeit ohnehin nicht, und Viertel sind viel schneller
/// gemischt ([`crate::grafik::mischen_zeile`]).
const GROSS: i64 = 100_000;

/// Deckung `anteil` (0–32) für die Fläche `r`.
pub(crate) fn stufe(anteil: i32, r: Clip) -> i32 {
    if r.flaeche() < GROSS { anteil } else { (anteil + 4) & !7 }
}

fn an() -> bool {
    BEWEGUNG.load(Relaxed) && !crate::thema::oldschool()
}

/// Kopie von `q`, wenn danach genug System-Heap bleibt.
fn kopie(q: &Puffer) -> Option<Puffer> {
    let bytes = q.px.len() * 2;
    if !crate::sys::system_platz_fuer(bytes + 1024, bytes + PLATZ) {
        return None;
    }
    let mut px = Vec::new();
    px.try_reserve_exact(q.px.len()).ok()?;
    px.extend_from_slice(&q.px);
    Some(Puffer { w: q.w, h: q.h, px })
}

impl Abgang {
    /// Betroffene Stelle des Bildschirms, mit dem ganzen Weg.
    fn huelle(&self) -> Clip {
        if let Some(n) = self.nur {
            return Clip { x0: self.x + n.x0, y0: self.y + n.y0, x1: self.x + n.x1, y1: self.y + n.y1 };
        }
        let (w, h) = (self.buf.w as i32, self.buf.h as i32);
        let (dx, dy) = self.weg;
        Clip { x0: self.x + dx.min(0), y0: self.y + dy.min(0), x1: self.x + w + dx.max(0), y1: self.y + h + dy.max(0) }
    }

    fn zeichnen(&self, z: &mut Zeichner<'_>) {
        if self.anteil <= 0 {
            return;
        }
        let gang = 32 - self.anteil;
        let (x, y) = (self.x + self.weg.0 * gang / 32, self.y + self.weg.1 * gang / 32);
        let l = self.umriss.luft;
        let (w, h) = (self.buf.w as i32 - 2 * l, self.buf.h as i32 - 2 * l);
        let e = self.umriss.ecken;
        let mut s = z.sichtbar(x + l, y + l, w, h);
        if let Some(n) = self.nur {
            s = s.schnitt(z.sichtbar(x + n.x0, y + n.y0, n.x1 - n.x0, n.y1 - n.y0));
        }
        if s.leer() {
            return;
        }
        // Zeichner und Bildschirm haben hier denselben Ursprung
        let (qx, qy) = (s.x0 - z.ox - x, s.y0 - z.oy - y);
        let a = self.anteil as u32;
        for (j, yy) in (s.y0..s.y1).enumerate() {
            let v = qy + j as i32 - l;
            let quelle = &self.buf.px[(v + l) as usize * self.buf.w + qx as usize..][..(s.x1 - s.x0) as usize];
            let ziel = &mut z.p.px[yy as usize * z.p.w + s.x0 as usize..][..quelle.len()];
            // Ecken nur in den Zeilen, in denen es welche gibt
            let dy = v.min(h - 1 - v);
            if dy < e.max() {
                let (rl, rr) = if v < h / 2 { (e.ol, e.or) } else { (e.ul, e.ur) };
                for (i, (p, q)) in ziel.iter_mut().zip(quelle).enumerate() {
                    let u = qx + i as i32 - l;
                    let (dx, r) = if u < w / 2 { (u, rl) } else { (w - 1 - u, rr) };
                    *p = mischen565(*p, *q, a * eckendeckung(dx, dy, r) / 32);
                }
            } else if a >= 32 {
                ziel.copy_from_slice(quelle);
            } else {
                crate::grafik::mischen_zeile(ziel, quelle, a);
            }
        }
    }
}

impl Welt {
    fn abgang_dazu(&mut self, a: Abgang) {
        while self.abgaenge.len() >= HOECHSTENS {
            let r = self.abgaenge.remove(0).huelle();
            self.markiere(r);
        }
        self.markiere(a.huelle());
        self.abgaenge.push(a);
    }

    /// Alte Bilder über dem Fenster in Slot `s` vergessen.
    fn abgaenge_weg(&mut self, s: usize) {
        let mut i = 0;
        while i < self.abgaenge.len() {
            if self.abgaenge[i].ueber == Some(s) {
                let r = self.abgaenge.remove(i).huelle();
                self.markiere(r);
            } else {
                i += 1;
            }
        }
    }

    /// Welche Fenster beim Schliessen und Minimieren verschwinden dürfen, und
    /// wohin.
    fn abgang_art(name: &str, stil: u32) -> Option<(i32, i32)> {
        match name {
            "@sperre" => Some((0, -90)),
            "@menu" | "@schnell" | "@insel" => Some((0, 10)),
            "@tastatur" => Some((0, 40)),
            "@notify" => Some((0, -24)),
            "@suche" | "@ordner" => Some((0, 0)),
            n if n.starts_with('@') && n != "@meldung" => None,
            _ => matches!(stil, 3 | 4).then_some((0, 12)),
        }
    }

    /// Das Fenster `f` des Programms `name` ist zu: sein Bild verschwindet
    /// weich. Der Puffer wechselt nur den Besitzer.
    pub(crate) fn abgang_schliessen(&mut self, s: usize, name: &str, f: Fenster) {
        self.abgaenge_weg(s);
        if !an() || f.minimiert {
            return;
        }
        let Some(weg) = Self::abgang_art(name, f.stil) else { return };
        // liegt etwas darüber (Sperrbild über der Glas-Insel), ist nichts zu
        // sehen – das Bild käme sonst davor
        if self.stapel.iter().any(|&x| x != s && self.ebene_von(x) > f.ebene.max(1)) {
            return;
        }
        // der Puffer belegt den System-Heap einen Augenblick länger: nicht,
        // wenn ihn gleich jemand braucht
        if !crate::sys::system_platz_fuer(0, PLATZ) {
            return;
        }
        let umriss = f.umriss(self.w);
        let buf = core::mem::replace(&mut *f.bild(), Puffer { w: 0, h: 0, px: Vec::new() });
        self.abgang_dazu(Abgang {
            x: f.x,
            y: f.y,
            umriss,
            ueber: None,
            ganz_oben: f.ebene > 0,
            warten: Warten::Nichts,
            angelegt: crate::zeit::nanos(),
            seit: None,
            dauer: if name == "@sperre" { VORHANG_NS } else { SCHLIESSEN_NS },
            weg,
            anteil: 32,
            stufen: 0,
            nur: None,
            buf,
        });
    }

    /// Das Fenster in Slot `s` geht in die Taskleiste.
    pub(crate) fn abgang_minimieren(&mut self, s: usize) {
        self.abgaenge_weg(s);
        if !an() {
            return;
        }
        // (die Glas-Insel macht ihrer Karte Platz: sofort)
        let Some(fz) = self.slots.get(s).and_then(|f| f.as_ref()).filter(|f| f.name != "@insel") else { return };
        let Some(f) = fz.fenster.as_ref().filter(|f| !f.minimiert) else { return };
        let Some(weg) = Self::abgang_art(&fz.name, f.stil) else { return };
        let Some(buf) = kopie(&f.bild()) else { return };
        let a = Abgang {
            x: f.x,
            y: f.y,
            umriss: f.umriss(self.w),
            ueber: None,
            ganz_oben: f.ebene > 0,
            warten: Warten::Nichts,
            angelegt: crate::zeit::nanos(),
            seit: None,
            dauer: SCHLIESSEN_NS,
            weg: (weg.0, weg.1.max(36)),
            anteil: 32,
            stufen: 0,
            nur: None,
            buf,
        };
        self.abgang_dazu(a);
    }

    /// Das Programm in Slot `s` beginnt, sein Fenster neu zu zeichnen (12.1).
    /// Kam das von einem Tipp, bleibt das alte Bild darüber stehen, bis das
    /// neue fertig ist.
    pub(crate) fn abgang_neuzeichnen(&mut self, s: usize, jetzt: u64) {
        if !an() || self.einblenden_laeuft(s) {
            return;
        }
        let Some(fz) = self.slots.get(s).and_then(|f| f.as_ref()) else { return };
        // die Leiste blendet immer über (Uhr, neue Einträge)
        let leiste = fz.name == "@taskbar";
        let tipp = fz.knopf_um.is_some_and(|t| jetzt.saturating_sub(t) < ANLASS_NS);
        let Some(f) = fz.fenster.as_ref().filter(|f| !f.minimiert) else { return };
        if !leiste && !(tipp && (matches!(f.stil, 3 | 4) || matches!(fz.name.as_str(), "@menu" | "@schnell" | "@inselkarte"))) {
            return;
        }
        // läuft schon einer, zeigt er weiter das, was vorher zu sehen war
        if self.abgaenge.iter().any(|a| a.ueber == Some(s) && a.seit.is_none()) {
            return;
        }
        let Some(buf) = kopie(&f.bild()) else { return };
        let a = Abgang {
            x: f.x,
            y: f.y,
            umriss: f.umriss(self.w),
            ueber: Some(s),
            ganz_oben: false,
            warten: Warten::Fenster(s),
            angelegt: jetzt,
            seit: None,
            dauer: WECHSEL_NS,
            weg: (fz.uebergang, 0),
            anteil: 32,
            stufen: 0,
            nur: None,
            buf,
        };
        if let Some(fz) = self.slots[s].as_mut() {
            fz.uebergang = 0;
            fz.knopf_um = None;
        }
        self.abgaenge_weg(s);
        self.leuchten_ende(s);
        self.abgang_dazu(a);
    }

    /// Steht ein Vorhang noch und wartet auf die Fenster dahinter?
    pub(crate) fn vorhang_wartet(&self) -> bool {
        self.abgaenge.iter().any(|a| a.warten == Warten::Alle && a.seit.is_none())
    }

    /// Stil, Design oder Hintergrund wechseln gleich: der jetzige Bildschirm
    /// bleibt stehen, bis alle Fenster neu gezeichnet sind. Im Stil
    /// „KolibriOS“ nicht – nur beim Wechsel des Stils selbst (`stilwechsel`).
    pub(crate) fn abgang_vorhang(&mut self, stilwechsel: bool) {
        if !BEWEGUNG.load(Relaxed) || crate::thema::oldschool() && !stilwechsel || self.vorhang_wartet() {
            return;
        }
        let bytes = (self.w * self.h) as usize * 2;
        if !crate::sys::system_platz_fuer(bytes + 1024, bytes + PLATZ + 512 * 1024) {
            return;
        }
        let mut buf = Puffer { w: self.w as usize, h: self.h as usize, px: Vec::new() };
        if buf.px.try_reserve_exact(bytes / 2).is_err() {
            return;
        }
        buf.px.resize(bytes / 2, 0);
        self.komponieren(&mut buf);
        self.abgaenge.clear();
        self.abgang_dazu(Abgang {
            buf,
            x: 0,
            y: 0,
            umriss: Umriss::default(),
            ueber: None,
            ganz_oben: true,
            warten: Warten::Alle,
            angelegt: crate::zeit::nanos(),
            seit: None,
            dauer: VORHANG_NS,
            weg: (0, 0),
            anteil: 32,
            stufen: 0,
            nur: None,
        });
    }

    /// Übergänge weiterführen (vor jedem Bild).
    pub(crate) fn abgang_takt(&mut self, jetzt: u64) {
        let mut i = 0;
        while i < self.abgaenge.len() {
            let a = &self.abgaenge[i];
            let zeichnet = |f: &crate::fenster::FadenZ| f.neuzeichnen_seit.is_some() || f.redraw;
            let bereit = jetzt.saturating_sub(a.angelegt) >= GEDULD_NS
                || match a.warten {
                    Warten::Nichts => true,
                    Warten::Fenster(s) => self.slots.get(s).and_then(|f| f.as_ref()).is_none_or(|f| f.neuzeichnen_seit.is_none()),
                    // kurz warten: die Ereignisse kommen erst nach und nach
                    Warten::Alle => jetzt.saturating_sub(a.angelegt) > 120_000_000 && !self.slots.iter().flatten().any(|f| f.fenster.as_ref().is_some_and(|w| !w.minimiert) && zeichnet(f)),
                };
            // Das alte Bild steht schon so auf dem Schirm: gleich mit einem
            // Stück Weg beginnen, statt es noch einmal ganz zu zeigen (Z123;
            // so viel, dass auch in Viertelstufen schon die erste gilt)
            let seit = a.seit.or(bereit.then_some(jetzt.saturating_sub(a.dauer * 3 / 16)));
            let Some(seit) = seit else {
                i += 1;
                continue;
            };
            // Beginnt es jetzt und bleibt das Bild an seinem Platz (Schalter,
            // Seite): nur überblenden, was sich geändert hat
            if a.seit.is_none()
                && a.weg == (0, 0)
                && let Some(f) = a.ueber.and_then(|s| self.slots.get(s)).and_then(|f| f.as_ref()).and_then(|f| f.fenster.as_ref()).filter(|f| (f.x, f.y) == (a.x, a.y))
            {
                let nur = unterschied(&a.buf, &f.bild());
                // ab jetzt steht darunter das fertige neue Bild
                let alt = a.huelle();
                self.markiere(alt);
                match nur {
                    None => {
                        self.abgaenge.remove(i);
                        continue;
                    }
                    n => self.abgaenge[i].nur = n,
                }
            }
            let a = &self.abgaenge[i];
            let t = jetzt.saturating_sub(seit);
            let r = a.huelle();
            if t >= a.dauer {
                MESSUNG.store(a.stufen << 16 | (t / 1_000_000).min(0xFFFF) as u32, Relaxed);
                self.abgaenge.remove(i);
                self.markiere(r);
                continue;
            }
            let anteil = stufe(32 - (t * 32 / a.dauer) as i32, r);
            if a.seit.is_none() || anteil != a.anteil {
                let a = &mut self.abgaenge[i];
                (a.seit, a.anteil, a.stufen) = (Some(seit), anteil, a.stufen + 1);
                self.markiere(r);
            }
            i += 1;
        }
    }

    /// Alte Bilder über dem Fenster in Slot `s` zeichnen; None: die übrigen,
    /// `ganz_oben` = die über den Diensten.
    pub(crate) fn abgaenge_zeichnen(&self, z: &mut Zeichner<'_>, s: Option<usize>, ganz_oben: bool) {
        for a in self.abgaenge.iter().filter(|a| a.ueber == s && a.ganz_oben == ganz_oben) {
            a.zeichnen(z);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Der erste Schritt zeigt schon etwas vom neuen Bild, auch auf grossen
    /// Flächen; bis zum Ende gibt es jede Viertelstufe.
    #[test]
    fn stufen() {
        let (klein, gross) = (Clip { x0: 0, y0: 0, x1: 100, y1: 100 }, Clip { x0: 0, y0: 0, x1: 640, y1: 360 });
        assert_eq!([0, 7, 26, 32].map(|a| stufe(a, klein)), [0, 7, 26, 32]);
        assert_eq!(stufe(32 - 32 * 3 / 16, gross), 24);
        let mut alle: Vec<i32> = (0..=32).map(|a| stufe(a, gross)).collect();
        alle.dedup();
        assert_eq!(alle, [0, 8, 16, 24, 32]);
    }

    #[test]
    fn unterschied_ist_das_kleinste_rechteck() {
        let a = Puffer::neu(20, 10, 0);
        assert!(unterschied(&a, &a).is_none());
        let mut b = Puffer::neu(20, 10, 0);
        b.px[3 * 20 + 7] = 1;
        b.px[6 * 20 + 4] = 1;
        b.px[5 * 20 + 15] = 1;
        let r = unterschied(&a, &b).unwrap();
        assert_eq!((r.x0, r.y0, r.x1, r.y1), (4, 3, 16, 7));
        // die Ränder zählen mit
        b.px[0] = 1;
        b.px[199] = 1;
        let r = unterschied(&a, &b).unwrap();
        assert_eq!((r.x0, r.y0, r.x1, r.y1), (0, 0, 20, 10));
        // andere Grösse: alles
        assert_eq!(unterschied(&a, &Puffer::neu(5, 5, 0)).map(|r| (r.x1, r.y1)), Some((20, 10)));
    }
}
