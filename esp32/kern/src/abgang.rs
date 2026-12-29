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

use crate::blende::{Deckung, Richtung, Uhr, VORSPRUNG_NS};
use crate::fenster::{BEWEGUNG, Bild, Fenster, Grund, Schleier, Umriss, Vorgeholt, Welt};
use crate::grafik::{Clip, Puffer, Zeichner};
use crate::kacheln::{Anteil, gemessen};
use crate::mass::Mass;
use crate::vorrat::Fertig;
use core::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;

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
    buf: Arc<Puffer>,
    x: i32,
    y: i32,
    umriss: Umriss,
    /// über dem Fenster in diesem Slot; None = über allen Programmfenstern
    pub(crate) ueber: Option<usize>,
    /// auch über Taskleiste und Tastatur
    ganz_oben: bool,
    warten: Warten,
    angelegt: u64,
    seit: Option<Uhr>,
    dauer: u64,
    /// Weg, den es dabei zurücklegt
    weg: (i32, i32),
    deckung: Deckung,
    /// gezeigte Stufen
    stufen: u32,
    /// Nur dieser Teil des Bilds unterscheidet sich vom neuen (im Puffer).
    nur: Option<Clip>,
    /// Der Tipp, auf den es die Antwort ist (ns, Messung).
    tipp: Option<u64>,
    /// Es ist das leere Fenster eines Programms, das zum ersten Mal malt
    /// ([`crate::startbild`]), und darf ab dann (ns) erscheinen.
    leer_ab: Option<u64>,
}

#[cfg(not(target_os = "espidf"))]
impl Abgang {
    pub(crate) fn beschreibung(&self) -> String {
        let gross = (self.x, self.y, self.buf.w, self.buf.h);
        format!("{gross:?} über {:?} ganz oben {} seit {} weg {:?} {:?} nur {:?} luft {}", self.ueber, self.ganz_oben, self.seit.is_some(), self.weg, self.deckung, self.nur, self.umriss.luft)
    }
}

/// Erste Stelle, an der sich `p` und `q` (gleich lang) unterscheiden.
fn erste(p: &[u16], q: &[u16]) -> Option<usize> {
    const N: usize = 16;
    let gleich = |(a, b): (&[u16; N], &[u16; N])| (0..N).fold(0, |v, i| v | (a[i] ^ b[i])) == 0;
    let ((a, ra), (b, rb)) = (p.as_chunks::<N>(), q.as_chunks::<N>());
    let block = a.iter().zip(b).position(|x| !gleich(x));
    let ab = block.map_or(a.len(), |i| i) * N;
    match block {
        Some(_) => (ab..ab + N).find(|&i| p[i] != q[i]),
        None => ra.iter().zip(rb).position(|(a, b)| a != b).map(|i| ab + i),
    }
}

/// Letzte Stelle, an der sich `p` und `q` (gleich lang) unterscheiden.
fn letzte(p: &[u16], q: &[u16]) -> Option<usize> {
    const N: usize = 16;
    let gleich = |(a, b): (&[u16; N], &[u16; N])| (0..N).fold(0, |v, i| v | (a[i] ^ b[i])) == 0;
    let ((ra, a), (rb, b)) = (p.as_rchunks::<N>(), q.as_rchunks::<N>());
    match a.iter().zip(b).rposition(|x| !gleich(x)) {
        Some(i) => (ra.len() + i * N..ra.len() + (i + 1) * N).rfind(|&i| p[i] != q[i]),
        None => ra.iter().zip(rb).rposition(|(a, b)| a != b),
    }
}

/// Kleinstes Rechteck, in dem sich die Bilder unterscheiden; None = gleich.
/// `gleich`: Dort sind sie es sicher (Koordinaten des Bilds). Für ein grosses
/// Fenster rund 20 ms am Gerät: nie mit gesperrter Welt.
pub(crate) fn unterschied(a: &Puffer, b: &Puffer, gleich: &[Clip]) -> Option<Clip> {
    if (a.w, a.h, a.mass) != (b.w, b.h, b.mass) || a.w == 0 {
        return Some(Clip { x0: 0, y0: 0, x1: a.w as i32, y1: a.h as i32 });
    }
    let (gw, gh) = (a.gw(), a.gh());
    // Was in Zeile `y` zwischen `von` und `bis` zu vergleichen ist: neben den
    // gleichen Stücken (sie überschneiden sich nicht)
    let offen = |y: usize, von: usize, bis: usize, f: &mut dyn FnMut(usize, usize) -> bool| {
        let mut ab = von;
        while ab < bis {
            let naechstes = gleich.iter().map(|&c| a.mass.clip(c)).filter(|c| (c.y0..c.y1).contains(&(y as i32)) && c.x1 > ab as i32 && c.x0 < c.x1).min_by_key(|c| c.x0);
            let (ende, weiter) = naechstes.map_or((bis, bis), |c| (c.x0.max(ab as i32) as usize, c.x1 as usize));
            if ab < ende.min(bis) && f(ab, ende.min(bis)) {
                return true;
            }
            ab = weiter;
        }
        false
    };
    let zeile = |p: &Puffer, y: usize| y * p.gw();
    let anders = |y: usize| offen(y, 0, gw, &mut |von, bis| erste(&a.px[zeile(a, y) + von..zeile(a, y) + bis], &b.px[zeile(b, y) + von..zeile(b, y) + bis]).is_some());
    let y0 = (0..gh).find(|&y| anders(y))?;
    let y1 = 1 + (y0..gh).rev().find(|&y| anders(y))?;
    let (mut x0, mut x1) = (gw, 0);
    for y in y0..y1 {
        let (p, q) = (&a.px[y * gw..][..gw], &b.px[y * gw..][..gw]);
        // nur ausserhalb des bisherigen Bereichs suchen
        offen(y, 0, x0, &mut |von, bis| erste(&p[von..bis], &q[von..bis]).map(|i| x0 = von + i).is_some());
        offen(y, x1, gw, &mut |von, bis| {
            x1 = letzte(&p[von..bis], &q[von..bis]).map_or(x1, |i| von + i + 1);
            false
        });
    }
    Some(a.mass.clip_logisch(Clip { x0: x0 as i32, y0: y0 as i32, x1: x1 as i32, y1: y1 as i32 }))
}

/// Ein Stück eines Fensters, das beim nächsten Neuzeichnen vielleicht noch
/// gleich aussieht ([`crate::sys::wie_vorher`]): wo es im Fensterbild liegt,
/// wie es aussieht, und der Wert, von dem nur ein Teil davon abhängt.
#[derive(Clone, Copy, PartialEq)]
struct Stueckbild {
    l: Clip,
    stand: u32,
    wert: u32,
}

/// Solche Stücke eines Fensters: im jetzigen Bild, im alten, und was seit
/// 12.1 vom alten übernommen wurde.
#[derive(Default)]
pub struct Stuecke {
    jetzt: [Option<Stueckbild>; 4],
    davor: [Option<Stueckbild>; 4],
    gleich: [Option<Clip>; 8],
    /// Das alte Bild entstand bei diesem 12.1: `davor` beschreibt es. (Steht
    /// noch eines von früher, war dazwischen schon ein anderes im Fenster.)
    passt: bool,
    /// Das alte Bild, bis das neue fertig ist: Was das Programm schon nicht
    /// mehr zeichnet, muss auch noch da sein.
    quelle: Option<Arc<Puffer>>,
}

/// So oft wurde ein Stück übernommen (Tests).
pub static UEBERNOMMEN: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
/// Nie übernehmen (Tests: dasselbe Bild, ganz frisch gezeichnet).
pub static IMMER_FRISCH: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

impl Stuecke {
    /// 12.1: Alles entsteht neu. `mitten`: Das vorige Bild wurde nie fertig.
    pub(crate) fn beginnen(&mut self, mitten: bool) {
        let jetzt = core::mem::take(&mut self.jetzt);
        *self = Stuecke { davor: if mitten { Default::default() } else { jetzt }, ..Default::default() };
    }

    /// 12.2
    pub(crate) fn fertig(&mut self) {
        self.quelle = None;
    }

    /// In `r` hat jemand etwas anderes gezeichnet.
    pub(crate) fn beruehrt(&mut self, r: Clip) {
        self.jetzt.iter_mut().for_each(|s| *s = s.filter(|s| s.l.schnitt(r).leer()));
    }
}

/// Letzter beendeter Übergang: Stufen << 16 | ms (ruckelt es am Gerät?).
pub static MESSUNG: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
/// … und wie viele ms nach dem Tipp er begann (0 = es war keiner).
pub static BEGANN: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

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

/// Ab dieser Fläche genügen Achtelstufen (Z123, H5): Mehr Bilder zeigt das
/// Gerät in der Zeit nicht, und Achtel sind viel schneller gemischt
/// ([`crate::grafik::mischen_zeile`]).
const GROSS: i64 = 100_000;

/// Deckung `anteil` (0–32) für die Fläche `r`.
pub(crate) fn stufe(anteil: i32, r: Clip) -> i32 {
    if r.flaeche() < GROSS { anteil } else { (anteil + 2) & !3 }
}

pub(crate) fn an() -> bool {
    BEWEGUNG.load(Relaxed) && !crate::thema::oldschool()
}

/// Kopie von `q`, wenn danach genug System-Heap bleibt. Für ein grosses
/// Fenster rund 15 ms am Gerät: möglichst nicht mit gesperrter Welt.
pub(crate) fn kopie(q: &Puffer) -> Option<Puffer> {
    let bytes = q.px.len() * 2;
    if !platz_fuer_bild(bytes) {
        return None;
    }
    let mut px = crate::alloc::platz_auf_zeit(q.px.len())?;
    px.extend_from_slice(&q.px);
    Some(Puffer { w: q.w, h: q.h, px, mass: q.mass })
}

/// Ist für ein zweites Bild von `bytes` Platz? Im Pool genügt die Lücke, die
/// eines gleicher Grösse liess ([`crate::prozess::system_frei`]).
pub(crate) fn platz_fuer_bild(bytes: usize) -> bool {
    crate::sys::system_platz_fuer(bytes + 1023, bytes + PLATZ)
}

/// Dasselbe (Tests).
#[cfg(not(target_os = "espidf"))]
pub fn platz_fuer_bild_test(bytes: usize) -> bool {
    platz_fuer_bild(bytes)
}

/// Vor dem ersten Strich nach 12.1 ([`Welt::abgang_vormerken`]): Eine Kopie
/// des bisherigen Bilds bleibt stehen, gezeichnet wird ins Fenster wie immer.
/// (Kopiert wird ohne die Sperre der Welt.)
pub(crate) fn beiseite() {
    crate::kern_abschnitt(|| {
        let bild = crate::sys::mit_eigenem(|w, s| {
            let fz = w.slots[s].as_ref()?;
            fz.abgang_offen?;
            Some(fz.fenster.as_ref()?.buf.clone())
        });
        let Some(bild) = bild else { return };
        let alt = kopie(&bild.lock().unwrap_or_else(|e| e.into_inner()));
        // (bis die Kopie steht, bleibt es offen: Wer dazwischen ein Bild
        // ausgibt, hielte es sonst für verloren und bräche das Blättern ab)
        crate::sys::mit_eigenem(|w, s| {
            let (offen, _) = w.abgang_offen(s)?;
            w.abgang_neuzeichnen(s, offen, alt?);
            Some(())
        });
    });
}

/// Dasselbe, wenn Funktion 0 das Fenster gleich ganz neu füllt: ein leeres
/// Bild dafür. Statt zu kopieren tauschen die beiden dann den Platz (am
/// Waveshare 15 bis 24 ms weniger, bis das Programm zeichnen kann).
/// `stil` und `flags`: wie gleich bei Funktion 0. Liegt ein leeres Fenster
/// auf Vorrat, ist es das, samt dem, was darin schon steht.
pub(crate) fn tauschbild(stil: u32, flags: u32) -> Option<(Puffer, Option<Fertig>)> {
    let (bild, rand) = crate::sys::mit_eigenem(|w, s| w.abgang_tauschbar(s, stil, flags))?;
    let vorrat = crate::vorrat::holen(&bild).map(|(p, f)| (p, Some(f)));
    vorrat.or_else(|| Some((leeres_bild(&bild, rand)?, None)))
}

/// Bild für ein Fenster, das neben dem alten entsteht; None: Dafür ist zu
/// wenig frei.
pub(crate) fn leeres_bild(alt: &Bild, rand: (i32, i32)) -> Option<Puffer> {
    let alt = alt.lock().unwrap_or_else(|e| e.into_inner());
    let bytes = 2 * alt.px.len();
    if !platz_fuer_bild(bytes) {
        return None;
    }
    Puffer::versuche_wie(&alt, crate::prozess::fenster_frei(), rand)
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

    pub(crate) fn ganz_oben(&self) -> bool {
        self.ganz_oben
    }

    /// Wo es im Augenblick steht.
    fn ort(&self) -> (i32, i32) {
        let gang = 32 - self.deckung.gleich();
        (self.x + self.weg.0 * gang / 32, self.y + self.weg.1 * gang / 32)
    }

    /// Was im Rechteck `r` vom alten Bild noch zu sehen ist.
    pub(crate) fn schleier(&self, r: Clip) -> Option<Grund> {
        let (x, y) = self.ort();
        (!self.deckung.nichts(r)).then(|| Grund::teil(&self.buf, x, y, r, self.nur))?
    }

    /// Deckt es das Rechteck `r` noch überall ganz (ohne Ecke darin)?
    fn deckt(&self, r: Clip, m: Mass) -> bool {
        let (x, y) = self.ort();
        let k = (x, y, self.buf.w as i32, self.buf.h as i32);
        self.deckung.voll(r) && self.umriss.bedeckt(k, r, m) && Grund::teil(&self.buf, x, y, r, self.nur).is_some_and(|g| g.ganz(m.clip(r)))
    }

    /// Von wo bis wo es den Streifen `r` in dessen Mitte noch ganz deckt, und
    /// wo sein Bild steht.
    pub(crate) fn im_streifen(&self, r: Clip) -> Option<(i32, i32, (&Puffer, i32, i32))> {
        let (x, y) = self.ort();
        let rand = if self.umriss == Umriss::default() { 0 } else { self.umriss.luft + 1 };
        let ganz = Clip { x0: rand, y0: rand, x1: self.buf.w as i32 - rand, y1: self.buf.h as i32 - rand };
        let k = self.nur.map_or(ganz, |n| n.schnitt(ganz)).verschoben(x, y);
        let (hier, mitte) = (k.schnitt(r), (r.y0 + r.y1) / 2);
        (k.y0 <= mitte && mitte < k.y1 && !hier.leer() && self.deckung.voll(hier)).then_some((k.x0, k.x1, (&*self.buf, x, y)))
    }

    /// `da` = seine Punkte an der Stelle im Ziel, an die sie gehören
    /// ([`Abgang::schleier`]).
    fn zeichnen(&self, z: &mut Zeichner<'_>, da: Option<&[u16]>) {
        let (x, y) = self.ort();
        let saum = self.ueber.is_none() || (x, y) != (self.x, self.y);
        gemessen(Anteil::Mischen, || crate::fenster::fenster_mischen(z, &self.buf, x, y, self.umriss, self.deckung, self.nur, da, saum));
    }
}

/// Bild des jetzigen Bildschirms für [`Welt::abgang_vorhang`]. In Streifen,
/// damit Finger und Bildausgabe dazwischen an die Reihe kommen (am Stück rund
/// 60 ms am Waveshare).
pub(crate) fn vorhang_bild(stilwechsel: bool) -> Option<Puffer> {
    const STREIFEN: i32 = 24;
    if !BEWEGUNG.load(Relaxed) || crate::thema::oldschool() && !stilwechsel {
        return None;
    }
    let (w, h) = crate::fenster::mit_welt(|w| (!w.vorhang_wartet()).then_some((w.w, w.h)))?;
    let mass = crate::mass::display();
    let bytes = 2 * mass.anzahl(w as usize, h as usize)?;
    if !crate::sys::system_platz_fuer(bytes + 1024, bytes + PLATZ + 512 * 1024) {
        return None;
    }
    let mut buf = Puffer { w: w as usize, h: h as usize, px: Vec::new(), mass };
    buf.px.try_reserve_exact(bytes / 2).ok()?;
    buf.px.resize(bytes / 2, 0);
    for y0 in (0..h).step_by(STREIFEN as usize) {
        crate::fenster::mit_welt(|z| z.komponieren_teil(&mut buf, Clip { x0: 0, y0, x1: w, y1: (y0 + STREIFEN).min(h) }));
    }
    Some(buf)
}

/// Ein altes Bild, das ein Rechteck noch ganz verdeckt ([`Welt::deckel`]).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Deckel {
    nr: usize,
    /// Wie in [`Abgang`]
    pub ueber: Option<usize>,
    pub ganz_oben: bool,
    /// Ab dieser Stelle des Stapels geht es darüber weiter (bei `ueber` mit
    /// dem Fenster selbst: Was auf ihm liegt, kommt noch dazu).
    pub ab: usize,
}

impl Deckel {
    /// Je grösser, desto weiter oben.
    fn rang(&self) -> (usize, bool, usize) {
        (2 * self.ab + usize::from(self.ueber.is_some()), self.ganz_oben, self.nr)
    }

    /// Oberste Stelle des Stapels, die es verdeckt.
    pub(crate) fn darunter(&self) -> Option<usize> {
        if self.ueber.is_some() { Some(self.ab) } else { self.ab.checked_sub(1) }
    }
}

impl Welt {
    /// Wo das alte Bild `nr` im Stapel liegt; None: Es wird nicht gezeichnet
    /// oder steht an der Stelle seines Fensters.
    fn abgang_lage(&self, nr: usize) -> Option<Deckel> {
        let a = &self.abgaenge[nr];
        if self.vertritt(a) {
            return None;
        }
        let ab = match a.ueber {
            _ if a.ganz_oben => self.stapel.len(),
            None => self.stapel.iter().position(|&s| self.ebene_von(s) > 0).unwrap_or(self.stapel.len()),
            Some(s) => {
                self.slots.get(s)?.as_ref()?.fenster.as_ref().filter(|f| !f.minimiert && !self.einblenden_laeuft(s))?;
                self.stapel.iter().position(|&x| x == s)?
            }
        };
        Some(Deckel { nr, ueber: a.ueber, ganz_oben: a.ganz_oben, ab })
    }

    /// Das oberste alte Bild, das im Rechteck `r` noch alles verdeckt. Was
    /// darunter liegt, braucht niemand zu holen: Beim Schliessen eines grossen
    /// Fensters kostete das am Waveshare 10 ms je Bild. `unten` = Fenster, das
    /// `r` ganz deckt ([`Welt::bedeckt`]).
    pub(crate) fn deckel(&self, r: Clip, m: Mass, unten: Option<usize>) -> Option<Deckel> {
        let d = (0..self.abgaenge.len()).filter(|&i| self.abgaenge[i].deckt(r, m)).filter_map(|i| self.abgang_lage(i)).max_by_key(Deckel::rang)?;
        unten.is_none_or(|k| d.darunter().is_some_and(|u| k <= u)).then_some(d)
    }

    /// Sein Bild für das Rechteck `r`.
    pub(crate) fn deckel_bild(&self, d: &Deckel, r: Clip) -> Option<Grund> {
        self.abgaenge[d.nr].schleier(r)
    }

    /// Das unterste alte Bild, das im Rechteck `r` noch zu sehen ist und über
    /// `deckel` liegt.
    pub(crate) fn abgang_schleier(&self, r: Clip, deckel: Option<&Deckel>) -> Option<(Schleier, Grund)> {
        let darueber = |i: usize| deckel.is_none_or(|d| self.abgang_lage(i).is_some_and(|l| l.rang() > d.rang()));
        self.abgaenge.iter().enumerate().filter(|(i, a)| !self.vertritt(a) && darueber(*i)).find_map(|(i, a)| a.schleier(r).map(|g| (Schleier::Abgang(i), g)))
    }

    /// (Es steht zuerst genau da, was vorher zu sehen war: Neu zu zeichnen
    /// ist erst etwas, wenn es verschwindet.)
    fn abgang_dazu(&mut self, a: Abgang) {
        while self.abgaenge.len() >= HOECHSTENS {
            let Some(i) = (0..self.abgaenge.len()).min_by_key(|&i| self.abgaenge[i].angelegt) else { break };
            let r = self.abgaenge.remove(i).huelle();
            self.markiere(r);
        }
        // Was früher zuging, lag darüber und bleibt dort
        if a.ueber.is_none() { self.abgaenge.insert(0, a) } else { self.abgaenge.push(a) }
    }

    /// Liegt vor dem Fenster in Slot `s` mit dem Kasten `r` und der Ebene
    /// `ebene` ein anderes, das sein altes Bild nicht verdecken darf?
    fn etwas_davor(&self, s: usize, r: Clip, ebene: i32) -> bool {
        let ab = self.stapel.iter().position(|&x| x == s).map_or(0, |i| i + 1);
        self.stapel[ab..].iter().any(|&x| (ebene > 0 || self.ebene_von(x) <= 0) && !self.noch_unsichtbar(x) && !self.fenster_rechteck(x).schnitt(r).leer())
    }

    /// Steht über dem Fenster in Slot `s` sein altes Bild, noch ganz? Dann
    /// ist von dem, was das Programm malt, nichts zu sehen.
    pub(crate) fn altes_bild_davor(&self, s: usize) -> bool {
        self.altes_bild(s).is_some()
    }

    /// … und dieses Bild. Zusammengesetzt wird damit, als wäre es das des
    /// Fensters: Es sieht aus wie zuvor, und niemand wartet auf das Programm.
    pub(crate) fn altes_bild(&self, s: usize) -> Option<&Puffer> {
        self.abgaenge.iter().find(|a| a.ueber == Some(s) && self.vertritt(a)).map(|a| &*a.buf)
    }

    /// Steht `a` an der Stelle seines Fensters ([`Welt::altes_bild`])?
    pub(crate) fn vertritt(&self, a: &Abgang) -> bool {
        let f = || self.slots.get(a.ueber?)?.as_ref()?.fenster.as_ref();
        // (solange das leere Fenster noch erscheint, zählt es ganz)
        let ganz = a.nur.is_none() || a.leer_ab.is_some() && a.ueber.is_some_and(|s| self.einblenden_laeuft(s));
        a.seit.is_none() && ganz && f().is_some_and(|f| (f.x, f.y, f.w, f.h) == (a.x, a.y, a.buf.w as i32, a.buf.h as i32) && f.umriss(self.w) == a.umriss)
    }

    /// Das Stück `r` (Fensterkoordinaten) des Fensters in Slot `s` ist neu
    /// gemalt, und sein altes Bild steht noch davor: Blendet nur ein Teil
    /// über, gehört es dazu.
    pub(crate) fn abgang_auch(&mut self, s: usize, r: Clip) {
        let hier = self.abgaenge.iter_mut().filter(|a| a.ueber == Some(s) && a.seit.is_none());
        for a in hier {
            let ganz = Clip { x0: 0, y0: 0, x1: a.buf.w as i32, y1: a.buf.h as i32 };
            a.nur = a.nur.map(|n| n.vereinigung(r.schnitt(ganz)));
        }
    }

    /// Fenster, an deren Stelle ihr altes Bild steht.
    pub(crate) fn alte_bilder(&self) -> impl Iterator<Item = usize> {
        self.abgaenge.iter().filter(|a| self.vertritt(a)).filter_map(|a| a.ueber)
    }

    /// Alte Bilder über dem Fenster in Slot `s` vergessen.
    pub(crate) fn abgaenge_weg(&mut self, s: usize) {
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
    /// weich. Der Puffer wechselt nur den Besitzer. true: Sein altes Bild
    /// steht jetzt genauso da wie eben noch das Fenster.
    pub(crate) fn abgang_schliessen(&mut self, s: usize, name: &str, f: Fenster) -> bool {
        // (steht noch sein Bild von vor dem Neuzeichnen da, geht es damit)
        let davor = self.abgaenge.iter().position(|a| a.ueber == Some(s) && a.seit.is_none() && a.nur.is_none() && (a.x, a.y, a.buf.w as i32, a.buf.h as i32) == (f.x, f.y, f.w, f.h));
        let davor = davor.map(|i| self.abgaenge.remove(i).buf);
        self.abgaenge_weg(s);
        // (noch gar nicht oder erst halb erschienen: gleich weg)
        // (abgelegt: der Platz fehlt auch für den Übergang)
        if !an() || f.minimiert || f.abgelegt() || self.einblenden_laeuft(s) {
            return false;
        }
        let Some(weg) = Self::abgang_art(name, f.stil) else { return false };
        // liegt etwas darüber (Sperrbild über der Glas-Insel), ist nichts zu
        // sehen – das Bild käme sonst davor
        if self.stapel.iter().any(|&x| x != s && self.ebene_von(x) > f.ebene.max(1)) || self.etwas_davor(s, Clip { x0: f.x, y0: f.y, x1: f.x + f.w, y1: f.y + f.h }, f.ebene) {
            return false;
        }
        // der Puffer belegt den System-Heap einen Augenblick länger: nicht,
        // wenn ihn gleich jemand braucht
        if !crate::sys::system_platz_fuer(0, PLATZ) {
            return false;
        }
        let umriss = f.umriss(self.w);
        let buf = davor.unwrap_or_else(|| Arc::new(core::mem::replace(&mut *f.bild(), Puffer { w: 0, h: 0, px: Vec::new(), mass: crate::mass::Mass::EINS })));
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
            deckung: Deckung::Gleich(32),
            stufen: 0,
            nur: None,
            tipp: None,
            leer_ab: None,
            buf,
        });
        true
    }

    /// Das Bild des Fensters in Slot `s`, wenn es gleich weich verschwindet
    /// (für die Kopie, die [`Welt::abgang_minimieren`] braucht).
    pub(crate) fn abgang_bild(&self, s: usize) -> Option<Bild> {
        let fz = self.slots.get(s)?.as_ref().filter(|f| an() && f.name != "@insel")?;
        let f = fz.fenster.as_ref().filter(|f| !f.minimiert && !f.abgelegt() && self.rolle_slot() != Some(s))?;
        Self::abgang_art(&fz.name, f.stil)?;
        Some(f.buf.clone())
    }

    /// Das Fenster in Slot `s` geht in die Taskleiste; `kopie_da`: sein Bild,
    /// wenn es jemand schon kopiert hat. true: Sein altes Bild steht jetzt da.
    pub(crate) fn abgang_minimieren(&mut self, s: usize, kopie_da: Option<Puffer>) -> bool {
        // (steht noch sein Bild von vor dem Neuzeichnen da, geht es damit)
        let davor = self.abgaenge.iter().find(|a| a.ueber == Some(s) && self.vertritt(a)).map(|a| a.buf.clone());
        self.abgaenge_weg(s);
        if !an() || self.einblenden_laeuft(s) {
            return false;
        }
        // (die Glas-Insel macht ihrer Karte Platz: sofort)
        let Some(fz) = self.slots.get(s).and_then(|f| f.as_ref()).filter(|f| f.name != "@insel") else { return false };
        let Some(f) = fz.fenster.as_ref().filter(|f| !f.minimiert && !f.abgelegt()) else { return false };
        let Some(weg) = Self::abgang_art(&fz.name, f.stil) else { return false };
        if self.etwas_davor(s, self.fenster_rechteck(s), f.ebene) {
            return false;
        }
        let kopie_da = kopie_da.filter(|b| (b.w as i32, b.h as i32) == (f.w, f.h));
        // (malt es gerade, verschwindet es ohne Übergang: Hier wartet die Welt)
        let Some(buf) = davor.or_else(|| kopie_da.or_else(|| f.bild_frei().and_then(|b| kopie(&b))).map(Arc::new)) else { return false };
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
            deckung: Deckung::Gleich(32),
            stufen: 0,
            nur: None,
            tipp: None,
            leer_ab: None,
            buf,
        };
        self.abgang_dazu(a);
        true
    }

    /// Das Programm in Slot `s` beginnt, sein Fenster neu zu zeichnen (12.1).
    /// Kam das von einem Tipp, bleibt das alte Bild stehen, bis das neue
    /// fertig ist. Zur Seite geht es erst vor dem ersten Strich
    /// ([`beiseite`]): Malt das Programm alles neu, tauschen die Puffer nur.
    pub(crate) fn abgang_vormerken(&mut self, s: usize, jetzt: u64) {
        // (wandert es am Finger, bleibt das alte immer: Es ist eine der Seiten)
        let tipp = match self.blatt_zeichnen_beginnt(s) {
            Some(behalten) => behalten.then_some(0),
            None => self.abgang_noetig(s, jetzt),
        };
        // (was gerollt ist, gehört so ins alte Bild)
        if tipp.is_some() {
            self.rolle_abbrechen(s);
        }
        if let Some(fz) = self.slots[s].as_mut() {
            fz.abgang_offen = tipp.map(|t| (jetzt, t));
        }
    }

    /// Der Tipp (0 = keiner), wenn das alte Bild stehen bleiben soll.
    fn abgang_noetig(&self, s: usize, jetzt: u64) -> Option<u64> {
        if !an() || self.einblenden_laeuft(s) {
            return None;
        }
        let fz = self.slots.get(s)?.as_ref()?;
        // die Leiste blendet immer über (Uhr, neue Einträge)
        let leiste = fz.name == "@taskbar";
        let tipp = fz.knopf_um.filter(|&t| jetzt.saturating_sub(t) < ANLASS_NS);
        let f = fz.fenster.as_ref().filter(|f| !f.minimiert && !f.abgelegt())?;
        if !leiste && !(tipp.is_some() && (matches!(f.stil, 3 | 4) || matches!(fz.name.as_str(), "@menu" | "@schnell" | "@inselkarte"))) {
            return None;
        }
        // läuft schon einer, zeigt er weiter das, was vorher zu sehen war
        if self.abgaenge.iter().any(|a| a.ueber == Some(s) && a.seit.is_none()) {
            return None;
        }
        Some(tipp.unwrap_or(0))
    }

    /// Steht noch aus, das alte Bild des Fensters in Slot `s` zur Seite zu
    /// legen? Danach nicht mehr.
    fn abgang_offen(&mut self, s: usize) -> Option<((u64, u64), Bild)> {
        let fz = self.slots[s].as_mut()?;
        let offen = fz.abgang_offen.take()?;
        Some((offen, fz.fenster.as_ref()?.buf.clone()))
    }

    /// Bild des Fensters in Slot `s` und wie breit sein Rand ist, wenn es
    /// noch zur Seite zu legen ist und Funktion 0 alles füllt.
    fn abgang_tauschbar(&self, s: usize, stil: u32, flags: u32) -> Option<(Bild, (i32, i32))> {
        let fz = self.slots[s].as_ref()?;
        fz.abgang_offen?;
        let f = fz.fenster.as_ref()?;
        Some((f.buf.clone(), crate::fenster::rand_offen(&self.skin, stil, flags, (f.w, f.h))?))
    }

    /// Das leere Bild `neu` ([`tauschbild`]) wird das des Fensters in Slot
    /// `s`, das bisherige bleibt an seiner Stelle stehen.
    pub(crate) fn abgang_tauschen(&mut self, s: usize, neu: Puffer) {
        let Some((offen, bild)) = self.abgang_offen(s) else { return };
        if let Some(fz) = self.slots[s].as_mut() {
            fz.vorrat_umsonst = 0;
            // (dessen Grund ist nicht gemalt)
            fz.voraus = None;
        }
        let mut p = bild.lock().unwrap_or_else(|e| e.into_inner());
        if (p.w, p.h, p.mass) == (neu.w, neu.h, neu.mass) {
            let alt = core::mem::replace(&mut *p, neu);
            drop(p);
            self.abgang_neuzeichnen(s, offen, alt);
        }
    }

    /// Das alte Bild `buf` bleibt an der Stelle des Fensters in Slot `s`
    /// stehen, bis das neue fertig ist.
    pub(crate) fn abgang_neuzeichnen(&mut self, s: usize, (jetzt, tipp): (u64, u64), buf: Puffer) {
        let blaettert = self.blatt_flaeche(s).is_some();
        let Some((f, uebergang)) = self.slots[s].as_ref().and_then(|z| Some((z.fenster.as_ref()?, if blaettert { 0 } else { z.uebergang }))) else { return };
        if (f.w, f.h) != (buf.w as i32, buf.h as i32) || f.minimiert {
            return;
        }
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
            weg: (uebergang, 0),
            deckung: Deckung::Gleich(32),
            stufen: 0,
            nur: None,
            tipp: (tipp > 0).then_some(tipp),
            leer_ab: None,
            buf: Arc::new(buf),
        };
        if let Some(fz) = self.slots[s].as_mut() {
            fz.uebergang = 0;
            fz.knopf_um = None;
            fz.stuecke.passt = true;
        }
        self.abgaenge_weg(s);
        self.abgang_dazu(a);
    }

    /// Das leere Bild `buf` des neuen Fensters in Slot `s` steht an seiner
    /// Stelle, bis das Programm fertig gemalt hat; ab `ab` darf es erscheinen.
    #[cfg_attr(target_os = "espidf", optimize(size))]
    pub(crate) fn abgang_leer(&mut self, s: usize, buf: Puffer, jetzt: u64, ab: u64) {
        let Some(f) = self.slots[s].as_ref().and_then(|z| z.fenster.as_ref()).filter(|f| (f.w, f.h) == (buf.w as i32, buf.h as i32) && !f.minimiert) else { return };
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
            weg: (0, 0),
            deckung: Deckung::Gleich(32),
            stufen: 0,
            nur: None,
            tipp: None,
            leer_ab: Some(ab),
            buf: Arc::new(buf),
        };
        self.abgang_dazu(a);
    }

    /// Welches der alten Bilder das leere Fenster in Slot `s` ist, solange es
    /// an dessen Stelle steht, und ab wann es das darf.
    pub(crate) fn leeres_bild(&self, s: usize) -> Option<(usize, u64)> {
        self.abgaenge.iter().enumerate().find_map(|(i, a)| Some((i, a.leer_ab.filter(|_| a.ueber == Some(s) && self.vertritt(a))?)))
    }

    /// Das Fenster in Slot `s` ist gewandert, `leer` = das leere (beim Ziehen
    /// auch das alte) Bild, das bisher dort stand: Es wandert mit. Bei anderer Grösse ist es nichts mehr wert.
    pub(crate) fn leeres_mitnehmen(&mut self, s: usize, leer: Option<(usize, u64)>) {
        let Some(f) = self.slots[s].as_ref().and_then(|f| f.fenster.as_ref()) else { return };
        let (x, y, gross, umriss) = (f.x, f.y, (f.w, f.h), f.umriss(self.w));
        match leer.and_then(|l| self.abgaenge.get_mut(l.0)) {
            Some(a) if (a.buf.w as i32, a.buf.h as i32) == gross => (a.x, a.y, a.umriss) = (x, y, umriss),
            Some(_) => self.abgaenge_weg(s),
            None => {}
        }
    }

    /// Das neue Bild des Fensters in Slot `s` ist fertig (12.2): altes und
    /// neues Bild, wenn nur überblendet werden soll, was sich geändert hat
    /// (Schalter, Seite). Verglichen wird ohne Sperre der Welt.
    pub(crate) fn abgang_vergleich(&self, s: usize) -> Option<(Arc<Puffer>, Bild, Vec<Clip>)> {
        let fz = self.slots.get(s)?.as_ref()?;
        let f = fz.fenster.as_ref()?;
        let passt = |a: &&Abgang| a.ueber == Some(s) && a.seit.is_none() && a.nur.is_none() && a.weg == (0, 0) && (a.x, a.y) == (f.x, f.y);
        // (was wandert, ist ohnehin eine andere Seite)
        let gleich = || fz.stuecke.gleich.iter().flatten().copied().chain(self.blatt_ruhig(s)).collect();
        self.abgaenge.iter().find(passt).map(|a| (a.buf.clone(), f.buf.clone(), gleich()))
    }

    /// Das Stück `l` (Fensterkoordinaten) des Fensters in Slot `s` sieht jetzt
    /// so aus; siehe [`crate::sys::wie_vorher`].
    pub(crate) fn wie_vorher(&mut self, s: usize, l: Clip, stand: u32, wert: u32) -> Option<u32> {
        let da = self.abgaenge.iter().find(|a| a.ueber == Some(s) && self.vertritt(a)).map(|a| a.buf.clone());
        let fz = self.slots[s].as_mut()?;
        let f = fz.fenster.as_ref()?;
        // (durch das Glas scheint, was dort dahinter liegt)
        let farben = crate::thema::farben();
        let glas = crate::thema::klarheit(&farben.fenster).map_or(-1, |m| m.deckung);
        let hier = [f.x, f.y, core::ptr::from_ref(farben) as usize as i32, crate::thema::akzent() as i32, glas, crate::glas::DESKTOP_STAND.load(Relaxed) as i32];
        let stand = hier.iter().fold(stand, |h, &v| (h ^ v as u32).wrapping_mul(0x0100_0193).rotate_left(7));
        fz.stuecke.beruehrt(l);
        if let Some(p) = fz.stuecke.jetzt.iter_mut().find(|p| p.is_none()) {
            *p = Some(Stueckbild { l, stand, wert });
        }
        let alt = fz.stuecke.davor.iter().flatten().find(|a| a.l == l && a.stand == stand)?;
        let wert = alt.wert;
        fz.stuecke.quelle = da.filter(|_| fz.stuecke.passt && !IMMER_FRISCH.load(Relaxed) && fz.neuzeichnen_seit.is_some() && !fz.teilweise);
        fz.stuecke.quelle.is_some().then_some(wert)
    }

    /// Das alte Bild des Fensters in Slot `s`, um `l` daraus zu übernehmen.
    pub(crate) fn abgang_uebernehmen(&mut self, s: usize, l: Clip) -> Option<Arc<Puffer>> {
        let fz = self.slots[s].as_mut()?;
        let a = fz.stuecke.quelle.clone()?;
        UEBERNOMMEN.fetch_add(1, Relaxed);
        if let Some(p) = fz.stuecke.gleich.iter_mut().find(|p| p.is_none()) {
            *p = Some(l);
        }
        Some(a)
    }

    /// Ergebnis dazu: `nur` = was sich geändert hat (None: nichts).
    pub(crate) fn abgang_verglichen(&mut self, alt: &Arc<Puffer>, nur: Option<Clip>) {
        let Some(i) = self.abgaenge.iter().position(|a| Arc::ptr_eq(&a.buf, alt) && a.seit.is_none()) else { return };
        if let Some(s) = self.abgaenge[i].ueber.filter(|&s| self.blatt_flaeche(s).is_some()) {
            return self.blatt_kopf(s, nur);
        }
        match nur {
            None => drop(self.abgaenge.remove(i)),
            n => self.abgaenge[i].nur = n,
        }
    }

    /// Steht ein Vorhang noch und wartet auf die Fenster dahinter?
    pub(crate) fn vorhang_wartet(&self) -> bool {
        self.abgaenge.iter().any(|a| a.warten == Warten::Alle && a.seit.is_none())
    }

    /// Stil, Design oder Hintergrund wechseln gleich: der jetzige Bildschirm
    /// bleibt stehen, bis alle Fenster neu gezeichnet sind. Im Stil
    /// „KolibriOS“ nicht – nur beim Wechsel des Stils selbst (`stilwechsel`).
    /// `buf`: der jetzige Bildschirm ([`vorhang_bild`]).
    pub(crate) fn abgang_vorhang(&mut self, buf: Puffer) {
        if self.vorhang_wartet() || (buf.w as i32, buf.h as i32) != (self.w, self.h) {
            return;
        }
        self.abgaenge.clear();
        self.markiere(Clip { x0: 0, y0: 0, x1: self.w, y1: self.h });
        self.abgang_dazu(Abgang {
            buf: Arc::new(buf),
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
            deckung: Deckung::Gleich(32),
            stufen: 0,
            nur: None,
            tipp: None,
            leer_ab: None,
        });
    }

    /// Übergänge weiterführen (vor jedem Bild).
    pub(crate) fn abgang_takt(&mut self, jetzt: u64) {
        let mut i = 0;
        while i < self.abgaenge.len() {
            let a = &self.abgaenge[i];
            if a.ueber.is_some_and(|s| self.blatt_flaeche(s).is_some()) {
                // (eine Seite am Finger: bleibt, solange es sie braucht)
                i += 1;
                continue;
            }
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
            let r = a.huelle();
            let (gross, dauer) = (Deckung::gross(r), Deckung::dauer(r, a.dauer));
            // (erst ist das leere Fenster ganz da, dann kommt sein Inhalt)
            let erscheint = a.leer_ab.is_some() && a.ueber.is_some_and(|s| self.einblenden_laeuft(s));
            let seit = a.seit.or((bereit && !erscheint).then(|| Uhr::neu(jetzt, if gross { VORSPRUNG_NS } else { dauer * 3 / 16 })));
            let Some(mut seit) = seit else {
                i += 1;
                continue;
            };
            let t = seit.weiter(jetzt);
            if t >= dauer {
                MESSUNG.store(a.stufen << 16 | seit.dauer(), Relaxed);
                // (hinter einer Kante steht das Neue schon)
                let rest = a.deckung.rest(r);
                self.abgaenge.remove(i);
                self.markiere(rest);
                continue;
            }
            let deckung = if gross {
                Deckung::kante(r, Richtung::von_weg(a.weg), t, dauer, true)
            } else {
                Deckung::Gleich(stufe(32 - (t * 32 / dauer) as i32, r))
            };
            if a.seit.is_none() || deckung != a.deckung {
                if let Some(t) = a.tipp.filter(|_| a.seit.is_none()) {
                    BEGANN.store((jetzt.saturating_sub(t) / 1_000_000).max(1) as u32, Relaxed);
                }
                let neu = deckung.geaendert(a.deckung, r);
                let a = &mut self.abgaenge[i];
                (a.seit, a.deckung, a.stufen) = (Some(seit), deckung, a.stufen + 1);
                self.markiere(neu);
            } else {
                self.abgaenge[i].seit = Some(seit);
            }
            i += 1;
        }
    }

    /// Alte Bilder über dem Fenster in Slot `s` zeichnen; None: die übrigen,
    /// `ganz_oben` = die über den Diensten.
    pub(crate) fn abgaenge_zeichnen(&self, z: &mut Zeichner<'_>, s: Option<usize>, ganz_oben: bool, da: Vorgeholt<'_>) {
        // (von dem an, das hier noch alles verdeckt: Vielleicht steht es schon)
        let deckel = da.deckel.filter(|d| (d.ueber, d.ganz_oben) == (s, ganz_oben)).map(|d| d.nr);
        let ab = deckel.map_or(0, |nr| nr + usize::from(da.grund));
        for (i, a) in self.abgaenge.iter().enumerate().skip(ab).filter(|(_, a)| a.ueber == s && a.ganz_oben == ganz_oben && !self.vertritt(a)) {
            a.zeichnen(z, da.bild(Schleier::Abgang(i)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Der erste Schritt zeigt schon etwas vom neuen Bild, auch auf grossen
    /// Flächen; bis zum Ende gibt es jede Achtelstufe.
    #[test]
    fn stufen() {
        let (klein, gross) = (Clip { x0: 0, y0: 0, x1: 100, y1: 100 }, Clip { x0: 0, y0: 0, x1: 640, y1: 360 });
        assert_eq!([0, 7, 26, 32].map(|a| stufe(a, klein)), [0, 7, 26, 32]);
        assert_eq!(stufe(32 - 32 * 3 / 16, gross), 28);
        let mut alle: Vec<i32> = (0..=32).map(|a| stufe(a, gross)).collect();
        alle.dedup();
        assert_eq!(alle, [0, 4, 8, 12, 16, 20, 24, 28, 32]);
    }

    #[test]
    fn unterschied_ist_das_kleinste_rechteck() {
        let a = Puffer::neu(20, 10, 0);
        assert!(unterschied(&a, &a, &[]).is_none());
        let mut b = Puffer::neu(20, 10, 0);
        b.px[3 * 20 + 7] = 1;
        b.px[6 * 20 + 4] = 1;
        b.px[5 * 20 + 15] = 1;
        let r = unterschied(&a, &b, &[]).unwrap();
        assert_eq!((r.x0, r.y0, r.x1, r.y1), (4, 3, 16, 7));
        // die Ränder zählen mit
        b.px[0] = 1;
        b.px[199] = 1;
        let r = unterschied(&a, &b, &[]).unwrap();
        assert_eq!((r.x0, r.y0, r.x1, r.y1), (0, 0, 20, 10));
        // neben Stücken, die gleich sind (dort wird nicht verglichen)
        let mut b = Puffer::neu(20, 10, 0);
        b.px[2 * 20 + 3] = 1;
        b.px[4 * 20 + 11] = 1;
        b.px[7 * 20 + 17] = 1;
        let k = |x0, y0, x1, y1| Clip { x0, y0, x1, y1 };
        let ohne = |g: &[Clip]| unterschied(&a, &b, g).map(|r| (r.x0, r.y0, r.x1, r.y1));
        assert_eq!(ohne(&[]), Some((3, 2, 18, 8)));
        assert_eq!(ohne(&[k(0, 0, 6, 10)]), Some((11, 4, 18, 8)));
        assert_eq!(ohne(&[k(16, 0, 20, 10), k(0, 0, 5, 3)]), Some((11, 4, 12, 5)));
        assert_eq!(ohne(&[k(0, 0, 20, 5), k(17, 5, 18, 10)]), None);
        // Blöcke und Reste, von beiden Seiten
        for n in [1usize, 15, 16, 17, 40, 64] {
            for i in 0..n {
                let (p, mut q) = (vec![7u16; n], vec![7u16; n]);
                assert_eq!((erste(&p, &q), letzte(&p, &q)), (None, None));
                q[i] = 8;
                assert_eq!((erste(&p, &q), letzte(&p, &q)), (Some(i), Some(i)), "{n}");
                q[n - 1] = 9;
                assert_eq!((erste(&p, &q), letzte(&p, &q)), (Some(i), Some(n - 1)), "{n}");
            }
        }
        // andere Grösse: alles
        assert_eq!(unterschied(&a, &Puffer::neu(5, 5, 0), &[]).map(|r| (r.x1, r.y1)), Some((20, 10)));
    }
}
