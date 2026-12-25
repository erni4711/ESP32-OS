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

use crate::fenster::{self, Bild, Knopf, Welt};
use crate::grafik::{Clip, Farbwelt, LEER, Zeichner};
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
}

type Weltsperre = MutexGuard<'static, Option<Welt>>;

impl Pinsel {
    /// Für das Fenster in Slot `s`.
    pub fn neu(w: &Welt, s: usize) -> Option<Pinsel> {
        let fz = w.slots[s].as_ref()?;
        let fe = fz.fenster.as_ref()?;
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
        })
    }

    fn gilt(&self) -> bool {
        self.stand == fenster::lage_stand() && crate::zeit::nanos().saturating_sub(self.seit) < SAMMELN_NS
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
        {
            #[cfg(not(target_os = "espidf"))]
            let _malt = crate::fenster::Malt::neu();
            f(&mut z);
        }
        let (neu, rollt) = (z.beruehrt, z.rollt);
        self.merken(neu);
        self.rollt |= rollt;
        // (erst das Bild ist frei, dann geht es zur Welt – sonst Verklemmung)
        g
    }

    /// Gemalte Stelle merken: zu einer, die sie berührt oder an die sie sich
    /// anschliesst, sonst für sich (zwei Ecken sind nicht der ganze Schirm).
    fn merken(&mut self, neu: Clip) {
        if neu.leer() {
            return;
        }
        let passt = |b: &Clip| b.leer() || b.vereinigung(neu).flaeche() <= b.flaeche() + neu.flaeche();
        let i = self.beruehrt.iter().position(passt).unwrap_or(STELLEN - 1);
        self.beruehrt[i] = self.beruehrt[i].vereinigung(neu);
    }

    /// Unsichtbarer Knopf wie bei Funktion 8.
    pub fn knopf(&mut self, ebx: u32, ecx: u32, id: u32, kein_rahmen: bool) {
        let (hoch, tief) = (|v: u32| (v >> 16) as i16 as i32, |v: u32| v as u16 as i16 as i32);
        let (x, y, w, h) = (hoch(ebx) + self.ursprung.0, hoch(ecx) + self.ursprung.1, tief(ebx) + 1, tief(ecx) + 1);
        if w > 0 && h > 0 {
            crate::kern_abschnitt(|| self.knoepfe.push(Knopf { id, x, y, w, h, kein_rahmen, system: false }));
        }
    }

    /// Der Welt melden, was seit dem letzten Mal dazukam.
    pub fn melden(&mut self, w: &mut Welt, s: usize) {
        let Some(fz) = w.slots[s].as_mut() else { return };
        if core::mem::take(&mut self.rollt) {
            fz.rollt = (true, true);
        }
        let Some(fe) = fz.fenster.as_mut() else { return };
        let b = core::mem::replace(&mut self.beruehrt, [LEER; STELLEN]);
        fe.malbereich = self.malbereich;
        fe.grund_frisch &= b[0].leer();
        self.knoepfe.drain(..).for_each(|k| fe.knopf_eintragen(k));
        let (x, y, sichtbar) = (fe.x, fe.y, !fe.minimiert);
        if sichtbar && !w.noch_unsichtbar(s) {
            b.iter().filter(|b| !b.leer()).for_each(|b| w.markiere(b.verschoben(x, y)));
        }
        w.rahmen_nachholen(s);
    }
}

/// Pinsel des laufenden Fadens, wenn er noch gilt.
fn platz() -> Option<&'static core::cell::RefCell<Option<Pinsel>>> {
    // SAFETY: eigener Kontext; er lebt, solange der Faden läuft, und nur
    // dieser Faden benutzt den Platz.
    unsafe { crate::prozess::faden().as_ref() }.map(|f| &f.pinsel)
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

/// Pinsel weglegen: melden, was er noch hat.
pub(crate) fn weg() {
    // (alles im Kern-Abschnitt: zwangsweise angehalten, bliebe das Bild liegen)
    crate::kern_abschnitt(|| {
        let Some(mut p) = platz().and_then(|l| l.borrow_mut().take()) else { return };
        let Some(tid) = crate::prozess::eigene_tid() else { return };
        fenster::mit_welt(|w| {
            if let Some(s) = w.slot_von(tid) {
                p.melden(w, s);
            }
        });
        drop(p);
    });
}
