//! ESP32-OS: Das Bild eines Fensters, in das gerade niemand zeichnet, klein
//! abgelegt. Ein Bild über den ganzen Schirm sind am Waveshare 1,8 MB; neben
//! dem Desktop und einem Programm blieb für den Browser nicht genug. Meist
//! ist es fast leer: Der Schreibtisch ist sein Hintergrundbild (das ohnehin
//! als [`Kulisse`] da ist) mit ein paar Symbolen, ein Programm vor allem
//! Fläche.
//!
//! In Feldern von 16 × 16 Punkten, damit der Compositor jedes Rechteck daraus
//! zeichnen kann ([`Gepackt::rechteck`]): Abgelegt darf auch sein, was zu sehen
//! ist. Ausgepackt wird erst, wenn wieder jemand hineinzeichnet. Der
//! Schreibtisch bleibt Punkt für Punkt gleich; bei Programmen zählt eine Stufe
//! Unterschied als dieselbe Farbe: Ihr Glas ist gerastert und würde sonst kaum
//! kleiner.
//!
//! Felder statt ganzer Zeilen: Der Compositor zeichnet Kachel für Kachel. Aus
//! ganzen Zeilen musste er dafür je Kachel 128-mal quer durch den PSRAM
//! springen; am Waveshare kosteten allein die Symbole bis 33 ms je Bild und
//! gepackte Programme unter einem gezogenen Fenster 15 (25.12.). Ein Feld liest
//! sich am Stück.

use crate::glas::Kulisse;
use crate::grafik::{Puffer, Zeichner};
use crate::mass::Mass;
use core::ops::Range;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::Arc;

/// So viele Bilder sind abgelegt.
static ANZAHL_BILDER: AtomicU32 = AtomicU32::new(0);

/// Ist überhaupt eines abgelegt? (Sonst braucht niemand danach zu suchen.)
pub(crate) fn gibt_es() -> bool {
    ANZAHL_BILDER.load(Relaxed) != 0
}

/// Eine Zeile ist eine Folge von Wörtern: oben die Art, darunter die Anzahl
/// der Punkte; bei `FARBE` folgt eine, bei `PUNKTE` folgen alle.
const GRUND: u16 = 0 << 14;
const FARBE: u16 = 1 << 14;
const PUNKTE: u16 = 2 << 14;
const ANZAHL: u16 = (1 << 14) - 1;

/// Die Wörter liegen in Stücken dieser Grösse: Ein Block von einigen hundert
/// KB fände gerade dann keinen Platz, wenn er gebraucht wird.
const STUECK: usize = 16 * 1024;

/// Kantenlänge der Felder (Gerätepunkte).
const FELD: usize = 16;
/// In `felder`, wie das Feld da liegt: als Läufe (0), Punkt für Punkt …
const ROH: u32 = 1;
/// … oder als 2, 4 oder 16 Farben und je Punkt 1, 2 oder 4 Bit, welche davon.
/// So liegen Text und Glas da: kleiner als ihre Läufe und schneller gelesen.
const PALETTE: u32 = 2;
/// Dort steht die Art.
const ART_AB: u32 = 28;
/// So viel kürzer müssen Läufe sein, damit sie sich lohnen: Symbole haben
/// überall kurze, und jeden zu lesen dauert länger als das Feld zu kopieren.
const ROH_AB: usize = FELD * FELD * 5 / 8;

/// … oder es hat nur eine Farbe: Sie steht gleich hier.
const EINFARBIG: u32 = 1 << 31;
/// … oder es zeigt nichts als den Grund. Den holt überall die DMA.
const OHNE: u32 = u32::MAX;

pub struct Gepackt {
    /// logische Punkte
    pub w: usize,
    pub h: usize,
    pub mass: Mass,
    /// Gerätepunkte
    gw: usize,
    gh: usize,
    /// Das Bild hinter `GRUND`: gleich gross, gleiche Lage
    grund: Option<Arc<Kulisse>>,
    stuecke: Vec<Vec<u16>>,
    /// je Feld Art << 28 | Stück << 16 | Stelle darin, oder [`EINFARBIG`]
    /// oder [`OHNE`]
    felder: Vec<u32>,
}

/// So viele Punkte ab dem Anfang sind in beiden gleich.
fn gleiche(a: &[u16], b: &[u16]) -> usize {
    a.iter().zip(b).take_while(|(a, b)| a == b).count()
}

/// Sind die Farben gleich oder je Anteil höchstens eine Stufe (von 32)
/// auseinander?
fn fast_gleich(a: u16, b: u16) -> bool {
    let nah = |a: u16, b: u16, n: u16| a.abs_diff(b) <= n;
    a == b || nah(a >> 11, b >> 11, 1) && nah(a >> 5 & 63, b >> 5 & 63, 2) && nah(a & 31, b & 31, 1)
}

/// Die Wörter `w` lesen, bis der Punkt `ende` erreicht ist (sie beginnen bei
/// `x`): je Lauf zwischen `x0` und `x1`, wo er beginnt und endet und was darin
/// liegt. Liefert die Wörter danach.
fn lesen<'a>(mut w: &'a [u16], mut x: usize, ende: usize, (x0, x1): (usize, usize), mut f: impl FnMut(Range<usize>, Lauf<'_>)) -> &'a [u16] {
    while x < ende {
        let (art, n) = (w[0] & !ANZAHL, usize::from(w[0] & ANZAHL));
        let (von, bis) = (x.max(x0), (x + n).min(x1));
        let weiter = match art {
            GRUND => 1,
            FARBE => 2,
            _ => 1 + n,
        };
        if von < bis {
            f(von..bis, match art {
                GRUND => Lauf::Grund,
                FARBE => Lauf::Farbe(w[1]),
                _ => Lauf::Punkte(&w[1 + von - x..1 + bis - x]),
            });
        }
        w = &w[weiter..];
        x += n;
    }
    w
}

/// Eine Reihe eines Felds, je zwei Punkte in einem Wort.
type Reihe = [u32; FELD / 2];

/// Ganze Reihen liegen meist auf geraden Stellen: acht Wörter statt sechzehn
/// einzelner Punkte.
#[inline(always)]
fn kopieren(ziel: &mut [u16], q: &[u16]) {
    let (z, p) = (ziel.as_mut_ptr().cast::<Reihe>(), q.as_ptr().cast::<Reihe>());
    if ziel.len() == FELD && q.len() == FELD && z.is_aligned() && p.is_aligned() {
        // SAFETY: Beide sind genau so lang und liegen richtig (eben geprüft).
        unsafe { z.write(p.read()) };
    } else {
        ziel.copy_from_slice(q);
    }
}

/// Ein Feld aus wenigen Farben: zuerst die Farben, dann je Reihe `bits` Wörter.
struct Palette<'a> {
    w: &'a [u16],
    bits: usize,
    /// bis 2 Bit: die Farben für je zwei Punkte
    paare: [u32; 16],
}

impl<'a> Palette<'a> {
    #[inline(always)]
    fn neu(w: &'a [u16], art: u32) -> Self {
        let bits = 1 << (art - PALETTE);
        let mut p = Palette { w, bits, paare: [0; 16] };
        if bits < 4 {
            for i in 0..1 << (2 * bits) {
                p.paare[i] = p.paar(i, bits);
            }
        }
        p
    }

    /// Die Farben zu den Nummern im Paar `i`.
    #[inline(always)]
    fn paar(&self, i: usize, bits: usize) -> u32 {
        let farbe = |i: usize| u32::from(self.w[i & ((1 << bits) - 1)]);
        farbe(i) | farbe(i >> bits) << 16
    }

    #[inline(always)]
    fn reihe(&self, y: usize) -> Reihe {
        let w = &self.w[(1 << self.bits) + y * self.bits..];
        match self.bits {
            1 => core::array::from_fn(|i| self.paare[usize::from(w[0]) >> (2 * i) & 3]),
            2 => core::array::from_fn(|i| self.paare[usize::from(w[i / 4]) >> (i % 4 * 4) & 15]),
            _ => core::array::from_fn(|i| self.paar(usize::from(w[i / 2]) >> (i % 2 * 8), 4)),
        }
    }
}

/// Die Punkte einer Reihe.
fn punkte(r: &Reihe) -> &[u16; FELD] {
    // SAFETY: gleich viele Bytes, und u16 stellt weniger Ansprüche an die Lage.
    // Der erste Punkt steht unten im Wort (RISC-V und x86).
    unsafe { &*core::ptr::from_ref(r).cast() }
}

/// Die Farben eines Felds, höchstens 16, und welche jeder Punkt hat.
/// None: Es sind mehr.
fn farben_zaehlen<'a>(px: impl Iterator<Item = &'a u16>, genau: bool) -> Option<([u16; 16], usize, [u8; FELD * FELD])> {
    let (mut farben, mut anzahl, mut nr, mut zuletzt) = ([0; 16], 0, [0; FELD * FELD], 0);
    for (&c, nr) in px.zip(&mut nr) {
        let passt = |f: u16| f == c || !genau && fast_gleich(f, c);
        if anzahl == 0 || !passt(farben[zuletzt]) {
            zuletzt = farben[..anzahl].iter().position(|&f| passt(f)).unwrap_or(anzahl);
            if zuletzt == anzahl {
                *farben.get_mut(anzahl)? = c;
                anzahl += 1;
            }
        }
        *nr = zuletzt as u8;
    }
    Some((farben, anzahl, nr))
}

/// Eine Zeile an `aus` anhängen.
fn zeile_packen(q: &[u16], grund: Option<&[u16]>, genau: bool, aus: &mut Vec<u16>) {
    let (mut x, mut ab) = (0, 0);
    while x < q.len() {
        let g = grund.map_or(0, |g| gleiche(&q[x..], &g[x..]));
        let (art, n) = if g >= 3 { (GRUND, g) } else { (FARBE, q[x..].iter().take_while(|&&c| c == q[x] || !genau && fast_gleich(c, q[x])).count()) };
        if art == FARBE && n < 4 {
            x += n;
            continue;
        }
        if ab < x {
            aus.push(PUNKTE | (x - ab) as u16);
            aus.extend_from_slice(&q[ab..x]);
        }
        aus.push(art | n as u16);
        if art == FARBE {
            aus.push(q[x]);
        }
        x += n;
        ab = x;
    }
    if ab < x {
        aus.push(PUNKTE | (x - ab) as u16);
        aus.extend_from_slice(&q[ab..x]);
    }
}

impl Gepackt {
    /// `q` ablegen; `grund` = das Bild, auf dem es entstand, wenn es genau so
    /// gross ist. `genau`: Punkt für Punkt. None: Es braucht mehr als
    /// `hoechstens` Bytes, oder dafür ist kein Platz.
    pub fn neu(q: &Puffer, grund: Option<Arc<Kulisse>>, genau: bool, hoechstens: usize) -> Option<Gepackt> {
        let (gw, gh) = (q.gw(), q.gh());
        if gw == 0 || gh == 0 || gw > usize::from(ANZAHL) || q.px.len() < gw * gh {
            return None;
        }
        let grund = grund.filter(|k| k.punkte(gw, gh).is_some());
        ANZAHL_BILDER.fetch_add(1, Relaxed);
        let mut g = Gepackt { w: q.w, h: q.h, mass: q.mass, gw, gh, grund, stuecke: Vec::new(), felder: Vec::new() };
        g.felder_packen(q, genau, hoechstens)?;
        Some(g)
    }

    /// Aus dem Pool der Programme in den Heap des Systems ziehen, was dort
    /// Platz hat, sonst weiter nach oben; true, wenn etwas umzog.
    #[cfg_attr(target_os = "espidf", optimize(size))]
    pub(crate) fn umziehen(&mut self) -> bool {
        use crate::alloc::{aus_dem_pool, im_pool_hoeher};
        let felder = aus_dem_pool(&mut self.felder) || im_pool_hoeher(&mut self.felder);
        self.stuecke.iter_mut().fold(felder, |da, s| aus_dem_pool(s) || im_pool_hoeher(s) || da)
    }

    /// Die Wörter ins letzte Stück oder ein neues; wo sie stehen. None: Es
    /// würden mehr als `hoechstens` Bytes, oder dafür ist kein Platz.
    fn anhaengen(&mut self, neu: &[u16], hoechstens: usize) -> Option<u32> {
        if self.stuecke.last().is_none_or(|s| s.len() + neu.len() > s.capacity()) {
            if (self.stuecke.len() + 1) * STUECK * 2 > hoechstens || !crate::alloc::uebrig(STUECK * 2) {
                return None;
            }
            let mut s = Vec::new();
            s.try_reserve_exact(STUECK).ok()?;
            self.stuecke.push(s);
        }
        let nr = self.stuecke.len() - 1;
        let s = &mut self.stuecke[nr];
        let ab = s.len();
        s.extend_from_slice(neu);
        Some((nr << 16 | ab) as u32)
    }

    /// Feld für Feld: was anders ist als der Grund.
    fn felder_packen(&mut self, q: &Puffer, genau: bool, hoechstens: usize) -> Option<()> {
        let (gw, gh) = (self.gw, self.gh);
        let kulisse = self.grund.clone();
        let grund = kulisse.as_ref().and_then(|k| k.punkte(gw, gh));
        self.felder.try_reserve_exact(gw.div_ceil(FELD) * gh.div_ceil(FELD)).ok()?;
        let mut neu: Vec<u16> = Vec::new();
        neu.try_reserve_exact(FELD * (FELD + 2)).ok()?;
        for y in (0..gh).step_by(FELD) {
            for x in (0..gw).step_by(FELD) {
                let n = FELD.min(gw - x);
                let zeilen = || (y..(y + FELD).min(gh)).map(|y| y * gw + x).map(|ab| (&q.px[ab..ab + n], grund.map(|g| &g[ab..ab + n])));
                let farben = farben_zaehlen(zeilen().flat_map(|(q, _)| q), genau);
                let ort = if zeilen().all(|(q, g)| g == Some(q)) {
                    OHNE
                } else if let Some((f, 1, _)) = farben {
                    EINFARBIG | u32::from(f[0])
                } else {
                    neu.clear();
                    zeilen().for_each(|(q, g)| zeile_packen(q, g, genau, &mut neu));
                    let art = farben.as_ref().map_or(0, |f| [2, 4, 16].iter().position(|&n| f.1 <= n).unwrap_or(0));
                    let bits = 1 << art;
                    let art = match farben {
                        Some((f, _, nr)) if n == FELD && neu.len() >= (1 << bits) + zeilen().count() * bits => {
                            neu.clear();
                            neu.extend_from_slice(&f[..1 << bits]);
                            let woerter = nr[..zeilen().count() * FELD].chunks_exact(16 / bits);
                            neu.extend(woerter.map(|w| w.iter().rev().fold(0, |w, &n| w << bits | u16::from(n))));
                            PALETTE + art as u32
                        }
                        _ if n == FELD && neu.len() > ROH_AB => {
                            neu.clear();
                            zeilen().for_each(|(q, _)| neu.extend_from_slice(q));
                            ROH
                        }
                        _ => 0,
                    };
                    // (gerade Stellen: So kopiert es sich in Wörtern)
                    if neu.len() % 2 == 1 {
                        neu.push(0);
                    }
                    art << ART_AB | self.anhaengen(&neu, hoechstens)?
                };
                self.felder.push(ort);
            }
        }
        // (nicht `shrink_to_fit`: Fände das keinen Platz, bräche alles ab)
        if let Some(s) = self.stuecke.last_mut() {
            let mut passend = Vec::new();
            if crate::alloc::uebrig(2 * s.len()) && passend.try_reserve_exact(s.len()).is_ok() {
                passend.extend_from_slice(s);
                *s = passend;
            }
        }
        Some(())
    }

    /// Bild aus `w` × `h` logischen Punkten, von dem nur eine Farbe bleibt.
    /// None: nicht einmal dafür ist Platz.
    pub fn flaeche(w: usize, h: usize, mass: Mass, farbe: u16) -> Option<Gepackt> {
        let (gw, gh) = (mass.kante(w as i32) as usize, mass.kante(h as i32) as usize);
        let anzahl = gw.div_ceil(FELD) * gh.div_ceil(FELD);
        let mut felder = Vec::new();
        felder.try_reserve_exact(anzahl).ok()?;
        felder.resize(anzahl, EINFARBIG | u32::from(farbe));
        ANZAHL_BILDER.fetch_add(1, Relaxed);
        Some(Gepackt { w, h, mass, gw, gh, grund: None, stuecke: Vec::new(), felder })
    }

    /// Das Bild hinter `GRUND`, solange es umzieht
    /// ([`crate::glas::desktop_ruecken`]).
    pub(crate) fn grund_mut(&mut self) -> &mut Option<Arc<Kulisse>> {
        &mut self.grund
    }

    /// Stand des Hintergrundbilds, auf dem es liegt.
    pub fn grund_stand(&self) -> Option<u32> {
        self.grund.as_ref().map(|k| k.stand())
    }

    /// Belegte Bytes.
    pub fn bytes(&self) -> usize {
        self.bytes_wo(&|_| true)
    }

    pub(crate) fn bytes_wo(&self, zaehlen: &impl Fn(*const u8) -> bool) -> usize {
        let felder = if self.felder.capacity() != 0 && zaehlen(self.felder.as_ptr().cast()) {
            self.felder.capacity() * 4
        } else {
            0
        };
        felder + self.stuecke.iter().filter(|s| s.capacity() != 0 && zaehlen(s.as_ptr().cast()))
            .map(|s| s.capacity() * 2).sum::<usize>()
    }

    /// Was am `ort` steht, und welche Art es ist.
    fn woerter(&self, ort: u32) -> (u32, &[u16]) {
        (ort >> ART_AB, &self.stuecke[(ort >> 16) as usize & 0xFFF][(ort & 0xFFFF) as usize..])
    }

    /// Je Lauf zwischen den Punkten `x0` und `x1` in Zeile `y`: wo er beginnt
    /// und endet und was darin liegt.
    fn laeufe(&self, (x0, x1): (usize, usize), y: usize, f: &mut dyn FnMut(Range<usize>, Lauf<'_>)) {
        let x1 = x1.min(self.gw);
        for i in x0 / FELD..x1.div_ceil(FELD) {
            let (links, rechts) = (i * FELD, ((i + 1) * FELD).min(self.gw));
            let (a, b) = (links.max(x0), rechts.min(x1));
            let ort = self.felder[y / FELD * self.gw.div_ceil(FELD) + i];
            if ort == OHNE {
                f(a..b, Lauf::Grund);
            } else if ort & EINFARBIG != 0 {
                f(a..b, Lauf::Farbe(ort as u16));
            } else {
                match self.woerter(ort) {
                    (ROH, w) => f(a..b, Lauf::Punkte(&w[y % FELD * FELD..][a - links..b - links])),
                    (0, mut w) => {
                        for _ in 0..y % FELD {
                            w = lesen(w, links, rechts, (0, 0), |_, _| {});
                        }
                        lesen(w, links, rechts, (a, b), &mut *f);
                    }
                    (art, w) => f(a..b, Lauf::Punkte(&punkte(&Palette::neu(w, art).reihe(y % FELD))[a - links..b - links])),
                }
            }
        }
    }

    /// Breite und Höhe in Gerätepunkten.
    pub fn geraet(&self) -> (usize, usize) {
        (self.gw, self.gh)
    }

    /// Zeile `y` ab dem Punkt `x0` (Gerätepunkte). Was über den Rand
    /// hinausgeht, wiederholt den letzten Punkt.
    pub fn zeile(&self, y: usize, x0: usize, ziel: &mut [u16]) {
        let (y, x1) = (y.min(self.gh - 1), x0 + ziel.len());
        let x0 = x0.min(self.gw - 1);
        let grund = self.grund.as_ref().and_then(|k| k.punkte(self.gw, self.gh));
        self.laeufe((x0, x1), y, &mut |r, lauf| {
            let z = &mut ziel[r.start - x0..r.end - x0];
            match lauf {
                Lauf::Grund => z.copy_from_slice(&grund.unwrap_or(&[])[y * self.gw..][r]),
                Lauf::Farbe(c) => z.fill(c),
                Lauf::Punkte(p) => z.copy_from_slice(p),
            }
        });
        if x1 > self.gw {
            let da = self.gw - x0;
            let letzter = ziel[da - 1];
            ziel[da..].fill(letzter);
        }
    }

    /// Zeile `y`, aber nur jeden `sx`-ten Punkt ab der Stelle `s` (16.16): So
    /// steht ein kleineres Bild davon da (Karten der Übersicht). Punkte, die
    /// wegfallen, schreibt niemand erst in den PSRAM und liest sie wieder.
    pub(crate) fn zeile_abtasten(&self, y: usize, mut s: usize, sx: usize, ziel: &mut [u16]) {
        if ziel.is_empty() {
            return;
        }
        let (y, ende) = (y.min(self.gh - 1), (s + (ziel.len() - 1) * sx >> 16) + 1);
        let grund = self.grund.as_ref().and_then(|k| k.punkte(self.gw, self.gh)).unwrap_or(&[]);
        let mut i = 0;
        self.laeufe((s >> 16, ende), y, &mut |r, lauf| {
            let q = match lauf {
                Lauf::Farbe(c) => {
                    while i < ziel.len() && s >> 16 < r.end {
                        (ziel[i], i, s) = (c, i + 1, s + sx);
                    }
                    return;
                }
                Lauf::Grund => &grund[y * self.gw + r.start..y * self.gw + r.end],
                Lauf::Punkte(p) => p,
            };
            while i < ziel.len()
                && let Some(&p) = q.get((s >> 16) - r.start)
            {
                (ziel[i], i, s) = (p, i + 1, s + sx);
            }
        });
        // (über den Rand: der letzte Punkt noch einmal)
        let letzter = if i > 0 { ziel[i - 1] } else { 0 };
        ziel[i..].fill(letzter);
    }

    /// Steht zwischen `x0` und `x1` in den Zeilen `a` und `b` dasselbe? (Nur,
    /// wenn es sofort zu sehen ist: in denselben Feldern, alle einfarbig.)
    pub(crate) fn dieselbe_zeile(&self, (a, b): (usize, usize), (x0, x1): (usize, usize)) -> bool {
        let breit = self.gw.div_ceil(FELD);
        let (i, j) = (x0 / FELD, x1.min(self.gw).div_ceil(FELD));
        a == b || a / FELD == b / FELD && self.felder.get(a / FELD * breit + i..a / FELD * breit + j).is_some_and(|f| f.iter().all(|&o| o != OHNE && o & EINFARBIG != 0))
    }

    /// Die Zeilen `zeilen` ab dem Punkt `x0`, je `n` Punkte, ab `ziel` in
    /// Zeilen zu `schritt`: eine ganze Kachel Feld für Feld. false: Es ragt
    /// über den Rand ([`Gepackt::zeile`] kann das).
    pub(crate) fn rechteck(&self, zeilen: Range<usize>, (x0, n): (usize, usize), ziel: &mut [u16], schritt: usize) -> bool {
        if zeilen.is_empty() || n == 0 || x0 + n > self.gw || zeilen.end > self.gh || ziel.len() < (zeilen.len() - 1) * schritt + n {
            return false;
        }
        self.felder_zeichnen((x0, x0 + n), zeilen, true, ziel, schritt);
        true
    }

    /// Was zwischen `x0` und `x1` in den Zeilen `zeilen` liegt, nach `ziel` in
    /// Zeilen zu `schritt`: jedes Feld am Stück. `grund`: auch, was vom Grund zu
    /// sehen ist (sonst steht er schon da).
    fn felder_zeichnen(&self, (x0, x1): (usize, usize), zeilen: Range<usize>, grund: bool, ziel: &mut [u16], schritt: usize) {
        let bild = self.grund.as_ref().and_then(|k| k.punkte(self.gw, self.gh)).unwrap_or(&[]);
        let (y0, breit) = (zeilen.start, self.gw.div_ceil(FELD));
        #[cfg(not(target_os = "espidf"))]
        crate::kacheln::AUSGEPACKT.fetch_add((x1 - x0) * zeilen.len(), Relaxed);
        for j in y0 / FELD..zeilen.end.div_ceil(FELD) {
            let (oben, unten) = (y0.max(j * FELD), zeilen.end.min((j + 1) * FELD));
            for i in x0 / FELD..x1.div_ceil(FELD) {
                let ort = self.felder[j * breit + i];
                if ort == OHNE && !grund {
                    continue;
                }
                let (links, rechts) = (i * FELD, ((i + 1) * FELD).min(self.gw));
                let (a, b) = (links.max(x0), rechts.min(x1));
                let reihe = |y: usize| (y - y0) * schritt + a - x0..(y - y0) * schritt + b - x0;
                if ort == OHNE {
                    (oben..unten).for_each(|y| kopieren(&mut ziel[reihe(y)], &bild[y * self.gw + a..y * self.gw + b]));
                } else if ort & EINFARBIG != 0 {
                    (oben..unten).for_each(|y| ziel[reihe(y)].fill(ort as u16));
                } else {
                    let (art, mut w) = self.woerter(ort);
                    if art == ROH {
                        (oben..unten).for_each(|y| kopieren(&mut ziel[reihe(y)], &w[(y - j * FELD) * FELD..][a - links..b - links]));
                        continue;
                    }
                    if art >= PALETTE {
                        let p = Palette::neu(w, art);
                        (oben..unten).for_each(|y| kopieren(&mut ziel[reihe(y)], &punkte(&p.reihe(y - j * FELD))[a - links..b - links]));
                        continue;
                    }
                    for _ in j * FELD..oben {
                        w = lesen(w, links, rechts, (0, 0), |_, _| {});
                    }
                    for y in oben..unten {
                        let ziel = &mut ziel[(y - y0) * schritt..];
                        w = lesen(w, links, rechts, (a, b), |r, lauf| {
                            let ziel = &mut ziel[r.start - x0..r.end - x0];
                            match lauf {
                                Lauf::Grund if grund => ziel.copy_from_slice(&bild[y * self.gw..][r]),
                                Lauf::Grund => {}
                                Lauf::Farbe(c) => ziel.fill(c),
                                Lauf::Punkte(p) => ziel.copy_from_slice(p),
                            }
                        });
                    }
                }
            }
        }
    }

    /// Farbe des logischen Punkts (`x`, `y`).
    pub fn punkt(&self, x: i32, y: i32) -> u16 {
        let mut p = [0];
        self.zeile(self.mass.kante(y.max(0)) as usize, self.mass.kante(x.max(0)) as usize, &mut p);
        p[0]
    }

    /// Das Bild hinter `GRUND`, wenn das Rechteck (Gerätepunkte `x`, `y`,
    /// Breite, Höhe) darin liegt. Was darauf ist, zeichnet
    /// [`Gepackt::darueber`].
    pub fn grund(&self, (x, y, b, h): (usize, usize, usize, usize)) -> Option<&[u16]> {
        let grund = self.grund.as_ref()?.punkte(self.gw, self.gh)?;
        (b > 0 && h > 0 && x + b <= self.gw && y + h <= self.gh).then_some(grund)
    }

    /// Im Ziel steht sein Grund schon: nur zeichnen, was darauf liegt. Das
    /// Bild beginnt bei (`x`, `y`).
    pub(crate) fn darueber(&self, z: &mut Zeichner<'_>, x: i32, y: i32) {
        if self.grund.is_none() {
            return;
        }
        z.geraet(|g, l| {
            let (x, y) = (l.x(x), l.y(y));
            let s = g.sichtbar(x, y, self.gw as i32, self.gh as i32);
            if s.leer() {
                return;
            }
            // Ecke des Ausschnitts im Bild
            let (x0, y0) = ((s.x0 - g.ox - x) as usize, (s.y0 - g.oy - y) as usize);
            let bis = (x0 + (s.x1 - s.x0) as usize, y0 + (s.y1 - s.y0) as usize);
            let gw = g.p.w;
            self.felder_zeichnen((x0, bis.0), y0..bis.1, false, &mut g.p.px[s.y0 as usize * gw + s.x0 as usize..], gw);
        });
    }

    /// Alles in `ziel` (so viele Punkte, wie das Bild hat).
    pub fn auspacken(&self, ziel: &mut Vec<u16>) {
        let ab = ziel.len();
        ziel.resize(ab + self.gw * self.gh, 0);
        self.felder_zeichnen((0, self.gw), 0..self.gh, true, &mut ziel[ab..], self.gw);
    }
}

impl Drop for Gepackt {
    fn drop(&mut self) {
        ANZAHL_BILDER.fetch_sub(1, Relaxed);
    }
}

enum Lauf<'a> {
    Grund,
    Farbe(u16),
    Punkte(&'a [u16]),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bild(w: usize, h: usize, f: impl Fn(usize, usize) -> u16) -> Puffer {
        Puffer { w, h, px: (0..w * h).map(|i| f(i % w, i / w)).collect(), mass: Mass::EINS }
    }

    fn pruefe(q: &Puffer, g: &Gepackt) {
        let mut px = Vec::new();
        g.auspacken(&mut px);
        assert!(px == q.px, "ohne Verlust");
        for (x, y, n) in [(0, 0, 1), (3, 5, 20), (q.w - 7, q.h - 1, 7), (q.w / 2, 9, q.w / 2)] {
            let mut z = vec![1; n];
            g.zeile(y, x, &mut z);
            assert_eq!(z, q.px[y * q.w + x..][..n], "ab ({x}, {y})");
        }
    }

    /// Flächen, Text und Rauschen kommen genau so wieder heraus.
    #[test]
    fn ohne_verlust() {
        let q = bild(160, 40, |x, y| match (x / 40, y) {
            (0, _) => 0x1234,
            (1, y) => (x * 7 + y * 13) as u16,
            (2, _) => if x % 5 == 0 { 0xFFFF } else { 0x0841 },
            _ => 0xF800,
        });
        let g = Gepackt::neu(&q, None, true, usize::MAX).unwrap();
        pruefe(&q, &g);
        // über den Rand: der letzte Punkt noch einmal
        let mut z = [0; 4];
        g.zeile(99, 158, &mut z);
        assert_eq!(z, [0xF800; 4]);
        assert_eq!((g.punkt(0, 0), g.punkt(159, 39)), (0x1234, 0xF800));
        assert!(Gepackt::neu(&q, None, true, 1000).is_none(), "zu gross");
    }

    /// Gerastertes Glas: sehr klein, höchstens eine Stufe daneben; Text
    /// darauf bleibt.
    #[test]
    fn gerastertes_glas() {
        let glas = |x: usize, y: usize| {
            let v = (x * 3 + y * 5) as u16 / 16 + (x * 7 + y * 11) as u16 % 16;
            (8 + v / 80) << 11 | (20 + v / 40) << 5 | (9 + v / 80)
        };
        let q = bild(640, 100, |x, y| if y == 50 && x % 9 < 4 { 0xFFFF } else { glas(x, y) });
        let g = Gepackt::neu(&q, None, false, usize::MAX).unwrap();
        assert!(g.bytes() < q.px.len() * 2 / 8, "{} Byte", g.bytes());
        let mut px = Vec::new();
        g.auspacken(&mut px);
        assert!(px.iter().zip(&q.px).all(|(&a, &b)| fast_gleich(a, b)));
        assert!((0..640).all(|x| (px[50 * 640 + x] == 0xFFFF) == (x % 9 < 4)));
        let leer = Gepackt::flaeche(40, 30, Mass::ZWEI, 0x1234).unwrap();
        let mut px = Vec::new();
        leer.auspacken(&mut px);
        assert_eq!((px, leer.punkt(39, 29)), (vec![0x1234; 80 * 60], 0x1234));
    }

    /// Der Ausschnitt (`x`, `y`, `b`, `h`), wie ihn der Compositor zeichnet:
    /// zuerst der Grund am Stück, dann, was darauf liegt.
    fn ueber_dem_grund(g: &Gepackt, (x, y, b, h): (usize, usize, usize, usize)) -> Vec<u16> {
        let grund = g.grund((x, y, b, h)).expect("Grund");
        let mut p = bild(b + 3, h + 2, |u, v| if u < b && v < h { grund[(y + v) * g.gw + x + u] } else { 0xF81F });
        let mut z = Zeichner::neu(&mut p);
        z.clip = crate::grafik::Clip { x0: 0, y0: 0, x1: b as i32, y1: h as i32 };
        (z.ox, z.oy) = (5 - x as i32, 7 - y as i32);
        g.darueber(&mut z, -5, -7);
        assert!((0..h + 2).all(|v| (0..b + 3).all(|u| u < b && v < h || p.px[v * (b + 3) + u] == 0xF81F)), "daneben gezeichnet");
        p.px.chunks_exact(b + 3).take(h).flat_map(|z| z[..b].to_vec()).collect()
    }

    /// Ein Schreibtisch: Was gleich ist wie das Hintergrundbild, kostet
    /// nichts; der Rest kommt darüber.
    #[test]
    fn auf_dem_hintergrund() {
        let foto = |x: usize, y: usize| (x * 31 + y * y * 17 + x * y) as u16;
        let k = Arc::new(Kulisse::neu(bild(400, 200, foto), 0, 0, 4).unwrap());
        let symbol = |x: usize, y: usize| (40..80).contains(&x) && (50..90).contains(&y);
        let q = bild(400, 200, |x, y| if symbol(x, y) { 0x07E0 ^ (x * y) as u16 } else { foto(x, y) });
        let g = Gepackt::neu(&q, Some(k.clone()), true, usize::MAX).unwrap();
        pruefe(&q, &g);
        assert!(g.bytes() < 8 * 1024, "{} Byte", g.bytes());
        assert!(g.grund((64, 64, 64, 32)).is_some_and(|p| p[..] == bild(400, 200, foto).px[..]));
        assert!(g.grund((380, 0, 64, 32)).is_none(), "ragt hinaus");
        let da: Vec<_> = (0..25 * 13).filter(|&i| g.felder[i] != OHNE).map(|i| (i % 25, i / 25)).collect();
        assert_eq!(da, [(2, 3), (3, 3), (4, 3), (2, 4), (3, 4), (4, 4), (2, 5), (3, 5), (4, 5)]);
        assert!(g.grund_stand() == Some(0));
        // ein Bild anderer Grösse taugt nicht als Grund
        let q = bild(300, 200, foto);
        pruefe(&q, &Gepackt::neu(&q, Some(k), true, usize::MAX).unwrap());
    }

    /// Mit den Einstiegen und den Feldern kommt überall dasselbe heraus wie
    /// aus dem ganzen Bild, auch in schmalen und breiten Ausschnitten.
    #[test]
    fn ausschnitte_ueberall() {
        let mut zufall = 0x9E37_79B9_u32;
        let mut wuerfel = |n: usize| {
            zufall ^= zufall << 13;
            zufall ^= zufall >> 17;
            zufall ^= zufall << 5;
            zufall as usize % n
        };
        let foto = |x: usize, y: usize| (x * 31 + y * y * 17 + x * y) as u16;
        let (w, h) = (1270, 90);
        let k = Arc::new(Kulisse::neu(bild(w, h, foto), 0, 0, 4).unwrap());
        for flecken in [0, 1, 12, 60] {
            let mut q = bild(w, h, foto);
            for _ in 0..flecken {
                let (x, y, b, j) = (wuerfel(w - 1), wuerfel(h - 1), 1 + wuerfel(90), 1 + wuerfel(30));
                let art = wuerfel(7);
                // (wenige Farben durcheinander: Felder mit 2, 4 und 16 davon)
                let bunt = |u: usize, v: usize, n: usize| ((u * 7 + v * 13 + u * v) % 101 % n * 0x1357) as u16;
                for v in y..(y + j).min(h) {
                    for u in x..(x + b).min(w) {
                        q.px[v * w + u] = [0x1234, (u * v * 7) as u16, foto(u, v) ^ 1, bunt(u, v, 2), bunt(u, v, 4), bunt(u, v, 11), bunt(u, v, 16)][art];
                    }
                }
            }
            for g in [Gepackt::neu(&q, Some(k.clone()), true, usize::MAX).unwrap(), Gepackt::neu(&q, None, true, usize::MAX).unwrap()] {
                if flecken == 60 {
                    let arten: Vec<u32> = g.felder.iter().filter(|&&o| o & EINFARBIG == 0).map(|o| o >> ART_AB).collect();
                    assert!((0..5).all(|a| arten.contains(&a)), "alle Arten kommen vor");
                }
                for _ in 0..4000 {
                    let (x, y) = (wuerfel(w), wuerfel(h));
                    let (b, j) = (1 + wuerfel((w - x).min(300)), 1 + wuerfel((h - y).min(70)));
                    let mut z = vec![1; b];
                    g.zeile(y, x, &mut z);
                    assert_eq!(z, q.px[y * w + x..][..b], "{flecken} Flecken, ab ({x}, {y}), {b} Punkte");
                    // … am Stück, mitten in ein grösseres Ziel
                    let mut z = vec![7; (b + 5) * j];
                    assert!(g.rechteck(y..y + j, (x, b), &mut z, b + 5));
                    let soll: Vec<u16> = (y..y + j).flat_map(|v| [&q.px[v * w + x..][..b], &[7; 5]].concat()).collect();
                    assert!(z == soll, "{flecken} Flecken am Stück: ({x}, {y}, {b}, {j})");
                    assert!(!g.rechteck(y..y + j, (w - b + 1, b), &mut z, b + 5) && !g.rechteck(h - j + 1..h + 1, (x, b), &mut z, b + 5), "über den Rand");
                    // … und verkleinert: jeder soundsovielte davon
                    let sx = 40_000 + wuerfel(200_000);
                    let s = (x << 16) + wuerfel(1 << 16);
                    let mut z = vec![1; 1 + ((w << 16) - 1 - s) / sx];
                    z.truncate(1 + wuerfel(90));
                    g.zeile_abtasten(y, s, sx, &mut z);
                    let soll: Vec<u16> = (0..z.len()).map(|i| q.px[y * w + (s + i * sx >> 16)]).collect();
                    assert_eq!(z, soll, "{flecken} Flecken, ab ({x}, {y}), jeder {sx}. / 65536");
                    assert_eq!(g.grund((x, y, b, j)).is_some(), g.grund.is_some());
                    if g.grund.is_some() {
                        let soll: Vec<u16> = (y..y + j).flat_map(|v| q.px[v * w + x..][..b].to_vec()).collect();
                        assert!(ueber_dem_grund(&g, (x, y, b, j)) == soll, "{flecken} Flecken: ({x}, {y}, {b}, {j})");
                    }
                }
            }
        }
    }
}
