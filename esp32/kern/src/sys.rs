//! KolibriOS-Systemfunktionen als typisierte Rust-Schnittstelle.
//!
//! Die Parameter folgen den Registern aus `sysfuncs.txt` (z. B. `ebx` =
//! x·65536 + Breite), damit die C-Schnittstelle (`abi.rs`, ksys.h) und
//! Rust-Programme dieselbe Logik nutzen. Jede Funktion prüft zuerst, ob der
//! Faden beendet werden soll (`pruefe_ende`).

use crate::ordnen::Ordnen;
use crate::pinsel;
use crate::fenster::{self, Fenster, Knopf, Welt, fenster_zeichnen, knopf_zeichnen};
use crate::grafik::{Clip, Puffer, Zeichner, zu565};
use crate::prozess::{self, Ende, eigene_tid, kern_abschnitt, pruefe_ende};
use crate::schrift::{self, Kodierung};
use std::sync::{Arc, OnceLock};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// A pinned, coherent physical RGB565 panel frame. Pixels and orientation
/// must stay unchanged until the snapshot is dropped.
pub trait DirektFoto: Send {
    fn pixel(&self) -> &[u16];
    fn flip(&self) -> bool;
    fn revision(&self) -> Option<u32> { None }
}

pub trait DirektFotoQuelle: Send + Sync {
    fn aufnehmen(&self) -> Result<Box<dyn DirektFoto>, String>;
}

static DIREKT_FOTOQUELLE: OnceLock<Arc<dyn DirektFotoQuelle>> = OnceLock::new();

/// Register the display-backed snapshot source before enabling direct mode.
pub fn direkt_fotoquelle_setzen(quelle: Arc<dyn DirektFotoQuelle>) -> Result<(), Arc<dyn DirektFotoQuelle>> {
    DIREKT_FOTOQUELLE.set(quelle)
}

pub const FERN_STREIFEN_H: usize = 16;

/// Reads one strip from the confirmed scanout without retaining it during I/O.
/// The returned revision belongs to the requested strip.
pub trait FernScanout: Send + Sync {
    fn streifen(&self, ziel: &mut Puffer, y: usize, hoehe: usize, gesehen: Option<u32>) -> Result<Option<u32>, String>;
}

static FERN_SCANOUT: OnceLock<Arc<dyn FernScanout>> = OnceLock::new();

pub fn fern_scanout_setzen(quelle: Arc<dyn FernScanout>) -> Result<(), Arc<dyn FernScanout>> {
    FERN_SCANOUT.set(quelle)
}

/// Copy a logical landscape strip from a portrait RGB565 panel framebuffer.
pub fn panel_streifen(pixel: &[u16], flip: bool, ziel: &mut Puffer, y: usize, hoehe: usize) -> Result<(), &'static str> {
    let breite = ziel.w;
    if breite == 0 || hoehe == 0 || ziel.h == 0
        || y.checked_add(ziel.h).is_none_or(|ende| ende > hoehe)
        || breite.checked_mul(hoehe) != Some(pixel.len())
        || breite.checked_mul(ziel.h).is_none_or(|n| n > ziel.px.len())
    {
        return Err("invalid panel strip dimensions");
    }
    for zeile in 0..ziel.h {
        for x in 0..breite {
            let i = if flip {
                x * hoehe + hoehe - 1 - (y + zeile)
            } else {
                (breite - 1 - x) * hoehe + y + zeile
            };
            ziel.px[zeile * breite + x] = pixel[i];
        }
    }
    Ok(())
}

struct DirektAufnahme {
    breite: usize,
    hoehe: usize,
    bild: Box<dyn DirektFoto>,
}

impl DirektAufnahme {
    fn kopiere(&self, ziel: &mut [u16], start_y: usize, zeilen: usize) {
        let pixel = self.bild.pixel();
        let flip = self.bild.flip();
        for y in 0..zeilen {
            for x in 0..self.breite {
                let i = if flip {
                    x * self.hoehe + self.hoehe - 1 - (start_y + y)
                } else {
                    (self.breite - 1 - x) * self.hoehe + start_y + y
                };
                ziel[y * self.breite + x] = pixel[i];
            }
        }
    }
}

fn direkt_aufnahme() -> Result<Option<DirektAufnahme>, String> {
    if let Some((info, bild)) = crate::native_scanout::snapshot_frame()? {
        return Ok(Some(DirektAufnahme {
            breite: info.width as usize, hoehe: info.height as usize, bild,
        }));
    }
    let (aktiv, w, h) = kern_abschnitt(|| fenster::mit_welt(|welt| (welt.direkt_redraw_aktiv, welt.w, welt.h)));
    if !aktiv { return Ok(None); }
    let breite = usize::try_from(w).map_err(|_| "invalid direct screen width".to_string())?;
    let hoehe = usize::try_from(h).map_err(|_| "invalid direct screen height".to_string())?;
    let bild = kern_abschnitt(|| {
        DIREKT_FOTOQUELLE.get().ok_or_else(|| "direct screenshot source not registered".to_string())?.aufnehmen()
    })?;
    if breite == 0 || hoehe == 0 || breite.checked_mul(hoehe) != Some(bild.pixel().len()) {
        return Err("invalid direct screenshot dimensions".to_string());
    }
    Ok(Some(DirektAufnahme { breite, hoehe, bild }))
}

fn hoch(v: u32) -> i32 {
    (v >> 16) as i16 as i32
}
fn tief(v: u32) -> i32 {
    v as u16 as i16 as i32
}

/// Ruft `f` mit dem Fenster des laufenden Fadens und einem Zeichner auf, der
/// die Koordinaten wie KolibriOS auslegt (relativ zum Fenster oder – Flag B
/// – zum Arbeitsbereich).
/// Messung der Zeichenaufrufe (B5): Summe Warten auf die Welt-Sperre,
/// Summe Arbeit darin (µs) und Anzahl Aufrufe – abgeholt mit
/// [`zeichnen_messung_nehmen`].
/// Bisher aufs Zeichnen gewartet (µs, alle Programme; für Messwerte im Log).
pub fn zeichnen_gewartet_us() -> u32 {
    ZEICHNEN_WARTEN_US.load(Relaxed)
}
static ZEICHNEN_WARTEN_US: AtomicU32 = AtomicU32::new(0);
static ZEICHNEN_ARBEIT_US: AtomicU32 = AtomicU32::new(0);
static ZEICHNEN_AUFRUFE: AtomicU32 = AtomicU32::new(0);
static EINZELBILD_AUFRUFE: AtomicU32 = AtomicU32::new(0);

/// Misst beim Verlassen der Sperre die Arbeitszeit (auch bei frühem `?`).
struct ArbeitMessen(std::time::Instant);

impl Drop for ArbeitMessen {
    fn drop(&mut self) {
        ZEICHNEN_ARBEIT_US.fetch_add(self.0.elapsed().as_micros() as u32, Relaxed);
    }
}

/// So viele (logische) Punkte haben Programme seit dem letzten Abholen gemalt
/// (nur mit [`fenster::MESSEN`]).
pub fn gemalte_punkte_nehmen() -> u32 {
    pinsel::GEMALT.swap(0, Relaxed)
}

/// (Warten µs, Arbeit µs, Aufrufe) seit dem letzten Abholen.
pub fn zeichnen_messung_nehmen() -> (u32, u32, u32) {
    (ZEICHNEN_WARTEN_US.swap(0, Relaxed), ZEICHNEN_ARBEIT_US.swap(0, Relaxed), ZEICHNEN_AUFRUFE.swap(0, Relaxed))
}

pub fn einzelbild_aufrufe() -> u32 {
    EINZELBILD_AUFRUFE.load(Relaxed)
}

fn mit_fenster(mut f: impl FnMut(&mut Zeichner<'_>)) -> Option<()> {
    mit_fenster_dyn(false, &mut f)
}

fn mit_fenster_frei(mut f: impl FnMut(&mut Zeichner<'_>)) -> Option<()> {
    mit_fenster_dyn(true, &mut f)
}

fn mit_fenster_dyn(frei: bool, mut f: &mut dyn FnMut(&mut Zeichner<'_>)) -> Option<()> {
    enum Versuch {
        Fertig(bool),
        Warten,
        Gepuffert,
        Fehler(fenster::DirektZeichenfehler),
    }

    pruefe_ende();
    let tid = eigene_tid()?;
    ZEICHNEN_AUFRUFE.fetch_add(1, Relaxed);
    let t0 = std::time::Instant::now();
    loop {
        pruefe_ende();
        let versuch = kern_abschnitt(|| {
            let mut guard = fenster::welt();
            let w = guard.get_or_insert_with(|| Welt::neu(640, 360));
            let Some(s) = w.slot_von(tid) else { return Versuch::Fertig(false) };
            if w.slots[s].as_ref().is_none_or(|fz| fz.fenster.is_none()) {
                return Versuch::Fertig(false);
            }
            if w.direkt_redraw_aktiv && w.direkt_ziel.is_none() {
                if !w.direkt_ziel_benoetigt {
                    w.direkt_ziel_benoetigt = true;
                    fenster::wecken();
                }
                drop(fenster::schlafen(guard, 4));
                return Versuch::Warten;
            }
            let einzelbild = w.einzelbild.as_ref()
                .filter(|einzel| einzel.besitzer == Some(tid))
                .map(|einzel| einzel.ziel);
            if w.direkt_ziel.is_none() && einzelbild.is_none() {
                return Versuch::Gepuffert;
            }
            let t1 = std::time::Instant::now();
            ZEICHNEN_WARTEN_US.fetch_add((t1 - t0).as_micros() as u32, Relaxed);
            let _messen = ArbeitMessen(t1);
            if let Some(ziel) = w.direkt_ziel {
                // SAFETY: the scoped target exclusively borrows these pixels;
                // all access and target removal hold this same world mutex.
                let pixel = unsafe { core::slice::from_raw_parts_mut(ziel.ptr.as_ptr(), ziel.len) };
                return match w.direkt_zeichnen(s, pixel, ziel.flip, &mut f) {
                    Ok(b) => {
                        w.markiere(b);
                        Versuch::Fertig(true)
                    }
                    Err(e) => Versuch::Fehler(e),
                };
            }
            if let Some(ziel) = einzelbild {
                // SAFETY: the installed target stays alive for its guard's
                // lifetime and every CPU access holds the world mutex.
                let pixel = unsafe { core::slice::from_raw_parts_mut(ziel.ptr.as_ptr(), ziel.len) };
                return match w.einzelbild_zeichnen(s, pixel, ziel.flip, &mut f) {
                    Ok(direkt) => {
                        if direkt {
                            w.einzelbild.as_mut().expect("single framebuffer registered").geaendert = true;
                            EINZELBILD_AUFRUFE.fetch_add(1, Relaxed);
                        }
                        Versuch::Fertig(true)
                    }
                    Err(e) => Versuch::Fehler(e),
                };
            }
            unreachable!()
        });
        match versuch {
            Versuch::Fertig(true) => return Some(()),
            Versuch::Fertig(false) => return None,
            Versuch::Warten => {}
            Versuch::Gepuffert => return gepuffert_malen(tid, frei, t0, f),
            Versuch::Fehler(e) => {
                debug_text(&format!("Direct drawing failed: {e:?}"));
                return None;
            }
        }
    }
}

fn gepuffert_malen(tid: u32, frei: bool, t0: std::time::Instant, f: &mut dyn FnMut(&mut Zeichner<'_>)) -> Option<()> {
    kern_abschnitt(|| {
        if let Some(mut pinsel) = pinsel::nehmen() {
            let _messen = ArbeitMessen(t0);
            pinsel.malen(None, f);
            pinsel::zurueck(pinsel);
            return Some(());
        }
        pinsel::weg();
        crate::ablegen::eigenes_holen(false);
        let mut g = pinsel::welt_mit_bild(tid);
        let w = g.get_or_insert_with(|| Welt::neu(640, fenster::hoehe()));
        let t1 = std::time::Instant::now();
        ZEICHNEN_WARTEN_US.fetch_add((t1 - t0).as_micros() as u32, Relaxed);
        let _messen = ArbeitMessen(t1);
        let mut s = w.slot_von(tid)?;
        if w.slots[s].as_ref()?.abgang_offen.is_some() {
            drop(g);
            crate::abgang::beiseite();
            g = fenster::welt();
            s = g.as_ref()?.slot_von(tid)?;
        }
        let w = g.as_mut()?;
        w.slots[s].as_mut()?.fenster.as_mut()?.nachmalen_vormerken();
        let mut pinsel = pinsel::Pinsel::neu(w, s)?;
        let zeichnet = w.slots[s].as_ref()?.neuzeichnen_seit.is_some();
        let mut g = pinsel.malen(Some((g, frei)), f).unwrap_or_else(fenster::welt);
        let w = g.as_mut()?;
        let s = w.slot_von(tid)?;
        let rahmen = pinsel.melden(w, s);
        drop(g);
        if zeichnet { pinsel::zurueck(pinsel) } else { drop(pinsel) }
        if rahmen {
            fenster::rahmen_nachziehen(s);
        }
        Some(())
    })
}

pub fn einzelbild_anmelden() -> Result<(), fenster::DirektZielFehler> {
    let tid = eigene_tid().ok_or(fenster::DirektZielFehler::NichtAktiv)?;
    kern_abschnitt(|| fenster::mit_welt(|w| {
        let slot = w.slot_von(tid).ok_or(fenster::DirektZielFehler::NichtAktiv)?;
        if w.slots[slot].as_ref().is_none_or(|f| f.fenster.is_none()) {
            return Err(fenster::DirektZielFehler::NichtAktiv);
        }
        let einzel = w.einzelbild.as_mut().ok_or(fenster::DirektZielFehler::NichtAktiv)?;
        if einzel.besitzer.is_some_and(|besitzer| besitzer != tid) {
            return Err(fenster::DirektZielFehler::BereitsBelegt);
        }
        einzel.besitzer = Some(tid);
        Ok(())
    }))
}

fn mit_faden_und_ziel<R>(f: impl FnOnce(&mut Welt, usize, Option<(&mut [u16], bool)>) -> R) -> Option<R> {
    enum Versuch<R> {
        Fertig(Option<R>),
        Warten,
    }

    pruefe_ende();
    let tid = eigene_tid()?;
    let mut f = Some(f);
    loop {
        pruefe_ende();
        let versuch = kern_abschnitt(|| {
            let mut guard = fenster::welt();
            let w = guard.get_or_insert_with(|| Welt::neu(640, 360));
            let Some(s) = w.slot_von(tid) else { return Versuch::Fertig(None) };
            if w.direkt_redraw_aktiv && w.direkt_ziel.is_none() {
                if !w.direkt_ziel_benoetigt {
                    w.direkt_ziel_benoetigt = true;
                    fenster::wecken();
                }
                drop(fenster::schlafen(guard, 4));
                return Versuch::Warten;
            }
            let ziel = w.direkt_ziel.map(|ziel| {
                // SAFETY: the target remains exclusively borrowed and all
                // access and removal are serialized by the world mutex.
                let pixel = unsafe { core::slice::from_raw_parts_mut(ziel.ptr.as_ptr(), ziel.len) };
                (pixel, ziel.flip)
            });
            Versuch::Fertig(Some(f.take().expect("drawing callback already used")(w, s, ziel)))
        });
        match versuch {
            Versuch::Fertig(r) => return r,
            Versuch::Warten => {}
        }
    }
}

#[inline]
#[track_caller]
fn mit_faden<R>(f: impl FnOnce(&mut Welt, usize) -> R) -> Option<R> {
    let mut einmal = Einmal(Some(f), None);
    mit_faden_dyn(&mut einmal);
    einmal.1
}

/// Was [`mit_faden_dyn`] mit der Welt macht. Ein eigener Zug statt
/// `dyn FnMut`: Zu dessen Tabelle gehört immer auch `FnOnce::call_once`, das
/// hier niemand aufruft, und so stand jede der 88 Stellen zweimal im
/// Programm (8 KB).
trait Ruf {
    fn ruf(&mut self, w: &mut Welt, slot: usize);
}

struct Einmal<F, R>(Option<F>, Option<R>);

impl<R, F: FnOnce(&mut Welt, usize) -> R> Ruf for Einmal<F, R> {
    fn ruf(&mut self, w: &mut Welt, slot: usize) {
        self.1 = self.0.take().map(|f| f(w, slot));
    }
}

#[inline(never)]
#[track_caller]
fn mit_faden_dyn(f: &mut dyn Ruf) {
    pruefe_ende();
    let Some(tid) = eigene_tid() else { return };
    kern_abschnitt(|| {
        // (nicht `mit_welt`: Die Messung soll den Aufrufer nennen)
        let mut g = fenster::welt();
        let w = g.get_or_insert_with(|| Welt::neu(640, fenster::hoehe()));
        if let Some(s) = w.slot_von(tid) {
            f.ruf(w, s);
        }
    });
}

/// Wie [`mit_faden`] für andere Teile des Kerns; None ohne Fenster.
pub(crate) fn mit_eigenem<R>(f: impl FnOnce(&mut Welt, usize) -> Option<R>) -> Option<R> {
    mit_faden(f).flatten()
}

// ------------------------------------------------------------ Fenster (0)

/// Funktion 0: Fenster definieren und zeichnen.
#[track_caller]
pub fn fenster(ebx: u32, ecx: u32, edx: u32, esi: u32, titel: Option<&str>) {
    let messen = fenster::MESSEN.load(Relaxed);
    let t0 = if messen { crate::zeit::echte_nanos() } else { 0 };
    fenster_setzen(ebx, ecx, edx, esi, titel, None);
    if messen {
        profil_merken(core::panic::Location::caller(), t0, crate::zeit::echte_nanos(), crate::zeit::echte_nanos() - t0);
    }
}

pub(crate) fn fenster_mit_bild(titel: &str, p: Puffer) -> bool {
    let (w, h) = (p.w, p.h);
    if w == 0 || h == 0 || w > 0xFFFF || h > 0xFFFF {
        return false;
    }
    let frei = eigene_tid().is_some_and(|tid| {
        fenster::mit_welt(|welt| {
            welt.slot_von(tid)
                .and_then(|s| welt.slots[s].as_ref())
                .is_some_and(|f| f.fenster.is_none())
        })
    });
    if !frei {
        return false;
    }
    fenster_setzen(w as u32 - 1, h as u32 - 1, 0x01_000000, 0, Some(titel), Some(p));
    mit_faden(|w, s| w.slots[s].as_ref().is_some_and(|f| f.fenster.is_some())).unwrap_or(false)
}

#[cfg_attr(target_os = "espidf", optimize(size))]
fn fenster_setzen(ebx: u32, ecx: u32, edx: u32, esi: u32, titel: Option<&str>, mut bild: Option<Puffer>) {
    pinsel::weg();
    let stil = edx >> 24 & 0xF;
    if (5..=15).contains(&stil) {
        return;
    }
    pruefe_ende();
    let metadata_only = crate::native_scanout::owns_current();
    let gepuffert = !metadata_only && mit_faden(|w, _| !w.direkt_redraw_aktiv && w.direkt_ziel.is_none()).unwrap_or(false);
    let (mut tausch, mut fertig) = if gepuffert && bild.is_none() {
        crate::ablegen::eigenes_holen(false);
        kern_abschnitt(|| {
            let (tausch, fertig) = crate::abgang::tauschbild(stil, edx >> 28).unzip();
            if tausch.is_none() {
                crate::abgang::beiseite();
            }
            (tausch, fertig.flatten())
        })
    } else {
        (None, None)
    };
    let anfang = if prozess::geht_eines() { 300 } else { 50 };
    let mut geduld = anfang;
    let mut geduld_rechnet = 250;
    let mut noch = 3;
    let mut platz_gesucht = false;
    let mut direkt_fehler = None;
    loop {
        let warten = kern_abschnitt(|| loop {
            let mut braucht = None;
            mit_faden_und_ziel(|w, s, ziel| {
                // Farbe des Arbeitsbereichs umrechnen (normale Fenster; ein neues
                // Fenster ist normal)
                let farbwelt = w.slots[s].as_ref().map_or(crate::grafik::Farbwelt::Echt, |fz| fenster::farbwelt(fz.ebene(), fz.hell));
                // Die Dialoge des Systems zeichnen in eigenen Farben (`hell_bleiben`),
                // stehen aber auf demselben Glas: gleich damit füllen, sonst täten sie
                // es gleich noch einmal (am Board 50 ms)
                let dialog = |fz: &fenster::FadenZ| fz.hell && fz.ebene() == 0 && !crate::thema::oldschool();
                let grund = if edx & 0x8000_0000 != 0 {
                    crate::thema::Grundart::Farbe
                } else if edx & 0xFF_FFFF == 0xF0F0F0 && w.slots[s].as_ref().is_some_and(dialog) {
                    crate::thema::Grundart::Grund
                } else {
                    crate::thema::grund_art(edx, farbwelt)
                };
                let edx = match w.slots[s].as_ref() {
                    Some(fz) => edx & 0xFF00_0000 | crate::thema::umrechnen(edx & 0xFF_FFFF, fenster::farbwelt(fz.ebene(), fz.hell)),
                    _ => edx,
                };
                let (sw, sh) = (w.w, w.h);
                let skin = w.skin.clone();
                let titel_farbe = w.titel_farbe();
                let neu = w.slots[s].as_ref().is_some_and(|f| f.fenster.is_none());
                let mut leer_zeigen = None;
                if neu {
                    let (mut x, mut y) = (hoch(ebx), hoch(ecx));
                    // S5: KolibriOS-Programme ohne Flag „relativ“ rechnen mit der
                    // Titelleiste des KolibriOS-Skins (Höhe ohne Touch-Faktor)
                    let versatz = if matches!(stil, 3 | 4) && (edx >> 28) & 2 == 0 { skin.hoehe - skin.hoehe / skin.skala.max(1) } else { 0 };
                    let (mut fw, mut fh) = bild.as_ref().map_or((tief(ebx) + 1, tief(ecx) + 1 + versatz), |p| (p.w as i32, p.h as i32));
                    if x < 0 || x + fw > sw {
                        x = 0;
                        if fw > sw {
                            fw = sw;
                        }
                    }
                    if y < 0 || y + fh > sh {
                        y = 0;
                        if fh > sh {
                            fh = sh;
                        }
                    }
                    // Rundgang 1.0.4: Programmfenster nicht hinter die Taskleiste
                    // legen (Bild-Demo, PasswordGen: untere Knöpfe verdeckt) – nach
                    // oben schieben, soweit die Arbeitsfläche reicht
                    if matches!(stil, 3 | 4) {
                        let (_, o, _, u) = w.arbeitsflaeche;
                        if y + fh > u + 1 {
                            y = (u + 1 - fh).max(o).max(0);
                        }
                    }
                    let fw = fw.max(1);
                    let fh = fh.max(1);
                    let buf = if let Some(p) = bild.take() {
                        p
                    } else if ziel.is_some() || metadata_only {
                        Puffer::neu(0, 0, 0)
                    } else {
                        let farbe = if grund == crate::thema::Grundart::Grund { crate::thema::umrechnen(0xF0F0F0, farbwelt) } else { edx & 0xFF_FFFF };
                        braucht = Some((fw, fh, farbe, fenster::rand_offen(&skin, stil, edx >> 28, (fw, fh))));
                        return;
                    };
                    // Z116: hat das Programm schon ein Fenster, gehört dieses dazu.
                    // Auch eine Frage oder Meldung allein hat kein „−“: Sie will eine
                    // Antwort
                    let pid = w.slots[s].as_ref().map(|f| f.pid);
                    let zugehoerig = w.slots[s].as_ref().is_some_and(|f| f.rueckfrage || f.name == "@meldung")
                        || w.slots.iter().flatten().any(|f| Some(f.pid) == pid && f.fenster.as_ref().is_some_and(|f| f.ebene == 0 && matches!(f.stil, 3 | 4)));
                    let fz = w.slots[s].as_mut().unwrap_or_else(|| unreachable!());
                    let ebene = fz.ebene_vorab;
                    let verborgen = core::mem::take(&mut fz.verborgen_vorab);
                    fz.fenster = Some(Fenster {
                        x,
                        y,
                        w: fw,
                        h: fh,
                        stil,
                        flags: edx >> 28,
                        arbeit: edx & 0x80FF_FFFF,
                        kopf: esi,
                        titel: titel.unwrap_or("").into(),
                        titel_zuletzt: titel.unwrap_or("").into(),
                        buf: fenster::bild_aus(buf),
                        gepackt: None,
                        gepackt_bei: Default::default(),
                        packt_schlecht: false,
                        nachmalen: None,
                        ungefaehr: false,
                        rahmen_offen: false,
                        knoepfe: Vec::new(),
                        knoepfe_vorher: Vec::new(),
                        minimiert: verborgen,
                        vor_max: None,
                        innenrand: fz.innenrand,
                        immer_oben: ebene >= 1,
                        unbeweglich: esi >> 24 & 0xF == 1,
                        zugehoerig,
                        ebene,
                        zeiger: 0,
                        zeichenflaeche: None,
                        zeichenflaeche2: None,
                        tippfelder: Vec::new(),
                        versatz,
                        umriss_rahmen: Default::default(),
                        grund,
                        malbereich: None,
                        grund_frisch: false,
                    });
                    // aktivieren reiht ein; der Kopf des bisher aktiven Fensters wird
                    // unten inaktiv gezeichnet, wenn die Welt wieder frei ist (am
                    // Board 15 bis 30 ms)
                    if verborgen {
                        w.einreihen(s);
                    } else {
                        let _ = w.aktivieren_mit(s, false);
                        if !metadata_only {
                            w.einblenden_beginnen(s, crate::zeit::nanos());
                            leer_zeigen = w.startbild_kommt(s);
                        }
                    }
                } else if let Some(puffer) = tausch.take() {
                    w.abgang_tauschen(s, puffer);
                }
                let aktiv = w.aktiv() == Some(s);
                let fz = w.slots[s].as_mut().unwrap_or_else(|| unreachable!());
                let voraus = fz.voraus.take().filter(|_| !neu && fz.fenster.as_ref().is_some_and(|f| f.grund_frisch));
                let fertig = fertig.take().or(voraus);
                fz.redraw = false;
                let f = fz.fenster.as_mut().unwrap_or_else(|| unreachable!());
                f.stil = stil;
                f.flags = edx >> 28;
                f.arbeit = if edx & 0x8000_0000 != 0 { edx & 0xFF_FFFF | 0x8000_0000 } else { edx & 0xFF_FFFF };
                f.kopf = esi;
                f.umriss_rahmen = f.umriss(sw);
                f.grund = grund;
                f.innenrand = fz.innenrand;
                fenster::lage_neu();
                // Z159: Ein anderer Titel als beim letzten Mal gilt (die Sprache hat
                // gewechselt); derselbe überschreibt keinen, den das Programm
                // inzwischen mit Funktion 71 gesetzt hat
                let mut titel_neu = false;
                if let Some(t) = titel
                    && (f.titel.is_empty() || f.titel_zuletzt != t)
                {
                    titel_neu = f.titel != t;
                    (f.titel, f.titel_zuletzt) = (t.into(), t.into());
                }
                let leer = if ziel.is_none() && !metadata_only && !f.abgelegt() {
                    let mut p = f.bild();
                    let mut leer = None;
                    if !fertig.is_some_and(|v| v.beenden(f, &mut p, &skin, aktiv, titel_farbe, &mut leer)) {
                        fenster_zeichnen(f, &mut p, &skin, aktiv, titel_farbe);
                    }
                    let da = leer.as_ref().is_some_and(|l| l.px.len() == p.px.len());
                    leer_zeigen.filter(|zeigen| *zeigen || da).and_then(|_| crate::startbild::kopie(leer, &p, skin.hoehe + 1))
                } else {
                    None
                };
                f.grund_frisch = ziel.is_none() && !metadata_only && !f.abgelegt() && matches!(stil, 3 | 4) && f.flags & 4 == 0
                    && f.h >= 26 && (grund == crate::thema::Grundart::Grund || crate::thema::oldschool());
                pinsel::grund_gilt(f.grund_frisch);
                f.knoepfe.retain(|k| !k.system);
                if matches!(stil, 3 | 4) {
                    let fw = f.w;
                    let min = !(skin.modern && f.zugehoerig);
                    for (b, id) in [Some((skin.knopf_zu, 1)), min.then_some((skin.knopf_min, 0xFFFF))].into_iter().flatten() {
                        let x = if b.0 < 0 { fw + b.0 } else { b.0 };
                        f.knoepfe.push(Knopf { id, x, y: b.1, w: b.2, h: b.3, kein_rahmen: false, system: true });
                    }
                }
                if let Some((pixel, flip)) = ziel {
                    match w.direkt_fenster_zeichnen(s, pixel, flip) {
                        Ok(b) => w.markiere(b),
                        Err(e) => direkt_fehler = Some(e),
                    }
                } else {
                    if leer_zeigen.is_some() {
                        w.startbild_setzen(s, leer);
                    }
                    w.markiere_fenster(s);
                }
                if !metadata_only { w.rahmen_nachholen(s); }
                if titel_neu {
                    w.liste_geaendert();
                }
            });
            if let Some(ref e) = direkt_fehler {
                debug_text(&format!("Direct window decoration failed: {e:?}"));
            }
            let Some((w, h, farbe, rand)) = braucht else { return false };
            if let Some((puffer, v)) = crate::vorrat::fuer_neues((w, h)) {
                bild = Some(puffer);
                fertig = Some(v);
                continue;
            }
            let frei = prozess::fenster_frei();
            let bald = geduld > 0 && prozess::endet_eines();
            bild = match rand {
                Some(rand) => Puffer::versuche_rand(w as usize, h as usize, farbe, frei, rand),
                None => Puffer::versuche(w as usize, h as usize, farbe, frei),
            };
            if bild.is_some() { continue; }
            let n = crate::mass::display().anzahl(w as usize, h as usize).unwrap_or(0) * 2;
            let platz = if bald {
                prozess::heap_abgeben(n) || (anfang - geduld) % 10 == 3
                    && (crate::ablegen::platz_ohne_verlust(n) || crate::ablegen::ablegen(true))
            } else {
                crate::ablegen::platz_schaffen(n)
            };
            if platz { continue; }
            geduld -= i32::from(bald);
            noch = if prozess::rechnet_eines() { 3 } else { noch - 1 };
            let rechnet = !bald && geduld_rechnet > 0 && noch > 0;
            geduld_rechnet -= i32::from(rechnet);
            if bald || rechnet {
                return true;
            }
            // kein Fenster ohne Puffer: Programm endet mit „Speicher voll“ (bei
            // der nächsten Systemfunktion), das System läuft weiter
            debug_text(&format!(
                "Fenster: zu wenig Systemspeicher ({} KB gebraucht, grösster Block {} KB, gesamt {} KB) – Programm wird beendet",
                n / 1024,
                prozess::system_frei() / 1024,
                prozess::system_frei_gesamt() / 1024
            ));
            prozess::speicher_voll_melden();
            return false;
        });
        if !warten {
            if platz_gesucht { prozess::platz_gesucht(false); }
            return;
        }
        prozess::platz_gesucht(true);
        platz_gesucht = true;
        std::thread::sleep(std::time::Duration::from_millis(20));
        prozess::aufraeumen();
        pruefe_ende();
    }
}

/// ESP32-OS (Z116): Das Fenster des eigenen Fadens ist eine Rückfrage, auf
/// deren Antwort das Programm wartet. Es bleibt vor den übrigen Fenstern des
/// Programms, und Tipps daneben gelten nicht. Vor [`fenster`] rufen.
pub fn rueckfrage() {
    mit_faden(|we, s| {
        if let Some(fz) = we.slots[s].as_mut() {
            fz.rueckfrage = true;
        }
    });
}

/// ESP32-OS (Z125): Das Fenster des eigenen Fadens ist ein Menü, das ein Tipp
/// daneben schliesst. Dieser Tipp gilt dann nur ihm und nichts darunter. Vor
/// [`fenster`] rufen.
pub fn klappe() {
    mit_faden(|we, s| {
        if let Some(fz) = we.slots[s].as_mut() {
            fz.klappe = true;
        }
    });
}

/// ESP32-OS: Wie viele solche Menüs anderer Programme sind zu sehen?
pub fn klappen() -> u32 {
    let eigen = prozess::eigene_pid();
    kern_abschnitt(|| fenster::mit_welt(|w| w.slots.iter().flatten().filter(|f| f.klappe && f.fenster.is_some() && Some(f.pid) != eigen).count() as u32))
}

/// ESP32-OS (Z129): Das eigene Fenster nimmt die Finger einzeln entgegen, bis
/// zu zwei zugleich, statt Klicks zu bekommen: Tippen, Wischen und Halten
/// deutet es selbst. Ereignis 6 meldet, dass welche da sind – danach
/// [`finger_holen`] rufen, bis nichts mehr kommt. Klicks von Maus, Touchpad-
/// Modus und Fernbedienung kommen weiter als Knopf an.
pub fn finger_selbst() {
    mit_faden(|we, s| {
        if let Some(fz) = we.slots[s].as_mut() {
            fz.finger_selbst = true;
        }
    });
}

/// Nächstes Fingerereignis (siehe [`finger_selbst`]).
pub fn finger_holen() -> Option<fenster::Finger> {
    mit_faden(|w, s| {
        let f = w.slots[s].as_mut()?;
        let e = f.finger.pop_front();
        f.finger_offen = e.is_some();
        e
    })
    .flatten()
}

/// ESP32-OS (Z102): Funktion 0 für ein Programm, das fast den ganzen Schirm
/// braucht: Das Fenster füllt die Arbeitsfläche, der Inhalt bleibt, wo er im
/// Fenster `l` (x, y, w, h) läge. So stehen am Rand keine Reste des Desktops
/// daneben, und alle grossen Fenster sind gleich gross. Im Stil „KolibriOS“
/// bleibt es beim Fenster `l`.
#[track_caller]
pub fn fenster_fuellend((x, y, w, h): (i32, i32, i32, i32), farbe: u32, titel: &str) {
    let mut neu = (x, y, w, h);
    mit_faden(|we, s| {
        let (l, o, r, u) = we.arbeitsflaeche;
        let voll = (l, o, r - l + 1, u - o + 1);
        let platz = x >= l && y >= o && x + w <= l + voll.2 && y + h <= o + voll.3;
        let rand = if platz && !crate::thema::oldschool() {
            neu = voll;
            (x - l, y - o, l + voll.2 - x - w, o + voll.3 - y - h)
        } else {
            (0, 0, 0, 0)
        };
        if let Some(fz) = we.slots[s].as_mut() {
            fz.innenrand = rand;
        }
    });
    // der Stil hat gewechselt, während das Fenster offen ist
    let anders = mit_faden(|we, s| we.slots[s].as_ref().and_then(|f| f.fenster.as_ref()).is_some_and(|f| f.innenrand != we.slots[s].as_ref().map_or(f.innenrand, |z| z.innenrand)));
    if anders == Some(true) {
        fenster_bewegen(neu.0, neu.1, neu.2 - 1, neu.3 - 1);
    }
    fenster((neu.0 as u32) << 16 | (neu.2 - 1) as u32, (neu.1 as u32) << 16 | (neu.3 - 1) as u32, 0x33 << 24 | farbe, 0, Some(titel));
}

/// ESP32-OS: Das Programm lädt noch, was es zuerst zeichnet (von der Karte,
/// aus den Einstellungen). `anlegen` ruft Funktion 0 wie beim Zeichnen: So
/// steht sein leeres Fenster schon da ([`crate::startbild`]). Gezeichnet wird
/// danach wie immer, nur den Grund braucht es nicht noch einmal.
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn fenster_voraus(anlegen: &dyn Fn()) {
    if !crate::abgang::an() || mit_eigenem(|w, s| w.slots[s].as_ref()?.fenster.as_ref().map(drop)).is_some() {
        return;
    }
    neuzeichnen(1);
    anlegen();
    mit_eigenem(|w, s| {
        let (skin, aktiv, farbe) = (w.skin.clone(), w.aktiv() == Some(s), w.titel_farbe());
        let fz = w.slots[s].as_mut()?;
        fz.redraw = true;
        fz.voraus = Some(crate::vorrat::Fertig::ganz(fz.fenster.as_ref()?, &skin, aktiv, farbe));
        Some(())
    });
}

/// ESP32-OS: Farbwelt des eigenen Fensters ([`crate::thema`]). Für Bilder,
/// die ein Programm selbst mit dem Grund mischt.
pub fn farbwelt() -> crate::grafik::Farbwelt {
    mit_faden(|w, s| w.slots[s].as_ref().map(|f| fenster::farbwelt(f.ebene(), f.hell))).flatten().unwrap_or(crate::grafik::Farbwelt::Echt)
}

/// ESP32-OS (Z81): Hat [`fenster`] den eigenen Arbeitsbereich eben mit dem
/// Grund gefüllt und seither niemand darin gezeichnet? Dann ist ihn noch
/// einmal zu füllen vergeudet (am Board rund 170 000 Punkte Glas).
pub fn grund_frisch() -> bool {
    if pinsel::mit(|p| p.gemalt()).unwrap_or(false) {
        return false;
    }
    mit_faden(|w, s| w.slots[s].as_ref().and_then(|f| f.fenster.as_ref()).is_some_and(|f| f.grund_frisch && f.malbereich.is_none())).unwrap_or(false)
}

/// Dasselbe für einen Teil davon: Steht in `l` (x, y, w, h im Arbeitsbereich)
/// noch der Grund, mit dem [`fenster`] dieses Bild begonnen hat? Beim ganzen
/// Aufbau füllten ihn viele Programme Stück für Stück ein zweites Mal.
pub fn grund_steht(l: (i32, i32, i32, i32)) -> bool {
    pinsel::grund_steht(l)
}

/// ESP32-OS: Ist vom eigenen Fenster etwas zu sehen (nicht in der Taskleiste,
/// nicht ganz unter einem anderen)? Für Bewegtes, das sonst niemand sähe.
pub fn sichtbar() -> bool {
    mit_faden(|w, s| {
        let r = w.fenster_rechteck(s);
        let darueber = w.stapel.iter().skip_while(|&&x| x != s).skip(1);
        !r.leer() && !darueber.copied().any(|x| w.fenster_rechteck(x).schnitt(r) == r)
    })
    .unwrap_or(false)
}

/// ESP32-OS (Z100): Knopf, der eine Ebene zurück führt – vom linken Rand
/// hereinwischen drückt ihn. Nach jedem 12.1 neu zu melden; 0 = keiner.
pub fn zurueck_setzen(id: u32) {
    mit_faden(|w, s| {
        if let Some(fz) = w.slots[s].as_mut() {
            fz.zurueck = id;
        }
    });
}

/// ESP32-OS: Die Knöpfe des eigenen Fensters öffnen Programme. Legt der
/// Finger auf einen, entsteht deren Fenster schon (`vorrat.rs`).
pub fn startet_programme() {
    mit_faden(|w, s| {
        if let Some(fz) = w.slots[s].as_mut() {
            fz.startet = true;
        }
    });
}

/// ESP32-OS: Programm bleibt im dunklen Design hell (Spiele und Bilder
/// mit festen Farben, z. B. Karten, Spielfelder).
pub fn hell_bleiben() {
    mit_faden(|w, s| {
        if let Some(fz) = w.slots[s].as_mut() {
            fz.hell = true;
            fenster::lage_neu();
        }
    });
}

/// Funktion 71.1: Fenstertitel setzen.
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn titel(t: &str) {
    mit_faden(|w, s| {
        let mut anders = false;
        if let Some(f) = w.slots[s].as_mut().and_then(|f| f.fenster.as_mut())
            && f.titel != t
        {
            f.titel = t.into();
            anders = true;
        }
        // (viele Programme setzen ihn bei jedem Zeichnen: gleich → nichts tun)
        if !anders {
            return;
        }
        w.titel_neu(s);
        w.rahmen_markieren(s, 1);
        // S1: Taskleiste zeigt den neuen Titel sofort
        if anders {
            w.liste_geaendert();
            w.direkt_beschaedigt(w.fenster_rechteck(s));
        }
    });
}

/// Funktion 67: Fenster verschieben/Grösse ändern (−1 = unverändert).
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn fenster_bewegen(x: i32, y: i32, bw: i32, bh: i32) {
    pinsel::weg();
    let system_frei = prozess::fenster_frei();
    let mut direkt_fehler = None;
    mit_faden_und_ziel(|w, s, ziel| {
        let skin = w.skin.clone();
        let titel_farbe = w.titel_farbe();
        let aktiv = w.aktiv() == Some(s);
        let (sw, sh) = (w.w, w.h);
        let alt = w.fenster_schmutz(s);
        w.markiere(alt);
        let leer = w.leeres_bild(s);
        let fz = w.slots[s].as_mut()?;
        let f = fz.fenster.as_mut()?;
        // Z19: ohne Überlauf auch bei i32::MAX (Lage weit ausserhalb bleibt
        // erlaubt, aber so, dass `x + w` nicht überläuft)
        const WEIT: i32 = 1 << 20;
        let nx = if x == -1 { f.x } else { x.clamp(-WEIT, WEIT) };
        let ny = if y == -1 { f.y } else { y.clamp(-WEIT, WEIT) };
        let nw = if bw == -1 { f.w } else { bw.saturating_add(1).clamp(1, sw) };
        let nh = if bh == -1 { f.h } else { bh.saturating_add(1).saturating_add(f.versatz).clamp(1, sh) };
        let groesse = nw != f.w || nh != f.h;
        let buf = if groesse {
            if ziel.is_some() {
                Some(Puffer::neu(0, 0, 0))
            } else {
                Puffer::versuche(nw as usize, nh as usize, f.arbeit & 0xFF_FFFF, system_frei)
            }
        } else { None };
        f.x = nx;
        f.y = ny;
        fenster::lage_neu();
        if let Some(buf) = buf {
            f.w = nw;
            f.h = nh;
            f.bild_setzen(buf);
            pinsel::grund_gilt(false);
            f.umriss_rahmen = f.umriss(sw);
            if ziel.is_none() {
                fenster_zeichnen(f, &mut f.bild(), &skin, aktiv, titel_farbe);
            }
            fz.redraw = true;
        }
        if groesse && let Some((pixel, flip)) = ziel {
            match w.direkt_fenster_zeichnen(s, pixel, flip) {
                Ok(b) => w.markiere(b),
                Err(e) => direkt_fehler = Some(e),
            }
        }
        w.leeres_mitnehmen(s, leer);
        w.markiere_fenster(s);
        let neu = w.fenster_rechteck(s);
        if alt != neu { w.direkt_beschaedigt(alt.vereinigung(neu)); }
        fenster::wecken();
        Some(())
    });
    if let Some(e) = direkt_fehler {
        debug_text(&format!("Direct window resize failed: {e:?}"));
    }
}

pub(crate) fn redraw_limit_setzen(limit_ns: u64) -> bool {
    mit_faden(|w, s| {
        let Some(faden) = w.slots[s].as_mut() else { return false };
        if faden.fenster.is_none() { return false; }
        faden.direkt_redraw.grenze_setzen(limit_ns);
        true
    }).unwrap_or(false)
}

/// Funktion 12: 1 = Neuzeichnen beginnt (löscht Knöpfe), 2 = Ende.
/// Funktion 12: 1 Neuzeichnen beginnen (Knöpfe weg), 2 beenden.
/// ESP32-OS-Erweiterung 3 (Q2.1): beginnen, aber die Knöpfe behalten – für
/// Programme, die nur übermalen (Bildschirmtastatur beim Ebenenwechsel): der
/// Bildschirm zeigt den Wechsel erst ganz (wie bei 1), Tippen geht weiter.
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn neuzeichnen(sub: u32) {
    // Ein Teil (3 … 2) mitten im Ganzen (1 … 2) gehört dazu: Sonst wäre schon
    // mit ihm alles fertig, und zu sehen, was noch halb gemalt ist
    let innen = mit_eigenem(|w, s| {
        let fz = w.slots[s].as_mut()?;
        let innen = if sub == 3 { fz.neuzeichnen_seit.is_some() && !fz.teilweise } else { sub == 2 && fz.innen };
        fz.innen = innen && sub == 3;
        Some(innen)
    });
    if innen == Some(true) {
        return;
    }
    crate::rollflaeche::verwerfen();
    pinsel::weg();
    pinsel::grund_gilt(false);
    if sub == 1 || sub == 3 {
        warten_bis_losgelassen();
        warten_bis_gezeigt();
        crate::ablegen::eigenes_holen(sub == 1);
        let jetzt = crate::zeit::nanos();
        if fenster::MESSEN.load(Relaxed) {
            // „davor“ des ersten Malens zählt ab hier
            PROFIL_ZULETZT.0.store((jetzt / 1000) as u32, Relaxed);
            PROFIL_ZULETZT.1.store(eigene_tid().unwrap_or(0), Relaxed);
        }
        let mut direkt_fehler = None;
        mit_faden(|w, s| {
            let direkt = w.direkt_redraw_aktiv;
            if sub == 1 {
                w.abgang_vormerken(s, jetzt);
                w.rolle_zeichnen_beginnt(s);
                if let Some(fz) = w.slots[s].as_mut() {
                    fz.stuecke.beginnen(fz.neuzeichnen_seit.is_some());
                    fz.blatt = None;
                }
            }
            if let Some(fz) = w.slots[s].as_mut() {
                if direkt && let Err(e) = fz.direkt_redraw.beginnen(jetzt, sub == 1) {
                    direkt_fehler = Some(e);
                }
                if sub == 1 {
                    fz.zurueck = 0;
                }
                if let Some(f) = fz.fenster.as_mut() {
                    f.packt_schlecht = false;
                }
                let schon = fz.neuzeichnen_seit.is_some();
                fz.neuzeichnen_seit = Some(jetzt);
                // (bei 3 bleibt stehen, was nicht neu gezeichnet wird)
                fz.rollt.1 = sub == 3 && fz.rollt.0;
                fz.teilweise = sub == 3;
                if sub == 1
                    && let Some(f) = fz.fenster.as_mut()
                {
                    f.tippfelder.clear();
                    // die alten Knöpfe bis 12.2 für einen Druck merken; ein
                    // zweites 12.1 ohne 12.2 behält die letzte ganze Liste
                    // (Review Q2: sonst die halb angelegte). Schliessen und
                    // Minimieren bleiben gültig: Nur Funktion 0 legt sie neu
                    // an, und wer bloss einen Teil neu malt, ruft sie nicht
                    if schon {
                        f.knoepfe.retain(|k| k.system);
                    } else {
                        let alle = std::mem::take(&mut f.knoepfe);
                        f.knoepfe.extend(alle.iter().filter(|k| k.system).cloned());
                        f.knoepfe_vorher = alle;
                    }
                }
            }
        });
        if let Some(e) = direkt_fehler {
            debug_text(&format!("Direct redraw: {e}"));
        }
    } else {
        if mit_eigenem(|w, s| w.blatt_flaeche(s)).is_some() {
            crate::blaettern::merken();
        }
        // Q2.2: fertig – zurückgehaltene Bereiche kommen beim nächsten Bild
        kern_abschnitt(|| {
            #[cfg(not(target_os = "espidf"))]
            crate::startbild::langsam();
            mit_faden(|w, s| w.startbild_erledigt(s));
            let Some((alt, neu, gleich)) = mit_faden(|w, s| w.abgang_vergleich(s)).flatten() else { return };
            let nur = crate::abgang::unterschied(&alt, &neu.lock().unwrap_or_else(|e| e.into_inner()), &gleich);
            mit_faden(|w, _| w.abgang_verglichen(&alt, nur));
        });
        let rahmen = mit_faden(|w, s| {
            let direkt = w.direkt_redraw_aktiv;
            let (ab, teil) = w.slots[s].as_ref().map_or((None, false), |f| (f.neuzeichnen_seit, f.teilweise));
            w.dauer_merken(s, ab, teil, crate::zeit::nanos());
            if let Some(fz) = w.slots[s].as_mut() {
                if direkt && fz.direkt_redraw.beenden() == fenster::DirektRedrawEnde::Erneut {
                    fz.redraw = true;
                }
                fz.abgang_offen = None;
                fz.stuecke.fertig();
                fz.neuzeichnen_seit = None;
                fz.ungezeigt = ab.is_some();
                fz.rollt.0 = fz.rollt.1;
                if let Some(f) = fz.fenster.as_mut() {
                    f.knoepfe_vorher.clear();
                }
            }
            w.rolle_zeichnen_fertig(s, ab.is_some() && !teil);
            if ab.is_some() && !teil {
                w.blatt_gezeichnet(s);
            }
            // (oben und bei 12.1 war das Bild gesperrt)
            w.rahmen_nachholen(s).then_some(s)
        });
        if let Some(s) = rahmen.flatten() {
            fenster::rahmen_nachziehen(s);
        }
        fenster::wecken();
    }
}

// --------------------------------------------------------- Zeichnen

/// ESP32-OS: Zwischen 12.1 und 12.2, nach Funktion 0. Das Stück `l` (x, y,
/// Breite, Höhe im Arbeitsbereich) sieht so aus, wie es `stand` beschreibt, und
/// nur ein Teil davon hängt von `wert` ab. Sah es vor dem Neuzeichnen schon so
/// aus, und das alte Bild steht noch bereit, ist hier der `wert` von damals:
/// Dann holt [`uebernehmen`] alles, was nicht von ihm abhängt, und das
/// Programm zeichnet nur den Rest. Eine Seitenleiste kostet so am Gerät nur
/// einen Bruchteil.
pub fn wie_vorher(l: (i32, i32, i32, i32), stand: u32, wert: u32) -> Option<u32> {
    pinsel::weg();
    mit_eigenem(|w, s| {
        let l = im_fenster(w, s, l)?;
        w.wie_vorher(s, l, stand, wert)
    })
}

/// ESP32-OS: Das Stück `l` des Arbeitsbereichs so, wie es vor dem Neuzeichnen
/// war (siehe [`wie_vorher`]; Knöpfe legt das Programm selbst wieder an).
pub fn uebernehmen(l: (i32, i32, i32, i32)) {
    pinsel::weg();
    kern_abschnitt(|| {
        let Some((alt, c)) = mit_eigenem(|w, s| {
            let c = im_fenster(w, s, l)?;
            Some((w.abgang_uebernehmen(s, c)?, c))
        }) else {
            return;
        };
        mit_fenster_frei(|z| {
            z.clip = z.clip.schnitt(c);
            z.puffer(&alt, -z.ox, -z.oy);
        });
    });
}

/// Rechteck des Arbeitsbereichs im Bild des Fensters in Slot `s`.
pub(crate) fn im_fenster(w: &Welt, s: usize, (x, y, b, h): (i32, i32, i32, i32)) -> Option<Clip> {
    let (ox, oy) = w.slots[s].as_ref()?.fenster.as_ref()?.ursprung(&w.skin);
    Some(Clip { x0: x + ox, y0: y + oy, x1: x + ox + b, y1: y + oy + h })
}

/// Was auch immer der Faden gleich zurückgibt: Er hat wieder zu tun.
struct Wach;
impl Drop for Wach {
    #[inline(always)]
    fn drop(&mut self) {
        crate::handuhr::wach();
    }
}

/// Zieht der Finger gerade das eigene Fenster, bis zum Loslassen warten
/// (höchstens 3 s): Während ein Programm malt, zeigt der Bildschirm sein
/// Fenster nicht neu, und es bliebe unter dem Finger stehen.
fn warten_bis_losgelassen() {
    let Some(tid) = eigene_tid() else { return };
    let ab = crate::zeit::nanos();
    let _wach = Wach;
    while crate::zeit::nanos().saturating_sub(ab) < 3_000_000_000 {
        pruefe_ende();
        let wartet = kern_abschnitt(|| {
            let g = fenster::welt();
            let zieht = g.as_ref().is_some_and(|w| w.slot_von(tid).is_some_and(|s| w.wird_gezogen(s) && w.slots[s].as_ref().is_some_and(|f| f.neuzeichnen_seit.is_none())));
            if zieht {
                drop(fenster::schlafen(g, 50));
            }
            zieht
        });
        if !wartet {
            return;
        }
    }
}

/// Wartet, bis das zuletzt fertige Bild des eigenen Fensters auf dem Weg zum
/// Display ist (höchstens zwei Bildwechsel, und nur, wenn die Ausgabe läuft).
/// Wer Bild an Bild zeichnet (eine Seite unter dem Finger verschieben), fing
/// das nächste sonst an, bevor das vorige zu sehen war, und die Anzeige hielt
/// auch das zurück: am Waveshare 3 statt 40 Bilder.
fn warten_bis_gezeigt() {
    const LAEUFT_NS: u64 = 50_000_000;
    const HOECHSTENS_NS: u64 = 33_000_000;
    let Some(tid) = eigene_tid() else { return };
    let ab = crate::zeit::nanos();
    let _wach = Wach;
    loop {
        pruefe_ende();
        let jetzt = crate::zeit::nanos();
        let rest = (ab + HOECHSTENS_NS).saturating_sub(jetzt);
        let wartet = kern_abschnitt(|| {
            let mut g = fenster::welt();
            let wartet = rest > 0
                && g.as_mut().is_some_and(|w| {
                    let da = w.slot_von(tid).and_then(|s| w.slots[s].as_ref()).is_some_and(|f| f.ungezeigt);
                    let wartet = da && jetzt.saturating_sub(w.nachgesehen) < LAEUFT_NS;
                    w.wartet_aufs_zeigen |= wartet;
                    wartet
                });
            if wartet {
                drop(fenster::schlafen(g, rest.div_ceil(1_000_000)));
            }
            wartet
        });
        if !wartet {
            return;
        }
    }
}

/// Funktion 1.
pub fn pixel(x: i32, y: i32, farbe: u32) {
    mit_fenster(|z| z.pixel(x, y, z.farbe(farbe)));
}

pub fn maske4(data: &[u8], x: i32, y: i32, w: usize, h: usize, farbe: u32, clip: Option<(i32, i32, i32, i32)>) {
    mit_fenster(|z| z.maske4(data, x, y, w, h, farbe, clip));
}

pub(crate) fn rgb565_mischen(
    x: i32, y: i32, w: usize, h: usize, quelle: crate::grafik::Rgb565Quelle<'_>,
    maske: Option<(&[u8], usize)>, deckung: u8,
) -> Result<(), i32> {
    let mut result = Ok(());
    mit_fenster(|z| {
        if result.is_ok() {
            result = z.rgb565_mischen(x, y, w, h, quelle, maske, deckung);
        }
    }).ok_or(crate::native::INVALID_APP)?;
    result.map_err(|_| crate::native::INVALID_APP)
}

/// Funktion 13: `ebx` = x·65536 + Breite, `ecx` = y·65536 + Höhe.
pub fn rechteck(ebx: u32, ecx: u32, farbe: u32) {
    mit_fenster_frei(|z| {
        let (x, y, w, h) = (hoch(ebx), hoch(ecx), tief(ebx), tief(ecx));
        // Z81: Grundfarben älterer Programme sind Glas
        match crate::thema::grund_art(farbe, z.welt) {
            art @ (crate::thema::Grundart::Grund | crate::thema::Grundart::Flaeche) if farbe & 0xFF00_0000 == 0 => fenster::grund_malen(z, (x, y, w, h), art),
            _ => z.rechteck(x, y, w, h, z.farbe(farbe)),
        }
    });
}

/// Funktion 38: `ebx` = x0·65536 + x1, `ecx` = y0·65536 + y1.
pub fn linie(ebx: u32, ecx: u32, farbe: u32) {
    mit_fenster(|z| z.linie(hoch(ebx), hoch(ecx), tief(ebx), tief(ecx), z.farbe(farbe)));
}

/// Funktion 7: Bild BGR (3 Byte/Pixel), `ecx` = w·65536 + h, `edx` = x·65536 + y.
pub fn bild(data: &[u8], ecx: u32, edx: u32) {
    mit_fenster_frei(|z| z.bild(data, hoch(ecx), tief(ecx), hoch(edx), tief(edx), 24, &[], 0));
}

/// Funktion 65: Bild mit `bpp` (1,2,4,8,9,15,16,24,32), Palette, Zeilen-Zusatz `ebp`.
pub fn palettenbild(data: &[u8], ecx: u32, edx: u32, bpp: u32, palette: &[u32], ebp: i32) {
    mit_fenster(|z| z.bild(data, hoch(ecx), tief(ecx), hoch(edx), tief(edx), bpp, palette, ebp));
}

pub(crate) fn rgb565_present(data: &[u8], width: i32, height: i32, dirty: Clip) -> Result<(), i32> {
    mit_faden(|world, slot| {
        if world.einzelbild.is_some() {
            return Err(crate::native::UNSUPPORTED);
        }
        let window = world.slots[slot].as_ref().and_then(|thread| thread.fenster.as_ref())
            .ok_or(crate::native::INVALID_APP)?;
        if (window.w, window.h) != (width, height) || window.stil != 1 {
            return Err(crate::native::INVALID_APP);
        }
        Ok(())
    }).ok_or(crate::native::INVALID_APP)??;
    // One world-lock acquisition keeps all dirty pixels in the same scanout target.
    mit_fenster(|drawing| {
        let clip = drawing.clip;
        drawing.clip = clip.schnitt(Clip {
            x0: drawing.ox + dirty.x0, y0: drawing.oy + dirty.y0,
            x1: drawing.ox + dirty.x1, y1: drawing.oy + dirty.y1,
        });
        drawing.bild(data, width, height, 0, 0, 16, &[], 0);
        drawing.clip = clip;
    }).ok_or(crate::native::INVALID_APP)
}

/// Funktion 73 (ROP 0): `p` = [zx, zy, zw, zh, qx, qy, qw, qh], Quelle 32 bpp.
pub fn blit(ebx: u32, p: [i32; 8], data: &[u8], zeile: usize) {
    let transparent = ebx & 0x20 != 0;
    let relativ = ebx & 0x2000_0000 != 0;
    if ebx & 0xF != 0 {
        return;
    }
    mit_fenster(|z| {
        // CR: relativ zum Arbeitsbereich, sonst zum Fenster
        let (ox, oy) = (z.ox, z.oy);
        if !relativ {
            z.ox = z.bx;
            z.oy = z.by;
        }
        z.blit32((p[0], p[1], p[2], p[3]), (p[4], p[5], p[6], p[7]), data, zeile, transparent);
        z.ox = ox;
        z.oy = oy;
    });
}

/// Text in Rechteck-Aufrufe umsetzen (Nutzerpuffer, Funktion 4 mit C=1).
fn text_rects(ebx: u32, ecx: u32, text: &[u8], esi: u32, mut rect: impl FnMut(i32, i32, i32, i32)) {
    let k = Kodierung::aus_bits(ecx >> 28);
    let null = ecx & 0x8000_0000 != 0;
    let max = if null { usize::MAX } else { esi as usize };
    let mult = (ecx >> 24 & 7) as i32 + 1;
    let zeichen = schrift::zeichen(text, k, null, max);
    schrift::zeichnen(&zeichen, k, mult, hoch(ebx), tief(ebx), &mut rect, None);
}

/// Funktion 4: Text ins Fenster. `ecx` = Flags+Farbe, `esi` = Länge (A=0),
/// `edi` = Hintergrundfarbe (B=1).
pub fn text(ebx: u32, ecx: u32, t: &[u8], esi: u32, edi: u32) {
    let k = Kodierung::aus_bits(ecx >> 28);
    let null = ecx & 0x8000_0000 != 0;
    let max = if null { usize::MAX } else { esi as usize };
    let mult = (ecx >> 24 & 7) as i32 + 1;
    let zeichen = schrift::zeichen(t, k, null, max);
    let mit_hg = ecx & 0x4000_0000 != 0;
    mit_fenster(|z| {
        if mit_hg {
            let (zw, zh) = k.zelle();
            z.fuellen565(hoch(ebx), tief(ebx), zw * mult * zeichen.len() as i32, zh * mult, zu565(z.farbe(edi)));
        }
        // dunkles Design: Farbe, die sich vom Grund unter dem Text abhebt
        let farbe = zu565(z.textfarbe(ecx & 0xFF_FFFF, hoch(ebx), tief(ebx)));
        schrift::glatt_zeichnen(z, &zeichen, k, mult, hoch(ebx), tief(ebx), farbe);
    });
}

/// ESP32-OS (Z81): Grösse des eigenen Arbeitsbereichs (ohne Titelleiste und
/// Rand); (0, 0) ohne Fenster.
pub fn arbeitsbereich() -> (i32, i32) {
    mit_faden(|w, s| {
        let skin = w.skin.clone();
        w.slots[s].as_ref()?.fenster.as_ref().map(|f| {
            let (_, _, b, h) = f.arbeitsbereich(&skin);
            (b, h)
        })
    })
    .flatten()
    .unwrap_or((0, 0))
}

/// ESP32-OS (Z81): Untergrund für Glas: was im Rechteck des Bildschirms gerade
/// zu sehen ist, ohne das eigene Fenster, weichgezeichnet mit `radius`. Reicht
/// der Speicher nicht, ersatzweise das Bild des Desktops.
pub fn unterlage(x: i32, y: i32, w: i32, h: i32, radius: i32) -> Option<crate::glas::Unterlage> {
    use crate::glas::{Kulisse, Unterlage, desktop};
    // (bei 5/4 liegt nur jeder vierte Punkt genau auf dem Raster: Von anderswo
    // geholt, stünde alles einen Gerätepunkt daneben)
    let krumm = if crate::mass::display().viertel() % 4 == 0 { 0 } else { 3 };
    let (ab, dx, dy) = ((x & !krumm, y & !krumm), x & krumm, y & krumm);
    match untergrund(ab.0, ab.1, w + dx, h + dy).and_then(|b| Kulisse::neu(b, ab.0, ab.1, radius)) {
        Some(k) => Some(Unterlage::Eigen(k)),
        None => desktop().map(Unterlage::Desktop),
    }
}

/// Platz für ein Bild des eigenen Programms ausserhalb seines Heaps. Es gibt
/// ihn zurück wie jeden anderen; endet es vorher, tut es der Kern.
///
/// Den Heap danach zu bemessen, hiess am Waveshare 2,1 MB am Stück für das
/// Startmenü, auch wenn sein Bild schon fertig war und es davon 0,1 brauchte:
/// Neben drei Programmen musste jeder Start erst räumen (150 ms, und das
/// fertige Bild war weg).
#[cfg_attr(target_os = "espidf", optimize(size))]
fn bild_ausserhalb(w: i32, h: i32) -> Option<Puffer> {
    let pid = prozess::eigene_pid()?;
    let bytes = crate::mass::display().anzahl(w as usize, h as usize)? * 2;
    kern_abschnitt(|| {
        loop {
            // (ohne Farbe: `Welt::untergrund` füllt alles)
            if let Some(p) = Puffer::versuche_rand(w as usize, h as usize, 0, prozess::fenster_frei(), (0, 0)) {
                return Some(p).filter(|p| crate::alloc::dem_programm(&p.px, pid));
            }
            if !crate::ablegen::platz_ohne_verlust(bytes) {
                return None;
            }
        }
    })
}

/// Platz für ein Bild, das der Aufrufer gleich ganz füllt und dann
/// weichzeichnet ([`crate::glas::Kulisse::neu`]).
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn platz_fuer_glas(w: i32, h: i32) -> Option<Puffer> {
    // Weichgezeichnet wird im eigenen Heap (0,69 Byte je Punkt, bei 1/8 ein
    // Viertel davon, und ein Rest). Hat er auch für das Bild selbst Platz,
    // liegt es dort, sonst daneben
    let mass = crate::mass::display();
    let n = mass.anzahl(w as usize, h as usize)?;
    let weich = n * 11 / if mass.viertel() >= 8 { 64 } else { 16 } + 24 * 1024;
    let frei = programm_speicher_frei();
    let mut p = if frei.is_none_or(|f| f >= 2 * n + weich) {
        // (die Reserve von `versuche` gilt dem System-Heap)
        Puffer::versuche_rand(w as usize, h as usize, 0, programm_speicher_groesster_block().map_or(usize::MAX, |b| b.saturating_add(crate::grafik::RESERVE)), (0, 0))
    } else {
        None
    };
    if p.is_none() && frei.is_some_and(|f| f >= weich) {
        p = bild_ausserhalb(w, h);
    }
    p
}

/// Nur das Bild dafür, noch nicht weichgezeichnet ([`crate::glas::Kulisse::neu`]).
pub fn untergrund(x: i32, y: i32, w: i32, h: i32) -> Option<Puffer> {
    untergrund_solange(x, y, w, h, &|| true)
}

/// Dasselbe auf Vorrat: nur, `solange` nichts Wichtigeres ansteht (sonst None).
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn untergrund_solange(x: i32, y: i32, w: i32, h: i32, solange: &dyn Fn() -> bool) -> Option<Puffer> {
    pruefe_ende();
    let (w, h) = (w.max(1), h.max(1));
    let Some(mut p) = platz_fuer_glas(w, h) else {
        debug_text(&format!("Glas: zu wenig Speicher für {w} × {h}\n"));
        return None;
    };
    let tid = eigene_tid();
    // Zeichnet sich ein anderes Fenster hier gerade neu, dann erst danach:
    // sonst bliebe sein halbes Bild im Glas stehen (die Taskleiste ohne ihren
    // rechten Teil unter der Karte der Glas-Insel).
    // Und in Streifen: Am Stück hielt ein Menü die Anzeige 34 ms auf.
    const STREIFEN: i32 = 16;
    // (länger lohnt es nicht: So lange erscheint das eigene Fenster nicht)
    const WARTEN_NS: u64 = 100_000_000;
    // (so lange zusammen lässt er dazwischen die Anzeige vor)
    const VORLASSEN_NS: u64 = 60_000_000;
    let ab = crate::zeit::nanos();
    let (mut y0, mut lage, mut versuche) = (0, None, 0);
    while y0 < h {
        fenster::nach_dem_bild(ab + VORLASSEN_NS);
        if !solange() {
            return None;
        }
        let streifen = (y0, (y0 + STREIFEN).min(h));
        // (im Kern-Abschnitt: Wäre der eigene Heap mittendrin voll, endete das
        // Programm hier und wartete dabei auf die Sperre, die es selbst hält)
        let stand = kern_abschnitt(|| {
            fenster::mit_welt(|welt| {
                let ohne = tid.and_then(|t| welt.slot_von(t));
                let jetzt = crate::zeit::nanos();
                let halb = |f: &fenster::Fenster| !f.minimiert && f.x < x + w && x < f.x + f.w && f.y < y + h && y < f.y + f.h;
                let warten = jetzt.saturating_sub(ab) < WARTEN_NS
                    && welt.slots.iter().enumerate().any(|(s, fz)| {
                        Some(s) != ohne
                            && fz.as_ref().is_some_and(|fz| {
                                fz.neuzeichnen_seit.is_some_and(|t| jetzt.saturating_sub(t) < WARTEN_NS) && fz.fenster.as_ref().is_some_and(halb)
                            })
                    });
                (!warten).then(|| {
                    welt.untergrund(&mut p, x, y, ohne, streifen);
                    fenster::lage_stand()
                })
            })
        });
        match stand {
            // (inzwischen hat sich ein Fenster bewegt: noch einmal von vorn,
            // damit alles zusammenpasst)
            Some(s) if y0 > 0 && versuche < 2 && lage.is_some_and(|l| l != s) => (y0, lage, versuche) = (0, None, versuche + 1),
            Some(s) => (y0, lage) = (streifen.1, lage.or((y0 == 0).then_some(s))),
            None if crate::handuhr::warten(2) => {}
            None => std::thread::sleep(std::time::Duration::from_millis(2)),
        }
        pruefe_ende();
    }
    Some(p)
}

/// ESP32-OS (Z81): Zeichnen auf ein Rechteck (x, y, w, h) des Arbeitsbereichs
/// beschränken – für Listen, die halbe Zeilen zeigen; None hebt es auf.
pub fn malbereich(l: Option<(i32, i32, i32, i32)>) {
    if pinsel::mit(|p| p.malbereich = l).is_some() {
        return;
    }
    // (ein ungültiger brächte beim Melden den alten Bereich zurück)
    pinsel::weg();
    mit_faden(|w, s| {
        if let Some(f) = w.slots[s].as_mut().and_then(|f| f.fenster.as_mut()) {
            f.malbereich = l;
        }
    });
}

/// ESP32-OS (Z81): im eigenen Fenster zeichnen, Koordinaten wie bei Funktion 4.
/// Alles in einem Zug unter der Kernsperre: `f` soll nichts belegen und kurz
/// sein. Farben gelten, wie sie sind (kein Umrechnen für das dunkle Design).
#[inline]
#[track_caller]
pub fn malen<R>(f: impl FnOnce(&mut Zeichner<'_>) -> R) -> Option<R> {
    let (mut f, mut r) = (Some(f), None);
    malen_dyn(core::panic::Location::caller(), &mut Auftrag(&mut f, &mut r));
    r
}

/// Was [`malen`] zeichnet. Ein eigener Trait statt `dyn FnMut`: Dort gehörte
/// zu jedem Abschluss auch ein `call_once`, das nie jemand ruft und der Linker
/// trotzdem behält (273 Stück, 22 KB).
trait Malt {
    fn malen(&mut self, z: &mut Zeichner<'_>);
}

struct Auftrag<'a, F, R>(&'a mut Option<F>, &'a mut Option<R>);

impl<F: FnOnce(&mut Zeichner<'_>) -> R, R> Malt for Auftrag<'_, F, R> {
    fn malen(&mut self, z: &mut Zeichner<'_>) {
        *self.1 = self.0.take().map(|f| f(z));
    }
}

#[inline(never)]
fn malen_dyn(ort: &'static core::panic::Location<'static>, f: &mut dyn Malt) {
    let messen = fenster::MESSEN.load(Relaxed);
    let uhr = || if messen { crate::zeit::echte_nanos() } else { 0 };
    let (t0, mut innen) = (uhr(), 0);
    mit_fenster_dyn(true, &mut |z| {
        let ab = uhr();
        z.welt = crate::grafik::Farbwelt::Echt;
        f.malen(z);
        innen = uhr() - ab;
    });
    if messen {
        profil_merken(ort, t0, uhr(), innen);
    }
}

/// Messung (`!zeiten`): je Zeile im Quelltext, die malt, wie oft, wie lange
/// (µs) und wie lange davor nichts gemalt wurde (Rechnen, Warten).
struct Profil {
    ort: &'static core::panic::Location<'static>,
    n: u32,
    arbeit: u32,
    /// davon wirklich gezeichnet (sonst: auf Sperren gewartet, ausgepackt,
    /// kopiert)
    innen: u32,
    davor: u32,
}

static PROFIL: std::sync::Mutex<Vec<Profil>> = std::sync::Mutex::new(Vec::new());
/// Ende des letzten Malens (µs, Überlauf egal) und sein Faden.
static PROFIL_ZULETZT: (AtomicU32, AtomicU32) = (AtomicU32::new(0), AtomicU32::new(0));

pub(crate) fn profil_merken(ort: &'static core::panic::Location<'static>, von: u64, bis: u64, innen: u64) {
    let tid = eigene_tid().unwrap_or(0);
    let (vor, war) = (PROFIL_ZULETZT.0.swap((bis / 1000) as u32, Relaxed), PROFIL_ZULETZT.1.swap(tid, Relaxed));
    let luecke = ((von / 1000) as u32).wrapping_sub(vor);
    // nur zwischen zwei Aufrufen desselben Programms, und keine Pausen
    let davor = if war == tid && luecke < 400_000 { luecke } else { 0 };
    let (arbeit, innen) = (((bis - von) / 1000) as u32, (innen / 1000) as u32);
    kern_abschnitt(|| {
        let mut v = PROFIL.lock().unwrap_or_else(|e| e.into_inner());
        match v.iter().position(|p| core::ptr::eq(p.ort, ort) || p.ort == ort) {
            Some(i) => (v[i].n, v[i].arbeit, v[i].innen, v[i].davor) = (v[i].n + 1, v[i].arbeit + arbeit, v[i].innen + innen, v[i].davor + davor),
            None if v.len() < 256 => v.push(Profil { ort, n: 1, arbeit, innen, davor }),
            None => {}
        }
    });
}

/// Die teuersten Zeilen seit dem letzten Aufruf.
pub fn profil_nehmen() -> Vec<String> {
    profil_us().iter().take(14).map(|(ort, n, arbeit, innen, davor)| format!("{ort} {n}x, malt {} ms, davon Zeichnen {}, davor {} ms", arbeit / 1000, innen / 1000, davor / 1000)).collect()
}

/// Dasselbe als Zahlen, alle Zeilen: (Stelle, wie oft, malt, davon
/// Zeichnen, davor) in µs.
pub fn profil_us() -> Vec<(String, u32, u32, u32, u32)> {
    prozess::ins_programm(kern_abschnitt(|| {
        let mut v = core::mem::take(&mut *PROFIL.lock().unwrap_or_else(|e| e.into_inner()));
        v.ordnen_je(|p| core::cmp::Reverse(p.arbeit + p.davor));
        v.iter().map(|p| {
            let datei = p.ort.file().rsplit(['/', '\\']).next().unwrap_or("");
            (format!("{datei}:{}", p.ort.line()), p.n, p.arbeit, p.innen, p.davor)
        }).collect()
    }))
}

/// Funktion 4 mit C=1: Text in Nutzerpuffer `[Xsize: u32, Ysize: u32, 32-bpp-Pixel…]`.
pub fn text_in_puffer(ebx: u32, ecx: u32, t: &[u8], esi: u32, puffer: &mut [u8]) {
    pruefe_ende();
    if puffer.len() < 8 {
        return;
    }
    let bw = u32::from_le_bytes([puffer[0], puffer[1], puffer[2], puffer[3]]) as i32;
    let bh = u32::from_le_bytes([puffer[4], puffer[5], puffer[6], puffer[7]]) as i32;
    let farbe = (ecx & 0xFF_FFFF).to_le_bytes();
    let px = &mut puffer[8..];
    text_rects(ebx, ecx, t, esi, |x, y, w, h| {
        for yy in y.max(0)..(y + h).min(bh) {
            for xx in x.max(0)..(x + w).min(bw) {
                let o = (yy * bw + xx) as usize * 4;
                if let Some(p) = px.get_mut(o..o + 4) {
                    p[..3].copy_from_slice(&farbe[..3]);
                }
            }
        }
    });
}

/// Funktion 47: Zahl zeichnen. `wert` = Zahl (bl=0) bzw. gelesener Wert.
pub fn zahl(ebx: u32, wert: u64, edx: u32, esi: u32, edi: u32) {
    let t = schrift::zahl_text(wert, ebx);
    // Schrift F (Bit 28) → 0 = 6×9, 1 = 8×16 (cp866)
    let ff = (esi >> 28) & 1;
    // Text-Flags: B (Bit 30) und SSS übernehmen, FF aus F, C entfällt
    let ecx = esi & 0x4700_0000 | ff << 28 | esi & 0xFF_FFFF;
    text(edx, ecx, &t, t.len() as u32, edi);
}

/// Funktion 8: Knopf definieren (`edx` Bit 31 = löschen).
pub fn knopf(ebx: u32, ecx: u32, edx: u32, esi: u32) {
    let id = edx & 0xFF_FFFF;
    // unsichtbare Knöpfe sammelt der Pinsel und meldet sie am Ende
    if edx & 0xC000_0000 == 0x4000_0000 && pinsel::mit(|p| p.knopf(ebx, ecx, id, edx & 0x2000_0000 != 0)).is_some() {
        return;
    }
    if pinsel::mit(|p| p.fuer_rollflaeche()) == Some(true) {
        if edx & 0x8000_0000 == 0 {
            pinsel::mit(|p| p.knopf(ebx, ecx, id, edx & 0x2000_0000 != 0));
            mit_fenster_frei(|z| knopf_zeichnen(z, hoch(ebx), hoch(ecx), tief(ebx) + 1, tief(ecx) + 1, esi));
        }
        return;
    }
    pinsel::weg();
    if edx & 0x8000_0000 != 0 {
        mit_faden(|w, s| {
            if let Some(f) = w.slots[s].as_mut().and_then(|f| f.fenster.as_mut()) {
                f.knoepfe.retain(|k| k.id != id || k.system);
            }
        });
        return;
    }
    let zeichnen = edx & 0x4000_0000 == 0;
    let kein_rahmen = edx & 0x2000_0000 != 0;
    let mut direkt_fehler = None;
    if zeichnen {
        pinsel::grund_gilt(false);
        crate::abgang::beiseite();
    }
    mit_faden_und_ziel(|w, s, ziel| {
        let skin = w.skin.clone();
        let hell = w.slots[s].as_ref().is_some_and(|f| f.hell);
        let Some((welt, x, y, bw, bh, abgelegt, innen, fx, fy, sichtbar)) =
            w.slots[s].as_mut().and_then(|slot| slot.fenster.as_mut()).and_then(|f| {
                let welt = fenster::farbwelt(f.ebene, hell);
                let (ox, oy) = f.ursprung(&skin);
                let (x, y, bw, bh) = (hoch(ebx) + ox, hoch(ecx) + oy, tief(ebx) + 1, tief(ecx) + 1);
                if bw <= 0 || bh <= 0 || bw >= 0x8000 || bh >= 0x8000 {
                    return None;
                }
                f.knopf_eintragen(Knopf { id, x, y, w: bw, h: bh, kein_rahmen, system: false });
                Some((
                    welt,
                    x,
                    y,
                    bw,
                    bh,
                    f.abgelegt(),
                    matches!(f.stil, 3 | 4).then(|| f.arbeitsbereich(&skin)),
                    f.x,
                    f.y,
                    !f.minimiert,
                ))
            })
        else {
            return;
        };
        if zeichnen {
            if let Some((pixel, flip)) = ziel {
                match w.direkt_knopf_zeichnen(s, pixel, flip, (x, y, bw, bh), esi & 0xFF_FFFF) {
                    Ok(b) => w.markiere(b),
                    Err(e) => direkt_fehler = Some(e),
                }
            } else if !abgelegt {
                // Knöpfe in Skin-Fenstern bleiben im Arbeitsbereich.
                let Some(f) = w.slots[s].as_mut().and_then(|slot| slot.fenster.as_mut()) else { return };
                let mut p = f.bild();
                let mut z = Zeichner::neu(&mut p);
                if let Some((ax, ay, aw, ah)) = innen {
                    z.clip = Clip { x0: ax, y0: ay, x1: ax + aw, y1: ay + ah };
                }
                z.welt = welt;
                z.schirm = (fx, fy);
                knopf_zeichnen(&mut z, x, y, bw, bh, esi);
                drop(p);
                if sichtbar {
                    w.markiere(Clip { x0: fx + x, y0: fy + y, x1: fx + x + bw, y1: fy + y + bh });
                }
            }
        }
    });
    if let Some(e) = direkt_fehler {
        debug_text(&format!("Direct button drawing failed: {e:?}"));
    }
}

/// ESP32-OS (Z95): alle Knöpfe des eigenen Fensters löschen, deren Mitte im
/// Bereich (x, y, w, h) des Arbeitsbereichs liegt – vor dem Neuzeichnen
/// eines Teils (12.3).
pub fn knoepfe_weg((x, y, w, h): (i32, i32, i32, i32)) {
    pinsel::weg();
    mit_faden(|we, s| {
        let skin = we.skin.clone();
        let Some(f) = we.slots[s].as_mut().and_then(|f| f.fenster.as_mut()) else { return };
        let (ox, oy) = f.ursprung(&skin);
        let (x, y) = (x + ox, y + oy);
        f.knoepfe.retain(|k| k.system || !((x..x + w).contains(&(k.x + k.w / 2)) && (y..y + h).contains(&(k.y + k.h / 2))));
    });
}

// --------------------------------------------------------- Ereignisse

/// Danach gelten die Tasten als nicht gewollt. (Nicht gleich: Ein Programm
/// darf erst nachsehen und später holen.)
const UEBERSEHEN: u8 = 20;

fn ereignis_holen(w: &mut Welt, s: usize) -> u32 {
    let aktiv = w.aktiv() == Some(s);
    let gerollt = w.rolle_stand_offen(s);
    let Some(fz) = w.slots[s].as_mut() else { return 0 };
    let m = fz.maske;
    if m & 1 != 0 && fz.redraw {
        return 1;
    }
    if m & 2 != 0 && aktiv && !fz.tasten.is_empty() {
        // Ein Programm ohne Texteingabe holt sie nie: Das Ereignis käme immer
        // wieder und hielte alle anderen auf, auch „Schliessen“
        if fz.tasten_uebersehen < UEBERSEHEN {
            fz.tasten_uebersehen += 1;
            return 2;
        }
        fz.tasten.clear();
        fz.tasten_uebersehen = 0;
    }
    // Z95: Ein Tipp auf einen Knopf kommt als Druck und Knopf auf einmal an.
    // Der Druck zuerst, wie wenn der Finger noch läge: Die Schlange nahm sonst
    // den Tipp auf „Weiter“ auch als Richtung.
    // H6: Vor dem Knopf erfährt ein Programm, wohin seine Liste gerollt ist.
    let druck_offen = m & 32 != 0 && fz.maus_ev && (gerollt || fz.maus_neu & 0x700 != 0);
    if m & 4 != 0 && !fz.gedrueckte_knoepfe.is_empty() && !druck_offen {
        return 3;
    }
    if m & 16 != 0 && fz.hg_ev {
        fz.hg_ev = false;
        return 5;
    }
    if m & 32 != 0 && (fz.maus_ev || !fz.finger.is_empty()) {
        (fz.maus_ev, fz.maus_neu) = (false, 0);
        return 6;
    }
    if m & 64 != 0 && fz.ipc_ev {
        fz.ipc_ev = false;
        return 7;
    }
    if m & 128 != 0 && fz.netz_ev {
        fz.netz_ev = false;
        return 8;
    }
    0
}

/// Wartet bis zu `ms` (None = unbegrenzt) auf ein Ereignis.
#[cfg_attr(target_os = "espidf", optimize(size))]
fn warten_auf(ms: Option<u64>) -> u32 {
    warten_auf_mit_ipc(ms, None)
}

fn warten_auf_mit_ipc(ms: Option<u64>, native_ipc_pid: Option<u32>) -> u32 {
    crate::rollflaeche::verwerfen();
    pinsel::weg();
    let Some(tid) = eigene_tid() else { return 0 };
    let ende = ms.map(|m| crate::zeit::nanos() + m * 1_000_000);
    let _wach = Wach;
    // (je Aufwachen einmal: Hält jemand das Bild, geht es beim nächsten Mal)
    let mut rahmen = true;
    let hielt = heap_halten(false);
    let e = loop {
        pruefe_ende();
        let r = kern_abschnitt(|| {
            let mut g = fenster::welt();
            let w = g.get_or_insert_with(|| Welt::neu(640, fenster::hoehe()));
            let Some(s) = w.slot_von(tid) else { return Some(0) };
            if core::mem::take(&mut rahmen) && w.rahmen_faellig(s) {
                drop(g);
                crate::handuhr::wach();
                fenster::rahmen_nachziehen(s);
                return None;
            }
            let e = ereignis_holen(w, s);
            if e != 0 {
                return Some(e);
            }
            if native_ipc_pid.is_some_and(|pid| crate::native_ipc::event_ready(pid, crate::zeit::nanos())) {
                return Some(crate::native::EVENT_IPC_READY);
            }
            w.blatt_wartet(s);
            if w.listen_beobachter == Some(tid) && w.rahmen_liste.iter().any(|r| r.is_some()) {
                drop(g);
                fenster::rahmen_ausstehende();
                return None;
            }
            if crate::blaettern::faellig(tid) {
                drop(g);
                crate::handuhr::wach();
                crate::blaettern::merken();
                return None;
            }
            if crate::vorrat::faellig(tid) {
                drop(g);
                crate::handuhr::wach();
                crate::vorrat::arbeiten();
                return None;
            }
            if w.rolle_vorbereiten(s) {
                return None;
            }
            let rest = match ende {
                Some(t) => {
                    let jetzt = crate::zeit::nanos();
                    if jetzt >= t {
                        return Some(0);
                    }
                    (t - jetzt) / 1_000_000
                }
                None => 50,
            };
            if let Some(f) = w.slots[s].as_mut() {
                f.wartet = true;
            }
            let mut g = fenster::schlafen(g, rest.clamp(1, 50));
            if let Some(f) = g.as_mut().and_then(|w| w.slots.get_mut(s)?.as_mut()).filter(|f| f.tid == tid) {
                f.wartet = false;
            }
            rahmen = true;
            None
        });
        if let Some(e) = r {
            break e;
        }
    };
    heap_halten(hielt);
    e
}

/// ESP32-OS: Für alles, was sich bewegt – wartet auf ein Ereignis oder das
/// nächste Bild der Anzeige (0). So entsteht für jedes Bild genau eines:
/// zeichnen, warten, weiterrechnen mit [`bild_zeit`]. Kommt kein Bild, geht es
/// nach gut einem Bildwechsel weiter.
pub fn warte_bild() -> u32 {
    auf_bild(true)
}

/// Wie [`warte_bild`], aber Ereignisse bleiben liegen: für kurze Bewegungen,
/// nach denen das Programm in seine Schleife zurückkehrt.
pub fn warten_bild() {
    auf_bild(false);
}

fn auf_bild(ereignisse: bool) -> u32 {
    use crate::bildtakt;
    crate::rollflaeche::verwerfen();
    pinsel::weg();
    let Some(tid) = eigene_tid() else { return 0 };
    let ab = crate::zeit::nanos();
    let _wach = Wach;
    let (mut nummer, mut rahmen) = (None, ereignisse);
    loop {
        pruefe_ende();
        let r = kern_abschnitt(|| {
            let mut g = fenster::welt();
            let w = g.get_or_insert_with(|| Welt::neu(640, fenster::hoehe()));
            let Some(s) = w.slot_von(tid) else { return Some(0) };
            // (wie in `warten_auf`: Wer hier Bild um Bild wartet, zeichnet
            // vielleicht lange nichts)
            if core::mem::take(&mut rahmen) && w.rahmen_faellig(s) {
                drop(g);
                fenster::rahmen_nachziehen(s);
                return None;
            }
            let e = if ereignisse { ereignis_holen(w, s) } else { 0 };
            if e != 0 {
                return Some(e);
            }
            if ereignisse {
                w.blatt_wartet(s);
                if crate::blaettern::faellig(tid) {
                    drop(g);
                    crate::handuhr::wach();
                    crate::blaettern::merken();
                    return None;
                }
            }
            // Steht noch etwas aus, zeigt erst das nächste Bild das eben
            // Gezeichnete. Sonst hat es eines schon mitgenommen, womöglich
            // noch vor diesem Aufruf
            let (n, leer) = (bildtakt::nummer(), w.alles_gezeigt());
            let gesehen = &mut w.slots[s].as_mut()?.bild_gesehen;
            if *nummer.get_or_insert(if leer { *gesehen } else { n }) != n {
                *gesehen = n;
                return Some(0);
            }
            let frist = if bildtakt::offen(w) { bildtakt::OFFEN_MS } else { bildtakt::OHNE_MS };
            let rest = frist.saturating_sub((crate::zeit::nanos() - ab) / 1_000_000);
            if rest == 0 {
                bildtakt::ohne_bild();
                return Some(0);
            }
            bildtakt::schlafen(g, rest.min(bildtakt::OHNE_MS));
            None
        });
        if let Some(e) = r {
            return e;
        }
    }
}

/// ESP32-OS: Zeit (ns, wie [`zeit_ns`]), mit der sich Bewegtes für das nächste
/// Bild rechnet: Sie rückt mit jedem Bild um gleich viel weiter, auch wenn das
/// Programm einmal früher oder später dazu kommt. (Den Anfang mit [`zeit_ns`]
/// merken und `saturating_sub` nehmen: Das letzte Bild kann davor liegen.)
pub fn bild_zeit() -> u64 {
    pruefe_ende();
    crate::bildtakt::zeit()
}

/// Funktion 10.
pub fn warte_ereignis() -> u32 {
    warten_auf(None)
}

/// Funktion 11.
pub fn pruefe_ereignis() -> u32 {
    crate::rollflaeche::verwerfen();
    pinsel::weg();
    mit_faden(ereignis_holen).unwrap_or(0)
}

/// Funktion 23: Zeit in 1/100 s (0 = sofort 0).
pub fn warte_ereignis_max(hundertstel: u32) -> u32 {
    if hundertstel == 0 {
        pruefe_ende();
        return 0;
    }
    warten_auf(Some(u64::from(hundertstel) * 10))
}

/// Native event wait additionally observes the calling process's opt-in IPC.
pub(crate) fn natives_ereignis(timeout_ms: u32) -> u32 {
    let ms = match timeout_ms {
        u32::MAX => None,
        0 => Some(0),
        ms => Some(u64::from(ms.div_ceil(10)) * 10),
    };
    warten_auf_mit_ipc(ms, prozess::eigene_pid())
}

/// Wait only for this process's native IPC readiness; do not inspect or
/// consume window events. The window lock couples the predicate to sleep.
pub(crate) fn natives_ipc_warten(pid: u32, timeout_ms: u32) -> Result<bool, i32> {
    let ende = (timeout_ms != u32::MAX)
        .then(|| std::time::Instant::now() + std::time::Duration::from_millis(u64::from(timeout_ms)));
    loop {
        pruefe_ende();
        let result = kern_abschnitt(|| {
            let g = fenster::welt();
            match crate::native_ipc::wait_ready(pid, crate::zeit::nanos()) {
                Ok(true) => return Some(Ok(true)),
                Err(code) => return Some(Err(code)),
                Ok(false) => {}
            }
            let rest = match ende {
                Some(t) => {
                    let now = std::time::Instant::now();
                    if now >= t { return Some(Ok(false)); }
                    (t - now).as_millis() as u64
                }
                None => 50,
            };
            drop(fenster::schlafen(g, rest.clamp(1, 50)));
            None
        });
        if let Some(result) = result { return result; }
    }
}

/// Funktion 40: Ereignismaske setzen, liefert die alte.
pub fn maske(ebx: u32) -> u32 {
    mit_faden(|w, s| {
        let fz = w.slots[s].as_mut().unwrap_or_else(|| unreachable!());
        std::mem::replace(&mut fz.maske, ebx)
    })
    .unwrap_or(7)
}

/// Ein Textfeld (box_lib edit_box) des laufenden Fadens bekommt bzw.
/// verliert den Eingabefokus – Anlass für die Bildschirmtastatur (D8).
pub fn textfeld_fokus(an: bool) {
    let Some(tid) = eigene_tid() else { return };
    kern_abschnitt(|| {
        fenster::mit_welt(|w| {
            let vorher = w.textfokus;
            if an {
                w.textfokus = Some(tid);
            } else if w.textfokus == Some(tid) {
                w.textfokus = None;
                w.textfeld = None;
            }
            if vorher != w.textfokus {
                w.tastatur_manuell = None;
                GROSS.store(0, Relaxed);
            }
        })
    });
    fenster::wecken();
}

/// Der Nutzer hat ins Textfeld getippt: Fokus wie `textfeld_fokus(true)`,
/// dazu eine von Hand ausgeblendete Bildschirmtastatur („Weg“) wieder
/// zeigen. `textfeld_fokus(true)` allein tut das nicht, weil Textfelder es
/// bei jedem Neuzeichnen melden – sonst käme die Tastatur nach „Weg“ beim
/// nächsten Neuzeichnen zurück.
pub fn textfeld_angetippt() {
    textfeld_fokus(true);
    kern_abschnitt(|| fenster::mit_welt(|w| w.tastatur_manuell = None));
    fenster::wecken();
}

/// Faden, in dessen Textfeld als Nächstes ein Satz oder Name beginnt.
static GROSS: AtomicU32 = AtomicU32::new(0);

/// Beginnt an der Schreibmarke des eigenen Textfelds ein Satz? Die
/// Bildschirmtastatur bietet dann Grossbuchstaben an. Nach jeder Änderung
/// melden; für Adressen und Passwörter gar nicht.
pub fn textfeld_gross(an: bool) {
    GROSS.store(eigene_tid().filter(|_| an).unwrap_or(0), Relaxed);
}

/// Hat das Textfeld mit dem Fokus [`textfeld_gross`] gemeldet?
pub fn textfeld_will_gross() -> bool {
    textfeld_mit_fokus().is_some_and(|t| t == GROSS.load(Relaxed))
}

/// Lage des fokussierten Textfelds (Koordinaten wie die Zeichenfunktionen
/// des Fensters), damit die Bildschirmtastatur es nicht verdeckt.
pub fn textfeld_lage(x: i32, y: i32, w: i32, h: i32) {
    let Some(tid) = eigene_tid() else { return };
    kern_abschnitt(|| {
        fenster::mit_welt(|wl| {
            if wl.textfokus != Some(tid) {
                return;
            }
            let skin = wl.skin.clone();
            let Some(f) = wl.faden(tid).and_then(|z| z.fenster.as_ref()) else { return };
            let (ax, ay) = if f.flags & 2 != 0 {
                f.ursprung(&skin)
            } else {
                (0, f.versatz)
            };
            let (sx, sy) = (f.x + ax + x, f.y + ay + y);
            wl.textfeld = Some(Clip { x0: sx, y0: sy, x1: sx + w, y1: sy + h });
        })
    });
}

static TASTATUR_HOEHE: AtomicU32 = AtomicU32::new(0);

/// Höhe der Bildschirmtastatur (setzt ihr Dienst).
pub fn tastatur_hoehe_setzen(h: u32) {
    TASTATUR_HOEHE.store(h, Relaxed);
}

/// Z170: So viele Bildpunkte bleiben dem Fenster des Fadens über der
/// Bildschirmtastatur, wenn sie ganz unten steht (ab dem Ursprung seiner
/// Zeichenfunktionen). Ob sie gerade zu sehen ist, sagt [`tastatur_soll`].
pub fn platz_ueber_tastatur() -> Option<i32> {
    let tid = eigene_tid()?;
    let hoehe = TASTATUR_HOEHE.load(Relaxed) as i32;
    if hoehe == 0 {
        return None;
    }
    let unten = (bildschirmgroesse() & 0xFFFF) as i32 + 1 - hoehe;
    kern_abschnitt(|| {
        fenster::mit_welt(|w| {
            let skin = w.skin.clone();
            let f = w.faden(tid)?.fenster.as_ref()?;
            // (gehoben gälte mehr Platz, und das Feld wüchse nach)
            Some(unten - f.y - hub_von(tid, f) - f.ursprung(&skin).1)
        })
    })
}

/// Fenster, das für sein Textfeld höher steht: (Faden, Oberkante sonst, jetzt)
static GEHOBEN: std::sync::Mutex<Option<(u32, i32, i32)>> = std::sync::Mutex::new(None);

/// So viel steht das Fenster höher als sonst. Hat es seither jemand bewegt,
/// gilt die neue Lage als seine.
fn hub_von(tid: u32, f: &Fenster) -> i32 {
    match *GEHOBEN.lock().unwrap_or_else(|e| e.into_inner()) {
        Some((t, sonst, jetzt)) if t == tid && f.y == jetzt => sonst - jetzt,
        _ => 0,
    }
}

/// Das Textfeld und die Unterkante seines Fensters, wo sie ohne
/// [`textfeld_heben`] stünden.
pub fn textfeld_ungehoben() -> Option<(Clip, i32)> {
    kern_abschnitt(|| {
        fenster::mit_welt(|w| {
            let feld = w.textfeld?;
            let tid = w.textfokus?;
            let f = w.faden(tid)?.fenster.as_ref()?;
            let hub = hub_von(tid, f);
            Some((Clip { y0: feld.y0 + hub, y1: feld.y1 + hub, ..feld }, f.y + hub + f.h))
        })
    })
}

/// Das Fenster mit dem Textfeld `um` Punkte höher stellen als sonst, damit die
/// Bildschirmtastatur das Feld nicht verdeckt; 0 stellt es zurück. Nur ihr
/// Dienst ruft das auf. Steht das Fenster schon so, geschieht nichts.
pub fn textfeld_heben(um: i32) {
    if um == 0 && GEHOBEN.lock().unwrap_or_else(|e| e.into_inner()).is_none() {
        return;
    }
    kern_abschnitt(|| {
        fenster::mit_welt(|w| {
            let neu = w.textfokus.filter(|_| um != 0);
            let alt = GEHOBEN.lock().unwrap_or_else(|e| e.into_inner()).take();
            // ein anderes Fenster (oder keines) hat jetzt das Feld
            if let Some((tid, sonst, jetzt)) = alt
                && neu != Some(tid)
            {
                hoehe_stellen(w, tid, jetzt, sonst);
            }
            let Some(tid) = neu else { return };
            let Some(y) = w.faden(tid).and_then(|z| z.fenster.as_ref()).map(|f| f.y) else { return };
            let sonst = alt.filter(|a| a.0 == tid && a.2 == y).map_or(y, |a| a.1);
            hoehe_stellen(w, tid, y, sonst - um);
            *GEHOBEN.lock().unwrap_or_else(|e| e.into_inner()) = Some((tid, sonst, sonst - um));
        })
    });
}

/// Fenster des Fadens von der Oberkante `von` nach `nach` stellen, mitsamt der
/// gemeldeten Lage seines Textfelds; nicht, wenn es woanders steht.
fn hoehe_stellen(w: &mut Welt, tid: u32, von: i32, nach: i32) {
    let Some(s) = w.slot_von(tid).filter(|_| von != nach) else { return };
    if w.slots[s].as_ref().and_then(|z| z.fenster.as_ref()).is_none_or(|f| f.y != von) {
        return;
    }
    let alt = w.fenster_schmutz(s);
    w.markiere(alt);
    if let Some(f) = w.slots[s].as_mut().and_then(|z| z.fenster.as_mut()) {
        f.y = nach;
    }
    fenster::lage_neu();
    w.markiere_fenster(s);
    if w.textfokus == Some(tid)
        && let Some(feld) = &mut w.textfeld
    {
        feld.y0 += nach - von;
        feld.y1 += nach - von;
    }
    fenster::wecken();
}

/// Bildschirmtastatur von Hand ein- bzw. ausblenden (Taskleiste).
pub fn tastatur_umschalten() {
    kern_abschnitt(|| {
        fenster::mit_welt(|w| {
            let jetzt = w.tastatur_manuell.unwrap_or(w.textfeld_vorn());
            w.tastatur_manuell = Some(!jetzt);
        })
    });
    fenster::wecken();
}

/// Soll die Bildschirmtastatur sichtbar sein? Und wo ist das Textfeld?
pub fn tastatur_soll() -> (bool, Option<Clip>) {
    kern_abschnitt(|| fenster::mit_welt(|w| (w.tastatur_manuell.unwrap_or(w.textfeld_vorn()), w.textfeld)))
}

/// Faden mit Textfokus (None = keiner).
pub fn textfeld_mit_fokus() -> Option<u32> {
    kern_abschnitt(|| fenster::mit_welt(|w| w.textfokus))
}

/// Funktion 2: Taste holen (1 = Puffer leer).
pub fn taste() -> u32 {
    mit_faden(|w, s| {
        if w.aktiv() != Some(s) {
            return 1;
        }
        let Some(f) = w.slots[s].as_mut() else { return 1 };
        f.tasten_uebersehen = 0;
        f.tasten.pop_front().unwrap_or(1)
    })
    .unwrap_or(1)
}

/// Funktion 17: Knopf holen (1 = Puffer leer).
pub fn knopf_id() -> u32 {
    mit_faden(|w, s| {
        let id = w.slots[s].as_mut().and_then(|f| f.gedrueckte_knoepfe.pop_front()).unwrap_or(1);
        w.blatt_geholt(s, id >> 8);
        id
    })
    .unwrap_or(1)
}

/// Eigenes Fenster sofort entfernen, der Faden läuft weiter
/// (ESP32-OS-Erweiterung, siehe [`fenster::Welt::fenster_entfernen`]): ein
/// Programm, das nach dem Schliessen noch Daten sichert, verschwindet gleich
/// vom Schirm. Zeichnet es danach wieder (Funktion 0), erscheint es neu.
/// Bis es endet, wartet, wem Speicher fehlt ([`prozess::geht_eines`]).
pub fn fenster_entfernen() {
    prozess::geht_gleich();
    fenster_weg();
}

/// Dasselbe, ohne dass jemand auf den Speicher wartet: Das Startmenü macht
/// Platz und startet gleich noch ein Programm.
pub fn fenster_weg() {
    pinsel::weg();
    if mit_faden(|w, s| {
        let tid = w.slots[s].as_ref().map_or(0, |f| f.tid);
        w.fenster_entfernen(tid);
    })
    .is_some()
    {
        fenster::wecken();
    }
}

/// Dasselbe, um einem Programm Platz zu machen, das der eigene Faden gleich
/// startet: kehrt zurück, wenn auch das Bild fort ist (es blendet noch aus).
pub fn fenster_weichen() {
    fenster_weg();
    for _ in 0..40 {
        if fenster::mit_welt(|w| w.abgaenge.is_empty()) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// Zoom-Geste abholen (ESP32-OS-Erweiterung): (Faktor in Tausendstel seit
/// dem letzten Abholen, Mittelpunkt relativ zum Arbeitsbereich).
pub fn zoom_holen() -> (u32, i32, i32) {
    mit_faden(|w, s| {
        let skin = w.skin.clone();
        let (fx, fy) = w.slots[s].as_ref().and_then(|f| f.fenster.as_ref()).map_or((0, 0), |f| {
            let (ax, ay, _, _) = f.arbeitsbereich(&skin);
            (f.x + ax, f.y + ay)
        });
        let fz = w.slots[s].as_mut().unwrap_or_else(|| unreachable!());
        let (z, x, y) = std::mem::replace(&mut fz.zoom, (1000, 0, 0));
        (z, x - fx, y - fy)
    })
    .unwrap_or((1000, 0, 0))
}

/// ESP32-OS (B8): Lage, an der eine Maustaste gedrückt wurde, relativ zum
/// Arbeitsbereich (wie 37.1) – für Programme, die Lage und Tasten nur abfragen
/// (Browser: Markieren beginnt dort, wo der Finger aufsetzte, nicht wo er beim
/// nächsten Abfragen schon ist). Nach [`maus`] (3) zu rufen; kamen seither
/// zwei Tipps, folgt für den zweiten ein eigenes Ereignis.
pub fn druck_lage_holen() -> Option<(i32, i32)> {
    mit_faden(|w, s| {
        let skin = w.skin.clone();
        let (fx, fy) = w.slots[s].as_ref().and_then(|f| f.fenster.as_ref()).map_or((0, 0), |f| {
            let (ax, ay, _, _) = f.arbeitsbereich(&skin);
            (f.x + ax, f.y + ay)
        });
        let unten = w.maus.tasten;
        let fz = w.slots[s].as_mut().unwrap_or_else(|| unreachable!());
        fz.druck_holen(unten).map(|(x, y)| (x - fx, y - fy))
    })
    .flatten()
}

/// Funktion 37.4: Zeiger laden (Bild schon gelesen); liefert Griff oder 0.
pub fn zeiger_laden(bild: Option<crate::zeiger::Zeigerbild>) -> u32 {
    let Some(b) = bild else { return 0 };
    let Some(tid) = eigene_tid() else { return 0 };
    kern_abschnitt(|| {
        fenster::mit_welt(|w| {
            let b = b.clone();
            match w.zeiger.iter().position(Option::is_none) {
                Some(i) => {
                    w.zeiger[i] = Some((tid, b));
                    i as u32 + 1
                }
                None => {
                    w.zeiger.push(Some((tid, b)));
                    w.zeiger.len() as u32
                }
            }
        })
    })
}

/// Funktion 37.5: Zeiger des eigenen Fensters setzen; liefert den alten.
pub fn zeiger_setzen(griff: u32) -> u32 {
    mit_faden(|w, s| {
        let gueltig = griff.checked_sub(1).and_then(|i| w.zeiger.get(i as usize)).is_some_and(Option::is_some);
        if w.touchpad {
            let r = w.zeiger_rechteck();
            w.markiere(r);
        }
        let f = w.slots[s].as_mut()?.fenster.as_mut()?;
        let alt = std::mem::replace(&mut f.zeiger, if gueltig { griff } else { 0 });
        if w.touchpad {
            let r = w.zeiger_rechteck();
            w.markiere(r);
        }
        Some(alt)
    })
    .flatten()
    .unwrap_or(0)
}

/// ESP32-OS (Z81): Richtung des nächsten Übergangs ([`crate::abgang`]): Das
/// alte Bild weicht um `dx` Punkte zur Seite – negativ beim Öffnen einer
/// Unterseite, positiv beim Zurückgehen. Vor dem Neuzeichnen rufen; gilt auch
/// ohne Tipp (Wischen zum nächsten Monat).
pub fn uebergang(dx: i32) {
    let jetzt = crate::zeit::nanos();
    mit_faden(|w, s| {
        if let Some(fz) = w.slots[s].as_mut() {
            (fz.uebergang, fz.knopf_um) = (dx, Some(jetzt));
        }
    });
}

/// ESP32-OS (Z81): Stil, Design oder Hintergrund wechseln gleich – der jetzige
/// Bildschirm deckt das Umzeichnen zu und blendet dann über.
pub fn vorhang(stilwechsel: bool) {
    kern_abschnitt(|| {
        if let Some(buf) = crate::abgang::vorhang_bild(stilwechsel) {
            fenster::mit_welt(|w| w.abgang_vorhang(buf));
        }
    });
}

/// ESP32-OS: Liegt das Fenster des eigenen Fadens bei (x, y) zuoberst?
pub fn vorn_bei(x: i32, y: i32) -> bool {
    mit_faden(|w, s| w.fenster_bei(x, y) == Some(s)).unwrap_or(false)
}

/// ESP32-OS: Der angetippte Knopf im eigenen Fenster klingt nicht weiter aus.
pub fn leuchten_weg() {
    mit_faden(|w, s| w.leuchten_ende(s));
}

/// ESP32-OS: Ist das eigene Fenster das aktive?
pub fn vorn() -> bool {
    mit_faden(|w, s| w.aktiv() == Some(s)).unwrap_or(false)
}

/// ESP32-OS (Z115): Liegt ein anderes Fenster über dem grössten Teil des
/// eigenen? Dann eilt das Zeichnen nicht.
pub fn verdeckt() -> bool {
    mit_faden(|w, s| {
        let ganz = |s: usize| w.slots.get(s)?.as_ref()?.fenster.as_ref().filter(|f| !f.minimiert).map(|f| (f.x, f.y, f.w, f.h));
        let Some((x, y, b, h)) = ganz(s) else { return false };
        let davor = w.stapel.iter().rev().take_while(|&&t| t != s);
        davor.filter_map(|&t| ganz(t)).any(|(fx, fy, fb, fh)| {
            let (u, v) = ((x + b).min(fx + fb) - x.max(fx), (y + h).min(fy + fh) - y.max(fy));
            u > 0 && v > 0 && u * v >= b * h * 3 / 4
        })
    })
    .unwrap_or(false)
}

/// ESP32-OS (Z115): Sind alle anderen sichtbaren Fenster gezeichnet und der
/// Vorhang ([`vorhang`]) auf?
pub fn andere_fertig() -> bool {
    mit_faden(|w, s| {
        let zeichnet = |f: &fenster::FadenZ| f.neuzeichnen_seit.is_some() || f.redraw;
        !w.vorhang_wartet() && !w.slots.iter().enumerate().any(|(i, f)| i != s && f.as_ref().is_some_and(|f| f.fenster.as_ref().is_some_and(|w| !w.minimiert) && zeichnet(f)))
    })
    .unwrap_or(true)
}

/// ESP32-OS (Z81): Der Inhalt des eigenen Fensters rollt nach einem
/// schnellen Wisch aus, auch ohne gezeichneten Bildlauf.
pub fn schwung(an: bool) {
    mit_faden(|w, s| {
        if let Some(fz) = w.slots[s].as_mut() {
            fz.schwung = an;
        }
    });
}

/// Zeichenfläche des eigenen Fensters setzen (Arbeitsbereich-Koordinaten
/// x, y, w, h) oder mit `None` aufheben: Touch dort malt sofort (gedrückte
/// linke Taste) statt zu wischen. Eigene Erweiterung, kein KolibriOS-Aufruf.
pub fn zeichenflaeche_setzen(r: Option<(i32, i32, i32, i32)>) {
    mit_faden(|w, s| {
        let skin = w.skin.clone();
        if let Some(f) = w.slots[s].as_mut().and_then(|f| f.fenster.as_mut()) {
            let (ax, ay, _, _) = f.clientbox(&skin);
            f.zeichenflaeche = r.map(|(x, y, bw, bh)| (ax + x, ay + y, bw, bh));
        }
    });
}

/// Antippbare Flächen des eigenen Fensters, die keine Knöpfe sind
/// (Arbeitsbereich-Koordinaten); ersetzt die vorherigen.
pub fn tippfelder(liste: &[fenster::Tippfeld]) {
    mit_faden(|w, s| {
        let skin = w.skin.clone();
        if let Some(f) = w.slots[s].as_mut().and_then(|f| f.fenster.as_mut()) {
            let (ax, ay, _, _) = f.clientbox(&skin);
            f.tippfelder.clear();
            f.tippfelder.extend(liste.iter().map(|t| fenster::Tippfeld { lage: (ax + t.lage.0, ay + t.lage.1, t.lage.2, t.lage.3), ..*t }));
        }
    });
}

/// Eine weitere zu denen von [`tippfelder`] (Eingabefelder und Kästchen melden
/// sich beim Zeichnen selbst); gilt bis zum nächsten 12.1.
pub fn tippfeld_dazu(lage: (i32, i32, i32, i32), rund: i32) {
    mit_eigenem(|w, s| {
        let c = im_fenster(w, s, lage)?;
        let neu = fenster::Tippfeld::eins((c.x0, c.y0, lage.2, lage.3), rund);
        let v = &mut w.slots[s].as_mut()?.fenster.as_mut()?.tippfelder;
        if v.len() < 64 && !v.iter().any(|t| t.lage == neu.lage) {
            v.push(neu);
        }
        Some(())
    });
}

/// Z138: zweite Zeichenfläche neben [`zeichenflaeche_setzen`] (zwei Regler in
/// einem Fenster).
pub fn zeichenflaeche_zweite(r: Option<(i32, i32, i32, i32)>) {
    mit_faden(|w, s| {
        let skin = w.skin.clone();
        if let Some(f) = w.slots[s].as_mut().and_then(|f| f.fenster.as_mut()) {
            let (ax, ay, _, _) = f.clientbox(&skin);
            f.zeichenflaeche2 = r.map(|(x, y, bw, bh)| (ax + x, ay + y, bw, bh));
        }
    });
}

/// Funktion 37.6: eigenen Zeiger löschen.
pub fn zeiger_loeschen(griff: u32) {
    let Some(tid) = eigene_tid() else { return };
    kern_abschnitt(|| {
        fenster::mit_welt(|w| {
            if let Some(z) = griff.checked_sub(1).and_then(|i| w.zeiger.get_mut(i as usize))
                && z.as_ref().is_some_and(|(t, _)| *t == tid)
            {
                if w.touchpad {
                    let r = w.zeiger_rechteck();
                    w.markiere(r);
                }
                let z = &mut w.zeiger[(griff - 1) as usize];
                *z = None;
                for f in w.slots.iter_mut().flatten().filter_map(|f| f.fenster.as_mut()) {
                    if f.zeiger == griff {
                        f.zeiger = 0;
                    }
                }
            }
        })
    });
}

/// Funktion 66.1/66.2: Tastaturmodus (0 ASCII, 1 Scancodes).
pub fn tastatur_modus(sub: u32, ecx: u32) -> u32 {
    mit_faden(|w, s| {
        let fz = w.slots[s].as_mut().unwrap_or_else(|| unreachable!());
        if sub == 1 {
            fz.tasten_modus = ecx;
        }
        fz.tasten_modus
    })
    .unwrap_or(0)
}

// ------------------------------------------------------------- Maus (37)

/// Funktion 37 (Unterfunktionen 0, 1, 2, 3, 7).
pub fn maus(sub: u32) -> u32 {
    mit_faden(|w, s| {
        let m = w.maus;
        match sub {
            0 => (m.x as u32) << 16 | m.y as u32 & 0xFFFF,
            1 => {
                // Wie der KolibriOS-Kern (gui/mouse.inc, .mswin): relativ zur
                // clientbox – bei Fenstern ohne Flag „relativ“ ist das das
                // ganze Fenster (window.inc), sonst der Arbeitsbereich. Z3:
                // PasswordGen (Stil 0x14) traf vorher seine Checkboxen nicht.
                let skin = w.skin.clone();
                let (fx, fy) = w.slots[s].as_ref().and_then(|f| f.fenster.as_ref()).map_or((0, 0), |f| {
                    let (ax, ay, _, _) = f.clientbox(&skin);
                    (f.x + ax, f.y + ay)
                });
                // Z19: y als 16 Bit einfügen – vorher zog ein negatives y
                // (Zeiger über dem Fenster) 1 vom x-Feld ab
                ((m.x - fx) as u32) << 16 | (m.y - fy) as u32 & 0xFFFF
            }
            2 => m.tasten & 0x1F,
            3 => {
                let fz = w.slots[s].as_mut().unwrap_or_else(|| unreachable!());
                m.tasten & 0x1F | fz.maus_lesen()
            }
            7 => {
                let fz = w.slots[s].as_mut().unwrap_or_else(|| unreachable!());
                let (dx, dy) = std::mem::take(&mut fz.scroll);
                (dx as u32) << 16 | dy as u32 & 0xFFFF
            }
            _ => 0,
        }
    })
    .unwrap_or(0)
}

/// ESP32-OS (Z95): Weg des Wischens in Bildpunkten seit dem letzten Aufruf
/// (positiv = Inhalt weiter), statt Funktion 37.7. Wer das einmal ruft,
/// bekommt jede Bewegung des Fingers und nicht nur ganze Schritte.
pub fn rollen() -> (i32, i32) {
    // (hier und nicht erst vor dem Zeichnen: So ist der Weg der neueste)
    warten_bis_gezeigt();
    mit_faden(|w, s| {
        let fz = w.slots[s].as_mut().unwrap_or_else(|| unreachable!());
        if !core::mem::replace(&mut fz.px_rollen, true) {
            // bisher nur der Rest bis zum nächsten Schritt
            fz.scroll_px = (0, 0);
        }
        let ((x, y), (sx, sy)) = (core::mem::take(&mut fz.scroll_px), core::mem::take(&mut fz.scroll));
        let weg = (x + sx * fenster::SCROLL_SCHRITT, y + sy * fenster::SCROLL_SCHRITT);
        if weg == (0, 0) {
            fz.scroll_x = w.maus.x;
        }
        weg
    })
    .unwrap_or((0, 0))
}

/// ESP32-OS: Wo (x im Fenster, wie Funktion 37.1) der Wisch lag, den [`rollen`]
/// eben meldete. Wo der Finger jetzt ist, sagt das nicht: Tippte er gleich
/// danach auf die Leiste der Einstellungen, rollte der Wisch über die Seite
/// sie unter ihm weg, und der Tipp traf einen anderen Eintrag.
pub fn wisch_x() -> i32 {
    mit_faden(|w, s| {
        let f = w.slots[s].as_ref()?;
        Some(f.scroll_x - f.fenster.as_ref().map_or(0, |f| f.x + f.clientbox(&w.skin).0))
    })
    .flatten()
    .unwrap_or(0)
}

/// ESP32-OS (Z110): Nummer des Wischs, zu dem [`rollen`] gehört: Sie ändert
/// sich mit jedem neu aufgesetzten Finger.
pub fn wisch_nr() -> u32 {
    mit_faden(|w, s| w.slots[s].as_ref().map_or(0, |f| f.wisch_nr)).unwrap_or(0)
}

// ------------------------------------------------------- Zeit, System

/// Funktion 3.
pub fn uhrzeit() -> u32 {
    pruefe_ende();
    crate::zeit::uhrzeit_bcd()
}

/// Funktion 29.
pub fn datum() -> u32 {
    pruefe_ende();
    crate::zeit::datum_bcd()
}

/// Funktion 26.9.
pub fn zeitzaehler() -> u32 {
    pruefe_ende();
    crate::zeit::hundertstel()
}

/// Funktion 26.10.
pub fn zeit_ns() -> u64 {
    pruefe_ende();
    crate::zeit::nanos()
}

/// Funktion 5: warten (1/100 s); 0 tut nichts.
pub fn warten(hundertstel: u32) {
    pinsel::weg();
    pruefe_ende();
    let mut rest = u64::from(hundertstel) * 10;
    if crate::handuhr::warten(rest) {
        return;
    }
    while rest > 0 {
        let s = rest.min(50);
        std::thread::sleep(std::time::Duration::from_millis(s));
        rest -= s;
        pruefe_ende();
    }
}

/// Funktion 14: (Breite−1)·65536 + (Höhe−1).
pub fn bildschirmgroesse() -> u32 {
    pruefe_ende();
    kern_abschnitt(|| fenster::mit_welt(|w| ((w.w - 1) as u32) << 16 | (w.h - 1) as u32))
}

/// Funktion 35: Bildpunkt des Bildschirms (Versatz = y·Breite + x).
pub fn bildpunkt(versatz: u32) -> u32 {
    pruefe_ende();
    match direkt_aufnahme() {
        Ok(Some(aufnahme)) => {
            let i = versatz as usize;
            if i >= aufnahme.breite * aufnahme.hoehe { return 0; }
            let (x, y) = (i % aufnahme.breite, i / aufnahme.breite);
            let pos = if aufnahme.bild.flip() {
                x * aufnahme.hoehe + aufnahme.hoehe - 1 - y
            } else {
                (aufnahme.breite - 1 - x) * aufnahme.hoehe + y
            };
            return crate::grafik::von565(aufnahme.bild.pixel()[pos]);
        }
        Ok(None) => {}
        Err(e) => {
            debug_text(&format!("Direct pixel read failed: {e}"));
            return 0;
        }
    }
    let mut modus_gewechselt = false;
    let farbe = kern_abschnitt(|| {
        fenster::mit_welt(|w| {
            if w.direkt_redraw_aktiv {
                modus_gewechselt = true;
                return 0;
            }
            // ganzer Bildschirm als Puffer – nur wenn der System-Heap reicht
            let Some(mut p) = Puffer::versuche(w.w as usize, w.h as usize, 0, prozess::fenster_frei()) else { return 0 };
            w.komponieren(&mut p);
            let (x, y) = (versatz as i32 % w.w, versatz as i32 / w.w);
            if y < w.h { crate::grafik::von565(p.punkt(x, y)) } else { 0 }
        })
    });
    if modus_gewechselt { return bildpunkt(versatz); }
    farbe
}

/// Funktion 48 (Unterfunktionen 0, 2, 3, 4, 5, 6, 7). `buf` für 2/3 (Farbtabelle).
pub fn stil(sub: u32, ecx: u32, edx: u32, buf: &mut [u8]) -> (u32, u32) {
    pruefe_ende();
    kern_abschnitt(|| {
        fenster::mit_welt(|w| match sub {
            0 => {
                for fz in w.slots.iter_mut().flatten() {
                    fz.redraw = true;
                }
                fenster::wecken();
                (0, 0)
            }
            2 => {
                for (i, c) in buf.chunks_exact(4).take(10).enumerate() {
                    w.farben[i] = u32::from_le_bytes([c[0], c[1], c[2], c[3]]);
                }
                (0, 0)
            }
            3 => {
                let n = (edx as usize).min(buf.len()).min(40);
                let mut b = [0u8; 40];
                let mut farben = w.farben;
                if !crate::thema::oldschool() {
                    // Z81: Farben, die der Kern als Fenstergrund, Knopf und
                    // Schrift erkennt und ins eingestellte Design umrechnet
                    farben[5..9].copy_from_slice(&[0xF0F0F0, 0xD8D8D8, 0x202020, 0x101010]);
                }
                for (i, c) in farben.iter().enumerate() {
                    b[i * 4..i * 4 + 4].copy_from_slice(&c.to_le_bytes());
                }
                buf[..n].copy_from_slice(&b[..n]);
                (0, 0)
            }
            4 => (w.skin.hoehe as u32, 0),
            5 => {
                let (l, o, r, u) = w.arbeitsflaeche;
                ((l as u32) << 16 | r as u32, (o as u32) << 16 | u as u32)
            }
            6 => {
                let (l, r, o, u) = (hoch(ecx), tief(ecx), hoch(edx), tief(edx));
                w.arbeitsflaeche = (l.max(0), o.max(0), r.min(w.w - 1), u.min(w.h - 1));
                (0, 0)
            }
            7 => {
                let (l, o, r, u) = w.skin.raender;
                ((l as u32) << 16 | r as u32, (o as u32) << 16 | u as u32)
            }
            _ => (0, 0),
        })
    })
}

/// Funktion 48.8 (aus Speicher): Skin-Datei setzen, Touch-Faktor wie bisher.
/// Liefert 0 = ok, 1 = Fehler.
pub fn skin_setzen(daten: &[u8]) -> u32 {
    pruefe_ende();
    let s = kern_abschnitt(|| fenster::mit_welt(|w| w.skin.skala));
    u32::from(crate::skin::anwenden(daten, s).is_err())
}

/// Funktion 9: Fadeninfo in `buf` (1 KB); `slot` −1 = eigener. Liefert den
/// höchsten Slot.
pub fn faden_info(slot: i32, buf: &mut [u8; 1024]) -> i32 {
    pruefe_ende();
    let tid = eigene_tid();
    let infos = crate::prozess::liste();
    kern_abschnitt(|| {
        fenster::mit_welt(|w| {
            let s = if slot == -1 { tid.and_then(|t| w.slot_von(t)).unwrap_or(1) } else { slot.max(0) as usize };
            let hoechster = (w.slots.len() - 1) as i32;
            buf[..76].fill(0);
            let put32 = |b: &mut [u8; 1024], o: usize, v: u32| b[o..o + 4].copy_from_slice(&v.to_le_bytes());
            let put16 = |b: &mut [u8; 1024], o: usize, v: u16| b[o..o + 2].copy_from_slice(&v.to_le_bytes());
            let stapelpos = w.stapel.iter().position(|&x| x == s).map_or(0, |p| p + 2);
            put16(buf, 4, stapelpos as u16);
            let an_pos = slot.max(0) as usize;
            let slot_an = if an_pos >= 2 { w.stapel.get(an_pos - 2).copied().unwrap_or(0) } else { 1 };
            put16(buf, 6, slot_an as u16);
            if s == 1 {
                buf[10..21].copy_from_slice(b"IDLE       ");
                put32(buf, 26, 0x100_0000);
                put32(buf, 30, 1);
                return hoechster;
            }
            let Some(fz) = w.slots.get(s).and_then(Option::as_ref) else {
                put16(buf, 50, 9);
                return hoechster;
            };
            let mut name = [b' '; 11];
            for (d, c) in name.iter_mut().zip(fz.name.bytes()) {
                *d = c;
            }
            buf[10..21].copy_from_slice(&name);
            let mem = infos.iter().find(|p| p.pid == fz.pid).map_or(0, |p| p.heap_groesse);
            put32(buf, 26, mem.saturating_sub(1) as u32);
            put32(buf, 30, fz.tid);
            if let Some(f) = &fz.fenster {
                let (ax, ay, aw, ah) = f.clientbox(&w.skin);
                for (o, v) in [(34, f.x), (38, f.y), (42, f.w - 1), (46, f.h - 1), (54, ax), (58, ay), (62, aw), (66, ah)] {
                    put32(buf, o, v as u32);
                }
                buf[70] = u8::from(f.vor_max.is_some()) | u8::from(f.minimiert) << 1;
            }
            put16(buf, 50, if fz.wartet { 5 } else { 0 });
            buf[71..75].copy_from_slice(&fz.maske.to_le_bytes());
            buf[75] = fz.tasten_modus as u8;
            hoechster
        })
    })
}

/// Funktion 18 (Unterfunktionen 2, 3, 7, 13, 16, 17, 18, 21).
pub fn system(sub: u32, ecx: u32) -> u32 {
    pruefe_ende();
    match sub {
        2 | 18 => {
            let pid = if sub == 2 {
                kern_abschnitt(|| fenster::mit_welt(|w| w.slots.get(ecx as usize).and_then(|f| f.as_ref()).map(|f| f.pid)))
            } else {
                Some(ecx)
            };
            match pid {
                Some(p) if crate::prozess::beende(p) => 0,
                _ => u32::MAX,
            }
        }
        3 => {
            kern_abschnitt(|| {
                fenster::mit_welt(|w| {
                    let s = ecx as usize;
                    if w.slots.get(s).and_then(|f| f.as_ref()).is_some_and(|f| f.fenster.is_some()) {
                        w.aktivieren(s);
                    }
                })
            });
            0
        }
        7 => kern_abschnitt(|| fenster::mit_welt(|w| w.aktiv().unwrap_or(1) as u32)),
        // Kernversion: 0.7.7.0 + Revision; ESP32-OS meldet 1.0.0.0
        13 => 0x0001_0000,
        16 | 17 => {
            let infos = crate::prozess::liste();
            let groesse: usize = infos.iter().map(|p| p.heap_groesse).sum();
            let belegt: usize = infos.iter().map(|p| p.heap_belegt).sum();
            if sub == 16 { ((groesse - belegt) / 1024) as u32 } else { (groesse / 1024) as u32 }
        }
        21 => kern_abschnitt(|| {
            fenster::mit_welt(|w| {
                w.slots.iter().position(|f| f.as_ref().is_some_and(|f| f.tid == ecx)).map_or(0, |s| s as u32)
            })
        }),
        _ => u32::MAX,
    }
}

/// Funktion 18.22: Fenster minimieren (ecx 0 = Slot, 1 = PID) oder
/// wiederherstellen (2 = Slot, 3 = PID). Liefert 0 oder −1.
pub fn minimieren(ecx: u32, edx: u32) -> u32 {
    pruefe_ende();
    kern_abschnitt(|| {
        let slot = |w: &Welt| if ecx & 1 == 0 { Some(edx as usize) } else { w.slots.iter().position(|f| f.as_ref().is_some_and(|f| f.pid == edx && f.fenster.is_some())) };
        let bild = if ecx < 2 { fenster::mit_welt(|w| slot(w).and_then(|s| w.abgang_bild(s))) } else { None };
        // (malt es gerade: nicht darauf warten, der Finger ist dran)
        let kopie = bild.and_then(|b| fenster::wenn_frei(&b).and_then(|b| crate::abgang::kopie(&b)));
        let r = fenster::mit_welt(|w| {
            let s = slot(w);
            let Some(s) = s.filter(|&s| w.slots.get(s).and_then(|f| f.as_ref()).is_some_and(|f| f.fenster.is_some())) else { return u32::MAX };
            if ecx < 2 {
                let alt = w.fenster_rechteck(s);
                w.minimieren(s, kopie);
                w.liste_geaendert();
                if let Some(a) = w.aktiv() {
                    w.rahmen_frisch(a);
                    w.direkt_beschaedigt(w.fenster_rechteck(a));
                }
                w.direkt_beschaedigt(alt);
            } else {
                w.aktivieren(s);
            }
            0
        });
        // (gleich hier: Die Taskleiste hat den Tipp eben erst beantwortet)
        fenster::rahmen_ausstehende();
        r
    })
}

/// S1: Der eigene Faden bekommt bei jeder Änderung der Fensterliste sofort
/// ein Neuzeichnen-Ereignis (Taskleiste).
pub fn fensterliste_beobachten() {
    let Some(tid) = eigene_tid() else { return };
    kern_abschnitt(|| fenster::mit_welt(|w| w.listen_beobachter = Some(tid)));
}

/// Alle Fenster neu zeichnen lassen (ESP32-OS: Sprache, Hintergrund).
pub fn alle_neu_zeichnen() {
    kern_abschnitt(|| fenster::mit_welt(|w| w.alle_neu_zeichnen()));
}

/// Funktion 18.25: Fensterebene lesen (ecx 1) oder setzen (ecx 2, esi).
/// `edx` = PID oder −1 (eigenes Fenster; ohne Fenster gilt es für das nächste).
pub fn fensterebene(ecx: u32, edx: u32, esi: u32) -> u32 {
    pruefe_ende();
    let eigen = eigene_tid();
    kern_abschnitt(|| {
        fenster::mit_welt(|w| {
            let s = if edx == u32::MAX {
                eigen.and_then(|t| w.slot_von(t))
            } else {
                w.slots.iter().position(|f| f.as_ref().is_some_and(|f| f.pid == edx && f.fenster.is_some()))
            };
            let Some(s) = s else { return 0 };
            if ecx == 1 {
                w.slots[s].as_ref().and_then(|f| f.fenster.as_ref()).map_or(0, |f| f.ebene as u32)
            } else {
                u32::from(w.ebene_setzen(s, esi as i32))
            }
        })
    })
}

/// Das nächste neue Fenster des eigenen Fadens entsteht minimiert: So malt es
/// ein Dienst in Ruhe, lange bevor es jemand braucht (`minimieren(2, …)`).
pub fn fenster_vorab() {
    mit_faden(|w, s| {
        if let Some(f) = w.slots[s].as_mut() {
            f.verborgen_vorab = true;
        }
    });
}

/// Ein Dienst, dessen Fenster fertig und minimiert bereitliegt, gibt es her,
/// wenn Speicher fehlt. Ob er noch eines hat, sagt ihm [`hat_fenster`].
pub fn fenster_entbehrlich() {
    mit_faden(|w, s| {
        if let Some(f) = w.slots[s].as_mut() {
            f.entbehrlich = true;
        }
    });
}

/// Hat der eigene Faden ein Fenster?
pub fn hat_fenster() -> bool {
    mit_faden(|w, s| w.slots[s].as_ref().is_some_and(|f| f.fenster.is_some())).unwrap_or(false)
}

/// Fensterliste (ESP32-OS-Erweiterung für die Taskleiste).
pub fn fenster_liste() -> Vec<fenster::FensterInfo> {
    pruefe_ende();
    prozess::ins_programm(kern_abschnitt(|| fenster::mit_welt(|w| w.fenster_liste())))
}

/// Funktion 15: Hintergrund. `daten` für 15.5 (BGR), Rückgabe für 15.6/15.8.
pub fn hintergrund(sub: u32, ecx: u32, edx: u32, daten: &[u8]) -> (u32, u32) {
    pruefe_ende();
    kern_abschnitt(|| {
        fenster::mit_welt(|w| match sub {
            1 => {
                // Grenze wie ein grosses Hintergrundbild (System-Heap schützen)
                let n = (ecx as usize).checked_mul(edx as usize).and_then(|p| p.checked_mul(3));
                match n {
                    Some(n) if ecx <= 4096 && edx <= 4096 && n <= 16 << 20 => {
                        // M3: altes Bild zuerst frei, neues nur mit Reserve
                        w.hg_daten = Vec::new();
                        match prozess::system_puffer(n) {
                            Some(v) => {
                                w.hg_groesse = (ecx, edx);
                                w.hg_daten = v;
                            }
                            None => {
                                w.hg_groesse = (0, 0);
                                debug_text("Hintergrund: zu wenig Systemspeicher");
                            }
                        }
                    }
                    _ => {}
                }
                (0, 0)
            }
            2 => {
                // Z19: `o + 3` lief auf 32 Bit bei ecx nahe 0xFFFF_FFFF über
                // (Slice-Panik im Kern = ganzes System)
                if let Some(z) = (ecx as usize).checked_add(3).and_then(|e| w.hg_daten.get_mut(ecx as usize..e)) {
                    z.copy_from_slice(&edx.to_le_bytes()[..3]);
                }
                (0, 0)
            }
            3 => {
                w.hintergrund_rendern();
                (0, 0)
            }
            4 => {
                w.hg_modus = if ecx == 1 { 1 } else { 2 };
                (0, 0)
            }
            5 => {
                let o = edx as usize;
                if o < w.hg_daten.len() {
                    let n = daten.len().min(w.hg_daten.len() - o);
                    w.hg_daten[o..o + n].copy_from_slice(&daten[..n]);
                }
                (0, 0)
            }
            6 => (w.hg_daten.as_mut_ptr() as usize as u32, 0),
            7 => (1, 0),
            8 => {
                let c = w.hg_zuletzt;
                (((c.x0.max(0) as u32) << 16) | (c.x1 - 1).max(0) as u32, ((c.y0.max(0) as u32) << 16) | (c.y1 - 1).max(0) as u32)
            }
            9 => {
                w.hintergrund_rendern();
                w.hg_zuletzt = Clip { x0: hoch(ecx), y0: hoch(edx), x1: tief(ecx) + 1, y1: tief(edx) + 1 };
                (0, 0)
            }
            _ => (u32::MAX, 0),
        })
    })
}

/// Funktion 39: Hintergrund lesen (1 Grösse, 2 Pixel, 4 Modus).
pub fn hintergrund_lesen(sub: u32, ecx: u32) -> u32 {
    pruefe_ende();
    kern_abschnitt(|| {
        fenster::mit_welt(|w| match sub {
            1 => w.hg_groesse.0 << 16 | w.hg_groesse.1,
            2 => {
                let o = ecx as usize;
                w.hg_daten.get(o..o + 3).map_or(2, |b| u32::from(b[2]) << 16 | u32::from(b[1]) << 8 | u32::from(b[0]))
            }
            4 => w.hg_modus,
            _ => u32::MAX,
        })
    })
}

/// Funktion 51.1: Faden starten (Stapel in KB). Liefert TID oder −1.
pub fn faden(stapel_kb: usize, f: Box<dyn FnOnce() + Send>) -> i32 {
    pruefe_ende();
    crate::prozess::faden_starten(stapel_kb, f).map_or(-1, |t| t as i32)
}

/// Reserve im Heap eines Programms, die Funktion 68.12 nicht hergibt:
/// 1/16 des Heaps, höchstens 256 KB. Rust-Code im Faden des Programms
/// (Systemfunktionen, Bilddekoder) belegt ebenfalls dort – fände er den Heap
/// voll, würde das Programm beendet („Speicher voll“). So liefert zuerst
/// malloc des Programms null (B10: der Browser zeigt „Zu wenig Speicher“
/// statt beendet zu werden).
pub fn heap_reserve(groesse_heap: usize) -> usize {
    (groesse_heap / 16).min(256 * 1024)
}

/// M8: Passt eine Belegung von `n` Bytes noch in den System-Heap, ohne
/// dessen Reserve ([`crate::grafik::RESERVE`]) anzugreifen? Für
/// Belegungen in [`crate::kern_abschnitt`] (dort bricht ein Fehlschlag das
/// ganze System ab, nicht nur das Programm).
pub fn system_belegung_moeglich(n: usize) -> bool {
    n.checked_add(crate::grafik::RESERVE).is_some_and(|b| prozess::system_frei() >= b)
}

/// Wie [`system_belegung_moeglich`], für mehrere getrennte Belegungen.
pub fn system_belegung_gesamt_moeglich(n: usize) -> bool {
    n.checked_add(crate::grafik::RESERVE).is_some_and(|b| prozess::system_frei_gesamt() >= b)
}

/// Z81: Passt ein grosser Block von `block` Bytes in den System-Heap und
/// bleibt nach insgesamt `alles` Bytes dessen Reserve? Für Bilder: verlangt
/// die Reserve nicht am Stück (der Heap ist am Board oft zerstückelt).
pub fn system_platz_fuer(block: usize, alles: usize) -> bool {
    prozess::system_frei() > block && prozess::system_frei_gesamt() >= alles.saturating_add(crate::grafik::RESERVE)
}

/// Freier Platz im Heap des eigenen Programms (ohne Blockköpfe und
/// Zerstückelung zu rechnen, samt dem, was er wieder dazunehmen könnte); None
/// ausserhalb eines Programms.
pub fn programm_speicher_frei() -> Option<usize> {
    #[cfg(feature = "native-global-heap")]
    if prozess::eigener_global_heap().is_some() {
        return Some(prozess::system_frei_gesamt().saturating_sub(crate::native_heap::RESERVE));
    }
    prozess::eigener_heap().map(|h| h.frei())
}

/// Hält dieser Faden den Heap (`an`)? Liefert, was vorher galt.
fn heap_halten(an: bool) -> bool {
    // SAFETY: eigener Kontext; er lebt, solange der Faden läuft.
    let Some(f) = (unsafe { prozess::faden().as_ref() }) else { return false };
    let vorher = f.haelt_heap.get();
    if an && !vorher {
        // Ein Fenster wartet auf Platz: ihm den Vortritt lassen, höchstens
        // 300 ms (es sieht alle 20 ms nach)
        for _ in 0..30 {
            if !prozess::platz_wird_gesucht() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
    if vorher != an && prozess::eigener_heap().is_some_and(|h| h.halten(an)) {
        f.haelt_heap.set(an);
    }
    vorher
}

/// Während `f` läuft, gibt das eigene Programm nichts von seinem Heap ab
/// ([`crate::heap::Heap::abgeben`]), ausser dieser Faden wartet auf ein
/// Ereignis. Für Code, der fragt, wie viel frei ist, und dann damit rechnet:
/// Dekoder, Seiten einer PDF.
pub fn speicher_behalten<R>(f: impl FnOnce() -> R) -> R {
    let hielt = heap_halten(true);
    let r = f();
    heap_halten(hielt);
    r
}

/// Umgekehrt: Während `f` läuft, rechnet dieser Faden nicht mit dem freien
/// Platz, auch mitten in [`speicher_behalten`] nicht. Für ein Programm, das
/// auf seinen eigenen Dialog wartet. (Waveshare 28.12.: Der PDF-Betrachter
/// hielt bei offener Dateiauswahl 5,6 MB und benutzte 0,2; daneben ging nicht
/// einmal das Startmenü auf.)
pub fn speicher_loslassen<R>(f: impl FnOnce() -> R) -> R {
    let hielt = heap_halten(false);
    let r = f();
    heap_halten(hielt);
    r
}

/// Der Browser lädt eine Seite: Zwei Sekunden lang gibt das Programm nichts
/// ab, nur damit ein Bild im Hintergrund ausgepackt liegen kann. (Startet ein
/// anderes Programm, gibt es weiterhin ab, was es nicht benutzt.)
pub fn speicher_gleich_gebraucht() {
    if let Some(h) = prozess::eigener_heap() {
        h.arbeitet(true);
    }
}

/// Grösster freie Block im Heap des eigenen Programms (None = kein eigener
/// Heap): ob eine grosse Belegung am Stück gelingt.
pub fn programm_speicher_groesster_block() -> Option<usize> {
    #[cfg(feature = "native-global-heap")]
    if prozess::eigener_global_heap().is_some() {
        return Some(prozess::system_frei().min(
            prozess::system_frei_gesamt().saturating_sub(crate::native_heap::RESERVE)));
    }
    prozess::eigener_heap().map(|h| h.groesster_freier_block())
}

/// Passt eine Belegung von `n` Byte am Stück in den Heap des eigenen
/// Programms (true ohne eigenen Heap)? Schneller als nach dem grössten Block
/// zu fragen: [`crate::heap::Heap::passt_am_stueck`].
pub fn programm_passt_am_stueck(n: impl TryInto<usize>) -> bool {
    let Ok(n) = n.try_into() else { return false };
    #[cfg(feature = "native-global-heap")]
    if prozess::eigener_global_heap().is_some() {
        return programm_speicher_groesster_block().is_none_or(|frei| frei >= n);
    }
    prozess::eigener_heap().is_none_or(|h| h.passt_am_stueck(n))
}

/// Y2: Notreserve von `groesse` Byte im Heap des eigenen Programms anlegen
/// (bzw. nach einer Benutzung wieder anlegen); siehe
/// [`crate::heap::Heap::notreserve_anlegen`]. false: kein eigener Heap oder
/// kein Block dieser Grösse frei.
pub fn notreserve_anlegen(groesse: usize) -> bool {
    prozess::eigener_heap().is_some_and(|h| h.notreserve_anlegen(groesse))
}

/// Y2: wie oft die Notreserve des eigenen Programms schon gebraucht wurde
/// (0 ohne eigenen Heap).
pub fn notreserve_benutzt() -> usize {
    prozess::eigener_heap().map_or(0, |h| h.notreserve_benutzt())
}

/// Funktion 68.12: Speicherblock im Heap des Programms.
pub fn speicher_holen(groesse: usize) -> *mut u8 {
    pruefe_ende();
    #[cfg(not(target_os = "espidf"))]
    if crate::heap::test_ausfall(groesse) {
        return core::ptr::null_mut();
    }
    #[cfg(feature = "native-global-heap")]
    if let Some(heap) = prozess::eigener_global_heap() {
        return core::alloc::Layout::from_size_align(groesse.max(1), 16)
            .map_or(core::ptr::null_mut(), |layout| heap.alloc(layout));
    }
    match prozess::heap_geprueft() {
        // (kleine Blöcke auf 8: Auf 16 kostete am Board jeder 8 Byte mehr)
        Some(h) if hat_platz(h, groesse) => h.alloc(groesse, if groesse < 1024 { 8 } else { 16 }),
        _ => core::ptr::null_mut(),
    }
}

/// Sind im Heap über die Reserve hinaus noch `mehr` Bytes frei?
fn hat_platz(h: &crate::heap::Heap, mehr: usize) -> bool {
    let braucht = mehr.saturating_add(heap_reserve(h.groesse()));
    // (`frei` fragt vielleicht den Pool: nur, wenn es darauf ankommt)
    h.groesse().saturating_sub(h.belegt()) >= braucht || h.frei() >= braucht
}

/// Funktion 68.13: Speicherblock freigeben (true = ok).
///
/// # Safety
/// `p` stammt aus `speicher_holen` desselben Programms.
pub unsafe fn speicher_frei(p: *mut u8) -> bool {
    pruefe_ende();
    #[cfg(feature = "native-global-heap")]
    if let Some(heap) = prozess::eigener_global_heap() {
        let freed = heap.free(p);
        if !freed { freigabe_abgelehnt(p); }
        return freed;
    }
    match prozess::heap_geprueft() {
        // SAFETY: Vertrag des Aufrufers.
        Some(h) if h.enthaelt(p) => {
            let ok = unsafe { h.free(p) };
            if !ok {
                freigabe_abgelehnt(p);
            }
            ok
        }
        _ => false,
    }
}

/// Der Heap des Programms hat eine Freigabe abgelehnt (doppelt oder kein
/// belegter Block): Fehler des Programms, ins Systemlog (der Extremtest
/// wertet „Speicherfehler“ als Fehler); am PC mit Aufrufstapel. Das
/// Programm läuft weiter, sein Heap ist unverändert.
pub fn freigabe_abgelehnt(p: *mut u8) {
    // nur die PID (ohne Sperre der Prozessliste: der Aufruf kann aus
    // `dealloc` kommen, während der Faden sie hält)
    let pid = prozess::eigene_pid().unwrap_or(0);
    let text = kern_abschnitt(|| format!("Speicherfehler: Freigabe von 0x{:08x} abgelehnt (doppelt oder kein belegter Block) – Programm pid {pid}", p as usize));
    debug_text(&text);
    #[cfg(not(target_os = "espidf"))]
    kern_abschnitt(|| eprintln!("{text}
{}", std::backtrace::Backtrace::force_capture()));
}

/// Funktion 68.20: Block vergrössern/verkleinern.
///
/// # Safety
/// `p` stammt aus `speicher_holen` (oder ist null), `alt` ist seine Grösse.
pub unsafe fn speicher_neu(p: *mut u8, alt: usize, neu: usize) -> *mut u8 {
    // Z19: verkleinern behält den Block – vorher scheiterte es (null, alter
    // Block bleibt) bei knappem Speicher, und `p = realloc(p, kleiner)`
    // verlor den Zeiger
    if !p.is_null() && neu <= alt && neu > 0 {
        if let Some(h) = prozess::eigener_heap().filter(|h| h.enthaelt(p)) {
            // SAFETY: Vertrag des Aufrufers.
            return unsafe { h.verkleinern(p, neu) };
        }
        return p;
    }
    if !p.is_null()
        && neu > alt
        // SAFETY: Vertrag des Aufrufers.
        && prozess::eigener_heap().is_some_and(|h| h.enthaelt(p) && hat_platz(h, neu - alt) && unsafe { h.vergroessern(p, neu) })
    {
        return p;
    }
    let q = speicher_holen(neu);
    if !q.is_null() && !p.is_null() {
        // SAFETY: beide Blöcke gültig, Länge = Minimum.
        unsafe {
            core::ptr::copy_nonoverlapping(p, q, alt.min(neu));
            speicher_frei(p);
        }
    }
    q
}

static DEBUG_AUSGABE: std::sync::Mutex<Option<fn(&str)>> = std::sync::Mutex::new(None);

/// Ziel des Debug-Boards festlegen (Board: Logger der Firmware; Standard: stderr).
pub fn debug_ausgabe_setzen(f: fn(&str)) {
    *DEBUG_AUSGABE.lock().unwrap_or_else(|e| e.into_inner()) = Some(f);
}

/// Funktion 63.1: Zeichen auf das Debug-Board (Systemlog).
pub fn debug_zeichen(b: u8) {
    use std::sync::Mutex;
    static ZEILE: Mutex<Vec<u8>> = Mutex::new(Vec::new());
    kern_abschnitt(|| {
        let mut z = ZEILE.lock().unwrap_or_else(|e| e.into_inner());
        if b == b'\n' {
            let zeile = String::from_utf8_lossy(&z).into_owned();
            match *DEBUG_AUSGABE.lock().unwrap_or_else(|e| e.into_inner()) {
                Some(f) => f(&zeile),
                None => eprintln!("[debug] {zeile}"),
            }
            z.clear();
        } else if z.len() < 512 {
            z.push(b);
        }
    });
}

static ABLAGE: std::sync::Mutex<Vec<Vec<u8>>> = std::sync::Mutex::new(Vec::new());
/// Grösster Eintrag der Zwischenablage (System-Heap schützen).
const ABLAGE_MAX: usize = 1 << 20;
/// Z19: alle Einträge zusammen höchstens so viel – vorher 32 × 1 MiB, das
/// leerte den System-Heap (die Firmware bricht dann ab); die ältesten gehen.
const ABLAGE_SUMME: usize = 4 << 20;
/// Höchstens so viele Knöpfe je Fenster (Z19: ein Programm, das in jedem
/// Bild neue Knöpfe anlegt, ohne sie zu löschen, füllte den System-Heap).
pub const KNOEPFE_MAX: usize = 4096;

/// Länge des letzten Eintrags der Zwischenablage ohne den 12-Byte-Kopf –
/// ohne ihn zu kopieren (Z24: der Browser prüft vor dem Einfügen, ob der
/// Text in seinen Heap passt).
pub fn ablage_text_laenge() -> Option<usize> {
    pruefe_ende();
    kern_abschnitt(|| ABLAGE.lock().unwrap_or_else(|e| e.into_inner()).last().map(|b| b.len().saturating_sub(12)))
}

/// Kopie von Eintrag `i` (None: fehlt oder kein Platz im System-Heap).
fn ablage_kopie(i: Option<usize>) -> Option<Vec<u8>> {
    kern_abschnitt(|| {
        let a = ABLAGE.lock().unwrap_or_else(|e| e.into_inner());
        let b = match i {
            Some(i) => a.get(i)?,
            None => a.last()?,
        };
        system_belegung_moeglich(b.len()).then(|| b.clone())
    })
}

/// Funktion 54: Zwischenablage. 0 Anzahl, 1 Slot lesen (Kopie im Heap des
/// Programms, Zeiger), 2 schreiben, 3 letzten löschen, 4 Sperre lösen.
/// `daten` für 54.2. Rückgabe wie eax.
pub fn ablage(sub: u32, ecx: u32, daten: &[u8]) -> u32 {
    pruefe_ende();
    match sub {
        0 => kern_abschnitt(|| ABLAGE.lock().unwrap_or_else(|e| e.into_inner()).len() as u32),
        1 => {
            let Some(blob) = ablage_kopie(Some(ecx as usize)) else { return 1 };
            let p = speicher_holen(blob.len().max(1));
            if p.is_null() {
                return 1;
            }
            // SAFETY: frisch belegter Block der Länge blob.len().
            unsafe { core::ptr::copy_nonoverlapping(blob.as_ptr(), p, blob.len()) };
            p as usize as u32
        }
        2 if daten.len() > ABLAGE_MAX => 1,
        2 => kern_abschnitt(|| {
            let mut a = ABLAGE.lock().unwrap_or_else(|e| e.into_inner());
            if a.len() >= 32 {
                a.remove(0);
            }
            while !a.is_empty() && a.iter().map(Vec::len).sum::<usize>() + daten.len() > ABLAGE_SUMME {
                a.remove(0);
            }
            if !system_belegung_moeglich(daten.len()) {
                return 1;
            }
            // Wie der KolibriOS-Kern (core/clipboard.inc, „store size of
            // slot“): das erste Doppelwort ist immer die Grösse – Programme
            // wie PasswordGen/TinyHashView lassen es leer und prüfen es beim
            // Einfügen.
            let mut b = daten.to_vec();
            if b.len() >= 4 {
                let n = b.len() as u32;
                b[..4].copy_from_slice(&n.to_le_bytes());
            }
            a.push(b);
            0
        }),
        3 => kern_abschnitt(|| if ABLAGE.lock().unwrap_or_else(|e| e.into_inner()).pop().is_some() { 0 } else { 1 }),
        4 => 0,
        _ => u32::MAX,
    }
}

/// Text in die Zwischenablage (Kopf: Grösse, Typ 0 = Text, Kodierung 0 = UTF-8
/// wie `KSYS_CLIP_UTF8` in ksys.h; 1 = cp866, 2 = cp1251).
pub fn ablage_text_setzen(t: &str) {
    let mut b = Vec::with_capacity(12 + t.len());
    b.extend_from_slice(&((12 + t.len()) as u32).to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes());
    b.extend_from_slice(t.as_bytes());
    ablage(2, 0, &b);
}

/// Letzter Text der Zwischenablage (UTF-8 oder cp866); None auch, wenn er
/// nicht in den Heap des Programms passt.
pub fn ablage_text() -> Option<String> {
    pruefe_ende();
    let blob = ablage_kopie(None)?;
    if blob.len() < 12 || u32::from_le_bytes([blob[4], blob[5], blob[6], blob[7]]) > 1 {
        return None;
    }
    // Grösse im Kopf; manche KolibriOS-Programme lassen sie 0 (z. B.
    // PasswordGen, nur die Länge beim Aufruf 54.2 stimmt) → gespeicherte Länge
    let n = u32::from_le_bytes([blob[0], blob[1], blob[2], blob[3]]) as usize;
    let n = if (12..=blob.len()).contains(&n) { n } else { blob.len() };
    let k = u32::from_le_bytes([blob[8], blob[9], blob[10], blob[11]]);
    let t = &blob[12..n];
    let t = &t[..t.iter().position(|&c| c == 0).unwrap_or(t.len())];
    // Passt der Text nicht in den Heap des Programms, endete es hier, und
    // `blob` bliebe im System liegen. (Beim Umwandeln wächst er durch
    // Verdoppeln, der alte Block liegt so lange daneben)
    let mal = if k == 1 || k == 2 || core::str::from_utf8(t).is_err() { 7 } else { 1 };
    if !programm_passt_am_stueck(mal * t.len() + 16 * 1024) {
        return None;
    }
    Some(match k {
        1 => t.iter().map(|&c| char::from_u32(crate::schrift::cp866_zu_uni(c)).unwrap_or('?')).collect(),
        2 => t.iter().map(|&c| char::from_u32(crate::schrift::cp1251_zu_uni(c)).unwrap_or('?')).collect(),
        _ => String::from_utf8_lossy(t).into_owned(),
    })
}

/// Textzeile auf das Debug-Board (wie mehrfach Funktion 63.1).
pub fn debug_text(t: &str) {
    for b in t.bytes().chain([10u8]) {
        debug_zeichen(b);
    }
}

/// Funktion −1: Faden beenden.
pub fn ende() -> ! {
    prozess::beende_selbst(Ende::Normal)
}

// ------------------------------------------------- Plattform-Seite (Eingabe, Bild)

/// Eingaben der Plattform (Touch-Treiber, Autopilot) in den Kern.
pub mod eingabe {
    use super::*;

    /// Zeiger auf (x, y) in logischen Bildschirmkoordinaten, `tasten`-Bits.
    pub fn maus(x: i32, y: i32, tasten: u32) {
        kern_abschnitt(|| fenster::mit_welt(|w| w.maus(x, y, tasten)));
    }

    /// Rollen (Wischen) um dx, dy Schritte.
    pub fn scroll(dx: i32, dy: i32) {
        kern_abschnitt(|| fenster::mit_welt(|w| w.scroll(dx, dy)));
    }

    /// Wischen um (dx, dy) Bildpunkte; `neu` = der Finger beginnt eben.
    pub fn scroll_px(dx: i32, dy: i32, neu: bool) {
        kern_abschnitt(|| fenster::mit_welt(|w| w.scroll_px(dx, dy, neu)));
    }

    /// H6: Ein Finger setzt bei (x, y) auf: Liegt dort ein Inhalt, den der
    /// Kern rollen kann ([`crate::rollflaeche`]), macht der sich bereit.
    pub fn roll_fassen(x: i32, y: i32, t: u64) -> crate::rollflaeche::Griff {
        kern_abschnitt(|| fenster::mit_welt(|w| w.rolle_fassen(x, y, t, true)))
    }

    /// Der Finger ist seit dem Aufsetzen um `weg` Punkte nach oben gewischt,
    /// jetzt bei `p`; `neu` = eben beginnt das Wischen. false: Hier rollt das
    /// Programm selbst ([`scroll_px`]).
    pub fn roll_ziehen(p: (i32, i32), weg: (i32, i32), neu: bool, weich: bool, t: u64) -> crate::schau::Zug {
        kern_abschnitt(|| fenster::mit_welt(|w| w.rolle_ziehen(p, weg, neu, weich, t)))
    }

    /// Losgelassen mit dem Tempo `v` (Punkte je ms).
    pub fn roll_los(v: (f32, f32), t: u64) {
        kern_abschnitt(|| fenster::mit_welt(|w| w.rolle_los(v, t)));
    }

    /// Vor jedem Bild: Schwung und Feder weiterführen. `wischt`: Ein Finger
    /// liegt noch auf und wischt oder kann es noch.
    pub fn roll_takt(t: u64, wischt: bool) {
        kern_abschnitt(|| fenster::mit_welt(|w| w.rolle_takt(t, wischt)));
    }

    /// Ein Finger setzt bei (x, y) auf: Wandern dort Seiten
    /// ([`crate::blaettern`]), hält er sie an.
    pub fn blatt_fassen(x: i32, y: i32) -> bool {
        kern_abschnitt(|| {
            // (für die Seite daneben ist gleich Platz, nicht erst, wenn ihr
            // Programm drankommt: Ein schneller Wisch ist dann schon vorbei)
            while crate::blaettern::steht_an() && (crate::ablegen::reihe_frei() && crate::ablegen::bereite_weg() || crate::glas::merkbild_weg()) {}
            fenster::mit_welt(|w| w.blatt_fassen(x, y))
        })
    }

    /// Der Finger setzte bei `p` auf und ist seither um `weg` Punkte nach
    /// rechts gezogen. false: Dort lässt sich nichts blättern.
    pub fn blatt_ziehen(p: (i32, i32), weg: i32, t: u64) -> bool {
        kern_abschnitt(|| fenster::mit_welt(|w| w.blatt_ziehen(p, weg, t)))
    }

    /// Dasselbe vom linken Rand (Z100). false: Es bleibt bei der Blase.
    pub fn blatt_zurueck(weg: i32, t: u64) -> bool {
        kern_abschnitt(|| fenster::mit_welt(|w| w.blatt_zurueck(weg, t)))
    }

    /// Losgelassen mit dem Tempo `v` nach rechts (Punkte je ms).
    pub fn blatt_los(v: f32, t: u64) {
        kern_abschnitt(|| fenster::mit_welt(|w| w.blatt_los(v, t)));
    }

    /// Vor jedem Bild; `zieht`: Der Finger schiebt noch.
    pub fn blatt_takt(t: u64, zieht: bool) {
        kern_abschnitt(|| fenster::mit_welt(|w| w.blatt_takt(t, zieht)));
    }

    /// Hat der letzte Druck einen Knopf getroffen?
    pub fn knopf_gedrueckt() -> bool {
        kern_abschnitt(|| fenster::mit_welt(|w| w.druck.is_some()))
    }

    /// Z81: Rollt der Inhalt des aktiven Fensters nach einem Wisch bei (x, y)
    /// aus? Hat es Sichten gemeldet, nur dort: Neben der langen Seitenleiste
    /// der Einstellungen lief nach einem Wisch über eine kurze Seite sonst
    /// unsichtbar ein Schwung und schluckte eine Sekunde lang jeden Tipp.
    pub fn rollt_aus(x: i32, y: i32) -> bool {
        kern_abschnitt(|| fenster::mit_welt(|w| w.rollt_bei(x, y)))
    }

    /// Z81: Liegt (x, y) im aktiven Fenster auf dem Inhalt, der rollt? (Ein
    /// Finger hält ihn dort an; anderswo ist es ein gewöhnlicher Tipp, auch auf
    /// dem Kreuz und in der Werkzeugleiste desselben Fensters, und auf einer
    /// Seite, die sich gar nicht bewegt.)
    pub fn im_aktiven(x: i32, y: i32) -> bool {
        kern_abschnitt(|| fenster::mit_welt(|w| w.aktiv().is_some_and(|s| w.fenster_bei(x, y) == Some(s)) && w.kopf_bei(x, y).is_none() && !w.zeichenflaeche_bei(x, y) && w.rollt_bei(x, y) && !w.fest_bei(x, y) && !w.rollt_ins_leere()))
    }

    /// Was ein Tipp bei (x, y) jetzt träfe.
    pub fn tippziel(x: i32, y: i32) -> fenster::Tippziel {
        kern_abschnitt(|| fenster::mit_welt(|w| w.tippziel(x, y)))
    }

    /// Touchpad-Modus ein/aus (Einstellungen).
    pub fn touchpad_setzen(an: bool) {
        kern_abschnitt(|| {
            fenster::mit_welt(|w| {
                if w.touchpad != an {
                    w.touchpad = an;
                    let r = w.zeiger_rechteck();
                    w.markiere(r);
                }
            })
        });
    }

    /// Finger auf dem Bildschirm (Bit 31) mit Lage x << 16 | y. Die Gesten
    /// melden ein Tippen erst beim Loslassen als Klick; wer schon beim
    /// Aufsetzen reagieren will (Bildschirmtastatur: gedrückte Taste), liest
    /// hier mit. 32 Bit: RISC-V-32 hat keine 64-Bit-Atomics.
    static BERUEHRUNG: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

    /// Lage des Fingers (logische Bildschirmkoordinaten) oder `None`.
    pub fn beruehrung_setzen(p: Option<(i32, i32)>) {
        let v = p.map_or(0, |(x, y)| 1 << 31 | (x.clamp(0, 0x7FFF) as u32) << 16 | y.clamp(0, 0xFFFF) as u32);
        BERUEHRUNG.store(v, core::sync::atomic::Ordering::Relaxed);
    }

    /// Z81: Knopf unter dem Finger hervorheben (`None` = kein Finger, oder er
    /// wischt). Bei jedem Abtasten rufen.
    pub fn leuchten(p: Option<(i32, i32)>) {
        kern_abschnitt(|| fenster::mit_welt(|w| w.leuchten_setzen(p, crate::zeit::nanos())));
    }

    /// Der Finger liegt noch, tippt aber nicht mehr.
    pub fn leuchten_aus() {
        kern_abschnitt(|| fenster::mit_welt(|w| w.leuchten_aus()));
    }

    /// Z100: Lässt sich vom Rand her zurückgehen? Blase zeigen; zurückgehen.
    pub fn zurueck_da() -> bool {
        kern_abschnitt(|| fenster::mit_welt(|w| w.zurueck_da()))
    }
    pub fn zurueck_zeigen(p: Option<(i32, i32)>) {
        kern_abschnitt(|| fenster::mit_welt(|w| w.zurueck_zeigen(p)));
    }
    pub fn zurueck() {
        kern_abschnitt(|| fenster::mit_welt(|w| w.zurueck()));
    }

    /// Liegt gerade ein Finger auf? Lage in Bildschirmkoordinaten.
    pub fn beruehrung() -> Option<(i32, i32)> {
        let v = BERUEHRUNG.load(core::sync::atomic::Ordering::Relaxed);
        (v & 1 << 31 != 0).then_some(((v >> 16 & 0x7FFF) as i32, (v & 0xFFFF) as i32))
    }

    /// Ist der Touchpad-Modus an?
    pub fn touchpad() -> bool {
        kern_abschnitt(|| fenster::mit_welt(|w| w.touchpad))
    }

    /// Aktuelle Zeigerposition (Bildschirm).
    pub fn zeiger() -> (i32, i32) {
        kern_abschnitt(|| fenster::mit_welt(|w| (w.maus.x, w.maus.y)))
    }

    /// Fenster unter (x, y) am Kopf: Slot (Titelleiste ziehen).
    pub fn kopf_bei(x: i32, y: i32) -> Option<usize> {
        kern_abschnitt(|| fenster::mit_welt(|w| w.kopf_bei(x, y)))
    }

    /// Liegt (x, y) in einer Zeichenfläche (`zeichenflaeche_setzen`)?
    pub fn zeichenflaeche_bei(x: i32, y: i32) -> bool {
        kern_abschnitt(|| fenster::mit_welt(|w| w.zeichenflaeche_bei(x, y)))
    }

    /// Wartet der Druck auf das Eingabefeld bei (x, y) noch auf sein Programm?
    pub fn druck_wartet(x: i32, y: i32) -> bool {
        kern_abschnitt(|| fenster::mit_welt(|w| w.druck_wartet(x, y)))
    }

    /// Z129: Fenster bei (x, y), das die Finger selbst nimmt
    /// ([`super::finger_selbst`]), und Finger dorthin melden.
    pub fn finger_fenster(x: i32, y: i32) -> Option<usize> {
        kern_abschnitt(|| fenster::mit_welt(|w| w.finger_fenster(x, y)))
    }
    pub fn finger(slot: usize, nr: usize, was: fenster::FingerArt, (x, y): (i32, i32)) {
        kern_abschnitt(|| fenster::mit_welt(|w| w.finger(slot, nr, was, x, y)));
    }

    /// Zeichnet die Bildschirmtastatur gerade um und hat den Buchstaben davor
    /// noch nicht geschrieben?
    pub fn tastatur_offen() -> bool {
        kern_abschnitt(|| fenster::mit_welt(|w| w.slots.iter().flatten().any(|f| f.finger_offen && f.name == "@tastatur")))
    }

    /// Fenster nach vorne holen und aktivieren (Titelleiste berührt).
    pub fn aktivieren(slot: usize) {
        kern_abschnitt(|| fenster::mit_welt(|w| w.aktivieren(slot)));
    }

    /// Ein Finger setzt auf (bevor ihn eine Geste deutet).
    pub fn aufgesetzt(x: i32, y: i32) {
        kern_abschnitt(|| fenster::mit_welt(|w| w.aufgesetzt(x, y)));
    }

    /// Der Finger liegt auf der Titelleiste des Fensters.
    pub fn greifen(slot: usize) {
        kern_abschnitt(|| fenster::mit_welt(|w| w.greifen(slot)));
    }

    /// Fenster verschieben (Titelleiste ziehen).
    pub fn verschieben(slot: usize, dx: i32, dy: i32) {
        kern_abschnitt(|| fenster::mit_welt(|w| w.verschieben(slot, dx, dy)));
    }

    /// Titelleiste losgelassen.
    pub fn verschieben_ende() {
        kern_abschnitt(|| fenster::mit_welt(|w| w.verschieben_ende()));
    }

    /// Maximieren/wiederherstellen (Doppeltipp auf die Titelleiste).
    pub fn maximieren(slot: usize) {
        kern_abschnitt(|| fenster::mit_welt(|w| w.maximieren_umschalten(slot)));
    }

    /// Zoom-Geste (Faktor in Tausendstel) an das aktive Fenster.
    pub fn zoom(faktor_tausendstel: u32, mx: i32, my: i32) {
        kern_abschnitt(|| fenster::mit_welt(|w| w.zoom(faktor_tausendstel, mx, my)));
    }

    /// Taste (Rückgabewert-Format von Funktion 2).
    /// Platz in der Tastenschlange des aktiven Fensters.
    pub fn tasten_frei() -> usize {
        kern_abschnitt(|| fenster::mit_welt(|w| w.tasten_frei()))
    }

    /// Z129: Hat das aktive Fenster alle Tasten abgeholt?
    pub fn tasten_geholt() -> bool {
        kern_abschnitt(|| fenster::mit_welt(|w| w.aktiv().and_then(|s| w.slots[s].as_ref()).is_none_or(|f| f.tasten.is_empty())))
    }

    pub fn taste(code: u32) {
        kern_abschnitt(|| fenster::mit_welt(|w| w.taste(code)));
    }
}

/// Bildschirm zusammensetzen; liefert false, wenn sich nichts geändert hat
/// und `immer` nicht gesetzt ist.
pub fn komponieren(ziel: &mut Puffer, immer: bool) -> bool {
    let mut direkt = false;
    let ergebnis = kern_abschnitt(|| {
        fenster::mit_welt(|w| {
            w.leuchten_takt(crate::zeit::nanos());
            w.einblenden_takt(crate::zeit::nanos());
            w.abgang_takt(crate::zeit::nanos());
            if w.direkt_redraw_aktiv {
                direkt = true;
                return false;
            }
            if w.schmutz.is_empty() && !immer {
                return false;
            }
            if !w.passt(ziel) {
                *ziel = Puffer::fuer_display(w.w as usize, w.h as usize, 0);
            }
            w.komponieren(ziel);
            w.schmutz_holen();
            true
        })
    });
    if direkt { debug_text("Buffered composition requested in direct mode"); }
    ergebnis
}

/// Compose a snapshot without consuming the display's pending dirty regions.
/// Returns false if the supplied buffer does not match the screen.
pub fn foto_in(ziel: &mut Puffer) -> bool {
    match direkt_aufnahme() {
        Ok(Some(aufnahme)) => {
            if ziel.w != aufnahme.breite || ziel.h != aufnahme.hoehe
                || ziel.w.checked_mul(ziel.h) != Some(ziel.px.len())
            {
                return false;
            }
            aufnahme.kopiere(&mut ziel.px, 0, ziel.h);
            return true;
        }
        Ok(None) => {}
        Err(e) => {
            debug_text(&format!("Direct screenshot failed: {e}"));
            return false;
        }
    }
    let mut modus_gewechselt = false;
    let ergebnis = kern_abschnitt(|| {
        fenster::mit_welt(|w| {
            if w.direkt_redraw_aktiv {
                modus_gewechselt = true;
                return false;
            }
            if ziel.w != w.w as usize || ziel.h != w.h as usize {
                return false;
            }
            w.komponieren(ziel);
            true
        })
    });
    if modus_gewechselt { return foto_in(ziel); }
    ergebnis
}

/// Compose one consistent snapshot into preallocated screen-width strips.
/// Strip sizes are logical; direct scanout is copied in device pixels.
/// Pending dirty regions are left untouched.
pub fn foto_streifen(streifen: &mut [Puffer]) -> bool {
    match direkt_aufnahme() {
        Ok(Some(aufnahme)) => {
            let mut y = 0usize;
            for bild in streifen.iter() {
                if bild.gw() != aufnahme.breite || bild.h == 0
                    || bild.mass.anzahl(bild.w, bild.h) != Some(bild.px.len())
                {
                    return false;
                }
                let Some(neu) = y.checked_add(bild.gh()) else { return false };
                y = neu;
            }
            if y != aufnahme.hoehe { return false; }
            y = 0;
            for bild in streifen {
                let hoehe = bild.gh();
                aufnahme.kopiere(&mut bild.px, y, hoehe);
                y += hoehe;
            }
            return true;
        }
        Ok(None) => {}
        Err(e) => {
            debug_text(&format!("Direct screenshot failed: {e}"));
            return false;
        }
    }
    let mut modus_gewechselt = false;
    let ergebnis = kern_abschnitt(|| {
        fenster::mit_welt(|w| {
            if w.direkt_redraw_aktiv {
                modus_gewechselt = true;
                return false;
            }
            let mut hoehe = 0usize;
            for bild in streifen.iter() {
                if bild.w != w.w as usize || bild.h == 0
                    || bild.mass.anzahl(bild.w, bild.h) != Some(bild.px.len())
                {
                    return false;
                }
                let Some(neu) = hoehe.checked_add(bild.h) else { return false };
                hoehe = neu;
            }
            if hoehe != w.h as usize {
                return false;
            }
            let mut y = 0;
            for bild in &mut *streifen {
                w.komponieren_streifen(bild, y);
                y += bild.h;
            }
            true
        })
    });
    if modus_gewechselt { return foto_streifen(streifen); }
    ergebnis
}

/// Compose one consistent snapshot through a reusable strip. The callback
/// runs under the world lock in buffered mode and must not call kernel
/// functions or block in that mode. Direct mode uses a pinned frame instead.
/// Strip sizes and `erwartete_hoehe` are logical, with scaled pixel storage.
pub fn foto_streifen_mit<E>(
    streifen: &mut Puffer,
    erwartete_hoehe: usize,
    mut ausgabe: impl FnMut(&Puffer) -> Result<(), E>,
) -> Result<bool, E> {
    match direkt_aufnahme() {
        Ok(Some(aufnahme)) => {
            if streifen.gw() != aufnahme.breite
                || streifen.mass.anzahl(streifen.w, erwartete_hoehe) != Some(aufnahme.breite * aufnahme.hoehe)
                || streifen.h == 0 || streifen.h > erwartete_hoehe
                || streifen.mass.anzahl(streifen.w, streifen.h) != Some(streifen.px.len())
            {
                return Ok(false);
            }
            let hoehe = streifen.h;
            for y in (0..erwartete_hoehe).step_by(hoehe) {
                streifen.h = hoehe.min(erwartete_hoehe - y);
                let start_y = streifen.mass.kante(y as i32) as usize;
                let zeilen = streifen.gh();
                aufnahme.kopiere(&mut streifen.px, start_y, zeilen);
                let result = ausgabe(streifen);
                streifen.h = hoehe;
                result?;
            }
            return Ok(true);
        }
        Ok(None) => {}
        Err(e) => {
            debug_text(&format!("Direct screenshot failed: {e}"));
            return Ok(false);
        }
    }
    let mut modus_gewechselt = false;
    let ergebnis = kern_abschnitt(|| {
        fenster::mit_welt(|w| {
            if w.direkt_redraw_aktiv {
                modus_gewechselt = true;
                return Ok(false);
            }
            if streifen.w != w.w as usize || erwartete_hoehe != w.h as usize
                || streifen.h == 0 || streifen.h > w.h as usize
                || streifen.mass.anzahl(streifen.w, streifen.h) != Some(streifen.px.len())
            {
                return Ok(false);
            }
            let hoehe = streifen.h;
            for y in (0..w.h as usize).step_by(hoehe) {
                streifen.h = hoehe.min(w.h as usize - y);
                w.komponieren_streifen(streifen, y);
                let result = ausgabe(streifen);
                streifen.h = hoehe;
                result?;
            }
            Ok(true)
        })
    });
    if modus_gewechselt { debug_text("Screenshot interrupted by switch to direct mode"); }
    ergebnis
}

/// Gibt ein vollständiges Bild in Streifen aus, ohne einen Vollbildpuffer
/// anzulegen. `ausgabe` läuft unter der Welt-Sperre und darf keine
/// Kernel-Funktionen aufrufen. Bei einem Ausgabefehler bleiben Änderungen
/// für einen erneuten Versuch vorgemerkt.
pub fn einzelbild_ausgeben<E>(
    streifen: &mut Puffer,
    flip: bool,
    mut ausgabe: impl FnMut(usize, &Puffer, &mut [u16]) -> Result<(), E>,
    flush: impl FnOnce(&mut [u16]) -> Result<(), E>,
) -> Result<bool, E> {
    kern_abschnitt(|| fenster::mit_welt(|w| {
        assert_eq!(streifen.w, w.w as usize, "Streifenbreite");
        assert!(streifen.h > 0 && streifen.h <= w.h as usize, "Streifenhöhe");
        let einzel = w.einzelbild.as_mut().expect("single framebuffer not registered");
        if einzel.ziel.flip != flip {
            einzel.ziel.flip = flip;
            w.alles();
        }
        let einzel = w.einzelbild.as_ref().expect("single framebuffer not registered");
        let (ziel, geaendert) = (einzel.ziel, einzel.geaendert);
        if (w.schmutz.is_empty() && !geaendert) || !w.in_arbeit(crate::zeit::nanos()).is_empty() {
            return Ok(false);
        }
        // SAFETY: the target guard keeps it allocated, and the world lock
        // excludes app drawing and every other registered CPU framebuffer user.
        let pixel = unsafe { core::slice::from_raw_parts_mut(ziel.ptr.as_ptr(), ziel.len) };
        if !w.schmutz.is_empty() {
            let hoehe = streifen.h;
            for y in (0..w.h as usize).step_by(hoehe) {
                streifen.h = hoehe.min(w.h as usize - y);
                w.komponieren_streifen(streifen, y);
                let result = ausgabe(y, streifen, pixel);
                streifen.h = hoehe;
                result?;
            }
        }
        flush(pixel)?;
        w.schmutz.clear();
        w.einzelbild.as_mut().expect("single framebuffer not registered").geaendert = false;
        Ok(true)
    }))
}

/// With `grundiert`, the destination must contain the last complete frame.
/// Only strips intersecting dirty rectangles are then recomposed.
pub fn streifen_ausgeben<E>(
    streifen: &mut Puffer,
    grundiert: bool,
    mut ausgabe: impl FnMut(usize, &Puffer) -> Result<(), E>,
) -> Result<bool, E> {
    kern_abschnitt(|| {
        fenster::mit_welt(|w| {
            assert_eq!(streifen.w, w.w as usize, "Streifenbreite");
            assert!(streifen.h > 0 && streifen.h <= w.h as usize, "Streifenhöhe");
            w.leuchten_takt(crate::zeit::nanos());
            w.einblenden_takt(crate::zeit::nanos());
            w.abgang_takt(crate::zeit::nanos());
            if w.schmutz.is_empty() || !w.in_arbeit(crate::zeit::nanos()).is_empty() {
                return Ok(false);
            }
            let hoehe = streifen.h;
            let mut gezeichnet = false;
            for y in (0..w.h as usize).step_by(hoehe) {
                if grundiert && !w.schmutz.iter().any(|r| {
                    !r.leer() && r.x0 < w.w && r.x1 > 0
                        && r.y0 < (y + hoehe).min(w.h as usize) as i32 && r.y1 > y as i32
                }) {
                    continue;
                }
                streifen.h = hoehe.min(w.h as usize - y);
                w.komponieren_streifen(streifen, y);
                let ergebnis = ausgabe(y, streifen);
                streifen.h = hoehe;
                ergebnis?;
                gezeichnet = true;
            }
            w.schmutz.clear();
            Ok(gezeichnet)
        })
    })
}

/// Read one strip for remote control. A scanout source takes precedence; on
/// buffered displays, compose only the requested strip under the world lock.
pub fn fern_streifen(ziel: &mut Puffer, y: usize, hoehe: usize, gesehen: Option<u32>) -> Result<Option<u32>, String> {
    if crate::ablegen::eilig() {
        return Ok(None);
    }
    if let Some(quelle) = FERN_SCANOUT.get() {
        return kern_abschnitt(|| quelle.streifen(ziel, y, hoehe, gesehen));
    }
    let (direkt, stand) = kern_abschnitt(|| fenster::mit_welt(|w| (w.direkt_redraw_aktiv, w.aenderungen)));
    if direkt {
        let aufnahme = direkt_aufnahme()?.ok_or_else(|| "direct screen mode changed during capture".to_string())?;
        if ziel.w != aufnahme.breite || hoehe != aufnahme.hoehe {
            return Err("screen dimensions changed".to_string());
        }
        let revision = aufnahme.bild.revision();
        if revision.is_some() && gesehen == revision { return Ok(None); }
        panel_streifen(aufnahme.bild.pixel(), aufnahme.bild.flip(), ziel, y, hoehe).map_err(str::to_string)?;
        return Ok(Some(revision.unwrap_or(stand)));
    }
    kern_abschnitt(|| fenster::mit_welt(|w| {
        if w.direkt_redraw_aktiv {
            return Err("screen mode changed during capture".to_string());
        }
        if ziel.w != w.w as usize || hoehe != w.h as usize || ziel.h == 0
            || y.checked_add(ziel.h).is_none_or(|ende| ende > hoehe)
            || ziel.w.checked_mul(ziel.h).is_none_or(|n| n > ziel.px.len())
        {
            return Err("invalid screen strip dimensions".to_string());
        }
        if gesehen == Some(w.aenderungen) || w.zeichnet_gerade(crate::zeit::nanos()) {
            return Ok(None);
        }
        Ok(w.komponieren_wenn_frei(ziel, y as i32).then_some(w.aenderungen))
    }))
}

/// Z75: Streifen des Bildschirms ab Zeile `y` in den Puffer `ziel` eines
/// Programms mitlesen (Fernbedienung, Bildschirmfoto), ohne der Anzeige ihre
/// geänderten Bereiche wegzunehmen. In Streifen, weil ein ganzes Bild in der
/// Auflösung des Displays bis 1,8 MB braucht. `gesehen` ist der Stand vom
/// letzten Mal; liefert den neuen oder None, wenn sich nichts geändert hat,
/// ein Fenster gerade halb gezeichnet ist (gleich noch einmal fragen) oder
/// `ziel` nicht passt ([`Welt::komponieren_ab`]).
pub fn mitlesen_streifen(ziel: &mut Puffer, y: i32, gesehen: Option<u32>) -> Option<u32> {
    if crate::ablegen::eilig() {
        return None;
    }
    kern_abschnitt(|| {
        fenster::mit_welt(|w| {
            if gesehen == Some(w.aenderungen) || w.zeichnet_gerade(crate::zeit::nanos()) {
                return None;
            }
            w.komponieren_wenn_frei(ziel, y).then_some(w.aenderungen)
        })
    })
}

/// Kompatibler Vollbild-Readback für native EApps.
pub fn mitlesen(ziel: &mut Puffer, gesehen: Option<u32>) -> Option<u32> {
    kern_abschnitt(|| {
        fenster::mit_welt(|w| {
            if gesehen == Some(w.aenderungen)
                || ziel.w != w.w as usize
                || ziel.h != w.h as usize
                || w.zeichnet_gerade(crate::zeit::nanos())
            {
                return None;
            }
            w.komponieren(ziel);
            Some(w.aenderungen)
        })
    })
}

/// Zusammenzusetzende Rechtecke eines Bildes (aktuelle und die des vorigen
/// Bildes, siehe [`Schirm`]): Rechtecke, die in einem anderen liegen,
/// entfallen (beim Scrollen kommt dasselbe Feld aus beiden Bildern); ist
/// ihre Hülle nicht grösser als ihre Summe (überlappend, aneinander), wird
/// die Hülle zusammengesetzt, sonst jedes einzeln (O1: vorher der ganze Bildschirm, sobald die doppelt
/// gezählten Flächen den halben Bildschirm überstiegen – beim Scrollen im
/// Browser 230 400 statt ~165 000 Bildpunkte je Bild).
pub fn rechtecke_zusammenfassen(rects: Vec<Clip>) -> Vec<Clip> {
    let enthalten = |a: &Clip, b: &Clip| a.x0 >= b.x0 && a.y0 >= b.y0 && a.x1 <= b.x1 && a.y1 <= b.y1;
    let mut aus: Vec<Clip> = Vec::with_capacity(rects.len());
    for (i, r) in rects.iter().enumerate() {
        if r.leer() {
            continue;
        }
        // in einem anderen enthalten (bei gleichen nur das erste behalten)
        let weg = rects.iter().enumerate().any(|(j, o)| j != i && !o.leer() && enthalten(r, o) && (!enthalten(o, r) || j < i));
        if !weg {
            aus.push(*r);
        }
    }
    let Some(huelle) = aus.iter().copied().reduce(|a, b| a.vereinigung(b)) else {
        return aus;
    };
    let summe: i64 = aus.iter().map(|r| r.flaeche()).sum();
    if summe >= huelle.flaeche() { vec![huelle] } else { aus }
}

/// Doppelpuffer für die Anzeige mit Dirty-Rects: setzt nur geänderte
/// Bereiche zusammen. Weil zwei Puffer abwechseln, bekommt jeder Puffer auch
/// die Änderungen des vorigen Bildes nachgetragen.
pub struct Schirm {
    pub puffer: [Puffer; 2],
    vorige: Vec<Clip>,
    naechster: usize,
    /// Zusammengesetzte Fläche im letzten Aufruf (Messung).
    pub letzte_flaeche: i64,
    /// Bereiche, die der letzte Aufruf zusammengesetzt hat – das neue Bild
    /// unterscheidet sich vom vorigen nur darin (O1).
    pub letzte_bereiche: Vec<Clip>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SchirmFehler {
    SpeicherVoll,
}

impl Default for Schirm {
    fn default() -> Schirm {
        Schirm {
            puffer: [Puffer::neu(1, 1, 0), Puffer::neu(1, 1, 0)],
            vorige: Vec::new(),
            naechster: 0,
            letzte_flaeche: 0,
            letzte_bereiche: Vec::new(),
        }
    }
}

impl Schirm {
    /// Nächsten Puffer aktualisieren; None bedeutet, dass sich nichts geändert hat.
    pub fn aktualisieren(&mut self) -> Result<Option<usize>, SchirmFehler> {
        kern_abschnitt(|| {
            fenster::mit_welt(|w| {
                w.leuchten_takt(crate::zeit::nanos());
                w.einblenden_takt(crate::zeit::nanos());
                w.abgang_takt(crate::zeit::nanos());
                // Z115: Der Vorhang zeigt, was schon auf dem Bildschirm steht.
                // Dahinter unsichtbar weiterzumischen nahm den Fenstern, auf
                // die er wartet, Speicherzugriffe und die Sperre weg. Geht er
                // auf, ist ohnehin alles neu.
                if w.vorhang_wartet() && self.puffer.iter().all(|p| w.passt(p)) {
                    w.fertiges_genommen(crate::zeit::nanos(), &[]);
                    return Ok(None);
                }
                let i = self.naechster;
                let ganz = Clip { x0: 0, y0: 0, x1: w.w, y1: w.h };
                let neuer_puffer = if !w.passt(&self.puffer[i]) {
                    let grenze = crate::grafik::fenster_grenze(true, prozess::system_frei(), prozess::system_frei_gesamt());
                    Some(Puffer::versuche(w.w as usize, w.h as usize, 0, grenze).ok_or(SchirmFehler::SpeicherVoll)?)
                } else {
                    None
                };
                let mut rects = w.schmutz_holen();
                if let Some(puffer) = neuer_puffer {
                    self.puffer[i] = puffer;
                    rects = vec![ganz];
                    self.vorige = vec![ganz];
                }
                // Q2.2: Bereiche über Fenstern, deren Programm gerade neu
                // zeichnet, erst nach dessen Ende übernehmen (bleiben gemerkt)
                // (auch die des vorigen Bildes, die in diesen Puffer noch
                // nachgetragen würden)
                let jetzt = crate::zeit::nanos();
                let arbeit = w.in_arbeit_slots(jetzt);
                w.fertiges_genommen(jetzt, &arbeit);
                let arbeit: Vec<Clip> = arbeit.iter().map(|&s| w.fenster_rechteck(s)).collect();
                let mut gehalten = Vec::new();
                if !arbeit.is_empty() {
                    for liste in [&mut rects, &mut self.vorige] {
                        liste.retain(|r| {
                            let halten = arbeit.iter().any(|a| !a.schnitt(*r).leer());
                            if halten {
                                gehalten.push(*r);
                            }
                            !halten
                        });
                    }
                }
                for r in &gehalten {
                    w.markiere(*r);
                }
                if rects.is_empty() && self.vorige.is_empty() {
                    return Ok(None);
                }
                // Gehaltene Bereiche zeigen weiter, was jetzt zu sehen ist:
                // aus dem angezeigten Puffer (1 - i) übernehmen. Puffer i
                // hätte dort den Stand von vor zwei Bildern (Review Q2:
                // Taste sprang kurz in den alten Zustand zurück).
                kopiere_bereiche(&mut self.puffer, 1 - i, &gehalten);
                let mut alle = rects.clone();
                alle.extend_from_slice(&self.vorige);
                let alle = rechtecke_zusammenfassen(alle);
                self.letzte_flaeche = alle.iter().map(|r| r.flaeche()).sum();
                for r in &alle {
                    w.komponieren_bereich(&mut self.puffer[i], *r);
                }
                self.letzte_bereiche = alle;
                self.vorige = rects;
                self.naechster = 1 - i;
                Ok(Some(i))
            })
        })
    }
}

/// Bereiche aus Puffer `von` in den anderen kopieren (gleiche Grösse nötig;
/// sonst hat der andere ohnehin alles neu bekommen).
fn kopiere_bereiche(puffer: &mut [Puffer; 2], von: usize, bereiche: &[Clip]) {
    let [a, b] = puffer;
    let (q, z) = if von == 0 { (&*a, b) } else { (&*b, a) };
    if (q.w, q.h, q.mass) != (z.w, z.h, z.mass) {
        return;
    }
    let (w, h) = (q.gw() as i32, q.gh() as i32);
    for r in bereiche.iter().map(|&r| q.mass.clip(r)) {
        let (x0, x1) = (r.x0.clamp(0, w) as usize, r.x1.clamp(0, w) as usize);
        let (y0, y1) = (r.y0.clamp(0, h) as usize, r.y1.clamp(0, h) as usize);
        if x0 >= x1 {
            continue;
        }
        for y in y0..y1 {
            let s = y * w as usize;
            z.px[s + x0..s + x1].copy_from_slice(&q.px[s + x0..s + x1]);
        }
    }
}

/// Bildschirmfoto als 0x00RRGGBB-Pixel (Tests, `bildschirmfoto.py`): jeder
/// Punkt des Displays, wie er gezeichnet wurde.
pub fn foto() -> (usize, usize, Vec<u32>) {
    match direkt_aufnahme() {
        Ok(Some(aufnahme)) => {
            let mut px = Vec::with_capacity(aufnahme.breite * aufnahme.hoehe);
            let pixel = aufnahme.bild.pixel();
            let flip = aufnahme.bild.flip();
            for y in 0..aufnahme.hoehe {
                for x in 0..aufnahme.breite {
                    let i = if flip {
                        x * aufnahme.hoehe + aufnahme.hoehe - 1 - y
                    } else {
                        (aufnahme.breite - 1 - x) * aufnahme.hoehe + y
                    };
                    px.push(crate::grafik::von565(pixel[i]));
                }
            }
            return (aufnahme.breite, aufnahme.hoehe, px);
        }
        Ok(None) => {}
        Err(e) => {
            debug_text(&format!("Direct screenshot failed: {e}"));
            return (0, 0, Vec::new());
        }
    }
    let mut p = Puffer::neu(1, 1, 0);
    if !komponieren(&mut p, true) { return foto(); }
    let px = p.px.iter().map(|&c| crate::grafik::von565(c)).collect();
    (p.gw(), p.gh(), px)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Z3: Kopf ohne Grösse (0) wie von PasswordGen – vorher Absturz beim
    /// Lesen („slice index starts at 12 but ends at 0“).
    #[test]
    fn ablage_ohne_groesse_im_kopf() {
        let mut b = vec![0u8; 12];
        b[4] = 0; // Text
        b[8] = 1; // cp866
        b.extend_from_slice(b"Ab3!");
        ablage(2, b.len() as u32, &b);
        assert_eq!(ablage_text().as_deref(), Some("Ab3!"));
        // der Kern trägt die Grösse ein (wie KolibriOS)
        let kopf = ABLAGE.lock().unwrap().last().map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        assert_eq!(kopf, Some(16));
        // zu grosse Angabe: gespeicherte Länge
        b[0] = 200;
        ablage(2, b.len() as u32, &b);
        assert_eq!(ablage_text().as_deref(), Some("Ab3!"));
        ablage_text_setzen("Grüezi");
        assert_eq!(ablage_text().as_deref(), Some("Grüezi"));
    }
}
