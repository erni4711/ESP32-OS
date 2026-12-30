//! Anzeigen, Menüs und Schrift in den Punkten des Displays.
//!
//! Die Szene eines Spiels wird kleiner gerendert und vergrössert (PPA). Was
//! darüber liegt, darf das nicht: Schrift wird dabei weich. Darum teilt
//! [`Nativ::planen`] die aufgezeichneten Befehle eines Bilds in zwei Listen:
//!
//! * **weich** – grosse, durchscheinende Flächen (Grund einer Tafel, Teller
//!   eines Knopfs, Abtönung). Sie gehen mit der Szene im schnellen internen
//!   RAM durch die Streifen; beim Vergrössern verlieren sie nichts als eine
//!   halbe Punktbreite am Rand, und den deckt eine Linie der zweiten Liste.
//! * **scharf** – Schrift, Linien, Ringe, Zeichen: nach dem Vergrössern Punkt
//!   für Punkt in den Bildspeicher, mit geglätteten Kanten.
//!
//! So kostet das PSRAM nur die Punkte, die wirklich scharf sein müssen (ein
//! ganzes Bild lesen dauert am Waveshare 10 ms). Liegt eine durchscheinende
//! Fläche über etwas Scharfem (Pause über den Anzeigen), nimmt das deren Ton
//! gleich mit an: gemischt ist gemischt, die Reihenfolge ändert nichts.
//!
//! Knöpfe, Ringe und Rahmen stehen meist still. Ihre Kanten werden darum nur
//! einmal gerechnet und als Läufe gemerkt ([`Laeufe`]); jedes weitere Bild
//! mischt nur noch die Punkte – dieselben wie beim ersten Mal.

use crate::gfx::{mix, tiny_glyph};
use crate::vektor::{faerben, fuellen};
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, Ordering::{AcqRel, Acquire, Relaxed, Release}};
use spatz::math::sqrt;
use spatz::render::font::{ADVANCE, glyph};

/// Was für alle Bilder gilt.
struct Gemeinsam {
    /// Display quer, in Punkten: Breite << 16 | Höhe; 0 = Anzeigen gehen mit
    /// der Szene durch die Vergrösserung (wie früher; Tests, einfache
    /// Simulation).
    panel: AtomicU32,
    /// So herum lag der Bildspeicher zuletzt.
    gedreht: AtomicBool,
    /// Gemerkte Formen; null, solange jemand sie hat ([`Nativ::merken`]).
    ablage: AtomicPtr<Ablage>,
}

impl Gemeinsam {
    const NEU: Gemeinsam = Gemeinsam { panel: AtomicU32::new(0), gedreht: AtomicBool::new(false), ablage: AtomicPtr::new(core::ptr::null_mut()) };
}

#[cfg(not(test))]
static GEMEINSAM: Gemeinsam = Gemeinsam::NEU;
// (Tests laufen nebeneinander: jeder Faden mit seiner Einstellung)
#[cfg(test)]
std::thread_local!(static GEMEINSAM: Gemeinsam = const { Gemeinsam::NEU });

#[cfg(not(test))]
fn mit<R>(f: impl FnOnce(&Gemeinsam) -> R) -> R {
    f(&GEMEINSAM)
}
#[cfg(test)]
fn mit<R>(f: impl FnOnce(&Gemeinsam) -> R) -> R {
    GEMEINSAM.with(f)
}

/// Anzeigen und Schrift in den Punkten eines `w` × `h` grossen Displays (quer)
/// zeichnen; danach gehört zu jedem Bild ein [`crate::app::FrameData::nativ`].
/// Malt die Zeichen der üblichen Grössen gleich mit – sonst ruckte das erste
/// Menü.
pub fn einschalten(w: usize, h: usize) {
    mit(|g| g.panel.store((w as u32) << 16 | h as u32, Relaxed));
    let e = w as f32 / crate::gfx::W as f32;
    for ch in ('0'..='9').chain('A'..='Z').chain(".,:-+!?%/()<>".chars()) {
        zeichen(ch, Satz::Gross, e);
        zeichen(ch, Satz::Gross, 2.0 * e);
    }
}

/// Alle übrigen Zeichen in den Grössen der Spiele malen, die grossen zuerst.
/// Für einen Faden, der nur rechnet, wenn sonst nichts zu tun ist: Taucht eine
/// grosse Zeile zum ersten Mal auf, stünde das Bild sonst über 0,1 s (K366).
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn vorzeichnen() {
    let Some((w, _)) = panel() else { return };
    let e = w as f32 / crate::gfx::W as f32;
    for faktor in [3.0, 2.0, 1.0] {
        for ch in ('A'..='Z').chain('0'..='9').chain("ÄÖÜ.,:-+!?%/()<>●*#".chars()) {
            zeichen(ch, Satz::Gross, faktor * e);
        }
    }
    for ch in "0123456789FPS".chars() {
        zeichen(ch, Satz::Winzig, e);
    }
}

/// Wieder über die Szene (Tests).
pub fn ausschalten() {
    mit(|g| g.panel.store(0, Relaxed));
}

/// Grösse des Displays quer, falls [`einschalten`] aufgerufen wurde.
pub fn panel() -> Option<(usize, usize)> {
    match mit(|g| g.panel.load(Relaxed)) {
        0 => None,
        v => Some((v as usize >> 16, v as usize & 0xFFFF)),
    }
}

/// Szene, die ein `panel` grosses Display ohne Balken füllt: voll (640 breit)
/// und verkleinert (512 breit, zwei Drittel der Fläche) – jeweils mit Faktoren
/// in Sechzehnteln, wie sie der PPA kennt.
pub fn szenen(panel: (usize, usize)) -> [(usize, usize); 2] {
    match panel {
        (800, 480) => [(640, 384), (512, 320)],
        (1280, 800) => [(640, 400), (512, 320)],
        _ => [(640, 360), (512, 288)],
    }
}

/// Breite eines Bildpunkts der Szene in seiner Höhe, wenn sie das Display ganz
/// füllt (512×320 auf 800×480: 0,96 waagrechte Punkte je senkrechtem); sonst 1.
pub fn punkt_verhaeltnis(szene: (usize, usize), panel: (usize, usize)) -> f32 {
    let l = crate::present::Layout::new(szene.0, szene.1, panel.1, panel.0, false);
    l.scale16_kurz as f32 / l.scale16 as f32
}

fn boden(x: f32) -> i32 {
    let i = x as i32;
    if i as f32 > x { i - 1 } else { i }
}

fn decke(x: f32) -> i32 {
    let i = x as i32;
    if (i as f32) < x { i + 1 } else { i }
}

fn runden(x: f32) -> i32 {
    boden(x + 0.5)
}

/// Wie das Bild im Speicher liegt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lage {
    /// Zeile für Zeile (Streifen der Szene).
    Gerade,
    /// Hochkant, 90° gegen den Uhrzeigersinn: quer (x, y) → Spalte y, Zeile
    /// von unten (wie der PPA, siehe `present::Layout::block_offset`).
    Links,
    /// Hochkant, 270° („Bild drehen“): Spalte von rechts, Zeile x.
    Rechts,
}

/// Zeichenfläche: Zeilen `y0..y1` eines Bilds, `zeile` Punkte je Zeile.
/// Alle Aufrufe nehmen Koordinaten quer; gerechnet wird gleich in der Lage
/// des Speichers – so läuft jede Schleife an den Zeilen des PSRAM entlang.
pub struct Flaeche<'a> {
    /// Erster Punkt der Zeile `ab`; bis `bis` gehören die Spalten `von..nach`
    /// jeder Zeile dieser Fläche. (Kein Schnitt: Neben einem
    /// [`Nativ::fenster`] schreibt zugleich der andere Kern oder der PPA.)
    px: *mut u16,
    geliehen: core::marker::PhantomData<&'a mut [u16]>,
    zeile: usize,
    von: i32,
    nach: i32,
    /// Zeile im Bild, mit der `px` beginnt; gezeichnet wird bis `bis`.
    ab: i32,
    bis: i32,
    lage: Lage,
    /// Bild quer (für die Drehung).
    quer: (i32, i32),
    /// Höhe : Breite eines Punkts der Vorlage (Szene mit ungleichen Faktoren).
    ky: f32,
    /// Hierhin statt in die Punkte: Die Form wird gemerkt.
    auf: Option<Vec<u32>>,
}

/// Eine fertig gerechnete Form: je Zeile die Läufe gleicher Deckung, in der
/// Reihenfolge, in der sie gezeichnet würden. Am Stück in einer Belegung von
/// mindestens [`PLATZ_MIN`] Worten:
///
/// * erste Zeile, Zahl der Zeilen, wofür sie gilt ([`Flaeche::kennung`]),
/// * je Zeile, wo ihre Läufe beginnen, und das Ende der letzten,
/// * die Läufe: Spalte | Länge << 11 | Anteil << 22.
type Laeufe = [u32];
const KOPF: usize = 3;
/// Belegungen bis und mit 1024 Byte kommen am Board aus dem knappen internen
/// RAM: Mit genau 1 KB je Zeichen fehlten dort 100 KB.
const PLATZ_MIN: usize = 260;

/// Leere Läufe für die Zeilen `ab..ab + zeilen`.
#[cfg_attr(target_os = "espidf", optimize(size))]
fn laeufe(ab: i32, zeilen: usize, kennung: u32) -> Vec<u32> {
    let mut l = Vec::with_capacity((4 * zeilen).max(PLATZ_MIN));
    l.extend_from_slice(&[ab as u32, zeilen as u32, kennung, (KOPF + 1 + zeilen) as u32]);
    l.resize(KOPF + 1 + zeilen, 0);
    l
}

/// Punkte `a..b` mit Anteil `t` in der `i`-ten Zeile anfügen (Zeilen von oben
/// nach unten).
#[cfg_attr(target_os = "espidf", optimize(size))]
#[inline(never)]
fn anfuegen(l: &mut Vec<u32>, i: usize, a: u32, b: u32, t: u32) {
    let (ende, n) = (KOPF + 1 + i, l.len());
    let vor = l[n - 1];
    if l[ende] == n as u32 && (vor & 0x7FF) + (vor >> 11 & 0x7FF) == a && vor >> 22 == t {
        l[n - 1] += (b - a) << 11;
    } else {
        l.push(a | (b - a) << 11 | t << 22);
        l[ende] = n as u32 + 1;
    }
}

/// Leere Zeilen enden, wo die vorige endet.
#[cfg_attr(target_os = "espidf", optimize(size))]
fn abrunden(l: &mut Vec<u32>) {
    for i in KOPF + 1..KOPF + 1 + l[1] as usize {
        l[i] = l[i].max(l[i - 1]);
    }
    if l.len() < PLATZ_MIN {
        l.resize(PLATZ_MIN, 0);
    }
}

/// Vieleck: höchstens so viele Ecken (wie [`crate::gfx::MAX_ECKEN`]).
const ECKEN: usize = crate::gfx::MAX_ECKEN;
/// Längste Zeile (Display quer) für das Glätten der Vielecke.
const ZEILE_MAX: usize = 1280;

impl<'a> Flaeche<'a> {
    /// Streifen der Szene: `px` = ganze Zeilen ab `ab`, `w` breit.
    pub fn streifen(px: &'a mut [u16], w: usize, ab: usize, ky: f32) -> Self {
        let n = px.len() / w.max(1);
        Self {
            px: px.as_mut_ptr(),
            geliehen: core::marker::PhantomData,
            zeile: w,
            von: 0,
            nach: w as i32,
            ab: ab as i32,
            bis: (ab + n) as i32,
            lage: Lage::Gerade,
            quer: (w as i32, i32::MAX),
            ky,
            auf: None,
        }
    }

    /// Zeilen ab `ab` des hochkant liegenden Bildspeichers (`panel_w` breit,
    /// `panel_h` hoch).
    pub fn hochkant(px: &'a mut [u16], panel_w: usize, panel_h: usize, ab: usize, gedreht: bool) -> Self {
        let n = px.len() / panel_w.max(1);
        let lage = if gedreht { Lage::Rechts } else { Lage::Links };
        Self { lage, quer: (panel_h as i32, panel_w as i32), ..Self::streifen(&mut px[..n * panel_w], panel_w, ab, 1.0) }
    }

    /// Gemerkte Formen gelten nur für dieselbe Zeilenlänge und Lage.
    fn kennung(&self) -> u32 {
        (self.zeile as u32) << 2 | self.lage as u32
    }

    /// Punkt quer → im Speicher.
    #[inline]
    fn punkt(&self, x: f32, y: f32) -> (f32, f32) {
        match self.lage {
            Lage::Gerade => (x, y),
            Lage::Links => (y, self.quer.0 as f32 - x),
            Lage::Rechts => (self.quer.1 as f32 - y, x),
        }
    }

    /// Rechteck quer → im Speicher (x0, y0, x1, y1).
    #[inline]
    fn kasten(&self, r: [f32; 4]) -> [f32; 4] {
        let [x0, y0, x1, y1] = r;
        let (a, b) = (self.punkt(x0, y0), self.punkt(x1, y1));
        [a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1)]
    }

    /// Punkte `x0..x1` der Zeile `y` (beschnitten).
    #[inline]
    fn stueck(&mut self, y: i32, x0: i32, x1: i32) -> &mut [u16] {
        let (a, b) = (x0.max(self.von), x1.min(self.nach));
        if a >= b || y < self.ab || y >= self.bis {
            return &mut [];
        }
        let o = (y - self.ab) as usize * self.zeile;
        // SAFETY: Zeile und Spalten gehören dieser Fläche (siehe `px`), und
        // der Schnitt leiht sie sich ganz.
        unsafe { core::slice::from_raw_parts_mut(self.px.add(o + a as usize), (b - a) as usize) }
    }

    /// Punkte einer Zeile mit Anteil `t` (0..=32) mischen, 32 = deckend.
    #[inline(never)]
    fn lauf(&mut self, y: i32, x0: i32, x1: i32, c: u16, t: u32) {
        if let Some(l) = &mut self.auf {
            let (a, b) = (x0.max(0), x1.min(self.zeile as i32));
            if a < b && (self.ab..self.bis).contains(&y) && t > 0 {
                anfuegen(l, (y - self.ab) as usize, a as u32, b as u32, t);
            }
            return;
        }
        punkte(self.stueck(y, x0, x1), c, t);
    }

    /// Fertige Läufe in der Farbe `c`: Zeile und Spalte 0 liegen bei
    /// (`dy`, `dx`); `um` = Breite, wenn sie auf dem Kopf stehen.
    fn abspielen(&mut self, l: &Laeufe, dx: i32, dy: i32, um: Option<i32>, c: u16) {
        let n = l[1] as i32;
        for y in self.ab.max(dy)..self.bis.min(dy + n) {
            let i = KOPF + if um.is_some() { dy + n - 1 - y } else { y - dy } as usize;
            let (von, zeile) = (self.von, self.stueck(y, i32::MIN, i32::MAX));
            for &w in &l[l[i] as usize..l[i + 1] as usize] {
                let (x, b) = ((w & 0x7FF) as i32, (w >> 11 & 0x7FF) as i32);
                let x = dx + um.map_or(x, |breite| breite - x - b) - von;
                let bis = (x + b).clamp(0, zeile.len() as i32) as usize;
                // (ganz daneben: Anfang hinter dem Ende)
                if let Some(s) = zeile.get_mut(x.max(0) as usize..bis) {
                    punkte(s, c, w >> 22);
                }
            }
        }
    }

    /// Ein Punkt mit Deckung `d` (0..1) mal Anteil `t`.
    #[inline]
    fn rand(&mut self, y: i32, x: i32, c: u16, t: u32, d: f32) {
        let t = (d.clamp(0.0, 1.0) * t as f32 + 0.5) as u32;
        self.lauf(y, x, x + 1, c, t);
    }

    /// Rechteck mit runden Ecken (Radius `r` in Punkten quer), Kanten auf
    /// Bruchteile genau; `dicke` > 0: nur die Linie am Rand.
    pub fn rund(&mut self, kasten: [f32; 4], r: f32, dicke: f32, c: u16, t: u32) {
        let k = self.kasten(kasten);
        let ky = self.ky;
        let r = r.min((k[2] - k[0]) * 0.5).min((k[3] - k[1]) * 0.5 / ky).max(0.0);
        let innen = (dicke > 0.0).then(|| ([k[0] + dicke, k[1] + dicke * ky, k[2] - dicke, k[3] - dicke * ky], (r - dicke).max(0.0)));
        for y in boden(k[1]).max(self.ab)..decke(k[3]).min(self.bis) {
            let Some(a) = Reihe::neu(&k, r, ky, y) else { continue };
            let (x0, x1) = a.umriss();
            let (v0, v1) = a.voll();
            let Some(i) = innen.as_ref().and_then(|(k, r)| Reihe::neu(k, *r, ky, y)) else {
                for x in (x0..v0.min(x1)).chain(v1.max(v0)..x1) {
                    self.rand(y, x, c, t, a.deckung(x));
                }
                if v0 < v1 {
                    self.lauf(y, v0, v1, c, (t as f32 * a.hoch + 0.5) as u32);
                }
                continue;
            };
            let (l0, l1) = i.voll();
            let (l0, l1) = if l0 < l1 { (l0, l1) } else { (x1, x1) };
            for x in (x0..l0.min(x1)).chain(l1..x1) {
                self.rand(y, x, c, t, a.deckung(x) * (1.0 - i.deckung(x)));
            }
        }
    }

    /// Kreisscheibe (`innen` = 0) bzw. Ring um (`cx`, `cy`).
    pub fn scheibe(&mut self, cx: f32, cy: f32, r: f32, innen: f32, c: u16, t: u32) {
        let (px, py) = self.punkt(cx, cy);
        let ky = self.ky;
        // Abstand vom Rand ohne Wurzel: d − r ≈ (d² − r²) / 2r, auf dem einen
        // Punkt am Rand genau genug.
        let (ra, ri) = (r.max(0.5), innen);
        let halb = |k: f32, dy2: f32| if k > 0.0 && k * k > dy2 { sqrt(k * k - dy2) } else { -1.0 };
        let (aussen, zwei_a) = (ra * ra, 0.5 / ra);
        let (innen2, zwei_i) = (ri * ri, if ri > 0.0 { 0.5 / ri } else { 0.0 });
        for y in boden(py - (r + 0.5) * ky).max(self.ab)..(decke(py + (r + 0.5) * ky) + 1).min(self.bis) {
            let dy = (y as f32 + 0.5 - py) / ky;
            let dy2 = dy * dy;
            let weit = halb(ra + 0.5, dy2);
            if weit < 0.0 {
                continue;
            }
            // voll gedeckt: zwischen `ri + ½` und `ra − ½`
            let voll = halb(ra - 0.5, dy2);
            let loch = if ri > 0.0 { halb(ri + 0.5, dy2) } else { -1.0 };
            let leer = if ri > 0.5 { halb(ri - 0.5, dy2) } else { -1.0 };
            let deckung = |x: i32| {
                let dx = x as f32 + 0.5 - px;
                let d2 = dx * dx + dy2;
                let a = 0.5 + (aussen - d2) * zwei_a;
                if ri > 0.0 { a.min(0.5 + (d2 - innen2) * zwei_i) } else { a }
            };
            let (x0, x1) = (boden(px - weit), decke(px + weit));
            if voll < 0.0 {
                // nur Rand (oberste und unterste Zeilen)
                for x in x0..x1 {
                    self.rand(y, x, c, t, deckung(x));
                }
                continue;
            }
            // Mitten der Punkte, deren Abstand höchstens `voll` ist
            let (v0, v1) = (decke(px - voll - 0.5), boden(px + voll - 0.5) + 1);
            for x in (x0..v0).chain(v1..x1) {
                self.rand(y, x, c, t, deckung(x));
            }
            if loch < 0.0 {
                self.lauf(y, v0, v1, c, t);
                continue;
            }
            let (l0, l1) = (decke(px - loch - 0.5), boden(px + loch - 0.5) + 1);
            self.lauf(y, v0, l0, c, t);
            self.lauf(y, l1, v1, c, t);
            if leer < 0.0 {
                for x in l0..l1 {
                    self.rand(y, x, c, t, deckung(x));
                }
            } else {
                let (e0, e1) = (boden(px - leer), decke(px + leer));
                for x in (l0..e0.min(l1)).chain(e1.max(l0)..l1) {
                    self.rand(y, x, c, t, deckung(x));
                }
            }
        }
    }

    /// Vieleck (gerade-ungerade), je Zeile an vier Stellen geschnitten.
    pub fn vieleck(&mut self, ecken: &[(f32, f32)], c: u16, t: u32) {
        let n = ecken.len().min(ECKEN);
        if n < 3 {
            return;
        }
        let mut p = [(0f32, 0f32); ECKEN];
        let mut k = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for (z, &(x, y)) in p.iter_mut().zip(ecken) {
            *z = self.punkt(x, y);
            k = [k[0].min(z.0), k[1].min(z.1), k[2].max(z.0), k[3].max(z.1)];
        }
        let x0 = boden(k[0]).max(self.von);
        let x1 = decke(k[2]).min(self.nach).min(x0 + ZEILE_MAX as i32);
        if x0 >= x1 {
            return;
        }
        // Kanten von oben nach unten, einmal vorbereitet: Anfang, Ende, x am
        // Anfang, Steigung. (In jeder Viertelzeile neu geteilt, kostete der
        // Rahmen um einen Würfel 12 ms je Bild.)
        let mut kanten = [(0f32, 0f32, 0f32, 0f32); ECKEN];
        let mut zahl = 0;
        for i in 0..n {
            let (a, b) = (p[i], p[(i + 1) % n]);
            let (a, b) = if a.1 <= b.1 { (a, b) } else { (b, a) };
            if a.1 < b.1 {
                kanten[zahl] = (a.1, b.1, a.0 - x0 as f32, (b.0 - a.0) / (b.1 - a.1));
                zahl += 1;
            }
        }
        let kanten = &kanten[..zahl];
        // Deckung der Zeile in 1/1024; angefasst wird je Zeile nur, was
        // zwischen dem ersten und dem letzten Schnitt liegt (schräge Linien
        // haben einen grossen Umriss und wenig Fläche)
        let mut deckung = [0u16; ZEILE_MAX];
        let breit = (x1 - x0) as usize;
        // Schnitte in 1/256 Punkt, aufsteigend
        let mut xs = [0u32; ECKEN];
        for y in boden(k[1]).max(self.ab)..decke(k[3]).min(self.bis) {
            let (mut von, mut bis) = (breit, 0);
            for teil in 0..4 {
                let yc = y as f32 + 0.125 + 0.25 * teil as f32;
                let mut m = 0;
                for &(oben, unten, x, steigung) in kanten {
                    if oben <= yc && yc < unten {
                        let v = (((x + (yc - oben) * steigung) * 256.0) as i32).clamp(0, (breit as i32) << 8) as u32;
                        let mut j = m;
                        while j > 0 && xs[j - 1] > v {
                            xs[j] = xs[j - 1];
                            j -= 1;
                        }
                        xs[j] = v;
                        m += 1;
                    }
                }
                for paar in xs[..m].chunks_exact(2) {
                    let (a, b) = (paar[0], paar[1]);
                    if a >= b {
                        continue;
                    }
                    let (ia, ib) = ((a >> 8) as usize, ((b >> 8) as usize).min(breit - 1));
                    (von, bis) = (von.min(ia), bis.max(ib + 1));
                    if ia == ib {
                        deckung[ia] += (b - a) as u16;
                    } else {
                        deckung[ia] += 256 - (a & 255) as u16;
                        deckung[ib] += (b - ((ib as u32) << 8)) as u16;
                        for d in &mut deckung[ia + 1..ib] {
                            *d += 256;
                        }
                    }
                }
            }
            let mut i = von;
            while i < bis {
                let d = deckung[i];
                let mut j = i + 1;
                while j < bis && deckung[j] == d {
                    j += 1;
                }
                deckung[i..j].fill(0);
                let anteil = (u32::from(d) * t + 512) >> 10;
                let (a, b) = (x0 + i as i32, x0 + j as i32);
                if self.auf.is_some() {
                    self.lauf(y, a, b, c, anteil);
                } else if anteil > 0 {
                    punkte(self.stueck(y, a, b), c, anteil);
                }
                i = j;
            }
        }
    }

    /// Zeichen `g` mit der linken oberen Ecke (`x`, `y`) quer – nur im
    /// Bildspeicher: Schrift geht nie mit der Szene.
    pub fn zeichen(&mut self, g: &Zeichen, x: i32, y: i32, c: u16) {
        let (b, h) = (i32::from(g.b), i32::from(g.h));
        let k = self.kasten([x as f32, y as f32, (x + b) as f32, (y + h) as f32]);
        self.abspielen(&g.laeufe, k[0] as i32, k[1] as i32, (self.lage == Lage::Rechts).then_some(h), c);
    }
}

/// Ein Stück einer Zeile mit Anteil `t` (0..=32) mischen, 32 = deckend.
#[inline(always)]
fn punkte(s: &mut [u16], c: u16, t: u32) {
    if s.len() < 12 {
        // Für so wenige lohnt der Anlauf nicht; dasselbe wie [`mix`], die
        // Farbe ist aber nur einmal gespreizt und malgenommen.
        if t >= 32 {
            return s.iter_mut().for_each(|p| *p = c);
        }
        const FELDER: u32 = 0x07E0_F81F;
        let spreizen = |v: u16| (u32::from(v) | u32::from(v) << 16) & FELDER;
        let (farbe, rest) = (spreizen(c) * t, 32 - t);
        for p in s {
            let m = ((spreizen(*p) * rest + farbe) >> 5) & FELDER;
            *p = (m | m >> 16) as u16;
        }
    } else if t >= 32 {
        fuellen(s, c);
    } else {
        faerben(s, c, t);
    }
}

/// Eine Zeile eines Rechtecks mit runden Ecken.
struct Reihe {
    /// linke und rechte Kante
    a: f32,
    b: f32,
    /// So viele Punkte weit ist die Kante hier schräg (in der Rundung).
    steil: f32,
    /// Anteil der Zeile, der drin liegt
    hoch: f32,
}

impl Reihe {
    fn neu(k: &[f32; 4], r: f32, ky: f32, y: i32) -> Option<Reihe> {
        let hoch = (((y + 1) as f32).min(k[3]) - (y as f32).max(k[1])).min(1.0);
        let m = y as f32 + 0.5;
        // Abstand zur Mitte der Ecke, in Punkten quer
        let dy = (k[1] + r * ky - m).max(m - (k[3] - r * ky)) / ky;
        let (mut ein, mut steil) = (0.0, 0.0);
        if r > 0.0 && dy > 0.0 {
            let dx = sqrt((r * r - dy * dy).max(0.0));
            ein = r - dx;
            steil = (dy / dx.max(1.0)).min(6.0) * 0.5;
        }
        let (a, b) = (k[0] + ein, k[2] - ein);
        (hoch > 0.0 && a < b).then_some(Reihe { a, b, steil, hoch })
    }

    /// Punkte, die etwas abbekommen (von, bis).
    fn umriss(&self) -> (i32, i32) {
        (boden(self.a - self.steil), decke(self.b + self.steil))
    }

    /// Punkte, die ganz drin liegen.
    fn voll(&self) -> (i32, i32) {
        (decke(self.a + self.steil), boden(self.b - self.steil))
    }

    fn deckung(&self, x: i32) -> f32 {
        let l = x as f32;
        let d = if self.steil > 0.0 {
            let k = 1.0 / (2.0 * self.steil + 1.0);
            ((l + 0.5 - self.a) * k).min((self.b - l - 0.5) * k) + 0.5
        } else {
            (l + 1.0).min(self.b) - l.max(self.a)
        };
        d.clamp(0.0, 1.0) * self.hoch
    }
}

/// Ein geglättetes Zeichen, Lage ab der linken oberen Ecke der Zelle.
pub struct Zeichen {
    schluessel: u32,
    pub b: u16,
    pub h: u16,
    pub dx: i16,
    pub dy: i16,
    /// wie es bei [`Lage::Links`] im Speicher liegt
    laeufe: Vec<u32>,
}

/// Fertige Zeichen, für immer behalten: Es gibt nur die paar Dutzend Zeichen
/// in zwei, drei Grössen (am Waveshare je rund 0,7 bis 6 KB). Offene Ablage,
/// nur angehängt – gelesen wird von beiden Kernen.
static FERTIG: [AtomicPtr<Zeichen>; 512] = [const { AtomicPtr::new(core::ptr::null_mut()) }; 512];

/// Welcher Satz: 5×7 mit Umlauten oder der winzige 3×5.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Satz {
    Gross,
    Winzig,
}

/// Zeichen `ch` mit `einheit` Displaypunkten je Kästchen des Zeichensatzes.
/// None: nichts zu zeichnen (Leerzeichen).
pub fn zeichen(ch: char, satz: Satz, einheit: f32) -> Option<&'static Zeichen> {
    if ch == ' ' {
        return None;
    }
    // (Einheit in Sechzehnteln, höchstens 64)
    let e16 = ((einheit * 16.0 + 0.5) as u32).clamp(8, 1023);
    let schluessel = (ch as u32 & 0xFFFF) << 16 | u32::from(satz == Satz::Winzig) << 15 | e16;
    let start = (schluessel.wrapping_mul(2_654_435_761) >> 23) as usize;
    for i in 0..FERTIG.len() {
        let platz = &FERTIG[(start + i) % FERTIG.len()];
        let p = platz.load(Acquire);
        if p.is_null() {
            let neu = Box::into_raw(Box::new(malen(ch, satz, e16 as f32 / 16.0, schluessel)));
            match platz.compare_exchange(core::ptr::null_mut(), neu, Release, Acquire) {
                // SAFETY: eben angelegt, wird nie freigegeben.
                Ok(_) => return Some(unsafe { &*neu }),
                Err(_) => {
                    // SAFETY: niemand sonst kennt `neu`.
                    drop(unsafe { Box::from_raw(neu) });
                    return zeichen(ch, satz, einheit);
                }
            }
        }
        // SAFETY: Einträge bleiben für immer.
        let z = unsafe { &*p };
        if z.schluessel == schluessel {
            return Some(z);
        }
    }
    None
}

/// Kästchen eines Zeichens: Zeilen (Bit 0 = links), Breite; Zeile 0 liegt zwei
/// Kästchen über der Grundzelle (Umlautpunkte).
fn kaestchen(ch: char, satz: Satz) -> ([u8; 9], i32) {
    let mut z = [0u8; 9];
    let mut setzen = |rows: &[u8], b: u32| {
        for (z, &r) in z[2..].iter_mut().zip(rows) {
            for x in 0..b {
                *z |= (r >> (b - 1 - x) & 1) << x;
            }
        }
    };
    if satz == Satz::Winzig {
        setzen(&tiny_glyph(ch), 3);
        return (z, 3);
    }
    let grund = match ch {
        'Ä' | 'ä' => 'A',
        'Ö' | 'ö' => 'O',
        'Ü' | 'ü' => 'U',
        c => c,
    };
    setzen(&glyph(grund), 5);
    if grund != ch {
        z[0] |= 0b01010;
    }
    (z, 5)
}

/// Aus den Kästchen ein geglättetes Zeichen machen: Nachbarn werden mit einem
/// runden Strich verbunden, schräge Knicke zu Bögen. So bleibt die Schrift des
/// Spiels, nur ohne Treppen – und braucht keine Daten im Flash.
#[cfg_attr(target_os = "espidf", optimize(size))]
fn malen(ch: char, satz: Satz, e: f32, schluessel: u32) -> Zeichen {
    let (z, breite) = kaestchen(ch, satz);
    let an = |x: i32, y: i32| (0..breite).contains(&x) && (0..9).contains(&y) && z[y as usize] >> x & 1 != 0;
    let dick = if satz == Satz::Winzig { 0.46 } else { 0.56 } * e;
    let rand = decke(dick - 0.5 * e).max(0) + 1;
    let (b, h) = (decke(breite as f32 * e) + 2 * rand, decke(9.0 * e) + 2 * rand);
    let mut d = alloc::vec![0u8; ((b * h) as usize).max(4 * PLATZ_MIN)];
    // Mitte eines Kästchens in Punkten des Felds
    let mitte = |x: i32, y: i32| ((x as f32 + 0.5) * e + rand as f32, (y as f32 + 0.5) * e + rand as f32);
    let mut strich = |a: (f32, f32), b_: (f32, f32), r: f32| {
        let (vx, vy) = (b_.0 - a.0, b_.1 - a.1);
        let l2 = vx * vx + vy * vy;
        let je_l2 = if l2 > 0.0 { 1.0 / l2 } else { 0.0 };
        // (Quadrate der Abstände, ab denen ein Punkt ganz draussen und ganz
        // drin ist: Nur dazwischen braucht es die Wurzel)
        let (aussen, innen) = ((r + 0.5) * (r + 0.5), if r > 0.5 { (r - 0.5) * (r - 0.5) } else { -1.0 });
        let (x0, x1) = (boden(a.0.min(b_.0) - r - 1.0).max(0), decke(a.0.max(b_.0) + r + 1.0).min(b));
        let (y0, y1) = (boden(a.1.min(b_.1) - r - 1.0).max(0), decke(a.1.max(b_.1) + r + 1.0).min(h));
        for y in y0..y1 {
            let qy = y as f32 + 0.5 - a.1;
            for (p, x) in d[(y * b + x0) as usize..(y * b + x1.max(x0)) as usize].iter_mut().zip(x0..) {
                if *p >= 32 {
                    continue;
                }
                let qx = x as f32 + 0.5 - a.0;
                let s = ((qx * vx + qy * vy) * je_l2).clamp(0.0, 1.0);
                let (ex, ey) = (qx - s * vx, qy - s * vy);
                let q = ex * ex + ey * ey;
                if q < aussen {
                    let k = if q <= innen { 32 } else { ((r + 0.5 - sqrt(q)).clamp(0.0, 1.0) * 32.0 + 0.5) as u8 };
                    *p = (*p).max(k);
                }
            }
        }
    };
    for y in 0..9 {
        for x in 0..breite {
            if !an(x, y) {
                continue;
            }
            // Nachbarn: gerade immer, schräg nur ohne Umweg über die Ecke
            let mut nach = [(0i32, 0i32); 8];
            let mut n = 0;
            for (dx, dy) in [(1, 0), (0, 1), (-1, 0), (0, -1), (1, 1), (-1, 1), (-1, -1), (1, -1)] {
                if an(x + dx, y + dy) && (dx == 0 || dy == 0 || (!an(x + dx, y) && !an(x, y + dy))) {
                    nach[n] = (dx, dy);
                    n += 1;
                }
            }
            let m = mitte(x, y);
            let halb = |(dx, dy): (i32, i32)| (m.0 + dx as f32 * 0.5 * e, m.1 + dy as f32 * 0.5 * e);
            if n == 0 {
                strich(m, m, dick * 1.12);
                continue;
            }
            // Knick um 45°: Bogen zwischen den Mitten der beiden Strecken
            let (u, v) = (nach[0], nach[1]);
            if n == 2 && u.0 * v.0 + u.1 * v.1 == -1 && (u.0 == 0 || u.1 == 0) != (v.0 == 0 || v.1 == 0) {
                let (a, c) = (halb(u), halb(v));
                let mut vor = a;
                for i in 1..=4 {
                    let s = i as f32 * 0.25;
                    let (p, q, r) = ((1.0 - s) * (1.0 - s), 2.0 * s * (1.0 - s), s * s);
                    let hier = (p * a.0 + q * m.0 + r * c.0, p * a.1 + q * m.1 + r * c.1);
                    strich(vor, hier, dick);
                    vor = hier;
                }
                continue;
            }
            for &k in &nach[..n] {
                strich(m, halb(k), dick);
            }
        }
    }
    // Zeilen des Speichers sind Spalten des Zeichens, die rechte zuerst
    let mut l = laeufe(0, b as usize, 0);
    for i in 0..b {
        for v in 0..h {
            let t = d[(v * b + b - 1 - i) as usize];
            if t > 0 {
                anfuegen(&mut l, i as usize, v as u32, v as u32 + 1, t.into());
            }
        }
    }
    abrunden(&mut l);
    Zeichen { schluessel, b: b as u16, h: h as u16, dx: -rand as i16, dy: (-rand - runden(2.0 * e)) as i16, laeufe: l }
}

/// Ein Befehl in den Punkten seines Ziels (quer).
#[derive(Clone, Copy)]
enum Teil {
    Rund { k: [f32; 4], r: f32, dicke: f32 },
    Scheibe { cx: f32, cy: f32, r: f32, innen: f32 },
    /// Ecken `ab..ab + n` in [`Nativ::ecken`].
    Vieleck { ab: u32, n: u32 },
    Zeichen { g: &'static Zeichen, x: i32, y: i32 },
}

#[derive(Clone)]
struct Strich {
    teil: Teil,
    c: u16,
    /// Anteil 0..=32
    t: u32,
    /// Umriss quer in Displaypunkten
    k: [f32; 4],
    /// Dasselbe fertig gerechnet
    fertig: Option<Arc<Laeufe>>,
}

/// Kennung aus vielen Zahlen. Gedreht wird, weil Malnehmen nur nach oben
/// mischt: Runde Kommazahlen unterscheiden sich nur in ihren oberen Bits.
const HASH: u32 = 0x811C_9DC5;
fn hash(h: u32, v: u32) -> u32 {
    (h ^ v).wrapping_mul(0x9E37_79B1).rotate_left(15)
}

impl Strich {
    /// Form, Lage und Anteil (ohne Farbe) in `h` einrechnen.
    fn hash(&self, ecken: &[(f32, f32)], h: u32) -> u32 {
        let f = |h, v: f32| hash(h, v.to_bits());
        let h = hash(h, self.t);
        match self.teil {
            Teil::Rund { k, r, dicke } => k.into_iter().chain([r, dicke]).fold(h, f),
            Teil::Scheibe { cx, cy, r, innen } => [cx, cy, r, innen].into_iter().fold(hash(h, 1), f),
            Teil::Vieleck { ab, n } => ecken[ab as usize..(ab + n) as usize].iter().fold(hash(h, 2), |h, p| f(f(h, p.0), p.1)),
            Teil::Zeichen { g, x, y } => [g.schluessel, x as u32, y as u32].into_iter().fold(h, hash),
        }
    }

    fn zeichnen(&self, ecken: &[(f32, f32)], f: &mut Flaeche<'_>) {
        if let Some(l) = self.fertig.as_deref().filter(|l| l[2] == f.kennung()) {
            return f.abspielen(l, 0, l[0] as i32, None, self.c);
        }
        match self.teil {
            Teil::Rund { k, r, dicke } => f.rund(k, r, dicke, self.c, self.t),
            Teil::Scheibe { cx, cy, r, innen } => f.scheibe(cx, cy, r, innen, self.c, self.t),
            Teil::Vieleck { ab, n } => f.vieleck(&ecken[ab as usize..(ab + n) as usize], self.c, self.t),
            Teil::Zeichen { g, x, y } => f.zeichen(g, x, y, self.c),
        }
    }

    /// Die Form in die Läufe für die Fläche `f` rechnen.
    #[cfg_attr(target_os = "espidf", optimize(size))]
    #[inline(never)]
    fn aufnehmen(&self, ecken: &[(f32, f32)], mut f: Flaeche<'_>) -> Arc<Laeufe> {
        // (die Kanten reichen höchstens einen Punkt über den Umriss)
        let k = f.kasten(self.k);
        f.ab = (boden(k[1]) - 1).clamp(0, ZEILE_MAX as i32);
        f.bis = (decke(k[3]) + 2).clamp(f.ab, ZEILE_MAX as i32);
        f.auf = Some(laeufe(f.ab, (f.bis - f.ab) as usize, f.kennung()));
        self.zeichnen(ecken, &mut f);
        let mut l = f.auf.unwrap_or_default();
        abrunden(&mut l);
        l.into()
    }
}

/// Eine Form, die in den letzten Bildern vorkam.
struct Eintrag {
    hash: u32,
    /// zuletzt im wievielten Bild
    bild: u32,
    laeufe: Option<Arc<Laeufe>>,
}

/// So viele Formen (Würfelwelt: rund 70); danach weicht die älteste.
const FORMEN: usize = 128;

#[derive(Default)]
struct Ablage {
    bild: u32,
    formen: Vec<Eintrag>,
}

impl Ablage {
    /// Läufe zur Form `hash`: gemerkt oder – wenn sie schon im vorigen Bild
    /// vorkam – jetzt mit `neu` gerechnet, höchstens eine je Bild. `ab`: wo
    /// sie vermutlich steht (die Reihenfolge ist meist dieselbe).
    #[cfg_attr(target_os = "espidf", optimize(size))]
    fn suchen(&mut self, hash: u32, ab: &mut usize, frei: &mut bool, neu: impl FnOnce() -> Arc<Laeufe>) -> Option<Arc<Laeufe>> {
        let n = self.formen.len();
        let Some(i) = (*ab..n).chain(0..n.min(*ab)).find(|&i| self.formen[i].hash == hash) else {
            let e = Eintrag { hash, bild: self.bild, laeufe: None };
            if n < FORMEN {
                self.formen.push(e);
            } else if let Some(alt) = self.formen.iter_mut().max_by_key(|e| self.bild.wrapping_sub(e.bild)) {
                *alt = e;
            }
            return None;
        };
        *ab = i + 1;
        let e = &mut self.formen[i];
        if e.laeufe.is_none() && *frei && e.bild.wrapping_add(1) == self.bild {
            *frei = false;
            e.laeufe = Some(neu());
        }
        e.bild = self.bild;
        e.laeufe.clone()
    }
}

/// Eine aufgezeichnete Form in den Einheiten der Anzeigen, unabhängig davon,
/// wohin sie gezeichnet wird (siehe `Overlay::formen`).
#[derive(Clone, Copy, Debug)]
pub enum Form<'a> {
    /// x, y, Breite, Höhe, Radius der Ecken, Dicke der Linie (0 = gefüllt)
    Rund(f32, f32, f32, f32, f32, f32),
    /// Mitte, Radius, innerer Radius (0 = Scheibe)
    Scheibe(f32, f32, f32, f32),
    Vieleck(&'a [(f32, f32)]),
    Text { x: i32, y: i32, text: &'a str, satz: Satz, faktor: i32 },
}

/// Bis zu so vielen Displaypunkten kommt eine durchscheinende Fläche gleich in
/// den Bildspeicher (kleine Symbole und Knäufe bleiben so scharf).
const KLEIN: f32 = 8000.0;
/// Ab so vielen Punkten kommen alle Formen mit der Szene. Jede scharfe Form
/// liest und schreibt den Bildspeicher noch einmal; bei 720×1280 Punkten
/// kosteten Knöpfe, Ringe und Kästchen zwei Drittel der Anzeigen und damit die
/// halbe Bildrate (K366). Die Schrift bleibt überall scharf.
const GROSS: usize = 600_000;

/// Kostet das Vergrössern der Szene auf dieses Display schon fast die Zeit
/// eines Bildes?
pub fn gross(panel: (usize, usize)) -> bool {
    panel.0 * panel.1 > GROSS
}

/// So gross ist ein Knopf höchstens (Displaypunkte), und so lang ein Zeichen.
const KNOPF: f32 = 40_000.0;
const LANG: f32 = 64.0;

/// Lage der Anzeigen und der Szene auf dem Display.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Masse {
    /// Punkte je Einheit der Anzeigen, Ecke der Anzeigen
    pub m: f32,
    pub ox: f32,
    pub oy: f32,
    /// Szene: Punkte je Displaypunkt, Ecke auf dem Display
    pub sx: f32,
    pub sy: f32,
    pub rx: f32,
    pub ry: f32,
    /// Szene und Anzeigen auf dem Display (x0, y0, x1, y1), Display.
    szene: [f32; 4],
    anzeigen: [f32; 4],
    panel: (f32, f32),
    /// Nur die Schrift kommt scharf darüber, Knöpfe, Ringe und Symbole
    /// kommen mit der Szene ([`GROSS`]).
    sparsam: bool,
}

impl Masse {
    /// Anzeigen `einheiten` gross und eine `szene` grosse Szene auf einem
    /// `panel` grossen Display (alles quer), beide mittig.
    pub fn neu(einheiten: (usize, usize), szene: (usize, usize), panel: (usize, usize)) -> Masse {
        let f = |v: usize| v.max(1) as f32;
        let m = (f(panel.0) / f(einheiten.0)).min(f(panel.1) / f(einheiten.1));
        let l = crate::present::Layout::new(szene.0, szene.1, panel.1, panel.0, false);
        let ox = runden((f(panel.0) - f(einheiten.0) * m) * 0.5) as f32;
        let oy = runden((f(panel.1) - f(einheiten.1) * m) * 0.5) as f32;
        let (rx, ry) = (l.margin_long() as f32, l.margin_short() as f32);
        Masse {
            m,
            ox,
            oy,
            sx: 16.0 / l.scale16 as f32,
            sy: 16.0 / l.scale16_kurz as f32,
            rx,
            ry,
            szene: [rx, ry, rx + l.scaled(szene.0) as f32, ry + l.scaled_kurz(szene.1) as f32],
            anzeigen: [ox, oy, ox + f(einheiten.0) * m, oy + f(einheiten.1) * m],
            panel: (f(panel.0), f(panel.1)),
            sparsam: gross(panel),
        }
    }

    /// Punkt der Szene → Einheiten der Anzeigen (Sterne, Umriss eines Blocks).
    pub fn aus_szene(&self, x: f32, y: f32) -> (f32, f32) {
        ((x / self.sx + self.rx - self.ox) / self.m, (y / self.sy + self.ry - self.oy) / self.m)
    }

    /// Was die Anzeigen von Rand zu Rand füllt (Abtönung, Fusszeile), soll
    /// auch das Display füllen, wenn dieses höher oder breiter ist.
    fn bis_zum_rand(&self, mut k: [f32; 4]) -> [f32; 4] {
        let a = &self.anzeigen;
        if k[0] <= a[0] && k[2] >= a[2] {
            (k[0], k[2]) = (0.0, self.panel.0);
            if k[1] <= a[1] {
                k[1] = 0.0;
            }
            if k[3] >= a[3] {
                k[3] = self.panel.1;
            }
        }
        k
    }
}

/// Die beiden Listen eines Bilds.
#[derive(Default)]
pub struct Nativ {
    weich: Vec<Strich>,
    scharf: Vec<Strich>,
    ecken: Vec<(f32, f32)>,
    ky: f32,
    an: bool,
    /// Balken links und rechts der Szene (Doom und Quake sind 4:3): ihre
    /// Breite, ihre Farbe je Zeile quer, und eine Kennung für ihren Inhalt.
    /// Der PPA schreibt dort nie; gezeichnet wird nur, was sich ändert.
    balken: usize,
    farben: Vec<u16>,
    kennung: u32,
    /// Zeilen quer, die über und unter der Szene frei bleiben (Szene, die das
    /// Display nicht genau füllt): in jedem Bild schwarz.
    oben_unten: (usize, usize),
}

/// Liegt `i` ganz in der Form `s`?
fn deckt(s: &Strich, i: &[f32; 4]) -> bool {
    match s.teil {
        Teil::Rund { k, dicke, .. } if dicke <= 0.0 => i[0] >= k[0] - 0.5 && i[1] >= k[1] - 0.5 && i[2] <= k[2] + 0.5 && i[3] <= k[3] + 0.5,
        Teil::Scheibe { cx, cy, r, innen } if innen <= 0.0 => {
            let (dx, dy) = ((cx - i[0]).max(i[2] - cx), (cy - i[1]).max(i[3] - cy));
            dx * dx + dy * dy <= r * r
        }
        // (Vielecke: der Kasten genügt)
        Teil::Vieleck { .. } => i[0] >= s.k[0] && i[1] >= s.k[1] && i[2] <= s.k[2] && i[3] <= s.k[3],
        _ => false,
    }
}

fn beruehrt(a: &[f32; 4], b: &[f32; 4]) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

impl Nativ {
    /// Nichts Natives in diesem Bild.
    #[inline(never)]
    pub fn leeren(&mut self) {
        self.weich.clear();
        self.scharf.clear();
        self.ecken.clear();
        self.farben.clear();
        self.balken = 0;
        self.kennung = 0;
        self.an = false;
    }

    /// Farbe der Balken neben der Szene je Zeile (quer); ohne Aufruf schwarz.
    /// Nach [`Nativ::planen`].
    pub fn balken_farben(&mut self, farbe: &dyn Fn(usize) -> u16) {
        if self.balken > 0 {
            self.farben.iter_mut().enumerate().for_each(|(y, f)| *f = farbe(y));
        }
    }

    /// Kennung für den Inhalt der Balken (0: es gibt keine). Steht in einem
    /// Bildspeicher schon dieselbe, genügt dort die Szene.
    pub fn balken_kennung(&self) -> u32 {
        self.kennung
    }

    fn balken_merken(&mut self, m: &Masse) {
        self.balken = m.rx as usize;
        self.oben_unten = (m.szene[1] as usize, (m.panel.1 - m.szene[3]) as usize);
        if self.balken == 0 {
            return;
        }
        self.farben.resize(m.panel.1 as usize, 0);
        // alles, was in die Balken ragt
        let (links, rechts) = (m.szene[0], m.szene[2]);
        let h = self.scharf.iter().filter(|s| s.k[0] < links || s.k[2] > rechts).fold(HASH, |h, s| s.hash(&self.ecken, hash(h, s.c.into())));
        self.kennung = h.max(1);
    }

    /// Was wie im vorigen Bild dasteht, einmal rechnen und dann behalten.
    #[cfg_attr(target_os = "espidf", optimize(size))]
    fn merken(&mut self, m: &Masse) {
        // Hat gerade jemand anders die Ablage, beginnt hier eine neue.
        let alt = mit(|g| g.ablage.swap(core::ptr::null_mut(), Acquire));
        // SAFETY: stammt aus `Box::into_raw` unten; nach dem Tausch kennt sie
        // sonst niemand.
        let mut a = if alt.is_null() { Box::default() } else { unsafe { Box::from_raw(alt) } };
        a.bild = a.bild.wrapping_add(1);
        a.formen.reserve_exact(FORMEN - a.formen.len());
        let (mut ab, mut frei) = (0, true);
        let gedreht = mit(|g| g.gedreht.load(Relaxed));
        let (w, h) = (m.panel.0 as usize, m.panel.1 as usize);
        let breit = runden((m.szene[2] - m.szene[0]) * m.sx) as usize;
        let ky = self.ky;
        for (liste, weich) in [(&mut self.weich, true), (&mut self.scharf, false)] {
            for s in liste.iter_mut().filter(|s| !matches!(s.teil, Teil::Zeichen { .. })) {
                let f = || if weich { Flaeche::streifen(&mut [], breit, 0, ky) } else { Flaeche::hochkant(&mut [], h, w, 0, gedreht) };
                let schluessel = s.hash(&self.ecken, hash(hash(HASH, f().kennung()), ky.to_bits()));
                s.fertig = a.suchen(schluessel, &mut ab, &mut frei, || s.aufnehmen(&self.ecken, f()));
            }
        }
        let zurueck = mit(|g| g.ablage.swap(Box::into_raw(a), AcqRel));
        if !zurueck.is_null() {
            // SAFETY: wie oben.
            drop(unsafe { Box::from_raw(zurueck) });
        }
    }

    /// Ist das Bild geplant ([`Nativ::planen`])?
    pub fn an(&self) -> bool {
        self.an
    }

    /// Zahl der Befehle (weich, scharf) – Messung und Tests.
    pub fn anzahl(&self) -> (usize, usize) {
        (self.weich.len(), self.scharf.len())
    }

    /// Displaypunkte, die die scharfen Befehle höchstens berühren (Messung).
    pub fn flaeche(&self) -> f32 {
        self.scharf
            .iter()
            .map(|s| match s.teil {
                Teil::Scheibe { r, innen, .. } if innen > 0.0 => core::f32::consts::PI * (r * r - innen * innen),
                Teil::Rund { dicke, .. } if dicke > 0.0 => 2.0 * dicke * (s.k[2] - s.k[0] + s.k[3] - s.k[1]),
                _ => (s.k[2] - s.k[0]) * (s.k[3] - s.k[1]),
            })
            .sum()
    }

    /// Formen (Reihenfolge = Zeichenreihenfolge) auf die Listen verteilen.
    pub fn planen<'a>(&mut self, formen: impl Iterator<Item = (Form<'a>, u16, u32)>, m: &Masse) {
        self.leeren();
        self.an = true;
        self.ky = m.sy / m.sx;
        for (f, c, t) in formen {
            let t = t.min(32);
            if t == 0 {
                continue;
            }
            let (px, py) = (|x: f32| m.ox + x * m.m, |y: f32| m.oy + y * m.m);
            let s = match f {
                Form::Text { x, y, text, satz, faktor } => {
                    let e = m.m * faktor as f32;
                    let schritt = if satz == Satz::Winzig { 4 } else { ADVANCE };
                    for (i, ch) in text.chars().enumerate() {
                        let Some(g) = zeichen(ch, satz, e) else { continue };
                        let gx = runden(px((x + i as i32 * schritt * faktor) as f32)) + i32::from(g.dx);
                        let gy = runden(py(y as f32)) + i32::from(g.dy);
                        let k = [gx as f32, gy as f32, (gx + i32::from(g.b)) as f32, (gy + i32::from(g.h)) as f32];
                        self.scharf.push(Strich { teil: Teil::Zeichen { g, x: gx, y: gy }, c, t, k, fertig: None });
                    }
                    continue;
                }
                // (gerade Kanten auf ganze Punkte)
                Form::Rund(x, y, w, h, r, dicke) => {
                    let k = [px(x), py(y), px(x + w), py(y + h)].map(|v| runden(v) as f32);
                    if k[0] >= k[2] || k[1] >= k[3] {
                        continue;
                    }
                    let k = if r <= 0.0 { m.bis_zum_rand(k) } else { k };
                    Strich { teil: Teil::Rund { k, r: r * m.m, dicke: dicke * m.m }, c, t, k, fertig: None }
                }
                Form::Scheibe(x, y, r, innen) => {
                    let (cx, cy, r) = (px(x), py(y), r * m.m);
                    Strich { teil: Teil::Scheibe { cx, cy, r, innen: innen * m.m }, c, t, k: [cx - r, cy - r, cx + r, cy + r], fertig: None }
                }
                Form::Vieleck(p) => {
                    let ab = self.ecken.len();
                    self.ecken.extend(p.iter().map(|&(x, y)| (px(x), py(y))));
                    let mut k = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
                    for &(x, y) in &self.ecken[ab..] {
                        k = [k[0].min(x), k[1].min(y), k[2].max(x), k[3].max(y)];
                    }
                    Strich { teil: Teil::Vieleck { ab: ab as u32, n: p.len() as u32 }, c, t, k, fertig: None }
                }
            };
            let linie = matches!(s.teil, Teil::Scheibe { innen: d, .. } | Teil::Rund { dicke: d, .. } if d > 0.0);
            let flaeche = (s.k[2] - s.k[0]) * (s.k[3] - s.k[1]);
            let gross = flaeche > KLEIN && t < 32 && !linie || m.sparsam;
            // Liegt schon Scharfes halb darunter, gibt dessen Mitte den
            // Ausschlag (ein Zeichen am Rand einer Tafel: Der Unterschied ist
            // nicht zu sehen). Bei langen Linien und unter fast deckenden
            // Flächen fiele es auf; dort wird genau gezeichnet, solange die
            // Fläche (ein Knopf) nicht zu viel kostet.
            // (neben der Szene gibt es nur das Display)
            let drin = s.k[0] >= m.szene[0] - 0.5 && s.k[1] >= m.szene[1] - 0.5 && s.k[2] <= m.szene[2] + 0.5 && s.k[3] <= m.szene[3] + 0.5;
            let ganz = |u: &Strich| !beruehrt(&u.k, &s.k) || deckt(&s, &u.k);
            let kurz = |u: &Strich| (u.k[2] - u.k[0]).max(u.k[3] - u.k[1]) <= LANG;
            let genau = |u: &Strich| ganz(u) || (t <= 26 && (flaeche > KNOPF || kurz(u)));
            let weich = gross && drin && self.scharf.iter().all(genau);
            if !weich {
                self.scharf.push(s);
                continue;
            }
            for u in &mut self.scharf {
                let (x, y) = ((u.k[0] + u.k[2]) * 0.5, (u.k[1] + u.k[3]) * 0.5);
                if deckt(&s, &[x, y, x, y]) {
                    u.c = mix(u.c, c, t);
                }
            }
            // in die Punkte der Szene
            let (zx, zy) = (|x: f32| (x - m.rx) * m.sx, |y: f32| (y - m.ry) * m.sy);
            let teil = match s.teil {
                Teil::Rund { k, r, dicke } => Teil::Rund { k: [zx(k[0]), zy(k[1]), zx(k[2]), zy(k[3])], r: r * m.sx, dicke: dicke * m.sx },
                Teil::Scheibe { cx, cy, r, innen } => Teil::Scheibe { cx: zx(cx), cy: zy(cy), r: r * m.sx, innen: innen * m.sx },
                Teil::Vieleck { ab, n } => {
                    for p in &mut self.ecken[ab as usize..(ab + n) as usize] {
                        *p = (zx(p.0), zy(p.1));
                    }
                    s.teil
                }
                t => t,
            };
            // (Umriss ab hier in Zeilen der Szene)
            self.weich.push(Strich { teil, k: [0.0, zy(s.k[1]) - 1.0, 0.0, zy(s.k[3]) + 1.0], ..s });
        }
        self.balken_merken(m);
        self.merken(m);
    }

    /// Durchscheinende Flächen in den Streifen `px` der Szene (ab Zeile `ab`).
    pub fn weich(&self, px: &mut [u16], w: usize, ab: usize) {
        let mut f = Flaeche::streifen(px, w, ab, self.ky);
        let (y0, y1) = (f.ab as f32, f.bis as f32);
        for s in self.weich.iter().filter(|s| s.k[1] < y1 && s.k[3] > y0) {
            s.zeichnen(&self.ecken, &mut f);
        }
    }

    /// Bedeckt die Szene das ganze Display? Dann genügt [`Nativ::fenster`].
    pub fn fuellt(&self) -> bool {
        self.an && self.balken == 0 && self.oben_unten == (0, 0)
    }

    /// Wie [`Nativ::scharf`], aber nur in den Spalten `x0..x1` der Zeilen
    /// `y0..y1` des ganzen Bildspeichers `fb` (`panel_w` × `panel_h`,
    /// hochkant), und ohne Balken ([`Nativ::fuellt`]). Alle Fenster zusammen
    /// ergeben in jeder Reihenfolge dasselbe Bild. Liefert, ob etwas darin
    /// liegt.
    ///
    /// # Safety
    /// Das Fenster liegt in `fb`, und solange dieser Aufruf läuft, liest und
    /// schreibt sonst niemand darin.
    pub unsafe fn fenster(&self, fb: *mut u16, (panel_w, panel_h): (usize, usize), (x0, x1): (usize, usize), (y0, y1): (usize, usize), gedreht: bool) -> bool {
        mit(|g| g.gedreht.store(gedreht, Relaxed));
        let mut f = Flaeche::hochkant(&mut [], panel_w, panel_h, y0, gedreht);
        // SAFETY: Das Fenster liegt laut Aufrufer in `fb` und gehört ihm.
        f.px = unsafe { fb.add(y0 * panel_w) };
        (f.von, f.nach, f.bis) = (x0 as i32, x1 as i32, y1 as i32);
        // Fenster quer (die Zeilen des Speichers sind Spalten quer)
        let quer = |a: usize, b: usize, ganz: usize, um: bool| if um { ((ganz - b) as f32, (ganz - a) as f32) } else { (a as f32, b as f32) };
        let ((l, r), (o, u)) = (quer(y0, y1, panel_h, !gedreht), quer(x0, x1, panel_w, gedreht));
        let mut etwas = false;
        for s in self.scharf.iter().filter(|s| s.k[0] - 1.0 < r && s.k[2] + 1.0 > l && s.k[1] - 1.0 < u && s.k[3] + 1.0 > o) {
            s.zeichnen(&self.ecken, &mut f);
            etwas = true;
        }
        etwas
    }

    /// Alles Scharfe in die Zeilen ab `ab` des hochkant liegenden
    /// Bildspeichers – nach dem Vergrössern der Szene. Nur lesend: Beide Kerne
    /// zeichnen gleichzeitig je einen Teil. `balken`: auch neben der Szene
    /// (sonst steht dort schon dasselbe, siehe [`Nativ::balken_kennung`]).
    /// false: Hier gab es nichts zu zeichnen, `px` blieb unberührt.
    pub fn scharf(&self, px: &mut [u16], panel_w: usize, panel_h: usize, ab: usize, gedreht: bool, balken: bool) -> bool {
        mit(|g| g.gedreht.store(gedreht, Relaxed));
        let n = px.len() / panel_w;
        let mut etwas = false;
        // Zeilen des Speichers sind Spalten quer: Balken, Szene, Balken
        for (von, bis, rand) in [(0, self.balken, true), (self.balken, panel_h - self.balken, false), (panel_h - self.balken, panel_h, true)] {
            let (von, bis) = (von.max(ab), bis.min(ab + n));
            if von >= bis || (rand && !balken) {
                continue;
            }
            let teil = &mut px[(von - ab) * panel_w..(bis - ab) * panel_w];
            etwas |= rand || self.oben_unten != (0, 0);
            if rand {
                for z in teil.chunks_exact_mut(panel_w) {
                    if gedreht {
                        z.iter_mut().zip(self.farben.iter().rev()).for_each(|(p, &c)| *p = c);
                    } else {
                        z.copy_from_slice(&self.farben);
                    }
                }
            } else if self.oben_unten != (0, 0) {
                let (a, b) = if gedreht { (self.oben_unten.1, self.oben_unten.0) } else { self.oben_unten };
                for z in teil.chunks_exact_mut(panel_w) {
                    z[..a].fill(0);
                    z[panel_w - b..].fill(0);
                }
            }
            let mut f = Flaeche::hochkant(teil, panel_w, panel_h, von, gedreht);
            let (y0, y1) = (von as f32, bis as f32);
            let (x0, x1) = if gedreht { (y0, y1) } else { (panel_h as f32 - y1, panel_h as f32 - y0) };
            for s in self.scharf.iter().filter(|s| s.k[0] - 1.0 < x1 && s.k[2] + 1.0 > x0) {
                s.zeichnen(&self.ecken, &mut f);
                etwas = true;
            }
        }
        etwas
    }
}

/// Vorschau für den PC und die Tests: `fd` (Szene `szene` gross) so, wie es
/// auf einem `panel` grossen Display (quer) steht – vergrössert wie vom PPA
/// (bilinear), darüber die Anzeigen. Gezeichnet wird wie am Board hochkant in
/// zwei Hälften; zurück kommt das Bild quer.
pub fn vorschau(fd: &crate::app::FrameData, szene: (usize, usize), panel: (usize, usize), gedreht: bool) -> Vec<u16> {
    use crate::render::{Scratch, Target};
    let ((w, h), (pw, ph)) = (szene, panel);
    let l = crate::present::Layout::new(w, h, ph, pw, gedreht);
    let (mut farbe, mut s) = (alloc::vec![0u16; w * h], Scratch::default());
    for k in 0..l.strips() {
        let (y0, y1) = l.strip(k);
        let mut tiefe = alloc::vec![0u16; (y1 - y0) * w];
        fd.render_band(&mut s, &mut Target { color: &mut farbe[y0 * w..y1 * w], depth: &mut tiefe, w, h, row0: y0 });
    }
    let (bw, bh) = (l.scaled(w), l.scaled_kurz(h));
    let (mx, my) = (l.margin_long(), l.margin_short());
    // (Lage im Bildspeicher)
    let ziel = |x: usize, y: usize| if gedreht { x * ph + ph - 1 - y } else { (pw - 1 - x) * ph + y };
    let mut fb = alloc::vec![0u16; pw * ph];
    for y in 0..bh {
        let fy = ((y as f32 + 0.5) * h as f32 / bh as f32 - 0.5).clamp(0.0, (h - 1) as f32);
        let (y0, ty) = (fy as usize, ((fy - (fy as usize) as f32) * 32.0) as u32);
        let y1 = (y0 + 1).min(h - 1);
        for x in 0..bw {
            let fx = ((x as f32 + 0.5) * w as f32 / bw as f32 - 0.5).clamp(0.0, (w - 1) as f32);
            let (x0, tx) = (fx as usize, ((fx - (fx as usize) as f32) * 32.0) as u32);
            let x1 = (x0 + 1).min(w - 1);
            let (o, u) = (mix(farbe[y0 * w + x0], farbe[y0 * w + x1], tx), mix(farbe[y1 * w + x0], farbe[y1 * w + x1], tx));
            fb[ziel(mx + x, my + y)] = mix(o, u, ty);
        }
    }
    if fd.nativ().an() {
        let mitte = pw / 2;
        let (a, b) = fb.split_at_mut(mitte * ph);
        fd.nativ().scharf(a, ph, pw, 0, gedreht, true);
        fd.nativ().scharf(b, ph, pw, mitte, gedreht, true);
    }
    (0..pw * ph).map(|i| fb[ziel(i % pw, i / pw)]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::FrameData;
    use crate::gfx::Canvas;

    /// Ein Bild mit allem, was es gibt: 640×360 über einem Verlauf.
    fn probe(panel: Option<(usize, usize)>) -> FrameData {
        match panel {
            Some((w, h)) => einschalten(w, h),
            None => ausschalten(),
        }
        let mut fd = FrameData::new();
        fd.flach(640, 360, &|y| (y as u16 / 12) << 5, &mut |c: &mut Canvas| {
            c.text(20, 20, "SCHRIFT", 0xFFFF, 2);
            c.mix_disc(120.0, 260.0, 60.0, 0x1234, 16);
            c.mix_ring(120.0, 260.0, 60.0, 2.0, 0xFFFF, 24);
            c.tafel(300, 40, 300, 200, 18.0, 0x2104, 20);
            c.tafel_rand(300, 40, 300, 200, 18.0, 1.0, 0xFFE0, 32);
            c.text(330, 60, "TAFEL", 0xF800, 3);
            c.mix_poly(&[(400.0, 150.0), (440.0, 220.0), (360.0, 220.0)], 0x07E0, 32);
            c.fill_rect(500, 300, 40, 9, 0x001F);
        });
        fd.abschliessen();
        ausschalten();
        fd
    }

    #[test]
    fn grosse_durchscheinende_flaechen_bleiben_im_schnellen_ram() {
        for (panel, weich) in [((1280, 720), 6), ((800, 480), 2)] {
            let fd = probe(Some(panel));
            let n = fd.nativ();
            assert!(n.an());
            assert_eq!(n.anzahl().0, weich, "{panel:?}: Teller und Tafel gehen mit der Szene, am grossen Display alles ausser der Schrift");
            let schrift = n.scharf.iter().filter(|s| matches!(s.teil, Teil::Zeichen { .. })).count();
            assert_eq!(schrift, "SCHRIFTTAFEL".len(), "{panel:?}: Schrift ist immer scharf");
            assert_eq!(n.anzahl().1, schrift + 6 - weich, "{panel:?}");
            assert!(n.flaeche() < 90_000.0, "{panel:?}: {} Punkte im langsamen PSRAM", n.flaeche());
        }
        assert!(!probe(None).nativ().an(), "ausgeschaltet: wie früher über die Szene");
    }

    #[test]
    fn gedreht_ist_dasselbe_bild() {
        for panel in [(1280, 720), (800, 480)] {
            let fd = probe(Some(panel));
            let a = vorschau(&fd, (640, 360), panel, false);
            let b = vorschau(&fd, (640, 360), panel, true);
            // Die Kanten runden je Lage anders: höchstens ein Teil von 32.
            let nah = |a: u16, b: u16| {
                [(11, 31), (5, 63), (0, 31)].iter().all(|&(s, m)| ((a >> s & m) as i32 - (b >> s & m) as i32).abs() <= 4)
            };
            let schlecht = a.iter().zip(&b).filter(|&(&a, &b)| !nah(a, b)).count();
            assert_eq!(schlecht, 0, "{panel:?}");
        }
    }

    #[test]
    fn teile_ergeben_das_ganze() {
        let fd = probe(Some((1280, 720)));
        for gedreht in [false, true] {
            let mut ganz = alloc::vec![0x18E3u16; 1280 * 720];
            let mut teile = ganz.clone();
            let grund = ganz.clone();
            fd.nativ().scharf(&mut ganz, 720, 1280, 0, gedreht, true);
            let mut leer = 0;
            for (i, t) in teile.chunks_mut(720 * 32).enumerate() {
                if !fd.nativ().scharf(t, 720, 1280, i * 32, gedreht, true) {
                    assert!(*t == grund[..t.len()], "„nichts gezeichnet“ stimmt");
                    leer += 1;
                }
            }
            assert!(leer > 2, "{leer} Stücke ohne Anzeigen");
            assert!(ganz == teile);
            assert!(ganz.iter().filter(|&&p| p == 0xFFFF).count() > 1500, "Schrift da");
        }
    }

    /// Gemerkte Formen ergeben Punkt für Punkt dasselbe wie frisch gerechnete:
    /// in jeder Lage, in Stücken wie am Board, auch nach einem Wechsel der
    /// Farbe, des Menüs oder der Drehung.
    #[test]
    fn gemerkte_formen_sind_dasselbe() {
        for (panel, szene) in [((1280, 720), (640, 360)), ((800, 480), (640, 384)), ((800, 480), (512, 320)), ((800, 480), (320, 240))] {
            einschalten(panel.0, panel.1);
            let mut fd = FrameData::new();
            let mut n = 0;
            for i in 0..90 {
                let gedreht = (30..60).contains(&i);
                let menue = i >= 75;
                fd.flach(szene.0, szene.1, &|y| (y as u16 / 12) << 5, &mut |_| {});
                fd.overlay_raster(640, 360 + 24 * usize::from(panel.0 == 800), &mut |c: &mut Canvas| {
                    if menue {
                        c.tafel(100, 40, 400, 250, 18.0, 0x2104, 20);
                        c.tafel_rand(100, 40, 400, 250, 18.0, 1.0, 0xFFE0, 32);
                    }
                    c.mix_disc(120.3, 260.7, 60.0, 0x1234, 16);
                    c.mix_ring(120.3, 260.7, 60.0, 2.0, if i % 20 < 10 { 0xFFFF } else { 0x07FF }, 24);
                    // läuft mit dem Finger, zum Teil ausserhalb
                    c.mix_disc(600.0 + i as f32, 200.0, 25.0, 0xFFFF, 14);
                    c.mix_ring(5.0, 5.0, 25.0, 3.0, 0xF81F, 30);
                    c.mix_poly(&[(400.0, 150.0), (440.5, 220.0), (380.0, 190.0), (360.0, 220.0)], 0x07E0, 20 + i % 2);
                    c.mix_poly(&[(600.0, 340.0), (700.0, 380.0), (560.0, 400.0)], 0x07E0, 32);
                    c.fill_rect(500, 300, 40, 9, 0x001F);
                    c.text(330, 60, "TAFEL Ä", 0xF800, 3);
                    c.text(-9, 355, "RAND", 0xF800, 2);
                });
                fd.abschliessen();
                let gemerkt = fd.nativ();
                n = gemerkt.weich.iter().chain(&gemerkt.scharf).filter(|s| s.fertig.is_some()).count();
                let roh = |l: &[Strich]| l.iter().map(|s| Strich { fertig: None, ..s.clone() }).collect::<Vec<_>>();
                let einzeln = Nativ { weich: roh(&gemerkt.weich), scharf: roh(&gemerkt.scharf), ecken: gemerkt.ecken.clone(), farben: gemerkt.farben.clone(), ..*gemerkt };
                let bild = |n: &Nativ| {
                    let mut fb: Vec<u16> = (0..panel.0 * panel.1).map(|i| (i * 40503 >> 3) as u16).collect();
                    for (k, t) in fb.chunks_mut(32 * panel.1).enumerate() {
                        n.scharf(t, panel.1, panel.0, k * 32, gedreht, true);
                    }
                    let mut st: Vec<u16> = (0..szene.0 * szene.1).map(|i| (i * 40503 >> 3) as u16).collect();
                    for (k, t) in st.chunks_mut(8 * szene.0).enumerate() {
                        n.weich(t, szene.0, k * 8);
                    }
                    (fb, st)
                };
                assert!(bild(gemerkt) == bild(&einzeln), "{panel:?} Szene {szene:?} Bild {i}");
                if [29, 59, 74].contains(&i) {
                    assert!(n >= 5, "Stehendes ist gemerkt ({n} in Bild {i})");
                }
            }
            assert!(n >= 6, "auch das Menü ({n})");
            ausschalten();
        }
    }

    /// Formen auf ganzen Punkten bekommen verschiedene Kennungen.
    #[test]
    fn kennungen_sind_verschieden() {
        let mut alle = std::collections::BTreeSet::new();
        let mut n = 0;
        for (x, y) in (0..200).flat_map(|x| (0..100).map(move |y| (x as f32 * 4.0, y as f32 * 4.0))) {
            let k = [x, y, x + 8.0, y + 8.0];
            for teil in [Teil::Rund { k, r: 2.0, dicke: 0.0 }, Teil::Rund { k, r: 0.0, dicke: 2.0 }, Teil::Scheibe { cx: x, cy: y, r: 8.0, innen: 0.0 }] {
                alle.insert(Strich { teil, c: 0, t: 32, k, fertig: None }.hash(&[], HASH));
                n += 1;
            }
        }
        assert!(n - alle.len() <= 3, "{} von {n} gleich", n - alle.len());
    }

    /// Mehr Formen, als Platz haben, und jedes Bild andere: Es wird nichts
    /// verwechselt, und die Ablage wächst nicht.
    #[test]
    fn die_ablage_bleibt_klein() {
        einschalten(800, 480);
        let mut fd = FrameData::new();
        for i in 0..40 {
            fd.flach(640, 384, &|_| 0, &mut |c: &mut Canvas| {
                for k in 0..150 {
                    c.fill_rect(k * 4, i + k, 3, 3, 0xFFFF);
                }
            });
            fd.abschliessen();
            assert!(fd.nativ().scharf.iter().all(|s| s.fertig.is_none()));
        }
        ausschalten();
        mit(|g| {
            // SAFETY: gehört diesem Faden, und niemand hat sie gerade.
            let a = unsafe { &*g.ablage.load(Relaxed) };
            assert_eq!((a.formen.len(), a.formen.capacity()), (FORMEN, FORMEN));
        });
    }

    /// Fenster für Fenster in beliebiger Reihenfolge gezeichnet ist dasselbe
    /// wie über das ganze Bild, und kein Fenster fasst seine Nachbarn an.
    #[test]
    fn fenster_ergeben_dasselbe_bild() {
        for (panel, breite) in [((1280, 720), 128), ((1280, 720), 200), ((800, 480), 80)] {
            let mut app = crate::app::App::new(None);
            app.touch_always = true;
            for schritt in 0..5 {
                einschalten(panel.0, panel.1);
                for i in 0..40 {
                    app.update(crate::input::Input::buttons(if i < 2 { crate::input::btn::JUMP } else { 0 }), 1.0 / 30.0);
                }
                let mut fd = FrameData::new();
                app.prepare_scene(640, if panel.0 == 800 { 384 } else { 360 });
                app.build_triangles();
                app.swap_frame(&mut fd);
                fd.abschliessen();
                let (n, (pw, ph)) = (fd.nativ(), panel);
                assert!(n.fuellt());
                for gedreht in [false, true] {
                    // (Grund: überall anders, damit nichts zufällig passt)
                    let grund: Vec<u16> = (0..pw * ph).map(|i| (i as u32).wrapping_mul(0x9E37_79B1).rotate_right(11) as u16).collect();
                    let (mut soll, mut ist) = (grund.clone(), grund.clone());
                    n.scharf(&mut soll, ph, pw, 0, gedreht, false);
                    let (nx, ny) = (ph.div_ceil(breite), 5);
                    for i in 0..nx * ny {
                        let i = i * 7 % (nx * ny);
                        let (x, y) = (i / ny * breite, i % ny * (pw / ny));
                        let (xs, ys) = ((x, (x + breite).min(ph)), (y, y + pw / ny));
                        let vorher = ist.clone();
                        // SAFETY: Das Fenster liegt im Bild, und sonst fasst es niemand an.
                        let etwas = unsafe { n.fenster(ist.as_mut_ptr(), (ph, pw), xs, ys, gedreht) };
                        let daneben = (0..pw * ph).filter(|&i| ist[i] != vorher[i]).any(|i| !(xs.0..xs.1).contains(&(i % ph)) || !(ys.0..ys.1).contains(&(i / ph)));
                        assert!(!daneben, "nur im Fenster");
                        assert!(etwas || ist == vorher);
                    }
                    let falsch = soll.iter().zip(&ist).filter(|(a, b)| a != b).count();
                    assert_eq!(falsch, 0, "{panel:?} Schritt {schritt} gedreht {gedreht}");
                    assert!(soll != grund, "da steht etwas");
                }
                ausschalten();
            }
        }
    }

    /// 4:3 in der Mitte: Die Balken werden nur gezeichnet, wenn sich dort
    /// etwas ändert, und bleiben sonst unberührt.
    #[test]
    fn balken_neben_der_szene() {
        for panel in [(1280, 720), (800, 480)] {
            einschalten(panel.0, panel.1);
            let bild = |knopf: u16, punkt: i32| {
                let mut fd = FrameData::new();
                fd.flach(320, 240, &|_| 0x4208, &mut |_| {});
                fd.overlay_raster(640, 360, &mut |c: &mut Canvas| {
                    c.mix_disc(600.0, 100.0, 25.0, knopf, 20);
                    c.text(300 + punkt, 100, "A", 0xF800, 2);
                });
                fd.balken(&|y| y as u16);
                fd.abschliessen();
                fd
            };
            let (a, b, c) = (bild(0xFFFF, 0), bild(0xFFFF, 5), bild(0x07E0, 5));
            ausschalten();
            assert_ne!(a.nativ().balken_kennung(), 0);
            assert_eq!(a.nativ().balken_kennung(), b.nativ().balken_kennung(), "nur in der Szene anders");
            assert_ne!(b.nativ().balken_kennung(), c.nativ().balken_kennung());
            for gedreht in [false, true] {
                let v = vorschau(&c, (320, 240), panel, gedreht);
                assert_eq!(v[7 * panel.0], 7, "Farbe des Balkens in Zeile 7");
                assert_eq!(v[panel.1 / 2 * panel.0 + panel.0 / 2 - 40], 0x4208, "Szene in der Mitte");
                let (x, y) = (600 * panel.0 / 640, 100 * panel.0 / 640 + (panel.1 - 360 * panel.0 / 640) / 2);
                assert!(v[y * panel.0 + x] >> 5 & 0x3F > 30, "Knopf im Balken");
            }
            // Ohne Balken neu: dort ändert sich nichts.
            let mut fb = alloc::vec![0xAAAAu16; panel.0 * panel.1];
            c.nativ().scharf(&mut fb, panel.1, panel.0, 0, false, false);
            let rand = (panel.0 - panel.1 * 4 / 3) / 2 * panel.1;
            assert!(fb[..rand].iter().chain(&fb[panel.0 * panel.1 - rand..]).all(|&p| p == 0xAAAA));
            assert!(fb.iter().any(|&p| p == 0xF800));
        }
    }

    /// Eine lange Linie unter einem durchscheinenden Knopf behält ausserhalb
    /// ihre Farbe (Rahmen um den Block der Würfelwelt).
    #[test]
    fn lange_linie_unter_einem_knopf() {
        einschalten(1280, 720);
        let mut fd = FrameData::new();
        fd.flach(640, 360, &|_| 0x8410, &mut |c: &mut Canvas| {
            c.fill_rect(200, 179, 240, 2, 0x0000);
            c.mix_disc(320.0, 180.0, 27.0, 0xFFE0, 18);
        });
        fd.abschliessen();
        ausschalten();
        let v = vorschau(&fd, (640, 360), (1280, 720), false);
        assert_eq!(v[360 * 1280 + 420], 0x0000, "Linie links vom Knopf");
        assert_ne!(v[360 * 1280 + 640], 0x0000, "unter dem Knopf gefärbt");
    }

    /// Füllt die Szene das Display nicht genau, bleibt über und unter ihr
    /// nichts vom vorigen Bild stehen.
    #[test]
    fn freie_zeilen_werden_schwarz() {
        einschalten(800, 480);
        let mut fd = FrameData::new();
        fd.flach(320, 180, &|_| 0x8410, &mut |_| {});
        fd.overlay_raster(320, 192, &mut |c: &mut Canvas| c.fill_rect(10, 0, 20, 2, 0xF800));
        fd.abschliessen();
        ausschalten();
        for gedreht in [false, true] {
            let mut fb = alloc::vec![0xAAAAu16; 800 * 480];
            fd.nativ().scharf(&mut fb, 480, 800, 0, gedreht, true);
            let oben = |x: usize, y: usize| if gedreht { fb[x * 480 + 479 - y] } else { fb[(799 - x) * 480 + y] };
            assert_eq!((oben(400, 0), oben(400, 14), oben(400, 465), oben(400, 479)), (0, 0, 0, 0));
            assert_eq!((oben(400, 15), oben(400, 464)), (0xAAAA, 0xAAAA), "die Szene schreibt der PPA");
            assert_eq!(oben(40, 2), 0xF800, "Anzeige im freien Streifen");
        }
    }

    #[test]
    fn verdecktes_nimmt_den_ton_der_flaeche_an() {
        let mut n = Nativ::default();
        let m = Masse::neu((640, 384), (640, 384), (800, 480));
        let kasten = |x, y, w, h| Form::Rund(x, y, w, h, 0.0, 0.0);
        let formen = [(kasten(100.0, 100.0, 4.0, 4.0), 0xFFFF, 32), (kasten(0.0, 0.0, 640.0, 384.0), 0, 16)];
        n.planen(formen.into_iter(), &m);
        assert_eq!(n.anzahl(), (1, 1));
        assert_eq!(n.scharf[0].c, mix(0xFFFF, 0, 16));
        // Fast deckend und nur halb darüber: Punkt für Punkt.
        let formen = [(kasten(98.0, 100.0, 4.0, 4.0), 0xFFFF, 32), (kasten(100.0, 0.0, 300.0, 300.0), 0, 30)];
        n.planen(formen.into_iter(), &m);
        assert_eq!(n.anzahl(), (0, 2));
        // Am grossen Display liegt beides in der Szene, in dieser Reihenfolge.
        n.planen(formen.into_iter(), &Masse::neu((640, 360), (640, 360), (1280, 720)));
        assert_eq!(n.anzahl(), (2, 0));
        assert_eq!((n.weich[0].c, n.weich[1].c), (0xFFFF, 0));
    }

    /// Jedes Zeichen der Schrift bleibt in seiner Zelle und ist sichtbar.
    #[test]
    fn zeichen_haben_ihre_groesse() {
        for e in [1.25, 2.0, 2.5, 4.0, 8.0] {
            for ch in "ABCXYZ019ÄÖÜ●*#.:-".chars() {
                let z = zeichen(ch, Satz::Gross, e).expect("Zeichen");
                assert!(z.laeufe[z.laeufe[KOPF] as usize..].iter().any(|&w| w >> 22 >= 24), "{ch} bei {e}");
                assert!(4 * z.laeufe.capacity() > 1024, "{ch} bei {e}: käme am Board aus dem internen RAM");
                let rand = i32::from(-z.dx);
                assert!(rand as f32 <= 0.1 * e + 2.0, "{ch} bei {e}: Rand {rand}");
                assert!(core::ptr::eq(z, zeichen(ch, Satz::Gross, e).unwrap()), "nur einmal gemalt");
            }
            assert!(zeichen(' ', Satz::Gross, e).is_none());
        }
    }

    #[test]
    fn szenen_fuellen_das_display() {
        for (w, h) in [(1280, 720), (800, 480), (1280, 800)] {
            for (sw, sh) in szenen((w, h)) {
                let l = crate::present::Layout::new(sw, sh, h, w, false);
                assert_eq!((l.margin_long(), l.margin_short()), (0, 0), "{sw}×{sh} auf {w}×{h}");
                let ((a, b), c) = (l.ppa_scale16(), l.cpu_scale());
                assert_eq!((sw * c * a / 16, sh * c * b / 16), (w, h), "auch scharf");
                let r = l.strip_rows();
                assert!((r * l.scale16_kurz).is_multiple_of(16) && r * sw <= crate::present::STRIP_PX);
                assert!((punkt_verhaeltnis((sw, sh), (w, h)) - 1.0).abs() < 0.05);
            }
        }
    }

    /// Wo keine Balken nötig sind, gibt es keine; sonst ein Faktor für beide.
    #[test]
    fn masse_der_szene() {
        let m = Masse::neu((320, 180), (640, 360), (1280, 720));
        assert_eq!((m.m, m.ox, m.oy, m.sx, m.rx), (4.0, 0.0, 0.0, 0.5, 0.0));
        let m = Masse::neu((320, 180), (640, 360), (800, 480));
        assert_eq!((m.m, m.oy, m.ry), (2.5, 15.0, 15.0));
        let m = Masse::neu((320, 192), (512, 320), (800, 480));
        assert_eq!((m.m, m.oy, m.rx, m.ry), (2.5, 0.0, 0.0, 0.0));
        assert!((m.sx - 512.0 / 800.0).abs() < 1e-6 && (m.sy - 320.0 / 480.0).abs() < 1e-6);
    }
}
