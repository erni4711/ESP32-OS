//! ESP32-OS (Z86): Verkleinerte Bilder anderer Fenster im eigenen Fenster –
//! für die App-Übersicht. Nichts wird kopiert: gezeichnet wird direkt aus dem
//! Bild des anderen Fensters, gesperrt ist dabei nur dieses und das eigene.

use crate::fenster::{Bild as Fensterbild, Grund, Quelle, Welt};
use crate::gepackt::Gepackt;
use crate::grafik::{Clip, Zeichner, eckendeckung, eckensaum, mischen_zeile_genau, mischen565};
use crate::rollflaeche::Feld;
use std::sync::Arc;

type Lage = (i32, i32, i32, i32);

/// Verkleinertes Fenster: Slot, Ziel im eigenen Fenster, Eckradius, Deckung
/// (0–32), gemittelt (schön, langsamer) statt einzelner Punkte. Unterwegs
/// gilt das nicht: Dort ist es schon gemittelt ([`verkleinern`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bild {
    pub slot: usize,
    pub ziel: Lage,
    pub r: i32,
    pub deckung: u32,
    /// Gemittelt statt abgetastet (nur mit [`Fenstermaler`])
    pub glatt: bool,
}

impl Bild {
    /// Wo es in Zeile `y` alles darunter verdeckt (leer: nirgends).
    fn deckt(&self, y: i32) -> (i32, i32) {
        if self.deckung < 32 { (self.ziel.0, self.ziel.0) } else { self.mitte(y) }
    }

    /// Zeile `y` ohne die runden Ecken.
    fn mitte(&self, y: i32) -> (i32, i32) {
        let ((x, _, w, h), v) = (self.ziel, y - self.ziel.1);
        if !(0..h).contains(&v) {
            return (x, x);
        }
        let r = self.r.min(w / 2).min(h / 2);
        let r = if v.min(h - 1 - v) < r { r } else { 0 };
        (x + r, x + w - r)
    }
}

/// Stücke von `a` bis `b` (Zeile `y`), die keines der Bilder `davor` deckt.
fn frei(davor: &[Bild], y: i32, a: i32, b: i32, f: &mut dyn FnMut(i32, i32)) {
    if a >= b {
        return;
    }
    let Some((vorn, rest)) = davor.split_last() else { return f(a, b) };
    let (von, bis) = vorn.deckt(y);
    if von >= bis {
        return frei(rest, y, a, b, f);
    }
    frei(rest, y, a, b.min(von), f);
    frei(rest, y, a.max(bis), b, f);
}

/// Bis zu dieser Zeile (ohne sie) zeigt die Karte `b` dieselben Stücke wie in
/// Zeile `y`, und ihre Mitte ([`Bild::mitte`]) reicht gleich weit.
fn gleich_bis(davor: &[Bild], b: &Bild, y: i32) -> i32 {
    let mut bis = i32::MAX;
    for c in davor.iter().filter(|c| c.deckung >= 32).chain([b]) {
        let (_, oben, w, h) = c.ziel;
        let r = c.r.min(w / 2).min(h / 2);
        for k in [oben, oben + r, oben + h - r, oben + h] {
            if k > y {
                bis = bis.min(k);
            }
        }
    }
    bis
}

/// Woraus eine Karte entsteht, ohne die Luft um das Fenster (Gerätepunkte).
#[derive(Clone, Copy)]
enum Vorlage<'a> {
    /// das Fenster selbst: so viel Luft ist links und oben, und so gross ist,
    /// was sie umgibt
    Fenster(Quelle<'a>, usize, (i32, i32)),
    /// Ein Bild von `masse` Punkten, davon hier ein Ausschnitt ab `ab` in
    /// Zeilen zu `schritt` Punkten
    Punkte { px: &'a [u16], schritt: usize, ab: (usize, usize), masse: (i32, i32) },
    /// Dasselbe, aber darin stehen nur die Zeilen, die gebraucht werden: für
    /// jede der Karte ab `ab.1` eine
    Mager { px: &'a [u16], schritt: usize, ab: (usize, usize), masse: (i32, i32) },
}

impl<'a> Vorlage<'a> {
    /// `luft` in logischen Punkten.
    fn fenster(q: Quelle<'a>, luft: i32) -> Vorlage<'a> {
        let (m, (w, h)) = (q.mass(), q.logisch());
        let ab = m.kante(luft);
        // (gerundet wie auf dem Schirm, sonst fehlte dort eine Spalte)
        Vorlage::Fenster(q, ab as usize, (m.kante(w - luft) - ab, m.kante(h - luft) - ab))
    }

    fn masse(self) -> (i32, i32) {
        match self {
            Vorlage::Fenster(_, _, masse) | Vorlage::Punkte { masse, .. } | Vorlage::Mager { masse, .. } => masse,
        }
    }

    /// Woher Zeile `v` der Karte kommt, wenn sie `s` (16.16) davon auslässt.
    fn hoehe(&self, v: i32, s: i32) -> usize {
        if let Vorlage::Mager { .. } = self { v as usize } else { stelle(v, s) }
    }

    /// `n` Punkte der Zeile `y` ([`Vorlage::hoehe`]) ab `x`.
    fn zeile<'b>(self, y: usize, x: usize, n: usize, platz: &'b mut Vec<u16>) -> &'b [u16]
    where
        'a: 'b,
    {
        match self {
            Vorlage::Fenster(q, l, _) => q.zeile(y + l, x + l, n, platz),
            Vorlage::Punkte { px, schritt, ab, .. } | Vorlage::Mager { px, schritt, ab, .. } => &px[(y - ab.1) * schritt + x - ab.0..][..n],
        }
    }
}

/// Ein Fenster, fertig verkleinert ([`verkleinern`]).
pub(crate) struct Kartenbild(Feld);

// SAFETY: Beschrieben wird es, bevor es jemand anders sieht, danach nur noch
// gelesen.
unsafe impl Send for Kartenbild {}
unsafe impl Sync for Kartenbild {}

impl Kartenbild {
    fn masse(&self) -> (i32, i32) {
        (self.0.masse().0 as i32, self.0.masse().1 as i32)
    }

    fn vorlage(&self) -> Vorlage<'_> {
        let (h, schritt) = (self.0.masse().1, self.0.schritt());
        // SAFETY: So viele Punkte hat es, und alle sind geschrieben
        // (`rechnen` füllt auch, was neben den Zeilen liegt).
        let px = unsafe { core::slice::from_raw_parts(self.0.reihe(0), schritt * h) };
        Vorlage::Punkte { px, schritt, ab: (0, 0), masse: self.masse() }
    }
}

/// Fertig verkleinerte Fenster: für wen (Slot) und je Slot das Bild; None: Es
/// war kein Platz oder nichts zu sehen.
pub(crate) type Kartenbilder = (usize, Vec<(usize, Option<Arc<Kartenbild>>)>);

/// Slot des eigenen Fadens, für [`verkleinern`] und [`bereit`].
pub fn hier() -> Option<usize> {
    crate::prozess::kern_abschnitt(|| crate::sys::mit_eigenem(|_, s| Some(s)))
}

/// Das Fenster in `slot` so verkleinern, wie es im Kasten `ziel` steht, und
/// das Bild aufheben, solange es das Fenster in `fuer` gibt: Karten dieser
/// Grösse sind daraus fünfmal so schnell gezeichnet und schöner. Dauert, darf
/// also auch ein anderer Faden desselben Programms tun. Braucht es niemand
/// mehr (`halt`), hört es auf.
pub fn verkleinern(fuer: usize, slot: usize, ziel: Lage, halt: &dyn Fn() -> bool) {
    crate::prozess::kern_abschnitt(|| {
        let neu = rechnen(slot, am_geraet(ziel), halt).map(Arc::new);
        if halt() {
            return;
        }
        crate::fenster::mit_welt(|w| {
            if w.slots.get(fuer).and_then(|f| f.as_ref()).is_none_or(|f| f.fenster.is_none()) {
                return;
            }
            if w.kartenbilder.0 != fuer {
                w.kartenbilder = (fuer, Vec::new());
            }
            w.kartenbilder.1.retain(|k| k.0 != slot);
            w.kartenbilder.1.push((slot, neu));
        });
    });
}

/// So gross ist die Karte `ziel` am Gerät.
fn am_geraet((x, y, w, h): Lage) -> (i32, i32) {
    let k = crate::mass::display().clip(Clip { x0: x, y0: y, x1: x + w, y1: y + h });
    (k.x1 - k.x0, k.y1 - k.y0)
}

/// Ist `slot` für das Fenster in `fuer` auf die Grösse von `ziel` verkleinert
/// (oder ging es nicht)?
pub fn bereit(fuer: usize, slot: usize, ziel: Lage) -> bool {
    let (b, h) = am_geraet(ziel);
    // (je nach Stelle rundet es anders)
    let passt = |k: &Kartenbild| (k.masse().0 - b).abs() <= 1 && (k.masse().1 - h).abs() <= 1;
    let da = |k: &(usize, Option<Arc<Kartenbild>>)| k.0 == slot && k.1.as_deref().is_none_or(passt);
    crate::prozess::kern_abschnitt(|| crate::fenster::mit_welt(|w| w.kartenbilder.0 == fuer && w.kartenbilder.1.iter().any(da)))
}

fn rechnen(slot: usize, (b, h): (i32, i32), halt: &dyn Fn() -> bool) -> Option<Kartenbild> {
    /// Zeilen am Stück: So lange ist das Bild des Fensters gesperrt, und die
    /// Anzeige wartet darauf.
    const REIHEN: i32 = 8;
    let (bild, gepackt, luft) = crate::fenster::mit_welt(|w| {
        let f = w.slots.get(slot)?.as_ref()?.fenster.as_ref()?;
        Some((f.buf.clone(), f.gepackt.clone(), f.umriss(w.w).luft))
    })?;
    if b < 1 || h < 1 {
        return None;
    }
    let (bb, hh) = (b as usize, h as usize);
    let feld = Feld::neu(Feld::platz_kurz(bb, hh, None)?, bb, hh, 0);
    let schritt = feld.schritt();
    let anfang = feld.reihe(0) as usize;
    for ab in (0..h).step_by(REIHEN as usize) {
        let gut = crate::blaettern::lesend(&bild, |p| {
            let q = Vorlage::fenster(Quelle::von(p, gepackt.as_deref()), luft);
            let (qw, qh) = q.masse();
            // (bekommt es gerade ein neues Bild, steht dort ein winziges)
            if qw < 1 || qh < 1 {
                return false;
            }
            let n = proben_je_punkt((qw << 16) / b);
            let reihen = REIHEN.min(h - ab);
            crate::zuzweit::verteilen(2, &|t| {
                let mut platz = [const { Vec::new() }; 4];
                for v in ab + reihen * t as i32 / 2..ab + reihen * (t as i32 + 1) / 2 {
                    // SAFETY: Jede Zeile gehört genau einem der beiden Teile
                    // und liegt im Feld; Punkte ohne Inhalt sind schreibbar.
                    let zeile = unsafe { core::slice::from_raw_parts_mut((anfang as *mut u16).add(v as usize * schritt), schritt) };
                    gemittelt(q, (b, h), v, 0, n, &mut platz, &mut zeile[..bb]);
                    zeile[bb..].fill(0);
                }
            });
            true
        });
        if !gut || halt() {
            return None;
        }
    }
    Some(Kartenbild(feld))
}

/// So viele Proben je Punkt und Richtung, wenn die Vorlage um `sx` (16.16)
/// grösser ist.
fn proben_je_punkt(sx: i32) -> i32 {
    ((sx + 0xFFFF) >> 16).clamp(1, 4)
}

/// Zeile `v` einer Karte von `w` × `h` Punkten ab ihrem Punkt `x`, jeder aus
/// `n` × `n` Proben gemittelt.
fn gemittelt(q: Vorlage<'_>, (w, h): (i32, i32), v: i32, x: i32, n: i32, platz: &mut [Vec<u16>; 4], aus: &mut [u16]) {
    let (qw, qh) = q.masse();
    let (sx, sy) = ((qw << 16) / w, (qh << 16) / h);
    let mut zeilen: [&[u16]; 4] = [&[]; 4];
    for ((j, zeile), platz) in (0..n).zip(&mut zeilen).zip(platz) {
        let qy = ((v * sy + sy * (2 * j + 1) / (2 * n)) >> 16).clamp(0, qh - 1);
        *zeile = q.zeile(qy as usize, 0, qw as usize, platz);
    }
    match n {
        1 if sx == 1 << 16 => aus.copy_from_slice(&zeilen[0][x as usize..][..aus.len()]),
        1 => proben::<1>(&zeilen, x * sx, sx, aus),
        2 => proben::<2>(&zeilen, x * sx, sx, aus),
        3 => proben::<3>(&zeilen, x * sx, sx, aus),
        _ => proben::<4>(&zeilen, x * sx, sx, aus),
    }
}

/// Zeichnet andere Fenster ([`malen`]).
pub struct Fenstermaler {
    /// Slot, Bild (auch abgelegt) und Luft um den Umriss aller anderen Fenster
    bilder: Vec<(usize, Fensterbild, Option<Arc<Gepackt>>, i32)>,
    /// … und was davon schon verkleinert ist
    klein: Vec<(usize, Option<Arc<Kartenbild>>)>,
}

impl Fenstermaler {
    pub fn bild(&self, z: &mut Zeichner<'_>, b: Bild) {
        let Some((_, bild, gepackt, luft)) = self.bilder.iter().find(|f| f.0 == b.slot) else { return };
        if let Some(k) = self.klein.iter().find(|k| k.0 == b.slot).and_then(|k| k.1.as_deref()) {
            let (x, y, w, h) = b.ziel;
            let ziel = z.p.mass.clip(Clip { x0: x, y0: y, x1: x + w, y1: y + h });
            if (ziel.x1 - ziel.x0, ziel.y1 - ziel.y0) == k.masse() {
                return verkleinert(z, k.vorlage(), b);
            }
        }
        let q = bild.lock().unwrap_or_else(|e| e.into_inner());
        verkleinert(z, Vorlage::fenster(Quelle::von(&q, gepackt.as_deref()), *luft), b);
    }
}

/// Fenster unterwegs: Verkleinert setzt sie der Compositor selbst über das
/// Fenster in `slot`, Kachel für Kachel und gleich ins interne RAM. Zeichnete
/// sie das Programm in sein Fenster, dauerte jedes Bild am Waveshare 92 ms
/// (25.12.): alles einmal langsam in den PSRAM und von dort wieder heraus.
#[derive(Debug)]
pub(crate) struct Karten {
    slot: usize,
    /// das hinterste zuerst; Lagen und Radius in Gerätepunkten ab der Ecke
    /// des Fensters, damit die Bewegung so fein ist wie das Display
    karten: Vec<Bild>,
    /// je Karte, was sich mit dem letzten Schritt geändert hat (Schirm)
    huellen: Vec<(usize, Clip)>,
}

/// Ab dem nächsten Bild stehen diese Karten über dem eigenen Fenster (keine:
/// nur noch das Fenster). Am selben Platz bleibt immer dasselbe Fenster.
pub fn stellen(karten: &[Bild]) {
    crate::prozess::kern_abschnitt(|| crate::sys::mit_eigenem(|w, s| Some(w.karten_stellen(s, karten))));
}

impl Welt {
    fn karten_stellen(&mut self, slot: usize, neu: &[Bild]) {
        let alt = self.karten.take().filter(|k| k.slot == slot).map_or(Vec::new(), |k| k.karten);
        let o = self.fenster_rechteck(slot);
        let mass = crate::mass::display();
        let flaeche = |b: &Bild| Clip { x0: b.ziel.0, y0: b.ziel.1, x1: b.ziel.0 + b.ziel.2, y1: b.ziel.1 + b.ziel.3 };
        let mut huellen = Vec::with_capacity(neu.len());
        for i in 0..alt.len().max(neu.len()) {
            let (a, n) = (alt.get(i), neu.get(i));
            if a == n {
                continue;
            }
            let c = [a, n].into_iter().flatten().fold(crate::grafik::LEER, |c, b| c.vereinigung(flaeche(b)));
            let c = mass.clip_logisch(c).verschoben(o.x0, o.y0).schnitt(o);
            self.markiere(c);
            huellen.extend(n.map(|n| (n.slot, c)));
        }
        self.karten = (!neu.is_empty()).then(|| Karten { slot, karten: neu.to_vec(), huellen });
    }

    /// Das Fenster in Slot `s` ist weg: mit ihm seine Karten, oder die Karte,
    /// die es zeigte.
    pub(crate) fn karten_ohne(&mut self, s: usize) {
        if self.kartenbilder.0 == s {
            self.kartenbilder.1 = Vec::new();
        } else {
            self.kartenbilder.1.retain(|k| k.0 != s);
        }
        if self.karten.as_ref().is_some_and(|k| k.slot == s) {
            self.karten = None;
        } else if let Some(k) = &mut self.karten
            && let Some(i) = k.karten.iter().position(|b| b.slot == s)
        {
            let (b, von) = (k.karten.remove(i), k.slot);
            k.huellen.retain(|h| h.0 != s);
            self.markiere(karte_flaeche(&b, self.fenster_rechteck(von)));
        }
    }

    pub(crate) fn karten_auf(&self, s: usize) -> Option<&Karten> {
        self.karten.as_ref().filter(|k| k.slot == s)
    }

    /// Slots der Fenster, die als Karte zu sehen sind.
    pub(crate) fn karten_slots(&self) -> impl Iterator<Item = usize> {
        self.karten.iter().flat_map(|k| k.karten.iter().map(|b| b.slot))
    }

    /// Wo ein Fenster in Slot `s`, in das gerade jemand zeichnet, das Bild
    /// aufhält: `wo`, dazu seine Karte. Was davon ganz unter dem Fenster der
    /// Karten liegt, ist nicht zu sehen und hält nichts auf (was darüber
    /// hinausragt, etwa neben der Taskleiste, schon).
    pub(crate) fn karten_halten(&self, s: usize, wo: [Clip; 3]) -> [Clip; 4] {
        use crate::grafik::LEER;
        let [a, b, c] = wo;
        let Some(k) = &self.karten else { return [a, b, c, LEER] };
        let ort = |s: usize| self.stapel.iter().position(|&x| x == s);
        let minimiert = self.slots.get(s).and_then(|f| f.as_ref()).and_then(|f| f.fenster.as_ref()).is_some_and(|f| f.minimiert);
        let darunter = minimiert || ort(s).is_some_and(|i| ort(k.slot).is_some_and(|j| i < j));
        let deckel = self.fenster_rechteck(k.slot);
        let [a, b, c] = wo.map(|r| if darunter && (minimiert || r.schnitt(deckel) == r) { LEER } else { r });
        let karte = k.karten.iter().find(|b| b.slot == s).map_or(LEER, |b| karte_flaeche(b, deckel));
        [a, b, c, k.huellen.iter().find(|h| h.0 == s).map_or(karte, |h| h.1)]
    }

    /// Das fertig verkleinerte Bild für die Karte `b` (im Fenster `fuer`),
    /// wenn sie nicht viel grösser ist.
    fn karte_klein(&self, fuer: usize, b: &Bild) -> Option<&Arc<Kartenbild>> {
        let k = self.kartenbilder.1.iter().filter(|_| self.kartenbilder.0 == fuer).find(|k| k.0 == b.slot)?.1.as_ref()?;
        (8 * b.ziel.2 <= 9 * k.masse().0).then_some(k)
    }

    /// Woraus die Karte `b` (im Fenster `fuer`) zu zeichnen ist. None: Es hat
    /// (noch) kein Bild.
    fn karte_bild<R>(&self, fuer: usize, b: &Bild, f: impl FnOnce(Vorlage<'_>) -> R) -> Option<R> {
        let fenster = self.slots.get(b.slot)?.as_ref()?.fenster.as_ref()?;
        if let Some(k) = self.karte_klein(fuer, b) {
            return Some(f(k.vorlage()));
        }
        let luft = fenster.umriss(self.w).luft;
        if let Some(g) = &fenster.gepackt {
            return Some(f(Vorlage::fenster(Quelle::Gepackt(g), luft)));
        }
        let bild = self.bild_von(b.slot, fenster);
        // (während es ein neues bekommt, steht dort ein winziger Ersatz)
        let rand = 2 * bild.mass.kante(luft);
        (bild.gw() as i32 > rand && bild.gh() as i32 > rand && !bild.px.is_empty()).then(|| f(Vorlage::fenster(Quelle::Bild(&bild), luft)))
    }

    /// Was die DMA für das Rechteck `r` (Schirm) von einer der Karten holen
    /// kann, wenn es in eine Kachel passt; am besten von der, die am meisten
    /// davon zeigt.
    pub(crate) fn karte_teil(&self, k: &Karten, r: Clip) -> Option<Teil> {
        let (nr, hier) = self.karte_hier(k, r)?;
        let b = &k.karten[nr];
        let (px, breit, hoch, luft, (qw, qh)) = match self.karte_klein(k.slot, b) {
            Some(k) => (k.0.reihe(0).cast_const(), k.0.schritt(), k.0.masse().1, 0, k.masse()),
            None => {
                let fenster = self.slots.get(b.slot)?.as_ref()?.fenster.as_ref().filter(|f| f.gepackt.is_none())?;
                // (nur, was für das ganze Bild gesperrt ist)
                let bild = self.bild_da(b.slot)?;
                let v = Vorlage::fenster(Quelle::Bild(bild), fenster.umriss(self.w).luft);
                let Vorlage::Fenster(_, luft, _) = v else { return None };
                (bild.px.as_ptr(), bild.gw(), bild.gh(), luft, v.masse())
            }
        };
        let (x, y, w, h) = b.ziel;
        if qw < 1 || qh < 1 || w < 1 || h < 1 {
            return None;
        }
        let (sx, sy) = ((qw << 16) / w, (qh << 16) / h);
        let (x0, x1) = (stelle(hier.x0 - x, sx), stelle(hier.x1 - 1 - x, sx) + 1);
        let (y0, y1) = (stelle(hier.y0 - y, sy), stelle(hier.y1 - 1 - y, sy) + 1);
        // Wird sie kleiner, fallen Zeilen weg: Die braucht niemand zu holen
        let zeilen = (hier.y1 - hier.y0) as usize;
        let mager = (sy > 1 << 16 && zeilen <= SAMMELN).then_some((hier.y0 - y, sy));
        let (ab, y0, zeilen) = if mager.is_some() { ((hier.y0 - y) as usize, 0, zeilen) } else { (y0, y0, y1 - y0) };
        let grund = Grund { px, b: breit, h: hoch, x: x0 + luft, y: y0 + luft, nach: (0, 0), masse: (x1 - x0, zeilen), mager };
        let kachel = crate::kacheln::kachel();
        let platz = crate::mass::display().anzahl(kachel.0 as usize, kachel.1 as usize)?;
        let eins = (sx, sy) == (1 << 16, 1 << 16);
        let f = self.fenster_rechteck(k.slot);
        let allein = eins && b.deckung >= 32 && deckt_ganz(b, self.karten_ort(k, r)) && f.schnitt(r) == r;
        (allein || zeilenbreite(x1 - x0, mager.is_some()) * zeilen <= platz).then_some(Teil { nr, ab: (x0, ab), vorlage: (qw as u16, qh as u16), grund, allein })
    }

    /// Das Rechteck `r` (Schirm) in Gerätepunkten ab der Ecke des Fensters.
    fn karten_ort(&self, k: &Karten, r: Clip) -> Clip {
        let (m, o) = (crate::mass::display(), self.fenster_rechteck(k.slot));
        m.clip(r).verschoben(-m.kante(o.x0), -m.kante(o.y0))
    }

    /// Die Karte, die vom Rechteck `r` am meisten zeigt, und was sie davon
    /// einnimmt (Gerätepunkte ab der Ecke des Fensters).
    fn karte_hier(&self, k: &Karten, r: Clip) -> Option<(usize, Clip)> {
        let g = self.karten_ort(k, r.schnitt(self.fenster_rechteck(k.slot)));
        let mut beste: Option<(usize, Clip)> = None;
        for (i, b) in k.karten.iter().enumerate().rev().filter(|(_, b)| b.deckung > 0) {
            let (x, y, w, h) = b.ziel;
            let c = g.schnitt(Clip { x0: x, y0: y, x1: x + w, y1: y + h });
            if !c.leer() && beste.is_none_or(|(_, a)| c.flaeche() > a.flaeche()) {
                beste = Some((i, c));
            }
            if deckt_ganz(b, g) {
                break;
            }
        }
        beste
    }

    /// In so viele Stücke übereinander zerfällt das Rechteck `r` (höchstens
    /// eine Kachel), damit die DMA jedem seinen Teil einer Karte bringen kann.
    pub(crate) fn karten_stuecke(&self, r: Clip) -> i32 {
        let Some(k) = &self.karten else { return 1 };
        let Some((nr, _)) = self.karte_hier(k, r) else { return 1 };
        let b = &k.karten[nr];
        let masse = match self.karte_klein(k.slot, b) {
            Some(k) => Some(k.masse()),
            None => self.karte_bild(k.slot, b, |v| v.masse()),
        };
        let Some((qw, qh)) = masse else { return 1 };
        let g = crate::mass::display().clip(r);
        let kachel = crate::kacheln::kachel();
        let platz = crate::mass::display().anzahl(kachel.0 as usize, kachel.1 as usize).unwrap_or(0);
        // (ein Punkt mehr je Richtung, weil er krumm beginnen kann)
        let mager = qh > b.ziel.3;
        let breit = zeilenbreite(((g.x1 - g.x0) * qw / b.ziel.2.max(1) + 2) as usize, mager);
        let passt = |n: i32| {
            // (so geteilt wird in [`crate::kacheln`])
            let zeilen = crate::mass::display().kante(((r.y1 - r.y0 + 3) / 4 + n - 1) / n * 4);
            let zeilen = if mager { zeilen } else { zeilen * qh / b.ziel.3.max(1) + 2 } as usize;
            breit * zeilen <= platz && (!mager || zeilen <= SAMMELN)
        };
        [1, 2, 3, 4].into_iter().find(|&n| passt(n)).unwrap_or(1)
    }

    /// Verdeckt eine der Karten das Rechteck `r` (Schirm) ganz? `ort` = Ecke
    /// ihres Fensters.
    pub(crate) fn karten_decken(&self, k: &Karten, ort: (i32, i32), r: Clip) -> bool {
        let m = crate::mass::display();
        let g = m.clip(r).verschoben(-m.kante(ort.0), -m.kante(ort.1));
        let deckt = |b: &Bild| deckt_ganz(b, g);
        let o = self.fenster_rechteck(k.slot);
        !g.leer() && o.schnitt(r) == r && k.karten.iter().any(|b| deckt(b) && self.karte_bild(k.slot, b, |_| ()).is_some())
    }

    /// (nur im Fenster der Karten: Was unten hinausragt, gehört der
    /// Taskleiste.) `steht`: Karte, die schon im Ziel steht, `geholt`: Bild
    /// einer anderen ([`Teil`]).
    pub(crate) fn karten_zeichnen(&self, z: &mut Zeichner<'_>, k: &Karten, ort: (i32, i32), steht: Option<usize>, geholt: Option<(Kartenteil, &[u16])>) {
        let o = self.fenster_rechteck(k.slot);
        z.nur((o.x0, o.y0, o.x1 - o.x0, o.y1 - o.y0), |z| {
            z.geraet(|g, l| {
                let ort = (g.ox + l.x(ort.0), g.oy + l.y(ort.1));
                let hier = g.clip;
                // (Nach dem Bild einer Karte, die gar nicht hier liegt, nicht
                // einmal fragen: Zeichnet ihr Programm gerade hinein, stünde
                // das ganze Gerät so lange still)
                let trifft = |b: &Bild| {
                    let (x, y, w, h) = b.ziel;
                    !hier.schnitt(Clip { x0: x + ort.0, y0: y + ort.1, x1: x + w + ort.0, y1: y + h + ort.1 }).leer()
                };
                // Eine Karte ohne Bild verdeckt auch keine andere
                let ohne = |b: &Bild| trifft(b) && self.karte_bild(k.slot, b, |_| ()).is_none();
                let da: Vec<Bild>;
                // (was schon steht, deckt alles darunter)
                let ab = steht.map_or(0, |s| s + 1);
                let karten = if k.karten[ab..].iter().any(ohne) {
                    da = k.karten[ab..].iter().filter(|b| !ohne(b)).copied().collect();
                    &da[..]
                } else {
                    &k.karten[ab..]
                };
                for (i, b) in karten.iter().enumerate().filter(|k| trifft(k.1)) {
                    let davor = &karten[i + 1..];
                    match geholt.filter(|t| k.karten[usize::from(t.0.nr)].slot == b.slot) {
                        Some((t, px)) => unterwegs(g, ort, t.vorlage(px), b, davor),
                        None => _ = self.karte_bild(k.slot, b, |q| unterwegs(g, ort, q, b, davor)),
                    }
                }
            });
        });
    }
}

/// Wo die Karte `b` steht (Schirm), soweit sie im Rechteck `o` ihres Fensters
/// liegt.
fn karte_flaeche(b: &Bild, o: Clip) -> Clip {
    let (x, y, w, h) = b.ziel;
    crate::mass::display().clip_logisch(Clip { x0: x, y0: y, x1: x + w, y1: y + h }).verschoben(o.x0, o.y0).schnitt(o)
}

/// Verdeckt die Karte das Rechteck `g` ganz?
fn deckt_ganz(b: &Bild, g: Clip) -> bool {
    [g.y0, g.y1 - 1].iter().all(|&y| b.deckt(y).0 <= g.x0 && b.deckt(y).1 >= g.x1)
}

/// Die Stelle `p` einer Karte kommt von dieser der Vorlage, wenn die Karte
/// `s` (16.16) davon auslässt.
pub fn stelle(p: i32, s: i32) -> usize {
    ((p * s + s / 2) >> 16) as usize
}

/// So viele einzelne Zeilen holt die DMA höchstens auf einmal.
pub const SAMMELN: usize = 64;

/// So breit sind die Zeilen, in denen die DMA `n` Punkte einer Karte ablegt;
/// `mager`: nur die gebrauchten ([`abtasten_block`] mag wenige Breiten).
pub(crate) fn zeilenbreite(n: usize, mager: bool) -> usize {
    if mager && n <= 192 { n.div_ceil(32).max(4) * 32 } else { n.next_multiple_of(8) }
}

/// Was die DMA für ein Rechteck von einer Karte holt ([`Welt::karte_teil`]).
pub(crate) struct Teil {
    nr: usize,
    /// Ecke in der Vorlage ohne Luft, und wie gross die ist
    ab: (usize, usize),
    vorlage: (u16, u16),
    pub grund: Grund,
    /// Punkt für Punkt so gross wie die Karte, und sonst ist dort nichts zu
    /// sehen: Es gehört gleich ins Ziel.
    pub allein: bool,
}

impl Teil {
    pub(crate) fn nr(&self) -> usize {
        self.nr
    }

    pub(crate) fn kurz(&self) -> Kartenteil {
        let k = |v: usize| v as u16;
        let mager = self.grund.mager.is_some();
        Kartenteil { nr: k(self.nr), ab: (k(self.ab.0), k(self.ab.1)), breit: k(zeilenbreite(self.grund.masse.0, mager)), masse: self.vorlage, mager }
    }
}

/// … und wie es dort liegt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kartenteil {
    nr: u16,
    ab: (u16, u16),
    breit: u16,
    /// Grösse der ganzen Vorlage
    masse: (u16, u16),
    mager: bool,
}

impl Kartenteil {
    fn vorlage(self, px: &[u16]) -> Vorlage<'_> {
        let (schritt, ab, masse) = (self.breit.into(), (self.ab.0.into(), self.ab.1.into()), (self.masse.0.into(), self.masse.1.into()));
        if self.mager { Vorlage::Mager { px, schritt, ab, masse } } else { Vorlage::Punkte { px, schritt, ab, masse } }
    }
}

/// Jeden `sx`-ten Punkt (16.16) der Quelle ab `stelle`.
fn abtasten(ziel: &mut [u16], quelle: &[u16], mut stelle: i32, sx: i32) {
    let Some(letzter) = ziel.len().checked_sub(1) else { return };
    assert!(stelle >= 0 && sx >= 0 && ((stelle + letzter as i32 * sx) >> 16) < quelle.len() as i32);
    for p in ziel {
        // SAFETY: Die letzte Stelle liegt noch in der Quelle (oben geprüft)
        *p = unsafe { *quelle.get_unchecked((stelle >> 16) as usize) };
        stelle += sx;
    }
}

/// Dasselbe für `N` Zeilen zugleich, die in der Quelle alle `Q` und im Ziel
/// alle `Z` Punkte stehen: Die Stelle ist überall dieselbe, und die Zeilen
/// liegen so nah, dass sie im Befehl stehen kann.
fn abtasten_block<const N: usize, const Z: usize, const Q: usize>(ziel: &mut [u16], quelle: &[u16], n: usize, mut stelle: i32, sx: i32) {
    let Some(letzter) = n.checked_sub(1) else { return };
    assert!(stelle >= 0 && sx >= 0 && ((stelle + letzter as i32 * sx) >> 16) as usize + (N - 1) * Q < quelle.len());
    assert!(n + (N - 1) * Z <= ziel.len());
    for i in 0..n {
        // SAFETY: Die letzte Stelle der letzten Zeile liegt in Quelle und
        // Ziel (oben geprüft)
        unsafe {
            let q = quelle.as_ptr().add((stelle >> 16) as usize);
            let z = ziel.as_mut_ptr().add(i);
            let w: [u16; N] = core::array::from_fn(|k| q.add(k * Q).read());
            w.iter().enumerate().for_each(|(k, w)| z.add(k * Z).write(*w));
        }
        stelle += sx;
    }
}

/// So viele Zeilen nimmt [`abtasten_block`] zusammen.
const BLOCK: usize = 8;

type Block = fn(&mut [u16], &[u16], usize, i32, i32);

/// [`abtasten_block`] für die Zeilenlängen der Boards (Ziel, Quelle).
fn blockweise(z: usize, q: usize) -> Option<Block> {
    Some(match (z, q) {
        (64, 128) => abtasten_block::<BLOCK, 64, 128>,
        (64, 160) => abtasten_block::<BLOCK, 64, 160>,
        (64, 192) => abtasten_block::<BLOCK, 64, 192>,
        (80, 128) => abtasten_block::<BLOCK, 80, 128>,
        (80, 160) => abtasten_block::<BLOCK, 80, 160>,
        (80, 192) => abtasten_block::<BLOCK, 80, 192>,
        _ => return None,
    })
}

/// Eine Zeile der runden Ecken von `b`, `dy` Zeilen vom Rand: die Punkte in
/// `bereich` einzeln. `ziel` beginnt bei `ab`, `punkt` liefert die Karte.
fn ecken(ziel: &mut [u16], ab: i32, b: &Bild, (r, dy): (i32, i32), bereich: core::ops::Range<i32>, punkt: impl Fn(i32) -> u16) {
    let (x, _, w, _) = b.ziel;
    let (leer, voll) = eckensaum(dy, r);
    for px in bereich {
        let dx = (px - x).min(x + w - 1 - px);
        if dx >= leer {
            let rund = if dx >= voll { 32 } else { eckendeckung(dx, dy, r) };
            let p = &mut ziel[(px - ab) as usize];
            *p = mischen565(*p, punkt(px), b.deckung * rund / 32);
        }
    }
}

/// `v` mit Platz für `n` Punkte, die in ihrer Achtergruppe liegen wie `ziel`
/// in seiner: Nur dann mischt [`mischen_zeile_genau`] sie am Stück.
fn daneben<'a>(v: &'a mut Vec<u16>, ziel: &[u16], n: usize) -> &'a mut [u16] {
    if v.len() < n + 8 {
        v.resize(n + 8, 0);
    }
    let ab = (ziel.as_ptr() as usize).wrapping_sub(v.as_ptr() as usize) % 16 / 2;
    &mut v[ab..ab + n]
}

/// Eine Karte, wo keine von `davor` sie deckt. Gerätepunkte; `ort` = wo die
/// Karten im Puffer beginnen. Gezeichnet wird nur, was `g.clip` zeigt.
fn unterwegs(g: &mut Zeichner<'_>, ort: (i32, i32), q: Vorlage<'_>, b: &Bild, davor: &[Bild]) {
    let (x, y0, w, h) = b.ziel;
    let (qw, qh) = q.masse();
    if qw < 1 || qh < 1 || w < 1 || h < 1 || b.deckung == 0 {
        return;
    }
    let hier = g.clip.verschoben(-ort.0, -ort.1).schnitt(Clip { x0: x, y0, x1: x + w, y1: y0 + h });
    let (sx, sy) = ((qw << 16) / w, (qh << 16) / h);
    let (breit, r) = (g.p.w, b.r.min(w / 2).min(h / 2));
    // Punkt für Punkt vorgerechnet?
    let vor = b.deckung < 32;
    let (mut platz, mut gerechnet, mut entpackt) = (Vec::new(), Vec::new(), Vec::new());
    let block = if let Vorlage::Mager { schritt, .. } = q { blockweise(breit, schritt) } else { None };
    let mut naechste = hier.y0;
    while naechste < hier.y1 {
        let y = naechste;
        let bis = gleich_bis(davor, b, y).min(hier.y1);
        let (von, ende) = b.mitte(y);
        // Stück von `a` bis `e`: seine Mitte (überall gleich deckend)
        let mitte = |a: i32, e: i32| (a.max(von).min(e), e.min(ende).max(a));
        // Mehrere Zeilen, in denen dieselben Stücke der Karte stehen?
        if let (Vorlage::Mager { px, schritt, ab, .. }, Some(block)) = (q, block)
            && y + BLOCK as i32 <= bis
        {
            naechste = y + BLOCK as i32;
            let quelle = &px[((y - y0) as usize - ab.1) * schritt..];
            let stelle = |p: i32| (p - x) * sx + sx / 2 - ((ab.0 as i32) << 16);
            frei(davor, y, hier.x0, hier.x1, &mut |a, e| {
                let (ma, me) = mitte(a, e);
                if ma < me {
                    let n = (me - ma) as usize;
                    let ziel = &mut g.p.px[(y + ort.1) as usize * breit + (ma + ort.0) as usize..];
                    if vor {
                        let platz = daneben(&mut gerechnet, ziel, (BLOCK - 1) * breit + n);
                        block(platz, quelle, n, stelle(ma), sx);
                        ziel.chunks_mut(breit).zip(platz.chunks(breit)).take(BLOCK).for_each(|(z, p)| mischen_zeile_genau(&mut z[..n], &p[..n], b.deckung));
                    } else {
                        block(ziel, quelle, n, stelle(ma), sx);
                    }
                }
                if me - ma == e - a {
                    return;
                }
                for (y, reihe) in (y..naechste).zip(quelle.chunks(schritt)) {
                    let ziel = &mut g.p.px[(y + ort.1) as usize * breit..][..breit];
                    let dy = (y - y0).min(y0 + h - 1 - y);
                    let punkt = |p: i32| reihe[(stelle(p) >> 16) as usize];
                    ecken(ziel, -ort.0, b, (r, dy), a..ma.min(me), punkt);
                    ecken(ziel, -ort.0, b, (r, dy), me.max(ma)..e, punkt);
                }
            });
            continue;
        }
        naechste = bis;
        // Nur holen, was zu sehen ist
        let (mut ab, mut bis) = (i32::MAX, i32::MIN);
        frei(davor, y, hier.x0, hier.x1, &mut |a, e| (ab, bis) = (ab.min(a), bis.max(e)));
        if ab >= bis {
            continue;
        }
        let stelle = |px: i32| (px - x) * sx + sx / 2;
        let (qa, qe) = (stelle(ab) >> 16, (stelle(bis - 1) >> 16) + 1);
        // Aus einem gepackten Fenster gleich nur, was zu sehen ist
        let gepackt = if let Vorlage::Fenster(Quelle::Gepackt(g), luft, _) = q { Some((g, luft)) } else { None };
        let mut davor_y = None;
        // (dann steht jeder Punkt der Karte einmal da)
        let eins = vor || gepackt.is_some() || sx == 1 << 16;
        let an = |px: i32| if eins { px - ab } else { (stelle(px) >> 16) - qa } as usize;
        for y in y..naechste {
            let zeile = q.hoehe(y - y0, sy);
            let ziel = &mut g.p.px[(y + ort.1) as usize * breit..][..breit];
            let mut quelle: &[u16];
            if let Some((g, luft)) = gepackt {
                let da = daneben(&mut entpackt, &ziel[(ab + ort.0) as usize..], (bis - ab) as usize);
                // (liegt jede Zeile gleich, steht sie bei `daneben` an derselben Stelle)
                if breit % 8 != 0 || davor_y.replace(zeile).is_none_or(|v| !g.dieselbe_zeile((v + luft, zeile + luft), (qa as usize + luft, qe as usize + luft))) {
                    g.zeile_abtasten(zeile + luft, stelle(ab) as usize + (luft << 16), sx as usize, da);
                }
                quelle = da;
            } else {
                quelle = q.zeile(zeile, qa as usize, (qe - qa) as usize, &mut platz);
            }
            if vor && gepackt.is_none() {
                let da = daneben(&mut gerechnet, &ziel[(ab + ort.0) as usize..], (bis - ab) as usize);
                abtasten(da, quelle, stelle(ab) - (qa << 16), sx);
                quelle = da;
            }
            let dy = (y - y0).min(y0 + h - 1 - y);
            frei(davor, y, hier.x0, hier.x1, &mut |a, e| {
                let (ma, me) = mitte(a, e);
                if ma < me {
                    let mitte = &mut ziel[(ma + ort.0) as usize..(me + ort.0) as usize];
                    if vor {
                        mischen_zeile_genau(mitte, &quelle[(ma - ab) as usize..(me - ab) as usize], b.deckung);
                    } else if eins {
                        mitte.copy_from_slice(&quelle[(ma - ab) as usize..(me - ab) as usize]);
                    } else {
                        abtasten(mitte, quelle, stelle(ma) - (qa << 16), sx);
                    }
                }
                ecken(ziel, -ort.0, b, (r, dy), a..ma.min(me), |px| quelle[an(px)]);
                ecken(ziel, -ort.0, b, (r, dy), me.max(ma)..e, |px| quelle[an(px)]);
            });
        }
    }
}

/// Zeichnen wie [`crate::sys::malen`], dazu die Bilder der anderen Fenster.
#[track_caller]
pub fn malen<R>(f: impl FnOnce(&mut Zeichner<'_>, &Fenstermaler) -> R) -> Option<R> {
    let ort = core::panic::Location::caller();
    crate::pinsel::weg();
    let t0 = crate::zeit::echte_nanos();
    crate::ablegen::eigenes_holen(false);
    let r = crate::prozess::kern_abschnitt(|| {
        let (eigen, maler) = crate::sys::mit_eigenem(|w, s| {
            let schirm = w.w;
            let andere = w.slots.iter().enumerate().filter(|&(i, _)| i != s);
            let bilder = andere.filter_map(|(i, f)| f.as_ref()?.fenster.as_ref().map(|f| (i, f.buf.clone(), f.gepackt.clone(), f.umriss(schirm).luft))).collect();
            let klein = if w.kartenbilder.0 == s { w.kartenbilder.1.clone() } else { Vec::new() };
            Some((w.slots[s].as_ref()?.fenster.as_ref()?.buf.clone(), Fenstermaler { bilder, klein }))
        })?;
        // (Welt frei; niemand sonst hält zwei Bilder zugleich)
        let (r, beruehrt) = {
            let mut p = eigen.lock().unwrap_or_else(|e| e.into_inner());
            let mut z = Zeichner::neu(&mut p);
            (f(&mut z, &maler), z.beruehrt)
        };
        crate::sys::mit_eigenem(|w, s| {
            if w.noch_unsichtbar(s) || w.einblenden_laeuft(s) {
                w.markiere_fenster(s);
            } else {
                let o = w.fenster_rechteck(s);
                w.markiere(beruehrt.verschoben(o.x0, o.y0).schnitt(o));
            }
            w.rahmen_nachholen(s);
            // Wurde eines der anderen inzwischen aktiv, kam sein Rahmen nicht
            // an das gesperrte Bild; sein Programm zeichnet vielleicht nie
            (0..w.slots.len()).for_each(|i| _ = w.rahmen_nachholen(i));
            Some(())
        });
        Some(r)
    });
    if crate::fenster::MESSEN.load(core::sync::atomic::Ordering::Relaxed) {
        crate::sys::profil_merken(ort, t0, crate::zeit::echte_nanos(), crate::zeit::echte_nanos() - t0);
    }
    r
}

/// Sichtbare Lage des Fensters in `slot` auf dem Bildschirm.
pub fn lage(slot: usize) -> Option<Lage> {
    crate::prozess::kern_abschnitt(|| {
        crate::fenster::mit_welt(|w| {
            let f = w.slots.get(slot)?.as_ref()?.fenster.as_ref()?;
            let l = f.umriss(w.w).luft;
            Some((f.x + l, f.y + l, f.w - 2 * l, f.h - 2 * l))
        })
    })
}

/// Deckt ein Fenster davor das in `slot` weitgehend zu? (Dann sieht niemand,
/// woher seine Karte kommt.)
pub fn verdeckt(slot: usize) -> bool {
    crate::prozess::kern_abschnitt(|| {
        crate::fenster::mit_welt(|w| {
            let r = w.fenster_rechteck(slot);
            let davor = w.stapel.iter().rev().take_while(|&&s| s != slot).filter(|&&s| w.ebene_von(s) == 0);
            davor.map(|&s| w.fenster_rechteck(s).schnitt(r)).any(|c| c.flaeche() * 10 >= r.flaeche() * 6 && !c.leer())
        })
    })
}

fn verkleinert(z: &mut Zeichner<'_>, q: Vorlage<'_>, b: Bild) {
    if !z.p.mass.eins() {
        let (x, y, w, h) = b.ziel;
        return z.geraet(|g, l| verkleinert(g, q, Bild { ziel: l.kasten(x, y, w, h), r: l.l(b.r), ..b }));
    }
    z.streifen(b.ziel, 12_000, &|z| verkleinert_hier(z, q, b));
}

fn verkleinert_hier(z: &mut Zeichner<'_>, q: Vorlage<'_>, b: Bild) {
    let (x, y, w, h) = b.ziel;
    let (qw, qh) = q.masse();
    let s = z.sichtbar(x, y, w, h);
    if s.leer() || qw < 1 || qh < 1 || b.deckung == 0 {
        return;
    }
    z.beruehrt = z.beruehrt.vereinigung(s);
    let (x0, y0) = (x + z.ox, y + z.oy);
    let r = b.r.min(w / 2).min(h / 2);
    let n = if b.glatt { proben_je_punkt((qw << 16) / w) } else { 1 };
    let mut platz = [const { Vec::new() }; 4];
    let mut gerechnet = vec![0u16; (s.x1 - s.x0) as usize];
    for yy in s.y0..s.y1 {
        let v = yy - y0;
        let ziel = &mut z.p.px[yy as usize * z.p.w + s.x0 as usize..][..(s.x1 - s.x0) as usize];
        let dy = v.min(h - 1 - v);
        gemittelt(q, (w, h), v, s.x0 - x0, n, &mut platz, &mut gerechnet);
        if b.deckung >= 32 && dy >= r {
            ziel.copy_from_slice(&gerechnet);
            continue;
        }
        for (i, (p, &farbe)) in ziel.iter_mut().zip(&gerechnet).enumerate() {
            let u = s.x0 + i as i32 - x0;
            let dx = u.min(w - 1 - u);
            let a = if dx < r && dy < r { b.deckung * eckendeckung(dx, dy, r) / 32 } else { b.deckung };
            *p = if a >= 32 { farbe } else { mischen565(*p, farbe, a) };
        }
    }
}

/// Eine Zeile ab `ab`: je Punkt `N` × `N` Proben im Abstand von `sx` (beide
/// 16.16 in der Quelle), gemittelt. Die drei Farben zählen zusammen in einer Zahl.
fn proben<const N: usize>(zeilen: &[&[u16]; 4], ab: i32, sx: i32, aus: &mut [u16]) {
    let zeilen: [&[u16]; N] = core::array::from_fn(|j| zeilen[j]);
    let mut stellen: [i32; N] = core::array::from_fn(|k| ab + sx * (2 * k as i32 + 1) / (2 * N as i32));
    let teiler = (N * N) as u32;
    let m = |v: u32| (v + teiler / 2) / teiler;
    for p in aus {
        let mut summe = 0;
        for stelle in &mut stellen {
            for zeile in &zeilen {
                let c = u32::from(zeile[(*stelle >> 16) as usize]);
                // Grün | Rot | Blau, dazwischen Platz für 16 Proben
                summe += (c | c << 16) & 0x07E0_F81F;
            }
            *stelle += sx;
        }
        *p = (m(summe >> 11 & 0x3FF) << 11 | m(summe >> 21) << 5 | m(summe & 0x7FF)) as u16;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grafik::Puffer;

    #[test]
    fn verkleinert_mittelt_und_schneidet() {
        // links rot, rechts blau, mit 2 Punkten Luft ringsum
        let mut q = Puffer::neu(44, 24, 0x00FF00);
        for (i, p) in q.px.iter_mut().enumerate() {
            let (x, y) = (i % 44, i / 44);
            if (2..42).contains(&x) && (2..22).contains(&y) {
                *p = if x < 22 { 0xF800 } else { 0x001F };
            }
        }
        for glatt in [false, true] {
            let mut p = Puffer::neu(30, 20, 0);
            let bild = Bild { slot: 0, ziel: (5, 5, 10, 5), r: 0, deckung: 32, glatt };
            verkleinert(&mut Zeichner::neu(&mut p), Vorlage::fenster(Quelle::Bild(&q), 2), bild);
            let zeile: Vec<u16> = p.px[7 * 30..8 * 30].to_vec();
            assert_eq!(&zeile[4..16], &[0, 0xF800, 0xF800, 0xF800, 0xF800, 0xF800, 0x1F, 0x1F, 0x1F, 0x1F, 0x1F, 0], "glatt {glatt}");
            assert!(p.px[4 * 30..5 * 30].iter().all(|&c| c == 0) && p.px[10 * 30..11 * 30].iter().all(|&c| c == 0));
            // halb ausserhalb: kein Zugriff daneben
            verkleinert(&mut Zeichner::neu(&mut p), Vorlage::fenster(Quelle::Bild(&q), 2), Bild { ziel: (-7, 14, 20, 12), r: 4, ..bild });
        }
    }

    /// Kachel für Kachel steht dasselbe da, wie wenn erst der Grund und dann
    /// alle Fenster von hinten nach vorn gezeichnet würden – auch wo sie sich
    /// decken, durchscheinen oder über den Rand ragen, und auch aus einem
    /// abgelegten Bild.
    /// Acht Zeilen zugleich, aus den Zeilen, die die DMA geholt hat: dasselbe
    /// wie Zeile für Zeile, auch an Ecken und unter anderen Karten.
    #[test]
    fn mager_wie_alles_neu() {
        let mut z = 11u32;
        let mut zufall = |n: i32| {
            z = z.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (z >> 16) as i32 % n
        };
        let (gb, gh) = (190usize, 150usize);
        let grund: Vec<u16> = (0..gb * gh).map(|_| zufall(0x1_0000) as u16).collect();
        let quellen: Vec<Puffer> = (0..3)
            .map(|i| {
                let mut p = Puffer::neu(260 + 40 * i, 330, 0);
                p.px.iter_mut().for_each(|p| *p = zufall(0x1_0000) as u16);
                p
            })
            .collect();
        let mut bloecke = 0;
        for _ in 0..200 {
            let anzahl = 1 + zufall(3) as usize;
            let karten: Vec<Bild> = (0..anzahl)
                .map(|slot| Bild { slot, ziel: (zufall(150) - 40, zufall(110) - 40, 60 + zufall(150), 40 + zufall(130)), r: zufall(24), deckung: if zufall(3) == 0 { zufall(33) as u32 } else { 32 }, glatt: false })
                .collect();
            let genau = karten.iter().all(|b| b.deckung == 32);
            let nah = |a: u16, b: u16| [(11, 31), (5, 63), (0, 31)].iter().all(|&(um, n)| (a >> um & n).abs_diff(b >> um & n) <= if genau { 0 } else { 3 });
            let mut soll = Puffer::neu(gb, gh, 0);
            soll.px.copy_from_slice(&grund);
            karten.iter().for_each(|b| verkleinert(&mut Zeichner::neu(&mut soll), Vorlage::fenster(Quelle::Bild(&quellen[b.slot]), 0), *b));
            for (kb, (kx, ky)) in [64usize, 80].into_iter().flat_map(|kb| (0..gh.div_ceil(64)).flat_map(move |j| (0..gb.div_ceil(kb)).map(move |i| (kb, (i * kb, j * 64))))) {
                let mut kachel = Puffer::neu(kb, 64, 0);
                let innen = |x: usize, y: usize| (kx + x < gb && ky + y < gh).then_some((ky + y) * gb + kx + x);
                (0..kb * 64).for_each(|i| kachel.px[i] = innen(i % kb, i / kb).map_or(0, |i| grund[i]));
                let mut z = Zeichner::neu(&mut kachel);
                z.clip = Clip { x0: 0, y0: 0, x1: (gb - kx).min(kb) as i32, y1: (gh - ky).min(64) as i32 };
                for (i, b) in karten.iter().enumerate() {
                    let (x, y, w, h) = b.ziel;
                    let hier = z.clip.verschoben(kx as i32, ky as i32).schnitt(Clip { x0: x, y0: y, x1: x + w, y1: y + h });
                    if hier.leer() {
                        continue;
                    }
                    let q = &quellen[b.slot];
                    let (sx, sy) = (((q.w as i32) << 16) / w, ((q.h as i32) << 16) / h);
                    let (x0, x1) = (stelle(hier.x0 - x, sx), stelle(hier.x1 - 1 - x, sx) + 1);
                    let schritt = zeilenbreite(x1 - x0, true);
                    let px: Vec<u16> = (hier.y0 - y..hier.y1 - y)
                        .flat_map(|v| {
                            let zeile = &q.px[stelle(v, sy) * q.w..][..q.w];
                            (x0..x0 + schritt).map(|x| if x < x1 { zeile[x] } else { 0xF81F })
                        })
                        .collect();
                    bloecke += usize::from(blockweise(kb, schritt).is_some());
                    let v = Vorlage::Mager { px: &px, schritt, ab: (x0, (hier.y0 - y) as usize), masse: (q.w as i32, q.h as i32) };
                    unterwegs(&mut z, (-(kx as i32), -(ky as i32)), v, b, &karten[i + 1..]);
                }
                for i in 0..kb * 64 {
                    if let Some(s) = innen(i % kb, i / kb) {
                        assert!(nah(kachel.px[i], soll.px[s]), "{:04x} statt {:04x}, Kachel {kx},{ky} ({kb}) Punkt {i}: {karten:?}", kachel.px[i], soll.px[s]);
                    }
                }
            }
        }
        assert!(bloecke > 1000, "nur {bloecke} Kacheln mit Blöcken");
    }

    #[test]
    fn unterwegs_wie_alles_neu() {
        let mut z = 7u32;
        let mut zufall = |n: i32| {
            z = z.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (z >> 16) as i32 % n
        };
        // (oben Rauschen, unten Flächen: gepackt sehen sie ganz anders aus)
        let mut bild = |w: usize, h: usize| {
            let mut p = Puffer::neu(w, h, 0);
            p.px.iter_mut().enumerate().for_each(|(i, p)| *p = if i < w * h / 2 { zufall(0x1_0000) as u16 } else { (i % w / 9 * 0x0841 + i / w / 7) as u16 });
            p
        };
        let grund = bild(120, 90);
        let quellen = [bild(100, 70), bild(64, 40), bild(130, 90), bild(30, 30)];
        let gepackt = Gepackt::neu(&quellen[1], None, true, usize::MAX).expect("gepackt");
        let quelle = |slot: usize| Vorlage::fenster(if slot == 1 { Quelle::Gepackt(&gepackt) } else { Quelle::Bild(&quellen[slot]) }, slot as i32 % 3);
        for _ in 0..300 {
            let anzahl = 1 + zufall(4) as usize;
            let karten: Vec<Bild> = (0..anzahl)
                .map(|slot| {
                    let w = 1 + zufall(110);
                    Bild { slot, ziel: (zufall(120) - 20, zufall(90) - 20, w, 1 + zufall(80)), r: zufall(14), deckung: if zufall(3) == 0 { zufall(33) as u32 } else { 32 }, glatt: false }
                })
                .collect();
            // (Halb durchsichtig rechnet es ganze Zeilen und rundet anders)
            let genau = karten.iter().all(|b| b.deckung == 32);
            let nah = |a: u16, b: u16| [(11, 31), (5, 63), (0, 31)].iter().all(|&(um, n)| (a >> um & n).abs_diff(b >> um & n) <= if genau { 0 } else { 3 });
            let mut soll = Puffer::neu(120, 90, 0);
            soll.px.copy_from_slice(&grund.px);
            karten.iter().for_each(|b| verkleinert(&mut Zeichner::neu(&mut soll), quelle(b.slot), *b));
            for (kx, ky) in (0..90 / 32 + 1).flat_map(|j| (0..120 / 16 + 1).map(move |i| (i * 16, j * 32))) {
                let mut kachel = Puffer::neu(16, 32, 0);
                let innen = |x: usize, y: usize| (kx + x < 120 && ky + y < 90).then_some((ky + y) * 120 + kx + x);
                (0..16 * 32).for_each(|i| kachel.px[i] = innen(i % 16, i / 16).map_or(0, |i| grund.px[i]));
                let mut z = Zeichner::neu(&mut kachel);
                z.clip = Clip { x0: 0, y0: 0, x1: (120 - kx as i32).min(16), y1: (90 - ky as i32).min(32) };
                for (i, b) in karten.iter().enumerate() {
                    unterwegs(&mut z, (-(kx as i32), -(ky as i32)), quelle(b.slot), b, &karten[i + 1..]);
                }
                for i in 0..16 * 32 {
                    if let Some(s) = innen(i % 16, i / 16) {
                        assert!(nah(kachel.px[i], soll.px[s]), "{:04x} statt {:04x}, Kachel {kx},{ky} Punkt {i}: {karten:?}", kachel.px[i], soll.px[s]);
                    }
                }
            }
        }
    }
}
