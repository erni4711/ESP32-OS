//! ESP32-OS (Z95): Womit ein Programm in sein Fenster zeichnet. Zwischen 12.1
//! und 12.2 bleibt das gleich: Der erste Aufruf holt es unter der Sperre der
//! Fensterwelt, die folgenden nehmen den gemerkten Pinsel und sperren nur noch
//! das eigene Bild. Was sie gemalt haben, und die Knöpfe dazu, meldet er am
//! Ende gesammelt. Vorher ging jeder Aufruf zweimal zur Welt – beim Rollen der
//! Einstellungen 25-mal je Schritt, und jedes Mal war die Anzeige im Weg.
//!
//! Ändert sich, wovon der Pinsel abhängt (Lage, Grösse, Stil …,
//! [`fenster::lage_neu`]), gilt er nicht mehr. Wer wartet, 12.x ruft oder sein
//! Fenster ändert, ruft vorher [`weg`].
//!
//! H6: Beim Rollen zeichnet das Programm mit denselben Aufrufen in einen
//! eigenen kleinen Puffer ([`Pinsel::fuer`]) statt ins Fenster; Knöpfe sammelt
//! er dann nur ([`crate::rollflaeche`]).

use crate::fenster::{self, Bild, Knopf, Welt};
use crate::grafik::{Clip, Farbwelt, LEER, Puffer, Zeichner};
use crate::rollflaeche::Arbeit;
use core::cell::Cell;
use std::sync::MutexGuard;

/// Länger sammelt ein Pinsel nicht: Ein langsames Programm soll zeigen, wie
/// weit es ist ([`fenster::NEUZEICHNEN_HALTEN_NS`]).
const SAMMELN_NS: u64 = 60_000_000;
/// Mehr einzelne Stellen merkt er sich nicht, danach ihre Umrandung.
const STELLEN: usize = 12;

pub(crate) struct Pinsel {
    bild: Bild,
    stand: u32,
    seit: u64,
    grund: Option<u32>,
    welt: Farbwelt,
    schirm: (i32, i32),
    ursprung: (i32, i32),
    clip: Clip,
    /// `sys::malbereich`
    pub malbereich: Option<(i32, i32, i32, i32)>,
    // noch nicht gemeldet:
    beruehrt: [Clip; STELLEN],
    rollt: bool,
    knoepfe: Vec<Knopf>,
    /// zeichnet nicht ins Fenster, sondern dafür
    arbeit: Option<Arbeit>,
}

/// Seit [`crate::sys::fenster`] das Fenster mit seinem Grund gefüllt hat: Wo
/// hat der Faden seither gemalt? Woanders steht der Grund noch
/// ([`crate::sys::grund_steht`]). Je Faden, bis zum Ende dieses Bilds (12.2).
#[derive(Default)]
pub(crate) struct Bemalt {
    gilt: Cell<bool>,
    ursprung: Cell<(i32, i32)>,
    wo: Cell<[Clip; STELLEN]>,
}

/// Der Grund ist frisch (`ja`), oder niemand weiss mehr, was wo steht.
pub(crate) fn grund_gilt(ja: bool) {
    if let Some(b) = bemalt() {
        b.gilt.set(ja);
        b.wo.set([LEER; STELLEN]);
    }
}

/// Hat in `l` (Arbeitsbereich) seither niemand gemalt?
pub(crate) fn grund_steht((x, y, w, h): (i32, i32, i32, i32)) -> bool {
    bemalt().is_some_and(|b| {
        let (ox, oy) = b.ursprung.get();
        let l = Clip { x0: x + ox, y0: y + oy, x1: x + ox + w, y1: y + oy + h };
        b.gilt.get() && b.wo.get().iter().all(|c| c.schnitt(l).leer()) && mit(|p| p.fuer_rollflaeche()) != Some(true)
    })
}

/// Messung ([`fenster::MESSEN`]): so viele (logische) Punkte haben Programme
/// gemalt, jeden so oft, wie er drankam.
pub static GEMALT: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

type Weltsperre = MutexGuard<'static, Option<Welt>>;

/// Die Welt sperren, wenn das Fensterbild des Fadens `tid` frei ist. Hält es
/// jemand (beim Ablegen am Waveshare 23 ms), wird ohne die Welt gewartet:
/// Sonst stünde so lange die ganze Anzeige.
#[track_caller]
pub(crate) fn welt_mit_bild(tid: u32) -> Weltsperre {
    for _ in 0..50 {
        let g = fenster::welt();
        let bild = g.as_ref().and_then(|w| Some(w.slots[w.slot_von(tid)?].as_ref()?.fenster.as_ref()?.buf.clone()));
        let Some(bild) = bild.filter(|b| matches!(b.try_lock(), Err(std::sync::TryLockError::WouldBlock))) else { return g };
        drop(g);
        drop(bild.lock());
    }
    fenster::welt()
}

impl Pinsel {
    /// Für das Fenster in Slot `s`.
    pub fn neu(w: &Welt, s: usize) -> Option<Pinsel> {
        let fz = w.slots[s].as_ref()?;
        let fe = fz.fenster.as_ref().filter(|f| !f.abgelegt())?;
        let (ax, ay, aw, ah) = fe.arbeitsbereich(&w.skin);
        let innen = Clip { x0: ax, y0: ay, x1: ax + aw, y1: ay + ah };
        let mit_skin = matches!(fe.stil, 3 | 4);
        let (ursprung, clip) = if fe.flags & 2 != 0 {
            ((ax, ay), innen)
        } else if mit_skin {
            // S5: Inhalt unter die (höhere) Touch-Titelleiste und nur in
            // den Arbeitsbereich – Titelleiste und Rahmen bleiben ganz
            // (TinyHashView ist breiter als der Bildschirm und zeichnete
            // über den rechten Rand)
            ((0, fe.versatz), innen)
        } else {
            ((0, 0), Clip { x0: 0, y0: 0, x1: fe.w, y1: fe.h })
        };
        Some(Pinsel {
            bild: fe.buf.clone(),
            stand: fenster::lage_stand(),
            seit: crate::zeit::nanos(),
            grund: mit_skin.then_some(fe.arbeit & 0xFF_FFFF),
            welt: fenster::farbwelt(fe.ebene, fz.hell),
            schirm: (fe.x, fe.y),
            ursprung,
            clip,
            malbereich: fe.malbereich,
            beruehrt: [LEER; STELLEN],
            rollt: false,
            knoepfe: Vec::new(),
            arbeit: None,
        })
    }

    /// In den Puffer `p` statt ins Fenster: Seine Ecke liegt auf dem
    /// Bildschirm bei `schirm`, die Zeichenkoordinaten beginnen darin bei
    /// `ursprung`. Mit [`arbeit_nehmen`] kommt er zurück.
    pub fn fuer(p: Puffer, schirm: (i32, i32), ursprung: (i32, i32), clip: Clip, (grund, welt): (Option<u32>, Farbwelt), arbeit: Arbeit) -> Pinsel {
        Pinsel {
            bild: fenster::bild_aus(p),
            stand: 0,
            seit: 0,
            grund,
            welt,
            schirm,
            ursprung,
            clip,
            malbereich: None,
            beruehrt: [LEER; STELLEN],
            rollt: false,
            knoepfe: Vec::new(),
            arbeit: Some(arbeit),
        }
    }

    fn gilt(&self) -> bool {
        self.arbeit.is_some() || self.stand == fenster::lage_stand() && crate::zeit::nanos().saturating_sub(self.seit) < SAMMELN_NS
    }

    /// Zeichnet er ein Stück eines gerollten Inhalts?
    pub fn fuer_rollflaeche(&self) -> bool {
        self.arbeit.is_some()
    }

    /// Hat er gemalt oder ist er beschränkt (`sys::grund_frisch`)?
    pub fn gemalt(&self) -> bool {
        !self.beruehrt[0].leer() || self.malbereich.is_some()
    }

    /// `f` zeichnet in das Bild. `g`: Sperre der Welt, unter der das Bild noch
    /// zu sperren ist (dazwischen käme die Anzeige an ein halbes Bild), und ob
    /// sie danach frei wird; sonst kommt sie zurück.
    pub fn malen(&mut self, g: Option<(Weltsperre, bool)>, f: &mut dyn FnMut(&mut Zeichner<'_>)) -> Option<Weltsperre> {
        let bild = self.bild.clone();
        let mut p = bild.lock().unwrap_or_else(|e| e.into_inner());
        let g = g.and_then(|(g, frei)| (!frei).then_some(g));
        let mut z = Zeichner::neu(&mut p);
        (z.grund, z.welt, z.schirm) = (self.grund, self.welt, self.schirm);
        ((z.ox, z.oy), z.clip) = (self.ursprung, self.clip);
        if let Some((mx, my, mw, mh)) = self.malbereich {
            z.clip = z.clip.schnitt(Clip { x0: z.ox + mx, y0: z.oy + my, x1: z.ox + mx + mw, y1: z.oy + my + mh });
        }
        let bemalt = bemalt().filter(|b| b.gilt.get());
        // (in einem Stück der Rollfläche steht kein Grund)
        bemalt.inspect(|b| b.gilt.set(self.arbeit.is_none()));
        {
            #[cfg(not(target_os = "espidf"))]
            let _malt = crate::fenster::Malt::neu();
            f(&mut z);
        }
        let (neu, rollt) = (z.beruehrt, z.rollt);
        if fenster::MESSEN.load(core::sync::atomic::Ordering::Relaxed) {
            GEMALT.fetch_add(neu.flaeche().max(0) as u32, core::sync::atomic::Ordering::Relaxed);
        }
        merken(&mut self.beruehrt, neu);
        if let Some(b) = bemalt {
            b.gilt.set(true);
            if self.arbeit.is_none() {
                b.ursprung.set(self.ursprung);
                let mut wo = b.wo.get();
                merken(&mut wo, neu);
                b.wo.set(wo);
            }
        }
        self.rollt |= rollt;
        // (erst das Bild ist frei, dann geht es zur Welt – sonst Verklemmung)
        g
    }

    /// Unsichtbarer Knopf wie bei Funktion 8.
    pub fn knopf(&mut self, ebx: u32, ecx: u32, id: u32, kein_rahmen: bool) {
        let (hoch, tief) = (|v: u32| (v >> 16) as i16 as i32, |v: u32| v as u16 as i16 as i32);
        let (x, y, w, h) = (hoch(ebx) + self.ursprung.0, hoch(ecx) + self.ursprung.1, tief(ebx) + 1, tief(ecx) + 1);
        if w > 0 && h > 0 {
            crate::kern_abschnitt(|| self.knoepfe.push(Knopf { id, x, y, w, h, kein_rahmen, system: false }));
        }
    }

    /// Der Welt melden, was seit dem letzten Mal dazukam. true: Der Rahmen
    /// ist noch offen ([`Welt::rahmen_nachholen`]).
    pub fn melden(&mut self, w: &mut Welt, s: usize) -> bool {
        let Some(fz) = w.slots[s].as_mut() else { return false };
        if core::mem::take(&mut self.rollt) {
            fz.rollt = (true, true);
        }
        let teil = fz.neuzeichnen_seit.is_none() || fz.teilweise;
        let Some(fe) = fz.fenster.as_mut() else { return false };
        let b = core::mem::replace(&mut self.beruehrt, [LEER; STELLEN]);
        if teil {
            b.iter().filter(|b| !b.leer()).for_each(|b| fz.stuecke.beruehrt(*b));
        }
        fe.malbereich = self.malbereich;
        fe.grund_frisch &= b[0].leer();
        self.knoepfe.drain(..).for_each(|k| fe.knopf_eintragen(k));
        let (x, y, sichtbar) = (fe.x, fe.y, !fe.minimiert);
        w.rolle_beruehrt(s, &b);
        if b.iter().any(|b| !b.leer()) {
            w.blatt_beruehrt(s);
            if let Some(fz) = w.slots[s].as_mut() {
                fz.rad_umsonst = 0;
            }
        }
        if sichtbar && w.noch_unsichtbar(s) {
            b.iter().filter(|b| !b.leer()).for_each(|b| w.abgang_auch(s, *b));
        } else if sichtbar {
            // (solange es erscheint, steht es noch etwas tiefer)
            let tiefer = if w.einblenden_laeuft(s) { fenster::EINBLENDEN_WEG } else { 0 };
            b.iter().filter(|b| !b.leer()).for_each(|b| w.markiere(Clip { y1: b.y1 + tiefer, ..*b }.verschoben(x, y)));
        }
        w.rahmen_nachholen(s)
    }
}

/// Gemalte Stelle merken: zu einer, die sie berührt oder an die sie sich
/// anschliesst, sonst für sich (zwei Ecken sind nicht der ganze Schirm).
fn merken(stellen: &mut [Clip; STELLEN], neu: Clip) {
    if neu.leer() {
        return;
    }
    let passt = |b: &Clip| b.leer() || b.vereinigung(neu).flaeche() <= b.flaeche() + neu.flaeche();
    let i = stellen.iter().position(passt).unwrap_or(STELLEN - 1);
    stellen[i] = stellen[i].vereinigung(neu);
}

/// Pinsel des laufenden Fadens, wenn er noch gilt.
fn platz() -> Option<&'static core::cell::RefCell<Option<Pinsel>>> {
    // SAFETY: eigener Kontext; er lebt, solange der Faden läuft, und nur
    // dieser Faden benutzt den Platz.
    unsafe { crate::prozess::faden().as_ref() }.map(|f| &f.pinsel)
}

fn bemalt() -> Option<&'static Bemalt> {
    // SAFETY: wie in [`platz`].
    unsafe { crate::prozess::faden().as_ref() }.map(|f| &f.bemalt)
}

/// Geltenden Pinsel herausnehmen (mit [`zurueck`] wieder ablegen).
pub(crate) fn nehmen() -> Option<Pinsel> {
    let mut p = platz()?.borrow_mut();
    if p.as_ref()?.gilt() { p.take() } else { None }
}

pub(crate) fn zurueck(p: Pinsel) {
    if let Some(l) = platz() {
        *l.borrow_mut() = Some(p);
    }
}

/// `f` mit dem geltenden Pinsel; None ohne.
pub(crate) fn mit<R>(f: impl FnOnce(&mut Pinsel) -> R) -> Option<R> {
    platz()?.borrow_mut().as_mut().filter(|p| p.gilt()).map(f)
}

/// H6: Das Stück, an dem das Programm eben gezeichnet hat, mit den Knöpfen
/// darin (Koordinaten des Puffers).
pub(crate) fn arbeit_nehmen() -> Option<(Arbeit, Puffer, Vec<Knopf>)> {
    let p = platz()?.borrow_mut().take_if(|p| p.arbeit.is_some())?;
    let bild = std::sync::Arc::try_unwrap(p.bild).ok()?;
    Some((p.arbeit?, bild.into_inner().unwrap_or_else(|e| e.into_inner()), p.knoepfe))
}

/// Pinsel weglegen: melden, was er noch hat. (Ein Stück der Rollfläche bleibt:
/// Fertig ist es erst mit dem nächsten [`crate::rollflaeche::auftrag`].)
pub(crate) fn weg() {
    // (alles im Kern-Abschnitt: zwangsweise angehalten, bliebe das Bild liegen)
    crate::kern_abschnitt(|| {
        let Some(mut p) = platz().and_then(|l| l.borrow_mut().take_if(|p| p.arbeit.is_none())) else { return };
        let Some(tid) = crate::prozess::eigene_tid() else { return };
        let rahmen = fenster::mit_welt(|w| w.slot_von(tid).filter(|&s| p.melden(w, s)));
        drop(p);
        if let Some(s) = rahmen {
            fenster::rahmen_nachziehen(s);
        }
    });
}
