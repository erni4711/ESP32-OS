//! Fenstersystem, Ereignisse und Eingabe nach KolibriOS-Vorbild.
//!
//! Jeder Faden (Slot) hat höchstens ein Fenster. Im gepufferten Modus setzt
//! der Compositor dessen RGB565-Puffer zusammen. Im Direktmodus zeichnen
//! Programme in eine ausgeliehene Panelfläche und müssen bei Aufdeckung
//! ihren Inhalt neu zeichnen. Rahmen und Kopf zeichnet der Kern.
//!
//! Alles liegt in einer `Welt` unter einer Sperre; wartende Fäden schlafen an
//! einer gemeinsamen Bedingungsvariable.

use crate::grafik::{Clip, Puffer, Zeichner, zu565};
use crate::schrift::{self, Kodierung};
use std::collections::VecDeque;
use std::sync::{Condvar, Mutex, MutexGuard};

/// Kopf-Bitmaps eines geladenen Skins ([links, oper, basis]), schon skaliert.
#[derive(Debug)]
pub struct KopfBilder {
    pub aktiv: [crate::skin::Bild; 3],
    pub inaktiv: [crate::skin::Bild; 3],
}

/// Skin-Werte des Fensterrahmens (KolibriOS: Funktion 48.4/48.7,
/// `skincode.inc`). Ohne geladenen Skin: einfache Farbfläche.
#[derive(Clone, Debug)]
pub struct Skin {
    pub hoehe: i32,
    /// (innen, aussen, rahmen) für aktive / inaktive Fenster.
    pub rahmen_aktiv: (u32, u32, u32),
    pub rahmen_inaktiv: (u32, u32, u32),
    /// Kopffarben ohne Bitmaps.
    pub kopf_aktiv: u32,
    pub kopf_inaktiv: u32,
    /// Schliessen-/Minimieren-Knopf: (x, y, w, h), x < 0 = vom rechten Rand.
    pub knopf_zu: (i32, i32, i32, i32),
    pub knopf_min: (i32, i32, i32, i32),
    /// Titelbereich: links, oben, rechts, unten (48.7).
    pub raender: (i32, i32, i32, i32),
    pub bilder: Option<std::sync::Arc<KopfBilder>>,
    /// Touch-Vergrösserung des Skins.
    pub skala: i32,
}

impl Default for Skin {
    fn default() -> Skin {
        Skin {
            hoehe: 22,
            rahmen_aktiv: (0x1A2C44, 0x1A2C44, 0x2E5A8A),
            rahmen_inaktiv: (0x4A5A6E, 0x4A5A6E, 0x6B7F96),
            kopf_aktiv: 0x2E5A8A,
            kopf_inaktiv: 0x6B7F96,
            knopf_zu: (-20, 3, 16, 16),
            knopf_min: (-38, 3, 16, 16),
            raender: (8, 4, 44, 2),
            bilder: None,
            skala: 1,
        }
    }
}

/// Fester Fensterrahmen der Skin-Fenster: 1 + 3 + 1 Pixel (KolibriOS).
pub const RAHMEN: i32 = 5;

/// Standardfarben (Funktion 48.3, 10 Einträge).
pub const STANDARDFARBEN: [u32; 10] = [
    0x2E5A8A, // frame
    0x2E5A8A, // grab
    0x8A8A8A, // work_dark
    0xFFFFFF, // work_light
    0xFFFFFF, // grab_text
    0xE6E6E6, // work
    0x3A7AC0, // work_button
    0xFFFFFF, // work_button_text
    0x000000, // work_text
    0x404040, // graph
];

#[derive(Clone, Debug)]
pub struct Knopf {
    pub id: u32,
    /// In Fensterkoordinaten.
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub kein_rahmen: bool,
    pub system: bool,
}

pub struct Fenster {
    pub x: i32,
    pub y: i32,
    /// Echte Grösse (KolibriOS-Grösse + 1).
    pub w: i32,
    pub h: i32,
    /// Y: 0..4 (Funktion 0).
    pub stil: u32,
    /// X-Bits: 1 Titel, 2 relativ zum Arbeitsbereich, 4 nicht füllen, 8 Verlauf.
    pub flags: u32,
    pub arbeit: u32,
    pub kopf: u32,
    pub titel: String,
    pub buf: Puffer,
    pub knoepfe: Vec<Knopf>,
    /// Q2.3: Knöpfe vor dem laufenden Neuzeichnen (12.1 bis 12.2) – ein
    /// Druck in dieser Zeit findet seinen Knopf hier (vorher ging er
    /// verloren: Taskleiste beim schnellen Auf und Zu des Startmenüs).
    pub knoepfe_vorher: Vec<Knopf>,
    pub minimiert: bool,
    /// Gespeicherte Lage vor dem Maximieren.
    pub vor_max: Option<(i32, i32, i32, i32)>,
    pub immer_oben: bool,
    pub unbeweglich: bool,
    /// Ebene (Funktion 18.25): -2 Hintergrund, -1 immer hinten, 0 normal,
    /// 1 immer oben. Fenster ≠ 0 werden nie „aktiv“ (kein Tastaturfokus).
    pub ebene: i32,
    /// Zeiger des Fensters (37.5); 0 = Standardpfeil.
    pub zeiger: u32,
    /// Zeichenfläche (Fensterkoordinaten x, y, w, h): Ein Finger, der hier
    /// aufsetzt, drückt sofort die linke Taste und zieht (kein Wischen/
    /// Scrollen) – für Malprogramme (`sys::zeichenflaeche_setzen`).
    pub zeichenflaeche: Option<(i32, i32, i32, i32)>,
    /// S5: Fenster mit Skin ohne Flag „relativ“ (KolibriOS-Programme, die in
    /// Fensterkoordinaten zeichnen und die Höhe der KolibriOS-Titelleiste
    /// annehmen): Inhalt um so viel nach unten, wie die Touch-Titelleiste
    /// höher ist; das Fenster ist um so viel höher. 0 sonst.
    pub versatz: i32,
}

impl Fenster {
    /// Arbeitsbereich (x, y, w, h) relativ zum Fenster.
    pub fn arbeitsbereich(&self, skin: &Skin) -> (i32, i32, i32, i32) {
        match self.stil {
            3 | 4 => (RAHMEN, skin.hoehe, self.w - 2 * RAHMEN, self.h - skin.hoehe - RAHMEN),
            0 | 2 if self.flags & 1 != 0 => (1, 21, self.w - 2, self.h - 22),
            0 | 2 => (1, 1, self.w - 2, self.h - 2),
            _ => (0, 0, self.w, self.h),
        }
    }

    /// Clientbox wie im KolibriOS-Kern (`window.inc`,
    /// `set_window_clientbox`): mit Flag „relativ“ (0x20 im Stil) der
    /// Arbeitsbereich, sonst das ganze Fenster (0, 0, Breite − 1, Höhe − 1
    /// wie `box`). Gilt für Funktion 9 und 37.1.
    pub fn clientbox(&self, skin: &Skin) -> (i32, i32, i32, i32) {
        if self.flags & 2 != 0 { self.arbeitsbereich(skin) } else { (0, self.versatz, self.w - 1, self.h - 1 - self.versatz) }
    }

    /// Ursprung der Zeichen-, Knopf- und Mauskoordinaten des Programms
    /// (relativ zum Fenster): Arbeitsbereich mit Flag „relativ“, sonst die
    /// Fensterecke (S5: um `versatz` tiefer).
    pub fn ursprung(&self, skin: &Skin) -> (i32, i32) {
        if self.flags & 2 != 0 {
            let (ax, ay, _, _) = self.arbeitsbereich(skin);
            (ax, ay)
        } else {
            (0, self.versatz)
        }
    }

    pub fn enthaelt(&self, x: i32, y: i32) -> bool {
        !self.minimiert && x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
}

/// Eintrag der Fensterliste (Taskleiste).
#[derive(Clone, Debug)]
pub struct FensterInfo {
    pub slot: usize,
    pub pid: u32,
    pub tid: u32,
    pub titel: String,
    pub aktiv: bool,
    pub minimiert: bool,
    pub ebene: i32,
}

#[derive(Debug, PartialEq, Eq)]
pub enum DirektZeichenfehler {
    KeinFenster,
    KeinZiel,
    UngueltigeFlaeche,
    UngueltigerZeiger,
}

#[derive(Debug, PartialEq, Eq)]
pub enum DirektZielFehler {
    NichtAktiv,
    BereitsBelegt,
    UngueltigeFlaeche,
    KeinSpeicher,
}

struct AppZeichenpuffer {
    bild: Puffer,
    besitzer: Option<(usize, usize, bool)>,
}

#[derive(Clone)]
pub struct DirektZeiger {
    x: i32,
    y: i32,
    w: usize,
    h: usize,
    flip: bool,
    pixel: [u16; 32 * 32],
}

impl DirektZeiger {
    pub fn wiederherstellen(&self, ziel: &mut [u16]) -> Result<(), DirektZeichenfehler> {
        if self.w.checked_mul(self.h) != Some(ziel.len()) {
            return Err(DirektZeichenfehler::UngueltigeFlaeche);
        }
        for y in 0..32usize {
            for x in 0..32usize {
                let (px, py) = (self.x + x as i32, self.y + y as i32);
                if px < 0 || py < 0 || px >= self.w as i32 || py >= self.h as i32 { continue; }
                let (px, py) = (px as usize, py as usize);
                let i = if self.flip { px * self.h + self.h - 1 - py } else { (self.w - 1 - px) * self.h + py };
                ziel[i] = self.pixel[y * 32 + x];
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub(crate) struct DirektZiel {
    pub(crate) ptr: core::ptr::NonNull<u16>,
    pub(crate) len: usize,
    pub(crate) flip: bool,
}

// The registered target is only dereferenced while holding the world mutex;
// its scoped session or single-framebuffer guard controls its lifetime.
unsafe impl Send for DirektZiel {}

pub(crate) struct Einzelbild {
    pub(crate) ziel: DirektZiel,
    pub(crate) besitzer: Option<u32>,
    pub(crate) geaendert: bool,
}

/// Zustand eines Fadens (KolibriOS-Slot).
pub struct FadenZ {
    pub tid: u32,
    pub pid: u32,
    pub name: String,
    pub maske: u32,
    pub redraw: bool,
    pub tasten: VecDeque<u32>,
    /// Gedrückte Knöpfe (Funktion 17), älteste zuerst. Eine Warteschlange
    /// statt eines Platzes: beim schnellen Tippen auf der Bildschirmtastatur
    /// kommt der nächste Klick, bevor der Dienst den vorigen geholt hat –
    /// mit nur einem Platz überschrieb er ihn (Q2.1).
    pub gedrueckte_knoepfe: VecDeque<u32>,
    /// Q2.2: Das Programm zeichnet gerade neu (Funktion 12.1 bis 12.2), seit
    /// diesem Zeitpunkt (ns). Der Bildschirm übernimmt sein Fenster erst
    /// danach – sonst käme ein halb gezeichnetes Fenster auf den Schirm.
    pub neuzeichnen_seit: Option<u64>,
    pub(crate) direkt_redraw: DirektRedraw,
    /// Seit wann der Bildschirm das Fenster am Stück zurückhält (ns).
    /// Höchstens [`NEUZEICHNEN_HALTEN_NS`], dann zeigt ein Bild den Stand –
    /// ein Programm, das ohne Pause neu zeichnet (12.2, gleich wieder
    /// 12.1), stünde sonst still (Review Q2). (Beginn, letzte Prüfung):
    /// eine Lücke von über 50 ms zwischen zwei Prüfungen beginnt neu.
    pub gehalten_seit: Option<(u64, u64)>,
    pub maus_ev: bool,
    /// Ereignis-Bits wie Funktion 37.3 (8–10 gedrückt, 16–18 losgelassen,
    /// 15/23 Rollen) – je Faden, nur für Mausereignisse, die er auch bekommt:
    /// ein kurzes Tippen geht nicht verloren, wenn das Programm den Zustand
    /// erst nach dem Loslassen liest, und Tippen auf die Bildschirmtastatur
    /// zählt nicht als Klick ins Fenster darunter.
    pub maus_ereignisse: u32,
    /// Bildschirmlage des letzten Drückens (ESP32-OS, B8): wer Zustand und
    /// Lage nur abfragt, sieht beim Ziehen sonst schon die spätere Lage –
    /// Text markieren begänne an der falschen Stelle.
    pub druck_lage: Option<(i32, i32)>,
    pub hg_ev: bool,
    pub ipc_ev: bool,
    pub netz_ev: bool,
    pub tasten_modus: u32,
    pub scroll: (i32, i32),
    /// Zoom-Geste (zwei Finger): Faktor in Tausendstel seit letztem Abholen
    /// und Mittelpunkt (ESP32-OS-Erweiterung).
    pub zoom: (u32, i32, i32),
    pub wartet: bool,
    pub fenster: Option<Fenster>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Maus {
    pub x: i32,
    pub y: i32,
    pub tasten: u32,
}

pub struct Welt {
    pub w: i32,
    pub h: i32,
    /// links, oben, rechts, unten (inklusiv, Funktion 48.5).
    pub arbeitsflaeche: (i32, i32, i32, i32),
    pub skin: Skin,
    pub farben: [u32; 10],
    /// Index = Slot; 0 unbenutzt, 1 = IDLE.
    pub slots: Vec<Option<FadenZ>>,
    /// Slots mit Fenster, unten → oben.
    pub stapel: Vec<usize>,
    pub(crate) direkt_redraw_aktiv: bool,
    app_zeichenpuffer: Option<core::cell::RefCell<AppZeichenpuffer>>,
    pub(crate) direkt_ziel: Option<DirektZiel>,
    pub(crate) direkt_ziel_benoetigt: bool,
    pub(crate) einzelbild: Option<Einzelbild>,
    direkt_hintergrund_schaden: Vec<Clip>,
    pub maus: Maus,
    /// Gedrückter Knopf: (Slot, Kennung, Tasten, Rechteck im Fenster beim
    /// Drücken). Q2.3: Beim Loslassen zählt dieses Rechteck – nicht die
    /// Knopfliste von jetzt: zeichnete das Programm dazwischen neu (12.1
    /// löscht seine Knöpfe), ging der Klick verloren (Taskleiste beim
    /// schnellen Auf und Zu des Startmenüs: 18 von 20 Tipps kamen an).
    druck: Option<(usize, u32, u32, (i32, i32, i32, i32))>,
    pub hintergrund: u32,
    pub hintergrund_bild: Option<Puffer>,
    /// Hintergrundbild (Funktion 15): Grösse, Daten BGR, Modus 1 kacheln / 2 strecken.
    pub hg_groesse: (u32, u32),
    pub hg_daten: Vec<u8>,
    pub hg_modus: u32,
    /// Zuletzt neu gezeichneter Hintergrundbereich (15.8).
    pub hg_zuletzt: Clip,
    /// Geänderte Bildschirmbereiche seit dem letzten Zusammensetzen.
    pub schmutz: Vec<Clip>,
    /// Faden, dessen Textfeld den Eingabefokus hat (Bildschirmtastatur, D8).
    pub textfokus: Option<u32>,
    /// S1: Faden, der bei jeder Änderung der Fensterliste sofort ein
    /// Neuzeichnen-Ereignis bekommt (Taskleiste; vorher fragte sie alle
    /// 500 ms ab – der Eintrag kam eine halbe Sekunde nach dem Fenster).
    pub listen_beobachter: Option<u32>,
    /// Lage des fokussierten Textfelds (Bildschirm) – Tastatur weicht aus.
    pub textfeld: Option<Clip>,
    /// Bildschirmtastatur von Hand ein/aus (None = automatisch nach Fokus).
    pub tastatur_manuell: Option<bool>,
    /// Touchpad-Modus: Zeiger sichtbar, Finger bewegt ihn relativ.
    pub touchpad: bool,
    /// Geladene Zeiger (37.4): Index + 1 = Griff; (Besitzer-TID, Bild).
    pub zeiger: Vec<Option<(u32, crate::zeiger::Zeigerbild)>>,
    pub pfeil: crate::zeiger::Zeigerbild,
}

/// S1: Zeitpunkt der letzten Änderung der Fensterliste (ms seit Start,
/// ungerade = gesetzt); die Taskleiste misst damit, wie spät ihr Eintrag
/// kommt. 32 Bit (RISC-V-32 ohne 64-Bit-Atomics).
pub static LISTE_GEAENDERT_MS: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

static WELT: Mutex<Option<Welt>> = Mutex::new(None);
static WECKER: Condvar = Condvar::new();

pub struct DirektZielSitzung {
    offen: core::cell::Cell<bool>,
    seit_ns: u64,
}

pub enum DirektAbschluss {
    Warten(Vec<u32>),
    Fertig { geaendert: bool, fenster: bool, warnungen: Vec<u32> },
}

impl DirektZielSitzung {
    /// Prüft Redraws und trennt das Ziel unter derselben Sperre, bevor ein
    /// vollständiges Bild zur Präsentation freigegeben wird.
    pub fn abschliessen(&self, jetzt_ns: u64, fenster_gesehen: bool) -> Result<DirektAbschluss, DirektZeichenfehler> {
        if !self.offen.get() { return Err(DirektZeichenfehler::KeinZiel); }
        crate::prozess::kern_abschnitt(|| mit_welt(|w| {
            let (warten, warnungen) = w.direkt_redraw_status(jetzt_ns);
            if warten && jetzt_ns.saturating_sub(self.seit_ns) < NEUZEICHNEN_HALTEN_NS {
                return Ok(DirektAbschluss::Warten(warnungen));
            }
            let fenster = w.slots.iter().flatten().any(|fz| fz.fenster.as_ref().is_some_and(|f| !f.minimiert));
            let geaendert = !w.schmutz.is_empty() && (fenster_gesehen || fenster);
            if geaendert {
                let ziel = w.direkt_ziel.ok_or(DirektZeichenfehler::KeinZiel)?;
                // SAFETY: this session's borrowed target is protected by the world mutex.
                let pixel = unsafe { core::slice::from_raw_parts_mut(ziel.ptr.as_ptr(), ziel.len) };
                w.direkt_hintergrund_erneuern(pixel, ziel.flip)?;
                w.schmutz.clear();
            }
            w.direkt_ziel = None;
            self.offen.set(false);
            Ok(DirektAbschluss::Fertig { geaendert, fenster, warnungen })
        }))
    }
}

impl Drop for DirektZielSitzung {
    fn drop(&mut self) {
        if self.offen.get() {
            crate::prozess::kern_abschnitt(|| mit_welt(|w| {
                w.direkt_ziel = None;
                w.alles();
            }));
        }
        wecken();
    }
}

/// Leihgabe einer exklusiven Panelfläche für die Dauer von `f`.
/// `f` läuft ohne Welt-Sperre; wartende Zeichenaufrufe werden geweckt.
pub fn mit_direkt_ziel<R>(pixel: &mut [u16], flip: bool, f: impl FnOnce(&DirektZielSitzung) -> R) -> Result<R, DirektZielFehler> {
    let seit_ns = crate::zeit::nanos();
    crate::prozess::kern_abschnitt(|| mit_welt(|w| {
        if !w.direkt_redraw_aktiv { return Err(DirektZielFehler::NichtAktiv); }
        if w.direkt_ziel.is_some() { return Err(DirektZielFehler::BereitsBelegt); }
        let breite = usize::try_from(w.w).map_err(|_| DirektZielFehler::UngueltigeFlaeche)?;
        let hoehe = usize::try_from(w.h).map_err(|_| DirektZielFehler::UngueltigeFlaeche)?;
        if breite == 0 || hoehe == 0 || breite.checked_mul(hoehe) != Some(pixel.len()) {
            return Err(DirektZielFehler::UngueltigeFlaeche);
        }
        let ptr = core::ptr::NonNull::new(pixel.as_mut_ptr()).ok_or(DirektZielFehler::UngueltigeFlaeche)?;
        w.app_zeichenpuffer_verwerfen();
        w.direkt_ziel = Some(DirektZiel { ptr, len: pixel.len(), flip });
        w.direkt_ziel_benoetigt = false;
        Ok(())
    }))?;
    let guard = DirektZielSitzung { offen: core::cell::Cell::new(true), seit_ns };
    wecken();
    let ergebnis = f(&guard);
    drop(guard);
    Ok(ergebnis)
}

/// Serializes a display handoff against kernel framebuffer users. No drawing
/// target may be exposed; `f` must not reenter the world mutex. Interrupts stay enabled.
pub fn mit_direkt_wechsel<R>(f: impl FnOnce() -> R) -> Result<R, DirektZielFehler> {
    crate::prozess::kern_abschnitt(|| {
        let guard = welt();
        let w = guard.as_ref().ok_or(DirektZielFehler::NichtAktiv)?;
        if !w.direkt_redraw_aktiv { return Err(DirektZielFehler::NichtAktiv); }
        if w.direkt_ziel.is_some() { return Err(DirektZielFehler::BereitsBelegt); }
        Ok(f())
    })
}

/// Keeps an experimental single-framebuffer target registered until dropped.
pub struct EinzelbildWache {
    _privat: (),
}

impl Drop for EinzelbildWache {
    fn drop(&mut self) {
        crate::prozess::kern_abschnitt(|| mit_welt(|w| {
            w.einzelbild = None;
            w.alles();
        }));
    }
}

/// Register a panel framebuffer for targeted in-place drawing.
///
/// # Safety
/// The framebuffer must stay allocated until the returned guard is dropped.
/// All CPU access to its pixels must be serialized by the world mutex.
pub unsafe fn einzelbild_installieren(
    ptr: *mut u16, len: usize, flip: bool,
) -> Result<EinzelbildWache, DirektZielFehler> {
    crate::prozess::kern_abschnitt(|| mit_welt(|w| {
        if w.einzelbild.is_some() || w.direkt_redraw_aktiv {
            return Err(DirektZielFehler::BereitsBelegt);
        }
        let expected = usize::try_from(w.w).ok().and_then(|width|
            usize::try_from(w.h).ok().and_then(|height| width.checked_mul(height)));
        let ptr = core::ptr::NonNull::new(ptr).ok_or(DirektZielFehler::UngueltigeFlaeche)?;
        if expected != Some(len) || len == 0 || !ptr.as_ptr().is_aligned() {
            return Err(DirektZielFehler::UngueltigeFlaeche);
        }
        w.einzelbild = Some(Einzelbild { ziel: DirektZiel { ptr, len, flip }, besitzer: None, geaendert: false });
        w.alles();
        Ok(EinzelbildWache { _privat: () })
    }))
}

/// Repariert Hintergrundschäden auf dem aktuell ausgeliehenen Ziel.
pub fn direkt_hintergrund_aktualisieren() -> Result<Clip, DirektZeichenfehler> {
    crate::prozess::kern_abschnitt(|| mit_welt(|w| {
        let ziel = w.direkt_ziel.ok_or(DirektZeichenfehler::KeinZiel)?;
        // SAFETY: the target is exclusively borrowed for the scoped call;
        // access and removal are serialized by the world mutex.
        let pixel = unsafe { core::slice::from_raw_parts_mut(ziel.ptr.as_ptr(), ziel.len) };
        w.direkt_hintergrund_erneuern(pixel, ziel.flip)
    }))
}

pub(crate) fn welt() -> MutexGuard<'static, Option<Welt>> {
    WELT.lock().unwrap_or_else(|e| e.into_inner())
}

/// M6 (Speicherwacht): Bytes aller Fensterpuffer und Zahl der Fenster.
pub fn fensterpuffer() -> (usize, usize) {
    fensterpuffer_wo(|_| true)
}

/// Fensterpuffer nach Speicheradresse filtern (Nutzdaten, ohne Heap-Overhead).
pub fn fensterpuffer_wo(zaehlen: impl Fn(*const u8) -> bool) -> (usize, usize) {
    crate::prozess::kern_abschnitt(|| mit_welt(|w| {
        let (bytes, count) = w.slots.iter().flatten().filter_map(|f| f.fenster.as_ref())
            .filter(|f| zaehlen(f.buf.px.as_ptr().cast()))
            .fold((0, 0), |(b, n), f| (b + f.buf.px.len() * 2, n + 1));
        (bytes + w.app_zeichenpuffer_bytes(&zaehlen), count)
    }))
}

/// Gefilterte Pixelbytes und Gesamtzahl aller Fenster, auch ohne Pixelpuffer.
pub fn fensterstatistik_wo(zaehlen: impl Fn(*const u8) -> bool) -> (usize, usize) {
    crate::prozess::kern_abschnitt(|| mit_welt(|w| w.fensterstatistik_wo(zaehlen)))
}

impl Welt {
    /// Gefilterte Pixelbytes und Gesamtzahl aller Fenster, auch ohne Pixelpuffer.
    pub fn fensterstatistik_wo(&self, zaehlen: impl Fn(*const u8) -> bool) -> (usize, usize) {
        let (bytes, count) = self.slots.iter().flatten().filter_map(|f| f.fenster.as_ref())
            .fold((0, 0), |(bytes, anzahl), f| {
                let n = f.buf.px.len();
                let pixels = if n != 0 && zaehlen(f.buf.px.as_ptr().cast()) { n * 2 } else { 0 };
                (bytes + pixels, anzahl + 1)
            });
        (bytes + self.app_zeichenpuffer_bytes(&zaehlen), count)
    }

    fn app_zeichenpuffer_bytes(&self, zaehlen: &impl Fn(*const u8) -> bool) -> usize {
        self.app_zeichenpuffer.as_ref().map_or(0, |puffer| {
            let puffer = puffer.borrow();
            if zaehlen(puffer.bild.px.as_ptr().cast()) { puffer.bild.px.len() * 2 } else { 0 }
        })
    }
}

/// Führt `f` mit der Welt aus (legt sie bei Bedarf mit 640×360 an).
pub fn mit_welt<R>(f: impl FnOnce(&mut Welt) -> R) -> R {
    let mut g = welt();
    let w = g.get_or_insert_with(|| Welt::neu(640, 360));
    f(w)
}

/// Weckt alle wartenden Fäden (neues Ereignis, Beenden).
pub fn wecken() {
    // Die Bedingungsvariable legt ihren Zustand beim ersten Gebrauch an –
    // immer im System-Heap, nie in dem eines Programms.
    crate::prozess::kern_abschnitt(|| WECKER.notify_all());
}

/// Wartet bis zu `ms` auf eine Änderung (gibt die Sperre frei).
pub(crate) fn schlafen(g: MutexGuard<'static, Option<Welt>>, ms: u64) -> MutexGuard<'static, Option<Welt>> {
    WECKER
        .wait_timeout(g, std::time::Duration::from_millis(ms))
        .unwrap_or_else(|e| e.into_inner())
        .0
}

/// Bildschirmgrösse (logische Auflösung) festlegen; leert die Welt nicht.
pub fn bildschirm(w: i32, h: i32) {
    mit_welt(|x| {
        x.w = w;
        x.h = h;
        x.arbeitsflaeche = (0, 0, w - 1, h - 1);
        x.alles();
    });
}

impl Welt {
    pub fn neu(w: i32, h: i32) -> Welt {
        let mut slots = Vec::new();
        slots.resize_with(2, || None);
        Welt {
            w,
            h,
            arbeitsflaeche: (0, 0, w - 1, h - 1),
            skin: Skin::default(),
            farben: STANDARDFARBEN,
            slots,
            stapel: Vec::new(),
            direkt_redraw_aktiv: false,
            app_zeichenpuffer: None,
            direkt_ziel: None,
            direkt_ziel_benoetigt: false,
            einzelbild: None,
            direkt_hintergrund_schaden: Vec::new(),
            maus: Maus::default(),
            druck: None,
            hintergrund: 0x3A6EA5,
            hintergrund_bild: None,
            hg_groesse: (0, 0),
            hg_daten: Vec::new(),
            hg_modus: 2,
            hg_zuletzt: crate::grafik::LEER,
            schmutz: vec![Clip { x0: 0, y0: 0, x1: w, y1: h }],
            textfokus: None,
            listen_beobachter: None,
            textfeld: None,
            tastatur_manuell: None,
            touchpad: false,
            zeiger: Vec::new(),
            pfeil: crate::zeiger::pfeil(),
        }
    }

    /// S1: Fensterliste geändert (Fenster neu, zu, aktiv, minimiert, Titel):
    /// den Beobachter (Taskleiste) sofort neu zeichnen lassen.
    pub fn liste_geaendert(&mut self) {
        // S1-Messung: Zeitpunkt (ms) für die Taskleiste
        LISTE_GEAENDERT_MS.store((crate::zeit::nanos() / 1_000_000) as u32 | 1, core::sync::atomic::Ordering::Relaxed);
        if let Some(t) = self.listen_beobachter
            && let Some(fz) = self.faden(t)
        {
            fz.redraw = true;
            wecken();
        }
    }

    /// Ganzen Bildschirm neu zusammensetzen.
    pub fn alles(&mut self) {
        self.schmutz.clear();
        let bereich = Clip { x0: 0, y0: 0, x1: self.w, y1: self.h };
        self.schmutz.push(bereich);
        self.direkt_beschaedigt(bereich);
    }

    /// Bereich (Bildschirmkoordinaten) als geändert merken.
    pub fn markiere(&mut self, c: Clip) {
        let c = c.schnitt(Clip { x0: 0, y0: 0, x1: self.w, y1: self.h });
        if c.leer() {
            return;
        }
        if self.schmutz.iter().any(|s| s.schnitt(c) == c) {
            return;
        }
        self.schmutz.push(c);
        // Viele kleine Bereiche zu einem zusammenfassen
        if self.schmutz.len() > 16 {
            let u = self.schmutz.iter().fold(crate::grafik::LEER, |a, &b| a.vereinigung(b));
            self.schmutz.clear();
            self.schmutz.push(u);
        }
    }

    /// Bildschirmrechteck des Fensters in Slot `s` (leer ohne Fenster).
    pub fn fenster_rechteck(&self, s: usize) -> Clip {
        match self.slots.get(s).and_then(|f| f.as_ref()).and_then(|f| f.fenster.as_ref()) {
            Some(f) if !f.minimiert => Clip { x0: f.x, y0: f.y, x1: f.x + f.w, y1: f.y + f.h },
            _ => crate::grafik::LEER,
        }
    }

    /// Bildschirmbereiche eines Fensters, die nicht von höheren Fenstern verdeckt sind.
    pub fn sichtbare_fensterteile(&self, s: usize, bereich: Clip, ausgabe: impl FnMut(Clip)) {
        let Some(position) = self.stapel.iter().position(|&slot| slot == s) else { return };
        let bereich = bereich
            .schnitt(self.fenster_rechteck(s))
            .schnitt(Clip { x0: 0, y0: 0, x1: self.w, y1: self.h });
        let verdeckt = self.stapel[position + 1..].iter().map(|&slot| self.fenster_rechteck(slot));
        bereich.sichtbare_teile(verdeckt, ausgabe);
    }

    /// Aktiviert die vollständige Redraw-Koordination, ohne Pixel zu reservieren.
    pub fn direkt_redraw_einschalten(&mut self, jetzt_ns: u64) {
        self.direkt_redraw_aktiv = true;
        for f in self.slots.iter_mut().flatten().filter_map(|fz| fz.fenster.as_mut()) {
            f.buf = Puffer::neu(0, 0, 0);
        }
        let bereich = Clip { x0: 0, y0: 0, x1: self.w, y1: self.h };
        self.markiere(bereich);
        self.direkt_hintergrund_schaden = vec![bereich];
        self.direkt_redraw_anfordern(bereich, jetzt_ns);
    }

    /// One application drawing allocation, serialized by the world mutex.
    pub fn app_zeichenpuffer_einschalten(&mut self) -> Result<(), DirektZielFehler> {
        if !self.direkt_redraw_aktiv { return Err(DirektZielFehler::NichtAktiv); }
        let w = usize::try_from(self.w).map_err(|_| DirektZielFehler::UngueltigeFlaeche)?;
        let h = usize::try_from(self.h).map_err(|_| DirektZielFehler::UngueltigeFlaeche)?;
        if w == 0 || h == 0 { return Err(DirektZielFehler::UngueltigeFlaeche); }
        if let Some(puffer) = self.app_zeichenpuffer.as_ref()
            && (puffer.borrow().bild.w, puffer.borrow().bild.h) == (w, h)
        {
            return Ok(());
        }
        let grenze = crate::grafik::fenster_grenze(
            true, crate::prozess::system_frei(), crate::prozess::system_frei_gesamt(),
        );
        let bild = Puffer::versuche(w, h, 0, grenze).ok_or(DirektZielFehler::KeinSpeicher)?;
        self.app_zeichenpuffer = Some(core::cell::RefCell::new(AppZeichenpuffer { bild, besitzer: None }));
        Ok(())
    }

    fn app_zeichenpuffer_verwerfen(&self) {
        if let Some(puffer) = self.app_zeichenpuffer.as_ref() {
            puffer.borrow_mut().besitzer = None;
        }
    }

    pub fn direkt_arbeit_offen(&self, fenster_gesehen: bool) -> bool {
        self.direkt_redraw_aktiv && (self.direkt_ziel_benoetigt
            || (!self.schmutz.is_empty()
                && (fenster_gesehen || self.slots.iter().flatten().any(|fz| fz.fenster.as_ref().is_some_and(|f| !f.minimiert)))))
    }

    /// Strukturelle Änderung, die im Direktmodus ein Neuzeichnen benötigt.
    pub fn direkt_beschaedigt(&mut self, bereich: Clip) {
        if self.direkt_redraw_aktiv {
            self.app_zeichenpuffer_verwerfen();
            let bereich = bereich.schnitt(Clip { x0: 0, y0: 0, x1: self.w, y1: self.h });
            if bereich.leer() { return; }
            self.markiere(bereich);
            if !self.direkt_hintergrund_schaden.iter().any(|r| r.schnitt(bereich) == bereich) {
                self.direkt_hintergrund_schaden.push(bereich);
                if self.direkt_hintergrund_schaden.len() > 16 {
                    let gesamt = self.direkt_hintergrund_schaden.iter().fold(crate::grafik::LEER, |a, &b| a.vereinigung(b));
                    self.direkt_hintergrund_schaden.clear();
                    self.direkt_hintergrund_schaden.push(gesamt);
                }
            }
            self.direkt_redraw_anfordern(bereich, crate::zeit::nanos());
        }
    }

    /// Repariert ausstehende Hintergrundschäden; bei Fehler bleiben sie erhalten.
    pub fn direkt_hintergrund_erneuern(&mut self, pixel: &mut [u16], flip: bool) -> Result<Clip, DirektZeichenfehler> {
        let mut beruehrt = crate::grafik::LEER;
        for &bereich in &self.direkt_hintergrund_schaden {
            beruehrt = beruehrt.vereinigung(self.direkt_hintergrund_zeichnen(pixel, flip, bereich)?);
        }
        self.direkt_hintergrund_schaden.clear();
        Ok(beruehrt)
    }

    /// Sichtbare Fenster im beschädigten Bereich um vollständiges Neuzeichnen bitten.
    pub fn direkt_redraw_anfordern(&mut self, bereich: Clip, jetzt_ns: u64) {
        if !self.direkt_redraw_aktiv { return; }
        let mut angefordert = false;
        for i in 0..self.stapel.len() {
            let slot = self.stapel[i];
            let mut sichtbar = false;
            self.sichtbare_fensterteile(slot, bereich, |_| sichtbar = true);
            if sichtbar && let Some(fz) = self.slots.get_mut(slot).and_then(Option::as_mut) {
                fz.direkt_redraw.anfordern(jetzt_ns);
                fz.redraw = true;
                angefordert = true;
            }
        }
        if angefordert { wecken(); }
    }

    /// Ob noch gewartet werden muss; enthält TIDs, für die einmal zu warnen ist.
    pub fn direkt_redraw_status(&mut self, jetzt_ns: u64) -> (bool, Vec<u32>) {
        if !self.direkt_redraw_aktiv { return (false, Vec::new()); }
        let mut warten = false;
        let mut warnungen = Vec::new();
        for i in 0..self.stapel.len() {
            let slot = self.stapel[i];
            let mut sichtbar = false;
            self.sichtbare_fensterteile(slot, self.fenster_rechteck(slot), |_| sichtbar = true);
            if !sichtbar { continue; }
            if let Some(fz) = self.slots.get_mut(slot).and_then(Option::as_mut) {
                match fz.direkt_redraw.stand(jetzt_ns) {
                    DirektRedrawStand::Warten => warten = true,
                    DirektRedrawStand::Abgelaufen { warnen: true } => warnungen.push(fz.tid),
                    _ => {}
                }
            }
        }
        (warten, warnungen)
    }

    fn direkt_flaeche<'a>(&self, pixel: &'a mut [u16], flip: bool) -> Result<Zeichner<'a>, DirektZeichenfehler> {
        let w = usize::try_from(self.w).map_err(|_| DirektZeichenfehler::UngueltigeFlaeche)?;
        let h = usize::try_from(self.h).map_err(|_| DirektZeichenfehler::UngueltigeFlaeche)?;
        Zeichner::neu_gedreht(pixel, w, h, flip).map_err(|_| DirektZeichenfehler::UngueltigeFlaeche)
    }

    /// Hintergrund nur dort erneuern, wo kein Fenster darüber liegt.
    pub fn direkt_hintergrund_zeichnen(
        &self, pixel: &mut [u16], flip: bool, bereich: Clip,
    ) -> Result<Clip, DirektZeichenfehler> {
        let mut z = self.direkt_flaeche(pixel, flip)?;
        let bereich = bereich.schnitt(Clip { x0: 0, y0: 0, x1: self.w, y1: self.h });
        let verdeckt = self.stapel.iter().map(|&s| self.fenster_rechteck(s));
        bereich.sichtbare_teile(verdeckt, |teil| {
            z.clip = teil;
            z.fuellen565(0, 0, self.w, self.h, zu565(self.hintergrund));
            if let Some(bild) = &self.hintergrund_bild {
                z.puffer(bild, 0, 0);
            }
        });
        Ok(z.beruehrt)
    }

    /// Zeichnet den Zeiger zuletzt und merkt nur dessen überdeckte Pixel.
    pub fn direkt_zeiger_zeichnen(&self, pixel: &mut [u16], flip: bool) -> Result<Option<DirektZeiger>, DirektZeichenfehler> {
        let w = usize::try_from(self.w).map_err(|_| DirektZeichenfehler::UngueltigeFlaeche)?;
        let h = usize::try_from(self.h).map_err(|_| DirektZeichenfehler::UngueltigeFlaeche)?;
        if w == 0 || h == 0 || w.checked_mul(h) != Some(pixel.len()) {
            return Err(DirektZeichenfehler::UngueltigeFlaeche);
        }
        if !self.touchpad { return Ok(None); }
        let bild = self.zeigerbild();
        if bild.px.len() != 32 * 32 { return Err(DirektZeichenfehler::UngueltigerZeiger); }
        let (x0, y0) = (self.maus.x - bild.hot.0, self.maus.y - bild.hot.1);
        let mut sicherung = DirektZeiger { x: x0, y: y0, w, h, flip, pixel: [0; 32 * 32] };
        for y in 0..32usize {
            for x in 0..32usize {
                let (px, py) = (x0 + x as i32, y0 + y as i32);
                if px < 0 || py < 0 || px >= self.w || py >= self.h { continue; }
                let (px, py) = (px as usize, py as usize);
                let i = if flip { px * h + h - 1 - py } else { (w - 1 - px) * h + py };
                sicherung.pixel[y * 32 + x] = pixel[i];
                let farbe = bild.px[y * 32 + x];
                if farbe >> 24 >= 128 { pixel[i] = zu565(farbe); }
            }
        }
        Ok(Some(sicherung))
    }

    pub(crate) fn gepuffert_zeichnen(
        &mut self, s: usize, mut zeichnen: impl FnMut(&mut Zeichner<'_>),
    ) -> Result<Clip, DirektZeichenfehler> {
        let skin = self.skin.clone();
        let fe = self.slots.get_mut(s).and_then(Option::as_mut).and_then(|fz| fz.fenster.as_mut())
            .ok_or(DirektZeichenfehler::KeinFenster)?;
        let (ax, ay, aw, ah) = fe.arbeitsbereich(&skin);
        let relativ = fe.flags & 2 != 0;
        let mit_skin = matches!(fe.stil, 3 | 4);
        let mut z = Zeichner::neu(&mut fe.buf);
        if relativ {
            z.ox = ax;
            z.oy = ay;
            z.clip = Clip { x0: ax, y0: ay, x1: ax + aw, y1: ay + ah };
        } else if mit_skin {
            z.oy = fe.versatz;
            z.clip = Clip { x0: ax, y0: ay, x1: ax + aw, y1: ay + ah };
        } else {
            z.clip = Clip { x0: 0, y0: 0, x1: fe.w, y1: fe.h };
        }
        zeichnen(&mut z);
        Ok(if fe.minimiert { crate::grafik::LEER } else { z.beruehrt.verschoben(fe.x, fe.y) })
    }

    /// Keep the window backing store current while drawing an unobscured window
    /// to a single panel framebuffer. Covered windows remain compositor-owned.
    pub fn einzelbild_zeichnen(
        &mut self, s: usize, pixel: &mut [u16], flip: bool,
        mut zeichnen: impl FnMut(&mut Zeichner<'_>),
    ) -> Result<bool, DirektZeichenfehler> {
        if usize::try_from(self.w).ok().and_then(|w| usize::try_from(self.h).ok().and_then(|h| w.checked_mul(h)))
            != Some(pixel.len())
        {
            return Err(DirektZeichenfehler::UngueltigeFlaeche);
        }
        let rechteck = self.fenster_rechteck(s);
        let bildschirm = Clip { x0: 0, y0: 0, x1: self.w, y1: self.h };
        let direkt = !self.touchpad && !rechteck.leer() && rechteck.schnitt(bildschirm) == rechteck
            && self.stapel.iter().position(|&slot| slot == s).is_some_and(|position|
                self.stapel[position + 1..].iter().all(|&slot| self.fenster_rechteck(slot).schnitt(rechteck).leer()));
        let bereich = self.gepuffert_zeichnen(s, &mut zeichnen)?;
        if direkt {
            match self.direkt_zeichnen(s, pixel, flip, &mut zeichnen) {
                Ok(_) => return Ok(true),
                Err(error) => {
                    self.markiere(bereich);
                    return Err(error);
                }
            }
        }
        self.markiere(bereich);
        Ok(false)
    }

    /// Eine Zeichenoperation auf die sichtbaren Clientbereiche des Fensters anwenden.
    /// Die Operation wird je sichtbarem, disjunktem Rechteck erneut aufgerufen.
    pub fn direkt_zeichnen(
        &self,
        s: usize,
        pixel: &mut [u16],
        flip: bool,
        mut zeichnen: impl FnMut(&mut Zeichner<'_>),
    ) -> Result<Clip, DirektZeichenfehler> {
        let f = self.slots.get(s).and_then(|fz| fz.as_ref()).and_then(|fz| fz.fenster.as_ref())
            .ok_or(DirektZeichenfehler::KeinFenster)?;
        let mut z = self.direkt_flaeche(pixel, flip)?;
        let (ax, ay, aw, ah) = f.arbeitsbereich(&self.skin);
        let relativ = f.flags & 2 != 0;
        let mit_skin = matches!(f.stil, 3 | 4);
        let (ox, oy) = if relativ { (ax, ay) } else { (0, if mit_skin { f.versatz } else { 0 }) };
        let clip = if relativ || mit_skin {
            Clip { x0: f.x + ax, y0: f.y + ay, x1: f.x + ax + aw, y1: f.y + ay + ah }
        } else {
            self.fenster_rechteck(s)
        };
        if let Some(puffer) = self.app_zeichenpuffer.as_ref() {
            let mut puffer = puffer.borrow_mut();
            if (puffer.bild.w, puffer.bild.h) != (self.w as usize, self.h as usize) {
                return Err(DirektZeichenfehler::UngueltigeFlaeche);
            }
            let besitzer = (s, z.p.px.as_ptr() as usize, flip);
            if puffer.besitzer != Some(besitzer) {
                let (w, h) = (puffer.bild.w, puffer.bild.h);
                self.sichtbare_fensterteile(s, clip, |teil| {
                    for y in teil.y0 as usize..teil.y1 as usize {
                        for x in teil.x0 as usize..teil.x1 as usize {
                            let i = if flip { x * h + h - 1 - y } else { (w - 1 - x) * h + y };
                            puffer.bild.px[y * w + x] = z.p.px[i];
                        }
                    }
                });
                puffer.besitzer = Some(besitzer);
            }
            let mut beruehrt = crate::grafik::LEER;
            self.sichtbare_fensterteile(s, clip, |teil| {
                let aenderung = {
                    let mut app = Zeichner::neu(&mut puffer.bild);
                    app.bx = f.x;
                    app.by = f.y;
                    app.ox = f.x + ox;
                    app.oy = f.y + oy;
                    app.clip = teil;
                    zeichnen(&mut app);
                    app.beruehrt
                };
                z.clip = teil.schnitt(aenderung);
                z.puffer(&puffer.bild, 0, 0);
                beruehrt = beruehrt.vereinigung(aenderung);
            });
            return Ok(beruehrt);
        }
        z.bx = f.x;
        z.by = f.y;
        z.ox = f.x + ox;
        z.oy = f.y + oy;
        self.sichtbare_fensterteile(s, clip, |teil| {
            z.clip = teil;
            zeichnen(&mut z);
        });
        Ok(z.beruehrt)
    }

    /// Fensterhintergrund und Dekoration auf seine sichtbaren Bereiche zeichnen.
    pub fn direkt_fenster_zeichnen(&self, s: usize, pixel: &mut [u16], flip: bool) -> Result<Clip, DirektZeichenfehler> {
        self.app_zeichenpuffer_verwerfen();
        let f = self.slots.get(s).and_then(|fz| fz.as_ref()).and_then(|fz| fz.fenster.as_ref())
            .ok_or(DirektZeichenfehler::KeinFenster)?;
        let daten = FensterDekor {
            w: f.w, h: f.h, stil: f.stil, flags: f.flags, arbeit: f.arbeit, kopf: f.kopf,
            titel: &f.titel, arbeitsbereich: f.arbeitsbereich(&self.skin),
        };
        let mut z = self.direkt_flaeche(pixel, flip)?;
        z.bx = f.x;
        z.by = f.y;
        z.ox = f.x;
        z.oy = f.y;
        let aktiv = self.aktiv() == Some(s);
        self.sichtbare_fensterteile(s, self.fenster_rechteck(s), |teil| {
            z.clip = teil;
            fenster_auf(&mut z, &daten, &self.skin, aktiv, self.farben[4]);
        });
        Ok(z.beruehrt)
    }

    pub(crate) fn direkt_knopf_zeichnen(
        &self, s: usize, pixel: &mut [u16], flip: bool, rechteck: (i32, i32, i32, i32), farbe: u32,
    ) -> Result<Clip, DirektZeichenfehler> {
        self.app_zeichenpuffer_verwerfen();
        let f = self.slots.get(s).and_then(|fz| fz.as_ref()).and_then(|fz| fz.fenster.as_ref())
            .ok_or(DirektZeichenfehler::KeinFenster)?;
        let mut z = self.direkt_flaeche(pixel, flip)?;
        z.bx = f.x;
        z.by = f.y;
        z.ox = f.x;
        z.oy = f.y;
        let clip = if matches!(f.stil, 3 | 4) {
            let (ax, ay, aw, ah) = f.arbeitsbereich(&self.skin);
            Clip { x0: f.x + ax, y0: f.y + ay, x1: f.x + ax + aw, y1: f.y + ay + ah }
        } else {
            self.fenster_rechteck(s)
        };
        let (x, y, w, h) = rechteck;
        self.sichtbare_fensterteile(s, clip, |teil| {
            z.clip = teil;
            knopf_zeichnen(&mut z, x, y, w, h, farbe);
        });
        Ok(z.beruehrt)
    }

    /// Q2.2: Fenster, deren Programm gerade neu zeichnet (12.1 ohne 12.2,
    /// höchstens [`NEUZEICHNEN_HALTEN_NS`] lang – ein Programm, das 12.2
    /// vergisst, hält den Schirm so nicht an).
    pub fn in_arbeit(&mut self, jetzt_ns: u64) -> Vec<Clip> {
        /// längere Pause zwischen zwei Bildern: das Halten beginnt neu
        const HALTEN_LUECKE_NS: u64 = 50_000_000;
        let mut aus = Vec::new();
        for s in 0..self.slots.len() {
            let Some(f) = self.slots[s].as_mut() else { continue };
            let zeichnet = f.neuzeichnen_seit.is_some_and(|t| jetzt_ns.saturating_sub(t) < NEUZEICHNEN_HALTEN_NS);
            if !zeichnet {
                f.gehalten_seit = None;
                continue;
            }
            let seit = match f.gehalten_seit {
                Some((b, zuletzt)) if jetzt_ns.saturating_sub(zuletzt) <= HALTEN_LUECKE_NS => b,
                _ => jetzt_ns,
            };
            f.gehalten_seit = Some((seit, jetzt_ns));
            if jetzt_ns.saturating_sub(seit) >= NEUZEICHNEN_HALTEN_NS {
                // lange genug gehalten: dieses Bild zeigt den Stand
                f.gehalten_seit = None;
                continue;
            }
            let r = self.fenster_rechteck(s);
            if !r.leer() {
                aus.push(r);
            }
        }
        aus
    }

    /// Fenster in Slot `s` als geändert merken.
    pub fn markiere_fenster(&mut self, s: usize) {
        let r = self.fenster_rechteck(s);
        self.markiere(r);
    }

    /// Geänderte Bereiche abholen (und vergessen).
    pub fn schmutz_holen(&mut self) -> Vec<Clip> {
        std::mem::take(&mut self.schmutz)
    }

    pub fn slot_von(&self, tid: u32) -> Option<usize> {
        self.slots.iter().position(|s| s.as_ref().is_some_and(|f| f.tid == tid))
    }

    pub fn faden(&mut self, tid: u32) -> Option<&mut FadenZ> {
        let s = self.slot_von(tid)?;
        self.slots[s].as_mut()
    }

    /// Slot des aktiven Fensters: oberstes normales (Ebene 0), nicht
    /// minimiertes Fenster; gibt es keines, das oberste überhaupt.
    pub fn aktiv(&self) -> Option<usize> {
        let sichtbar = |s: usize, nur_normal: bool| {
            self.slots[s].as_ref().and_then(|f| f.fenster.as_ref()).is_some_and(|f| !f.minimiert && (!nur_normal || f.ebene == 0))
        };
        self.stapel.iter().rev().copied().find(|&s| sichtbar(s, true)).or_else(|| self.stapel.iter().rev().copied().find(|&s| sichtbar(s, false)))
    }

    fn ebene_von(&self, s: usize) -> i32 {
        self.slots[s].as_ref().and_then(|f| f.fenster.as_ref()).map_or(0, |f| f.ebene)
    }

    /// Fenster in Slot `s` an die richtige Stelle seiner Ebene (oben in ihr).
    fn einreihen(&mut self, s: usize) {
        self.stapel.retain(|&x| x != s);
        let e = self.ebene_von(s);
        let pos = self.stapel.iter().position(|&x| self.ebene_von(x) > e).unwrap_or(self.stapel.len());
        self.stapel.insert(pos, s);
    }

    /// Funktion 18.25.2: Ebene setzen.
    pub fn ebene_setzen(&mut self, s: usize, ebene: i32) -> bool {
        let alt_aktiv = self.aktiv();
        let alt_position = self.stapel.iter().position(|&slot| slot == s);
        let Some(f) = self.slots.get_mut(s).and_then(|f| f.as_mut()).and_then(|f| f.fenster.as_mut()) else { return false };
        let alt_ebene = f.ebene;
        f.ebene = ebene.clamp(-2, 1);
        f.immer_oben = f.ebene == 1;
        self.einreihen(s);
        self.markiere_fenster(s);
        let neu_aktiv = self.aktiv();
        if alt_aktiv != neu_aktiv {
            for a in [alt_aktiv, neu_aktiv].into_iter().flatten() {
                self.kopf_neu(a);
                self.markiere_fenster(a);
            }
        }
        if alt_ebene != self.ebene_von(s) || alt_position != self.stapel.iter().position(|&slot| slot == s) {
            self.direkt_beschaedigt(self.fenster_rechteck(s));
        }
        true
    }

    pub fn faden_neu(&mut self, tid: u32, pid: u32, name: &str) {
        let z = FadenZ {
            tid,
            pid,
            name: name.into(),
            maske: 7,
            redraw: true,
            tasten: VecDeque::new(),
            gedrueckte_knoepfe: VecDeque::new(),
            neuzeichnen_seit: None,
            direkt_redraw: DirektRedraw::default(),
            gehalten_seit: None,
            maus_ev: false,
            maus_ereignisse: 0,
            druck_lage: None,
            hg_ev: false,
            ipc_ev: false,
            netz_ev: false,
            tasten_modus: 0,
            scroll: (0, 0),
            zoom: (1000, 0, 0),
            wartet: false,
            fenster: None,
        };
        match self.slots.iter().skip(2).position(Option::is_none) {
            Some(i) => self.slots[i + 2] = Some(z),
            None => self.slots.push(Some(z)),
        }
    }

    pub fn faden_weg(&mut self, tid: u32) {
        self.fokus_weg(tid);
        if let Some(einzelbild) = self.einzelbild.as_mut()
            && einzelbild.besitzer == Some(tid)
        {
            einzelbild.besitzer = None;
        }
        if let Some(s) = self.slot_von(tid) {
            let alt_aktiv = self.aktiv();
            let alt = self.fenster_rechteck(s);
            self.markiere_fenster(s);
            let hatte_fenster = self.slots[s].as_ref().is_some_and(|f| f.fenster.is_some());
            self.slots[s] = None;
            if self.listen_beobachter == Some(tid) {
                self.listen_beobachter = None;
            }
            self.nach_fenster_weg(s, hatte_fenster, alt_aktiv);
            self.direkt_beschaedigt(alt);
        }
    }

    /// Fenster des Fadens `tid` sofort vom Schirm (und aus der Taskleiste)
    /// nehmen; der Faden läuft weiter (ESP32-OS-Erweiterung). Extremtest
    /// 7.12.: der Browser speicherte nach dem Schliessen noch bis zu 4,7 s
    /// Verlauf und Cookies – so lange stand sein Fenster und fing die
    /// nächsten Tipps ab, die dem Fenster dahinter galten.
    pub fn fenster_entfernen(&mut self, tid: u32) {
        let Some(s) = self.slot_von(tid) else { return };
        if !self.slots[s].as_ref().is_some_and(|f| f.fenster.is_some()) {
            return;
        }
        self.fokus_weg(tid);
        let alt_aktiv = self.aktiv();
        let alt = self.fenster_rechteck(s);
        self.markiere_fenster(s);
        if let Some(f) = self.slots[s].as_mut() {
            f.fenster = None;
        }
        let beobachter = self.listen_beobachter == Some(tid);
        self.nach_fenster_weg(s, !beobachter, alt_aktiv);
        self.direkt_beschaedigt(alt);
    }

    /// Zeiger (Touchpad) und Textfokus eines Fadens freigeben.
    fn fokus_weg(&mut self, tid: u32) {
        if self.touchpad && self.zeiger.iter().flatten().any(|(t, _)| *t == tid) {
            let r = self.zeiger_rechteck();
            self.markiere(r);
        }
        for z in self.zeiger.iter_mut() {
            if z.as_ref().is_some_and(|(t, _)| *t == tid) {
                *z = None;
            }
        }
        if self.textfokus == Some(tid) {
            self.textfokus = None;
            self.textfeld = None;
            self.tastatur_manuell = None;
        }
    }

    /// Nach dem Entfernen des Fensters in Slot `s`: Stapel, Taskleiste,
    /// gehaltener Druck, neues aktives Fenster.
    fn nach_fenster_weg(&mut self, s: usize, liste_melden: bool, alt_aktiv: Option<usize>) {
        let tid = self.slots.get(s).and_then(Option::as_ref).map(|f| f.tid);
        if let Some(einzelbild) = self.einzelbild.as_mut()
            && tid.is_some() && einzelbild.besitzer == tid
        {
            einzelbild.besitzer = None;
        }
        self.stapel.retain(|&x| x != s);
        if liste_melden {
            self.liste_geaendert();
        }
        if self.druck.is_some_and(|d| d.0 == s) {
            self.druck = None;
        }
        if alt_aktiv == Some(s)
            && let Some(n) = self.aktiv()
        {
            self.kopf_neu(n);
            self.markiere_fenster(n);
            self.direkt_beschaedigt(self.fenster_rechteck(n));
        }
    }

    /// Fenster nach oben holen (innerhalb seiner Ebene) und – bei Ebene 0 –
    /// aktivieren. Minimierte Fenster werden wiederhergestellt.
    pub fn aktivieren(&mut self, s: usize) {
        let alt = self.aktiv();
        let war_oben = self.stapel.last() == Some(&s);
        // Wiederhergestellt (war minimiert): immer neu zusammensetzen – auch
        // wenn es schon oben lag und das aktive Fenster gleich bleibt
        // (Fenster der Ebene ≥ 1 wie die Bildschirmtastatur werden nie aktiv).
        let mut war_minimiert = false;
        if let Some(f) = self.slots[s].as_mut().and_then(|f| f.fenster.as_mut())
            && f.minimiert
        {
            f.minimiert = false;
            war_minimiert = true;
        }
        self.einreihen(s);
        let neu = self.aktiv();
        if alt != neu || war_minimiert || !war_oben {
            self.liste_geaendert();
        }
        if alt != neu {
            if let Some(a) = alt {
                self.kopf_neu(a);
                self.markiere_fenster(a);
                self.direkt_beschaedigt(self.fenster_rechteck(a));
            }
        }
        if !war_oben || alt != neu || war_minimiert {
            self.kopf_neu(s);
            self.markiere_fenster(s);
            self.direkt_beschaedigt(self.fenster_rechteck(s));
        }
    }

    /// Allen Programmen mit Fenster ein Neuzeichnen-Ereignis schicken (z. B.
    /// nach dem Wechsel der Sprache oder des Hintergrunds).
    pub fn alle_neu_zeichnen(&mut self) {
        for fz in self.slots.iter_mut().flatten() {
            if fz.fenster.is_some() {
                fz.redraw = true;
            }
        }
        self.direkt_beschaedigt(Clip { x0: 0, y0: 0, x1: self.w, y1: self.h });
        wecken();
    }

    /// Kopf (Titelleiste) eines Fensters neu zeichnen (aktiv/inaktiv).
    pub fn kopf_neu(&mut self, s: usize) {
        self.rahmen_neu(s);
    }

    /// Rahmen und Kopf eines Skin-Fensters neu zeichnen (Programminhalt bleibt).
    pub fn rahmen_neu(&mut self, s: usize) {
        let aktiv = self.aktiv() == Some(s);
        let skin = self.skin.clone();
        let titel_farbe = self.farben[4];
        if let Some(f) = self.slots[s].as_mut().and_then(|f| f.fenster.as_mut())
            && matches!(f.stil, 3 | 4)
        {
            rahmen_zeichnen(f, &skin, aktiv);
            kopf_zeichnen(f, &skin, aktiv, titel_farbe);
        }
    }

    /// Oberstes Fenster unter (x, y).
    pub fn fenster_bei(&self, x: i32, y: i32) -> Option<usize> {
        self.stapel.iter().rev().copied().find(|&s| {
            self.slots[s].as_ref().and_then(|f| f.fenster.as_ref()).is_some_and(|f| f.enthaelt(x, y))
        })
    }

    /// Hintergrundbild (Funktion 15) auf Bildschirmgrösse bringen (15.3/15.9).
    pub fn hintergrund_rendern(&mut self) {
        let (bw, bh) = self.hg_groesse;
        if bw == 0 || bh == 0 || self.hg_daten.len() < (bw * bh * 3) as usize {
            self.hintergrund_bild = None;
        } else {
            let (w, h) = (self.w as usize, self.h as usize);
            let mut p = Puffer::neu(w, h, 0);
            for y in 0..h {
                for x in 0..w {
                    let (sx, sy) = if self.hg_modus == 1 {
                        (x as u32 % bw, y as u32 % bh)
                    } else {
                        ((x as u64 * u64::from(bw) / w as u64) as u32, (y as u64 * u64::from(bh) / h as u64) as u32)
                    };
                    let o = ((sy * bw + sx) * 3) as usize;
                    let c = u32::from(self.hg_daten[o + 2]) << 16 | u32::from(self.hg_daten[o + 1]) << 8 | u32::from(self.hg_daten[o]);
                    p.px[y * w + x] = zu565(c);
                }
            }
            self.hintergrund_bild = Some(p);
        }
        self.hg_zuletzt = Clip { x0: 0, y0: 0, x1: self.w, y1: self.h };
        self.alles();
        for fz in self.slots.iter_mut().flatten() {
            fz.hg_ev = true;
        }
        wecken();
    }

    /// Fensterliste für die Taskleiste (ESP32-OS-Erweiterung).
    pub fn fenster_liste(&self) -> Vec<FensterInfo> {
        let aktiv = self.aktiv();
        self.stapel
            .iter()
            .filter_map(|&s| {
                let fz = self.slots[s].as_ref()?;
                let f = fz.fenster.as_ref()?;
                Some(FensterInfo {
                    slot: s,
                    pid: fz.pid,
                    tid: fz.tid,
                    titel: if f.titel.is_empty() { fz.name.clone() } else { f.titel.clone() },
                    aktiv: aktiv == Some(s),
                    minimiert: f.minimiert,
                    ebene: f.ebene,
                })
            })
            .collect()
    }

    /// Zeigerbild an der aktuellen Mausposition (Fenster darunter bestimmt).
    fn zeigerbild(&self) -> &crate::zeiger::Zeigerbild {
        let h = self
            .fenster_bei(self.maus.x, self.maus.y)
            .and_then(|s| self.slots[s].as_ref()?.fenster.as_ref())
            .map_or(0, |f| f.zeiger);
        match h.checked_sub(1).and_then(|i| self.zeiger.get(i as usize)).and_then(|z| z.as_ref()) {
            Some((_, b)) => b,
            None => &self.pfeil,
        }
    }

    /// Bildschirmrechteck des Zeigers (für Dirty-Rects).
    pub fn zeiger_rechteck(&self) -> Clip {
        let z = self.zeigerbild();
        let (x, y) = (self.maus.x - z.hot.0, self.maus.y - z.hot.1);
        Clip { x0: x, y0: y, x1: x + 32, y1: y + 32 }
    }

    /// Nur das Rechteck `r` zusammensetzen (Dirty-Rect).
    pub fn komponieren_teil(&self, ziel: &mut Puffer, r: Clip) {
        self.komponieren_versetzt(ziel, r, 0);
    }

    /// Bildschirmzeilen ab `y` in einen bildschirmbreiten Streifen zusammensetzen.
    pub fn komponieren_streifen(&self, ziel: &mut Puffer, y: usize) {
        assert_eq!(ziel.w, self.w as usize, "Streifenbreite");
        assert!(y <= self.h as usize && ziel.h <= self.h as usize - y, "Streifen ausserhalb des Bildschirms");
        let y = y as i32;
        let r = Clip { x0: 0, y0: y, x1: self.w, y1: y + ziel.h as i32 };
        self.komponieren_versetzt(ziel, r, y);
    }

    fn komponieren_versetzt(&self, ziel: &mut Puffer, r: Clip, y_ursprung: i32) {
        let mut z = Zeichner::neu(ziel);
        z.clip = z.clip.schnitt(r.verschoben(0, -y_ursprung));
        if z.clip.leer() {
            return;
        }
        let (x0, y0) = (z.clip.x0, z.clip.y0 + y_ursprung);
        let (cw, ch) = (z.clip.x1 - z.clip.x0, z.clip.y1 - z.clip.y0);
        z.oy = -y_ursprung;
        // Fenster sind undurchsichtige Rechtecke: ab dem obersten, das das
        // Rechteck ganz bedeckt, ist alles darunter unsichtbar (B5: beim
        // Scrollen im Browser setzt der Compositor sonst Hintergrund, Bild
        // und alle Fenster neu – und hält dabei die Sperre)
        let bedeckt = self.stapel.iter().rposition(|&s| {
            self.slots[s].as_ref().and_then(|f| f.fenster.as_ref()).is_some_and(|f| {
                !f.minimiert
                    && f.x <= x0
                    && f.y <= y0
                    && f.x + f.buf.w as i32 >= x0 + cw
                    && f.y + f.buf.h as i32 >= y0 + ch
            })
        });
        if bedeckt.is_none() {
            z.fuellen565(x0, y0, cw, ch, zu565(self.hintergrund));
            if let Some(b) = &self.hintergrund_bild {
                z.puffer(b, 0, 0);
            }
        }
        for &s in &self.stapel[bedeckt.unwrap_or(0)..] {
            if let Some(f) = self.slots[s].as_ref().and_then(|f| f.fenster.as_ref())
                && !f.minimiert
            {
                z.puffer(&f.buf, f.x, f.y);
            }
        }
        // Zeiger obenauf (nur im Touchpad-Modus sichtbar)
        if self.touchpad {
            let zb = self.zeigerbild();
            let (x0, y0) = (self.maus.x - zb.hot.0, self.maus.y - zb.hot.1);
            for yy in 0..32 {
                for xx in 0..32 {
                    let p = zb.px[(yy * 32 + xx) as usize];
                    if p >> 24 >= 128 {
                        z.pixel(x0 + xx, y0 + yy, p & 0xFF_FFFF);
                    }
                }
            }
        }
    }

    /// Bildschirm zusammensetzen (ein Weg für Vollbild und Dirty-Rects).
    pub fn komponieren(&self, ziel: &mut Puffer) {
        self.komponieren_teil(ziel, Clip { x0: 0, y0: 0, x1: self.w, y1: self.h });
    }

    // ---------------------------------------------------------- Eingabe

    /// Zeiger an (x, y) mit Tastenzustand `tasten` (Bit 0 links, 1 rechts, 2 Mitte).
    pub fn maus(&mut self, x: i32, y: i32, tasten: u32) {
        let x = x.clamp(0, self.w - 1);
        let y = y.clamp(0, self.h - 1);
        let alt = self.maus.tasten;
        let gedrueckt = tasten & !alt;
        let los = alt & !tasten;
        let bewegt = x != self.maus.x || y != self.maus.y;
        if self.touchpad && bewegt {
            let alt = self.zeiger_rechteck();
            self.markiere(alt);
        }
        self.maus.x = x;
        self.maus.y = y;
        if self.touchpad && bewegt {
            let neu = self.zeiger_rechteck();
            self.markiere(neu);
        }
        self.maus.tasten = tasten;
        if gedrueckt & 3 != 0 {
            if let Some(s) = self.fenster_bei(x, y) {
                if self.ebene_von(s) >= -1 {
                    self.aktivieren(s);
                }
                // alte Knöpfe nur während des Neuzeichnens (höchstens
                // NEUZEICHNEN_HALTEN_NS, Review Q2: nicht für immer)
                let jetzt = crate::zeit::nanos();
                let zeichnet = self.slots[s]
                    .as_ref()
                    .and_then(|f| f.neuzeichnen_seit)
                    .is_some_and(|t| jetzt.saturating_sub(t) < NEUZEICHNEN_HALTEN_NS);
                if let Some(f) = self.slots[s].as_ref().and_then(|f| f.fenster.as_ref())
                    && let Some(k) = knopf_bei(f, x - f.x, y - f.y).or_else(|| {
                        f.knoepfe_vorher.iter().rev().filter(|_| zeichnet).find(|k| k.enthaelt(x - f.x, y - f.y))
                    })
                {
                    self.druck = Some((s, k.id, tasten, (k.x, k.y, k.w, k.h)));
                }
            }
        }
        if los != 0
            && let Some((s, id, t, (kx, ky, kw, kh))) = self.druck
            && los & t != 0
        {
            self.druck = None;
            let noch_drin = self.slots[s]
                .as_ref()
                .and_then(|f| f.fenster.as_ref())
                .is_some_and(|f| (kx..kx + kw).contains(&(x - f.x)) && (ky..ky + kh).contains(&(y - f.y)));
            if noch_drin {
                if id == 0xFFFF {
                    let alt = self.fenster_rechteck(s);
                    self.markiere_fenster(s);
                    if let Some(f) = self.slots[s].as_mut().and_then(|f| f.fenster.as_mut()) {
                        f.minimiert = true;
                    }
                    self.direkt_beschaedigt(alt);
                    if let Some(aktiv) = self.aktiv() {
                        self.direkt_beschaedigt(self.fenster_rechteck(aktiv));
                    }
                } else if let Some(fz) = self.slots[s].as_mut()
                    && fz.gedrueckte_knoepfe.len() < KNOPF_PUFFER
                {
                    fz.gedrueckte_knoepfe.push_back(id << 8 | (t & !1 & 0xFF));
                }
            }
        }
        if bewegt || gedrueckt != 0 || los != 0 {
            let aktiv = self.aktiv();
            // Über einem System-Fenster der obersten Ebene (Tastatur, Taskleiste,
            // Kontextmenü) gehört die Maus nur diesem – wie in KolibriOS, wo das
            // angeklickte Fenster aktiv würde und die anderen nichts merken.
            let system = self.fenster_bei(x, y).filter(|&s| self.ebene_von(s) >= 1);
            for (s, fz) in self.slots.iter_mut().enumerate() {
                let Some(fz) = fz else { continue };
                if system.is_some_and(|sy| sy != s) {
                    continue;
                }
                let inaktiv_sperre = fz.maske & 0x8000_0000 != 0 && aktiv != Some(s);
                let aussen = fz.maske & 0x4000_0000 != 0
                    && !fz.fenster.as_ref().is_some_and(|f| f.enthaelt(x, y));
                if !inaktiv_sperre && !aussen {
                    fz.maus_ev = true;
                    fz.maus_ereignisse |= (gedrueckt & 7) << 8 | (los & 7) << 16;
                    if gedrueckt != 0 {
                        fz.druck_lage = Some((x, y));
                    }
                }
            }
        }
        wecken();
    }

    /// Slot des Fensters, dessen Kopf (Titelleiste ohne Systemknöpfe) bei
    /// (x, y) liegt – nur Skin-Fenster der Ebene 0.
    pub fn kopf_bei(&self, x: i32, y: i32) -> Option<usize> {
        let s = self.fenster_bei(x, y)?;
        let f = self.slots[s].as_ref()?.fenster.as_ref()?;
        let (lx, ly) = (x - f.x, y - f.y);
        let im_kopf = matches!(f.stil, 3 | 4) && ly < self.skin.hoehe && f.ebene == 0;
        let auf_knopf = f.knoepfe.iter().any(|k| lx >= k.x && ly >= k.y && lx < k.x + k.w && ly < k.y + k.h);
        (im_kopf && !auf_knopf).then_some(s)
    }

    /// Liegt (x, y) in der Zeichenfläche des obersten Fensters an dieser
    /// Stelle (und nicht auf einem Knopf)?
    pub fn zeichenflaeche_bei(&self, x: i32, y: i32) -> bool {
        let Some(f) = self.fenster_bei(x, y).and_then(|s| self.slots[s].as_ref()).and_then(|f| f.fenster.as_ref()) else { return false };
        let (lx, ly) = (x - f.x, y - f.y);
        let auf_knopf = f.knoepfe.iter().any(|k| lx >= k.x && ly >= k.y && lx < k.x + k.w && ly < k.y + k.h);
        !f.minimiert && !auf_knopf && f.zeichenflaeche.is_some_and(|(zx, zy, zw, zh)| lx >= zx && ly >= zy && lx < zx + zw && ly < zy + zh)
    }

    /// Fenster um (dx, dy) verschieben (Titelleiste ziehen). Unbewegliche
    /// und maximierte Fenster bleiben; die Titelleiste bleibt erreichbar.
    pub fn verschieben(&mut self, s: usize, dx: i32, dy: i32) {
        let (sw, sh) = (self.w, self.h);
        let hoehe = self.skin.hoehe;
        let alt = self.fenster_rechteck(s);
        let Some(f) = self.slots[s].as_mut().and_then(|f| f.fenster.as_mut()) else { return };
        if f.unbeweglich || f.vor_max.is_some() {
            return;
        }
        f.x = (f.x + dx).clamp(-f.w + 60, sw - 60);
        f.y = (f.y + dy).clamp(0, sh - hoehe);
        self.markiere(alt);
        self.markiere_fenster(s);
        let neu = self.fenster_rechteck(s);
        if alt != neu { self.direkt_beschaedigt(alt.vereinigung(neu)); }
    }

    /// Maximieren bzw. wiederherstellen (Doppeltipp auf die Titelleiste).
    /// Neue Grösse → Redraw-Ereignis an das Programm.
    pub fn maximieren_umschalten(&mut self, s: usize) {
        let (l, o, r, u) = self.arbeitsflaeche;
        let direkt = self.direkt_redraw_aktiv;
        let skin = self.skin.clone();
        let titel_farbe = self.farben[4];
        let alt = self.fenster_rechteck(s);
        self.aktivieren(s);
        let Some(fz) = self.slots[s].as_mut() else { return };
        let Some(f) = fz.fenster.as_mut() else { return };
        if f.stil == 4 || f.unbeweglich {
            return; // feste Grösse
        }
        let vorher = f.vor_max;
        let (x, y, w, h) = match f.vor_max.take() {
            Some(v) => v,
            None => {
                f.vor_max = Some((f.x, f.y, f.w, f.h));
                (l, o, r - l + 1, u - o + 1)
            }
        };
        let buf = if direkt {
            Puffer::neu(0, 0, 0)
        } else {
            let Some(buf) = Puffer::versuche(w as usize, h as usize, f.arbeit & 0xFF_FFFF, crate::prozess::system_frei()) else {
                f.vor_max = vorher;
                return;
            };
            buf
        };
        f.x = x;
        f.y = y;
        f.w = w;
        f.h = h;
        f.buf = buf;
        if !direkt {
            fenster_zeichnen(f, &skin, true, titel_farbe);
        }
        fz.redraw = true;
        self.markiere(alt);
        self.markiere_fenster(s);
        self.direkt_beschaedigt(alt.vereinigung(self.fenster_rechteck(s)));
        wecken();
    }

    /// Zoom-Geste an das aktive Fenster (Faktor in Tausendstel, Mittelpunkt).
    pub fn zoom(&mut self, faktor_tausendstel: u32, mx: i32, my: i32) {
        if let Some(fz) = self.aktiv().and_then(|s| self.slots[s].as_mut()) {
            let z = u64::from(fz.zoom.0) * u64::from(faktor_tausendstel) / 1000;
            fz.zoom = (z.clamp(1, 1_000_000) as u32, mx, my);
            fz.maus_ev = true;
        }
        wecken();
    }

    /// Rollrad/Wischen: an das aktive Fenster (Funktion 37.7).
    pub fn scroll(&mut self, dx: i32, dy: i32) {
        if let Some(fz) = self.aktiv().and_then(|s| self.slots[s].as_mut()) {
            fz.maus_ereignisse |= if dy != 0 { 1 << 15 } else { 0 } | if dx != 0 { 1 << 23 } else { 0 };
            fz.scroll.0 += dx;
            fz.scroll.1 += dy;
            fz.maus_ev = true;
        }
        wecken();
    }

    /// Taste an das aktive Fenster: `code` = Rückgabewert von Funktion 2
    /// (al=0, ah=ASCII, Bits 16–23 Scancode).
    pub fn taste(&mut self, code: u32) {
        if let Some(fz) = self.aktiv().and_then(|s| self.slots[s].as_mut())
            && fz.tasten.len() < 120
        {
            fz.tasten.push_back(code);
        }
        wecken();
    }
}

/// Q2.2: So lange hält der Bildschirm ein Fenster zurück, dessen Programm
/// neu zeichnet (danach zeigt er es trotzdem).
pub const NEUZEICHNEN_HALTEN_NS: u64 = 100_000_000;

/// Zustand einer angeforderten vollständigen Neuzeichnung im Direktmodus.
#[derive(Default)]
pub struct DirektRedraw {
    pending: bool,
    depth: u32,
    full_depth: Option<u32>,
    again: bool,
    since_ns: u64,
    warned: bool,
    transaction_since_ns: u64,
    partial_hold_since_ns: Option<u64>,
    partial_warned: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum DirektRedrawStand {
    Fertig,
    Warten,
    Abgelaufen { warnen: bool },
}

#[derive(Debug, PartialEq, Eq)]
pub enum DirektRedrawEnde {
    NichtBegonnen,
    InArbeit,
    Fertig,
    Erneut,
}

impl DirektRedraw {
    pub fn anfordern(&mut self, jetzt_ns: u64) {
        if !self.pending || self.warned || (self.full_depth.is_some() && !self.again) {
            self.since_ns = jetzt_ns;
            self.warned = false;
        }
        self.pending = true;
        if self.full_depth.is_some() {
            self.again = true;
        }
    }

    /// Beginnt eine vollständige oder partielle Transaktion.
    pub fn beginnen(&mut self, jetzt_ns: u64, vollstaendig: bool) -> Result<(), &'static str> {
        let depth = self.depth;
        self.depth = depth.checked_add(1).ok_or("redraw nesting limit exceeded")?;
        if depth == 0 {
            self.transaction_since_ns = jetzt_ns;
        }
        if vollstaendig && self.full_depth.is_none() {
            if !self.pending {
                self.pending = true;
                self.since_ns = jetzt_ns;
                self.warned = false;
            }
            self.full_depth = Some(depth);
            self.again = false;
        }
        Ok(())
    }

    pub fn beenden(&mut self) -> DirektRedrawEnde {
        if self.depth == 0 {
            return DirektRedrawEnde::NichtBegonnen;
        }
        self.depth -= 1;
        if self.full_depth != Some(self.depth) {
            return DirektRedrawEnde::InArbeit;
        }
        self.full_depth = None;
        if self.again {
            self.again = false;
            DirektRedrawEnde::Erneut
        } else {
            self.pending = false;
            DirektRedrawEnde::Fertig
        }
    }

    pub fn stand(&mut self, jetzt_ns: u64) -> DirektRedrawStand {
        if !self.pending {
            if self.depth == 0 {
                self.partial_hold_since_ns = None;
                self.partial_warned = false;
                DirektRedrawStand::Fertig
            } else {
                let seit = *self.partial_hold_since_ns.get_or_insert(self.transaction_since_ns);
                if jetzt_ns.saturating_sub(seit) < NEUZEICHNEN_HALTEN_NS {
                    DirektRedrawStand::Warten
                } else {
                    let warnen = !self.partial_warned;
                    self.partial_warned = true;
                    DirektRedrawStand::Abgelaufen { warnen }
                }
            }
        } else if jetzt_ns.saturating_sub(self.since_ns) < NEUZEICHNEN_HALTEN_NS {
            DirektRedrawStand::Warten
        } else {
            let warnen = !self.warned;
            self.warned = true;
            DirektRedrawStand::Abgelaufen { warnen }
        }
    }
}

/// Höchstens so viele gedrückte Knöpfe warten je Faden (wie die
/// Tastenwarteschlange begrenzt, falls ein Programm nie abholt).
const KNOPF_PUFFER: usize = 32;

fn knopf_bei(f: &Fenster, x: i32, y: i32) -> Option<&Knopf> {
    f.knoepfe.iter().rev().find(|k| k.enthaelt(x, y))
}

impl Knopf {
    fn enthaelt(&self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
}

fn heller(c: u32, d: i32) -> u32 {
    let k = |v: u32| (v as i32 + d).clamp(0, 255) as u32;
    k(c >> 16 & 0xFF) << 16 | k(c >> 8 & 0xFF) << 8 | k(c & 0xFF)
}

/// Knopf zeichnen (3D-Stil: Verlauf, helle Kante oben/links, dunkle unten/rechts).
pub fn knopf_zeichnen(z: &mut Zeichner<'_>, x: i32, y: i32, w: i32, h: i32, farbe: u32) {
    for k in 0..h {
        let c = heller(farbe, 24 - (k * 40 / h.max(1)));
        z.fuellen565(x, y + k, w, 1, zu565(c));
    }
    let hell = heller(farbe, 60);
    let dunkel = heller(farbe, -70);
    z.fuellen565(x, y, w, 1, zu565(hell));
    z.fuellen565(x, y, 1, h, zu565(hell));
    z.fuellen565(x, y + h - 1, w, 1, zu565(dunkel));
    z.fuellen565(x + w - 1, y, 1, h, zu565(dunkel));
}

/// Bitmap an (x, 0) in den Zeichner kopieren.
fn bitmap(z: &mut Zeichner<'_>, b: &crate::skin::Bild, x: i32) {
    for yy in 0..b.h {
        for xx in 0..b.w {
            z.pixel(x + xx, yy, b.px[(yy * b.w + xx) as usize]);
        }
    }
}

/// Kopf eines Skin-Fensters (Stil 3/4) inkl. Titel – wie
/// `drawwindow_IV_caption` (links-Bitmap, Basis gekachelt, oper rechts) und
/// `window._.draw_window_caption` (Titel 8×16 in Farbe `grab_text`).
pub fn kopf_zeichnen(f: &mut Fenster, skin: &Skin, aktiv: bool, titel_farbe: u32) {
    let (w, h) = (f.w, f.h);
    let titel = &f.titel;
    let flags = f.flags;
    let mut z = Zeichner::neu(&mut f.buf);
    kopf_auf(&mut z, w, h, titel, flags, skin, aktiv, titel_farbe);
}

fn kopf_auf(z: &mut Zeichner<'_>, w: i32, h: i32, titel: &str, flags: u32, skin: &Skin, aktiv: bool, titel_farbe: u32) {
    let hoehe = skin.hoehe;
    let mit_titel = flags & 1 != 0;
    let clip = z.clip;
    z.clip = clip.schnitt(Clip { x0: z.ox, y0: z.oy, x1: z.ox + w, y1: z.oy + hoehe.min(h) });
    match &skin.bilder {
        Some(b) => {
            let [links, oper, basis] = if aktiv { &b.aktiv } else { &b.inaktiv };
            bitmap(z, links, 0);
            let ende = w - oper.w;
            let mut x = links.w;
            while basis.w > 0 && x < ende {
                bitmap(z, basis, x);
                x += basis.w;
            }
            bitmap(z, oper, ende);
        }
        None => {
            let c = if aktiv { skin.kopf_aktiv } else { skin.kopf_inaktiv };
            for k in 0..hoehe {
                z.fuellen565(0, k, w, 1, zu565(heller(c, 20 - k * 30 / hoehe.max(1))));
            }
            let aussen = if aktiv { skin.rahmen_aktiv.1 } else { skin.rahmen_inaktiv.1 };
            z.fuellen565(0, 0, w, 1, zu565(aussen));
            z.fuellen565(0, 0, 1, hoehe, zu565(aussen));
            z.fuellen565(w - 1, 0, 1, hoehe, zu565(aussen));
            for (b, zeichen) in [(skin.knopf_zu, b'x'), (skin.knopf_min, b'_')] {
                let bx = if b.0 < 0 { w + b.0 } else { b.0 };
                knopf_zeichnen(z, bx, b.1, b.2, b.3, if zeichen == b'x' { 0xB03030 } else { c });
                let gl = [u32::from(zeichen)];
                let cx = bx + (b.2 - 6) / 2;
                let cy = b.1 + (b.3 - 9) / 2 - if zeichen == b'x' { 1 } else { 2 };
                let farbe = zu565(0xFFFFFF);
                schrift::zeichnen(&gl, Kodierung::Cp866Klein, 1, cx, cy, &mut |x, y, w, h| z.fuellen565(x, y, w, h, farbe), None);
            }
        }
    }
    let (l, o, r, u) = skin.raender;
    if mit_titel && !titel.is_empty() && w - l - r > 0 {
        let zeichen = schrift::zeichen(titel.as_bytes(), Kodierung::Utf8, false, usize::MAX);
        let n = ((w - l - r) / 8) as usize;
        let farbe = zu565(titel_farbe);
        let ty = (hoehe - u - o) / 2 + o - 8;
        schrift::zeichnen(&zeichen[..zeichen.len().min(n)], Kodierung::Utf8, 1, l, ty, &mut |x, y, w, h| {
            z.fuellen565(x, y, w, h, farbe)
        }, None);
    }
    z.clip = clip;
}

/// Rahmen eines Skin-Fensters unterhalb des Kopfes: aussen 1, rahmen 3,
/// innen 1 Pixel (`drawwindow_IV`).
pub fn rahmen_zeichnen(f: &mut Fenster, skin: &Skin, aktiv: bool) {
    let (w, h, k) = (f.w, f.h, skin.hoehe);
    let (innen, aussen, rahmen) = if aktiv { skin.rahmen_aktiv } else { skin.rahmen_inaktiv };
    let mut z = Zeichner::neu(&mut f.buf);
    rahmen_auf(&mut z, w, h, k, innen, aussen, rahmen);
}

fn rahmen_auf(z: &mut Zeichner<'_>, w: i32, h: i32, k: i32, innen: u32, aussen: u32, rahmen: u32) {
    for (i, c) in [(0, aussen), (1, rahmen), (2, rahmen), (3, rahmen), (4, innen)] {
        let c = zu565(c);
        let oben = (k - 1).max(i);
        z.fuellen565(i, h - 1 - i, w - 2 * i, 1, c);
        z.fuellen565(i, oben, 1, h - i - oben, c);
        z.fuellen565(w - 1 - i, oben, 1, h - i - oben, c);
    }
}

/// Ganzes Fenster nach Funktion 0 zeichnen (Rahmen, Kopf, Arbeitsbereich).
pub fn fenster_zeichnen(f: &mut Fenster, skin: &Skin, aktiv: bool, titel_farbe: u32) {
    let daten = FensterDekor {
        w: f.w, h: f.h, stil: f.stil, flags: f.flags, arbeit: f.arbeit, kopf: f.kopf,
        titel: &f.titel, arbeitsbereich: f.arbeitsbereich(skin),
    };
    let mut z = Zeichner::neu(&mut f.buf);
    fenster_auf(&mut z, &daten, skin, aktiv, titel_farbe);
}

struct FensterDekor<'a> {
    w: i32,
    h: i32,
    stil: u32,
    flags: u32,
    arbeit: u32,
    kopf: u32,
    titel: &'a str,
    arbeitsbereich: (i32, i32, i32, i32),
}

fn fenster_auf(z: &mut Zeichner<'_>, f: &FensterDekor<'_>, skin: &Skin, aktiv: bool, titel_farbe: u32) {
    let (w, h) = (f.w, f.h);
    let (ax, ay, aw, ah) = f.arbeitsbereich;
    let fuellen = f.flags & 4 == 0;
    match f.stil {
        3 | 4 => {
            let (innen, aussen, rahmen) = if aktiv { skin.rahmen_aktiv } else { skin.rahmen_inaktiv };
            rahmen_auf(z, w, h, skin.hoehe, innen, aussen, rahmen);
            kopf_auf(z, w, h, f.titel, f.flags, skin, aktiv, titel_farbe);
            if fuellen && h >= 26 {
                z.rechteck(ax, ay, aw, ah, f.arbeit);
            }
        }
        0 | 2 => {
            let kopf = f.kopf & 0xFF_FFFF;
            if fuellen {
                z.rechteck(0, 0, w, h, f.arbeit);
            }
            if f.flags & 1 != 0 {
                z.fuellen565(0, 0, w, 21, zu565(kopf));
            }
            let c = zu565(heller(kopf, -60));
            z.fuellen565(0, 0, w, 1, c);
            z.fuellen565(0, h - 1, w, 1, c);
            z.fuellen565(0, 0, 1, h, c);
            z.fuellen565(w - 1, 0, 1, h, c);
        }
        _ => {}
    }
}

#[cfg(test)]
mod direkt_tests {
    use super::*;

    #[test]
    fn direktarbeit_wartet_vor_dem_ersten_fenster_auf_einen_zeichner() {
        let mut welt = Welt::neu(640, 360);
        welt.direkt_redraw_einschalten(0);
        assert!(!welt.direkt_arbeit_offen(false));
        assert!(welt.direkt_arbeit_offen(true));
        welt.direkt_ziel_benoetigt = true;
        assert!(welt.direkt_arbeit_offen(false));
    }

    #[test]
    fn redraw_wartet_hoechstens_hundert_millisekunden_und_warnt_einmal() {
        let mut r = DirektRedraw::default();
        assert_eq!(r.beenden(), DirektRedrawEnde::NichtBegonnen);
        r.anfordern(10);
        assert_eq!(r.stand(10 + NEUZEICHNEN_HALTEN_NS - 1), DirektRedrawStand::Warten);
        assert_eq!(r.stand(10 + NEUZEICHNEN_HALTEN_NS), DirektRedrawStand::Abgelaufen { warnen: true });
        assert_eq!(r.stand(11 + NEUZEICHNEN_HALTEN_NS), DirektRedrawStand::Abgelaufen { warnen: false });
        r.beginnen(12 + NEUZEICHNEN_HALTEN_NS, true).unwrap();
        assert_eq!(r.beenden(), DirektRedrawEnde::Fertig);
        assert_eq!(r.stand(u64::MAX), DirektRedrawStand::Fertig);
    }

    #[test]
    fn neue_anforderung_waehrend_redraw_bleibt_nach_altem_ende_offen() {
        let mut r = DirektRedraw::default();
        r.anfordern(0);
        r.beginnen(1, true).unwrap();
        r.anfordern(20);
        r.beginnen(21, false).unwrap();
        assert_eq!(r.beenden(), DirektRedrawEnde::InArbeit);
        assert_eq!(r.beenden(), DirektRedrawEnde::Erneut);
        assert_eq!(r.stand(20 + NEUZEICHNEN_HALTEN_NS - 1), DirektRedrawStand::Warten);
        r.beginnen(30, true).unwrap();
        assert_eq!(r.beenden(), DirektRedrawEnde::Fertig);
        assert_eq!(r.stand(30), DirektRedrawStand::Fertig);
    }

    #[test]
    fn teilweises_redraw_erfuellt_keine_vollstaendige_anforderung() {
        let mut r = DirektRedraw::default();
        r.anfordern(0);
        r.beginnen(1, false).unwrap();
        assert_eq!(r.beenden(), DirektRedrawEnde::InArbeit);
        assert_eq!(r.stand(2), DirektRedrawStand::Warten);
        r.beginnen(3, false).unwrap();
        r.beginnen(4, true).unwrap();
        assert_eq!(r.beenden(), DirektRedrawEnde::Fertig);
        assert_eq!(r.beenden(), DirektRedrawEnde::InArbeit);
        assert_eq!(r.stand(5), DirektRedrawStand::Fertig);
    }

    #[test]
    fn fortlaufende_teilredraws_blockieren_nicht_unbegrenzt() {
        let mut r = DirektRedraw::default();
        r.beginnen(0, false).unwrap();
        assert_eq!(r.stand(NEUZEICHNEN_HALTEN_NS - 1), DirektRedrawStand::Warten);
        assert_eq!(r.beenden(), DirektRedrawEnde::InArbeit);
        r.beginnen(NEUZEICHNEN_HALTEN_NS, false).unwrap();
        assert_eq!(r.stand(NEUZEICHNEN_HALTEN_NS), DirektRedrawStand::Abgelaufen { warnen: true });
        assert_eq!(r.stand(NEUZEICHNEN_HALTEN_NS + 1), DirektRedrawStand::Abgelaufen { warnen: false });
        assert_eq!(r.beenden(), DirektRedrawEnde::InArbeit);
        assert_eq!(r.stand(NEUZEICHNEN_HALTEN_NS + 2), DirektRedrawStand::Fertig);
        r.beginnen(NEUZEICHNEN_HALTEN_NS + 3, false).unwrap();
        assert_eq!(r.stand(NEUZEICHNEN_HALTEN_NS + 3), DirektRedrawStand::Warten);
    }

    #[test]
    fn fensterdekoration_bleibt_wie_der_gepufferte_weg() {
        let skin = Skin::default();
        let mut f = Fenster {
            x: 0, y: 0, w: 40, h: 36, stil: 0, flags: 0, arbeit: 0xabcdef, kopf: 0x123456,
            titel: "Test".into(), buf: Puffer::neu(40, 36, 0), knoepfe: Vec::new(), knoepfe_vorher: Vec::new(),
            minimiert: false, vor_max: None, immer_oben: false, unbeweglich: false, ebene: 0,
            zeiger: 0, zeichenflaeche: None, versatz: 0,
        };
        for stil in [0, 1, 2, 3, 4] {
            for flags in [0, 1, 4] {
                for aktiv in [false, true] {
                    f.stil = stil;
                    f.flags = flags;
                    f.buf.px.fill(0x1234);
                    fenster_zeichnen(&mut f, &skin, aktiv, 0xffffff);
                    let ist = f.buf.px.clone();
                    f.buf.px.fill(0x1234);
                    let (w, h) = (f.w, f.h);
                    let (ax, ay, aw, ah) = f.arbeitsbereich(&skin);
                    match stil {
                        3 | 4 => {
                            rahmen_zeichnen(&mut f, &skin, aktiv);
                            kopf_zeichnen(&mut f, &skin, aktiv, 0xffffff);
                            if flags & 4 == 0 && h >= 26 {
                                Zeichner::neu(&mut f.buf).rechteck(ax, ay, aw, ah, f.arbeit);
                            }
                        }
                        0 | 2 => {
                            let mut z = Zeichner::neu(&mut f.buf);
                            if flags & 4 == 0 { z.rechteck(0, 0, w, h, f.arbeit); }
                            if flags & 1 != 0 { z.fuellen565(0, 0, w, 21, zu565(f.kopf)); }
                            let c = zu565(heller(f.kopf, -60));
                            z.fuellen565(0, 0, w, 1, c);
                            z.fuellen565(0, h - 1, w, 1, c);
                            z.fuellen565(0, 0, 1, h, c);
                            z.fuellen565(w - 1, 0, 1, h, c);
                        }
                        _ => {}
                    }
                    assert_eq!(ist, f.buf.px, "stil={stil}, flags={flags}, aktiv={aktiv}");
                }
            }
        }
    }

    #[test]
    fn ganzes_fenster_auf_gedrehter_flaeche() {
        let skin = Skin::default();
        let (w, h) = (24, 28);
        for stil in [0, 1, 2, 3, 4] {
            for flags in [0, 1, 4] {
                for aktiv in [false, true] {
                    let daten = FensterDekor {
                        w, h, stil, flags, arbeit: 0x123456, kopf: 0xabcdef, titel: "Test",
                        arbeitsbereich: (5, skin.hoehe, w - 10, h - skin.hoehe - 5),
                    };
                    let mut referenz = Puffer::neu(w as usize, h as usize, 0x654321);
                    fenster_auf(&mut Zeichner::neu(&mut referenz), &daten, &skin, aktiv, 0xffffff);
                    for flip in [false, true] {
                        let mut px = vec![zu565(0x654321); (w * h) as usize];
                        let mut z = Zeichner::neu_gedreht(&mut px, w as usize, h as usize, flip).unwrap();
                        fenster_auf(&mut z, &daten, &skin, aktiv, 0xffffff);
                        for y in 0..h as usize {
                            for x in 0..w as usize {
                                let index = if flip { x * h as usize + h as usize - 1 - y } else { (w as usize - 1 - x) * h as usize + y };
                                assert_eq!(z.p.px[index], referenz.px[y * w as usize + x], "stil={stil}, flags={flags}, aktiv={aktiv}, flip={flip}");
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn fensterdekoration_beachtet_versatz_und_ueberdeckung() {
        let skin = Skin::default();
        let (w, h) = (24, 28);
        let mut referenz = Puffer::neu(w, h, 0x123456);
        let mut z = Zeichner::neu(&mut referenz);
        kopf_auf(&mut z, w as i32, h as i32, "Titel", 1, &skin, true, 0xffffff);
        let (innen, aussen, rahmen) = skin.rahmen_aktiv;
        rahmen_auf(&mut z, w as i32, h as i32, skin.hoehe, innen, aussen, rahmen);

        let (sw, sh) = (32, 34);
        let sichtbar = Clip { x0: 7, y0: 4, x1: 20, y1: 30 };
        let leer = zu565(0x123456);
        for flip in [false, true] {
            let mut px = vec![leer; sw * sh];
            let mut z = Zeichner::neu_gedreht(&mut px, sw, sh, flip).unwrap();
            z.ox = 3;
            z.oy = 2;
            z.clip = sichtbar;
            kopf_auf(&mut z, w as i32, h as i32, "Titel", 1, &skin, true, 0xffffff);
            assert_eq!(z.clip, sichtbar);
            rahmen_auf(&mut z, w as i32, h as i32, skin.hoehe, innen, aussen, rahmen);
            for y in 0..sh {
                for x in 0..sw {
                    let erwartet = if x >= sichtbar.x0 as usize && x < sichtbar.x1 as usize
                        && y >= sichtbar.y0 as usize && y < sichtbar.y1 as usize
                        && x >= 3 && x < 3 + w && y >= 2 && y < 2 + h
                    {
                        referenz.px[(y - 2) * w + x - 3]
                    } else {
                        leer
                    };
                    let index = if flip { x * sh + sh - 1 - y } else { (sw - 1 - x) * sh + y };
                    assert_eq!(z.p.px[index], erwartet, "flip={flip}, x={x}, y={y}");
                }
            }
        }
    }
}
