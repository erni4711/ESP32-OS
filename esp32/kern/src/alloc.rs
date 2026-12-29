//! Globaler Allocator des Systems: Programm-Fäden belegen aus dem Heap ihres
//! Programms, Kern und System aus dem System-Heap. Freigegeben wird nach
//! Adresse – egal, welcher Faden freigibt.

use crate::bereichspool::Ort;
use crate::heap::Heap;
use crate::plattform::Plattform;
use core::ptr;
use core::sync::atomic::{AtomicPtr, AtomicU32, AtomicUsize, Ordering};
use std::alloc::{GlobalAlloc, Layout, System};

pub(crate) static PL: AtomicPtr<Plattform> = AtomicPtr::new(ptr::null_mut());

const MAX_REGIONEN: usize = 64;
static REGIONEN: [AtomicPtr<Heap>; MAX_REGIONEN] = [const { AtomicPtr::new(ptr::null_mut()) }; MAX_REGIONEN];

pub(crate) fn region_eintragen(h: *const Heap) -> bool {
    REGIONEN.iter().any(|r| {
        r.compare_exchange(ptr::null_mut(), h.cast_mut(), Ordering::AcqRel, Ordering::Relaxed)
            .is_ok()
    })
}

pub(crate) fn region_austragen(h: *const Heap) {
    for r in &REGIONEN {
        let _ = r.compare_exchange(h.cast_mut(), ptr::null_mut(), Ordering::AcqRel, Ordering::Relaxed);
    }
}

/// Anzahl eingetragener Programm-Heaps.
pub fn regionen() -> usize {
    REGIONEN.iter().filter(|r| !r.load(Ordering::Relaxed).is_null()).count()
}

fn region_von(p: *const u8) -> Option<&'static Heap> {
    for r in &REGIONEN {
        let h = r.load(Ordering::Acquire);
        if !h.is_null() {
            // SAFETY: eingetragene Heaps leben, bis sie ausgetragen werden.
            let h = unsafe { &*h };
            if h.enthaelt(p) {
                return Some(h);
            }
        }
    }
    None
}

/// Gehörte der Platz hier einem Programm, das ihn abgegeben hat und noch läuft?
/// (Auch mit der Sperre des Pools erlaubt: nimmt keine.)
pub(crate) fn abgegeben(p: usize) -> bool {
    REGIONEN.iter().any(|r| {
        // SAFETY: wie `region_von`.
        unsafe { r.load(Ordering::Acquire).as_ref() }.is_some_and(|h| h.gab_ab(p))
    })
}

// Notbelegungen: Ist der Heap eines Programms voll, wird die Belegung noch aus
// dem System bedient (das Programm endet bei der nächsten Systemfunktion).
// Diese Blöcke werden hier je Programm geführt und beim Aufräumen freigegeben.
const MAX_NOT: usize = 64;
/// M3: grösste Notbelegung aus dem System für ein Programm mit vollem Heap.
const NOT_MAX_BELEGUNG: usize = 64 * 1024;
/// M3: so viel System-Heap (grösster Block) bleibt bei Notbelegungen frei.
const NOT_RESERVE: usize = 512 * 1024;
/// Review 27.11.: in einem geschützten Abschnitt hält das Programm oft eine
/// gemeinsame Sperre (Shell-Zwischenspeicher); dort endet es nicht sofort
/// (am Board bliebe die Sperre für immer belegt), sondern beim nächsten
/// Systemaufruf. Notbelegungen dort bis zu dieser Grösse und mit dieser
/// kleineren Reserve.
const NOT_MAX_GESCHUETZT: usize = 256 * 1024;
const NOT_RESERVE_GESCHUETZT: usize = 128 * 1024;
static NOT_PTR: [AtomicUsize; MAX_NOT] = [const { AtomicUsize::new(0) }; MAX_NOT];
static NOT_GROESSE: [AtomicUsize; MAX_NOT] = [const { AtomicUsize::new(0) }; MAX_NOT];
static NOT_ALIGN: [AtomicUsize; MAX_NOT] = [const { AtomicUsize::new(0) }; MAX_NOT];
static NOT_PID: [AtomicU32; MAX_NOT] = [const { AtomicU32::new(0) }; MAX_NOT];
static NOT_ANZ: AtomicUsize = AtomicUsize::new(0);

// Letzte gescheiterte Rust-Belegung im Heap eines Programms (Byte): Grösse,
// freier Platz und grösster freier Block in dem Moment.
static VOLL_GROESSE: AtomicUsize = AtomicUsize::new(0);
static VOLL_FREI: AtomicUsize = AtomicUsize::new(0);
static VOLL_BLOCK: AtomicUsize = AtomicUsize::new(0);

/// Letzte gescheiterte Rust-Belegung im Heap eines Programms (Grösse, frei,
/// grösster Block in Byte) und zurücksetzen; None, wenn seit dem letzten
/// Aufruf keine scheiterte (z. B. „Speicher voll“ wegen des Fensterpuffers).
pub fn letzte_volle_belegung() -> Option<(usize, usize, usize)> {
    let g = VOLL_GROESSE.swap(0, Ordering::Relaxed);
    (g > 0).then(|| (g, VOLL_FREI.load(Ordering::Relaxed), VOLL_BLOCK.load(Ordering::Relaxed)))
}

fn not_eintragen(p: *mut u8, l: Layout, pid: u32) -> bool {
    for i in 0..MAX_NOT {
        if NOT_PTR[i].compare_exchange(0, usize::MAX, Ordering::AcqRel, Ordering::Relaxed).is_ok() {
            NOT_GROESSE[i].store(l.size(), Ordering::Relaxed);
            NOT_ALIGN[i].store(l.align(), Ordering::Relaxed);
            NOT_PID[i].store(pid, Ordering::Relaxed);
            NOT_ANZ.fetch_add(1, Ordering::AcqRel);
            NOT_PTR[i].store(p as usize, Ordering::Release);
            return true;
        }
    }
    false
}

/// Ein grosses Bild des Systems (aus dem Kern-Abschnitt) gehört nun dem
/// Programm `pid`: Es gibt es selbst zurück, oder sein Ende tut es. false:
/// kein Platz mehr in der Liste, das Bild bleibt beim Rufer.
pub(crate) fn dem_programm(v: &Vec<u16>, pid: u32) -> bool {
    Layout::array::<u16>(v.capacity()).is_ok_and(|l| l.size() > 0 && not_eintragen(v.as_ptr() as *mut u8, l, pid))
}

fn not_austragen(p: *mut u8) {
    if NOT_ANZ.load(Ordering::Acquire) == 0 {
        return;
    }
    for i in 0..MAX_NOT {
        if NOT_PTR[i].compare_exchange(p as usize, 0, Ordering::AcqRel, Ordering::Relaxed).is_ok() {
            NOT_ANZ.fetch_sub(1, Ordering::AcqRel);
            return;
        }
    }
}

/// Gibt alle noch offenen Notbelegungen eines beendeten Programms frei.
pub(crate) fn not_freigeben(pid: u32) {
    for i in 0..MAX_NOT {
        let p = NOT_PTR[i].load(Ordering::Acquire);
        if p != 0 && p != usize::MAX && NOT_PID[i].load(Ordering::Relaxed) == pid
            && NOT_PTR[i].compare_exchange(p, 0, Ordering::AcqRel, Ordering::Relaxed).is_ok()
        {
            NOT_ANZ.fetch_sub(1, Ordering::AcqRel);
            let l = Layout::from_size_align(NOT_GROESSE[i].load(Ordering::Relaxed), NOT_ALIGN[i].load(Ordering::Relaxed));
            if let Ok(l) = l {
                // gezählt wurde er bei der Belegung (system_zaehlen)
                SYSTEM_BYTES.fetch_sub(l.size() as isize, Ordering::Relaxed);
                gross_zaehlen(l.size(), false);
                #[cfg(not(target_os = "espidf"))]
                spur::frei(p as *mut u8);
                #[cfg(not(target_os = "espidf"))]
                spur::pc_frei(p as *mut u8);
                if crate::bereichspool::gross_frei(p).is_none() {
                    // SAFETY: Block stammt aus System.alloc mit diesem Layout.
                    unsafe { System.dealloc(p as *mut u8, gerade(l)) };
                }
            }
        }
    }
}

/// Anzahl offener Notbelegungen (Tests).
pub fn notbelegungen() -> usize {
    NOT_ANZ.load(Ordering::Acquire)
}

pub(crate) fn not_belegt(pid: u32) -> usize {
    (0..MAX_NOT).filter_map(|i| {
        let pointer = NOT_PTR[i].load(Ordering::Acquire);
        if pointer == 0 || pointer == usize::MAX || NOT_PID[i].load(Ordering::Relaxed) != pid {
            return None;
        }
        let size = NOT_GROESSE[i].load(Ordering::Relaxed);
        (NOT_PTR[i].load(Ordering::Acquire) == pointer).then_some(size)
    }).sum()
}

/// Heap des laufenden Programm-Fadens, falls nicht gerade Kern-Code läuft.
fn programm_heap() -> Option<(&'static Heap, *mut crate::prozess::Faden)> {
    let pl = PL.load(Ordering::Acquire);
    if pl.is_null() {
        return None;
    }
    // SAFETY: PL zeigt auf eine `'static`-Plattform.
    let f = unsafe { ((*pl).faden_lesen)() };
    if f.is_null() {
        return None;
    }
    // SAFETY: Faden gehört diesem Thread und lebt, solange er gesetzt ist.
    unsafe {
        if (*f).im_kern.load(core::sync::atomic::Ordering::Relaxed) != 0 {
            return None;
        }
        Some((&*(*f).heap, f))
    }
}

/// M8 (Lecksuche): Bytes, die gerade im System-Heap belegt sind (über
/// diesen Allokator; Board und PC). Ein PC-Test öffnet und schliesst
/// Programme und vergleicht den Stand.
static SYSTEM_BYTES: core::sync::atomic::AtomicIsize = core::sync::atomic::AtomicIsize::new(0);

/// Belegte Bytes im System-Heap über [`KernAlloc`] (siehe [`SYSTEM_BYTES`]).
pub fn system_belegt() -> isize {
    SYSTEM_BYTES.load(Ordering::Relaxed)
}

/// Ab dieser Grösse führt [`GROSSE`] die Blöcke des Systems.
const GROSS_ZAEHLEN: usize = 16 * 1024;
/// Je Grösse (KB << 16) die Anzahl der Blöcke im System-Heap: Ein Log vom
/// Board sagt damit, was dort liegt – der Aufrufer ist an der Grösse zu
/// erkennen (Bild, Glas, Symbol).
static GROSSE: [AtomicU32; 64] = [const { AtomicU32::new(0) }; 64];

fn gross_zaehlen(n: usize, dazu: bool) {
    if n < GROSS_ZAEHLEN {
        return;
    }
    let kb = ((n / 1024) as u32).min(0xFFFF);
    let mit = |ist: &dyn Fn(u32) -> bool, neu: &dyn Fn(u32) -> u32| {
        GROSSE.iter().any(|g| {
            let mut w = g.load(Ordering::Relaxed);
            while ist(w) {
                match g.compare_exchange_weak(w, neu(w), Ordering::Relaxed, Ordering::Relaxed) {
                    Ok(_) => return true,
                    Err(jetzt) => w = jetzt,
                }
            }
            false
        })
    };
    if dazu {
        // (ein leerer Platz gehört der nächsten neuen Grösse)
        let _ = mit(&|w| w >> 16 == kb && w & 0xFFFF != 0, &|w| w + 1) || mit(&|w| w & 0xFFFF == 0, &|_| kb << 16 | 1);
    } else {
        mit(&|w| w >> 16 == kb && w & 0xFFFF != 0, &|w| w - 1);
    }
}

/// Grosse Blöcke im System-Heap: (KB, Anzahl), was am meisten belegt zuerst.
pub fn grosse_bloecke() -> Vec<(u32, u32)> {
    let mut v: Vec<(u32, u32)> = GROSSE.iter().map(|g| g.load(Ordering::Relaxed)).filter(|w| w & 0xFFFF != 0).map(|w| (w >> 16, w & 0xFFFF)).collect();
    crate::ordnen::Ordnen::ordnen_je(&mut v[..], |&(kb, n)| core::cmp::Reverse(kb * n));
    v
}

pub(crate) fn system_zaehlen(p: *mut u8, n: usize) -> *mut u8 {
    if !p.is_null() {
        SYSTEM_BYTES.fetch_add(n as isize, Ordering::Relaxed);
        gross_zaehlen(n, true);
        #[cfg(not(target_os = "espidf"))]
        if crate::bereichspool::enthaelt(p as usize) {
            crate::bereichspool::UNGEZAEHLT.fetch_sub(n, Ordering::SeqCst);
        }
        #[cfg(not(target_os = "espidf"))]
        spur::belegt(p, n);
        #[cfg(not(target_os = "espidf"))]
        spur::pc_belegt(p, n);
    }
    p
}

pub(crate) fn system_frei_zaehlen(_p: *mut u8, n: usize) {
    SYSTEM_BYTES.fetch_sub(n as isize, Ordering::Relaxed);
    #[cfg(not(target_os = "espidf"))]
    spur::frei(_p);
    #[cfg(not(target_os = "espidf"))]
    spur::pc_frei(_p);
}

/// Q4 (nur PC-Tests): Belegungen im System-Heap mit Backtrace, um zu
/// finden, wer Speicher anlegt, der nach dem Ende eines Programms liegen
/// bleibt (`spur_starten` / `spur_offen`).
#[cfg(not(target_os = "espidf"))]
pub mod spur {
    use std::cell::Cell;
    use std::collections::HashMap;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};
    static AN: AtomicBool = AtomicBool::new(false);
    static OFFEN: Mutex<Option<HashMap<usize, (usize, String)>>> = Mutex::new(None);
    thread_local! {
        static DRIN: Cell<bool> = const { Cell::new(false) };
    }
    fn mit<R>(f: impl FnOnce() -> R) -> Option<R> {
        if !AN.load(Ordering::Relaxed) || DRIN.try_with(Cell::get).unwrap_or(true) {
            return None;
        }
        let _ = DRIN.try_with(|d| d.set(true));
        let r = f();
        let _ = DRIN.try_with(|d| d.set(false));
        Some(r)
    }
    /// Aufrufstapel nur für Blöcke ab dieser Grösse (0 = alle; das Auflösen
    /// je Belegung ist langsam – für eine Bestandsaufnahme reichen die
    /// grossen, M6).
    pub static AB_GROESSE: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);
    /// Statt der Tabelle hier bekommt der Test selbst jede Belegung (true)
    /// und Freigabe zu sehen, etwa um rohe Rücksprungadressen zu merken: Sie
    /// aufzulösen verklemmt sich mitten im Allokator mit startenden Fäden.
    /// Was er dabei belegt, sieht er nicht.
    pub static BEOBACHTER: std::sync::OnceLock<fn(*mut u8, usize, bool)> = std::sync::OnceLock::new();
    pub(crate) fn belegt(p: *mut u8, n: usize) {
        mit(|| {
            if let Some(f) = BEOBACHTER.get() {
                return f(p, n, true);
            }
            let bt = if n >= AB_GROESSE.load(Ordering::Relaxed) { std::backtrace::Backtrace::force_capture().to_string() } else { String::from("(klein)") };
            OFFEN.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(p as usize, (n, bt));
        });
    }
    // Belegungen der PC-Plattform beim Start eines Threads (std::thread:
    // Name, Thread-Daten) – bleiben im Testmodus „ohne Abwickeln“ liegen,
    // am Board gibt es sie nicht; der Lecktest zieht sie ab.
    thread_local! {
        pub(crate) static PC_START: Cell<bool> = const { Cell::new(false) };
    }
    static PC_INTERN: Mutex<Option<HashMap<usize, usize>>> = Mutex::new(None);
    static PC_SUMME: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
    pub(crate) fn pc_belegt(p: *mut u8, n: usize) {
        // (nicht mitten im Eintragen der Spur: `DRIN` gälte danach nicht mehr,
        // und sie sperrte sich beim Wachsen ihrer Tabelle selbst)
        if PC_START.try_with(Cell::get).unwrap_or(false) && !DRIN.try_with(Cell::get).unwrap_or(true) {
            let _ = PC_START.try_with(|c| c.set(false));
            // die Tabelle selbst belegt und gibt frei (Wachsen): nicht erneut
            // sperren (`DRIN`)
            let _ = DRIN.try_with(|d| d.set(true));
            PC_INTERN.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(p as usize, n);
            let _ = DRIN.try_with(|d| d.set(false));
            PC_SUMME.fetch_add(n as isize, Ordering::Relaxed);
            let _ = PC_START.try_with(|c| c.set(true));
        }
    }
    pub(crate) fn pc_frei(p: *mut u8) {
        if DRIN.try_with(Cell::get).unwrap_or(true) {
            return;
        }
        let _ = DRIN.try_with(|d| d.set(true));
        let n = PC_INTERN.lock().unwrap_or_else(|e| e.into_inner()).as_mut().and_then(|m| m.remove(&(p as usize)));
        let _ = DRIN.try_with(|d| d.set(false));
        if let Some(n) = n {
            PC_SUMME.fetch_sub(n as isize, Ordering::Relaxed);
        }
    }
    /// Noch belegte Bytes der PC-Plattform beim Thread-Start (siehe oben).
    pub fn pc_plattform_belegt() -> isize {
        PC_SUMME.load(Ordering::Relaxed)
    }
    pub(crate) fn frei(p: *mut u8) {
        mit(|| {
            if let Some(f) = BEOBACHTER.get() {
                return f(p, 0, false);
            }
            if let Some(m) = OFFEN.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                m.remove(&(p as usize));
            }
        });
    }
    /// Spur leeren und einschalten.
    pub fn spur_starten() {
        mit(|| ());
        *OFFEN.lock().unwrap_or_else(|e| e.into_inner()) = Some(HashMap::new());
        AN.store(true, Ordering::Relaxed);
    }
    /// Spur ausschalten; noch belegte Blöcke (Grösse, Backtrace).
    pub fn spur_offen() -> Vec<(usize, String)> {
        AN.store(false, Ordering::Relaxed);
        OFFEN.lock().unwrap_or_else(|e| e.into_inner()).take().map(|m| m.into_values().collect()).unwrap_or_default()
    }
}

/// Z119: Ab dieser Grösse darf ein Block des Systems im Pool der Programme
/// liegen (kleinere blieben dort als Krümel zwischen den Bereichen).
const IM_POOL_AB: usize = 8 * 1024;
/// Ab dieser Grösse zählt, ob der System-Heap danach noch einen grossen
/// Block hat; darunter genügt der gesamte freie Platz.
const GROSS_AB: usize = 128 * 1024;
/// So viel behält der System-Heap, solange der Pool Platz hat.
const HEAP_SCHONEN: usize = 512 * 1024;

/// Ab dieser Grösse ist ein Block meist ein Bild und beginnt an einer geraden
/// Stelle.
const GERADE_AB: usize = 64 * 1024;

/// Der Speicher am Board liefert 128 Byte am Stück. Liegt ein Bild dazu krumm,
/// kostet jede Zeile einer Kachel zwei Zugriffe statt einen, und das
/// Schneiden macht mehr Stücke: Dieselbe Liste rollte am Waveshare je nach
/// Glück mit 14,3 oder mit 16 ms je Bild (26.12.). Belegt und freigegeben wird
/// immer mit diesem Layout.
fn gerade(l: Layout) -> Layout {
    if l.size() < GERADE_AB { l } else { l.align_to(crate::bereichspool::AUSRICHTUNG).unwrap_or(l) }
}

/// Ist der System-Heap für einen Block von `n` Bytes zu voll oder zu
/// zerstückelt, um danach noch gesund zu sein?
fn heap_knapp(n: usize) -> bool {
    let pl = PL.load(Ordering::Acquire);
    // SAFETY: PL zeigt auf eine `'static`-Plattform.
    !pl.is_null() && unsafe { if n >= GROSS_AB { ((*pl).system_frei)() } else { ((*pl).system_frei_gesamt)() } } < n + HEAP_SCHONEN
}

/// Block für das System: aus seinem Heap, solange der gesund ist; sonst aus
/// dem Pool der Programme. Hat der keinen Platz, doch aus dem Heap.
///
/// # Safety
/// Gültiges Layout (Grösse > 0).
unsafe fn system_holen(l: Layout, null: bool) -> *mut u8 {
    use crate::bereichspool as pool;
    let darf = l.size() >= IM_POOL_AB && l.align() <= pool::AUSRICHTUNG && pool::angelegt();
    let aus_pool = |ort| {
        let p = pool::gross_holen(l.size(), ort);
        if null && !p.is_null() {
            // SAFETY: frischer Block dieser Grösse.
            unsafe { p.write_bytes(0, l.size()) };
        }
        p
    };
    let knapp = darf && heap_knapp(l.size());
    if knapp {
        let p = aus_pool(Ort::Oben);
        if !p.is_null() {
            return p;
        }
    }
    // SAFETY: gültiges Layout laut Vertrag.
    let p = unsafe { if null { System.alloc_zeroed(gerade(l)) } else { System.alloc(gerade(l)) } };
    // (nun gleich wo)
    if p.is_null() && darf { aus_pool(Ort::Unten) } else { p }
}

/// Platz für `n` Punkte im Pool der Programme. None: kein Pool oder kein
/// Platz.
pub(crate) fn im_pool<T: Copy>(n: usize, ort: Ort) -> Option<Vec<T>> {
    let l = Layout::array::<T>(n).ok().filter(|l| l.size() > 0)?;
    let p = crate::bereichspool::gross_holen(l.size(), ort);
    if p.is_null() {
        return None;
    }
    system_zaehlen(p, l.size());
    // SAFETY: frischer Block für `n` Punkte, gezählt wie von `KernAlloc`; der
    // gibt ihn nach der Adresse zurück.
    Some(unsafe { Vec::from_raw_parts(p.cast(), 0, n) })
}

/// Liegt ein Bild des Systems im Pool der Programme und ist weiter oben Platz
/// dafür, zieht es dorthin um (true), auch in die Lücke gleich über ihm, die
/// kleiner ist als es selbst. Der Rufer hält, was es schützt.
pub fn im_pool_hoeher<T: Copy>(v: &mut Vec<T>) -> bool {
    let ab = v.as_ptr() as usize;
    if !crate::bereichspool::enthaelt(ab) || im_pool_nach(v, Ort::Ueber(ab)) {
        return crate::bereichspool::enthaelt(ab);
    }
    let da = crate::bereichspool::umweg(ab) && im_pool_nach(v, Ort::Unter(ab));
    if da {
        // (nimmt eben jemand den Platz, rückt es das nächste Mal)
        im_pool_nach(v, Ort::Um(ab));
    }
    da
}

/// Kleines, das immer bleibt, aus dem Pool holen: in den Heap des Systems,
/// solange der es verträgt, sonst weiter nach oben (true: es zog um).
pub fn aus_dem_weg<T: Copy>(v: &mut Vec<T>) -> bool {
    aus_dem_pool(v) || im_pool_hoeher(v)
}

/// Dasselbe dorthin, wo `ort` sagt.
pub(crate) fn im_pool_nach<T: Copy>(v: &mut Vec<T>, ort: Ort) -> bool {
    crate::kern_abschnitt(|| {
        let Some(mut neu) = im_pool(v.len(), ort) else { return false };
        neu.extend_from_slice(v);
        *v = neu;
        true
    })
}

/// Bleiben dem Heap des Systems nach `n` Bytes noch [`HEAP_MINDEST`]? Der Pool
/// zählt nicht mit: Kleine Belegungen haben nur diesen Heap.
fn heap_reicht(n: usize) -> bool {
    crate::prozess::system_heap_frei() >= n + HEAP_MINDEST
}
/// Mehr als [`crate::prozess`] für ein weiteres Programm verlangt.
const HEAP_MINDEST: usize = 384 * 1024;

/// Hat das System `n` Bytes übrig, im Pool oder in seinem Heap? Für das, was
/// auch ohne sie geht.
pub(crate) fn uebrig(n: usize) -> bool {
    heap_reicht(n) || crate::bereichspool::stand().is_some_and(|s| s.1 >= n)
}

/// Platz im Heap des Systems, auch wenn der schon knapp ist, solange danach
/// noch [`HEAP_MINDEST`] bleiben: für Kleines, das lange bleibt. Mitten im Pool
/// teilte es den freien Platz, sobald die Bilder um es fort sind, und der
/// Browser fand keinen mehr am Stück (Test `speicher_waveshare`, 26.12.).
pub(crate) fn im_system<T>(n: usize) -> Option<Vec<T>> {
    let l = Layout::array::<T>(n).ok().filter(|l| l.size() > 0)?;
    if !heap_reicht(l.size()) {
        return None;
    }
    // SAFETY: gültiges Layout; gezählt wie von `KernAlloc`, der es nach der
    // Adresse zurückgibt.
    let p = system_zaehlen(unsafe { System.alloc(gerade(l)) }, l.size());
    (!p.is_null()).then(|| unsafe { Vec::from_raw_parts(p.cast(), 0, n) })
}

/// Liegt `v` im Pool, zieht es in den Heap des Systems um (true).
pub(crate) fn aus_dem_pool<T>(v: &mut Vec<T>) -> bool {
    crate::bereichspool::enthaelt(v.as_ptr() as usize)
        && crate::kern_abschnitt(|| {
            let Some(mut neu) = im_system(v.capacity()) else { return false };
            neu.append(v);
            *v = neu;
            true
        })
}

/// Platz für `n` Punkte, die weichen können (Fensterbild, fertiges Glas) oder
/// nur kurz da sind: im Heap des Systems, solange der gesund ist, sonst unten
/// im Pool. Ausserhalb des Kern-Abschnitts wie immer im Heap des Programms.
pub(crate) fn platz_auf_zeit(n: usize) -> Option<Vec<u16>> {
    let knapp = programm_heap().is_none() && 2 * n >= IM_POOL_AB && heap_knapp(2 * n);
    let unten = if knapp { im_pool(n, Ort::Unten) } else { None };
    unten.or_else(|| {
        let mut v = Vec::new();
        v.try_reserve_exact(n).ok().map(|_| v)
    })
}

/// Stücke, die der Kern aus dem Heap eines Programms hat (Adressen).
static GELIEHEN: std::sync::Mutex<Vec<usize>> = std::sync::Mutex::new(Vec::new());

/// Platz für Punkte ohne Inhalt, den der Kern hält: im Heap des Systems oder
/// geliehen aus dem des Programms, für das er da ist. Endet es vorher, bleibt
/// sein Bereich, bis der Platz zurück ist ([`geliehen`]).
pub(crate) struct Platz {
    px: core::mem::ManuallyDrop<Vec<u16>>,
    geliehen: bool,
}

impl Platz {
    pub(crate) fn im_system(n: usize) -> Option<Platz> {
        let mut px = Vec::new();
        px.try_reserve_exact(n).ok()?;
        Some(Platz { px: core::mem::ManuallyDrop::new(px), geliehen: false })
    }

    /// Im Pool der Programme, wenn dort danach noch ein Stück von `rest` Byte
    /// am Stück frei ist: für etwas, das nur kurz steht.
    pub(crate) fn im_pool(n: usize, rest: usize) -> Option<Platz> {
        let stueck = crate::bereichspool::stand()?.1;
        let px = if stueck >= 2 * n + rest { im_pool(n, Ort::Unten) } else { None };
        px.map(|v| Platz { px: core::mem::ManuallyDrop::new(v), geliehen: false })
    }

    /// Im Heap des laufenden Programms, wenn ihm danach noch `rest` Byte
    /// bleiben.
    pub(crate) fn im_programm(n: usize, rest: usize) -> Option<Platz> {
        let f = crate::prozess::faden();
        // SAFETY: eigener Faden; sein Heap lebt, solange er läuft.
        let h = unsafe { f.as_ref()?.heap.as_ref()? };
        let l = Layout::array::<u16>(n).ok().filter(|l| l.size() > 0)?;
        if h.frei() < l.size() + rest || !h.passt_am_stueck(l.size() + 1024) {
            return None;
        }
        crate::kern_abschnitt(|| {
            let p = h.alloc(l.size(), gerade(l).align());
            if p.is_null() {
                return None;
            }
            GELIEHEN.lock().unwrap_or_else(|e| e.into_inner()).push(p as usize);
            // SAFETY: frischer Block für `n` Punkte; `Drop` gibt ihn zurück.
            Some(Platz { px: core::mem::ManuallyDrop::new(unsafe { Vec::from_raw_parts(p.cast(), 0, n) }), geliehen: true })
        })
    }

    pub(crate) fn anfang(&self) -> *mut u16 {
        self.px.as_ptr().cast_mut()
    }
}

impl Drop for Platz {
    fn drop(&mut self) {
        if !self.geliehen {
            // SAFETY: genau einmal, danach benutzt ihn niemand.
            unsafe { core::mem::ManuallyDrop::drop(&mut self.px) };
            return;
        }
        crate::kern_abschnitt(|| {
            let p = self.anfang().cast::<u8>();
            // (ist das Programm fort, geht der Platz mit seinem Bereich)
            if let Some(h) = region_von(p) {
                // SAFETY: `p` stammt aus diesem Heap.
                unsafe { h.free(p) };
            }
            GELIEHEN.lock().unwrap_or_else(|e| e.into_inner()).retain(|&a| a != p as usize);
        });
    }
}

/// Hält der Kern noch etwas aus dem Bereich ab `basis`?
pub(crate) fn geliehen(basis: usize, laenge: usize) -> bool {
    GELIEHEN.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|a| (basis..basis + laenge).contains(a))
}

/// Am Board legt eine Sperre der Standardbibliothek ihr Objekt (acht Byte)
/// erst beim ersten Sperren an – im Heap dessen, der sie zuerst nimmt. War
/// das ein Programm und die Sperre gehört dem System (`static`), zeigte sie
/// nach dessen Ende in fremden Speicher (Absturz beim nächsten Fenster).
/// Blöcke dieser Form liegen darum immer beim System.
fn ist_sperre(l: Layout) -> bool {
    cfg!(any(target_os = "espidf", test)) && l.size() == 8 && l.align() == 8
}

/// `#[global_allocator]` des Systems (Board und PC).
pub struct KernAlloc;

// SAFETY: Belegen/Freigeben je Heap unter dessen Sperre; System-Heap ist
// thread-sicher.
unsafe impl GlobalAlloc for KernAlloc {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if let Some((h, f)) = programm_heap() {
            if ist_sperre(l) {
                // SAFETY: gültiges Layout laut Vertrag.
                return system_zaehlen(unsafe { System.alloc(l) }, l.size());
            }
            if ist_sperre(l) {
                // SAFETY: gültiges Layout laut Vertrag.
                return system_zaehlen(unsafe { System.alloc(l) }, l.size());
            }
            #[cfg(feature = "native-global-heap")]
            let p = match crate::prozess::eigener_global_heap() {
                Some(heap) => heap.alloc(l),
                None => h.alloc(l.size(), l.align()),
            };
            #[cfg(not(feature = "native-global-heap"))]
            let p = h.alloc(l.size(), l.align());
            if !p.is_null() {
                return p;
            }
            // Y2: zuerst die Notreserve des Programms freigeben und es noch
            // einmal versuchen – das Programm merkt es an
            // `notreserve_benutzt` und kann selbst Speicher abgeben
            if h.notreserve_freigeben() {
                let p = h.alloc(l.size(), l.align());
                if !p.is_null() {
                    return p;
                }
            }
            // Programm-Heap voll: diese Belegung noch aus dem System bedienen,
            // das Programm wird bei der nächsten Systemfunktion beendet.
            // Für die Absturzmeldung (Extremtest X4): was scheiterte, bei
            // wie viel freiem Platz und welchem grössten Block.
            let frei = h.groesse().saturating_sub(h.belegt());
            let block = h.groesster_freier_block();
            VOLL_GROESSE.store(l.size(), Ordering::Relaxed);
            VOLL_FREI.store(frei, Ordering::Relaxed);
            VOLL_BLOCK.store(block, Ordering::Relaxed);
            // SAFETY: eigener Faden.
            let pid = unsafe {
                if (*f).fehlbelegung.get().is_none() {
                    (*f).fehlbelegung.set(Some((l.size(), frei, block)));
                }
                (*f).speicher_voll.set(true);
                (*f).pid
            };
            // M3 (feste Grenzen): nur kleine Notbelegungen und nur, solange
            // der System-Heap Reserve hat – eine grosse Belegung (Bild im
            // Browser) leerte sonst den System-Heap und das ganze System
            // stürzte ab. Dann endet das Programm sofort (nur auf
            // Plattformen ohne Abwickeln: der Faden hält dort einfach an).
            let pl = PL.load(Ordering::Acquire);
            // SAFETY: PL zeigt auf eine `'static`-Plattform.
            if !pl.is_null() && unsafe { (*pl).panik_beendet_task } {
                // SAFETY: wie oben.
                let frei = unsafe { ((*pl).system_frei)() };
                // SAFETY: eigener Faden.
                let geschuetzt = unsafe { (*f).geschuetzt.load(Ordering::Relaxed) } > 0;
                let (max, reserve) = if geschuetzt { (NOT_MAX_GESCHUETZT, NOT_RESERVE_GESCHUETZT) } else { (NOT_MAX_BELEGUNG, NOT_RESERVE) };
                if l.size() > max || frei < l.size().saturating_add(reserve) || NOT_ANZ.load(Ordering::Acquire) >= MAX_NOT {
                    crate::prozess::beende_selbst(crate::prozess::Ende::SpeicherVoll);
                }
            }
            // SAFETY: gültiges Layout laut Vertrag.
            let p = system_zaehlen(unsafe { System.alloc(gerade(l)) }, l.size());
            if !p.is_null() {
                not_eintragen(p, l, pid);
            }
            return p;
        }
        // SAFETY: gültiges Layout laut Vertrag.
        system_zaehlen(unsafe { system_holen(l, false) }, l.size())
    }

    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        if programm_heap().is_some() {
            // SAFETY: wie `alloc`.
            let p = unsafe { self.alloc(l) };
            if !p.is_null() {
                // SAFETY: frisch belegt, l.size() Bytes.
                unsafe { p.write_bytes(0, l.size()) };
            }
            return p;
        }
        // SAFETY: gültiges Layout.
        system_zaehlen(unsafe { system_holen(l, true) }, l.size())
    }

    /// Wächst eine Liste, bleibt sie, wo sie ist, wenn dahinter Platz ist.
    unsafe fn realloc(&self, p: *mut u8, l: Layout, neu: usize) -> *mut u8 {
        // SAFETY: p stammt aus diesem Heap und gehört dem Aufrufer; sonst wie
        // die Vorgabe von `GlobalAlloc`.
        unsafe {
            if let Some((h, _)) = programm_heap().filter(|(h, _)| h.enthaelt(p)) {
                if neu > l.size() {
                    if h.vergroessern(p, neu) {
                        return p;
                    }
                } else if l.size() - neu >= 4096 && l.align() <= 16 {
                    return h.verkleinern(p, neu);
                }
            }
            let q = self.alloc(Layout::from_size_align_unchecked(neu, l.align()));
            if !q.is_null() {
                ptr::copy_nonoverlapping(p, q, l.size().min(neu));
                self.dealloc(p, l);
            }
            q
        }
    }

    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        match region_von(p) {
            // SAFETY: p stammt aus diesem Heap.
            Some(h) => {
                if !unsafe { h.free(p) } {
                    crate::sys::freigabe_abgelehnt(p);
                }
            }
            None => {
                #[cfg(feature = "native-global-heap")]
                if crate::native_heap::free(p, None) { return; }
                // (zuerst: Wird das Programm hier beendet, gibt sein Ende ihn
                // nicht noch einmal frei)
                not_austragen(p);
                let im_pool = crate::bereichspool::gross_frei(p as usize);
                if im_pool == Some(false) {
                    crate::sys::freigabe_abgelehnt(p);
                    return;
                }
                SYSTEM_BYTES.fetch_sub(l.size() as isize, Ordering::Relaxed);
                gross_zaehlen(l.size(), false);
                #[cfg(not(target_os = "espidf"))]
                spur::frei(p);
                #[cfg(not(target_os = "espidf"))]
                spur::pc_frei(p);
                if im_pool.is_none() {
                    // SAFETY: p stammt aus dem System-Heap.
                    unsafe { System.dealloc(p, gerade(l)) }
                }
            }
        }
    }
}
