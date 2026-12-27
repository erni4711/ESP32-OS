//! Eine Uhr, die nur der Test weiterstellt (nur am PC). Mit der echten Zeit
//! hängt das Ergebnis davon ab, was der Rechner sonst noch tut: Kommt ein
//! Programm auf einem vollen PC 50 ms lang nicht dran, fehlen drei Bilder,
//! ohne dass etwas falsch wäre. Mit dieser Uhr vergeht Zeit nur in
//! [`weiter`], und das kehrt erst zurück, wenn jedes Programm alles getan hat,
//! was bis dahin zu tun war, und wieder wartet.
//!
//! Dafür meldet jeder Faden, wenn er sich schlafen legt ([`legt_sich`]) und
//! wenn er etwas zu tun bekam ([`wach`]).

use crate::fenster;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::SeqCst};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

static AN: AtomicBool = AtomicBool::new(false);
/// Zeit seit dem Start (ns), und dazu die Uhrzeit beim Start (s, Unix).
static STAND: AtomicU64 = AtomicU64::new(0);
static UHRZEIT: AtomicU64 = AtomicU64::new(0);
/// Nummer der Runde: Wer sich schlafen legt, hat bis hierher nachgesehen.
static RUNDE: AtomicU32 = AtomicU32::new(0);
/// So oft bekam ein Faden etwas zu tun oder wurde damit fertig.
static BEWEGT: AtomicU32 = AtomicU32::new(0);
/// Schlafende Fäden und ihre Runde. Nur mit der Welt in der Hand.
static SCHLAFEN: Mutex<Vec<(u32, u32)>> = Mutex::new(Vec::new());
/// Einer mehr schläft.
static GELEGT: Condvar = Condvar::new();

/// Ab jetzt steht die Zeit, bis [`weiter`] sie vorstellt.
pub fn anhalten() {
    let jetzt = crate::zeit::nanos();
    let uhrzeit = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    STAND.store(jetzt, SeqCst);
    UHRZEIT.store(uhrzeit - jetzt / 1_000_000_000, SeqCst);
    AN.store(true, SeqCst);
    ruhe();
}

/// Die Zeit um `d` vorstellen und alle Programme tun lassen, was damit
/// fällig ist.
pub fn weiter(d: Duration) {
    vorstellen(d);
    ruhe();
}

/// Nur vorstellen: wenn ein Programm gerade absichtlich nicht fertig wird.
pub fn vorstellen(d: Duration) {
    STAND.fetch_add(d.as_nanos() as u64, SeqCst);
}

/// Warten, bis kein Programm mehr etwas zu tun hat.
pub fn ruhe() {
    let ab = Instant::now();
    let faeden = |w: &Option<fenster::Welt>| -> Vec<u32> { w.iter().flat_map(|w| w.slots.iter().flatten()).map(|f| f.tid).collect() };
    loop {
        crate::aufraeumen();
        let vorher = BEWEGT.load(SeqCst);
        let mut g = fenster::welt();
        let da = faeden(&g);
        SCHLAFEN.lock().unwrap_or_else(|e| e.into_inner()).retain(|f| da.contains(&f.0));
        // (mit der Welt in der Hand: Wer nicht schläft, sieht gleich danach
        // mit der neuen Nummer nach)
        let runde = RUNDE.fetch_add(1, SeqCst) + 1;
        fenster::wecken();
        loop {
            let offen = |tid: u32| !SCHLAFEN.lock().unwrap_or_else(|e| e.into_inner()).contains(&(tid, runde));
            let wer: Vec<&str> = g.iter().flat_map(|w| w.slots.iter().flatten()).filter(|f| offen(f.tid)).map(|f| f.name.as_str()).collect();
            if wer.is_empty() {
                break;
            }
            assert!(ab.elapsed() < Duration::from_secs(60), "{wer:?} wartet nie (oder nicht auf die Uhr des Kerns)");
            g = GELEGT.wait_timeout(g, Duration::from_millis(20)).unwrap_or_else(|e| e.into_inner()).0;
        }
        // Hatte in dieser Runde niemand etwas zu tun (und keiner endete),
        // konnte auch niemand einem anderen etwas auftragen
        if BEWEGT.load(SeqCst) == vorher && faeden(&g) == da {
            return;
        }
    }
}

pub(crate) fn an() -> bool {
    AN.load(SeqCst)
}

/// Zeit seit dem Start, wenn der Test sie stellt.
pub(crate) fn jetzt() -> Option<Duration> {
    an().then(|| Duration::from_nanos(STAND.load(SeqCst)))
}

/// Uhrzeit dazu (s, Unix).
pub(crate) fn uhrzeit() -> Option<i64> {
    jetzt().map(|t| (UHRZEIT.load(SeqCst) + t.as_secs()) as i64)
}

/// Der eigene Faden hat nichts zu tun und wartet gleich (mit der Welt in der
/// Hand zu rufen).
pub(crate) fn legt_sich() {
    if !an() {
        return;
    }
    let Some(tid) = crate::prozess::eigene_tid() else { return };
    let runde = RUNDE.load(SeqCst);
    let mut l = SCHLAFEN.lock().unwrap_or_else(|e| e.into_inner());
    match l.iter_mut().find(|f| f.0 == tid) {
        Some(f) => f.1 = runde,
        None => {
            l.push((tid, runde));
            BEWEGT.fetch_add(1, SeqCst);
        }
    }
    drop(l);
    GELEGT.notify_all();
}

/// Der eigene Faden hat etwas zu tun (im Kern-Abschnitt oder davor zu rufen).
pub(crate) fn wach() {
    if !an() {
        return;
    }
    let Some(tid) = crate::prozess::eigene_tid() else { return };
    BEWEGT.fetch_add(1, SeqCst);
    crate::kern_abschnitt(|| SCHLAFEN.lock().unwrap_or_else(|e| e.into_inner()).retain(|f| f.0 != tid));
}

/// `ms` nach der gestellten Uhr warten; false: Es gilt die echte.
pub(crate) fn warten(ms: u64) -> bool {
    if !an() {
        return false;
    }
    let bis = crate::zeit::nanos() + ms * 1_000_000;
    loop {
        crate::prozess::pruefe_ende();
        let vorbei = crate::kern_abschnitt(|| {
            let g = fenster::welt();
            let vorbei = crate::zeit::nanos() >= bis;
            if !vorbei {
                drop(fenster::schlafen(g, 50));
            }
            vorbei
        });
        if vorbei {
            wach();
            return true;
        }
    }
}
