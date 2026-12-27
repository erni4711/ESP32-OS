//! Leeres Fenster auf Vorrat. Nach einem Tipp zeichnen die meisten Programme
//! ihr Fenster ganz neu, und dafür füllt Funktion 0 es zuerst mit Glas, Rahmen
//! und Titel: am Waveshare gut 60 ms, oft mehr als der Inhalt danach braucht.
//! Das alles steht schon fest, wenn der Finger aufsetzt, und bis er loslässt,
//! vergehen rund 100 ms, in denen das Programm nichts zu tun hat. So lange
//! füllt sein Faden ein zweites Bild; Funktion 0 tauscht es nur noch ein
//! ([`crate::abgang`]).
//!
//! * Lässt der Finger früher los, hört es nach dem Streifen auf, an dem es
//!   gerade ist, und Funktion 0 füllt den Rest.
//! * Wischt er, oder kam danach kein neues Fenster, ist der Platz gleich
//!   wieder frei. Ein Programm, das nach dem Tippen nur Teile neu zeichnet,
//!   bekommt nach dem dritten vergeblichen Mal keinen Vorrat mehr.
//! * Es gibt höchstens einen, und nur mit genug freiem Speicher.
//!
//! Dasselbe gilt, wenn der Finger auf dem Symbol eines Programms liegt: Fast
//! alle öffnen ein Fenster über die ganze Arbeitsfläche ([`voll`]), und dessen
//! Bild füllt der Faden des Desktops oder des Startmenüs.

use crate::fenster::{self, Fenster, Skin, Umriss};
use crate::grafik::Puffer;
use crate::prozess::{eigene_tid, kern_abschnitt};
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::Mutex;

/// Wovon das leere Fenster abhängt.
#[derive(Clone, PartialEq)]
struct Aussehen {
    lage: (i32, i32, i32, i32),
    art: (u32, u32, u32, u32),
    grund: crate::thema::Grundart,
    rand: (i32, i32, i32, i32),
    zugehoerig: bool,
    umriss: Umriss,
    aktiv: bool,
    titel_farbe: u32,
    kopfhoehe: i32,
    /// Design, Akzent, Klarheit, Hintergrund
    farben: usize,
    glas: Option<crate::glas::Material>,
    hintergrund: u32,
}

impl Aussehen {
    fn von(f: &Fenster, skin: &Skin, aktiv: bool, titel_farbe: u32) -> Aussehen {
        let farben = crate::thema::farben();
        // (auf Glas zählen weder die eigene Farbe noch, wo der Inhalt beginnt)
        let farbe = f.grund == crate::thema::Grundart::Farbe;
        Aussehen {
            lage: (f.x, f.y, f.w, f.h),
            art: (f.stil, f.flags, if farbe { f.arbeit } else { 0 }, if farbe { f.kopf } else { 0 }),
            grund: f.grund,
            rand: if farbe { f.innenrand } else { (0, 0, 0, 0) },
            zugehoerig: f.zugehoerig,
            umriss: f.umriss_rahmen,
            aktiv,
            titel_farbe,
            kopfhoehe: skin.hoehe,
            farben: core::ptr::from_ref(farben) as usize,
            glas: crate::thema::klarheit(&farben.fenster),
            hintergrund: crate::glas::DESKTOP_STAND.load(Relaxed),
        }
    }
}

/// Was von einem leeren Fenster schon gezeichnet ist: gilt nur für genau
/// dieses Aussehen, der Titel lässt sich austauschen.
pub(crate) struct Fertig {
    aussehen: Aussehen,
    titel: String,
    /// so viele Zeilen des Inneren (Rahmen und Kopf kommen zuerst)
    zeilen: i32,
    /// Danach: die Kopie, die zu sehen ist, während das Programm malt
    /// ([`crate::startbild`])
    leer: Option<Puffer>,
}

struct Vorrat {
    tid: u32,
    /// für das Fenster eines Programms, das gleich startet
    neu: bool,
    bild: Puffer,
    fertig: Fertig,
}

static VORRAT: Mutex<Option<Vorrat>> = Mutex::new(None);
/// So viele leere Fenster kamen bisher vom Vorrat, ganz oder zum Teil
/// (Messung).
pub static GENUTZT: AtomicU32 = AtomicU32::new(0);
/// Faden, dem [`VORRAT`] gehört (0 = keiner da). Gesetzt wird er nur unter
/// dessen Sperre: Sonst läge einer da, den [`weg`] nicht findet.
static DA: AtomicU32 = AtomicU32::new(0);
/// Faden, der einen anlegen soll, und bis wann er noch zu brauchen ist (ms,
/// wird vom Finger verlängert).
static BITTE: AtomicU32 = AtomicU32::new(0);
static BIS: AtomicU32 = AtomicU32::new(0);
static FINGER: AtomicBool = AtomicBool::new(false);
/// So lange nach dem Loslassen gilt es (ms).
static HALTBAR: AtomicU32 = AtomicU32::new(HALTBAR_MS);

/// So lange nach dem Loslassen kann das Programm noch neu zeichnen.
const HALTBAR_MS: u32 = 400;
/// So lange darf eines brauchen, das erst startet (es liest vielleicht noch).
const START_MS: u32 = 1200;
/// Zeilen auf einmal, zwischendurch sieht der Faden nach Ereignissen (am
/// Waveshare rund 4 ms).
const STREIFEN: i32 = 24;
/// So oft darf einer umsonst gewesen sein.
pub(crate) const UMSONST: u8 = 3;

fn ms() -> u32 {
    (crate::zeit::nanos() / 1_000_000) as u32
}

fn vorbei() -> bool {
    BIS.load(Relaxed).wrapping_sub(ms()) as i32 <= 0
}

fn nehmen() -> Option<Vorrat> {
    let mut g = VORRAT.lock().unwrap_or_else(|e| e.into_inner());
    DA.store(0, Relaxed);
    g.take()
}

fn legen(tid: u32, v: Vorrat) {
    let mut g = VORRAT.lock().unwrap_or_else(|e| e.into_inner());
    DA.store(tid, Relaxed);
    *g = Some(v);
}

/// Speicher wird gebraucht oder das Aussehen wechselt.
pub(crate) fn weg() -> bool {
    kern_abschnitt(|| DA.load(Relaxed) != 0 && nehmen().is_some())
}

/// Der Faden `tid` endet.
pub(crate) fn faden_weg(tid: u32) {
    if DA.load(Relaxed) == tid {
        weg();
    }
}

/// Der Finger liegt (und tippt wohl) auf einem Knopf im Fenster des Fadens
/// `tid` (None: auf nichts Passendem). Bei jedem Abtasten zu rufen.
pub(crate) fn finger(tid: impl FnOnce() -> Option<u32>) {
    if !FINGER.swap(true, Relaxed) {
        HALTBAR.store(HALTBAR_MS, Relaxed);
        BITTE.store(tid().unwrap_or(0), Relaxed);
    }
    BIS.store(ms().wrapping_add(HALTBAR.load(Relaxed)), Relaxed);
}

/// Der Finger ist weg, oder er wischt (`tippt` = false): Dann kommt kein
/// neues Fenster.
pub(crate) fn finger_weg(tippt: bool) {
    FINGER.store(!tippt, Relaxed);
    if !tippt {
        BITTE.store(0, Relaxed);
        BIS.store(ms(), Relaxed);
    }
}

/// Liegt gerade irgendeines da (Tests)?
pub fn da() -> bool {
    DA.load(Relaxed) != 0
}

/// Liegt schon eines bereit?
pub(crate) fn liegt_bereit(tid: u32) -> bool {
    DA.load(Relaxed) == tid
}

/// Hat der eigene Faden (er wartet gerade auf Ereignisse) hier etwas zu tun?
pub(crate) fn faellig(tid: u32) -> bool {
    BITTE.load(Relaxed) == tid || DA.load(Relaxed) == tid && vorbei()
}

/// Das leere Fenster zeichnen, solange nichts anderes ansteht, oder eines
/// wegwerfen, das niemand brauchte.
pub(crate) fn arbeiten() {
    let Some(tid) = eigene_tid() else { return };
    if BITTE.compare_exchange(tid, 0, Relaxed, Relaxed).is_err() {
        if nehmen().is_some() {
            crate::sys::mit_eigenem(|w, s| {
                let fz = w.slots[s].as_mut()?;
                fz.vorrat_umsonst = if fz.startet { 0 } else { fz.vorrat_umsonst.saturating_add(1) };
                Some(())
            });
        }
        return;
    }
    let was = crate::sys::mit_eigenem(|w, s| {
        let (farbe, skin) = (w.titel_farbe(), w.skin.clone());
        let fz = w.slots[s].as_ref()?;
        let f = fz.fenster.as_ref()?;
        let f = if fz.startet { voll(w, f)? } else { Some(f).filter(|f| !f.abgelegt())?.abbild() };
        let rand = fenster::rand_offen(&skin, f.stil, f.flags, (f.w, f.h))?;
        Some((f, skin, fz.startet || w.aktiv() == Some(s), farbe, rand, fz.startet))
    });
    let Some((f, skin, aktiv, farbe, rand, neu)) = was else { return };
    let aussehen = Aussehen::von(&f, &skin, aktiv, farbe);
    let da = nehmen().filter(|v| (v.tid, v.neu) == (tid, neu) && v.fertig.aussehen == aussehen && v.fertig.titel == f.titel);
    let Some(mut v) = da.or_else(|| {
        let bild = if neu { leeres((f.w, f.h), f.arbeit, rand)? } else { crate::abgang::leeres_bild(&f.buf, rand)? };
        Some(Vorrat { tid, neu, bild, fertig: Fertig { aussehen, titel: f.titel.clone(), zeilen: -1, leer: None } })
    }) else {
        return;
    };
    if neu && !vorbei() {
        HALTBAR.store(START_MS, Relaxed);
        BIS.store(ms().wrapping_add(START_MS), Relaxed);
    }
    // (Sollte der Rahmen neu, während das Bild oben gesperrt war, blieb er
    // offen; das Programm malt ja nicht)
    crate::sys::mit_eigenem(|w, s| {
        w.rahmen_nachholen(s);
        Some(())
    });
    let kopie = neu && crate::abgang::an();
    while v.fertig.weiter(&f, &mut v.bild, &skin, aktiv, farbe) || kopie && crate::startbild::kopieren(&mut v.fertig.leer, &v.bild) {
        if vorbei() {
            // (er wischt: Der Platz gehört jetzt der Rollfläche)
            return;
        }
        if crate::sys::mit_eigenem(|w, s| Some(w.slots[s].as_ref()?.wartet_etwas())).unwrap_or(true) {
            if FINGER.load(Relaxed) {
                // (nur kurz unterbrochen)
                BITTE.store(tid, Relaxed);
            }
            break;
        }
    }
    legen(tid, v);
}

/// Das leere Fenster, mit dem fast jedes Programm beginnt: Glas über die ganze
/// Arbeitsfläche ([`crate::sys::fenster_fuellend`]). `f` = Vorlage für alles
/// andere; None im Stil „KolibriOS“, dort hat jedes seine eigene Grösse.
fn voll(w: &fenster::Welt, f: &Fenster) -> Option<Fenster> {
    const FARBE: u32 = 0xF0F0F0;
    let (l, o, r, u) = w.arbeitsflaeche;
    let welt = fenster::farbwelt(0, false);
    let grund = crate::thema::grund_art(FARBE, welt);
    (grund == crate::thema::Grundart::Grund).then(|| {
        let arbeit = crate::thema::umrechnen(FARBE, welt);
        let mut f = Fenster { x: l, y: o, w: r - l + 1, h: u - o + 1, stil: 3, flags: 3, arbeit, kopf: 0, titel: String::new(), grund, ebene: 0, versatz: 0, zugehoerig: false, minimiert: false, vor_max: None, innenrand: (0, 0, 0, 0), ..f.abbild() };
        f.umriss_rahmen = f.umriss(w.w);
        f
    })
}

/// Bild für ein Fenster, das es noch nicht gibt; None: zu wenig frei.
fn leeres((w, h): (i32, i32), farbe: u32, rand: (i32, i32)) -> Option<Puffer> {
    let n = crate::mass::display().anzahl(w as usize, h as usize)?;
    crate::abgang::platz_fuer_bild(2 * n).then(|| Puffer::versuche_rand(w as usize, h as usize, farbe, crate::prozess::fenster_frei(), rand)).flatten()
}

/// Für das erste Fenster eines Programms, `masse` gross: Der Finger lag eben
/// noch auf seinem Symbol.
pub(crate) fn fuer_neues(masse: (i32, i32)) -> Option<(Puffer, Fertig)> {
    if DA.load(Relaxed) == 0 {
        return None;
    }
    let mut g = VORRAT.lock().unwrap_or_else(|e| e.into_inner());
    let passt = |v: &Vorrat| v.neu && (v.bild.w as i32, v.bild.h as i32) == masse && v.bild.mass == crate::mass::display();
    let v = g.take_if(|v| passt(v))?;
    DA.store(0, Relaxed);
    Some((v.bild, v.fertig))
}

/// Den Vorrat des eigenen Fadens nehmen, wenn er so gross ist wie das Bild
/// seines Fensters.
pub(crate) fn holen(alt: &fenster::Bild) -> Option<(Puffer, Fertig)> {
    let tid = eigene_tid()?;
    if DA.load(Relaxed) != tid {
        return None;
    }
    let v = nehmen().filter(|v| v.tid == tid)?;
    let gross = |p: &Puffer| (p.w, p.h, p.mass);
    let passt = gross(&v.bild) == gross(&alt.lock().unwrap_or_else(|e| e.into_inner()));
    passt.then_some((v.bild, v.fertig))
}

impl Fertig {
    /// Das leere Fenster `f`, wie es gerade gezeichnet ist.
    pub(crate) fn ganz(f: &Fenster, skin: &Skin, aktiv: bool, titel_farbe: u32) -> Fertig {
        Fertig { aussehen: Aussehen::von(f, skin, aktiv, titel_farbe), titel: f.titel.clone(), zeilen: f.h, leer: None }
    }

    /// Das nächste Stück zeichnen; false: Es war das letzte.
    fn weiter(&mut self, f: &Fenster, p: &mut Puffer, skin: &Skin, aktiv: bool, titel_farbe: u32) -> bool {
        if self.zeilen < 0 {
            fenster::rahmen_zeichnen(f, p, skin, aktiv);
            fenster::kopf_zeichnen(f, p, skin, aktiv, titel_farbe);
            self.zeilen = 0;
            return true;
        }
        if self.zeilen >= f.h {
            return false;
        }
        let bis = self.zeilen + STREIFEN;
        let noch = fenster::inneres_fuellen(f, p, skin, (self.zeilen, bis));
        self.zeilen = bis;
        noch
    }

    /// Alles, was an dem leeren Fenster `f` in `p` noch fehlt; false: Es
    /// sieht inzwischen anders aus. `leer` = was es von seiner Kopie schon gibt.
    pub(crate) fn beenden(mut self, f: &Fenster, p: &mut Puffer, skin: &Skin, aktiv: bool, titel_farbe: u32, leer: &mut Option<Puffer>) -> bool {
        if self.aussehen != Aussehen::von(f, skin, aktiv, titel_farbe) {
            return false;
        }
        GENUTZT.fetch_add(1, Relaxed);
        if self.titel != f.titel && self.zeilen >= 0 {
            fenster::kopf_zeichnen(f, p, skin, aktiv, titel_farbe);
        }
        while self.weiter(f, p, skin, aktiv, titel_farbe) {}
        *leer = self.leer;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn einer(tid: u32) -> Vorrat {
        let aussehen = Aussehen {
            lage: (0, 0, 1, 1),
            art: (0, 0, 0, 0),
            grund: crate::thema::Grundart::Farbe,
            rand: (0, 0, 0, 0),
            zugehoerig: false,
            umriss: Umriss::default(),
            aktiv: false,
            titel_farbe: 0,
            kopfhoehe: 0,
            farben: 0,
            glas: None,
            hintergrund: 0,
        };
        Vorrat { tid, neu: false, bild: Puffer { w: 0, h: 0, px: Vec::new(), mass: crate::mass::Mass::EINS }, fertig: Fertig { aussehen, titel: String::new(), zeilen: 0, leer: None } }
    }

    /// Ein Faden wirft seinen weg, während ein anderer seinen hinlegt: Was
    /// dann da liegt, muss `weg` finden. Sonst hält es am Waveshare 1,6 MB,
    /// und gerade wenn Speicher fehlt, gibt sie niemand frei.
    #[test]
    fn was_da_liegt_ist_zu_finden() {
        const RUNDEN: u32 = 300_000;
        static RUNDE: AtomicU32 = AtomicU32::new(0);
        static FERTIG: AtomicU32 = AtomicU32::new(0);
        let warten = |n: u32| {
            while RUNDE.load(core::sync::atomic::Ordering::Acquire) != n {
                core::hint::spin_loop();
            }
        };
        std::thread::scope(|f| {
            for wer in 1..=2 {
                f.spawn(move || {
                    for n in 1..=RUNDEN {
                        warten(n);
                        if wer == 1 { drop(nehmen()) } else { legen(wer, einer(wer)) }
                        FERTIG.fetch_add(1, core::sync::atomic::Ordering::AcqRel);
                    }
                });
            }
            let mut verloren = 0;
            for n in 1..=RUNDEN {
                legen(1, einer(1));
                RUNDE.store(n, core::sync::atomic::Ordering::Release);
                while FERTIG.load(core::sync::atomic::Ordering::Acquire) != 2 * n {
                    core::hint::spin_loop();
                }
                let liegt = VORRAT.lock().unwrap().is_some();
                verloren += u32::from(liegt != (DA.load(Relaxed) != 0));
            }
            assert_eq!(verloren, 0, "von {RUNDEN} Runden");
        });
        assert!(!weg() || VORRAT.lock().unwrap().is_none());
    }
}
