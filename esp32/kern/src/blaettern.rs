//! Blättern am Finger: Eine Seite wandert mit ihm zur Seite, die nächste kommt
//! daneben nach.
//!
//! Vorher blätterten Kalender, PDF und Bilder erst nach dem Loslassen: Der
//! Finger zog (am Gerät bis zu 41 Bilder lang), und nichts bewegte sich.
//! Jetzt meldet ein Programm beim Zeichnen nur, welcher Teil seines Fensters
//! sich blättern lässt und ob es davor und danach noch etwas gibt
//! ([`anmelden`]). Zieht ein Finger ihn zur Seite, verschiebt ihn der
//! Compositor mit der Bildrate des Displays, und das Programm bekommt den
//! Auftrag, die Nachbarseite zu zeichnen ([`auftrag`]) – ganz gewöhnlich, mit
//! 12.1 bis 12.2.
//!
//! * Die beiden Bilder sind dieselben wie bei jedem Übergang: das alte
//!   ([`crate::abgang`]) und das des Fensters. Sie liegen nebeneinander, nie
//!   übereinander.
//! * Das Glas des Fensters bleibt stehen, nur was darauf liegt, wandert:
//!   [`Inhalt`] merkt sich je Punkt, ob dort mehr ist als Grund. Eine Naht
//!   zwischen den Seiten gibt es so nicht, und solange eine fehlt, liegt dort
//!   der ruhige Grund. Das Programm sucht ihn, während der Finger aufliegt
//!   ([`merken`]); vorher blättert nichts.
//! * Glas zu rechnen ist teuer (am Waveshare für ein ganzes Bild 140 ms).
//!   Darum kommt jede Kachel fertig aus einem der Bilder, wie beim Rollen:
//!   als Teil der gewanderten Seite, wo diese alles füllt, sonst aus einem
//!   ruhenden – dort steht überall, wo es selbst nichts hat, schon der
//!   richtige Grund ([`Blaetterer::unterlage`]). Zu rechnen bleibt er nur,
//!   wo eben noch etwas lag. Kacheln, in denen vorher und nachher nichts ist,
//!   rührt niemand an ([`Welt::blatt_gewandert`]).
//! * Zurückgefedert bekommt das Programm den Auftrag, wieder zurück zu
//!   blättern. Es zeichnet dann hinter dem alten Bild, das so lange steht.
//! * Loslassen führt mit dem Schwung zur nächsten Seite; am ersten und letzten
//!   Blatt gibt der Inhalt nach wie Gummi. Feder und Gummi sind dieselben wie
//!   beim Rollen ([`crate::rollflaeche`]).
//! * Ohne Platz für ein zweites Fensterbild, im Stil „KolibriOS“ und ohne
//!   Animationen bleibt alles, wie es war ([`crate::sys::scroll_px`]).
//!
//! Sperren: Der Zustand steht in der Fensterwelt. Was das Programm gerade
//! zeichnet, sieht niemand: Es zählt erst ab 12.2.

use crate::fenster::{self, Fenster, Grund as Stueck, NEUZEICHNEN_HALTEN_NS, Umriss, Welt};
use crate::glas::{Acht, Fensterglas};
use crate::grafik::{Clip, LEER, Puffer, Zeichner, mischen565, mischen_zeile_genau, zu565};
use crate::mass::{self, Mass};
use crate::bewegung::{FEDER, GUMMI};
use crate::rollflaeche::{Feld, KANTE, Rundung, aussehen, kante_anteil};
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex};

/// Unter dieser Nummer (statt eines Slots) ist beim Zusammensetzen das neue
/// Bild gesperrt.
pub(crate) const NEU: usize = usize::MAX;
/// Ab diesem Tempo (logische Punkte je ms) zählt die Richtung, nicht der Weg.
const SCHNIPPEN: f32 = 0.25;
/// So lange wartet eine bestellte Seite, bis ihr Programm davon weiss, und
/// danach, bis sie gezeichnet ist (die Seite eines PDF dauert).
const GEDULD_NS: (u64, u64) = (3_000_000_000, 10_000_000_000);
/// So viel Platz (logisch) ist zwischen zwei Bögen ([`bogen`]).
const ABSTAND: i32 = 16;
/// So nah am linken Rand (logisch) beginnt „zurück“ (Z100).
pub const RAND: i32 = 14;
/// Von 32 Teilen je Bild: So weich erscheint eine Seite, die erst mitten in
/// der Bewegung fertig wird, und so schnell folgt ihr der Titel.
const STUFE: i32 = 6;

impl Bogen {
    fn leer(self) -> Option<(Clip, u16)> {
        Some((self.wo, self.leer?))
    }
}

/// Was ein Programm meldet (Fensterkoordinaten).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Blatt {
    pub(crate) l: Clip,
    /// Gibt es eine Seite davor und eine danach?
    kann: (bool, bool),
    /// Farbe neben den Seiten; None: das Glas des Fensters
    grund: Option<u32>,
    bogen: Option<Bogen>,
}

/// [`bogen`]: wo er auf der Seite liegt (Gerätepunkte ab ihrer Ecke), und
/// seine Farbe, solange er leer ist.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Bogen {
    wo: Clip,
    leer: Option<u16>,
}

/// Zwischen 12.1 und 12.2: Der Teil `l` des Arbeitsbereichs (x, y, Breite,
/// Höhe) ist eine Seite, die ein Finger zur Seite schieben darf. `zurueck`,
/// `weiter`: Davor und danach gibt es noch eine. `grund`: Farbe unter den
/// Seiten (None: das Glas des Fensters). Gilt bis zum nächsten 12.1.
pub fn anmelden(l: (i32, i32, i32, i32), zurueck: bool, weiter: bool, grund: Option<u32>) {
    crate::sys::mit_eigenem(|w, s| {
        let l = crate::sys::im_fenster(w, s, l)?;
        w.slots[s].as_mut()?.blatt = Some(Blatt { l, kann: (zurueck, weiter), grund, bogen: None });
        Some(())
    });
}

/// Nach [`anmelden`]: Auf der Seite liegt ein Bogen, ein Blatt Papier oder ein
/// Foto; `wo` in Gerätepunkten ab ihrer Ecke. Dort scheint nirgends Grund
/// durch, und zwischen zwei Bögen bleibt etwas Platz. `leer`: So sieht der
/// nächste aus, bis das Programm ihn gezeichnet hat (None: Er fehlt noch).
pub fn bogen((x, y, b, h): (i32, i32, i32, i32), leer: Option<u32>) {
    crate::sys::mit_eigenem(|w, s| {
        let wo = Clip { x0: x, y0: y, x1: x + b, y1: y + h };
        w.slots[s].as_mut()?.blatt.as_mut()?.bogen = Some(Bogen { wo, leer: leer.map(zu565) });
        Some(())
    });
}

/// Hier lässt sich gerade nicht blättern (sonst gilt [`anmelden`] bis zum
/// nächsten 12.1).
pub fn abmelden() {
    crate::sys::mit_eigenem(|w, s| {
        w.slots[s].as_mut()?.blatt = None;
        Some(())
    });
}

/// Bei jedem Ereignis 6: um so viele Seiten soll das Programm blättern
/// (negativ = zurück) und sich dann neu zeichnen; 0 = nichts zu tun.
pub fn auftrag() -> i32 {
    crate::sys::mit_eigenem(|w, s| {
        let n = core::mem::take(&mut w.slots[s].as_mut()?.blaettern);
        if let Some(b) = w.blaetterer.as_mut().filter(|b| b.slot == s && n != 0)
            && let Some(o) = &mut b.bestellt
        {
            o.geholt = true;
        }
        Some(n)
    })
    .unwrap_or(0)
}

/// Das Programm blättert von selbst um `n` Seiten (Knopf „weiter“) und
/// zeichnet gleich neu: Die Seiten wandern wie am Finger. false: Hier geht das
/// nicht, dann bleibt es beim gewöhnlichen Übergang ([`crate::sys::uebergang`]).
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn selbst(n: i32) -> bool {
    // (lag der Finger woanders, ist hier noch nichts gesucht)
    let suchen = crate::sys::mit_eigenem(|w, s| {
        let frei = w.blaetterer.is_none() && crate::abgang::an();
        let blatt = w.slots[s].as_ref()?.blatt.filter(|b| frei && w.blatt_lage(s, b).is_none())?;
        w.slots[s].as_mut()?.blatt_gesucht = Some(blatt);
        Some(())
    });
    if suchen.is_some() {
        merken();
    }
    gewischt(n)
}

/// Wie [`selbst`], aber nur, wenn schon gesucht ist: Ein Wisch wartet nicht.
pub fn gewischt(n: i32) -> bool {
    crate::sys::mit_eigenem(|w, s| Some(w.blatt_selbst(s, n))).unwrap_or(false)
}

/// Nach 12.2: Das Programm sucht schon, sobald es wartet, nicht erst unter dem
/// Finger. (Am Waveshare dauert das länger, als ein schneller Wisch braucht:
/// Der Monat hing dann nicht am Finger und kam 3 bis 4 Bilder zu spät.)
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn vorbereiten() {
    crate::sys::mit_eigenem(|w, s| {
        let frei = w.blaetterer.is_none() && crate::abgang::an();
        let blatt = w.slots[s].as_ref()?.blatt.filter(|b| frei && w.blatt_lage(s, b).is_none())?;
        w.blatt_suchen(s, blatt);
        Some(())
    });
}

/// Wandern im eigenen Fenster gerade Seiten? (Eine Animation darin wartet.)
pub fn wandert() -> bool {
    crate::sys::mit_eigenem(|w, s| Some(w.blatt_flaeche(s).is_some())).unwrap_or(false)
}

/// Liegt ein Finger auf, wandert eine Seite oder rollt eine Liste aus? Was nur
/// vorbereitet, wartet dann: Es nähme dem Bild Rechenzeit und Speichertakt.
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn in_bewegung() -> bool {
    crate::sys::eingabe::beruehrung().is_some()
        || crate::kern_abschnitt(|| fenster::mit_welt(|w| w.blaetterer.as_ref().is_some_and(|b| b.ruht().is_none()) || w.rolle.as_ref().is_some_and(|r| r.unterwegs())))
}

/// Faden, der sich [`Inhalt`] merken soll: Ein Finger liegt auf seinem
/// Fenster.
static MERKEN: AtomicU32 = AtomicU32::new(0);
/// Das Bild, aus dem gerade jemand nur liest: seine Sperre und sein Inhalt
/// (Adressen, 0 = keines), und wie oft die Ausgabe mitliest.
static LESER: Mutex<(usize, usize, u32)> = Mutex::new((0, 0, 0));
static AUSGELESEN: Condvar = Condvar::new();

/// Ein Bild, das jemand anders gesperrt hat, um es zu lesen, solange
/// mitbenutzt ([`mitlesen`]).
pub(crate) struct Mitleser<'a>(&'a Puffer);

impl core::ops::Deref for Mitleser<'_> {
    type Target = Puffer;
    fn deref(&self) -> &Puffer {
        self.0
    }
}

impl Drop for Mitleser<'_> {
    fn drop(&mut self) {
        LESER.lock().unwrap_or_else(|e| e.into_inner()).2 -= 1;
        AUSGELESEN.notify_all();
    }
}

/// Ist das Bild nur gesperrt, weil jemand darin liest, liest die Ausgabe mit,
/// ohne zu warten. (Liesse sie das Fenster stehen, zeigte sie den Knopf unter
/// dem Finger ein Bild später, und wartete sie, dauerte das am Waveshare bis
/// zu 15 ms: So lange kam der andere nicht an die Reihe.)
pub(crate) fn mitlesen(b: &fenster::Bild) -> Option<Mitleser<'_>> {
    let mut l = LESER.lock().unwrap_or_else(|e| e.into_inner());
    if l.0 != Arc::as_ptr(b) as usize {
        return None;
    }
    l.2 += 1;
    // SAFETY: `lesend` hält die Sperre und schreibt nicht, bis `Mitleser`
    // zurückgegeben ist; so lange lebt auch das Bild.
    Some(Mitleser(unsafe { &*(l.1 as *const Puffer) }))
}

/// In einem Fensterbild nur lesen. Die Ausgabe darf mitlesen ([`mitlesen`]).
pub(crate) fn lesend<R>(b: &fenster::Bild, f: impl FnOnce(&Puffer) -> R) -> R {
    let p = b.lock().unwrap_or_else(|e| e.into_inner());
    let leser = || LESER.lock().unwrap_or_else(|e| e.into_inner());
    // (nur einer zugleich; auf einen zweiten wartet, wer das Bild will)
    let mut l = leser();
    let gemeldet = l.0 == 0 && l.2 == 0;
    if gemeldet {
        *l = (Arc::as_ptr(b) as usize, &raw const *p as usize, 0);
    }
    drop(l);
    // (auch wenn das Programm mittendrin endet)
    struct Fertig(bool);
    impl Drop for Fertig {
        fn drop(&mut self) {
            if self.0 {
                let mut l = LESER.lock().unwrap_or_else(|e| e.into_inner());
                l.0 = 0;
                while l.2 > 0 {
                    l = AUSGELESEN.wait(l).unwrap_or_else(|e| e.into_inner());
                }
            }
        }
    }
    let _fertig = Fertig(gemeldet);
    f(&p)
}

/// Fehlt dem Fenster vorn der Platz, um am Finger zu blättern: für das zweite
/// Bild und dazu für das Glas unter der Seite? (War nur Ersteres da, rechnete
/// der Waveshare es in jedem Bild neu, 25 statt 10 ms.)
#[cfg_attr(target_os = "espidf", optimize(size))]
pub(crate) fn steht_an() -> bool {
    if !crate::abgang::an() {
        return false;
    }
    crate::kern_abschnitt(|| {
        let was = fenster::mit_welt(|w| {
            let s = w.aktiv()?;
            let fz = w.slots[s].as_ref()?;
            let (f, blatt) = (fz.fenster.as_ref()?, fz.blatt?);
            if !w.blatt_platz(s) {
                return Some(None);
            }
            let ohne = blatt.bogen.is_some() || blatt.grund.is_some() || fz.inhalt.as_ref().is_some_and(|i| i.glas.is_some());
            if ohne { None } else { Seitenlage::neu(f, blatt.l, None).map(Some) }
        });
        match was {
            None => false,
            Some(None) => true,
            Some(Some(lage)) => {
                let unten = Untergrund::neu(None);
                unten.glas.is_some() && unten.fertig().is_none() && Inhalt::platz(&lage, false).is_none()
            }
        }
    })
}

/// In Ruhe: Fehlt der Seite vorn nur das Glas, weil beim Suchen noch kein
/// Platz war, und jetzt ist welcher da, sucht ihr Programm noch einmal. (Sonst
/// blieb sie so, bis sich ihr Inhalt änderte: Waveshare 28.12., Kalender über
/// drei Programmen, gleich nach dem Öffnen.)
#[cfg_attr(target_os = "espidf", optimize(size))]
pub(crate) fn glas_nachholen() {
    if steht_an() {
        return;
    }
    crate::kern_abschnitt(|| {
        let unten = Untergrund::neu(None);
        if unten.glas.is_none() || unten.fertig().is_some() {
            return;
        }
        fenster::mit_welt(|w| {
            let Some(s) = w.aktiv().filter(|_| w.blaetterer.is_none()) else { return };
            let Some(fz) = w.slots[s].as_ref() else { return };
            let ohne = fz.blatt_gesucht.is_none() && fz.inhalt.as_ref().is_some_and(|i| i.glas.is_none());
            if let Some(blatt) = fz.blatt.filter(|b| ohne && b.bogen.is_none() && b.grund.is_none()) {
                w.blatt_suchen(s, blatt);
            }
        });
    });
}

/// So viele Byte soll frei lassen, wer etwas nur vorzeichnet: das zweite Bild
/// des Fensters vorn und das Glas unter seiner Seite, wenn es blättert.
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn vorn_braucht() -> usize {
    crate::kern_abschnitt(|| {
        fenster::mit_welt(|w| {
            let fz = w.slots[w.aktiv()?].as_ref()?;
            let (f, blatt) = (fz.fenster.as_ref()?, fz.blatt?);
            let lage = Seitenlage::neu(f, blatt.l, blatt.grund)?;
            Some(2 * lage.m.anzahl(f.w as usize, f.h as usize)? + Feld::bytes(lage.b as usize, lage.h as usize))
        })
        .unwrap_or(0)
    })
}

/// Hat der eigene Faden (er wartet gerade auf Ereignisse) hier etwas zu tun?
pub(crate) fn faellig(tid: u32) -> bool {
    MERKEN.load(Relaxed) == tid
}

/// Sucht noch ein Programm, was auf der Seite unter dem Finger liegt (Tests)?
#[cfg(not(target_os = "espidf"))]
pub fn sucht() -> bool {
    crate::kern_abschnitt(|| fenster::mit_welt(|w| w.slots.iter().flatten().any(|f| f.blatt_gesucht.is_some())))
}

/// Hat eines schon gesucht (Tests)?
#[cfg(not(target_os = "espidf"))]
pub fn gesucht() -> bool {
    crate::kern_abschnitt(|| fenster::mit_welt(|w| w.slots.iter().flatten().any(|f| f.inhalt.is_some())))
}

/// Liegt unter den Seiten, die gerade wandern, fertiges Glas (Tests)?
pub fn glas_fertig() -> Option<bool> {
    crate::kern_abschnitt(|| fenster::mit_welt(|w| w.blaetterer.as_ref().map(|b| b.glas.is_some())))
}

/// Speicher wird gebraucht: Was kein Finger gerade zieht, ist schnell wieder
/// gesucht. true, wenn etwas da war.
#[cfg_attr(target_os = "espidf", optimize(size))]
pub(crate) fn vergessen() -> bool {
    crate::kern_abschnitt(|| {
        let glas = GLAS.lock().unwrap_or_else(|e| e.into_inner()).take().is_some();
        let seiten = fenster::mit_welt(|w| {
            let frei = w.blaetterer.is_none();
            w.slots.iter_mut().flatten().filter(|_| frei).filter_map(|f| f.inhalt.take()).count() > 0
        });
        glas || seiten
    })
}

/// So viele Reihen auf einmal: So lange ist das Bild des Fensters gesperrt.
const REIHEN: i32 = 16;

/// Der eigene Faden merkt sich, wo auf seiner Seite mehr ist als Grund:
/// während der Finger aufliegt, und bei jeder Seite, die er am Finger
/// gezeichnet hat, vor 12.2.
#[cfg_attr(target_os = "espidf", optimize(size))]
pub(crate) fn merken() {
    if let Some(tid) = crate::prozess::eigene_tid() {
        let _ = MERKEN.compare_exchange(tid, 0, Relaxed, Relaxed);
    }
    crate::kern_abschnitt(|| {
        let lage = |w: &Welt, s: usize| {
            let fz = w.slots[s].as_ref()?;
            let f = fz.fenster.as_ref().filter(|f| !f.abgelegt())?;
            let b = w.blaetterer.as_deref().filter(|b| b.slot == s);
            let (l, grund, bogen) = match b {
                Some(b) => (b.l, b.grund, fz.blatt.filter(|n| n.l == b.l).and_then(|n| n.bogen)),
                None => fz.blatt_gesucht.map(|n| (n.l, n.grund, n.bogen))?,
            };
            let da = b.map(|b| (b.unten.clone(), b.glas.clone(), b.neu_da));
            Some((Seitenlage::neu(f, l, grund)?, bogen.map(|b| b.wo), da, f.buf.clone()))
        };
        let was = crate::sys::mit_eigenem(|w, s| {
            let was = lage(w, s);
            if was.is_none() {
                w.slots[s].as_mut()?.blatt_gesucht = None;
            }
            was
        });
        let Some((lage, bogen, da, bild)) = was else { return };
        let (unten, glas, zwei) = da.unwrap_or_else(|| (Untergrund::neu(lage.grund), None, false));
        // Die Seite daneben braucht Platz für ein zweites Bild, und das Glas
        // unter beiden soll fertig sein: Vorgezeichnetes weicht dafür
        let fertig = glas.or_else(|| unten.fertig());
        let fehlt = fertig.is_none() && unten.glas.is_some() && bogen.is_none();
        let mut neu = None;
        Feld::mit_raeumen(|| {
            crate::sys::mit_eigenem(|w, s| (w.blaetterer.is_some() || w.blatt_platz(s)).then_some(()))?;
            neu = if fehlt { Inhalt::platz(&lage, zwei) } else { None };
            (!fehlt || neu.is_some()).then_some(())
        });
        if fehlt && neu.is_none() {
            crate::sys::debug_text(&format!("Blättern ohne Glas, zweites Bild da: {zwei}"));
        }
        let inhalt = Inhalt::suchen(lage, unten, bogen, &bild, fertig, neu).map(Arc::new);
        crate::sys::mit_eigenem(|w, s| {
            let glas = inhalt.as_ref().and_then(|i| i.glas.clone());
            let fz = w.slots[s].as_mut()?;
            (fz.inhalt, fz.blatt_gesucht) = (inhalt, None);
            let b = w.blaetterer.as_mut().filter(|b| b.slot == s)?;
            // (für den Rest des Wegs)
            b.glas = b.glas.take().or(glas);
            if b.neu_da {
                // (jemand hat noch einmal hineingezeichnet)
                (b.gezeigt, b.offen) = (None, true);
                w.geaendert();
            }
            Some(())
        });
    });
}

/// So oft kamen Seiten zur Ruhe (Tests).
pub static GEBLAETTERT: AtomicU32 = AtomicU32::new(0);
/// Das letzte Mal: Bilder << 16 | ms, und nach wie vielen ms die neue Seite
/// stand (ruckelt es am Gerät?).
pub static MESSUNG: (AtomicU32, AtomicU32) = (AtomicU32::new(0), AtomicU32::new(0));

/// Wo eine Seite in ihrem Fenster liegt und was unter ihr ist.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Seitenlage {
    fenster: (i32, i32, i32, i32),
    aussehen: (u32, u8, bool),
    m: Mass,
    /// Ecke im Fenster und Grösse (Gerätepunkte)
    x: i32,
    y: i32,
    b: i32,
    h: i32,
    grund: Option<u32>,
}

impl Seitenlage {
    fn neu(f: &Fenster, l: Clip, grund: Option<u32>) -> Option<Seitenlage> {
        let m = mass::display();
        let g = m.clip(l);
        let (x, y, b, h) = (g.x0, g.y0, g.x1 - g.x0, g.y1 - g.y0);
        let passt = b >= 64 && h >= 16 && x >= 0 && y >= 0 && g.x1 <= m.kante(f.w) && g.y1 <= m.kante(f.h);
        passt.then(|| Seitenlage { fenster: (f.x, f.y, f.w, f.h), aussehen: aussehen(), m, x, y, b, h, grund })
    }

    /// Die Sicht auf dem Bildschirm in Gerätepunkten.
    fn auf_schirm(&self) -> Clip {
        let (x, y) = (self.m.kante(self.fenster.0) + self.x, self.m.kante(self.fenster.1) + self.y);
        Clip { x0: x, y0: y, x1: x + self.b, y1: y + self.h }
    }
}

/// Worauf die Seiten liegen: das Glas des Fensters oder eine Farbe.
struct Untergrund {
    glas: Option<Fensterglas>,
    farbe: u16,
}

/// Fertiges Glas, und welcher Punkt des Displays links oben darin liegt: das
/// des ganzen Schirms ([`crate::glasbild`]) oder, wenn dafür kein Platz ist,
/// nur das unter der Seite ([`Inhalt::glas`]).
type Fertig = (Arc<Feld>, (i32, i32));

/// Das Glas, das zuletzt gebraucht wurde: Es gilt für alle Fenster.
static GLAS: Mutex<Option<Arc<Untergrund>>> = Mutex::new(None);

impl Untergrund {
    fn neu(grund: Option<u32>) -> Arc<Untergrund> {
        let glas = if grund.is_none() { Fensterglas::jetzt() } else { None };
        let farbe = zu565(grund.unwrap_or(crate::thema::farben().grund));
        let Some(mut g) = glas else { return Arc::new(Untergrund { glas: None, farbe }) };
        let mut merk = GLAS.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(u) = merk.as_ref().filter(|u| u.glas.as_ref() == Some(&g)) {
            return u.clone();
        }
        *merk = None;
        g.vorrechnen();
        merk.insert(Arc::new(Untergrund { glas: Some(g), farbe })).clone()
    }

    /// Sein fertiges Bild für den ganzen Schirm, falls es eines gibt.
    fn fertig(&self) -> Option<Fertig> {
        Some((crate::glasbild::fuer(self.glas.as_ref()?)?, (0, 0)))
    }

    /// Für Zeilen zu `n` Punkten ab dem Punkt `x` des Displays; gerufen mit
    /// der Zeile des Displays und dem ersten Punkt darin.
    fn reihen(&self, fertig: Option<Fertig>, x: i32, n: usize) -> impl FnMut(i32, usize, &mut [u16]) + '_ {
        let mut glas = None;
        move |y, ab, ziel| {
            // SAFETY: `glasbild` und [`Inhalt::suchen`] geben es erst fertig her.
            if let Some(q) = fertig.as_ref().and_then(|(f, l)| unsafe { f.punkte(x + ab as i32 - l.0, y - l.1, ziel.len()) }) {
                return ziel.copy_from_slice(q);
            }
            match &self.glas {
                Some(k) => glas.get_or_insert_with(|| k.reihen(x, n)).zeile(y, ab, ziel),
                None => ziel.fill(self.farbe),
            }
        }
    }
}

/// Wo auf einer Seite mehr ist als Grund: ein Bit je Gerätepunkt.
pub(crate) struct Inhalt {
    lage: Seitenlage,
    unten: Arc<Untergrund>,
    /// Das Glas unter der Seite, wenn das ganze ([`Untergrund::fertig`]) fehlt.
    /// Ohne beides entstünde es in jedem Bild neu (Waveshare 28.12., Kalender
    /// neben drei Programmen: 20 statt 12 ms, 17 von 200 Bildern fielen aus).
    glas: Option<Fertig>,
    bogen: Option<Clip>,
    /// Wörter je Reihe
    n: usize,
    bits: Vec<u32>,
    /// Dasselbe grob, je Reihe und je [`REIHEN`] davon: ein Bit je 32 Spalten
    reihen: Vec<u64>,
    grob: Vec<u64>,
}

/// Bits der Punkte (höchstens 32), in denen sich `a` und `b` unterscheiden.
fn anders(a: &[u16], b: &[u16]) -> u32 {
    // (meist keiner)
    if a.iter().zip(b).fold(0, |o, (a, b)| o | (a ^ b)) == 0 {
        return 0;
    }
    a.iter().zip(b).enumerate().fold(0, |w, (i, (a, b))| w | u32::from(a != b) << i)
}

impl Inhalt {
    /// Platz für das Glas unter der Seite, wenn das zweite Bild des Fensters
    /// daneben noch hineinpasst oder schon da ist (`zwei`).
    #[cfg_attr(target_os = "espidf", optimize(size))]
    fn platz(lage: &Seitenlage, zwei: bool) -> Option<Feld> {
        let (b, h) = (lage.b as usize, lage.h as usize);
        let (.., w, hoch) = lage.fenster;
        let punkte = lage.m.anzahl(w as usize, hoch as usize)?;
        // (Die Lücke fürs Bild so lange besetzen: Das Glas nahm sonst oft genau
        // diese, und es fehlte, obwohl für beide Platz war)
        let frei = if zwei { None } else { crate::alloc::im_pool::<u16>(punkte, crate::bereichspool::Ort::Oben) };
        let px = Feld::platz_bereit(b, h, 0)?;
        drop(frei);
        // (gleich ausgerichtet wie der Schirm: So holt es die DMA schneller)
        let f = Feld::neu(px, b, h, (-lage.auf_schirm().x0).rem_euclid(64) as usize);
        (zwei || crate::abgang::platz_fuer_bild(2 * punkte)).then_some(f)
    }

    /// (im Rechteck `bogen` liegt überall etwas; `fertig`: das Glas liegt schon
    /// da; `neu`: hier hinein kommt es)
    #[cfg_attr(target_os = "espidf", optimize(size))]
    fn suchen(lage: Seitenlage, unten: Arc<Untergrund>, bogen: Option<Clip>, bild: &fenster::Bild, fertig: Option<Fertig>, neu: Option<Feld>) -> Option<Inhalt> {
        let (n, worte) = (lage.b as usize, (lage.b as usize).div_ceil(32));
        if worte > 64 {
            return None;
        }
        let mut bits = Vec::new();
        bits.try_reserve_exact(worte * lage.h as usize).ok()?;
        let mut in_reihen = Vec::with_capacity(lage.h as usize);
        let mut grob = Vec::with_capacity((lage.h as usize).div_ceil(REIHEN as usize));
        let s = lage.auf_schirm();
        // (das ganze behält nur, wer gerade blättert)
        let eigen = fertig.clone().filter(|f| f.0.masse() == (n, lage.h as usize));
        let mut zeile = unten.reihen(fertig, s.x0, n);
        let mut glas = vec![0u16; n * REIHEN as usize];
        // Spalten des Bogens in der Reihe `v`
        let voll = |v: i32| bogen.filter(|c| (c.y0..c.y1).contains(&v)).map_or((0, 0), |c| (c.x0.clamp(0, lage.b), c.x1.clamp(0, lage.b)));
        for ab in (0..lage.h).step_by(REIHEN as usize) {
            let reihen = ab..(ab + REIHEN).min(lage.h);
            for (v, g) in reihen.clone().zip(glas.chunks_mut(n)) {
                let (x0, x1) = voll(v);
                for (a, b) in [(0, x0), (x1, lage.b)] {
                    if a < b {
                        zeile(s.y0 + v, a as usize, &mut g[a as usize..b as usize]);
                    }
                }
                if let Some(f) = &neu {
                    // SAFETY: eine ganze Reihe des neuen Felds; bis alle
                    // dastehen, kennt es niemand sonst.
                    unsafe { f.reihe(v as usize).copy_from_nonoverlapping(g.as_ptr(), n) };
                }
            }
            grob.push(lesend(bild, |p| {
                let mut feld = 0u64;
                for (v, g) in reihen.zip(glas.chunks(n)) {
                    let (x0, x1) = voll(v);
                    let von = (lage.y + v) as usize * p.gw() + lage.x as usize;
                    let Some(q) = p.px.get(von..von + n) else { break };
                    let mut reihe = 0u64;
                    for (i, (a, b)) in q.chunks(32).zip(g.chunks(32)).enumerate() {
                        let papier = maske(x0 - 32 * i as i32, x1 - 32 * i as i32);
                        let w = if papier == u32::MAX { papier } else { papier | anders(a, b) };
                        reihe |= u64::from(w != 0) << i;
                        bits.push(w);
                    }
                    in_reihen.push(reihe);
                    feld |= reihe;
                }
                feld
            }));
        }
        drop(zeile);
        let glas = neu.map(|f| (Arc::new(f), (s.x0, s.y0))).or(eigen);
        (bits.len() == worte * lage.h as usize).then(|| Inhalt { lage, unten, glas, bogen, n: worte, bits, reihen: in_reihen, grob })
    }

    /// Bits der Reihe `y` ab dem Punkt `x` der Seite (daneben ist nichts).
    fn wort(&self, y: i32, x: i32) -> u32 {
        let r = &self.bits[y as usize * self.n..][..self.n];
        let w = |i: i32| usize::try_from(i).ok().and_then(|i| r.get(i)).copied().unwrap_or(0);
        let (i, s) = (x >> 5, x & 31);
        if s == 0 { w(i) } else { w(i) >> s | w(i + 1) << (32 - s) }
    }

    /// [`Inhalt::wort`] ab `x` und je 32 Punkte weiter.
    #[inline(never)]
    fn worte(&self, y: i32, x: i32, aus: &mut [u32]) {
        let r = &self.bits[y as usize * self.n..][..self.n];
        let w = |i: i32| usize::try_from(i).ok().and_then(|i| r.get(i)).copied().unwrap_or(0);
        let (i, s) = (x >> 5, x & 31);
        let mut links = w(i);
        for (k, aus) in (1..).zip(aus) {
            let rechts = w(i + k);
            *aus = if s == 0 { links } else { links >> s | rechts << (32 - s) };
            links = rechts;
        }
    }

    /// Liegt im Rechteck `v` der Seite überall etwas?
    fn deckt(&self, v: Clip) -> bool {
        self.bogen.is_some_and(|b| b.schnitt(v) == v) || (v.y0..v.y1).all(|y| (v.x0..v.x1).step_by(32).all(|x| self.wort(y, x) | !maske(0, v.x1 - x) == u32::MAX))
    }

    /// Ist im Rechteck `v` der Seite sicher nur Grund?
    fn leer(&self, v: Clip) -> bool {
        let spalten = felder(v.x0, v.x1);
        self.grob[(v.y0 / REIHEN) as usize..=((v.y1 - 1) / REIHEN) as usize].iter().all(|g| g & spalten == 0)
    }
}

/// Bits für die Spalten `a..b` einer Seite, eins je 32 (wie in
/// [`Inhalt::reihen`]).
fn felder(a: i32, b: i32) -> u64 {
    if a < b { (u64::MAX << (a >> 5 & 63)) & (u64::MAX >> (63 - ((b - 1) >> 5 & 63))) } else { 0 }
}

/// Die Bits `a..b` (was davon in 32 passt).
fn maske(a: i32, b: i32) -> u32 {
    let ab = |n: i32| u32::MAX.checked_shl(n.max(0) as u32).unwrap_or(0);
    ab(a) & !ab(b)
}

/// Ruft `f` mit Anfang und Länge jeder Folge gesetzter Bits (nie über ein Wort
/// hinaus).
#[inline(never)]
fn folgen(bits: &[u32], f: &mut dyn FnMut(usize, usize)) {
    for (i, &w) in bits.iter().enumerate() {
        let mut w = w;
        while w != 0 {
            let von = w.trailing_zeros();
            let lang = (w >> von).trailing_ones();
            w &= !(u32::MAX >> (32 - lang) << von);
            f(i * 32 + von as usize, lang as usize);
        }
    }
}

/// `ziel[i] = q[i + ab]`, wo in `bits` eins steht. Schrift besteht aus Folgen
/// zu wenigen Punkten: Ein Aufruf je Folge kostet am Board mehr als sie selbst.
#[inline(never)]
fn gesetzte(ziel: &mut [u16], bits: &[u32], q: &[u16], ab: i32) {
    for (i, &w) in bits.iter().enumerate() {
        let (mut w, mut x) = (w, 32 * i);
        if w == u32::MAX {
            ziel[x..x + 32].copy_from_slice(&q[(x as i32 + ab) as usize..][..32]);
            continue;
        }
        while w != 0 {
            if w & 0xFF != 0 {
                for j in (0..8).filter(|j| w >> j & 1 != 0) {
                    ziel[x + j] = q[((x + j) as i32 + ab) as usize];
                }
            }
            (w, x) = (w >> 8, x + 8);
        }
    }
}

/// Was gerade wandert (Tests): die Sicht auf dem Schirm und der Versatz, beides
/// in Gerätepunkten.
pub fn lage() -> Option<(Clip, i32)> {
    crate::kern_abschnitt(|| fenster::mit_welt(|w| w.blaetterer.as_ref().map(|b| (b.auf_schirm(), b.d))))
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Bewegung {
    /// Ein Finger schiebt: Versatz beim Greifen, dazu sein Weg.
    Finger { griff: f32, weg: f32 },
    /// Zieht sich weich zur Seite `ziel` (Tempo in Gerätepunkten je ms).
    Feder { ziel: i32, v: f32 },
}

/// Eine Seite, die das Programm noch zeichnen soll.
#[derive(Clone, Copy, Debug)]
struct Bestellung {
    seite: i32,
    seit: u64,
    /// Es weiss davon.
    geholt: bool,
}

/// Was ein Finger zur Seite zieht.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Art {
    Seiten,
    /// Z100: vom linken Rand zurück; der Knopf dafür gilt erst beim Loslassen
    Zurueck(u32),
}

/// Die Seiten, die gerade wandern (höchstens in einem Fenster). Gezählt wird
/// ab der, die beim ersten Berühren zu sehen war: Seite `k` steht `k`-mal die
/// Breite der Sicht weiter rechts.
pub(crate) struct Blaetterer {
    pub(crate) slot: usize,
    tid: u32,
    art: Art,
    /// Woran alles hängt: Lage von Fenster und Sicht, Aussehen
    lage: Seitenlage,
    /// Die Sicht im Fenster (logisch) und ihre Grösse in Gerätepunkten
    l: Clip,
    m: Mass,
    b: i32,
    h: i32,
    /// So weit ist es von einer Seite zur nächsten
    weite: i32,
    grund: Option<u32>,
    unten: Arc<Untergrund>,
    glas: Option<Fertig>,
    /// So sieht eine Seite aus, die es noch nicht gibt.
    leer: Option<(Clip, u16)>,
    rund: Rundung,
    /// Alles innerhalb des Rahmens (Gerätepunkte im Fenster), für den Titel
    innen: (Clip, Rundung),
    /// Wo auf dem alten Bild mehr ist als Grund (das neue: [`fenster::FadenZ`])
    inhalt: Option<Arc<Inhalt>>,
    /// Versatz in Gerätepunkten: genau, und wie er auf dem Schirm steht
    ist: f32,
    d: i32,
    bewegung: Bewegung,
    t: u64,
    /// Seite, bei der der Finger griff: weiter als eine kommt er nicht
    von: i32,
    /// Seite des alten Bilds (wenn es eins gibt) und des Fensters
    alt: i32,
    neu: i32,
    /// Das Fensterbild ist fertig gezeichnet.
    neu_da: bool,
    bestellt: Option<Bestellung>,
    /// Erste und letzte Seite, soweit bekannt
    grenzen: (Option<i32>, Option<i32>),
    /// Was neben der Sicht anders ist als im alten Bild (der Titel), und wie
    /// weit das neue dort schon zu sehen ist (von 32)
    kopf: Option<Clip>,
    kopf_anteil: i32,
    /// So weit ist die neue Seite schon erschienen (von 32).
    neu_anteil: i32,
    /// Seit die neue Seite steht, hat jemand noch einmal hineingezeichnet.
    veraltet: bool,
    /// Versatz und Anteil der neuen Seite im letzten Bild; None: Dort war
    /// noch etwas anderes zu sehen
    gezeigt: Option<(i32, i32)>,
    /// Seither hat sich etwas bewegt.
    offen: bool,
    /// Beginn (ns), Bilder und ms bis zur ersten neuen Seite ([`MESSUNG`])
    seit: u64,
    bilder: u32,
    seite_nach: u32,
}

/// Eines der beiden Bilder beim Zusammensetzen, und wo darauf etwas ist.
#[derive(Clone, Copy)]
pub(crate) struct Seite<'a> {
    p: &'a Puffer,
    inhalt: &'a Inhalt,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Bilder<'a> {
    pub alt: Option<Seite<'a>>,
    pub neu: Option<Seite<'a>>,
}

/// Womit eine Kachel in der Sicht beginnt: Punkt `x` darin ist Punkt `x` +
/// `weg` von `seite`. `fertig`: Mehr gibt es dort nicht zu sehen.
#[derive(Clone, Copy)]
struct Unterlage<'a> {
    seite: Seite<'a>,
    weg: i32,
    fertig: bool,
}

/// Was in der Sicht schon steht, wenn die Seiten kommen.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Steht {
    Nichts,
    /// [`Blaetterer::unterlage`]
    Unterlage,
    /// das Fenster mit seinem alten Bild
    Fenster,
}

impl Blaetterer {
    /// None: Dort geht es nicht, oder noch weiss niemand, was darauf liegt.
    #[cfg_attr(target_os = "espidf", optimize(size))]
    fn neu(w: &Welt, s: usize, blatt: Blatt, art: Art, t: u64) -> Option<Blaetterer> {
        let fz = w.slots[s].as_ref()?;
        let f = fz.fenster.as_ref().filter(|f| !f.minimiert)?;
        let lage = w.blatt_lage(s, &blatt)?;
        let (m, x, y, b, h) = (lage.m, lage.x, lage.y, lage.b, lage.h);
        let u = f.umriss(w.w);
        let rand = if u == Umriss::default() { 0 } else { u.luft + 2 };
        let k = m.clip(Clip { x0: rand, y0: rand, x1: f.w - rand, y1: f.h - rand });
        let innen = (k, Rundung::neu(m, (k.x0, k.y0, k.x1 - k.x0, k.y1 - k.y0), (f.w, f.h), u, 1)?);
        Some(Blaetterer {
            slot: s,
            tid: fz.tid,
            art,
            lage,
            l: blatt.l,
            m,
            b,
            h,
            weite: b + if blatt.bogen.is_some() { m.kante(ABSTAND) } else { 0 },
            grund: blatt.grund,
            unten: fz.inhalt.as_ref()?.unten.clone(),
            glas: fz.inhalt.as_ref().and_then(|i| i.glas.clone().or_else(|| i.unten.fertig())),
            leer: blatt.bogen.and_then(Bogen::leer),
            rund: Rundung::neu(m, (x, y, b, h), (f.w, f.h), u, 1)?,
            innen,
            inhalt: None,
            ist: 0.0,
            d: 0,
            bewegung: Bewegung::Feder { ziel: 0, v: 0.0 },
            t,
            von: 0,
            alt: 0,
            neu: 0,
            neu_da: true,
            bestellt: None,
            grenzen: ((!blatt.kann.0).then_some(0), (!blatt.kann.1).then_some(0)),
            kopf: None,
            kopf_anteil: 0,
            neu_anteil: 32,
            veraltet: false,
            // (so steht sie schon da)
            gezeigt: Some((0, 32)),
            offen: false,
            seit: crate::zeit::nanos(),
            bilder: 0,
            seite_nach: 0,
        })
    }

    fn passt<'a>(&self, w: &'a Welt) -> Option<&'a Fenster> {
        let fz = w.slots.get(self.slot)?.as_ref().filter(|f| f.tid == self.tid)?;
        let f = fz.fenster.as_ref()?;
        (!f.minimiert && (f.x, f.y, f.w, f.h) == self.lage.fenster && self.m == mass::display() && self.lage.aussehen == aussehen()).then_some(f)
    }

    // ------------------------------------------------------------- Bewegung

    fn begrenzt(&self, k: i32) -> i32 {
        // (nicht `clamp` mit beidem: Der Finger ist vielleicht schon weiter
        // als eine letzte Seite, von der das Programm erst danach erfuhr)
        k.clamp(self.von - 1, self.von + 1).max(self.grenzen.0.unwrap_or(i32::MIN)).min(self.grenzen.1.unwrap_or(i32::MAX))
    }

    /// Weg `x` über das letzte Blatt hinaus: Es gibt immer weniger nach.
    fn gummi(&self, x: f32) -> f32 {
        let b = self.b as f32;
        (1.0 - 1.0 / (x * GUMMI / b + 1.0)) * b
    }
    fn gummi_zurueck(&self, y: f32) -> f32 {
        let b = self.b as f32;
        (1.0 / (1.0 - (y / b).min(0.95)) - 1.0) * b / GUMMI
    }

    /// Versatz, den der Finger will.
    fn vom_finger(&self, roh: f32) -> f32 {
        let b = self.weite as f32;
        let (min, max) = (self.begrenzt(self.von - 1) as f32 * b, self.begrenzt(self.von + 1) as f32 * b);
        match () {
            _ if roh < min && self.grenzen.0.is_some_and(|k| k as f32 * b >= min) => min - self.gummi(min - roh),
            _ if roh > max && self.grenzen.1.is_some_and(|k| k as f32 * b <= max) => max + self.gummi(roh - max),
            _ => roh.clamp(min, max),
        }
    }

    /// Ein Finger greift, wo die Seiten gerade sind; er ist schon um `weg`
    /// gewandert, ohne dass sich etwas bewegt hat.
    fn greifen(&mut self, weg: f32) {
        let b = self.weite as f32;
        self.von = (self.ist / b).round() as i32;
        let min = self.grenzen.0.map_or(f32::MIN, |k| k as f32 * b);
        let max = self.grenzen.1.map_or(f32::MAX, |k| k as f32 * b);
        let griff = if self.ist < min {
            min - self.gummi_zurueck(min - self.ist)
        } else if self.ist > max {
            max + self.gummi_zurueck(self.ist - max)
        } else {
            self.ist
        };
        self.bewegung = Bewegung::Finger { griff: griff - weg, weg };
    }

    /// Losgelassen mit dem Tempo `v` (Gerätepunkte je ms, > 0 = weiter).
    fn los(&mut self, v: f32) {
        let s = self.ist / self.weite as f32;
        let schnell = v.abs() >= SCHNIPPEN * self.m.faktor();
        let ziel = match () {
            _ if schnell && v > 0.0 => s.floor() as i32 + 1,
            _ if schnell => s.ceil() as i32 - 1,
            _ => s.round() as i32,
        };
        self.bewegung = Bewegung::Feder { ziel: self.begrenzt(ziel), v };
    }

    /// Eine Zeit `dt` (ms) weiter.
    fn weiter(&mut self, dt: f32) {
        match self.bewegung {
            Bewegung::Finger { griff, weg } => self.ist = self.vom_finger(griff + weg),
            Bewegung::Feder { ziel, v } => {
                let z = ziel as f32 * self.weite as f32;
                let x = self.ist - z;
                let ab = (-FEDER * dt).exp();
                let c = v + FEDER * x;
                let (x1, v1) = ((x + c * dt) * ab, (v - FEDER * c * dt) * ab);
                // (kein Überschwingen: Dort käme schon die übernächste Seite)
                let da = x1.abs() < 1.0 && v1.abs() < 0.1 || x != 0.0 && x1 * x < 0.0;
                self.ist = if da { z } else { z + x1 };
                self.bewegung = Bewegung::Feder { ziel, v: if da { 0.0 } else { v1 } };
            }
        }
        self.d = self.ist.round() as i32;
    }

    /// Steht an dieser Seite.
    fn ruht(&self) -> Option<i32> {
        match self.bewegung {
            Bewegung::Feder { ziel, v } if v == 0.0 && self.ist == ziel as f32 * self.weite as f32 => Some(ziel),
            _ => None,
        }
    }

    /// Ist von der Seite `k` gerade etwas zu sehen?
    fn sichtbar(&self, k: i32) -> bool {
        self.zu_sehen(k) > 0
    }

    /// So viele Spalten von ihr.
    fn zu_sehen(&self, k: i32) -> i32 {
        self.b - (k * self.weite - self.d).abs()
    }

    /// Gibt es die Seite `k`, soweit bekannt?
    fn erlaubt(&self, k: i32) -> bool {
        self.grenzen.0.is_none_or(|g| k >= g) && self.grenzen.1.is_none_or(|g| k <= g)
    }

    /// Die Seite, die das Programm als nächste zeichnen soll. `alt_da`: Es
    /// gibt ein altes Bild.
    fn fehlt(&self, alt_da: bool) -> Option<i32> {
        let fehlt = |&k: &i32| self.erlaubt(k) && k != self.neu && !(alt_da && k == self.alt);
        match self.bewegung {
            // (was schon steht, wird erst wieder das des Fensters, wenn es
            // dabei bleibt)
            Bewegung::Feder { ziel, .. } if self.ruht().is_some() => (ziel != self.neu).then_some(ziel),
            Bewegung::Feder { ziel, .. } => Some(ziel).filter(fehlt),
            // (zurück geht es erst nach dem Loslassen)
            Bewegung::Finger { .. } if self.art != Art::Seiten => None,
            Bewegung::Finger { .. } => {
                let links = self.d.div_euclid(self.weite);
                [links, links + 1].into_iter().filter(|&k| (k * self.weite - self.d).abs() < self.weite).find(fehlt)
            }
        }
    }

    // -------------------------------------------------------------- Ausgabe

    /// Die Sicht auf dem Bildschirm in Gerätepunkten.
    fn auf_schirm(&self) -> Clip {
        self.lage.auf_schirm()
    }

    fn bereich(&self) -> Clip {
        self.m.clip_logisch(self.auf_schirm())
    }

    /// Wo das alte Bild des Fensters stand, wenn es geht, obwohl die Seiten
    /// schon richtig zu sehen sind: an ihren runden Ecken, im Titel (federte es
    /// zurück, zeichnete ihn das Programm noch einmal) und in den Ecken des
    /// Fensters (siehe `blatt_ruhig`).
    #[cfg_attr(target_os = "espidf", optimize(size))]
    fn saum(&self) -> Vec<Clip> {
        let r = self.bereich();
        let (oben, unten) = self.rund.ganze(self.h);
        let y = |v: i32| self.m.logisch(v + self.auf_schirm().y0);
        let (k, e) = self.ohne_rahmen();
        let k = k.verschoben(self.lage.fenster.0, self.lage.fenster.1);
        let mut aus = Vec::new();
        if oben > 0 || unten < self.h {
            aus.extend([Clip { y1: y(oben) + 1, ..r }, Clip { y0: y(unten), ..r }]);
        }
        aus.extend(self.kopf_bereich());
        for (x0, x1) in [(k.x0, k.x0 + e), (k.x1 - e, k.x1)] {
            aus.extend([Clip { x0, x1, y1: k.y0 + e, ..k }, Clip { x0, x1, y0: k.y1 - e, ..k }]);
        }
        aus
    }

    /// Das Fenster ohne seinen Rahmen (logisch), und wie weit die runden Ecken
    /// hineinreichen.
    fn ohne_rahmen(&self) -> (Clip, i32) {
        (self.m.clip_logisch(self.innen.0), self.m.logisch(self.innen.1.ganze(0).0) + 1)
    }

    fn kopf_bereich(&self) -> Option<Clip> {
        self.kopf.map(|k| k.verschoben(self.lage.fenster.0, self.lage.fenster.1))
    }

    /// Liegt das Rechteck `r` des Bildschirms (logisch) ganz in der Sicht?
    pub(crate) fn deckt(&self, r: Clip) -> bool {
        let (g, s) = (self.m.clip(r), self.auf_schirm());
        !r.leer() && s.schnitt(g) == g && self.rund.frei(g.verschoben(-s.x0, -s.y0), self.b)
    }

    /// Bild der Seite `k` und wie weit es erschienen ist.
    fn bild<'a>(&self, k: i32, da: Bilder<'a>) -> Option<(Seite<'a>, i32)> {
        match (da.alt, da.neu) {
            (Some(p), _) if k == self.alt => Some((p, 32)),
            (_, Some(p)) if k == self.neu && self.neu_da => Some((p, self.neu_anteil)),
            _ => None,
        }
    }

    /// Der Auslauf links und rechts, wo die Seiten verschwinden: Breite in
    /// Gerätepunkten, und wie weit es dahinter weitergeht (logisch).
    fn auslauf(&self) -> (i32, i32) {
        let r = self.d.rem_euclid(self.weite);
        (self.m.kante(KANTE), self.m.logisch(r.min(self.weite - r)))
    }

    /// Womit das Rechteck `v` der Sicht beginnt: die Seite, die dort allein zu
    /// sehen ist und alles füllt, sonst eines der ruhenden Bilder.
    #[cfg_attr(target_os = "espidf", optimize(size))]
    fn unterlage<'a>(&self, v: Clip, da: Bilder<'a>) -> Option<Unterlage<'a>> {
        let k = (v.x0 + self.d).div_euclid(self.weite);
        let weg = self.d - k * self.weite;
        let (n, rest) = self.auslauf();
        if v.x1 + weg <= self.b
            && (rest == 0 || v.x0 >= n && v.x1 <= self.b - n)
            && let Some((seite, _)) = self.bild(k, da).filter(|b| b.1 >= 32 && b.0.inhalt.deckt(v.verschoben(weg, 0)))
        {
            return Some(Unterlage { seite, weg, fertig: true });
        }
        let seite = match (da.alt, da.neu) {
            // (wo dort nichts ist, gibt es nichts wegzunehmen)
            (Some(a), Some(b)) if self.neu_da && !a.inhalt.leer(v) && b.inhalt.leer(v) => b,
            (a, b) => a.or(b)?,
        };
        Some(Unterlage { seite, weg: 0, fertig: false })
    }

    /// Das fertige Glas unter dem Rechteck `v` der Sicht. Damit beginnt es,
    /// wo keine Seite alles füllt: Dann ist nichts Altes wegzunehmen. (Beides
    /// Punkt für Punkt aus dem PSRAM zu lesen, dauerte beim Kalender am
    /// Waveshare länger als ein Bild.)
    fn glas_teil(&self, v: Clip) -> Option<Stueck> {
        let ((f, l), s) = (self.glas.as_ref()?, self.auf_schirm());
        let g = v.verschoben(s.x0 - l.0, s.y0 - l.1);
        (g.x0 >= 0 && g.y0 >= 0 && f.hat(g.x1, g.y1)).then(|| f.stueck((g.x0 as usize, g.y0 as usize), (0, 0), ((g.x1 - g.x0) as usize, (g.y1 - g.y0) as usize)))
    }

    /// Von welcher Seite im Rechteck `r` des Bildschirms (logisch) am meisten
    /// zu sehen ist (0 = links, 1 = rechts), und das Stück davon, in dem etwas
    /// liegt. None: Dort ist nichts, oder [`Blaetterer::teil`] bringt es schon.
    #[cfg_attr(target_os = "espidf", optimize(size))]
    pub(crate) fn zweite(&self, r: Clip, da: Bilder<'_>) -> Option<(usize, Stueck)> {
        let (g, s) = (self.m.clip(r), self.auf_schirm());
        let v = g.verschoben(-s.x0, -s.y0);
        if self.unterlage(v, da).is_none_or(|u| u.fertig) {
            return None;
        }
        let links = self.d.div_euclid(self.weite);
        let teil = |i: usize| {
            let k = links + i as i32;
            let ab = k * self.weite - self.d;
            let (x0, x1) = (v.x0.max(ab), v.x1.min(ab + self.b));
            let (Seite { p, inhalt }, _) = self.bild(k, da).filter(|b| x0 < x1 && b.1 > 0)?;
            let etwas = |y: &i32| inhalt.reihen[*y as usize] & felder(x0 - ab, x1 - ab) != 0;
            let (y0, y1) = ((v.y0..v.y1).find(etwas)?, (v.y0..v.y1).rfind(etwas)? + 1);
            let (x, y) = (self.lage.x + x0 - ab, self.lage.y + y0);
            let (nach, masse) = (((x0 - v.x0) as usize, (y0 - v.y0) as usize), ((x1 - x0) as usize, (y1 - y0) as usize));
            (x >= 0 && y >= 0 && x as usize + masse.0 <= p.gw() && y as usize + masse.1 <= p.gh())
                .then(|| (i, Stueck { px: p.px.as_ptr(), b: p.gw(), h: p.gh(), x: x as usize, y: y as usize, nach, masse, mager: None }))
        };
        [teil(0), teil(1)].into_iter().flatten().max_by_key(|(_, q)| q.masse.0)
    }

    /// Womit das Rechteck `r` des Bildschirms (logisch, ganz in der Sicht)
    /// beginnt: das Glas ([`Blaetterer::glas_teil`]) oder eine Seite
    /// ([`Blaetterer::unterlage`]).
    pub(crate) fn teil(&self, r: Clip, da: Bilder<'_>) -> Option<Stueck> {
        let (g, s) = (self.m.clip(r), self.auf_schirm());
        let v = g.verschoben(-s.x0, -s.y0);
        let u = self.unterlage(v, da)?;
        if !u.fertig
            && let Some(q) = self.glas_teil(v)
        {
            return Some(q);
        }
        let p = u.seite.p;
        let (x, y) = (self.lage.x + v.x0 + u.weg, self.lage.y + v.y0);
        let masse = ((v.x1 - v.x0) as usize, (v.y1 - v.y0) as usize);
        (x >= 0 && y >= 0 && x as usize + masse.0 <= p.gw() && y as usize + masse.1 <= p.gh()).then(|| Stueck { px: p.px.as_ptr(), b: p.gw(), h: p.gh(), x: x as usize, y: y as usize, nach: (0, 0), masse, mager: None })
    }

    /// Steht im Rechteck `v` der Sicht mehr als Grund, wenn sie um `d`
    /// gewandert und die neue Seite so weit (`anteil`) erschienen ist?
    fn etwas(&self, v: Clip, lage: (i32, i32), seiten: (Option<&Inhalt>, Option<&Inhalt>)) -> bool {
        self.baender(v, lage, seiten) != 0
    }

    /// Dasselbe für jedes Band zu [`REIHEN`] Reihen: Bit 0 ist das, in dem `v`
    /// beginnt.
    fn baender(&self, v: Clip, (d, anteil): (i32, i32), (alt, neu): (Option<&Inhalt>, Option<&Inhalt>)) -> u32 {
        let (erstes, links) = (v.y0 / REIHEN, d.div_euclid(self.weite));
        let mut aus = 0;
        for k in [links, links + 1] {
            let ab = k * self.weite - d;
            let t = Clip { x0: v.x0.max(ab), x1: v.x1.min(ab + self.b), ..v };
            if t.leer() {
                continue;
            }
            let t = t.verschoben(-ab, 0);
            let (inhalt, da) = match (alt, neu) {
                (Some(i), _) if k == self.alt => (Some(i), 32),
                (_, Some(i)) if k == self.neu && self.neu_da => (Some(i), anteil),
                _ => (None, 0),
            };
            if let Some(i) = inhalt {
                let spalten = felder(t.x0, t.x1);
                let grob = &i.grob[erstes as usize..=((t.y1 - 1) / REIHEN) as usize];
                aus |= grob.iter().enumerate().fold(0, |a, (b, g)| a | u32::from(g & spalten != 0) << b);
            }
            if let Some((wo, _)) = self.leer.filter(|_| da < 32 && self.erlaubt(k)) {
                let r = wo.schnitt(t);
                if !r.leer() {
                    aus |= maske(r.y0 / REIHEN - erstes, (r.y1 - 1) / REIHEN - erstes + 1);
                }
            }
        }
        aus
    }

    /// Für [`Welt::schneiden`]: Wo endet, was bei `x` (logisch, Bildschirm) in
    /// der Sicht beginnt, und wie viele Punkte nach einer geraden Stelle des
    /// Speichers liegt es in der Zeile `y`?
    #[cfg_attr(target_os = "espidf", optimize(size))]
    #[inline(never)]
    pub(crate) fn schnitt(&self, x: i32, y: i32, da: Bilder<'_>) -> (i32, i32) {
        let s = self.auf_schirm();
        let u = self.m.kante(x) - s.x0;
        let (n, rest) = self.auslauf();
        let mut ende = x.max(self.m.logisch(s.x1) - 1) + 1;
        let mut stelle = |v: i32| {
            let e = self.m.logisch(s.x0 + v);
            if e > x {
                ende = ende.min(e);
            }
        };
        let links = self.d.div_euclid(self.weite);
        for k in [links, links + 1] {
            let ab = k * self.weite - self.d;
            // Wo eine Seite beginnt und endet, und die Kanten ihres Bogens
            let bogen = self.bild(k, da).and_then(|b| b.0.inhalt.bogen).or(self.leer.map(|l| l.0)).filter(|b| !b.leer()).map_or([0; 2], |b| [b.x0, b.x1]);
            for v in [0, self.b, bogen[0], bogen[1]] {
                if (1..self.b).contains(&(v + ab)) {
                    // (auf ganze logische Punkte; sie liegt manchmal dazwischen)
                    stelle(v + ab);
                    stelle(v + ab + self.m.kante(1));
                }
            }
        }
        if rest > 0 {
            stelle(n + self.m.kante(1));
            stelle(self.b - n);
        }
        let k = (u + self.d).div_euclid(self.weite);
        // (meist kommt ein Bogen, wie er wandert, alles andere, wie es ruht)
        let (seite, weg) = match self.bild(k, da).filter(|b| b.0.inhalt.bogen.is_some()) {
            Some((b, _)) => (Some(b), self.d - k * self.weite),
            None => (da.alt.or(da.neu), 0),
        };
        let krumm = seite.map_or(0, |Seite { p, .. }| {
            let zeile = (self.m.kante(y) - s.y0 + self.lage.y).max(0) as usize;
            ((p.px.as_ptr() as usize / 2 + zeile * p.gw()) as i32 & 63) + self.lage.x + u + weg
        });
        (ende, krumm)
    }

    /// Die Seiten an ihrer Lage zeichnen; das Fenster liegt in `z` bei
    /// (fx, fy). `geholt`: was von einer der Seiten schon neben dem Ziel liegt
    /// ([`Blaetterer::zweite`]).
    pub(crate) fn zeichnen(&self, z: &mut Zeichner<'_>, (fx, fy): (i32, i32), da: Bilder<'_>, steht: Steht, geholt: Option<(usize, &[u16])>) {
        let (sx, sy) = (self.lage.x, self.lage.y);
        if let (Some(k), Some(Seite { p, .. })) = (self.kopf.filter(|_| self.kopf_anteil > 0), da.neu.filter(|_| self.neu_da && da.alt.is_some())) {
            let (k0, rund) = &self.innen;
            let r = self.m.clip(k).schnitt(*k0);
            z.geraet(|g, l| {
                let (wx, wy) = (l.x(fx), l.y(fy));
                // (die meisten Kacheln liegen ganz in der Sicht)
                let s = g.sichtbar(wx + r.x0, wy + r.y0, r.x1 - r.x0, r.y1 - r.y0).verschoben(-g.ox - wx, -g.oy - wy);
                if s.leer() || s.schnitt(Clip { x0: sx, y0: sy, x1: sx + self.b, y1: sy + self.h }) == s {
                    return;
                }
                for y in s.y0..s.y1 {
                    // (die runden Ecken bleiben, und neben der Sicht: Die
                    // Seiten kommen gleich)
                    let Some((x0, x1)) = rund.teil(y - k0.y0, k0.x1 - k0.x0, (r.x0 - k0.x0, r.x1 - k0.x0)).map(|(a, b)| (a + k0.x0, b + k0.x0)) else { continue };
                    let (a, b) = if (sy..sy + self.h).contains(&y) { (sx, sx + self.b) } else { (x1, x1) };
                    for (von, bis) in [(x0, a.min(x1)), (b.max(x0), x1)] {
                        if von < bis {
                            let ab = y as usize * p.gw();
                            g.zeile_mischen(wx + von, wy + y, &p.px[ab + von as usize..ab + bis as usize], self.kopf_anteil as u32);
                        }
                    }
                }
            });
        }
        z.geraet(|g, l| {
            let (wx, wy) = (l.x(fx), l.y(fy));
            let s = g.sichtbar(wx + sx, wy + sy, self.b, self.h);
            if s.leer() {
                return;
            }
            g.beruehrt = g.beruehrt.vereinigung(s);
            // Die Sicht im Ziel, und was davon gefragt ist. Wo sie auf dem
            // Display liegt, zählt für das Glas
            let (nx, ny) = (g.ox + wx + sx, g.oy + wy + sy);
            let v = s.verschoben(-nx, -ny);
            let (px, gw, null) = (&mut *g.p.px, g.p.w, (nx, ny));
            let mut glas = false;
            let heim = if steht == Steht::Fenster {
                da.alt.or(da.neu)
            } else {
                let u = self.unterlage(v, da);
                if let Some(Unterlage { seite: Seite { p, .. }, weg, .. }) = u.filter(|_| steht == Steht::Nichts) {
                    for y in v.y0..v.y1 {
                        let von = (self.lage.y + y) as usize * p.gw() + (self.lage.x + v.x0 + weg) as usize;
                        let ziel = reihe(px, gw, null, y, v.x0, v.x1);
                        ziel.copy_from_slice(&p.px[von..von + ziel.len()]);
                    }
                }
                if u.is_some_and(|u| u.fertig) {
                    return;
                }
                glas = steht == Steht::Unterlage && self.glas_teil(v).is_some();
                u.map(|u| u.seite)
            };
            self.seiten_zeichnen(px, (gw, null), v, heim.filter(|_| !glas), glas, da, geholt);
        });
    }

    /// Die Seiten in den Teil `v` der Sicht; diese beginnt in `px` (`gw`
    /// Punkte je Reihe) bei `null`. Dort steht schon `heim`, wie es ruht, oder
    /// `glas` ohne alles (sonst nichts).
    ///
    /// (Knapp übersetzt: Die Zeit liegt in den Reihen, die sie ruft.)
    #[cfg_attr(target_os = "espidf", optimize(size))]
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn seiten_zeichnen(&self, px: &mut [u16], (gw, null): (usize, (i32, i32)), v: Clip, heim: Option<Seite<'_>>, glas: bool, da: Bilder<'_>, geholt: Option<(usize, &[u16])>) {
        /// So viele Punkte breit auf einmal
        const FELD: usize = 128;
        type Reihe = [u32; FELD / 32];
        let spalten = |von: i32, bis: i32| -> Reihe { core::array::from_fn(|i| maske(von - 32 * i as i32, bis - 32 * i as i32)) };
        let y_schirm = self.auf_schirm().y0;
        let x_schirm = self.auf_schirm().x0;
        let (n, rest) = self.auslauf();
        // (ohne den Auslauf: Darunter scheint der Grund durch)
        let hart = if rest > 0 { (n, self.b - n) } else { (0, self.b) };
        let deckung = |x: i32| if (hart.0..hart.1).contains(&x) { 32 } else { 32 - kante_anteil(x.min(self.b - 1 - x), n, rest) };
        let links = self.d.div_euclid(self.weite);
        // Wo beginnt sie, was ist von ihr da, was liegt dort bis dahin?
        let seiten = [links, links + 1].map(|k| {
            let seite = self.bild(k, da);
            let leer = self.leer.filter(|_| seite.is_none_or(|s| s.1 < 32) && self.erlaubt(k));
            (k * self.weite - self.d, seite, leer)
        });
        let inhalte = (da.alt.map(|s| s.inhalt), da.neu.map(|s| s.inhalt));
        // Beinahe jede Kachel: reines Glas, eine Seite, die schon daneben liegt
        // (auch wenn sie erst erscheint: Reihe für Reihe dauerten diese acht
        // Bilder am Waveshare 16 statt 13 ms, und je Wisch fiel eines aus)
        if let (true, Some((i, q))) = (glas && hart.0 <= v.x0 && v.x1 <= hart.1, geholt)
            && let ((ab, Some((s, erschienen)), None), (andere, ..)) = (seiten[i], seiten[1 - i])
            && (v.x1 <= andere || v.x0 >= andere + self.b)
            && gw % 8 == 0
            && (px.as_ptr() as usize | q.as_ptr() as usize).is_multiple_of(16)
        {
            return self.seite_am_stueck((Acht::gruppen_mut(px), Acht::gruppen(q)), (gw, null), v, ab, (s.inhalt, erschienen as u32));
        }
        for x in (v.x0..v.x1).step_by(FELD) {
            let bis = (x + FELD as i32).min(v.x1);
            let breit = (bis - x) as usize;
            let worte = breit.div_ceil(32);
            let (ganz, fest) = (spalten(0, bis - x), spalten(hart.0 - x, hart.1 - x));
            let hier = seiten.map(|(ab, ..)| spalten(ab - x, (ab + self.b - x).min(bis - x)));
            // Liegt oder lag in dieser Reihe etwas? (Zwischen den Zeilen einer
            // Seite ist nichts, und die meisten Reihen sind solche)
            let ruht = felder(x, bis);
            let wandert = seiten.map(|(ab, s, _)| (s.map(|s| s.0), felder((x - ab).max(0), (bis - ab).min(self.b))));
            let mut grund = None;
            // (im Auslauf in jeder Reihe dasselbe)
            let mut auslauf = [32u8; FELD];
            if x < hart.0 || bis > hart.1 {
                auslauf.iter_mut().zip(x..bis).for_each(|(a, x)| *a = deckung(x) as u8);
            }
            // Bis zu welcher Reihe lag und liegt hier nichts?
            let (mut geprueft, mut nichts) = (v.y0, false);
            for y in v.y0..v.y1 {
                if y == geprueft {
                    geprueft = (y / REIHEN * REIHEN + REIHEN).min(v.y1);
                    let r = Clip { x0: x, y0: y, x1: bis, y1: geprueft };
                    nichts = (glas || heim.is_some_and(|s| s.inhalt.leer(r))) && !self.etwas(r, (self.d, self.neu_anteil), inhalte);
                }
                if nichts {
                    continue;
                }
                let alt = !glas && heim.is_none_or(|s| s.inhalt.reihen[y as usize] & ruht != 0);
                let da = wandert.map(|(s, f)| s.is_some_and(|s| s.inhalt.reihen[y as usize] & f != 0));
                let papier = seiten.map(|s| s.2.is_some_and(|(wo, _)| (wo.y0..wo.y1).contains(&y)));
                if !(alt || da[0] || da[1] || papier[0] || papier[1]) {
                    continue;
                }
                // (die runden Ecken bleiben beim Fenster)
                let Some((x0, x1)) = self.rund.teil(y, self.b, (x, bis)) else { continue };
                let sicht = if (x0, x1) == (x, bis) { ganz } else { spalten(x0 - x, x1 - x) };
                // Was liegt jetzt hier, und was davon deckt ganz?
                let (mut dort, mut blatt, mut deckt) = ([[0; FELD / 32]; 2], [[0; FELD / 32]; 2], [0; FELD / 32]);
                for (i, (ab, seite, leer)) in seiten.iter().enumerate().filter(|(i, _)| da[*i] || papier[*i]) {
                    let papier = leer.filter(|_| papier[i]).map(|(wo, _)| spalten(wo.x0 + ab - x, wo.x1 + ab - x));
                    if let Some((s, _)) = seite {
                        s.inhalt.worte(y, x - ab, &mut dort[i][..worte]);
                    }
                    for w in 0..worte {
                        let hier = hier[i][w] & sicht[w];
                        dort[i][w] &= hier;
                        if seite.is_some_and(|s| s.1 >= 32) {
                            deckt[w] |= dort[i][w];
                        }
                        if let Some(p) = &papier {
                            blatt[i][w] = p[w] & hier;
                            deckt[w] |= blatt[i][w];
                        }
                    }
                }
                let ziel = reihe(px, gw, null, y, x, bis);
                // Was dort ruhte, ist fort: Grund, wo nichts Neues liegt
                let mut weg = [if alt { u32::MAX } else { 0 }; FELD / 32];
                if let Some(s) = heim.filter(|_| alt) {
                    s.inhalt.worte(y, x, &mut weg);
                }
                for w in 0..FELD / 32 {
                    weg[w] &= sicht[w] & !(deckt[w] & fest[w]);
                }
                if let (Some(a), Some(z)) = (weg.iter().position(|&w| w != 0), weg.iter().rposition(|&w| w != 0)) {
                    let (a, z) = (32 * a + weg[a].trailing_zeros() as usize, 32 * z + 32 - weg[z].leading_zeros() as usize);
                    // (am Stück: Dazwischen steht schon genau dieser Grund,
                    // oder es kommt gleich etwas darüber, das ganz deckt)
                    grund.get_or_insert_with(|| self.unten.reihen(self.glas.clone(), x_schirm + x, breit))(y_schirm + y, a, &mut ziel[a..z]);
                }
                for (i, (ab, seite, leer)) in seiten.iter().enumerate().filter(|(i, _)| da[*i] || papier[*i]) {
                    let am_rand = |von: usize, n: usize| x + (von as i32) < hart.0 || x + (von + n) as i32 > hart.1;
                    if let Some((_, farbe)) = leer {
                        folgen(&blatt[i], &mut |von, n| {
                            let ziel = &mut ziel[von..von + n];
                            if am_rand(von, n) {
                                ziel.iter_mut().zip(&auslauf[von..]).for_each(|(z, &a)| *z = mischen565(*z, *farbe, a.into()));
                            } else {
                                ziel.fill(*farbe);
                            }
                        });
                    }
                    let Some((s, da)) = seite.filter(|_| dort[i].iter().any(|&w| w != 0)) else { continue };
                    // (liegt es schon neben dem Ziel, dann an derselben Stelle)
                    let da_px = geholt.filter(|g| g.0 == i).and_then(|(_, px)| px.get((y + null.1) as usize * gw + (x + null.0) as usize..)?.get(..breit));
                    let (q, ab) = match da_px {
                        Some(q) => (q, 0),
                        None => (&s.p.px[(self.lage.y + y) as usize * s.p.gw()..][..s.p.gw()], self.lage.x + x - ab),
                    };
                    // (nichts am Rand? Dann ist es einfach zu kopieren)
                    if da >= 32 && dort[i].iter().zip(&fest).all(|(d, f)| d & !f == 0) {
                        gesetzte(ziel, &dort[i], q, ab);
                        continue;
                    }
                    folgen(&dort[i], &mut |von, n| {
                        let (ziel, q) = (&mut ziel[von..von + n], &q[(ab + von as i32) as usize..][..n]);
                        if am_rand(von, n) {
                            auslaufen(ziel, q, &auslauf[von..], da as u32);
                        } else if da < 32 {
                            mischen_zeile_genau(ziel, q, da as u32);
                        } else {
                            ziel.copy_from_slice(q);
                        }
                    });
                }
            }
        }
    }
}

impl Blaetterer {
    /// Den `inhalt` einer Seite, die bei `ab` beginnt und zu `da`/32
    /// erschienen ist, aus `q` nach `px`: beide gleich aufgeteilt, `gw` Punkte je Reihe, die Sicht bei `null`.
    /// Reihe für Reihe in Achtergruppen, was nicht dazugehört, bleibt.
    #[inline(never)]
    fn seite_am_stueck(&self, (px, q): (&mut [Acht], &[Acht]), (gw, null): (usize, (i32, i32)), v: Clip, ab: i32, (inhalt, da): (&Inhalt, u32)) {
        let v = Clip { x0: v.x0.max(ab), x1: v.x1.min(ab + self.b), ..v };
        if v.leer() {
            return;
        }
        let spalten = felder(v.x0 - ab, v.x1 - ab);
        for y in v.y0..v.y1 {
            if inhalt.reihen[y as usize] & spalten == 0 {
                continue;
            }
            // (die runden Ecken bleiben beim Fenster)
            let Some((x0, x1)) = self.rund.teil(y, self.b, (v.x0, v.x1)) else { continue };
            // ab der Gruppe, in der x0 liegt
            let vorn = (x0 + null.0) & 7;
            let mut von = x0 - vorn;
            while von < x1 {
                let mut bits = [0; 4];
                inhalt.worte(y, von - ab, &mut bits);
                for (k, w) in (0..).zip(&mut bits) {
                    *w &= maske(x0 - von - 32 * k, x1 - von - 32 * k);
                }
                if bits != [0; 4] {
                    let n = ((x1 - von + 7) as usize / 8).min(16);
                    let g = ((y + null.1) as usize * gw + (von + null.0) as usize) / 8;
                    let (ziel, q, wie) = (&mut px[g..g + n], &q[g..g + n], crate::glas::vektor());
                    if da < 32 {
                        let mut halb = [Acht([0; 8]); 16];
                        halb[..n].copy_from_slice(ziel);
                        (wie.anteil)(&mut halb[..n], q, da);
                        (wie.maskiert)(ziel, &halb[..n], &bits);
                    } else {
                        (wie.maskiert)(ziel, q, &bits);
                    }
                }
                von += 128;
            }
        }
    }
}

/// `q` über `ziel`, je Punkt so weit wie im `auslauf` und `da`/32 davon.
#[inline(never)]
fn auslaufen(ziel: &mut [u16], q: &[u16], auslauf: &[u8], da: u32) {
    ziel.iter_mut().zip(q).zip(auslauf).for_each(|((z, &q), &a)| *z = mischen565(*z, q, da * u32::from(a) / 32));
}

/// Die Punkte `x0..x1` der Reihe `y` einer Sicht, die in `px` (`gw` Punkte je
/// Reihe) bei (nx, ny) beginnt.
fn reihe(px: &mut [u16], gw: usize, (nx, ny): (i32, i32), y: i32, x0: i32, x1: i32) -> &mut [u16] {
    &mut px[(y + ny) as usize * gw..][(x0 + nx) as usize..(x1 + nx) as usize]
}

impl Welt {
    /// Blättert gerade etwas im Fenster von Slot `s`?
    pub(crate) fn blatt_von(&self, s: usize) -> Option<&Blaetterer> {
        self.blaetterer.as_deref().filter(|b| b.slot == s && b.passt(self).is_some() && !self.blatt_ohne_bild(b))
    }

    /// Fehlt für das alte Bild doch der Platz, zeichnet das Programm schon in
    /// das einzige: Dann ist es das Fenster wie eh und je.
    fn blatt_ohne_bild(&self, b: &Blaetterer) -> bool {
        !b.neu_da && !self.altes_bild_davor(b.slot) && self.slots[b.slot].as_ref().is_none_or(|f| f.abgang_offen.is_none())
    }

    /// Bilder dazu: `fenster` = das des Fensters, `neu` = dasselbe, wenn sein
    /// altes davor steht.
    fn blatt_zuordnen<'a>(&'a self, s: usize, fenster: Option<&'a Puffer>, neu: Option<&'a Puffer>) -> Bilder<'a> {
        let (alt, jetzt) = self.blatt_inhalte(s);
        let alt = |p| Some(Seite { p, inhalt: alt? });
        let jetzt = |p| Some(Seite { p, inhalt: jetzt? });
        match self.altes_bild(s) {
            Some(p) => Bilder { alt: alt(p), neu: neu.and_then(jetzt) },
            // (12.1 war schon, aber noch steht darin die alte Seite)
            None if self.slots[s].as_ref().is_some_and(|f| f.abgang_offen.is_some()) => Bilder { alt: fenster.and_then(alt), neu: None },
            None => Bilder { alt: None, neu: fenster.and_then(jetzt) },
        }
    }

    /// Wo auf dem alten und dem neuen Bild etwas ist.
    fn blatt_inhalte(&self, s: usize) -> (Option<&Inhalt>, Option<&Inhalt>) {
        let Some(b) = self.blaetterer.as_deref() else { return (None, None) };
        let passt = |i: &Arc<Inhalt>| i.lage == b.lage;
        (b.inhalt.as_ref().filter(|i| passt(i)).map(|i| &**i), self.slots[s].as_ref().and_then(|f| f.inhalt.as_ref()).filter(|i| passt(i)).map(|i| &**i))
    }

    /// Lage von `blatt` im Fenster von Slot `s`, wenn schon bekannt ist, was
    /// darauf liegt.
    #[cfg_attr(target_os = "espidf", optimize(size))]
    fn blatt_lage(&self, s: usize, blatt: &Blatt) -> Option<Seitenlage> {
        let fz = self.slots[s].as_ref()?;
        let lage = Seitenlage::neu(fz.fenster.as_ref().filter(|f| !f.abgelegt())?, blatt.l, blatt.grund)?;
        fz.inhalt.as_ref().filter(|i| i.lage == lage && i.bogen == blatt.bogen.map(|b| b.wo)).map(|_| lage)
    }

    /// Für ein neues Bild: Wo hat sich durchs Blättern seit dem letzten etwas
    /// geändert? Ruft `dazu` mit jedem Rechteck (logisch, höchstens eine
    /// Kachel `kw` × `kh` und nur so hoch wie nötig), in dem etwas stand oder steht. Liefert, ob es
    /// etwas gab.
    #[cfg_attr(target_os = "espidf", optimize(size))]
    pub(crate) fn blatt_gewandert(&mut self, (kw, kh): (i32, i32), dazu: &mut dyn FnMut(Clip)) -> bool {
        let Some(b) = self.blaetterer.as_deref().filter(|b| b.offen) else { return false };
        let (c, jetzt) = (b.bereich(), (b.d, b.neu_anteil));
        let gilt = self.blatt_von(b.slot).is_some();
        if let Some(vorher) = b.gezeigt.filter(|_| gilt) {
            let (da, s) = (self.blatt_inhalte(b.slot), b.auf_schirm());
            for ky in c.y0.div_euclid(kh)..=(c.y1 - 1).div_euclid(kh) {
                for kx in c.x0.div_euclid(kw)..=(c.x1 - 1).div_euclid(kw) {
                    let k = Clip { x0: kx * kw, y0: ky * kh, x1: (kx + 1) * kw, y1: (ky + 1) * kh }.schnitt(c);
                    let v = b.m.clip(k).schnitt(s).verschoben(-s.x0, -s.y0);
                    if v.leer() {
                        continue;
                    }
                    // Nur so hoch, wie dort etwas steht (zwischen den Zeilen
                    // eines Kalenders ist viel Platz)
                    let baender = b.baender(v, vorher, da) | b.baender(v, jetzt, da);
                    folgen(&[baender], &mut |von, n| {
                        let y = |band: usize| (v.y0 / REIHEN + band as i32) * REIHEN;
                        let lauf = Clip { y0: y(von).max(v.y0), y1: y(von + n).min(v.y1), ..v };
                        dazu(Clip { x0: k.x0, x1: k.x1, ..b.m.clip_logisch(lauf.verschoben(s.x0, s.y0)) }.schnitt(k));
                    });
                }
            }
        } else {
            dazu(c);
        }
        if let Some(b) = &mut self.blaetterer {
            (b.offen, b.gezeigt) = (false, gilt.then_some(jetzt));
        }
        true
    }

    /// Dasselbe für alle, die nicht in Kacheln ausgeben.
    pub(crate) fn blatt_gewandert_ganz(&mut self) -> Option<Clip> {
        let b = self.blaetterer.as_mut().filter(|b| b.offen)?;
        (b.offen, b.gezeigt) = (false, None);
        Some(b.bereich())
    }

    /// Hat sich beim Blättern etwas bewegt, das noch niemand gezeigt hat?
    pub(crate) fn blatt_offen(&self) -> bool {
        self.blaetterer.as_deref().is_some_and(|b| b.offen)
    }

    /// … schon für das ganze Bild gesperrt ([`Welt::fest`]).
    #[cfg_attr(target_os = "espidf", optimize(size))]
    #[inline(never)]
    pub(crate) fn blatt_bilder(&self, s: usize) -> Bilder<'_> {
        // SAFETY: wie in `Welt::bild_da`: gesperrt, solange `fest` gefüllt ist
        let fest = |nr: usize| self.fest.iter().find(|e| e.0 == nr).map(|e| unsafe { &*(e.1 as *const Puffer) });
        self.blatt_zuordnen(s, fest(s), fest(NEU))
    }

    /// Die Seiten `b` im Fenster `f` zeichnen.
    pub(crate) fn blatt_zeichnen(&self, z: &mut Zeichner<'_>, b: &Blaetterer, f: &Fenster, steht: Steht, geholt: Option<(usize, &[u16])>) {
        // (ausserhalb der Bildausgabe hat niemand etwas gesperrt; auf eine
        // halbe Seite wartet auch dort keiner)
        let jetzt = (self.fest.is_empty() && (b.neu_da || !self.altes_bild_davor(b.slot))).then(|| f.bild());
        let da = match jetzt.as_deref() {
            None => self.blatt_bilder(b.slot),
            p => self.blatt_zuordnen(b.slot, p, p),
        };
        b.zeichnen(z, (f.x, f.y), da, steht, geholt);
    }

    /// Das neue Bild, wenn es neben dem alten zu sehen ist.
    pub(crate) fn blatt_neues(&self) -> Option<(usize, fenster::Bild)> {
        let b = self.blaetterer.as_deref().filter(|b| b.neu_da && (b.sichtbar(b.neu) || b.kopf_anteil > 0))?;
        let f = b.passt(self)?;
        self.altes_bild(b.slot)?;
        Some((NEU, f.buf.clone()))
    }

    /// Zeichnet das Programm gerade in das neue Bild, während es zu sehen ist
    /// (`besetzt`: gerade in diesem Augenblick)? Dann bleibt dort stehen, was
    /// schon auf dem Schirm ist.
    pub(crate) fn blatt_in_arbeit(&self, besetzt: bool, jetzt: u64) -> [Clip; 2] {
        let Some((_, b)) = self.blatt_neues().zip(self.blaetterer.as_deref()) else { return [LEER; 2] };
        let zeichnet = |f: &fenster::FadenZ| f.neuzeichnen_seit.is_some_and(|t| jetzt.saturating_sub(t) < NEUZEICHNEN_HALTEN_NS);
        if besetzt || self.slots[b.slot].as_ref().is_some_and(zeichnet) { [b.bereich(), b.kopf_bereich().unwrap_or(LEER)] } else { [LEER; 2] }
    }

    /// Wo die Sicht liegt (Slot, Bildschirm).
    pub(crate) fn blatt_sicht(&self) -> Option<(usize, Clip)> {
        self.blaetterer.as_deref().filter(|b| self.blatt_von(b.slot).is_some()).map(|b| (b.slot, b.bereich()))
    }

    /// In das Fenster in Slot `s` hat jemand gezeichnet, während sein altes
    /// Bild davor steht.
    pub(crate) fn blatt_beruehrt(&mut self, s: usize) {
        let Some(b) = self.blaetterer.as_mut().filter(|b| b.slot == s && b.neu_da) else {
            if let Some(fz) = self.slots[s].as_mut() {
                fz.inhalt = None;
            }
            return;
        };
        // (bis neu gesucht ist, gilt weiter, was dort war)
        MERKEN.store(b.tid, Relaxed);
        (b.veraltet, b.gezeigt) = (true, None);
        if b.sichtbar(b.neu) {
            let r = b.bereich();
            self.markiere(r);
        }
    }

    /// Ist noch Platz für ein zweites Bild des Fensters in Slot `s`?
    fn blatt_platz(&self, s: usize) -> bool {
        let Some((tid, f)) = self.slots[s].as_ref().and_then(|f| Some((f.tid, f.fenster.as_ref()?))) else { return false };
        let Some(n) = mass::display().anzahl(f.w as usize, f.h as usize) else { return false };
        crate::vorrat::liegt_bereit(tid) || crate::abgang::platz_fuer_bild(2 * n)
    }

    /// Das Programm in Slot `s` soll suchen, was auf `blatt` liegt.
    fn blatt_suchen(&mut self, s: usize, blatt: Blatt) {
        if let Some(fz) = self.slots[s].as_mut() {
            (fz.inhalt, fz.blatt_gesucht) = (None, Some(blatt));
            MERKEN.store(fz.tid, Relaxed);
            fenster::wecken();
        }
    }

    /// Ab jetzt wandert `blatt` im Fenster von Slot `s`; false: geht hier
    /// nicht, oder noch nicht ([`merken`]).
    #[cfg_attr(target_os = "espidf", optimize(size))]
    fn blatt_beginnen(&mut self, s: usize, blatt: Blatt, art: Art, t: u64) -> bool {
        let frei = |f: &fenster::FadenZ| f.neuzeichnen_seit.is_none() && !f.redraw;
        if !crate::abgang::an() || self.blaetterer.is_some() || self.einblenden_laeuft(s) || !self.slots[s].as_ref().is_some_and(frei) || !self.blatt_platz(s) {
            return false;
        }
        // (was gerollt ist, gehört so in die Seite: Dann ist dort alles neu)
        let stand = self.aenderungen;
        self.rolle_abbrechen(s);
        if self.aenderungen != stand {
            self.blatt_suchen(s, blatt);
            return false;
        }
        let Some(b) = Blaetterer::neu(self, s, blatt, art, t) else {
            // (hat das Programm seit dem Aufsetzen gezeichnet, gilt nicht
            // mehr, was es sich gemerkt hat: gleich noch einmal)
            if self.slots[s].as_ref().is_some_and(|f| f.blatt_gesucht.is_none()) && self.blatt_lage(s, &blatt).is_none() {
                self.blatt_suchen(s, blatt);
            }
            return false;
        };
        // (ein Übergang, der eben noch lief, ist damit fertig)
        self.abgaenge_weg(s);
        self.blaetterer = Some(Box::new(b));
        true
    }

    /// Ein Finger setzt bei (x, y) auf: Wandern dort Seiten, hält er sie an.
    /// (Stehen sie schon und fehlt nur noch das Programm, ist es ein Tipp wie
    /// jeder andere.)
    #[cfg_attr(target_os = "espidf", optimize(size))]
    pub fn blatt_fassen(&mut self, x: i32, y: i32) -> bool {
        if self.blaetterer.is_none() {
            self.blatt_vorbereiten(x, y);
        }
        self.blaetterer.as_ref().is_some_and(|b| b.ruht().is_none()) && self.blatt_greifen(x, y)
    }

    /// Vielleicht schiebt der Finger gleich eine Seite, oder er tippt auf
    /// „weiter“: Ihr Programm hat jetzt Zeit, [`Inhalt`] zu suchen. (Den gibt
    /// es höchstens einmal.)
    #[cfg_attr(target_os = "espidf", optimize(size))]
    fn blatt_vorbereiten(&mut self, x: i32, y: i32) {
        let zurueck = if x < RAND { self.zurueckblatt().map(|(s, _, b)| (s, b)) } else { None };
        let da = zurueck.or_else(|| {
            let s = self.fenster_bei(x, y)?;
            Some((s, self.slots[s].as_ref()?.blatt?))
        });
        let da = da.filter(|_| crate::abgang::an());
        for s in 0..self.slots.len() {
            if da.is_none_or(|d| d.0 != s)
                && let Some(fz) = self.slots[s].as_mut()
            {
                fz.inhalt = None;
            }
        }
        if let Some((s, blatt)) = da {
            if self.blatt_lage(s, &blatt).is_none() {
                self.blatt_suchen(s, blatt);
            } else if let Some(fz) = self.slots[s].as_ref().filter(|_| !self.blatt_platz(s)) {
                MERKEN.store(fz.tid, Relaxed);
                fenster::wecken();
            }
        }
    }

    #[cfg_attr(target_os = "espidf", optimize(size))]
    fn blatt_greifen(&mut self, x: i32, y: i32) -> bool {
        let hier = |(s, c): (usize, Clip)| (c.x0..c.x1).contains(&x) && (c.y0..c.y1).contains(&y) && self.fenster_bei(x, y) == Some(s);
        let da = self.blatt_sicht().is_some_and(hier);
        if let Some(b) = self.blaetterer.as_mut().filter(|_| da) {
            b.greifen(0.0);
        }
        da
    }

    /// Der Finger hat bei (x, y) aufgesetzt und ist seither um `weg` nach
    /// rechts gezogen (logisch). false: Hier blättert nichts.
    pub fn blatt_ziehen(&mut self, (x, y): (i32, i32), weg: i32, t: u64) -> bool {
        let greift = self.blaetterer.as_ref().is_some_and(|b| matches!(b.bewegung, Bewegung::Finger { .. }));
        if !greift && !self.blatt_greifen(x, y) {
            let Some(s) = self.fenster_bei(x, y).filter(|_| self.kopf_bei(x, y).is_none() && !self.zeichenflaeche_bei(x, y)) else { return false };
            let Some((f, blatt)) = self.slots[s].as_ref().and_then(|fz| Some((fz.fenster.as_ref()?, fz.blatt?))) else { return false };
            let (l, wx, wy) = (blatt.l, x - f.x, y - f.y);
            if !(l.x0..l.x1).contains(&wx) || !(l.y0..l.y1).contains(&wy) || !self.blatt_beginnen(s, blatt, Art::Seiten, t) {
                return false;
            }
            self.leuchten_ende(s);
            if let Some(b) = &mut self.blaetterer {
                b.greifen(0.0);
            }
        }
        self.blatt_finger(weg, t);
        true
    }

    /// Z100: Dasselbe vom linken Rand: Das ganze Fenster unter dem Titel
    /// weicht, dahinter kommt die Ebene davor. false: Dann zeigt es die Blase.
    pub fn blatt_zurueck(&mut self, weg: i32, t: u64) -> bool {
        let Some((s, id, blatt)) = self.zurueckblatt() else { return false };
        if !self.blatt_beginnen(s, blatt, Art::Zurueck(id), t) {
            return false;
        }
        self.leuchten_ende(s);
        if let Some(b) = &mut self.blaetterer {
            b.greifen(0.0);
        }
        self.blatt_finger(weg, t);
        true
    }

    /// Slot und Knopf fürs Zurückgehen, und was dabei weicht.
    fn zurueckblatt(&self) -> Option<(usize, u32, Blatt)> {
        let (s, id) = self.zurueckziel()?;
        let f = self.slots[s].as_ref().and_then(|f| f.fenster.as_ref()).filter(|f| matches!(f.stil, 3 | 4) && f.ebene <= 0)?;
        // (der Rahmen bleibt stehen)
        let ((_, oben), l) = (f.ursprung(&self.skin), f.umriss(self.w).luft + 2);
        Some((s, id, Blatt { l: Clip { x0: l, y0: oben, x1: f.w - l, y1: f.h - l }, kann: (true, false), grund: None, bogen: None }))
    }

    fn blatt_finger(&mut self, neu: i32, t: u64) {
        if let Some(b) = &mut self.blaetterer
            && let Bewegung::Finger { weg, .. } = &mut b.bewegung
        {
            *weg = -neu as f32 * b.m.faktor();
        }
        self.blatt_takt(t, true);
    }

    /// Losgelassen mit dem Tempo `v` (logische Punkte je ms, > 0 = nach
    /// rechts).
    pub fn blatt_los(&mut self, v: f32, t: u64) {
        if let Some(b) = &mut self.blaetterer {
            b.los(-v * b.m.faktor());
        }
        self.blatt_takt(t, false);
    }

    /// [`selbst`]
    fn blatt_selbst(&mut self, s: usize, n: i32) -> bool {
        let jetzt = crate::zeit::nanos();
        let Some(blatt) = self.slots[s].as_ref().and_then(|f| f.blatt) else { return false };
        if n == 0 || self.blaetterer.as_ref().is_some_and(|b| b.slot != s || matches!(b.bewegung, Bewegung::Finger { .. })) {
            return false;
        }
        // (die Zeit der Bewegung kommt von den Gesten: Der erste Takt setzt sie)
        if self.blaetterer.is_none() && !self.blatt_beginnen(s, blatt, Art::Seiten, u64::MAX) {
            return false;
        }
        let Some(b) = &mut self.blaetterer else { return false };
        let ziel = b.bestellt.map_or(b.neu, |o| o.seite) + n;
        let v = if let Bewegung::Feder { v, .. } = b.bewegung { v } else { 0.0 };
        b.von = ziel;
        b.grenzen = (b.grenzen.0.map(|g| g.min(ziel)), b.grenzen.1.map(|g| g.max(ziel)));
        b.bewegung = Bewegung::Feder { ziel, v };
        b.bestellt = Some(Bestellung { seite: ziel, seit: jetzt, geholt: true });
        // (weiter als eine Seite: von gleich daneben)
        let (ab, weit) = (ziel as f32 * b.weite as f32, b.weite as f32);
        if (ab - b.ist).abs() > weit {
            b.ist = ab - (ab - b.ist).signum() * weit;
        }
        // (die Seite, die da steht, rückt gleich im nächsten Bild; bis das
        // Programm die neue zeichnet, vergehen am Waveshare 4 ms)
        self.geaendert();
        fenster::wecken();
        true
    }

    /// Vor jedem Bild: weiterführen, bestellen, abschliessen (`t` in ms).
    /// `zieht`: Der Finger liegt noch auf und schiebt.
    #[cfg_attr(target_os = "espidf", optimize(size))]
    pub fn blatt_takt(&mut self, t: u64, zieht: bool) {
        let Some(b) = &self.blaetterer else { return };
        let s = b.slot;
        let jetzt = crate::zeit::nanos();
        let alt_da = self.altes_bild_davor(s);
        let zu_lange = |o: Bestellung| jetzt.saturating_sub(o.seit) > if o.geholt { GEDULD_NS.1 } else { GEDULD_NS.0 };
        if b.passt(self).is_none() || self.blatt_ohne_bild(b) || b.bestellt.is_some_and(zu_lange) {
            return self.blatt_ende(false);
        }
        let Some(b) = &mut self.blaetterer else { return };
        if !zieht && matches!(b.bewegung, Bewegung::Finger { .. }) {
            // aus dem Finger ist etwas anderes geworden (Zoom)
            b.los(0.0);
        }
        // (K362: Hat das Programm selbst geblättert, ist die Seite schon im
        // ersten Bild einen Bildabstand weit; sonst zeigte es noch nichts)
        let dt = match core::mem::replace(&mut b.t, t) {
            u64::MAX => 16,
            zuletzt => t.saturating_sub(zuletzt).min(50),
        };
        let vorher = (b.d, b.neu_anteil, b.kopf_anteil);
        b.weiter(dt as f32);
        let zusammen = alt_da && b.neu_da;
        if b.neu_da {
            b.neu_anteil = if b.sichtbar(b.neu) { (b.neu_anteil + STUFE).min(32) } else { 32 };
        }
        // Der Titel daneben geht über, sobald klar ist, wohin es geht (halb
        // und halb stünden sonst zwei übereinander, solange der Finger hält)
        let hin = match b.bewegung {
            Bewegung::Feder { ziel, .. } => ziel == b.neu,
            Bewegung::Finger { .. } => (b.ist / b.weite as f32).round() as i32 == b.neu,
        };
        let soll = if zusammen && b.neu != b.alt && hin { 32 } else { 0 };
        b.kopf_anteil += (soll - b.kopf_anteil).clamp(-STUFE, STUFE);
        let kopf = b.kopf_bereich();
        let (seite, titel) = (vorher.0 != b.d || vorher.1 != b.neu_anteil && b.sichtbar(b.neu), vorher.2 != b.kopf_anteil);
        if seite {
            b.offen = true;
            b.bilder += 1;
        }
        // (erst, wenn das auch zu sehen war)
        let fertig = !b.offen && b.ruht().filter(|&k| k == b.neu && b.neu_da && b.bestellt.is_none() && (!zusammen || b.neu_anteil == 32 && (b.kopf.is_none() || b.kopf_anteil == soll))).is_some();
        // Bestellen, was als Nächstes zu sehen ist
        let fehlt = b.fehlt(alt_da);
        let offen = b.bestellt.filter(|o| o.geholt).is_none();
        let bestellen = if offen && !fertig { fehlt.filter(|&k| b.bestellt.is_none_or(|o| o.seite != k)) } else { None };
        // (eine, die das Programm noch nicht kennt und niemand mehr braucht)
        let absagen = offen && b.bestellt.is_some() && fehlt.is_none();
        if absagen {
            b.bestellt = None;
        }
        let mut auftrag = absagen.then_some(0);
        let mut knopf = None;
        if let Some(k) = bestellen {
            b.bestellt = Some(Bestellung { seite: k, seit: jetzt, geholt: false });
            match b.art {
                Art::Zurueck(id) => {
                    // (und wieder vor geht es nicht)
                    b.grenzen = (Some(k), Some(k));
                    knopf = Some(id);
                }
                Art::Seiten => auftrag = Some(k - b.neu),
            }
        }
        if let Some(n) = auftrag
            && let Some(fz) = self.slots[s].as_mut()
        {
            fz.blaettern = n;
            fz.maus_ev |= n != 0;
            fenster::wecken();
        }
        if let Some(id) = knopf {
            self.zurueck_druecken(s, id);
        }
        if seite {
            self.geaendert();
        }
        if let Some(k) = kopf.filter(|_| titel) {
            self.markiere(k);
        }
        if fertig {
            self.blatt_ende(true);
        }
    }

    /// Vorbei. `steht`: Auf dem Schirm ist schon das Bild des Fensters.
    #[cfg_attr(target_os = "espidf", optimize(size))]
    fn blatt_ende(&mut self, steht: bool) {
        let Some(b) = self.blaetterer.take() else { return };
        MESSUNG.1.store(b.seite_nach, Relaxed);
        MESSUNG.0.store(b.bilder.min(0xFFFF) << 16 | ((crate::zeit::nanos().saturating_sub(b.seit) / 1_000_000).min(0xFFFF) as u32), Relaxed);
        GEBLAETTERT.fetch_add(1, Relaxed);
        if let Some(fz) = self.slots.get_mut(b.slot).and_then(Option::as_mut).filter(|f| f.tid == b.tid) {
            fz.blaettern = 0;
        }
        let alt_da = self.altes_bild_davor(b.slot);
        self.abgaenge.retain(|a| a.ueber != Some(b.slot));
        if !steht || b.veraltet {
            let r = self.fenster_rechteck(b.slot);
            return self.markiere(r);
        }
        // Zu sehen sind die Seiten schon so
        if alt_da {
            b.saum().into_iter().for_each(|c| self.markiere(c));
        }
    }

    // ------------------------------------------------- das Programm zeichnet

    /// 12.1: Soll das jetzige Bild des Fensters in Slot `s` stehen bleiben
    /// (Some), oder steht dort schon eins? None: Es blättert nichts.
    #[cfg_attr(target_os = "espidf", optimize(size))]
    pub(crate) fn blatt_zeichnen_beginnt(&mut self, s: usize) -> Option<bool> {
        let alt_da = self.altes_bild_davor(s);
        let b = self.blaetterer.as_mut().filter(|b| b.slot == s)?;
        let seite = b.bestellt.filter(|o| o.geholt).map_or(b.neu, |o| o.seite);
        let behalten = !alt_da || b.neu_da && b.sichtbar(b.neu) && !b.sichtbar(b.alt);
        let inhalt = self.slots[s].as_mut().and_then(|f| if behalten || seite != b.neu { f.inhalt.take() } else { None });
        if behalten && inhalt.is_none() {
            // (für die letzte fehlte der Speicher)
            self.blatt_ende(false);
            return None;
        }
        // (geht es gleich weiter, ist die vorige nun die alte. Zu sehen ist sie
        // schon: Ging dafür das ganze Fenster über, brauchten am Waveshare drei
        // Bilder nacheinander 20 statt 13 ms, K363)
        let saum = (behalten && alt_da && !b.veraltet).then(|| b.saum());
        if behalten {
            // (stand zuletzt nur diese Seite da, gilt noch, was gezeigt ist: Im
            // ersten Bild ging sonst die ganze Sicht über, am Waveshare 14,5 ms,
            // und der Monat kam nach drei statt zwei Bildern)
            let nur_sie = b.alt == b.neu && !b.veraltet;
            (b.alt, b.inhalt) = (b.neu, inhalt);
            (b.kopf_anteil, b.gezeigt) = (0, b.gezeigt.filter(|_| nur_sie));
        }
        // (zeichnet es nur dieselbe Seite neu, steht sie weiter da)
        if behalten || seite != b.neu {
            if !behalten && b.neu_da && b.sichtbar(b.neu) {
                b.gezeigt = None;
            }
            (b.neu_da, b.neu_anteil, b.kopf, b.veraltet) = (false, 0, None, false);
        }
        b.neu = seite;
        if let Some(saum) = saum {
            self.abgaenge.retain(|a| a.ueber != Some(s));
            saum.into_iter().for_each(|c| self.markiere(c));
        } else if behalten && alt_da {
            self.abgaenge_weg(s);
        }
        Some(behalten)
    }

    /// 12.2: Die Seite ist fertig. `kopf`: was sich ausserhalb der Sicht
    /// geändert hat (Fensterkoordinaten).
    #[cfg_attr(target_os = "espidf", optimize(size))]
    pub(crate) fn blatt_gezeichnet(&mut self, s: usize) {
        let blatt = self.slots[s].as_ref().and_then(|f| f.blatt);
        let gesucht = self.slots[s].as_ref().is_some_and(|f| f.inhalt.is_some());
        let Some(b) = self.blaetterer.as_mut().filter(|b| b.slot == s) else { return };
        if !gesucht {
            // (dafür fehlt der Speicher: Dann steht sie eben gleich da)
            return self.blatt_ende(false);
        }
        let neu = !core::mem::replace(&mut b.neu_da, true);
        let (bogen, grenzen) = (blatt.filter(|n| n.l == b.l).and_then(|n| n.bogen), b.grenzen);
        if b.seite_nach == 0 {
            b.seite_nach = (crate::zeit::nanos().saturating_sub(b.seit) / 1_000_000).max(1) as u32;
        }
        if b.bestellt.is_some_and(|o| o.geholt && o.seite == b.neu) {
            b.bestellt = None;
        }
        match blatt.filter(|n| n.l == b.l).map(|b| b.kann) {
            _ if b.art != Art::Seiten => {}
            Some((vor, nach)) => {
                if !vor {
                    b.grenzen.0 = Some(b.neu);
                }
                if !nach {
                    b.grenzen.1 = Some(b.neu);
                }
            }
            // (dort lässt sich nicht mehr blättern: Dabei bleibt es)
            None => b.grenzen = (Some(b.neu), Some(b.neu)),
        }
        // (war der Finger schneller, geht es von weiter draussen zurück)
        if let Bewegung::Feder { ziel, .. } = &mut b.bewegung {
            *ziel = b.grenzen.0.map_or(*ziel, |g| g.max(*ziel));
            *ziel = b.grenzen.1.map_or(*ziel, |g| g.min(*ziel));
        }
        // (war sie schon länger zu sehen, erscheint sie weich. Ein schmaler
        // Streifen, der eben erst kam, nicht: Das sähe niemand, kostete am
        // Waveshare aber fünf Bilder lang 20 statt 13 ms, K363)
        if b.zu_sehen(b.neu) <= b.b / 8 {
            b.neu_anteil = 32;
        }
        if !b.sichtbar(b.neu) {
            b.leer = bogen.and_then(Bogen::leer).filter(|_| b.weite > b.b);
        }
        // (stand sie dort schon, oder steht nun fest, dass keine mehr kommt?)
        if !neu || b.grenzen != grenzen {
            b.gezeigt = None;
        }
        if b.sichtbar(b.neu) {
            b.offen = true;
            self.geaendert();
        }
    }

    pub(crate) fn blatt_kopf(&mut self, s: usize, kopf: Option<Clip>) {
        if let Some(b) = self.blaetterer.as_mut().filter(|b| b.slot == s) {
            b.kopf = kopf.map(|c| mit_ecken(c, b.ohne_rahmen()));
        }
    }

    /// Bereich des Fensters, der gerade blättert (Fensterkoordinaten).
    pub(crate) fn blatt_flaeche(&self, s: usize) -> Option<Clip> {
        self.blaetterer.as_deref().filter(|b| b.slot == s).map(|b| b.l)
    }

    /// Wo beim Blättern nichts zu vergleichen ist: dieser Bereich, der Rahmen
    /// und die runden Ecken. (Die mischen sich mit dem, was vorher dort stand,
    /// und sind nie ganz gleich: Sonst ginge das ganze Fenster über.)
    #[cfg_attr(target_os = "espidf", optimize(size))]
    pub(crate) fn blatt_ruhig(&self, s: usize) -> Vec<Clip> {
        let b = self.blaetterer.as_deref().filter(|b| b.slot == s);
        b.map_or(Vec::new(), |b| {
            let (k, e) = b.ohne_rahmen();
            let (_, _, w, h) = b.lage.fenster;
            let c = |x0, y0, x1, y1| Clip { x0, y0, x1, y1 };
            let (links, rechts) = (k.x0 + e, k.x1 - e);
            vec![b.l, c(0, 0, w, k.y0), c(0, k.y1, w, h), c(0, 0, k.x0, h), c(k.x1, 0, w, h), c(0, 0, links, k.y0 + e), c(rechts, 0, w, k.y0 + e), c(0, k.y1 - e, links, h), c(rechts, k.y1 - e, w, h)]
        })
    }

    /// Das Programm in Slot `s` holt den Knopf `id`: Was es jetzt zeichnet, ist
    /// die Ebene davor (und nicht mehr dieselbe noch einmal).
    pub(crate) fn blatt_geholt(&mut self, s: usize, id: u32) {
        if let Some(b) = self.blaetterer.as_mut().filter(|b| b.slot == s && b.art == Art::Zurueck(id))
            && let Some(o) = &mut b.bestellt
        {
            o.geholt = true;
        }
    }

    /// Das Programm in Slot `s` wartet wieder: Hat es den Auftrag geholt und
    /// nichts gezeichnet, will es nicht.
    pub(crate) fn blatt_wartet(&mut self, s: usize) {
        let zeichnet = self.slots[s].as_ref().is_some_and(|f| f.neuzeichnen_seit.is_some() || !f.gedrueckte_knoepfe.is_empty());
        let Some(b) = self.blaetterer.as_mut().filter(|b| b.slot == s && !zeichnet) else { return };
        if b.bestellt.is_some_and(|o| o.geholt) {
            b.bestellt = None;
            b.grenzen = (Some(b.neu.min(b.alt)), Some(b.neu.max(b.alt)));
            (b.gezeigt, b.offen) = (None, true);
            if let Bewegung::Feder { v, .. } = b.bewegung {
                b.bewegung = Bewegung::Feder { ziel: b.neu, v };
            }
        }
    }
}

/// Was sich neben der Seite geändert hat (`c`), samt den runden Ecken `e` des
/// Fensters `k`: Dort ist nicht verglichen, sie gehen mit ihren Reihen, aber
/// nur auf ihrer Seite. (Steht der Monat oben links, ging im Kalender sonst das
/// ganze Fenster mit, am Waveshare drei Bilder lang 20 statt 13 ms, K363.)
fn mit_ecken(c: Clip, (k, e): (Clip, i32)) -> Clip {
    let mitte = (k.x0 + k.x1) / 2;
    match c.y0 < k.y0 + e || c.y1 > k.y1 - e {
        true => Clip { x0: if c.x0 < mitte { k.x0 } else { c.x0 }, x1: if c.x1 > mitte { k.x1 } else { c.x1 }, ..c },
        false => c,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ecken_gehen_nur_auf_ihrer_seite_mit() {
        let c = |x0, y0, x1, y1| Clip { x0, y0, x1, y1 };
        let k = (c(4, 24, 636, 356), 12);
        // Monat oben links und die Wochen darunter
        assert_eq!(mit_ecken(c(15, 30, 140, 300), k), c(4, 30, 140, 300));
        // rechts, über beide Seiten, und weg von den Ecken
        assert_eq!(mit_ecken(c(500, 100, 600, 350), k), c(500, 100, 636, 350));
        assert_eq!(mit_ecken(c(100, 30, 600, 50), k), c(4, 30, 636, 50));
        assert_eq!(mit_ecken(c(15, 60, 140, 300), k), c(15, 60, 140, 300));
    }
    use std::time::{Duration, Instant};

    /// Liest jemand lange aus einem Fensterbild, zeigt es die Ausgabe trotzdem
    /// gleich, und hinein schreibt erst jemand, wenn beide fertig sind.
    #[test]
    fn ausgabe_liest_mit() {
        let bild = fenster::bild_aus(Puffer { w: 4, h: 2, px: vec![7; 8], mass: Mass::EINS });
        let (liest, fertig) = (AtomicU32::new(0), AtomicU32::new(0));
        std::thread::scope(|s| {
            s.spawn(|| {
                lesend(&bild, |p| {
                    liest.store(1, Relaxed);
                    while liest.load(Relaxed) < 2 {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    assert!(p.px.iter().all(|&c| c == 7), "jemand schrieb hinein");
                });
                fertig.store(1, Relaxed);
            });
            while liest.load(Relaxed) == 0 {
                std::thread::sleep(Duration::from_millis(1));
            }
            let bilder = [(3, bild.clone())];
            let ab = Instant::now();
            let (frei, besetzt) = fenster::bilder_sperren(&bilder);
            assert!(ab.elapsed() < Duration::from_millis(500) && besetzt.is_empty());
            // Der Leser ist fertig, die Ausgabe noch nicht
            liest.store(2, Relaxed);
            std::thread::sleep(Duration::from_millis(50));
            assert_eq!(fertig.load(Relaxed), 0);
            assert!(bild.try_lock().is_err(), "die Sperre ist weg, obwohl die Ausgabe noch liest");
            assert!(frei[0].1.px.iter().all(|&c| c == 7));
            drop(frei);
            bild.lock().unwrap_or_else(|e| e.into_inner()).px.fill(1);
        });
        assert_eq!(fertig.load(Relaxed), 1);
        // Danach geht alles wieder den gewöhnlichen Weg
        assert!(mitlesen(&bild).is_none());
    }
}
