//! H5: Der Desktop kommt in Kacheln auf den Schirm, Punkt für Punkt.
//!
//! Der Bildspeicher und die Bilder der Fenster liegen im langsamen PSRAM, und
//! den fasst die CPU hier so wenig wie möglich an: Die 2D-DMA holt den Grund
//! einer Kachel (Hintergrund oder deckendes Fenster) ins interne RAM, dort
//! kommen Schatten, Ecken und Übergänge darüber, die Kachel wird um 90°
//! gedreht (SIMD) und die DMA bringt sie in den Bildspeicher. Holen und
//! Bringen sind zwei Ketten, die nie abreissen: Während die eine Kachel
//! entsteht, sind die nächsten schon unterwegs. Beide Kerne nehmen reihum die
//! nächste Kachel. Gemessen am Waveshare für das ganze Bild (1280 × 720):
//! über den Cache 41 ms, je Kachel nacheinander 22 ms, so 12,3 ms. Die Zeilen
//! einer Kachel müssen dafür im Bild gerade beginnen (`Welt::schneiden`);
//! krumm dauert es 17 ms.

use crate::board::{LCD_H, LCD_W};
use crate::display::FB_COUNT;
use crate::hw::{now_us, spawn_pinned};
use core::cell::UnsafeCell;
use core::mem::ManuallyDrop;
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicUsize, Ordering::{AcqRel, Acquire, Relaxed, Release}};
use esp_idf_svc::sys;
use kern::fenster::{Grund, Schleier};
use kern::grafik::Puffer;
use kern::kacheln::{ANTEILE, Anteil, Auftrag, Kachelschirm, gemessen, kachel};
use kern::mass::Mass;
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};

unsafe extern "C" {
    fn esp32os_kacheln_start() -> i32;
    fn esp32os_kachel_warten(platz: i32) -> bool;
    #[allow(clippy::too_many_arguments)]
    fn esp32os_kachel_senden(platz: i32, q: *const u16, qb: i32, qh: i32, qx: i32, qy: i32, z: *mut u16, zb: i32, zh: i32, zx: i32, zy: i32, b: i32, h: i32, cache: bool) -> i32;
    #[allow(clippy::too_many_arguments)]
    fn esp32os_block_kopieren(q: *const u16, qb: i32, qh: i32, qx: i32, qy: i32, z: *mut u16, zb: i32, zh: i32, zx: i32, zy: i32, b: i32, h: i32) -> i32;
    fn esp32os_cache_raus(p: *const u16, bytes: usize);
    fn esp32os_cache_weg(p: *mut u16, bytes: usize);
    fn esp32os_kachel_drehen(q: *const u16, qb: i32, z: *mut u16, b: i32, h: i32, um: bool);
    fn esp32os_strang_start() -> i32;
    /// Solange ein Bild entsteht, holt der WLAN-Treiber keine neuen Pakete ab.
    fn esp32os_bild_entsteht(ja: bool);
    fn esp32os_strang_beginnen() -> bool;
    fn esp32os_strang_beenden();
    #[allow(clippy::too_many_arguments)]
    fn esp32os_strang_senden(strang: i32, q: *const u16, qb: i32, qh: i32, qx: i32, qy: i32, z: *mut u16, zb: i32, zh: i32, zx: i32, zy: i32, b: i32, h: i32) -> *mut u32;
    /// `h` einzelne Zeilen ab `qy`, jede `s`-te (16.16) ab der Stelle `erste`,
    /// dicht untereinander nach `z`; `platz` < 8, `h` <= [`SAMMELN`].
    #[allow(clippy::too_many_arguments)]
    fn esp32os_strang_sammeln(strang: i32, platz: i32, q: *const u16, qb: i32, qh: i32, qx: i32, qy: i32, erste: i32, s: i32, z: *mut u16, zb: i32, zh: i32, b: i32, h: i32) -> *mut u32;
    /// `wach`: nicht schlafen, ein Bild wartet darauf.
    fn esp32os_strang_warten(marke: *mut u32, wach: bool) -> bool;
    fn esp32os_cache_intern(p: *mut u16, bytes: usize, raus: bool);
}

/// Ein Auftrag für die DMA: Rechteck `b` × `h` von (`qx`, `qy`) im Bild `q`
/// (`qb` × `qh`) nach (`zx`, `zy`) im Bild `z` (`zb` × `zh`).
#[derive(Clone, Copy)]
struct Kopie {
    q: *const u16,
    qm: (i32, i32),
    von: (i32, i32),
    z: *mut u16,
    zm: (i32, i32),
    nach: (i32, i32),
    masse: (i32, i32),
    /// Nur diese Zeilen holen ([`Grund::mager`])
    mager: Option<(i32, i32)>,
}

/// Die Plätze der DMA: Jeder nimmt einen Auftrag und wartet auf ihn.
/// Meist gehören uns für die Dauer eines Bilds zwei Kanalpaare (strang.c,
/// 2 µs je Auftrag); bekommen wir keines, geht es über den Treiber von
/// ESP-IDF (29 µs).
struct Plaetze {
    eigen: AtomicBool,
    marken: [AtomicPtr<u32>; PLAETZE],
}

impl Plaetze {
    fn beginnen(&self) {
        // SAFETY: `Kacheln::neu` hat alles eingerichtet; ein Bild auf einmal.
        self.eigen.store(unsafe { esp32os_strang_beginnen() }, Relaxed);
    }

    /// Alle Aufträge sind fertig: die Kanäle zurückgeben.
    fn beenden(&self) {
        // SAFETY: wie `beginnen`.
        unsafe { esp32os_strang_beenden() };
    }

    /// `intern`: So viele Punkte ab `q` hat die CPU eben erst geschrieben.
    ///
    /// # Safety
    /// Beide Rechtecke liegen in ihren Bildern, und die gelten, bis
    /// [`Plaetze::warten`] für diesen Platz zurückkehrt.
    unsafe fn senden(&self, platz: usize, k: Kopie, intern: usize) {
        let Kopie { q, qm, von, z, zm, nach, masse, mager } = k;
        let gut = unsafe {
            if self.eigen.load(Relaxed) {
                if intern > 0 {
                    esp32os_cache_intern(q.cast_mut(), intern * 2, true);
                }
                // reihum auf beide Kanalpaare, das zweite Bild einer Kachel
                // auf das andere: 12,3 statt 14,7 ms je ganzem Bild (Waveshare)
                // gegenüber einem Paar zum Holen und einem zum Bringen
                let strang = (platz as i32 ^ i32::from((ZWEITES..BRINGEN).contains(&platz))) & 1;
                let marke = match mager {
                    Some((erste, s)) => esp32os_strang_sammeln(strang, (platz % UNTERWEGS) as i32, q, qm.0, qm.1, von.0, von.1, erste, s, z, zm.0, zm.1, masse.0, masse.1),
                    None => esp32os_strang_senden(strang, q, qm.0, qm.1, von.0, von.1, z, zm.0, zm.1, nach.0, nach.1, masse.0, masse.1),
                };
                self.marken[platz].store(marke, Relaxed);
                true
            } else if let Some((erste, s)) = mager {
                // (der Treiber nimmt keine einzelnen Zeilen)
                for i in 0..masse.1 as usize {
                    let hoehe = von.1 as usize + kern::vorschau::stelle(erste + i as i32, s);
                    z.add(i * zm.0 as usize).copy_from_nonoverlapping(q.add(hoehe * qm.0 as usize + von.0 as usize), masse.0 as usize);
                }
                true
            } else {
                esp32os_kachel_senden(platz as i32, q, qm.0, qm.1, von.0, von.1, z, zm.0, zm.1, nach.0, nach.1, masse.0, masse.1, intern > 0) == 0
            }
        };
        if !gut {
            FEHLER.fetch_add(1, Relaxed);
        }
    }

    /// Ein Bild wartet darauf: Der Kern bleibt solange bei der Anzeige.
    fn warten(&self, platz: usize) {
        self.warten_auf(platz, true);
    }

    fn warten_auf(&self, platz: usize, wach: bool) {
        // SAFETY: gültiger Platz; die Marke kam von `senden`.
        let gut = unsafe {
            if self.eigen.load(Relaxed) {
                esp32os_strang_warten(self.marken[platz].swap(core::ptr::null_mut(), Relaxed), wach)
            } else {
                esp32os_kachel_warten(platz as i32)
            }
        };
        if !gut {
            FEHLER.fetch_add(1, Relaxed);
        }
    }

    /// Der Cache vergisst `n` Punkte interner RAM ab `p`: Gleich schreibt die
    /// DMA dorthin.
    ///
    /// # Safety
    /// Ganze Cache-Zeilen, die gerade niemand sonst benutzt.
    unsafe fn vergessen(&self, p: *mut u16, n: usize) {
        unsafe { if self.eigen.load(Relaxed) { esp32os_cache_intern(p, n * 2, false) } else { esp32os_cache_weg(p, n * 2) } }
    }
}

/// So viele Stücke sind höchstens zugleich unterwegs, und so viele gedrehte
/// Kacheln auf dem Weg in den Bildspeicher.
const UNTERWEGS: usize = 8;
// (so gross sind die Listen in strang.c)
const _: () = assert!(UNTERWEGS == 8 && kern::vorschau::SAMMELN == 64);
const AUS: usize = 2;
/// Plätze der DMA (so viele kennt auch kacheln.c): je Stück einer für den
/// Grund und einer für das zweite Bild (Übergänge, Kanten von Fenstern,
/// Inhalt, der rollt), dahinter die fürs Bringen.
const ZWEITES: usize = UNTERWEGS;
const BRINGEN: usize = 2 * UNTERWEGS;
const PLAETZE: usize = BRINGEN + AUS;
/// Kleinere Stücke setzt die CPU allein zusammen: Bis die DMA geliefert hat,
/// ist sie damit über den Cache fertig.
const HOLEN_AB: i32 = 1024;

/// So viel interner RAM bleibt neben mehr als [`KACHELN_MIN`] Kacheln frei
/// (WLAN, Aufgaben, Treiber).
const INTERN_FREI: usize = 72 * 1024;

/// Fehlgeschlagene oder hängende Kopien (Messung; 0 erwartet).
pub static FEHLER: AtomicU32 = AtomicU32::new(0);

/// Wohin das Bild geht.
#[derive(Clone, Copy)]
struct Ziel {
    fb: *mut u16,
    gezeigt: *const u16,
    um: bool,
}

/// Interner RAM für immer, an Cache-Zeilen ausgerichtet.
fn intern(n: usize) -> Option<*mut u16> {
    // SAFETY: Ergebnis wird geprüft; nie freigegeben.
    let p = unsafe { sys::heap_caps_aligned_calloc(128, n, 2, sys::MALLOC_CAP_INTERNAL | sys::MALLOC_CAP_8BIT | sys::MALLOC_CAP_DMA) } as *mut u16;
    (!p.is_null()).then_some(p)
}

/// Mindestens und höchstens so viele Kacheln gibt es. Drei genügen, damit
/// jedes Stück drankommt; am Waveshare (16 KB je Kachel) sind sechs das Mass:
/// Mit vieren und halbierten Stücken, sobald eines zwei Bilder brauchte, war
/// die DMA bei jedem Übergang mit doppelt so vielen Aufträgen beschäftigt.
const KACHELN_MIN: usize = 3;
const KACHELN_MAX: usize = 8;

/// Wo ein Bild im Vorrat liegt: seine erste Hälfte, fortlaufend gezählt, und
/// ob es eine oder zwei hat.
#[derive(Clone, Copy, Default)]
struct Stelle {
    nr: usize,
    n: usize,
}

impl Stelle {
    fn ende(self) -> usize {
        self.nr + self.n
    }
}

/// Ein Vorrat an Kacheln, den sich beide Kerne teilen. Reihum nimmt jedes
/// Stück eine für seinen Grund und, wenn es ein zweites Bild braucht, noch
/// eine. Genügt eine halbe, nimmt es nur die: So ist mehr unterwegs, und die
/// DMA hat das nächste Stück fertig, wenn ein Kern es will. Hälfte `n` ist die
/// Hälfte `n % (2 * anzahl)`, und sie ist frei, sobald `frei` diese Nummer
/// nennt.
struct Band {
    mass: Mass,
    /// Je Kachel ihre Punkte als Ganzes, die obere und die untere Hälfte.
    kacheln: Vec<[UnsafeCell<ManuallyDrop<Puffer>>; 3]>,
    aus: [*mut u16; AUS],
    /// Nächstes Stück: Wer fertig ist, holt sich das nächste.
    naechstes: AtomicUsize,
    /// Je Stück unterwegs (`i % UNTERWEGS`): Stück + 1, dessen Bilder bestellt
    /// sind, …
    bereit: [AtomicUsize; UNTERWEGS],
    /// … ab welcher Hälfte es welche hat, und wo darin seine Bilder liegen
    /// (gehört, wem `bereit` das Stück gibt), …
    stellen: [UnsafeCell<(usize, Stelle, Option<Stelle>)>; UNTERWEGS],
    /// … ob die DMA seinen Grund und sein zweites Bild bringt
    geholt: [AtomicBool; UNTERWEGS],
    geholt2: [AtomicBool; UNTERWEGS],
    /// … und für welches Stück der Platz als Nächstes frei ist.
    leer: [AtomicUsize; UNTERWEGS],
    frei: [AtomicUsize; 2 * KACHELN_MAX],
    /// Je gedrehte Kachel: Stück + 1, das sie zuletzt abgeschickt hat.
    fort: [AtomicUsize; AUS],
    /// Rufe nach [`Band::nachschub`], die noch niemand bedient hat.
    rufe: AtomicUsize,
    /// Wer Nachschub holt, hat das allein: nächstes Stück, nächste Hälfte.
    stand: UnsafeCell<(usize, usize)>,
    dma: Plaetze,
}

// SAFETY: `kacheln`, `stellen` und `aus` benutzt immer nur, wer das Stück hat,
// dem sie laut `bereit`, `frei` und `fort` gehören (Acquire/Release); wer eine
// halbe Kachel hat, nimmt nur ihren `Puffer`. `stand` benutzt nur, wer
// als Erster gerufen hat (`rufe`).
unsafe impl Sync for Band {}
unsafe impl Send for Band {}

/// Wartet kurz im Kreis und dann mit Pausen, bis `f` gilt: Der andere Kern
/// ist meist in Mikrosekunden so weit, kann aber unterbrochen worden sein.
fn bis(f: impl Fn() -> bool) {
    let mut n = 0u32;
    while !f() {
        n += 1;
        if n < 20_000 {
            core::hint::spin_loop();
        } else {
            // SAFETY: nur warten (die Aufgabe ist an ihren Kern gebunden); wer
            // auf dem anderen läuft, bleibt so lange, dass sein Name lesbar ist.
            unsafe {
                sys::vTaskDelay(1);
                merken(core::ffi::CStr::from_ptr(sys::pcTaskGetName(sys::xTaskGetCurrentTaskHandleForCore((sys::xTaskGetCoreID(core::ptr::null_mut()) == 0).into()))));
            }
        }
    }
}

/// Wer lief auf dem anderen Kern, während dieser Bild auf Bild wartete? Je
/// Name die Millisekunden, seit dem letzten [`Kacheln::bild`].
pub type Stau = [([u8; 12], u8); 3];
static STAU: Mutex<Stau> = Mutex::new([([0; 12], 0); 3]);

#[cold]
fn merken(name: &core::ffi::CStr) {
    let mut kurz = [0; 12];
    kurz.iter_mut().zip(name.to_bytes()).for_each(|(k, b)| *k = *b);
    if let Ok(mut s) = STAU.try_lock()
        && let Some(e) = s.iter_mut().find(|e| e.1 == 0 || e.0 == kurz)
    {
        *e = (kurz, e.1.saturating_add(1));
    }
}

impl Band {
    fn neu(mass: Mass) -> Option<Band> {
        let (kw, kh) = kachel();
        let n = (mass.kante(kw) * mass.kante(kh)) as usize;
        let mut aus = [core::ptr::null_mut(); AUS];
        for a in &mut aus {
            *a = intern(n)?;
        }
        let hoechstens = if n > 4096 { 6 } else { KACHELN_MAX };
        let mut kacheln = Vec::with_capacity(hoechstens);
        while kacheln.len() < hoechstens {
            // SAFETY: reine Abfrage.
            let frei = unsafe { sys::heap_caps_get_free_size(sys::MALLOC_CAP_INTERNAL | sys::MALLOC_CAP_DMA) };
            if kacheln.len() >= KACHELN_MIN && frei < INTERN_FREI + n * 2 {
                break;
            }
            let Some(p) = intern(n) else { break };
            let teil = |ab: usize, n: usize, h: i32| {
                // SAFETY: n Punkte, genullt, von uns allein und nie freigegeben
                // (ManuallyDrop: der Rust-Heap bekommt sie nie zu sehen).
                let px = unsafe { Vec::from_raw_parts(p.add(ab), n, n) };
                UnsafeCell::new(ManuallyDrop::new(Puffer { w: kw as usize, h: h as usize, px, mass }))
            };
            kacheln.push([teil(0, n, kh), teil(0, n / 2, kh / 2), teil(n / 2, n / 2, kh / 2)]);
        }
        if kacheln.len() < KACHELN_MIN {
            return None;
        }
        use core::array::from_fn;
        let (null, nein) = (|_| AtomicUsize::new(0), |_| AtomicBool::new(false));
        let dma = Plaetze { eigen: AtomicBool::new(false), marken: from_fn(|_| AtomicPtr::new(core::ptr::null_mut())) };
        Some(Band { mass, kacheln, aus, naechstes: null(0), bereit: from_fn(null), stellen: from_fn(|_| UnsafeCell::default()), geholt: from_fn(nein), geholt2: from_fn(nein), leer: from_fn(null), frei: from_fn(null), fort: from_fn(null), rufe: null(0), stand: UnsafeCell::new((0, 0)), dma })
    }

    /// Vor einem neuen Bild (niemand arbeitet mehr am letzten).
    fn beginnen(&self) {
        self.fort.iter().chain(&self.bereit).chain([&self.naechstes, &self.rufe]).for_each(|f| f.store(0, Relaxed));
        self.leer.iter().enumerate().chain(self.frei.iter().enumerate()).for_each(|(i, f)| f.store(i, Relaxed));
        // SAFETY: niemand holt gerade Nachschub.
        unsafe { *self.stand.get() = (0, 0) };
        self.dma.beginnen();
    }

    fn kachel(&self, s: Stelle) -> *mut Puffer {
        let welche = if s.n == 2 { 0 } else { 1 + s.nr % 2 };
        self.kacheln[s.nr / 2 % self.kacheln.len()][welche].get().cast()
    }

    /// Stelle für so viele Punkte, frühestens ab der Hälfte `nr`. (Eine ganze
    /// Kachel beginnt mit ihrer oberen, dann bleibt eine Hälfte davor leer.)
    fn stelle(&self, nr: usize, punkte: usize) -> Stelle {
        let (kw, kh) = kachel();
        if 2 * punkte <= (self.mass.kante(kw) * self.mass.kante(kh)) as usize { Stelle { nr, n: 1 } } else { Stelle { nr: nr.next_multiple_of(2), n: 2 } }
    }

    /// Diese Hälften sind fertig benutzt.
    fn freigeben(&self, welche: core::ops::Range<usize>) {
        let alle = 2 * self.kacheln.len();
        welche.for_each(|n| self.frei[n % alle].store(n + alle, Release));
    }

    /// Die Stücke planen; der andere Kern zeichnet derweil schon. Liefert, wie lange der Cache brauchte (µs).
    fn planen(&self, a: &Auftrag<'_>) -> u32 {
        let mut cache = 0;
        let mut zuletzt = [core::ptr::null(); 8];
        let mut n = 0;
        self.nachschub(a);
        a.planen(
            |q| {
                // Was Programme zuletzt gezeichnet haben, steht zum Teil noch
                // im Cache: Die DMA liest aber den PSRAM.
                if !zuletzt.contains(&q.px) {
                    zuletzt[n % 8] = q.px;
                    n += 1;
                    // SAFETY: Das Bild gilt, solange der Auftrag läuft;
                    // zurückschreiben ändert nichts am Inhalt.
                    let t = now_us();
                    unsafe { esp32os_cache_raus(q.px, q.b * q.h * 2) };
                    cache += (now_us() - t) as u32;
                }
            },
            |_| self.nachschub(a),
        );
        cache
    }

    /// Gibt es das Stück `s`? Wartet, bis das feststeht.
    fn gibt_es(a: &Auftrag<'_>, s: usize) -> bool {
        bis(|| a.gibt_es(s).is_some());
        a.gibt_es(s) == Some(true)
    }

    /// Für die nächsten Stücke Kacheln nehmen und ihre Bilder bestellen, so
    /// weit es geht. Zu rufen, wenn etwas frei oder geplant wurde. Es tut
    /// immer nur einer; wer dazukommt, ruft ihn bloss.
    fn nachschub(&self, a: &Auftrag<'_>) {
        if self.rufe.fetch_add(1, AcqRel) != 0 {
            return;
        }
        let mut gehoert = 1;
        loop {
            // SAFETY: Der erste Ruf war unserer: `stand` gehört uns, bis
            // `rufe` wieder 0 ist.
            let stand = unsafe { &mut *self.stand.get() };
            while self.holen(a, stand) {}
            match self.rufe.compare_exchange(gehoert, 0, AcqRel, Acquire) {
                Ok(_) => return,
                Err(jetzt) => gehoert = jetzt,
            }
        }
    }

    /// Das nächste Stück vorbereiten; false, wenn dafür noch etwas fehlt.
    fn holen(&self, a: &Auftrag<'_>, stand: &mut (usize, usize)) -> bool {
        let (i, ab) = *stand;
        let k = i % UNTERWEGS;
        if self.leer[k].load(Acquire) != i {
            return false;
        }
        let (mut geholt, mut geholt2, mut erste, mut zweite) = (false, false, Stelle { nr: ab, n: 0 }, None);
        if let Some(s) = i.checked_sub(a.halten.len()) {
            if a.gibt_es(s) != Some(true) {
                return false;
            }
            let g = self.mass.clip(a.stueck(s));
            let gross = (g.x1 - g.x0) * (g.y1 - g.y0) >= HOLEN_AB;
            let breit = self.mass.kante(kachel().0) as usize;
            // (gedreht wird in Blöcken zu 8 Zeilen)
            erste = self.stelle(ab, breit * ((g.y1 - g.y0) as usize).next_multiple_of(8));
            if gross && a.zwei_kacheln(s) {
                zweite = a.schleier(s).map(|(s, q)| self.stelle(erste.ende(), s.punkte(&q, breit)));
            }
            let alle = 2 * self.kacheln.len();
            if (ab..zweite.unwrap_or(erste).ende()).any(|n| self.frei[n % alle].load(Acquire) != n) {
                return false;
            }
            let kopieren = |platz: usize, s: Option<Schleier>, q: Grund, nr: Stelle| {
                let i = |(a, b): (usize, usize)| (a as i32, b as i32);
                // SAFETY: Die Stelle gehört diesem Stück und noch niemandem
                // sonst; das Rechteck liegt im Bild (`Grund`). Der Cache darf
                // nichts mehr über sie wissen, sonst schriebe er Altes über
                // das Geholte (ganze Zeilen, intern; nur die, in die sie
                // schreibt: am Rand eines Fensters oft die Hälfte).
                unsafe {
                    let ein = &mut *self.kachel(nr);
                    let breit = s.map_or(ein.gw(), |s| s.zeile(&q, ein.gw()));
                    let (ab, bis) = if q.mager.is_some() { (0, ein.px.len()) } else { (q.nach.1 * breit / 64 * 64, ((q.nach.1 + q.masse.1) * breit).next_multiple_of(64).min(ein.px.len())) };
                    self.dma.vergessen(ein.px.as_mut_ptr().add(ab), bis - ab);
                    let zm = i((breit, ein.px.len() / breit));
                    self.dma.senden(platz, Kopie { q: q.px, qm: i((q.b, q.h)), von: i((q.x, q.y)), z: ein.px.as_mut_ptr(), zm, nach: i(q.nach), masse: i(q.masse), mager: q.mager }, 0);
                }
                true
            };
            if gross {
                geholt = a.grund(s).is_some_and(|q| kopieren(k, None, q, erste));
                geholt2 = match (a.schleier(s), zweite) {
                    // (neben den Grund, in dieselbe Kachel)
                    (Some((Schleier::Direkt(_), q)), _) => kopieren(ZWEITES + k, None, q, erste),
                    (Some((s, q)), Some(z)) => kopieren(ZWEITES + k, Some(s), q, z),
                    _ => false,
                };
            }
        }
        // SAFETY: Den Platz hat laut `leer` niemand mehr, und wer das Stück
        // zeichnet, wartet auf `bereit`.
        unsafe { *self.stellen[k].get() = (ab, erste, zweite) };
        self.geholt2[k].store(geholt2, Relaxed);
        self.geholt[k].store(geholt, Relaxed);
        self.bereit[k].store(i + 1, Release);
        *stand = (i + 1, zweite.unwrap_or(erste).ende());
        true
    }

    /// Stücke zeichnen und ausgeben, bis keine mehr da sind. Liefert die Zeit
    /// fürs Zusammensetzen samt Warten auf den Grund und fürs Drehen samt
    /// Warten auf die DMA (µs).
    fn arbeiten(&self, a: &Auftrag<'_>, z: Ziel) -> (u32, u32) {
        let mut zeit = (0, 0);
        loop {
            let i = self.naechstes.fetch_add(1, Relaxed);
            let halten = a.halten.get(i).copied();
            let stueck = i.wrapping_sub(a.halten.len());
            if halten.is_none() && !Self::gibt_es(a, stueck) {
                break;
            }
            let (k, l) = (i % UNTERWEGS, i % AUS);
            let platz = BRINGEN + l;
            let t0 = now_us();
            gemessen(Anteil::WartenKern, || bis(|| self.bereit[k].load(Acquire) == i + 1));
            // SAFETY: `bereit` nennt unser Stück.
            let (ab, erste, zweite) = unsafe { *self.stellen[k].get() };
            let g = self.mass.clip(halten.unwrap_or_else(|| a.stueck(stueck)));
            let (b, h) = (g.x1 - g.x0, g.y1 - g.y0);
            // quer (x, y) → hochkant: Spalte y, Zeile von unten; gedreht umgekehrt
            let (zx, zy) = if z.um { (LCD_W as i32 - g.y1, g.x0) } else { (g.y0, LCD_H as i32 - g.x1) };
            let (lw, lh) = (LCD_W as i32, LCD_H as i32);
            if halten.is_none() {
                // SAFETY: `bereit` nennt unser Stück: Die Kachel gehört uns.
                let ein = unsafe { &mut *self.kachel(erste) };
                let grund = self.geholt[k].load(Relaxed);
                if grund {
                    gemessen(Anteil::WartenHolen, || self.dma.warten(k));
                }
                let schleier = self.geholt2[k].load(Relaxed).then(|| {
                    gemessen(Anteil::WartenHolen, || self.dma.warten(ZWEITES + k));
                    a.schleier(stueck).map(|s| s.0)
                });
                match (schleier.flatten(), zweite) {
                    (Some(s @ Schleier::Direkt(_)), _) => a.zeichnen_ueber(stueck, ein, grund, Some((s, &[]))),
                    // SAFETY: Auch die zweite Stelle gehört uns; die DMA ist
                    // damit fertig.
                    (Some(s), Some(z)) => a.zeichnen_ueber(stueck, ein, grund, Some((s, unsafe { &(&*self.kachel(z)).px[..] }))),
                    _ => a.zeichnen_ueber(stueck, ein, grund, None),
                }
                // (die zweite schon dem nächsten Stück überlassen)
                if let Some(z) = zweite {
                    self.freigeben(erste.ende()..z.ende());
                    self.nachschub(a);
                }
            }
            let t1 = now_us();
            zeit.0 += (t1 - t0) as u32;
            gemessen(Anteil::WartenKern, || bis(|| i < AUS || self.fort[l].load(Acquire) == i - AUS + 1));
            gemessen(Anteil::WartenBringen, || self.dma.warten(platz));
            if halten.is_some() {
                // SAFETY: beide Bildspeicher gelten; das Rechteck liegt darin.
                unsafe { self.dma.senden(platz, Kopie { q: z.gezeigt, qm: (lw, lh), von: (zx, zy), z: z.fb, zm: (lw, lh), nach: (zx, zy), masse: (h, b), mager: None }, 0) }
            } else {
                // gedreht wird in Blöcken zu 8 Punkten; der Überstand liegt
                // neben dem Stück und wird nicht mitkopiert
                let (b8, h8) = ((b + 7) & !7, (h + 7) & !7);
                let (qx, qy) = if z.um { (h8 - h, 0) } else { (0, b8 - b) };
                let aus = self.aus[l];
                // SAFETY: Kachel (unsere, siehe oben) und Ziel fassen b8 × h8
                // Punkte (Kantenlängen der Kachel sind Vielfache von 8), beide
                // sind ausgerichtet; die DMA ist mit `aus` fertig (eben
                // gewartet).
                unsafe {
                    let ein = &*self.kachel(erste);
                    gemessen(Anteil::Drehen, || esp32os_kachel_drehen(ein.px.as_ptr(), ein.gw() as i32, aus, b8, h8, z.um));
                    self.dma.senden(platz, Kopie { q: aus, qm: (h8, b8), von: (qx, qy), z: z.fb, zm: (lw, lh), nach: (zx, zy), masse: (h, b), mager: None }, (b8 * h8) as usize);
                }
                self.freigeben(ab..erste.ende());
            }
            self.fort[l].store(i + 1, Release);
            self.leer[k].store(i + UNTERWEGS, Release);
            self.nachschub(a);
            zeit.1 += (now_us() - t1) as u32;
        }
        zeit
    }
}

/// Auftrag an Kern 1: Der Zeiger gilt, bis er sich fertig meldet.
struct Arbeit(*const Auftrag<'static>, Ziel);
// SAFETY: Kern 0 wartet in `bild` auf die Meldung, erst danach endet der
// Auftrag; gelesen wird nur.
unsafe impl Send for Arbeit {}

/// Messwerte des letzten Bilds (µs).
#[derive(Clone, Copy, Default)]
pub struct Zeiten {
    pub gesamt: u32,
    /// Auf Programme warten und nachsehen, was zu zeichnen ist
    pub planen: u32,
    /// Zu jedem Stück seine Bilder suchen und den Cache aufs PSRAM bringen
    /// (der andere Kern zeichnet dabei schon)
    pub vorlauf: u32,
    /// … davon für den Cache
    pub cache: u32,
    pub zeichnen: [u32; 2],
    pub ausgeben: [u32; 2],
    pub stuecke: u32,
    /// Takte beider Kerne je [`Anteil`]
    pub anteile: [u32; 11],
    pub stau: Stau,
}

/// Ein Bild, das zu spät kam (Messung).
pub struct Langsam {
    /// ab Beginn des Ablaufs, µs
    pub nach: u32,
    pub arbeit: u32,
    /// Berührungen und Ereignisse an die Programme, davor
    pub eingabe: u32,
    pub flaeche: u32,
    pub zeiten: Zeiten,
}

impl core::fmt::Display for Langsam {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let (z, ms) = (&self.zeiten, |v: u32| v as f32 / 1000.0);
        let [schatten, rand, kopieren, holen, drehen, bringen, mischen, rollen, bild, kern, auspacken] = z.anteile.map(|a| ms(a / 360));
        write!(
            f,
            "nach {:.0} ms: {:.1} ms (Bild {:.1}, Eingabe {:.1}), {} Punkte in {} Stücken, Planen {:.1}, Vorlauf {:.1} (Cache {:.1}), Zeichnen {:.1}/{:.1}, Ausgeben {:.1}/{:.1}, beide: Schatten {schatten:.1}, Rand {rand:.1}, Kopieren {kopieren:.1}, Auspacken {auspacken:.1}, Mischen {mischen:.1}, Rollen {rollen:.1}, Holen {holen:.1}, Drehen {drehen:.1}, Bringen {bringen:.1}, Fensterbild {bild:.1}, anderer Kern {kern:.1}{}",
            ms(self.nach),
            ms(self.arbeit),
            ms(z.gesamt),
            ms(self.eingabe),
            self.flaeche,
            z.stuecke,
            ms(z.planen),
            ms(z.vorlauf),
            ms(z.cache),
            ms(z.zeichnen[0]),
            ms(z.zeichnen[1]),
            ms(z.ausgeben[0]),
            ms(z.ausgeben[1]),
            z.stau.iter().filter(|s| s.1 > 0).map(|(n, k)| format!(" ({} {k}×)", String::from_utf8_lossy(n).trim_end_matches('\0'))).collect::<String>()
        )
    }
}

pub struct Kacheln {
    schirm: Kachelschirm<FB_COUNT>,
    band: &'static Band,
    helfer: SyncSender<Arbeit>,
    fertig: Receiver<(u32, u32)>,
    um: Option<bool>,
    pub zeiten: Zeiten,
}

impl Kacheln {
    /// None, wenn der interne RAM nicht reicht.
    pub fn neu() -> Option<Kacheln> {
        // SAFETY: einmal beim Start.
        let e = unsafe { if esp32os_kacheln_start() == 0 { esp32os_strang_start() } else { -1 } };
        if e != 0 {
            log::error!("Kacheln: 2D-DMA {e}");
            return None;
        }
        let _ = kern::fenster::WECKEN.set(crate::display::wecken);
        // (ein Bild reicht hier so weit wie sein Rechteck)
        let _ = kern::kopierer::HARDWARE.set(|b| {
            let [qx, qy, zx, zy, w, h] = [b.von.0, b.von.1, b.nach.0, b.nach.1, b.masse.0, b.masse.1].map(|n| n as i32);
            // SAFETY: Vertrag von `HARDWARE`.
            unsafe { esp32os_block_kopieren(b.q, b.qb as i32, qy + h, qx, qy, b.z, b.zb as i32, zy + h, zx, zy, w, h) }.max(0) as usize
        });
        let m = kern::mass::display();
        let band: &'static Band = Box::leak(Box::new(Band::neu(m)?));
        log::info!("Kacheln: {} × {} Punkte, {} zum Zusammensetzen, {AUS} zum Bringen", m.kante(kachel().0), m.kante(kachel().1), band.kacheln.len());
        let (helfer, auftraege) = sync_channel::<Arbeit>(1);
        let (melden, fertig) = sync_channel(1);
        spawn_pinned(c"kacheln1", 1, 5, 16 * 1024, move || {
            while let Ok(Arbeit(a, z)) = auftraege.recv() {
                // SAFETY: siehe `Arbeit`.
                let zeit = band.arbeiten(unsafe { &*a }, z);
                if melden.send(zeit).is_err() {
                    break;
                }
            }
        });
        Some(Kacheln { schirm: Kachelschirm::default(), band, helfer, fertig, um: None, zeiten: Zeiten::default() })
    }

    /// Bildspeicher `ziel` (Zeiger `fb`) auf den neuesten Stand bringen;
    /// `gezeigt` = welcher gerade zu sehen ist, `um` = um 180° gedreht. Liefert,
    /// ob es ein neues Bild gibt.
    pub fn bild(&mut self, ziel: usize, fb: *mut u16, (nr, gezeigt): (usize, *const u16), um: bool) -> bool {
        if self.um.replace(um).is_some_and(|alt| alt != um) {
            self.schirm.alles();
        }
        let z = Ziel { fb, gezeigt, um };
        let t0 = now_us();
        let (band, helfer, fertig, zeiten) = (self.band, &self.helfer, &self.fertig, &mut self.zeiten);
        // SAFETY: setzt nur ein Zeichen; ohne WLAN wartet niemand darauf.
        unsafe { esp32os_bild_entsteht(true) };
        let neu = self.schirm.aktualisieren_nebenher(ziel, nr, &mut |a| {
            let t1 = now_us();
            let vorher = ANTEILE.each_ref().map(|a| a.load(Relaxed));
            band.beginnen();
            // für ein, zwei Stücke lohnt sich das Wecken nicht
            // SAFETY: nur die Lebensdauer; siehe `Arbeit`.
            let zu_zweit = a.viel() && helfer.send(Arbeit(unsafe { core::mem::transmute::<*const Auftrag<'_>, *const Auftrag<'static>>(a) }, z)).is_ok();
            let cache = band.planen(a);
            let vorlauf = (now_us() - t1) as u32;
            let erste = band.arbeiten(a, z);
            let zweite = if zu_zweit { fertig.recv().unwrap_or_default() } else { (0, 0) };
            (0..AUS).for_each(|l| band.dma.warten(BRINGEN + l));
            band.dma.beenden();
            let anteile = core::array::from_fn(|i| ANTEILE[i].load(Relaxed).wrapping_sub(vorher[i]));
            *zeiten = Zeiten { gesamt: (now_us() - t0) as u32, planen: (t1 - t0) as u32, anteile, vorlauf, cache, zeichnen: [erste.0, zweite.0], ausgeben: [erste.1, zweite.1], stuecke: (a.anzahl() + a.halten.len()) as u32, stau: core::mem::take(&mut *STAU.lock().unwrap_or_else(|e| e.into_inner())) };
        });
        // SAFETY: wie oben.
        unsafe { esp32os_bild_entsteht(false) };
        neu
    }

    /// Im Leerlauf: einen Teil dessen, was im Bildspeicher `ziel` veraltet
    /// ist, aus dem gezeigten (`quelle`) hinüberkopieren (rund 2 ms, die CPU
    /// ist dabei frei). Liefert, ob es etwas zu tun gab.
    pub fn nachziehen(&mut self, (ziel, fb): (usize, *mut u16), (quelle, gezeigt): (usize, *const u16)) -> bool {
        // (je Kanalpaar vier Aufträge nebeneinander)
        const PLAETZE: usize = UNTERWEGS;
        let Some(um) = self.um else { return false };
        let m = kern::mass::display();
        let dma = &self.band.dma;
        let stuecke = self.schirm.nachziehen(ziel, quelle, 40_000);
        if stuecke.is_empty() {
            return false;
        }
        dma.beginnen();
        for (i, r) in stuecke.iter().enumerate() {
            let g = m.clip(*r);
            let ab = if um { (LCD_W as i32 - g.y1, g.x0) } else { (g.y0, LCD_H as i32 - g.x1) };
            let schirm = (LCD_W as i32, LCD_H as i32);
            dma.warten_auf(i % PLAETZE, false);
            // SAFETY: Beide Bildspeicher gelten immer, das Rechteck liegt
            // darin; `fb` ist nicht zu sehen.
            unsafe { dma.senden(i % PLAETZE, Kopie { q: gezeigt, qm: schirm, von: ab, z: fb, zm: schirm, nach: ab, masse: (g.y1 - g.y0, g.x1 - g.x0), mager: None }, 0) };
        }
        // SAFETY: nur warten.
        unsafe { sys::vTaskDelay(2) };
        (0..PLAETZE).for_each(|p| dma.warten_auf(p, false));
        dma.beenden();
        true
    }

    /// Ein Fenster in Bewegung musste stehen bleiben (kein Leerlauf).
    pub fn ruckelt(&self) -> bool {
        self.schirm.ruckelt
    }

    /// Wo sich im letzten Bild etwas geändert hat (logisch).
    pub fn kasten(&self) -> kern::grafik::Clip {
        self.schirm.letzter_kasten()
    }

    /// Neu gezeichnete Fläche des letzten Bilds in logischen Punkten.
    pub fn flaeche(&self) -> u32 {
        self.schirm.letzte_flaeche as u32
    }
}

/// Mittel und Höchstwerte über zwei Sekunden, für das Log.
#[derive(Default)]
pub struct Protokoll {
    bilder: u32,
    arbeit: u32,
    arbeit_max: u32,
    update: u32,
    gesamt: u32,
    vorlauf: u32,
    zeichnen: [u32; 2],
    ausgeben: [u32; 2],
    stuecke: u32,
}

impl Protokoll {
    pub fn dazu(&mut self, arbeit: u32, update: u32, z: &Zeiten) {
        self.bilder += 1;
        self.arbeit += arbeit;
        self.arbeit_max = self.arbeit_max.max(arbeit);
        self.update += update;
        self.gesamt += z.gesamt;
        self.vorlauf += z.vorlauf;
        self.stuecke += z.stuecke;
        for i in 0..2 {
            self.zeichnen[i] += z.zeichnen[i];
            self.ausgeben[i] += z.ausgeben[i];
        }
    }

    pub fn schreiben(&mut self, s: f32, bilder: u32, flaeche: u32) {
        let p = core::mem::take(self);
        if p.bilder == 0 {
            return;
        }
        let ms = |v: u32| v as f32 / 1000.0 / p.bilder as f32;
        // (360 Takte je µs)
        let teil = ANTEILE.each_ref().map(|a| ms(a.swap(0, Relaxed) / 360));
        log::info!(
            "Desktop: {:.1} Bilder/s, {} Punkte in {} Stücken; je Bild {:.1} ms (max {:.1}), davon Eingabe {:.1}, Bild {:.1}: Vorlauf {:.1}, Zeichnen {:.1}/{:.1}, Drehen und DMA {:.1}/{:.1}; Fehler {}; beide Kerne: Schatten {:.1}, Rand {:.1}, Kopieren {:.1}, Warten aufs Holen {:.1}, Drehen {:.1}, Warten aufs Bringen {:.1}, Mischen {:.1}, Rollen {:.1}, Warten auf ein Fensterbild {:.1}, auf den anderen Kern {:.1}",
            p.bilder as f32 / s,
            flaeche / bilder.max(1),
            p.stuecke / p.bilder,
            ms(p.arbeit),
            p.arbeit_max as f32 / 1000.0,
            ms(p.update),
            ms(p.gesamt),
            ms(p.vorlauf),
            ms(p.zeichnen[0]),
            ms(p.zeichnen[1]),
            ms(p.ausgeben[0]),
            ms(p.ausgeben[1]),
            FEHLER.load(Relaxed),
            teil[0],
            teil[1],
            teil[2],
            teil[3],
            teil[4],
            teil[5],
            teil[6],
            teil[7],
            teil[8],
            teil[9]
        );
    }
}
