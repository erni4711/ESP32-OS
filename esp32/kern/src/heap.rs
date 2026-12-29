//! Eigener Heap je Programm über einem festen Speicherbereich.
//!
//! - Kleine Blöcke (bis `KLEIN_MAX` Bytes samt Kopf) haben je Grösse eine
//!   eigene Freiliste (LIFO): Belegen und Freigeben ohne Suche, O(1).
//! - Grosse Blöcke: First-Fit nach Adresse (der freie Block mit der
//!   niedrigsten Adresse, der passt), mit Verschmelzen benachbarter freier
//!   Blöcke. Sie liegen in einem nach Adresse sortierten Treap, dessen Knoten
//!   die grösste Blockgrösse ihres Teilbaums kennen (M7, 27.11.): Suchen,
//!   Einfügen und Verschmelzen in O(log n) statt linear – dieselbe
//!   Verteilung wie die frühere sortierte Liste, also nicht mehr Verschnitt.
//!   Die Knoten liegen in den freien Blöcken selbst; die Priorität ist ein
//!   Hash der Adresse (kein Zufall, kein Platz).
//! - Reicht der Platz für einen grossen Block nicht, werden die kleinen
//!   freien Blöcke zurück in die grosse Liste geführt (nach Adresse
//!   sortiert, verschmolzen) und erneut gesucht: nichts geht durch die
//!   Klassen verloren.
//!
//! Vorher (bis 22.11.) gab es nur die eine sortierte Liste: beim Laden einer
//! Wikipedia-Seite im Browser 240 Mio. durchlaufene Knoten (734 je Aufruf),
//! am Board (Liste im PSRAM) über eine Minute nur dafür.
//!
//! Der Verwaltungskopf (`Heap`) liegt am Anfang des Bereichs selbst, damit das
//! Anlegen keinen weiteren Speicher braucht. Wird das Programm beendet, gibt
//! der Kern den ganzen Bereich auf einmal frei – Lecks des Programms bleiben
//! dadurch folgenlos.
//!
//! Blockaufbau: ein Wort Kopf `[b] = Blockgrösse | BELEGT`, gleich dahinter
//! die Nutzfläche. Darum liegt jede Blockgrenze ein Wort vor einer durch
//! `GRAN` teilbaren Adresse. Bei grösserer Ausrichtung beginnt die Nutzfläche
//! später, und davor steht, wo der Block anfängt: `[p - W] = b` (ohne
//! `BELEGT`, so sind beide zu unterscheiden). Freie Blöcke tragen
//! `[b] = Grösse` (ohne `BELEGT`), `[b + W] = nächster`.
//!
//! Bis 26.12. belegte der Kopf 16 Byte und jeder Block ein Vielfaches davon:
//! Eine Webseite besteht aus rund 130 000 Blöcken von meist 8 bis 40 Byte, und
//! im Heap des Browsers (10,5 MB) gingen so über 2 MB verloren.
//!
//! Doppelte Freigabe (Extremtest 07.12.): Das Kennzeichen `BELEGT` im Kopf
//! fehlt einem schon freien Block – `free` lehnt ihn ab, statt ihn ein
//! zweites Mal einzufügen. Vorher hing ein grosser Block dann zweimal im
//! Treap, der Baum bekam einen Kreis und die nächste Suche lief endlos
//! rekursiv bis zum Stapelüberlauf (Browser am PC mit dem Heap des Boards,
//! am Board Abstürze an zufälligen Stellen). Erkannt wird jede Freigabe,
//! deren Block seit der ersten Freigabe nicht neu belegt wurde.
//!
//! Der Bereich kann am Ende schrumpfen und wieder wachsen (Waveshare 25.12.:
//! Der Browser hielt 9 MB und benutzte 2,6; daneben startete nicht einmal der
//! Rechner). First-Fit füllt von unten, der ungenutzte Rest liegt also oben.
//! Braucht ihn jemand anderes, geht er an den Pool ([`Heap::abgeben`]); fehlt
//! er dem Programm später selbst, nimmt `alloc` ihn zurück, soweit er noch
//! frei ist ([`Heap::wachsen`]). Beides geschieht unter der Sperre des Heaps,
//! darunter nur noch die des Pools.

use crate::bereichspool as pool;
use core::cell::UnsafeCell;
use core::ptr;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

const W: usize = core::mem::size_of::<usize>();
/// Ausrichtung jeder Nutzfläche und Raster der Blockgrössen.
const GRAN: usize = 2 * W;
/// Kleinster Block: Er muss frei einen [`Knoten`] fassen.
const MIN_BLOCK: usize = 2 * GRAN;
/// Grösste Blockgrösse (samt Kopf) mit eigener Freiliste.
const KLEIN_MAX: usize = 1024;
/// Anzahl Grössenklassen (Index = Blockgrösse / GRAN).
const KLASSEN: usize = KLEIN_MAX / GRAN + 1;

#[repr(C)]
struct Frei {
    groesse: usize,
    next: *mut Frei,
}

/// Freier grosser Block im Treap: Grösse, Kinder (kleinere / grössere
/// Adressen), grösste Grösse im Teilbaum. 4 Wörter = `MIN_BLOCK` auf 64 Bit.
#[repr(C)]
struct Knoten {
    groesse: usize,
    links: *mut Knoten,
    rechts: *mut Knoten,
    max: usize,
}

const _: () = assert!(core::mem::size_of::<Knoten>() <= MIN_BLOCK);

/// Kennzeichen „belegt“ im Kopfwort eines Blocks (Blockgrössen sind
/// Vielfache von `GRAN`, Bit 0 ist sonst immer 0). Die obersten vier Bits
/// halten Zahlen und Text aus den Daten eines Programms auseinander von einem
/// Kopf: Ein falscher Zeiger soll auffallen.
const BELEGT: usize = 0xA << (usize::BITS - 4) | 1;
const KENNUNG: usize = 0xF << (usize::BITS - 4) | (GRAN - 1);

/// Prüfläufe am PC: Freigegebenes wird unbrauchbar gemacht, damit auffällt,
/// wer es noch benutzt.
#[cfg(not(target_os = "espidf"))]
pub static TEST_GIFT: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
/// Prüfläufe am PC: Von so vielen Anfragen eines C-Programms scheitert eine
/// (0: keine).
#[cfg(not(target_os = "espidf"))]
pub static TEST_AUSFALL: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

/// Soll diese Anfrage scheitern ([`TEST_AUSFALL`])? Mal eine einzelne, mal
/// eine Weile lang alle grösseren.
#[cfg(not(target_os = "espidf"))]
pub(crate) fn test_ausfall(groesse: usize) -> bool {
    static Z: AtomicUsize = AtomicUsize::new(0);
    static NOCH: AtomicUsize = AtomicUsize::new(0);
    let rate = TEST_AUSFALL.load(Ordering::Relaxed);
    if rate == 0 {
        return false;
    }
    let mut z = Z.load(Ordering::Relaxed) as u32;
    if z == 0 {
        z = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.subsec_nanos()) | 1;
    }
    z ^= z << 13;
    z ^= z >> 17;
    z ^= z << 5;
    Z.store(z as usize, Ordering::Relaxed);
    let noch = NOCH.load(Ordering::Relaxed);
    if noch > 0 {
        NOCH.store(noch - 1, Ordering::Relaxed);
        return groesse > (noch & 0xFF);
    }
    if (z as usize).is_multiple_of(rate) {
        if (z >> 24) & 3 == 0 {
            NOCH.store((z >> 16) as usize & 0x7FF, Ordering::Relaxed);
        }
        return true;
    }
    false
}

/// Abgelehnte Freigaben aller Heaps (doppelt oder kein belegter Block).
static ABGELEHNT: AtomicUsize = AtomicUsize::new(0);

/// Anzahl abgelehnter Freigaben seit dem Start (Prüfung in Tests).
pub fn abgelehnte_freigaben() -> usize {
    ABGELEHNT.load(Ordering::Relaxed)
}

fn prio(k: *mut Knoten) -> u32 {
    ((k as usize as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 32) as u32
}

/// Ein besuchter Knoten (Messung, siehe [`zaehler`]).
fn schritt() {
    SCHRITTE.fetch_add(1, Ordering::Relaxed);
}

/// # Safety
/// `k` null oder ein gültiger Knoten.
unsafe fn max_von(k: *mut Knoten) -> usize {
    if k.is_null() { 0 } else { unsafe { (*k).max } }
}

/// # Safety
/// `k` gültig, Kinder null oder gültig.
unsafe fn neu_rechnen(k: *mut Knoten) {
    unsafe { (*k).max = (*k).groesse.max(max_von((*k).links)).max(max_von((*k).rechts)) };
}

/// Teilt nach Adresse: (Knoten < `a`, Knoten >= `a`).
///
/// # Safety
/// Baum gültig.
unsafe fn teilen(k: *mut Knoten, a: usize) -> (*mut Knoten, *mut Knoten) {
    if k.is_null() {
        return (ptr::null_mut(), ptr::null_mut());
    }
    schritt();
    // SAFETY: laut Vertrag.
    unsafe {
        if (k as usize) < a {
            let (l, r) = teilen((*k).rechts, a);
            (*k).rechts = l;
            neu_rechnen(k);
            (k, r)
        } else {
            let (l, r) = teilen((*k).links, a);
            (*k).links = r;
            neu_rechnen(k);
            (l, k)
        }
    }
}

/// Verbindet zwei Bäume; alle Adressen in `a` liegen vor denen in `b`.
///
/// # Safety
/// Beide Bäume gültig und disjunkt.
unsafe fn verbinden(a: *mut Knoten, b: *mut Knoten) -> *mut Knoten {
    if a.is_null() {
        return b;
    }
    if b.is_null() {
        return a;
    }
    schritt();
    // SAFETY: laut Vertrag.
    unsafe {
        if prio(a) > prio(b) {
            (*a).rechts = verbinden((*a).rechts, b);
            neu_rechnen(a);
            a
        } else {
            (*b).links = verbinden(a, (*b).links);
            neu_rechnen(b);
            b
        }
    }
}

/// Trennt den Knoten mit der höchsten Adresse ab: (Rest, Knoten).
///
/// # Safety
/// Baum gültig, nicht leer.
unsafe fn letzten_abtrennen(k: *mut Knoten) -> (*mut Knoten, *mut Knoten) {
    schritt();
    // SAFETY: laut Vertrag.
    unsafe {
        if (*k).rechts.is_null() {
            let rest = (*k).links;
            (*k).links = ptr::null_mut();
            neu_rechnen(k);
            return (rest, k);
        }
        let (rest, letzter) = letzten_abtrennen((*k).rechts);
        (*k).rechts = rest;
        neu_rechnen(k);
        (k, letzter)
    }
}

/// Trennt den Knoten mit der niedrigsten Adresse ab: (Knoten, Rest).
///
/// # Safety
/// Baum gültig, nicht leer.
unsafe fn ersten_abtrennen(k: *mut Knoten) -> (*mut Knoten, *mut Knoten) {
    schritt();
    // SAFETY: laut Vertrag.
    unsafe {
        if (*k).links.is_null() {
            let rest = (*k).rechts;
            (*k).rechts = ptr::null_mut();
            neu_rechnen(k);
            return (k, rest);
        }
        let (erster, rest) = ersten_abtrennen((*k).links);
        (*k).links = rest;
        neu_rechnen(k);
        (erster, k)
    }
}

/// Knoten mit der niedrigsten Adresse, dessen Grösse mindestens `n` ist.
///
/// # Safety
/// Baum gültig.
unsafe fn finden(mut k: *mut Knoten, n: usize) -> *mut Knoten {
    // SAFETY: laut Vertrag.
    unsafe {
        if max_von(k) < n {
            return ptr::null_mut();
        }
        loop {
            schritt();
            if max_von((*k).links) >= n {
                k = (*k).links;
            } else if (*k).groesse >= n {
                return k;
            } else {
                k = (*k).rechts;
            }
        }
    }
}

/// Knoten im Baum zählen.
///
/// # Safety
/// Baum gültig.
unsafe fn zaehlen_im_baum(k: *mut Knoten) -> usize {
    if k.is_null() { 0 } else { unsafe { 1 + zaehlen_im_baum((*k).links) + zaehlen_im_baum((*k).rechts) } }
}

/// So viel behält ein Programm, das Platz abgibt, am Ende am Stück frei …
const HALTEN_STUECK: usize = 1536 * 1024;
/// … und insgesamt (unter 2 MB lädt der Browser keine Bilder mehr:
/// `NS_BILD_RESERVE`).
const HALTEN_FREI: usize = 2560 * 1024;
/// Abgegeben wird in Vielfachen davon (und von [`pool::AUSRICHTUNG`]).
const ABGEBEN_STUFE: usize = 64 * 1024;
/// So viel mehr als nötig nimmt ein Heap, der wieder wächst: Nicht jede
/// Belegung soll den Pool fragen.
const WACHSEN_VORRAT: usize = 512 * 1024;

/// Heap über einem festen Bereich. Thread-sicher (kurze Spin-Sperre).
pub struct Heap {
    arena_start: usize,
    /// Ende des Bereichs. Geändert nur unter `sperre`; gelesen auch ohne: Wo
    /// ein belegter Block liegt, verschiebt es sich nicht über ihn hinweg.
    arena_ende: AtomicUsize,
    /// Ende beim Anlegen: Weiter wächst der Bereich nie.
    arena_voll: usize,
    /// So viele Fäden rechnen gerade mit dem Platz ([`Heap::halten`]).
    gehalten: AtomicU32,
    /// Zuletzt hatte das Programm viel vor (Hundertstel, 0: noch nie;
    /// [`Heap::arbeitet`]).
    gearbeitet: AtomicU32,
    /// grosse freie Blöcke: Treap nach Adresse, verschmolzen (M7)
    frei: UnsafeCell<*mut Knoten>,
    /// kleine freie Blöcke je Grösse
    klassen: UnsafeCell<[*mut Frei; KLASSEN]>,
    /// Ein Bit je Klasse: 0 = sie ist sicher leer.
    gefuellt: UnsafeCell<[u32; KLASSEN.div_ceil(32)]>,
    /// So viele Blöcke liegen in den Klassen.
    kleine: UnsafeCell<usize>,
    belegt: AtomicUsize,
    spitze: AtomicUsize,
    #[cfg(feature = "hati-memory-stats")]
    stapel_belegt: AtomicUsize,
    #[cfg(feature = "hati-memory-stats")]
    heap_belegt: AtomicUsize,
    #[cfg(feature = "hati-memory-stats")]
    heap_spitze: AtomicUsize,
    sperre: AtomicBool,
    /// Q3: verworfen (Zwangsbeenden, während die Sperre gesetzt war): Belegen
    /// liefert null, Freigeben tut nichts – der Bereich geht als Ganzes an
    /// den Pool zurück, niemand wartet mehr auf die Sperre.
    verworfen: AtomicBool,
    /// Faden (Kontext-Zeiger), der die Sperre zuletzt nahm (Diagnose).
    halter: AtomicUsize,
    /// Y2: Notreserve des Programms (Block in dieser Arena, 0 = keine) –
    /// siehe [`Heap::notreserve_anlegen`].
    notreserve: AtomicUsize,
    /// Y2: wie oft die Notreserve schon freigegeben wurde.
    notreserve_benutzt: AtomicUsize,
}

// SAFETY: Zugriff auf `frei` und `klassen` nur unter `sperre`.
unsafe impl Sync for Heap {}
// SAFETY: wie oben.
unsafe impl Send for Heap {}

/// Messung (alle Heaps): Aufrufe von alloc/free und durchlaufene Knoten
/// der Freiliste – zeigt, wie teuer die Suche ist.
static AUFRUFE: AtomicUsize = AtomicUsize::new(0);
static SCHRITTE: AtomicUsize = AtomicUsize::new(0);

/// (Aufrufe, Schritte) seit dem Start bzw. dem letzten Zurücksetzen.
pub fn zaehler(zuruecksetzen: bool) -> (usize, usize) {
    if zuruecksetzen {
        (AUFRUFE.swap(0, Ordering::Relaxed), SCHRITTE.swap(0, Ordering::Relaxed))
    } else {
        (AUFRUFE.load(Ordering::Relaxed), SCHRITTE.load(Ordering::Relaxed))
    }
}

const fn align_up(x: usize, a: usize) -> usize {
    (x + a - 1) & !(a - 1)
}

const fn align_down(x: usize, a: usize) -> usize {
    x & !(a - 1)
}

/// Blockgrösse, die sicher reicht: Kopf und Nutzfläche auf `GRAN` gerundet,
/// Ausgleich für die Ausrichtung (bei `GRAN` keiner – dann genau dieselbe Wahl
/// wie First-Fit). None: Überlauf (malloc(-1)), passt nicht.
fn noetig(groesse: usize, align: usize) -> Option<usize> {
    (groesse.checked_add(W + GRAN - 1)? & !(GRAN - 1)).checked_add(align - GRAN)
}

/// Kleinste Bereichsgrösse, in der ein Heap mit Nutzfläche Platz hat.
pub const MIN_BEREICH: usize = core::mem::size_of::<Heap>() + 4 * GRAN + MIN_BLOCK;

impl Heap {
    /// Legt einen Heap über `[basis, basis + laenge)` an.
    ///
    /// # Safety
    /// Der Bereich muss gültig, beschreibbar, exklusiv und mindestens
    /// `MIN_BEREICH` gross sein und so lange leben wie der zurückgegebene Heap.
    pub unsafe fn anlegen(basis: *mut u8, laenge: usize) -> *const Heap {
        let kopf = align_up(basis as usize, core::mem::align_of::<Heap>().max(GRAN));
        let start = align_up(kopf + core::mem::size_of::<Heap>(), GRAN) + W;
        let ende = align_down(basis as usize + laenge, GRAN);
        assert!(ende > start && ende - start >= MIN_BLOCK + W, "Heap-Bereich zu klein");
        let erster = start as *mut Knoten;
        // SAFETY: Bereich laut Vertrag gültig und exklusiv.
        unsafe {
            (*erster).groesse = ende - W - start;
            (*erster).links = ptr::null_mut();
            (*erster).rechts = ptr::null_mut();
            (*erster).max = ende - W - start;
            let h = kopf as *mut Heap;
            h.write(Heap {
                arena_start: start,
                arena_ende: AtomicUsize::new(ende),
                arena_voll: ende,
                gehalten: AtomicU32::new(0),
                gearbeitet: AtomicU32::new(0),
                frei: UnsafeCell::new(erster),
                klassen: UnsafeCell::new([ptr::null_mut(); KLASSEN]),
                gefuellt: UnsafeCell::new([0; KLASSEN.div_ceil(32)]),
                kleine: UnsafeCell::new(0),
                belegt: AtomicUsize::new(0),
                spitze: AtomicUsize::new(0),
                #[cfg(feature = "hati-memory-stats")]
                stapel_belegt: AtomicUsize::new(0),
                #[cfg(feature = "hati-memory-stats")]
                heap_belegt: AtomicUsize::new(0),
                #[cfg(feature = "hati-memory-stats")]
                heap_spitze: AtomicUsize::new(0),
                sperre: AtomicBool::new(false),
                verworfen: AtomicBool::new(false),
                halter: AtomicUsize::new(0),
                notreserve: AtomicUsize::new(0),
                notreserve_benutzt: AtomicUsize::new(0),
            });
            h
        }
    }

    /// Sperre nehmen; false = Heap verworfen (dann ohne Sperre zurück).
    fn sperren(&self) -> bool {
        let mut runden = 0u32;
        while self
            .sperre
            .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            if self.verworfen.load(Ordering::Acquire) {
                return false;
            }
            runden += 1;
            if runden < 64 {
                core::hint::spin_loop();
            } else if runden % 16 == 0 {
                // Halter evtl. auf demselben Kern mit tieferer Priorität: kurz schlafen.
                std::thread::sleep(std::time::Duration::from_millis(1));
            } else {
                std::thread::yield_now();
            }
        }
        if self.verworfen.load(Ordering::Acquire) {
            self.entsperren();
            return false;
        }
        self.halter.store(crate::prozess::faden() as usize, Ordering::Relaxed);
        true
    }

    /// Sperre nehmen und nicht mehr hergeben (Tests).
    #[cfg(not(target_os = "espidf"))]
    pub(crate) fn sperre_halten_test(&self) {
        assert!(self.sperren());
    }

    /// Heap verwerfen (Zwangsbeenden: ein angehaltener Faden kann die
    /// Sperre halten). Danach liefert `alloc` null und `free` tut nichts.
    pub fn verwerfen(&self) {
        self.verworfen.store(true, Ordering::Release);
    }

    /// Wurde der Heap verworfen?
    pub fn ist_verworfen(&self) -> bool {
        self.verworfen.load(Ordering::Acquire)
    }

    /// Kontext des Fadens, der die Sperre zuletzt nahm (0 = keiner).
    pub fn sperre_halter(&self) -> usize {
        self.halter.load(Ordering::Relaxed)
    }

    fn entsperren(&self) {
        self.sperre.store(false, Ordering::Release);
    }

    fn zaehlen(&self, schritte: usize) {
        AUFRUFE.fetch_add(1, Ordering::Relaxed);
        SCHRITTE.fetch_add(schritte, Ordering::Relaxed);
    }

    /// Belegt `groesse` Bytes mit Ausrichtung `align` (Zweierpotenz). Null, wenn voll.
    pub fn alloc(&self, groesse: usize, align: usize) -> *mut u8 {
        self.alloc_art(groesse, align, false)
    }

    pub(crate) fn alloc_stapel(&self, groesse: usize, align: usize) -> *mut u8 {
        self.alloc_art(groesse, align, true)
    }

    fn alloc_art(&self, groesse: usize, align: usize, stapel: bool) -> *mut u8 {
        let align = align.max(GRAN);
        let groesse = groesse.max(MIN_BLOCK - W);
        if !self.sperren() {
            return ptr::null_mut();
        }
        // SAFETY: Freilisten nur unter Sperre, Knoten liegen in der Arena.
        let p = unsafe {
            // kleiner Block ohne besondere Ausrichtung: aus seiner Klasse
            let klein = noetig(groesse, align).filter(|&s| align == GRAN && s <= KLEIN_MAX);
            let mut p = ptr::null_mut();
            if let Some(s) = klein {
                let liste = &mut (*self.klassen.get())[s / GRAN];
                let mut blk = *liste;
                if !blk.is_null() {
                    *liste = (*blk).next;
                    *self.kleine.get() -= 1;
                } else {
                    blk = self.klasse_suchen(s + MIN_BLOCK);
                }
                if !blk.is_null() {
                    let b = blk as usize;
                    let s = self.belegen(b, (*blk).groesse, b + s);
                    let neu = self.belegt.fetch_add(s, Ordering::Relaxed) + s;
                    self.spitze.fetch_max(neu, Ordering::Relaxed);
                    self.zaehlen(0);
                    p = (b + W) as *mut u8;
                }
            }
            if p.is_null() {
                p = self.gross_suchen(groesse, align);
            }
            if p.is_null() && self.zusammenfuehren() {
                p = self.gross_suchen(groesse, align);
            }
            if p.is_null() && self.wachsen(groesse, align) {
                p = self.gross_suchen(groesse, align);
            }
            p
        };
        #[cfg(feature = "hati-memory-stats")]
        if !p.is_null() {
            if stapel {
                // SAFETY: p is the live block just allocated under the heap lock.
                let b = unsafe { Self::anfang(p as usize) };
                let size = unsafe { *(b as *const usize) & !KENNUNG };
                self.stapel_belegt.fetch_add(size, Ordering::Relaxed);
            }
            self.heap_spitze_aktualisieren();
        }
        #[cfg(not(feature = "hati-memory-stats"))]
        let _ = stapel;
        self.entsperren();
        p
    }

    #[cfg(feature = "hati-memory-stats")]
    fn heap_spitze_aktualisieren(&self) {
        let belegung = self.belegt.load(Ordering::Relaxed);
        let stapel = self.stapel_belegt.load(Ordering::Relaxed);
        let heap = belegung.saturating_sub(stapel);
        self.heap_spitze.fetch_max(heap, Ordering::Relaxed);
        self.heap_belegt.store(heap, Ordering::Relaxed);
    }

    /// Kleiner freier Block ab `ab` Bytes, der knappste zuerst: Kleines, das
    /// bleibt, füllt zuerst die Lücken, die Kleines hinterliess. (Bis 27.12.
    /// schnitt es jeder Block aus dem grossen Stück: Beim Laden grosser
    /// Seiten lag am Ende 1 MB frei, das längste Stück aber mass 3 KB.)
    ///
    /// # Safety
    /// Nur unter Sperre.
    unsafe fn klasse_suchen(&self, ab: usize) -> *mut Frei {
        let mut i = ab / GRAN;
        // SAFETY: laut Vertrag unter Sperre.
        let (klassen, gefuellt) = unsafe { (&mut *self.klassen.get(), &mut *self.gefuellt.get()) };
        while i < KLASSEN {
            let w = gefuellt[i / 32] >> (i % 32);
            if w == 0 {
                i = (i / 32 + 1) * 32;
                continue;
            }
            i += w.trailing_zeros() as usize;
            let blk = klassen[i];
            if !blk.is_null() {
                // SAFETY: Blöcke der Klassen liegen frei in der Arena.
                klassen[i] = unsafe { (*blk).next };
                // SAFETY: unter Sperre.
                unsafe { *self.kleine.get() -= 1 };
                return blk;
            }
            gefuellt[i / 32] &= !(1 << (i % 32));
        }
        ptr::null_mut()
    }

    /// Freien Block ab `b` in seine Klasse legen.
    ///
    /// # Safety
    /// Nur unter Sperre; `[b, b + s)` steht in keiner Freiliste.
    unsafe fn klein_einfuegen(&self, b: usize, s: usize) {
        let neu = b as *mut Frei;
        let i = s / GRAN;
        // SAFETY: laut Vertrag.
        unsafe {
            let liste = &mut (*self.klassen.get())[i];
            (*neu).groesse = s;
            (*neu).next = *liste;
            *liste = neu;
            (*self.gefuellt.get())[i / 32] |= 1 << (i % 32);
            *self.kleine.get() += 1;
        }
    }

    /// First-Fit nach Adresse im Baum.
    ///
    /// # Safety
    /// Nur unter Sperre.
    unsafe fn gross_suchen(&self, groesse: usize, align: usize) -> *mut u8 {
        let Some(noetig) = noetig(groesse, align) else {
            self.zaehlen(0);
            return ptr::null_mut();
        };
        // SAFETY: laut Vertrag unter Sperre; Knoten in der Arena.
        let p = unsafe {
            let wurzel = self.frei.get();
            let blk = finden(*wurzel, noetig);
            if blk.is_null() {
                ptr::null_mut()
            } else {
                let b = blk as usize;
                let s = (*blk).groesse;
                // aus dem Baum nehmen
                let (l, r) = teilen(*wurzel, b);
                let (_, r) = ersten_abtrennen(r);
                *wurzel = verbinden(l, r);
                let p = align_up(b + W, align);
                let ende = align_up(p + groesse + W, GRAN) - W;
                // (vor dem Kopf: Ohne Ausgleich ist es dasselbe Wort)
                *((p - W) as *mut usize) = b;
                let nutz = self.belegen(b, s, ende);
                let neu = self.belegt.fetch_add(nutz, Ordering::Relaxed) + nutz;
                self.spitze.fetch_max(neu, Ordering::Relaxed);
                p as *mut u8
            }
        };
        AUFRUFE.fetch_add(1, Ordering::Relaxed);
        p
    }

    /// Von den freien `s` Bytes ab `b` gehört `[b, ende)` ab jetzt zu einem
    /// belegten Block, der Rest bleibt frei. So gross ist der Block.
    ///
    /// # Safety
    /// Nur unter Sperre; `[b, b + s)` steht in keiner Freiliste.
    unsafe fn belegen(&self, b: usize, s: usize, ende: usize) -> usize {
        let rest = b + s - ende;
        // SAFETY: laut Vertrag.
        unsafe {
            let nutz = if rest < MIN_BLOCK {
                s
            } else {
                if rest <= KLEIN_MAX {
                    // kleiner Rest: in seine Klasse
                    self.klein_einfuegen(ende, rest);
                } else {
                    self.gross_einfuegen(ende, rest);
                }
                ende - b
            };
            *(b as *mut usize) = nutz | BELEGT;
            nutz
        }
    }

    /// Den Block hinter `p` an Ort und Stelle auf `groesse` Bytes bringen:
    /// Reicht er schon oder liegt genug Freies dahinter, bleibt der Inhalt, wo
    /// er ist. false: Er muss umziehen. (Umziehen kostet die Kopie, und
    /// solange liegen beide Blöcke da: Eine Seite von 1 MB brauchte 2.)
    ///
    /// # Safety
    /// `p` liegt in der Arena dieses Heaps und gehört dem Aufrufer.
    pub unsafe fn vergroessern(&self, p: *mut u8, groesse: usize) -> bool {
        // SAFETY: laut Vertrag in der Arena.
        let Some((b, s)) = (unsafe { self.kopf(p as usize) }) else { return false };
        let Some(ende) = (p as usize).checked_add(groesse).and_then(|e| e.checked_add(W)?.checked_next_multiple_of(GRAN)) else { return false };
        let ende = ende - W;
        let nach = b + s;
        if ende <= nach {
            return true;
        }
        if !self.sperren() {
            return false;
        }
        // SAFETY: unter Sperre; am Ende eines Blocks beginnt der nächste oder
        // die Arena ist zu Ende. Freie Blöcke über KLEIN_MAX stehen im Baum.
        let da = unsafe {
            let sn = if nach + W < self.ende() { *(nach as *const usize) } else { BELEGT };
            let da = sn & BELEGT == 0 && sn > KLEIN_MAX && ende <= nach + sn;
            if da {
                let wurzel = self.frei.get();
                let (l, r) = teilen(*wurzel, nach);
                let (_, r) = ersten_abtrennen(r);
                *wurzel = verbinden(l, r);
                let dazu = self.belegen(b, s + sn, ende) - s;
                let neu = self.belegt.fetch_add(dazu, Ordering::Relaxed) + dazu;
                self.spitze.fetch_max(neu, Ordering::Relaxed);
                #[cfg(feature = "hati-memory-stats")]
                self.heap_spitze_aktualisieren();
            }
            da
        };
        self.entsperren();
        da
    }

    /// Den Block hinter `p` auf `groesse` Bytes kürzen; liefert, wo er danach
    /// liegt. Passt er weiter vorn in eine Lücke, zieht er dorthin: So bleibt
    /// hinten Platz am Stück (ein Bild braucht zum Auspacken bis zu 2 MB).
    /// Nur bei grossen Blöcken, die mindestens 256 Bytes hergeben: Kleinere
    /// Reste zerstückelten den Heap mehr, als sie brächten. (Nicht für mehr
    /// als 16 Bytes Ausrichtung.)
    /// (Der Browser holt jede Datei in einen Puffer mit 64 KB Vorrat und
    /// kürzt ihn am Schluss. Das tat nichts, und eine Seite mit 60 kleinen
    /// Bildern belegte fast 4 MB zu viel.)
    ///
    /// # Safety
    /// Wie [`Self::vergroessern`].
    pub unsafe fn verkleinern(&self, p: *mut u8, groesse: usize) -> *mut u8 {
        // SAFETY: laut Vertrag in der Arena.
        let Some((b, s)) = (unsafe { self.kopf(p as usize) }) else { return p };
        let Some(ende) = (p as usize).checked_add(groesse).and_then(|e| e.checked_add(W)?.checked_next_multiple_of(GRAN)) else { return p };
        let ende = (ende - W).max(b + MIN_BLOCK);
        if s <= KLEIN_MAX || ende + 256 > b + s {
            return p;
        }
        // (nicht über `alloc`: Dafür soll der Heap nicht wachsen)
        let mut q = ptr::null_mut();
        if self.sperren() {
            // SAFETY: unter Sperre.
            q = unsafe { self.gross_suchen(groesse.max(MIN_BLOCK - W), if p as usize % 16 == 0 { 16 } else { GRAN }) };
            #[cfg(feature = "hati-memory-stats")]
            if !q.is_null() { self.heap_spitze_aktualisieren(); }
            self.entsperren();
        }
        if !q.is_null() {
            let weiter_vorn = q < p;
            // SAFETY: beide Blöcke sind belegt und überlappen sich nicht;
            // jeder fasst `groesse` Bytes. Der, den keiner mehr braucht, geht.
            unsafe {
                if weiter_vorn {
                    ptr::copy_nonoverlapping(p, q, groesse);
                }
                self.free(if weiter_vorn { p } else { q });
            }
            if weiter_vorn {
                return q;
            }
        }
        if !self.sperren() {
            return p;
        }
        // SAFETY: unter Sperre; der Block gehört dem Aufrufer und steht in
        // keiner Freiliste.
        let weg = unsafe { s - self.belegen(b, s, ende) };
        self.belegt.fetch_sub(weg, Ordering::Relaxed);
        #[cfg(feature = "hati-memory-stats")]
        self.heap_spitze_aktualisieren();
        self.entsperren();
        p
    }

    /// Block `[b, b + s)` in den Baum, mit den freien Nachbarn verschmolzen.
    ///
    /// # Safety
    /// Nur unter Sperre; der Block ist frei und gehört zur Arena.
    unsafe fn gross_einfuegen(&self, mut b: usize, mut s: usize) {
        // SAFETY: laut Vertrag.
        unsafe {
            let wurzel = self.frei.get();
            let (mut l, mut r) = teilen(*wurzel, b);
            if !l.is_null() {
                let (rest, vor) = letzten_abtrennen(l);
                if vor as usize + (*vor).groesse == b {
                    b = vor as usize;
                    s += (*vor).groesse;
                    l = rest;
                } else {
                    l = verbinden(rest, vor);
                }
            }
            if !r.is_null() {
                let (nach, rest) = ersten_abtrennen(r);
                if b + s == nach as usize {
                    s += (*nach).groesse;
                    r = rest;
                } else {
                    r = verbinden(nach, rest);
                }
            }
            let k = b as *mut Knoten;
            (*k).groesse = s;
            (*k).links = ptr::null_mut();
            (*k).rechts = ptr::null_mut();
            (*k).max = s;
            *wurzel = verbinden(verbinden(l, k), r);
        }
        AUFRUFE.fetch_add(1, Ordering::Relaxed);
    }

    /// Alle kleinen freien Blöcke zurück in den Baum (verschmolzen).
    /// Liefert false, wenn es keine gab.
    ///
    /// # Safety
    /// Nur unter Sperre.
    unsafe fn zusammenfuehren(&self) -> bool {
        // SAFETY: laut Vertrag unter Sperre; alle Knoten in der Arena.
        unsafe {
            let n = *self.kleine.get();
            // Einzeln kostet ein Block am Board rund 25 µs, der Gang durch
            // die ganze Arena rund 12 ms je MB
            if n > self.groesse() / 2048 && self.neu_aufbauen() {
                return true;
            }
            self.einzeln_einfuegen();
            n > 0
        }
    }

    /// Jeden kleinen freien Block für sich in den Baum.
    ///
    /// # Safety
    /// Nur unter Sperre.
    unsafe fn einzeln_einfuegen(&self) {
        // SAFETY: laut Vertrag unter Sperre; alle Knoten in der Arena.
        unsafe {
            *self.kleine.get() = 0;
            for i in 0..KLASSEN {
                let mut x = core::mem::replace(&mut (*self.klassen.get())[i], ptr::null_mut());
                while !x.is_null() {
                    let n = (*x).next;
                    self.gross_einfuegen(x as usize, (*x).groesse);
                    x = n;
                }
            }
        }
    }

    /// Grösse und Zustand (belegt?) des Blocks, dessen Kopf bei `b` liegt;
    /// None: Dort steht kein Kopf.
    ///
    /// # Safety
    /// `b` liegt in der Arena, nur unter Sperre.
    unsafe fn block(&self, b: usize) -> Option<(usize, bool)> {
        // SAFETY: laut Vertrag.
        let k = unsafe { *(b as *const usize) };
        let (s, belegt) = (k & !KENNUNG, k & KENNUNG == BELEGT);
        ((belegt || k & KENNUNG == 0) && s >= MIN_BLOCK && s <= self.ende() - W - b).then_some((s, belegt))
    }

    /// Den Baum aus der Arena neu aufbauen, Block für Block von unten: Was
    /// nebeneinander frei ist, wird ein Knoten. (K353: Nach einem
    /// Seitenwechsel im Browser lagen 40 000 kleine freie Blöcke da. Einzeln
    /// eingefügt dauerte das am Board über 1 s, und das vor dem nächsten
    /// Bild.) false: Ein Kopf ist überschrieben, nichts verändert.
    ///
    /// # Safety
    /// Nur unter Sperre.
    unsafe fn neu_aufbauen(&self) -> bool {
        let ende = self.ende() - W;
        // SAFETY: Köpfe und Knoten liegen in der Arena; der erste Gang prüft
        // jeden Kopf, bevor der zweite etwas schreibt.
        unsafe {
            let mut b = self.arena_start;
            while b < ende {
                let Some((s, _)) = self.block(b) else { return false };
                b += s;
            }
            // Die Knoten kommen nach Adresse geordnet, also immer rechts
            // unten dazu. Solange einer dort noch wachsen kann, steht in
            // `max` sein Elternknoten.
            let mut unten: *mut Knoten = ptr::null_mut();
            let fertig = |k: *mut Knoten| {
                let eltern = (*k).max as *mut Knoten;
                neu_rechnen(k);
                eltern
            };
            b = self.arena_start;
            while b < ende {
                let Some((mut s, belegt)) = self.block(b) else { break };
                if !belegt {
                    while b + s < ende {
                        let Some((dazu, false)) = self.block(b + s) else { break };
                        s += dazu;
                    }
                    let k = b as *mut Knoten;
                    let mut darunter = ptr::null_mut();
                    while !unten.is_null() && prio(unten) <= prio(k) {
                        darunter = unten;
                        unten = fertig(unten);
                    }
                    k.write(Knoten { groesse: s, links: darunter, rechts: ptr::null_mut(), max: unten as usize });
                    if !unten.is_null() {
                        (*unten).rechts = k;
                    }
                    unten = k;
                }
                b += s;
            }
            let mut wurzel = ptr::null_mut();
            while !unten.is_null() {
                wurzel = unten;
                unten = fertig(unten);
            }
            *self.frei.get() = wurzel;
            *self.klassen.get() = [ptr::null_mut(); KLASSEN];
            *self.gefuellt.get() = [0; KLASSEN.div_ceil(32)];
            *self.kleine.get() = 0;
        }
        true
    }

    /// Kopf des belegten Blocks hinter `p`: (Blockanfang, Grösse), oder
    /// None, wenn `p` auf keinen belegten Block dieses Heaps zeigt (schon
    /// freigegeben, fremder oder verschobener Zeiger).
    ///
    /// # Safety
    /// `p` liegt in der Arena (die gelesenen Wörter sind lesbar).
    unsafe fn kopf(&self, p: usize) -> Option<(usize, usize)> {
        let ende = self.ende() - W;
        if p < self.arena_start + W || p > ende || p % GRAN != 0 {
            return None;
        }
        // SAFETY: p - W liegt in der Arena (geprüft).
        let b = unsafe { Self::anfang(p) };
        if b < self.arena_start || b % GRAN != W || b + W > p {
            return None;
        }
        // SAFETY: b liegt in der Arena (geprüft).
        let k = unsafe { *(b as *const usize) };
        let s = k & !KENNUNG;
        (k & KENNUNG == BELEGT && s >= MIN_BLOCK && b + s > p && b + s <= ende).then_some((b, s))
    }

    /// Wo der Block hinter `p` anfängt: ein Wort davor, oder dort, wo es das
    /// Wort davor sagt.
    ///
    /// # Safety
    /// Das Wort vor `p` ist lesbar.
    unsafe fn anfang(p: usize) -> usize {
        // SAFETY: laut Vertrag.
        let w = unsafe { *((p - W) as *const usize) };
        if w & KENNUNG == BELEGT { p - W } else { w }
    }

    /// Gibt einen von `alloc` gelieferten Zeiger zurück. false = abgelehnt:
    /// `p` zeigt auf keinen belegten Block (doppelte Freigabe, fremder
    /// Zeiger) – der Heap bleibt unverändert.
    ///
    /// # Safety
    /// `p` liegt in der Arena dieses Heaps.
    pub unsafe fn free(&self, p: *mut u8) -> bool {
        unsafe { self.free_art(p, false) }
    }

    pub(crate) unsafe fn free_stapel(&self, p: *mut u8) -> bool {
        unsafe { self.free_art(p, true) }
    }

    unsafe fn free_art(&self, p: *mut u8, stapel: bool) -> bool {
        // SAFETY: laut Vertrag in der Arena.
        let Some((b, s)) = (unsafe { self.kopf(p as usize) }) else {
            ABGELEHNT.fetch_add(1, Ordering::Relaxed);
            return false;
        };
        if !self.sperren() {
            return true;
        }
        #[cfg(not(target_os = "espidf"))]
        if TEST_GIFT.load(Ordering::Relaxed) {
            // SAFETY: gehört bis hier dem Aufrufer.
            unsafe { p.write_bytes(0xDD, b + s - p as usize) };
        }
        // SAFETY: Freilisten nur unter Sperre.
        unsafe {
            // frei: ohne Kennzeichen (auch wenn der Block gleich mit seinem
            // Vorgänger verschmilzt und sein Kopf nicht mehr geschrieben wird)
            *(b as *mut usize) = s;
            self.belegt.fetch_sub(s, Ordering::Relaxed);
            #[cfg(feature = "hati-memory-stats")]
            if stapel { self.stapel_belegt.fetch_sub(s, Ordering::Relaxed); }
            if s <= KLEIN_MAX {
                self.klein_einfuegen(b, s);
                self.zaehlen(0);
            } else {
                self.gross_einfuegen(b, s);
            }
        }
        #[cfg(feature = "hati-memory-stats")]
        self.heap_spitze_aktualisieren();
        #[cfg(not(feature = "hati-memory-stats"))]
        let _ = stapel;
        self.entsperren();
        true
    }

    /// Nutzbare Grösse des Blocks hinter `p` (Funktion 68.20).
    ///
    /// # Safety
    /// `p` stammt aus `alloc` dieses Heaps und ist belegt.
    pub unsafe fn nutzgroesse(&self, p: *mut u8) -> usize {
        // SAFETY: Kopf laut Vertrag gültig.
        unsafe {
            let b = Self::anfang(p as usize);
            b + (*(b as *const usize) & !KENNUNG) - p as usize
        }
    }

    /// Ist die Sperre gesetzt (Zwangsbeenden: ein angehaltener Faden darf
    /// sie nicht halten)?
    pub fn gesperrt(&self) -> bool {
        self.sperre.load(Ordering::Acquire)
    }

    /// Belegte Bytes (inkl. Blockköpfe).
    pub fn belegt(&self) -> usize {
        self.belegt.load(Ordering::Relaxed)
    }

    /// Höchststand von `belegt`.
    pub fn spitze(&self) -> usize {
        self.spitze.load(Ordering::Relaxed)
    }

    /// Allocated non-stack blocks, including block headers and alignment.
    #[cfg(feature = "hati-memory-stats")]
    pub fn heap_belegt(&self) -> usize {
        self.heap_belegt.load(Ordering::Relaxed)
    }

    /// Lifetime peak of non-stack allocated blocks.
    #[cfg(feature = "hati-memory-stats")]
    pub fn heap_spitze(&self) -> usize {
        self.heap_spitze.load(Ordering::Relaxed)
    }

    #[cfg(feature = "hati-memory-stats")]
    pub(crate) fn verwaltungs_groesse(&self, basis: *const u8) -> usize {
        self.arena_start.saturating_sub(basis as usize).saturating_add(W)
    }

    /// Ende des Bereichs, wie er jetzt ist.
    pub fn ende(&self) -> usize {
        self.arena_ende.load(Ordering::Relaxed)
    }

    /// Nutzbare Grösse der Arena, wie sie jetzt ist.
    pub fn groesse(&self) -> usize {
        self.ende() - self.arena_start
    }

    /// Freie Bytes insgesamt, samt dem, was der Heap wieder dazunehmen könnte.
    pub fn frei(&self) -> usize {
        self.groesse().saturating_sub(self.belegt()) + self.zuwachs()
    }

    /// Hat der Heap Platz abgegeben (und kann also wieder wachsen)?
    pub(crate) fn geschrumpft(&self) -> bool {
        self.ende() < self.arena_voll
    }

    /// Lag `p` in dem Teil des Bereichs, den der Heap abgegeben hat?
    pub(crate) fn gab_ab(&self, p: usize) -> bool {
        (self.ende()..self.arena_voll).contains(&p)
    }

    /// So viel könnte der Heap am Ende wieder dazunehmen.
    fn zuwachs(&self) -> usize {
        if self.geschrumpft() { pool::dahinter(self.ende()).1.min(self.arena_voll - self.ende()) } else { 0 }
    }

    /// Grösse des freien Blocks am Ende der Arena (0: Dort ist belegt).
    ///
    /// # Safety
    /// Nur unter Sperre.
    unsafe fn am_ende(&self) -> usize {
        // SAFETY: laut Vertrag; der letzte Knoten hat die höchste Adresse.
        unsafe {
            let mut k = *self.frei.get();
            while !k.is_null() && !(*k).rechts.is_null() {
                k = (*k).rechts;
            }
            if !k.is_null() && k as usize + (*k).groesse + W == self.ende() { (*k).groesse } else { 0 }
        }
    }

    /// Den Bereich so weit wieder vergrössern, dass ein Block von `groesse`
    /// Byte Platz hat; false: nie geschrumpft, oder dahinter ist belegt.
    ///
    /// # Safety
    /// Nur unter Sperre, nach [`Heap::zusammenfuehren`].
    #[cfg_attr(target_os = "espidf", optimize(size))]
    unsafe fn wachsen(&self, groesse: usize, align: usize) -> bool {
        let ende = self.ende();
        let Some(n) = noetig(groesse, align).filter(|_| self.geschrumpft()) else { return false };
        // (im Kern-Abschnitt, damit niemand den Faden dazwischen anhält:
        // `zwangsbeenden`)
        crate::kern_abschnitt(|| {
            // SAFETY: laut Vertrag; der neue Platz gehört ab hier zur Arena.
            unsafe {
                let fehlt = n.saturating_sub(self.am_ende());
                let dazu = pool::anhaengen(ende, fehlt, fehlt.saturating_add(WACHSEN_VORRAT).min(self.arena_voll - ende));
                if dazu > 0 {
                    self.arena_ende.store(ende + dazu, Ordering::Relaxed);
                    self.gross_einfuegen(ende - W, dazu);
                }
                dazu > 0
            }
        })
    }

    /// Was am Ende über die Reserven hinaus frei ist. 0 auch, wenn der Bereich
    /// nicht aus dem Pool kommt, das Programm klein ist (es rechnet fest mit
    /// seinem Heap, [`crate::prozess::ELASTISCH_AB_KB`]) oder seinen Platz
    /// gerade braucht ([`Heap::halten`]).
    ///
    /// # Safety
    /// Nur unter Sperre.
    unsafe fn uebrig(&self) -> usize {
        if self.arena_voll - self.arena_start < crate::prozess::ELASTISCH_AB_KB * 1024 || self.gehalten() || !pool::enthaelt(self.arena_start) {
            return 0;
        }
        // SAFETY: laut Vertrag.
        let stueck = unsafe { self.am_ende() };
        let sonst = self.groesse() - self.belegt() - stueck;
        stueck.saturating_sub(HALTEN_STUECK.max(HALTEN_FREI.saturating_sub(sonst))) / ABGEBEN_STUFE * ABGEBEN_STUFE
    }

    /// So gross war er am Anfang.
    pub(crate) fn voll(&self) -> usize {
        self.arena_voll - self.arena_start
    }

    /// So viel könnte das Programm jetzt abgeben ([`Heap::abgeben`]).
    pub fn entbehrlich(&self) -> usize {
        if !self.sperren() {
            return 0;
        }
        // SAFETY: unter Sperre.
        let n = unsafe {
            // War der Heap einmal voll, liegen am Ende vielleicht noch kleine
            // freie Blöcke, unverschmolzen
            if self.uebrig() == 0 && self.groesse() - self.belegt() > HALTEN_FREI + ABGEBEN_STUFE {
                self.zusammenfuehren();
            }
            self.uebrig()
        };
        self.entsperren();
        n
    }

    /// Gibt am Ende `n` Byte (aufgerundet) an den Pool zurück, höchstens was
    /// entbehrlich ist; so viel war es. Nur die Grenze rückt, nichts wird
    /// verschoben: Das Programm merkt davon nichts.
    /// (Im Kern-Abschnitt zu rufen, wie `wachsen`.)
    #[cfg_attr(target_os = "espidf", optimize(size))]
    pub fn abgeben(&self, n: usize) -> usize {
        if !self.sperren() {
            return 0;
        }
        // SAFETY: unter Sperre; was abgeht, ist frei und liegt hinter dem Kopf
        // des letzten Blocks.
        let n = unsafe {
            let n = n.div_ceil(ABGEBEN_STUFE).saturating_mul(ABGEBEN_STUFE).min(self.uebrig());
            if n > 0 {
                let (rest, k) = letzten_abtrennen(*self.frei.get());
                (*k).groesse -= n;
                (*k).max = (*k).groesse;
                *self.frei.get() = verbinden(rest, k);
                // (erst die Grenze, dann der Pool: Sobald er den Platz hat,
                // gehört dort vielleicht schon etwas jemand anderem)
                let ende = self.ende() - n;
                self.arena_ende.store(ende, Ordering::Relaxed);
                pool::bereich_frei(ende, n);
            }
            n
        };
        self.entsperren();
        n
    }

    /// Ein Faden des Programms rechnet ab jetzt mit dem Platz, nach dem er
    /// gefragt hat (`an`), oder nicht mehr. Solange es einer tut, gibt es
    /// nichts ab. false: Der Heap ist verworfen.
    pub(crate) fn halten(&self, an: bool) -> bool {
        // (unter der Sperre: Wer gerade nimmt, soll vorher fertig sein)
        let da = self.sperren();
        if da {
            let n = self.gehalten.load(Ordering::Relaxed);
            self.gehalten.store(if an { n + 1 } else { n.saturating_sub(1) }, Ordering::Relaxed);
            self.entsperren();
        }
        da
    }

    pub(crate) fn gehalten(&self) -> bool {
        self.gehalten.load(Ordering::Relaxed) > 0
    }

    /// Das Programm hat die nächsten zwei Sekunden viel vor (`an`: es sagt es
    /// gerade) und braucht seinen freien Platz vielleicht gleich.
    pub(crate) fn arbeitet(&self, an: bool) -> bool {
        let jetzt = crate::zeit::hundertstel();
        if an {
            self.gearbeitet.store(jetzt.max(1), Ordering::Relaxed);
        }
        let zuletzt = self.gearbeitet.load(Ordering::Relaxed);
        zuletzt != 0 && jetzt.wrapping_sub(zuletzt) < 200
    }

    /// Liegt `p` in der Arena dieses Heaps?
    pub fn enthaelt(&self, p: *const u8) -> bool {
        (self.arena_start..self.ende()).contains(&(p as usize))
    }

    /// Anzahl freier Blöcke nach dem Zusammenführen der kleinen Blöcke
    /// (Prüfung des Verschmelzens).
    pub fn freie_bloecke(&self) -> usize {
        if !self.sperren() {
            return 0;
        }
        // SAFETY: unter Sperre.
        let n = unsafe {
            self.zusammenfuehren();
            zaehlen_im_baum(*self.frei.get())
        };
        self.entsperren();
        n
    }

    /// Y2 (Board 13.12., Browser bei Wikipedia „RISC-V“): ein Block von
    /// `groesse` Byte am Stück, den das Programm als Notreserve hält. Scheitert
    /// später eine Belegung (Heap voll oder zerstückelt – dort fehlten 128 KB
    /// am Stück bei 2 MB frei), gibt der Allokator ihn frei und versucht es
    /// noch einmal, statt das Programm zu beenden. true: Reserve vorhanden.
    pub fn notreserve_anlegen(&self, groesse: usize) -> bool {
        if self.notreserve.load(Ordering::Acquire) != 0 {
            return true;
        }
        let p = self.alloc(groesse, GRAN);
        if p.is_null() {
            return false;
        }
        if self
            .notreserve
            .compare_exchange(0, p as usize, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            // ein anderer Faden war schneller
            // SAFETY: eben aus diesem Heap belegt, sonst nirgends bekannt.
            unsafe { self.free(p) };
        }
        true
    }

    /// Notreserve freigeben (aus dem Allokator, wenn eine Belegung
    /// scheiterte); true, wenn eine da war.
    pub fn notreserve_freigeben(&self) -> bool {
        let p = self.notreserve.swap(0, Ordering::AcqRel);
        if p == 0 {
            return false;
        }
        // SAFETY: der Block stammt aus `notreserve_anlegen` dieses Heaps und
        // ist nur hier bekannt (swap gibt ihn genau einmal heraus).
        unsafe { self.free(p as *mut u8) };
        self.notreserve_benutzt.fetch_add(1, Ordering::Relaxed);
        true
    }

    /// Wie oft die Notreserve freigegeben wurde.
    pub fn notreserve_benutzt(&self) -> usize {
        self.notreserve_benutzt.load(Ordering::Relaxed)
    }

    /// Nutzbare Grösse des grössten freien Blocks (nach dem Zusammenführen
    /// der kleinen): passt eine grosse Belegung am Stück? (O1: ein Bild im
    /// Browser bei zerstückeltem Heap – vorher zählte nur der freie Platz
    /// insgesamt, die Belegung scheiterte und beendete das Programm.)
    /// Was am Ende wieder dazukommen könnte, zählt mit.
    pub fn groesster_freier_block(&self) -> usize {
        if !self.sperren() {
            return 0;
        }
        // SAFETY: unter Sperre.
        let g = unsafe {
            self.zusammenfuehren();
            max_von(*self.frei.get()).max(self.am_ende() + self.zuwachs())
        };
        self.entsperren();
        // (Kopf und Ausgleich: grosse Blöcke will Funktion 68.12 auf 16)
        g.saturating_sub(16)
    }

    /// Passt eine Belegung von `n` Byte am Stück? Wie
    /// [`Heap::groesster_freier_block`]` >= n`, aber die kleinen Blöcke
    /// verschmelzen dafür nur, wenn es ohne sie nicht reicht. (Der Browser
    /// fragt vor jedem Bild.)
    pub fn passt_am_stueck(&self, n: usize) -> bool {
        if !self.sperren() {
            return false;
        }
        // SAFETY: unter Sperre.
        let passt = unsafe {
            let reicht = || max_von(*self.frei.get()).max(self.am_ende() + self.zuwachs()).saturating_sub(16) >= n;
            reicht() || (self.zusammenfuehren() && reicht())
        };
        self.entsperren();
        passt
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Freie Blöcke im Baum (Abstand zum Anfang der Arena, Grösse), der
    /// Reihe nach; prüft dabei die Ordnung und jedes `max`.
    fn baum(h: &Heap) -> Vec<(usize, usize)> {
        unsafe fn gang(k: *mut Knoten, von: usize, aus: &mut Vec<(usize, usize)>) -> usize {
            if k.is_null() {
                return 0;
            }
            unsafe {
                let (l, r) = ((*k).links, (*k).rechts);
                assert!((l.is_null() || prio(l) <= prio(k)) && (r.is_null() || prio(r) <= prio(k)), "Priorität");
                let ml = gang(l, von, aus);
                aus.push((k as usize - von, (*k).groesse));
                let max = ml.max((*k).groesse).max(gang(r, von, aus));
                assert_eq!((*k).max, max, "max");
                max
            }
        }
        let mut aus = Vec::new();
        unsafe { gang(*h.frei.get(), h.arena_start, &mut aus) };
        assert!(aus.windows(2).all(|p| p[0].0 + p[0].1 < p[1].0), "geordnet und verschmolzen");
        aus
    }

    /// K353: Der Baum in einem Zug aus der Arena ist derselbe, wie wenn jeder
    /// kleine Block einzeln dazukommt.
    #[test]
    fn neu_aufbauen_wie_einzeln() {
        let (_a, a) = bereich(1 << 20);
        let (_b, b) = bereich(1 << 20);
        let (a, b) = unsafe { (&*a, &*b) };
        // (gleich weit bis zur nächsten durch 64 teilbaren Adresse)
        let rand = |h: &Heap| h.arena_start % 64;
        let mut z = 7u32;
        let mut zufall = |n: u32| {
            z = z.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (z >> 8) % n
        };
        let mut da: Vec<(*mut u8, *mut u8)> = Vec::new();
        for runde in 0..60 {
            for _ in 0..zufall(4000) {
                if zufall(5) < 3 {
                    let n = if zufall(40) == 0 { zufall(20_000) } else { zufall(300) } as usize;
                    let al = if rand(a) == rand(b) && zufall(30) == 0 { 64 } else { 1 };
                    let (p, q) = (a.alloc(n, al), b.alloc(n, al));
                    assert_eq!(p.is_null(), q.is_null());
                    if !p.is_null() {
                        da.push((p, q));
                    }
                } else if !da.is_empty() {
                    let (p, q) = da.swap_remove(zufall(da.len() as u32) as usize);
                    assert!(unsafe { a.free(p) && b.free(q) });
                }
            }
            let klein = unsafe { *a.kleine.get() };
            let gezaehlt: usize = unsafe { (*a.klassen.get()).iter() }
                .map(|&k| core::iter::successors(core::ptr::NonNull::new(k), |k| unsafe { core::ptr::NonNull::new((*k.as_ptr()).next) }).count())
                .sum();
            assert_eq!(klein, gezaehlt, "Zähler der kleinen Blöcke");
            unsafe {
                assert!(a.neu_aufbauen());
                b.einzeln_einfuegen();
                assert_eq!((*a.kleine.get(), *b.kleine.get()), (0, 0));
            }
            assert_eq!(baum(a), baum(b), "Runde {runde}");
        }
        for (p, q) in da {
            assert!(unsafe { a.free(p) && b.free(q) });
        }
        assert!(unsafe { a.neu_aufbauen() });
        assert_eq!((baum(a).len(), a.belegt()), (1, 0));
    }

    /// Ein überschriebener Kopf: Nichts verändern, der langsame Weg bleibt.
    #[test]
    fn neu_aufbauen_laesst_kaputtes_stehen() {
        let (_v, h) = bereich(1 << 16);
        let h = unsafe { &*h };
        let p: Vec<_> = (0..100).map(|_| h.alloc(40, 1)).collect();
        for p in p.iter().step_by(2) {
            assert!(unsafe { h.free(*p) });
        }
        let kopf = (p[51] as usize - W) as *mut usize;
        let gut = unsafe { kopf.replace(0x4141_4141) };
        let vorher = baum(h);
        assert!(!unsafe { h.neu_aufbauen() });
        assert_eq!((baum(h), unsafe { *h.kleine.get() }), (vorher, 50));
        unsafe { kopf.write(gut) };
        assert!(unsafe { h.neu_aufbauen() });
        assert_eq!(baum(h).len(), 51);
    }

    /// Die Frage nach einem kleinen Stück räumt nicht auf, die nach einem
    /// grossen erst, wenn es nötig ist.
    #[test]
    fn passt_am_stueck_ohne_aufraeumen() {
        let (_v, h) = bereich(1 << 20);
        let h = unsafe { &*h };
        let p: Vec<_> = (0..9000).map(|_| h.alloc(80, 1)).collect();
        for p in p {
            assert!(unsafe { h.free(p) });
        }
        let kleine = || unsafe { *h.kleine.get() };
        assert_eq!(kleine(), 9000);
        assert!(h.passt_am_stueck(1000) && kleine() == 9000);
        assert!(h.passt_am_stueck(900 << 10) && kleine() == 0);
        let g = h.groesster_freier_block();
        assert!(h.passt_am_stueck(g) && !h.passt_am_stueck(g + 1));
    }

    /// Tests, die die globalen Zähler (`zaehler`) messen, nacheinander –
    /// sonst zählt der eine die Schritte des anderen mit.
    static ZAEHLER_TESTS: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn bereich(n: usize) -> (Vec<u64>, *const Heap) {
        let mut v = vec![0u64; n / 8];
        let h = unsafe { Heap::anlegen(v.as_mut_ptr().cast(), n) };
        (v, h)
    }

    #[test]
    fn belegen_freigeben_verschmilzt_wieder() {
        let (_v, h) = bereich(64 * 1024);
        let h = unsafe { &*h };
        let mut z = Vec::new();
        for i in 0..200 {
            let p = h.alloc(1 + (i * 37) % 300, 8);
            assert!(!p.is_null());
            assert!(h.enthaelt(p));
            unsafe { p.write_bytes(i as u8, 1 + (i * 37) % 300) };
            z.push((p, i));
        }
        // Inhalte unversehrt
        for &(p, i) in &z {
            assert_eq!(unsafe { *p }, i as u8);
        }
        // jede zweite frei, dann Rest
        for (k, &(p, _)) in z.iter().enumerate() {
            if k % 2 == 0 {
                unsafe { h.free(p) };
            }
        }
        for (k, &(p, _)) in z.iter().enumerate() {
            if k % 2 == 1 {
                unsafe { h.free(p) };
            }
        }
        assert_eq!(h.belegt(), 0);
        assert_eq!(h.freie_bloecke(), 1);
        assert!(h.spitze() > 0);
    }

    /// Q3: Ein Heap, dessen Sperre ein (zwangsweise angehaltener) Faden hält,
    /// wird verworfen: wer auf die Sperre wartet, kommt zurück (Belegen null),
    /// Freigeben tut nichts, der Halter wird gemeldet.
    #[test]
    fn verworfener_heap_wartet_nicht() {
        let (_v, h) = bereich(64 * 1024);
        let h: &'static Heap = unsafe { &*h };
        let p = h.alloc(100, 8);
        assert!(!p.is_null());
        // Sperre „hält ein angehaltener Faden“: setzen und nie lösen
        assert!(h.sperren());
        assert!(h.gesperrt());
        let wartet = std::thread::spawn(move || h.alloc(64, 8) as usize);
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert!(!wartet.is_finished(), "wartet auf die Sperre");
        h.verwerfen();
        assert_eq!(wartet.join().unwrap(), 0, "nach dem Verwerfen: null statt warten");
        assert!(h.alloc(8, 8).is_null());
        unsafe { h.free(p) }; // kehrt zurück, ohne zu warten
        assert_eq!(h.freie_bloecke(), 0);
        assert_eq!(h.groesster_freier_block(), 0);
        assert!(h.ist_verworfen());
    }

    /// O1: Zerstückelt ist viel frei, aber kein grosser Block am Stück –
    /// `groesster_freier_block` sagt, was wirklich noch passt.
    #[test]
    fn groesster_freier_block_bei_zerstueckelung() {
        let (_v, h) = bereich(256 * 1024);
        let h = unsafe { &*h };
        let leer = h.groesster_freier_block();
        assert!(leer > 250 * 1024, "leer fast alles am Stück: {leer}");
        let bloecke: Vec<*mut u8> = (0..60).map(|_| h.alloc(4000, 16)).collect();
        assert!(bloecke.iter().all(|p| !p.is_null()));
        // jeder zweite frei: ~120 KB frei, aber nur in 4-KB-Stücken (plus Rest am Ende)
        for p in bloecke.iter().step_by(2) {
            unsafe { h.free(*p) };
        }
        let g = h.groesster_freier_block();
        let p = h.alloc(g, 16);
        assert!(!p.is_null(), "der gemeldete grösste Block lässt sich belegen ({g})");
        unsafe { h.free(p) };
        assert!(h.alloc(g + 64, 16).is_null(), "etwas Grösseres nicht");
        let frei = h.groesse() - h.belegt();
        assert!(frei > g + 100 * 1024, "insgesamt viel mehr frei ({frei}) als am Stück ({g})");
    }

    /// Extremtest 07.12.: Eine zweite Freigabe desselben Blocks (Fehler im
    /// Programm, libcss im Fehlerpfad) wird abgelehnt; der Heap bleibt
    /// heil. Vorher hing ein grosser Block zweimal im Treap, die nächste
    /// Suche lief im Kreis bis zum Stapelüberlauf.
    #[test]
    fn doppelte_freigabe_abgelehnt() {
        let (_v, h) = bereich(256 * 1024);
        let h = unsafe { &*h };
        // grosser Block mitten zwischen belegten (Nachbarn verschmelzen nicht)
        let a = h.alloc(4000, 16);
        let gross = h.alloc(8000, 16);
        let b = h.alloc(4000, 16);
        assert!(unsafe { h.free(gross) });
        assert!(!unsafe { h.free(gross) }, "zweite Freigabe des grossen Blocks abgelehnt");
        // grosser Block, der mit seinem freien Vorgänger verschmilzt
        assert!(unsafe { h.free(a) });
        assert!(!unsafe { h.free(a) }, "zweite Freigabe nach dem Verschmelzen abgelehnt");
        // kleiner Block (Freiliste)
        let klein = h.alloc(40, 8);
        assert!(unsafe { h.free(klein) });
        assert!(!unsafe { h.free(klein) }, "zweite Freigabe des kleinen Blocks abgelehnt");
        // Zeiger in die Mitte eines belegten Blocks
        assert!(!unsafe { h.free(b.wrapping_add(64)) }, "Zeiger ohne Blockkopf abgelehnt");
        assert!(unsafe { h.free(b) });
        // Heap heil: alles frei, ein Block, der ganze Platz wieder am Stück
        assert_eq!(h.belegt(), 0);
        assert_eq!(h.freie_bloecke(), 1);
        let alles = h.alloc(h.groesster_freier_block(), 16);
        assert!(!alles.is_null());
        assert!(unsafe { h.free(alles) });
    }

    /// Ein Block kostet ein Wort Kopf und das Aufrunden, sonst nichts: Der
    /// Browser hält davon über hunderttausend.
    #[test]
    fn kleine_bloecke_kosten_wenig() {
        let (_v, h) = bereich(256 * 1024);
        let h = unsafe { &*h };
        for g in [1, W, 12, 20, 24, 28, 40, 100, 1000] {
            let vorher = h.belegt();
            let p = h.alloc(g, W);
            assert_eq!(p as usize % GRAN, 0, "{g}");
            assert_eq!(h.belegt() - vorher, align_up(g + W, GRAN).max(MIN_BLOCK), "{g}");
            assert!(unsafe { h.nutzgroesse(p) } >= g);
            unsafe { p.write_bytes(0xFF, h.nutzgroesse(p)) };
            assert!(!h.alloc(g, W).is_null(), "Nachbar von {g}");
            assert!(unsafe { h.free(p) }, "{g}");
        }
    }

    /// Ein Zeiger mitten in einen Block fällt auf, auch wenn davor eine Zahl,
    /// Text oder eine Adresse steht.
    /// Kleines, das bleibt, füllt die Lücken und nicht das grosse Stück am
    /// Ende (Funktionssätze und Puffer beim Übersetzen von Skripten).
    #[test]
    fn kleines_fuellt_luecken() {
        let _z = ZAEHLER_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        let (_speicher, h) = bereich(256 * 1024);
        // SAFETY: Heap lebt bis zum Testende.
        let h = unsafe { &*h };
        let lang: Vec<_> = (0..300).map(|_| (h.alloc(400, 8), h.alloc(24, 8))).collect();
        assert!(lang.iter().all(|x| !x.0.is_null() && !x.1.is_null()));
        for x in &lang {
            // SAFETY: eben belegt.
            assert!(unsafe { h.free(x.0) });
        }
        let vorher = h.ende() - lang.last().unwrap().1 as usize;
        let mut alle = std::collections::BTreeSet::new();
        for _ in 0..1500 {
            let p = h.alloc(40, 8);
            assert!(!p.is_null() && alle.insert(p as usize), "doppelt vergeben");
            // SAFETY: 40 Bytes gehören uns.
            unsafe { p.write_bytes(0x5a, 40) };
        }
        let nachher = h.groesster_freier_block();
        assert!(nachher + 1024 > vorher, "das grosse Stück schrumpfte von {vorher} auf {nachher}");
        for p in alle {
            // SAFETY: oben belegt.
            assert!(unsafe { h.free(p as *mut u8) });
        }
        for x in &lang {
            // SAFETY: oben belegt.
            assert!(unsafe { h.free(x.1) });
        }
        assert_eq!(h.belegt(), 0);
        assert_eq!(h.freie_bloecke(), 1, "nicht wieder am Stück");
    }

    #[test]
    fn falscher_zeiger_abgelehnt() {
        let (_v, h) = bereich(64 * 1024);
        let h = unsafe { &*h };
        let p = h.alloc(256, 8);
        for w in [0usize, 17, 33, 65, u32::from_le_bytes(*b"a=1&") as usize, p as usize, usize::MAX] {
            unsafe { p.add(64 - W).cast::<usize>().write(w) };
            assert_eq!(unsafe { h.free(p.add(64)) }, false, "{w:x}");
        }
        assert!(unsafe { h.free(p) });
        assert_eq!(h.belegt(), 0);
    }

    #[test]
    fn ausrichtung() {
        let (_v, h) = bereich(256 * 1024);
        let h = unsafe { &*h };
        for a in [1, 2, 8, 16, 64, 256, 4096] {
            let p = h.alloc(10, a);
            assert_eq!(p as usize % a, 0, "align {a}");
            assert!(unsafe { h.nutzgroesse(p) } >= 10);
            assert!(unsafe { h.free(p) }, "align {a}");
        }
        assert_eq!(h.freie_bloecke(), 1);
    }

    #[test]
    fn voll_liefert_null() {
        let (_v, h) = bereich(8 * 1024);
        let h = unsafe { &*h };
        assert!(h.alloc(16 * 1024, 8).is_null());
        let p = h.alloc(1024, 8);
        assert!(!p.is_null());
    }

    #[test]
    fn mehrere_threads() {
        let (_v, h) = bereich(1024 * 1024);
        let h = h as usize;
        let t: Vec<_> = (0..4)
            .map(|k| {
                std::thread::spawn(move || {
                    let h = unsafe { &*(h as *const Heap) };
                    for i in 0..2000 {
                        let p = h.alloc(8 + (i + k) % 100, 8);
                        assert!(!p.is_null());
                        unsafe { h.free(p) };
                    }
                })
            })
            .collect();
        for x in t {
            x.join().unwrap();
        }
        let h = unsafe { &*(h as *const Heap) };
        assert_eq!(h.belegt(), 0);
        assert_eq!(h.freie_bloecke(), 1);
    }

    /// Wachsen an Ort und Stelle: Inhalt und Nachbarn bleiben heil, ein
    /// belegter Nachbar verhindert es, am Schluss ist alles wieder ein Block.
    #[test]
    fn waechst_am_ort() {
        let (_v, h) = bereich(1024 * 1024);
        let h = unsafe { &*h };
        let p = h.alloc(5000, 16);
        assert!(unsafe { h.vergroessern(p, 200_000) }, "dahinter ist alles frei");
        assert!(unsafe { h.nutzgroesse(p) } >= 200_000);
        let q = h.alloc(5000, 16);
        assert!(!unsafe { h.vergroessern(p, 300_000) }, "dahinter liegt q");
        assert!(!unsafe { h.vergroessern(q, 2 << 20) }, "mehr als der Heap");
        assert!(!unsafe { h.vergroessern(q, usize::MAX - 8) });
        let vorher = h.belegt();
        assert_eq!(unsafe { h.verkleinern(p, 500) }, p, "davor ist nichts frei");
        assert!(vorher - h.belegt() > 199_000, "der Rest ist frei");
        unsafe { h.verkleinern(p, 300) };
        assert!(vorher - h.belegt() < 199_600, "kleine Blöcke bleiben");
        unsafe { h.free(p) };
        unsafe { h.verkleinern(p, 10) };
        assert!(!unsafe { h.vergroessern(p, 10) }, "schon frei");
        unsafe { h.free(q) };
        assert_eq!((h.belegt(), h.freie_bloecke()), (0, 1));
        // zufällig: jeder Block trägt sein Muster
        let mut z = 0x2545_F491u32;
        let mut naechste = move || {
            z ^= z << 13;
            z ^= z >> 17;
            z ^= z << 5;
            z as usize
        };
        let mut lebend: Vec<(*mut u8, usize, u8)> = Vec::new();
        let (mut ort, mut nicht, mut kuerzer, mut vorn) = (0, 0, 0, 0);
        for k in 0..40_000usize {
            match naechste() % 5 {
                4 if !lebend.is_empty() => {
                    let i = naechste() % lebend.len();
                    let (p, n, _) = lebend[i];
                    let neu = 1 + naechste() % n;
                    let vorher = h.belegt();
                    let q = unsafe { h.verkleinern(p, neu) };
                    vorn += usize::from(q != p);
                    assert!(q <= p);
                    kuerzer += vorher - h.belegt();
                    (lebend[i].0, lebend[i].1) = (q, neu);
                }
                0 if !lebend.is_empty() => {
                    let (p, n, m) = lebend.swap_remove(naechste() % lebend.len());
                    assert!(unsafe { core::slice::from_raw_parts(p, n) }.iter().all(|&b| b == m), "Inhalt");
                    assert!(unsafe { h.free(p) });
                }
                1 | 2 if !lebend.is_empty() => {
                    let i = naechste() % lebend.len();
                    let (p, n, m) = lebend[i];
                    let neu = n + naechste() % 9000;
                    if unsafe { h.vergroessern(p, neu) } {
                        ort += 1;
                        unsafe { p.add(n).write_bytes(m, neu - n) };
                        lebend[i].1 = neu;
                    } else {
                        nicht += 1;
                    }
                }
                _ => {
                    let n = 1 + naechste() % if k % 7 == 0 { 20_000 } else { 600 };
                    let p = h.alloc(n, 1 << (naechste() % 8));
                    if !p.is_null() {
                        unsafe { p.write_bytes(k as u8, n) };
                        lebend.push((p, n, k as u8));
                    }
                }
            }
        }
        assert!(ort > 500 && nicht > 500 && kuerzer > 1 << 20 && vorn > 100, "{ort} am Ort, {nicht} nicht, {kuerzer} Bytes weniger, {vorn} zogen um");
        for (p, n, m) in lebend {
            assert!(unsafe { core::slice::from_raw_parts(p, n) }.iter().all(|&b| b == m), "Inhalt");
            assert!(unsafe { h.free(p) });
        }
        assert_eq!((h.belegt(), h.freie_bloecke()), (0, 1));
    }

    /// Kleine Blöcke kommen ohne Suche aus ihrer Klasse; gleich grosse
    /// Blöcke werden wiederverwendet.
    #[test]
    fn kleine_bloecke_ohne_suche() {
        let _z = ZAEHLER_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        // Die Zähler gelten für alle Heaps, andere Tests zählen mit: Es gilt
        // ein Durchgang, in dem gerade keiner rechnet.
        let mut stand = (0, 0);
        for _ in 0..200 {
            stand = kleine_wieder();
            if stand.1 < stand.0 {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("Schritte {} bei {} Aufrufen", stand.1, stand.0);
    }

    fn kleine_wieder() -> (usize, usize) {
        let (_v, h) = bereich(1024 * 1024);
        let h = unsafe { &*h };
        // Blöcke verschiedener Grösse freigeben (Lücken), dann gleich
        // grosse wieder belegen: dieselben Adressen, keine Schritte
        let z: Vec<_> = (0..2000).map(|i| h.alloc(16 + (i % 20) * 8, 8)).collect();
        for &p in z.iter().step_by(2) {
            unsafe { h.free(p) };
        }
        zaehler(true);
        let mut wieder = Vec::new();
        for i in (0..2000).step_by(2) {
            let p = h.alloc(16 + (i % 20) * 8, 8);
            assert!(z.contains(&p), "Block {i} wiederverwendet");
            wieder.push(p);
        }
        let (aufrufe, schritte) = zaehler(false);
        assert!(aufrufe >= 1000);
        (aufrufe, schritte)
    }

    /// Grosser Block passt erst, wenn die kleinen freien Blöcke wieder
    /// verschmolzen sind.
    #[test]
    fn gross_nach_vielen_kleinen() {
        let (_v, h) = bereich(64 * 1024);
        let h = unsafe { &*h };
        let mut z = Vec::new();
        loop {
            let p = h.alloc(40, 8);
            if p.is_null() {
                break;
            }
            z.push(p);
        }
        assert!(h.alloc(8 * 1024, 8).is_null(), "voll");
        for &p in &z {
            unsafe { h.free(p) };
        }
        // alles klein freigegeben: grosser Block erst nach dem Zusammenführen
        let g = h.alloc(32 * 1024, 8);
        assert!(!g.is_null(), "grosser Block nach dem Zusammenführen");
        unsafe { h.free(g) };
        assert_eq!(h.belegt(), 0);
        assert_eq!(h.freie_bloecke(), 1);
    }

    /// M7: browserähnliche Last – viele lebende Blöcke gemischter Grösse
    /// (16 B bis 64 KB, meist klein), zufällig belegt und freigegeben, Heap
    /// fast voll (Zerstückelung). Misst die durchlaufenen Knoten je Aufruf
    /// (`zaehler`); Grenze siehe M7 in PLAN.
    #[test]
    fn zerstueckelt_ohne_lange_suche() {
        let _z = ZAEHLER_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        let (_v, h) = bereich(8 * 1024 * 1024);
        let h = unsafe { &*h };
        let mut zufall = 0x1234_5678u32;
        let mut naechste = || {
            zufall ^= zufall << 13;
            zufall ^= zufall >> 17;
            zufall ^= zufall << 5;
            zufall
        };
        let mut lebend: Vec<*mut u8> = Vec::new();
        // 1. füllen: meist kleine Blöcke (Knoten, Texte), dazwischen 1–8 KB
        loop {
            let r = naechste();
            let g = if r % 8 == 0 { 1024 + (r >> 8) as usize % 7168 } else { 24 + (r >> 8) as usize % 400 };
            let p = h.alloc(g, 8);
            if p.is_null() {
                break;
            }
            lebend.push(p);
        }
        // 2. die Hälfte verstreut freigeben (Seite verlassen, Teile bleiben)
        for i in (0..lebend.len()).rev() {
            if naechste() % 2 == 0 {
                unsafe { h.free(lebend.swap_remove(i)) };
            }
        }
        let _ = zaehler(true);
        // 3. grosse Blöcke (Bilder), dann gemischt weiter
        let mut fehl = 0usize;
        for k in 0..60_000usize {
            let r = naechste();
            if k % 50 == 0 {
                let p = h.alloc(16 * 1024 + (r as usize % (48 * 1024)), 8);
                if p.is_null() { fehl += 1 } else { lebend.push(p) }
            } else if r % 2 == 0 && !lebend.is_empty() {
                let i = naechste() as usize % lebend.len();
                unsafe { h.free(lebend.swap_remove(i)) };
            } else {
                let g = if r % 8 == 0 { 1024 + (r >> 8) as usize % 7168 } else { 24 + (r >> 8) as usize % 400 };
                let p = h.alloc(g, 8);
                if p.is_null() { fehl += 1 } else { lebend.push(p) }
            }
        }
        let (aufrufe, schritte) = zaehler(false);
        let je = schritte as f64 / aufrufe.max(1) as f64;
        println!("M7: {aufrufe} Aufrufe, {schritte} Knoten ({je:.1} je Aufruf), {fehl} fehlgeschlagen, {} lebend", lebend.len());
        for p in lebend {
            unsafe { h.free(p) };
        }
        assert_eq!(h.belegt(), 0);
        assert!(je < 50.0, "Suche zu lang: {je:.1} Knoten je Aufruf");
    }
}
